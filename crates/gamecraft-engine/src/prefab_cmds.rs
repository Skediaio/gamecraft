//! Prefabs: `prefab.add`, `prefab.set`, `prefab.remove`, `prefab.spawn`, `prefab.list`
//! (`docs/design/journal.md`, *Prefabs*).
//!
//! `prefab.spawn` places its instance by `position`, by `at` (with an `offset_m`) or by
//! `span`, a deck between two ground points (`span.rs`); a `scale` applies to the instance
//! and its children.
//!
//! A prefab is an entity described once (components and children) and placed many times;
//! each instance takes the prefab's components with its overrides replacing those of the same
//! type. `prefab.spawn` is a World command, so it works on a running world too: the game
//! master's "drop a squad here".

use crate::entity_cmds::{
    at_param, offset_param, placement, position_param, span_alone, span_param,
};
use crate::error::{CommandError, bad, failed};
use crate::params::{Params, component};
use crate::session::{Edit, Handler, Registration, Session};
use crate::span::Measured;
use crate::spec::{CommandSpec, ParamType as T, kind_of, nearest, param, spec};
use gamecraft_math::Orientation;
use gamecraft_world::{Component, Prefab, PrefabChild, Scale, Spawn, World};
use serde_json::{Map, Value, json};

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
        spec: spawn_spec,
        handler: Handler::World(spawn),
    },
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
];

/// The keys of one child in `children`.
const CHILD_KEYS: [&str; 5] = ["name", "offset", "rotation_y_deg", "prefab", "components"];

const COMPONENTS_DOC: &str = "Components as in the file format, at most one of each type \
    ({\"type\": \"shape\", ...}, {\"type\": \"character\", ...}, ...); fields left out take \
    their defaults.";

const CHILDREN_DOC: &str = "Entities placed with every instance, relative to it, at most 64: \
    [{\"name\": \"\", \"offset\": [x, y, z] (metres in the parent's frame: -Z its forward, +X \
    its right), \"rotation_y_deg\": 0, \"prefab\": \"id\" (optional: the child is itself an \
    instance of that prefab, its components are overrides; at most 8 levels deep), \
    \"components\": [...]}]. Each becomes an entity of its own with the instance as its `parent`: \
    it moves with it (entity.set) and is removed with it. The file does not store children: \
    they are placed from the prefab again when the world is read, and only a child changed \
    (entity.set) or removed (entity.remove) is written, as a change of its instance.";

const PREFAB_DOC: &str = "{id, name, components: [...], children: [{name, offset, \
    rotation_y_deg, prefab?, components}], instances: [ids], instance_count}";

/// The components of the list parameter `name` (`components[2]` in errors).
fn components(p: Params<'_>, name: &str) -> Result<Option<Vec<Component>>, CommandError> {
    let Some(list) = p.value(name).and_then(Value::as_array) else {
        return Ok(None);
    };
    list.iter()
        .enumerate()
        .map(|(i, v)| component(v, &format!("{name}[{i}]")))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// A number of a child, `children[i].<key>`.
fn number(v: &Value, at: &str) -> Result<f64, CommandError> {
    v.as_f64()
        .ok_or_else(|| bad(format!("`{at}` must be a number, got {}", kind_of(v))))
}

/// The children of the `children` parameter.
fn children(p: Params<'_>) -> Result<Option<Vec<PrefabChild>>, CommandError> {
    let Some(list) = p.value("children").and_then(Value::as_array) else {
        return Ok(None);
    };
    let mut out = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let at = format!("children[{i}]");
        let Some(object) = v.as_object() else {
            return Err(bad(format!(
                "`{at}` must be an object {{\"offset\": [x, y, z], \"components\": [...]}}, \
                 got {}",
                kind_of(v)
            )));
        };
        if let Some(key) = object.keys().find(|k| !CHILD_KEYS.contains(&k.as_str())) {
            let hint = nearest(key, CHILD_KEYS.into_iter())
                .map(|n| format!("; did you mean `{n}`?"))
                .unwrap_or_default();
            return Err(bad(format!(
                "`{at}` has an unknown key `{}`; a child takes {}{hint}",
                crate::spec::excerpt(key),
                CHILD_KEYS.join(", ")
            )));
        }
        let name = match object.get("name") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(other) => {
                return Err(bad(format!(
                    "`{at}.name` must be a string, got {}",
                    kind_of(other)
                )));
            }
        };
        let offset = match object.get("offset") {
            None | Some(Value::Null) => [0.0; 3],
            Some(Value::Array(xyz)) if xyz.len() == 3 => {
                let mut o = [0.0; 3];
                for (slot, (axis, v)) in o.iter_mut().zip(xyz.iter().enumerate()) {
                    *slot = number(v, &format!("{at}.offset[{axis}]"))?;
                }
                o
            }
            Some(other) => {
                return Err(bad(format!(
                    "`{at}.offset` must be [x, y, z] in metres, got {}",
                    kind_of(other)
                )));
            }
        };
        let rotation_y_deg = match object.get("rotation_y_deg") {
            None | Some(Value::Null) => 0.0,
            Some(v) => number(v, &format!("{at}.rotation_y_deg"))?,
        };
        let components = match object.get("components") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(list)) => list
                .iter()
                .enumerate()
                .map(|(j, c)| component(c, &format!("{at}.components[{j}]")))
                .collect::<Result<Vec<_>, _>>()?,
            Some(other) => {
                return Err(bad(format!(
                    "`{at}.components` must be an array of components, got {}",
                    kind_of(other)
                )));
            }
        };
        let prefab = match object.get("prefab") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(other) => {
                return Err(bad(format!(
                    "`{at}.prefab` must be the id of a prefab (a string), got {}",
                    kind_of(other)
                )));
            }
        };
        out.push(PrefabChild {
            name,
            offset,
            rotation_y_deg,
            prefab,
            components,
        });
    }
    Ok(Some(out))
}

/// The required `id` of a prefab.
pub(crate) fn prefab_id<'a>(p: Params<'a>, key: &str) -> Result<&'a str, CommandError> {
    p.str(key)?.ok_or_else(|| bad(format!("missing `{key}`")))
}

fn add_spec() -> CommandSpec {
    spec(
        "prefab.add",
        "Add Prefab",
        "Describes an entity once, to place many times with prefab.spawn: components, and \
         children placed relative to each instance. The id must be new; prefab.set changes a \
         prefab.",
        vec![
            param(
                "id",
                T::String,
                "Its id, unique among the prefabs, at most 200 characters.",
            )
            .required(),
            param(
                "name",
                T::String,
                "The name an instance gets when spawned without one.",
            )
            .default(json!("")),
            param("components", T::Array, COMPONENTS_DOC).default(json!([])),
            param("children", T::Array, CHILDREN_DOC).default(json!([])),
        ],
        "{id}",
        json!({
            "id": "lamp-post",
            "name": "Lamp post",
            "components": [{"type": "tags", "tags": ["lamp"]}],
            "children": [
                {"name": "Post", "components": [{"type": "shape", "kind": "cylinder", "size": [0.2, 3, 0.2]}]},
                {"name": "Lamp", "offset": [0, 3, 0], "components": [{"type": "light", "intensity_cd": 300, "range_m": 15}]}
            ]
        }),
    )
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = prefab_id(p, "id")?;
    if edit.world.prefab(id).is_some() {
        return Err(failed(format!(
            "a prefab with the id \"{id}\" exists; change it with prefab.set, or give another id"
        )));
    }
    let prefab = Prefab {
        id: id.to_string(),
        name: p.str("name")?.unwrap_or("").to_string(),
        components: components(p, "components")?.unwrap_or_default(),
        children: children(p)?.unwrap_or_default(),
    };
    edit.world
        .put_prefab(prefab)
        .map_err(|e| bad(e.to_string()))?;
    Ok(json!({"id": id}))
}

fn set_spec() -> CommandSpec {
    spec(
        "prefab.set",
        "Edit Prefab",
        "Changes a prefab; only the fields given change, each replaced as a whole. Its \
         instances change with it: each keeps its overrides and takes the rest from the new \
         prefab. Their children follow the same rule, child by child in the prefab's order: a \
         child keeps what was edited in it and takes the rest from the new prefab child; a \
         child the prefab no longer has is removed unless it was edited or has entities of its \
         own below it (then it stays, as an entity of its own); a child the prefab gained is \
         placed in every instance; a child removed from an instance stays removed.",
        vec![
            param("id", T::String, "The prefab's id.").required(),
            param("name", T::String, "Its new name."),
            param("components", T::Array, COMPONENTS_DOC),
            param("children", T::Array, CHILDREN_DOC),
        ],
        "{id, instances: [ids]}: the entities that changed with it",
        json!({"id": "marker", "components": [{"type": "shape", "kind": "cylinder", "size": [0.5, 2, 0.5], "color": [0.9, 0.2, 0.1]}]}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = prefab_id(p, "id")?;
    let mut prefab = edit
        .world
        .prefab(id)
        .cloned()
        .ok_or_else(|| unknown(&edit.world, id))?;
    if let Some(name) = p.str("name")? {
        prefab.name = name.to_string();
    }
    if let Some(list) = components(p, "components")? {
        prefab.components = list;
    }
    if let Some(list) = children(p)? {
        prefab.children = list;
    }
    edit.world
        .put_prefab(prefab)
        .map_err(|e| bad(e.to_string()))?;
    let instances: Vec<u64> = edit
        .world
        .prefab_instances(id)
        .iter()
        .map(|i| i.0)
        .collect();
    Ok(json!({"id": id, "instances": instances}))
}

/// The error for a prefab id that names none.
pub(crate) fn unknown(world: &World, id: &str) -> CommandError {
    let ids: Vec<&str> = world.prefabs.iter().map(|p| p.id.as_str()).collect();
    let hint = nearest(id, ids.iter().copied())
        .map(|n| format!("; did you mean \"{n}\"?"))
        .unwrap_or_default();
    if ids.is_empty() {
        failed(format!(
            "no prefab has the id \"{}\"; the world has no prefabs (add one with prefab.add)",
            crate::spec::excerpt(id)
        ))
    } else {
        failed(format!(
            "no prefab has the id \"{}\"; prefab.list lists them{hint}",
            crate::spec::excerpt(id)
        ))
    }
}

fn remove_spec() -> CommandSpec {
    spec(
        "prefab.remove",
        "Remove Prefab",
        "Removes a prefab. Refused while entities are placed from it (the error names them): \
         remove those first.",
        vec![param("id", T::String, "The prefab's id.").required()],
        "null",
        json!({"id": "marker"}),
    )
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = prefab_id(p, "id")?;
    if edit.world.prefab(id).is_none() {
        return Err(unknown(&edit.world, id));
    }
    edit.world.remove_prefab(id).map_err(failed)?;
    Ok(Value::Null)
}

fn spawn_spec() -> CommandSpec {
    spec(
        "prefab.spawn",
        "Spawn Prefab",
        "Places a prefab: an entity that refers to it, with the prefab's components and \
         `overrides` replacing those of the same type, and its children placed relative to it \
         (each an entity with the instance as `parent`, at the instance's scale). Give \
         `position`, `at` or `span`. Works on a running world too: what is spawned takes part \
         from the next tick.",
        vec![
            param("prefab", T::String, "The prefab's id.").required(),
            position_param(),
            at_param(),
            offset_param(),
            param(
                "rotation_y_deg",
                T::Number,
                "Turn about +Y, counter-clockwise seen from above; 0 faces north (-Z). Applied \
                 first, then `pitch_deg`, then `roll_deg`. The children turn with it.",
            )
            .unit("deg")
            .default(json!(0)),
            crate::entity_cmds::pitch_param(Some(json!(0))),
            crate::entity_cmds::roll_param(Some(json!(0))),
            param("scale", T::Scale, &crate::entity_cmds::scale_param_doc()).default(json!(1)),
            span_param(),
            param(
                "name",
                T::String,
                "The instance's name; the prefab's name when left out.",
            ),
            crate::entity_cmds::layer_param("The layer of the instance and its children."),
            param(
                "overrides",
                T::Array,
                "Components that replace the prefab's of the same type (or add a type it lacks), \
                 at most one of each type, as in the file format.",
            )
            .default(json!([])),
            param(
                "if_fits",
                T::Boolean,
                "Place it only where query.placement says it may stand, as it is placed here \
                 (turned, scaled, with its overrides), its base on top of a kerb it \
                 stands on (`position` of the answer); else an error that says why, and nothing \
                 changes. Not with `span`.",
            )
            .default(json!(false)),
            crate::arrivals::who_param(),
        ],
        "{id, children: [ids], position, span?, warnings?}: with `span`, what it placed, as \
         entity.add says; `warnings` when a part names a material nothing gives",
        json!({"prefab": "marker", "at": [4, 4], "name": "Marker 1", "overrides": [{"type": "tags", "tags": ["marker", "first"]}]}),
    )
}

fn spawn(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let id = prefab_id(p, "prefab")?;
    let prefab = edit
        .world
        .prefab(id)
        .ok_or_else(|| unknown(&edit.world, id))?
        .clone();
    let (mut position, orientation, scale, span) = if p.has("span") {
        span_alone(&p, "instance")?;
        let measured = edit.world.prefab_box(&prefab).map(Measured::of_box);
        let crate::span::Span {
            position,
            rotation_y_deg,
            scale,
            report,
        } = crate::span::span(
            edit,
            &p,
            measured,
            &format!("prefab \"{id}\""),
            "has nothing to measure its length from (no shape, and no model whose asset has \
             bounds)",
        )?;
        (
            position,
            Orientation::yaw(rotation_y_deg),
            scale,
            Some(report),
        )
    } else {
        (
            placement(edit, &p)?
                .ok_or_else(|| bad("missing `position` or `at` (or `span`, a deck between two ground points); give one of them"))?,
            crate::entity_cmds::new_orientation(&p)?.unwrap_or_default(),
            crate::entity_cmds::scale_of(&p)?.unwrap_or(Scale::ONE),
            None,
        )
    };
    let mut spawn = Spawn {
        name: p.str("name")?.map(str::to_string),
        position,
        rotation_y_deg: orientation.yaw_deg,
        pitch_deg: orientation.pitch_deg,
        roll_deg: orientation.roll_deg,
        scale,
        overrides: components(p, "overrides")?.unwrap_or_default(),
        layer: crate::entity_cmds::layer_of(p)?.flatten(),
    };
    if p.bool("if_fits")?.unwrap_or(false) {
        if span.is_some() {
            return Err(bad(
                "`if_fits` does not go with `span`: a deck between two points of the ground is \
                 not placed on the ground under it; leave one of them out",
            ));
        }
        let found = edit.session.placement(id, spawn.clone())?;
        if let Some(refusal) = found.refusal {
            return Err(failed(format!(
                "`{id}` cannot stand at [{:.2}, {:.2}, {:.2}]: {}",
                position[0],
                position[1],
                position[2],
                crate::placement_cmds::said(edit.before, &refusal)
            )));
        }
        // On top of a kerb it stands on.
        position = found.position;
        spawn.position = position;
    }
    let who = crate::felling_cmds::cutter(&p, edit)?;
    let spawned = edit
        .world
        .spawn_prefab(id, spawn)
        .map_err(|e| bad(e.to_string()))?;
    edit.arrived(spawned.id, spawned.children.clone(), who)?;
    let mut out = Map::new();
    out.insert("id".into(), json!(spawned.id.0));
    out.insert(
        "children".into(),
        json!(spawned.children.iter().map(|c| c.0).collect::<Vec<_>>()),
    );
    out.insert("position".into(), json!(position));
    if let Some(report) = span {
        out.insert("span".into(), report);
    }
    crate::material_cmds::warn_of_unknown(&edit.world, spawned.id, &mut out);
    Ok(Value::Object(out))
}

fn list_spec() -> CommandSpec {
    spec(
        "prefab.list",
        "List Prefabs",
        "Every prefab of the current world (the running world while playing), in the order \
         given, with the entities placed from it.",
        vec![],
        &format!("{{prefabs: [{PREFAB_DOC}]}}"),
        json!({}),
    )
    .query()
}

/// A prefab as JSON, with its instances in `world`.
pub(crate) fn prefab_json(world: &World, prefab: &Prefab) -> Result<Value, CommandError> {
    let instances: Vec<u64> = world
        .prefab_instances(&prefab.id)
        .iter()
        .map(|i| i.0)
        .collect();
    let Value::Object(mut out) = serde_json::to_value(prefab).map_err(failed)? else {
        return Err(failed("a prefab is not an object"));
    };
    if !out.contains_key("children") {
        out.insert("children".into(), json!([]));
    }
    out.insert("instance_count".into(), json!(instances.len()));
    out.insert("instances".into(), json!(instances));
    Ok(Value::Object(out))
}

fn list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let prefabs = world
        .prefabs
        .iter()
        .map(|prefab| prefab_json(world, prefab))
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = Map::new();
    out.insert("prefabs".into(), Value::Array(prefabs));
    Ok(Value::Object(out))
}
