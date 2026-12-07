//! Tasks and the workers that do them (`docs/design/tasks.md`): `task.add`, `task.set`,
//! `task.remove` and `task.inspect`, and `worker.set`. The simulation brings a worker to its
//! task and keeps it at the work (`gamecraft_sim::tasks`); what a kind of work does is the
//! pack's, on `task_started` and `task_done`. These commands keep the data, on the document
//! and on the running world.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, kind_of, param, spec};
use gamecraft_world::limits::{
    TASK_DURATION_DEFAULT_S, TASK_DURATION_MAX_S, TASK_KIND_MAX_CHARS, TASK_SLOTS_MAX,
    WORKER_JOBS_MAX, WORKER_REACH_MAX_M, WORKER_REACH_MIN_M,
};
use gamecraft_world::task::is_kind_name;
use gamecraft_world::{Component, Entity, EntityId, Task, World};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: add_spec,
        handler: Handler::World(add),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(remove),
    },
    Registration {
        spec: worker_set_spec,
        handler: Handler::World(worker_set),
    },
    Registration {
        spec: inspect_spec,
        handler: Handler::Query(inspect),
    },
];

/// The tag prefix that names every entity with a tag.
const TAG_PREFIX: &str = "tag:";

fn add_spec() -> CommandSpec {
    spec(
        "task.add",
        "Add Task",
        "Puts a `task` component on each entity named (`design/tasks.md`): work to do at its \
         place, in its general form. A worker (a character with a `worker` component) takes the \
         nearest open task whose `kind` is among its jobs, goes there and works for \
         `duration_s`; what the work does is the pack's: a trigger or a script on \
         `task_started` and `task_done`. A task that does not `repeat` is used up once a worker \
         finished it, until its component changes: adding it again opens it again. A task \
         already on the entity is replaced. Works on the running world as on the document.",
        vec![
            param(
                "entity",
                T::Entity,
                "The entity that carries the task: its id or name, or `tag:<tag>` for every \
                 entity with that tag.",
            )
            .required(),
            param(
                "kind",
                T::String,
                "Required. What work it is: a word of the pack's, 1 to 32 of a-z, 0-9 and _.",
            )
            .required(),
            param(
                "duration_s",
                T::Number,
                "How long one work takes, 0 to 3600. Default 1.",
            )
            .unit("s"),
            param(
                "repeat",
                T::Boolean,
                "Whether there is work again once one is done. Default false.",
            ),
            param(
                "slots",
                T::Integer,
                "How many workers may hold the task at once, 1 to 32. Default 1.",
            ),
        ],
        "{tasks: [{id, name, kind, duration_s, repeat, slots}]}",
        json!({"entity": "Crate", "kind": "dig", "duration_s": 4}),
    )
}

fn set_spec() -> CommandSpec {
    spec(
        "task.set",
        "Set Task",
        "Changes the task on an entity (`design/tasks.md`): only the fields given change. A \
         changed task is a new one to the workers: one that was used up or stalled is open \
         again, and a worker that holds it lets it go when it no longer does that work. Works \
         on the running world as on the document.",
        vec![
            param("entity", T::Entity, "The entity: its id or name.").required(),
            param(
                "kind",
                T::String,
                "What work it is: 1 to 32 of a-z, 0-9 and _.",
            ),
            param(
                "duration_s",
                T::Number,
                "How long one work takes, 0 to 3600.",
            )
            .unit("s"),
            param(
                "repeat",
                T::Boolean,
                "Whether there is work again once one is done.",
            ),
            param(
                "slots",
                T::Integer,
                "How many workers may hold the task at once, 1 to 32.",
            ),
        ],
        "{task: {id, name, kind, duration_s, repeat, slots}}",
        json!({"entity": "Crate", "duration_s": 6, "slots": 2}),
    )
}

fn remove_spec() -> CommandSpec {
    spec(
        "task.remove",
        "Remove Task",
        "Takes the `task` component off an entity: no worker takes it again, and one that \
         holds it lets it go. The entity stays, unless the task was its only component: then \
         it goes with it (`entity: true`). Works on the running world as on the document.",
        vec![param("entity", T::Entity, "The entity: its id or name.").required()],
        "{removed: {id, name, entity}}",
        json!({"entity": "Crate"}),
    )
}

fn worker_set_spec() -> CommandSpec {
    spec(
        "worker.set",
        "Set Worker",
        "Makes each character named a worker (`design/tasks.md`): one that does tasks. `jobs` \
         is the whole list of the kinds of work it takes (default: none; a worker with no jobs \
         takes no task), `reach_m` how far from a task's position it works from. Each tick a \
         worker takes the nearest open task whose `kind` is among its jobs, goes there over the \
         navigation mesh when its behaviour asks for it (straight otherwise; a character \
         without a behaviour walks straight) and works within `reach_m`. Its behaviour's own \
         states do not run while it is a worker. Works on the running world as on the document.",
        vec![
            param(
                "entity",
                T::Entity,
                "The character: its id or name, or `tag:<tag>` for every character with that \
                 tag.",
            )
            .required(),
            param(
                "jobs",
                T::Array,
                "The kinds of work it takes, the whole list: each 1 to 32 of a-z, 0-9 and _, at \
                 most 16, none twice.",
            ),
            param(
                "reach_m",
                T::Number,
                "How far from a task's position it works from, 0.5 to 5. Default 2.",
            )
            .unit("m"),
        ],
        "{workers: [{id, name, jobs, reach_m}]}",
        json!({"entity": "Scout", "jobs": ["haul"], "reach_m": 2.5}),
    )
}

fn inspect_spec() -> CommandSpec {
    spec(
        "task.inspect",
        "Inspect Tasks",
        "Lists the tasks of the world, in id order, with what the simulation does with them \
         while it plays (`design/tasks.md`): whether a task is used up (`done`), until which \
         tick nobody takes it (`stalled_until`), and who holds it (`held_by`, with how far the \
         work is). One entity's task with `entity`: its id, its name, or `tag:<tag>` for every \
         entity with that tag.",
        vec![param(
            "entity",
            T::Entity,
            "The entity carrying the task: its id or name, or `tag:<tag>`.",
        )],
        "{tasks: [{id, name, kind, duration_s, repeat, slots, position, done, stalled_until, \
         held_by: [{id, name, working, progress}]}], playing}",
        json!({"entity": "Crate"}),
    )
    .query()
}

/// The work name nearest to `given`: what it becomes as a kind, with what is not allowed
/// replaced.
fn nearest_kind(given: &str) -> String {
    let nearest: String = given
        .chars()
        .take(TASK_KIND_MAX_CHARS)
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
                c
            } else if c.is_ascii_uppercase() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    if nearest.is_empty() {
        "work".to_string()
    } else {
        nearest
    }
}

/// The `kind` parameter, or an error that names the parameter and the nearest valid value.
fn kind_param(p: Params<'_>) -> Result<String, CommandError> {
    let Some(kind) = p.str("kind")? else {
        return Err(bad(format!(
            "missing `kind`: what work it is, 1 to {TASK_KIND_MAX_CHARS} of a-z, 0-9 and _"
        )));
    };
    if is_kind_name(kind) {
        Ok(kind.to_string())
    } else {
        Err(bad(format!(
            "`kind` is \"{}\"; it must be 1 to {TASK_KIND_MAX_CHARS} of a-z, 0-9 and _ (nearest: \
             \"{}\")",
            excerpt(kind),
            nearest_kind(kind)
        )))
    }
}

/// A number within its range, or an error that names the parameter.
fn number(
    p: Params<'_>,
    name: &str,
    min: f64,
    max: f64,
    unit: &str,
) -> Result<Option<f64>, CommandError> {
    let Some(v) = p.f64(name)? else {
        return Ok(None);
    };
    if (min..=max).contains(&v) {
        Ok(Some(v))
    } else {
        Err(bad(format!(
            "`{name}` is {v}; it must be from {min} to {max}{unit} (nearest: {})",
            v.clamp(min, max)
        )))
    }
}

/// The `slots` parameter when given, within its range.
fn slots_param(p: Params<'_>, was: u32) -> Result<u32, CommandError> {
    let Some(v) = p.u32("slots")? else {
        return Ok(was);
    };
    if (1..=TASK_SLOTS_MAX).contains(&v) {
        Ok(v)
    } else {
        Err(bad(format!(
            "`slots` is {v}; it must be from 1 to {TASK_SLOTS_MAX} (nearest: {})",
            v.clamp(1, TASK_SLOTS_MAX)
        )))
    }
}

/// The entities `field` names: an id, a name, or `tag:<tag>` for every entity with that tag,
/// in id order, each once.
fn entities_param(
    world: &World,
    p: &Params<'_>,
    field: &str,
) -> Result<Vec<EntityId>, CommandError> {
    if let Some(Value::String(s)) = p.value(field)
        && let Some(tag) = s.strip_prefix(TAG_PREFIX)
    {
        let found: Vec<EntityId> = world
            .entities()
            .filter(|e| e.has_tag(tag))
            .map(|e| e.id)
            .collect();
        if found.is_empty() {
            return Err(failed(format!(
                "`{field}`: no entity has the tag \"{}\"",
                excerpt(tag)
            )));
        }
        return Ok(found);
    }
    let id = p
        .entity_named(field, world)?
        .ok_or_else(|| bad(format!("missing `{field}` (an id, a name or `tag:<tag>`)")))?;
    Ok(vec![id])
}

/// The `jobs` parameter when given: a list of work names, none twice, at most
/// [`WORKER_JOBS_MAX`].
fn jobs_param(p: &Params<'_>) -> Result<Option<Vec<String>>, CommandError> {
    let Some(v) = p.value("jobs") else {
        return Ok(None);
    };
    let Some(items) = v.as_array() else {
        return Err(bad(format!(
            "`jobs` must be a list of work names, [\"dig\", ...]; got {}",
            kind_of(v)
        )));
    };
    if items.len() > WORKER_JOBS_MAX {
        return Err(bad(format!(
            "`jobs` lists {} kinds; give at most {WORKER_JOBS_MAX}",
            items.len()
        )));
    }
    let mut jobs = Vec::new();
    for item in items {
        let Some(job) = item.as_str() else {
            return Err(bad(format!(
                "`jobs` holds {}; give the names of kinds of work, [\"dig\", ...]",
                excerpt(&item.to_string())
            )));
        };
        if !is_kind_name(job) {
            return Err(bad(format!(
                "`jobs` holds \"{}\"; a kind of work is 1 to {TASK_KIND_MAX_CHARS} of a-z, 0-9 \
                 and _ (nearest: \"{}\")",
                excerpt(job),
                nearest_kind(job)
            )));
        }
        if jobs.iter().any(|j| j == job) {
            return Err(bad(format!("`jobs` names \"{job}\" twice; give each once")));
        }
        jobs.push(job.to_string());
    }
    Ok(Some(jobs))
}

/// The task as the answers give it, with the entity it is on.
fn task_json(id: EntityId, name: &str, task: &Task) -> Value {
    json!({
        "id": id.0,
        "name": name,
        "kind": task.kind,
        "duration_s": task.duration_s,
        "repeat": task.repeat,
        "slots": task.slots,
    })
}

/// Stores `task` on the entity and validates it as it stands.
fn store(edit: &mut Edit<'_>, id: EntityId, task: Task) -> Result<Value, CommandError> {
    edit.world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?
        .set_component(Component::Task(task.clone()));
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    entity
        .validate()
        .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", entity.name)))?;
    Ok(task_json(id, &entity.name, &task))
}

/// The entity `p` names under `field`, with its name, when it carries a task.
fn tasked(edit: &Edit<'_>, p: &Params<'_>) -> Result<(EntityId, String, Task), CommandError> {
    let id = p
        .entity_named("entity", &edit.world)?
        .ok_or_else(|| bad("missing `entity` (id or name)"))?;
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    match entity.task() {
        Some(task) => Ok((id, entity.name.clone(), task.clone())),
        None => Err(failed(format!(
            "`entity` names entity {id} (\"{}\"), which has no `task` component; add one with \
             `task.add`",
            entity.name
        ))),
    }
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let ids = entities_param(&edit.world, &p, "entity")?;
    let task = Task {
        kind: kind_param(p)?,
        duration_s: number(p, "duration_s", 0.0, TASK_DURATION_MAX_S, " seconds")?
            .unwrap_or(TASK_DURATION_DEFAULT_S),
        repeat: p.bool("repeat")?.unwrap_or(false),
        slots: slots_param(p, 1)?,
    };
    let mut tasks = Vec::new();
    for id in ids {
        tasks.push(store(edit, id, task.clone())?);
    }
    Ok(json!({ "tasks": tasks }))
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, _, mut task) = tasked(edit, &p)?;
    if p.has("kind") {
        task.kind = kind_param(p)?;
    }
    if let Some(v) = number(p, "duration_s", 0.0, TASK_DURATION_MAX_S, " seconds")? {
        task.duration_s = v;
    }
    if let Some(v) = p.bool("repeat")? {
        task.repeat = v;
    }
    task.slots = slots_param(p, task.slots)?;
    store(edit, id, task).map(|task| json!({ "task": task }))
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, name, _) = tasked(edit, &p)?;
    // The task is on the entity, so the entity's only component is its task when it has one.
    let only = edit
        .world
        .entity(id)
        .is_some_and(|e| e.components.len() == 1);
    let target = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    target.remove_component("task");
    if only {
        edit.world.remove_entity(id);
    }
    Ok(json!({"removed": {"id": id.0, "name": name, "entity": only }}))
}

fn worker_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let ids = entities_param(&edit.world, &p, "entity")?;
    let jobs = jobs_param(&p)?;
    let reach_m = number(
        p,
        "reach_m",
        WORKER_REACH_MIN_M,
        WORKER_REACH_MAX_M,
        " metres",
    )?;
    if jobs.is_none() && reach_m.is_none() {
        return Err(bad("give `jobs`, `reach_m` or both"));
    }
    // Every character is checked before any is changed: a list by tag names them all or none.
    for &id in &ids {
        let entity = edit
            .world
            .entity(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        if entity.character().is_none() {
            return Err(bad(format!(
                "`entity` names entity {id} (\"{}\"), which is not a character; a worker is a \
                 character that does tasks",
                entity.name
            )));
        }
    }
    let mut workers = Vec::new();
    for id in ids {
        let name = edit
            .world
            .entity(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?
            .name
            .clone();
        let mut worker = edit
            .world
            .entity(id)
            .and_then(Entity::worker)
            .cloned()
            .unwrap_or_default();
        if let Some(jobs) = &jobs {
            worker.jobs = jobs.clone();
        }
        if let Some(reach_m) = reach_m {
            worker.reach_m = reach_m;
        }
        edit.world
            .entity_mut(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?
            .set_component(Component::Worker(worker.clone()));
        let entity = edit
            .world
            .entity(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        entity
            .validate()
            .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", entity.name)))?;
        workers.push(json!({
            "id": id.0,
            "name": name,
            "jobs": worker.jobs,
            "reach_m": worker.reach_m,
        }));
    }
    Ok(json!({ "workers": workers }))
}

fn inspect(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let sim = session.live();
    // `tag:<tag>` names every entity with the tag; anything else is one entity.
    let tag = p
        .value("entity")
        .and_then(|v| v.as_str())
        .and_then(|s| s.strip_prefix(TAG_PREFIX));
    let wanted = if tag.is_some() {
        None
    } else {
        p.entity_named("entity", world)?
    };
    let mut tasks = Vec::new();
    for entity in world.entities().filter(|e| e.task().is_some()) {
        if let Some(tag) = tag {
            if !entity.has_tag(tag) {
                continue;
            }
        } else if wanted.is_some_and(|id| id != entity.id) {
            continue;
        }
        let Some(task) = entity.task() else {
            continue;
        };
        let held_by: Vec<Value> = sim
            .map(|s| {
                s.task_minds()
                    .filter(|(_, held)| held.target == entity.id)
                    .map(|(who, held)| {
                        let name = world.entity(who).map(|e| e.name.as_str());
                        json!({
                            "id": who.0,
                            "name": name,
                            "working": held.is_working(),
                            "progress": held.progress(s.tick()),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        tasks.push(json!({
            "id": entity.id.0,
            "name": entity.name,
            "kind": task.kind,
            "duration_s": task.duration_s,
            "repeat": task.repeat,
            "slots": task.slots,
            "position": entity.position,
            "done": sim.is_some_and(|s| s.is_task_done(entity.id)),
            "stalled_until": sim.and_then(|s| s.task_stalled_until(entity.id)),
            "held_by": held_by,
        }));
    }
    if (wanted.is_some() || tag.is_some()) && tasks.is_empty() {
        let named = p
            .value("entity")
            .map_or_else(String::new, |v| v.to_string());
        return Err(failed(format!(
            "`entity` {named}: no entity with a `task` component is named"
        )));
    }
    Ok(json!({ "tasks": tasks, "playing": sim.is_some() }))
}
