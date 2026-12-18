//! Teams that act together (`docs/design/ai.md`, *Teams*): `team.add` (a squad of one side:
//! a leader, its members and a spacing, with what a member's knowledge of an enemy is worth to
//! the others, the step of their bounding overwatch and when a contact is reported again),
//! `team.set`, `team.remove` and `team.inspect` (who leads now, who is there, and the
//! overwatch while playing). The simulation makes the members act (`gamecraft_sim::teams`);
//! these commands keep the data.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, param, spec};
use gamecraft_sim::DT;
use gamecraft_sim::behaviour::team_of;
use gamecraft_sim::{Overwatch, WAIT_MAX_S, WaitingFor};
use gamecraft_world::limits::{
    BEHAVIOUR_TIME_MAX_S, TEAM_BOUND_MIN_S, TEAM_MEMBERS_MAX, TEAM_REPORT_EVERY_MIN_S,
    TEAM_REPORT_MOVED_MAX_M, TEAM_REPORT_MOVED_MIN_M, TEAM_SPACING_MAX_M, TEAM_SPACING_MIN_M,
};
use gamecraft_world::{
    Behaviour, Component, Entity, EntityDraft, EntityId, Formation, Team, World,
};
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
        spec: inspect_spec,
        handler: Handler::Query(inspect),
    },
];

/// The tag prefix that names every character with a tag, as `ai.set` and `gm.order` take it.
const TAG_PREFIX: &str = "tag:";

/// The tag that marks the player's own character in the data (`docs/agent.md`): no team
/// command gives it a behaviour.
const PLAYER_TAG: &str = "player";

/// The members of `team` that get no behaviour from a team command (2026-12-06): the leader
/// the command names or keeps (`leader`), which leads by its own input with a behaviour or
/// without (given a default one, its behaviour would decide over its player's input from the
/// next tick: a player made the leader of its fire team turned and fired without any input),
/// and a character a person or an agent drives: one tagged `player`, or while playing one an
/// input is stored for (`sim.input`) or that is taken over.
fn gets_no_behaviour(edit: &Edit<'_>, team: &Team, leader: Option<EntityId>) -> Vec<EntityId> {
    team.members
        .iter()
        .copied()
        .filter(|&m| {
            leader == Some(m)
                || edit.world.entity(m).is_some_and(|e| e.has_tag(PLAYER_TAG))
                || edit
                    .simulation()
                    .is_some_and(|sim| sim.input(m).is_some() || sim.is_taken_over(m))
        })
        .collect()
}

fn add_spec() -> CommandSpec {
    spec(
        "team.add",
        "Add Team",
        "Makes a squad that acts together (`design/ai.md`, *Teams*): a new entity with a \
         `team` component naming its members. Out of contact the members keep their places \
         behind their leader in the `formation` (a file, a wedge or a line abreast, each \
         `spacing_m` from the next), over the navigation mesh when their behaviour asks for it, \
         and the leader waits for a follower that falls more than 15 m behind its place until it \
         is within 5 m, for at most 30 s; what one member knows of an enemy is told to the \
         others `share_delay_s` after it knew it, less `share_loss`; in contact the squad \
         bounds: one half moves from cover to cover while the other holds and fires, swapping \
         every `bound_s`. A member reports what it sees of a new enemy at once, and again when \
         an enemy moved `report_moved_m` from where it was reported, the count changed or it \
         went down (`report_down`): at most once every `report_every_s`, so a reader is not \
         flooded. Every member is a \
         character of one side (its behaviour's `team` or a `team:<tag>`), in no other team; a \
         member without a behaviour gets one with the defaults, except the leader given \
         (`leader`: it leads by its own input, with a behaviour or without, and its side may \
         be left out) and a character a person or an agent drives: one tagged `player`, or \
         one an agent drives while playing (an input stored by sim.input, or taken over). \
         `leader` leads while it is there and standing (left out: the first member, which \
         gets a behaviour as any member); else the next member by id does. A member that is a \
         guard keeps its post when the team forms up. In team.set the leader is never given \
         one. Works on the running world as on the document.",
        vec![
            param(
                "name",
                T::String,
                "The team's name, at most 200 characters. Default \"Team\".",
            ),
            param(
                "members",
                T::Array,
                "The members: each a character's id or name, or `tag:<tag>` for every character \
                 with that tag; 1 to 32, none twice. The leader first.",
            )
            .required(),
            param(
                "leader",
                T::Entity,
                "Who leads: one of `members`. Given, it gets no behaviour when it has none (it \
                 leads by its own input, a player's). Default the first, which gets one as any \
                 member.",
            ),
            param(
                "spacing_m",
                T::Number,
                "How far each follower keeps behind the one in front of it, 1 to 100. Default 3.",
            )
            .unit("m"),
            param(
                "share_delay_s",
                T::Number,
                "Seconds after a member first knew an enemy before the others are told, 0 to \
                 3600. Default 2.",
            )
            .unit("s"),
            param(
                "share_loss",
                T::Number,
                "What a told knowledge loses against the member that knows it, 0 to 1 (0.2: \
                 told at 80 %). Default 0.2.",
            ),
            param(
                "bound_s",
                T::Number,
                "The step of the bounding overwatch: seconds one half moves while the other \
                 holds, before they swap, 1 to 3600. Default 20.",
            )
            .unit("s"),
            param(
                "report_moved_m",
                T::Number,
                "How far from where it was reported an enemy must stand for a member to report \
                 it again (`design/ai.md`, *Reporting what was seen*), 1 to 1000. Default 50.",
            )
            .unit("m"),
            param(
                "report_every_s",
                T::Number,
                "The least time between two reports of the team, 0.1 to 3600: a move, a changed \
                 count or an enemy down is said when it is up; a new enemy does not wait. \
                 Default 5.",
            )
            .unit("s"),
            param(
                "report_down",
                T::Boolean,
                "Whether a member reports that an enemy the team reported went down. Default \
                 true.",
            ),
            param(
                "formation",
                T::String,
                "The shape the followers keep out of contact (`design/ai.md`, *Formations*): \
                 \"file\" (each behind the one in front of it), \"wedge\" (in pairs behind the \
                 leader, a spacing farther back and out each) or \"line\" (in pairs beside the \
                 leader); \"column\" is the file. Default \"file\".",
            ),
            param(
                "at",
                T::Point2,
                "Where the team's own entity stands on the ground, [x, z]. Default where the \
                 leader stands.",
            )
            .unit("m"),
        ],
        "{team: {id, name, leader, members, spacing_m, share_delay_s, share_loss, bound_s, \
        report_moved_m?, report_every_s?, report_down?, formation, behaviours_given?}} (the \
        numbers of the reports as given, when they differ from the defaults)",
        json!({"name": "Squad", "members": ["Scout"], "formation": "wedge"}),
    )
}

fn set_spec() -> CommandSpec {
    spec(
        "team.set",
        "Set Team",
        "Changes a team (`design/ai.md`, *Teams*): only the fields given change; `members` \
         replaces the list and `leader` must then be among the new members. The same rules as \
         `team.add`. Works on the running world as on the document.",
        vec![
            param("team", T::Entity, "The team: its entity's id or name.").required(),
            param("name", T::String, "Its new name, at most 200 characters."),
            param(
                "members",
                T::Array,
                "The members, as `team.add` takes them: the whole list again.",
            ),
            param(
                "leader",
                T::Entity,
                "Who leads: one of its members, or null for the first (left out: as it is).",
            ),
            param(
                "spacing_m",
                T::Number,
                "The spacing behind the leader, 1 to 100.",
            )
            .unit("m"),
            param(
                "share_delay_s",
                T::Number,
                "Seconds before the others are told, 0 to 3600.",
            )
            .unit("s"),
            param(
                "share_loss",
                T::Number,
                "What a told knowledge loses, 0 to 1.",
            ),
            param(
                "bound_s",
                T::Number,
                "The step of the bounding overwatch, 1 to 3600.",
            )
            .unit("s"),
            param(
                "report_moved_m",
                T::Number,
                "How far from where it was reported an enemy must stand to be reported again, 1 \
                 to 1000.",
            )
            .unit("m"),
            param(
                "report_every_s",
                T::Number,
                "The least time between two reports of the team, 0.1 to 3600.",
            )
            .unit("s"),
            param(
                "report_down",
                T::Boolean,
                "Whether an enemy the team reported going down is reported.",
            ),
            param(
                "formation",
                T::String,
                "The shape the followers keep out of contact, as `team.add` takes it.",
            ),
        ],
        "{team: {id, name, leader, members, spacing_m, share_delay_s, share_loss, bound_s, \
        report_moved_m?, report_every_s?, report_down?, formation, behaviours_given?}} (the \
        numbers of the reports as the team has them, when they differ from the defaults)",
        json!({"team": "Section", "spacing_m": 4, "formation": "line"}),
    )
}

fn remove_spec() -> CommandSpec {
    spec(
        "team.remove",
        "Remove Team",
        "Removes a team: its `team` component, and its entity when it carries nothing else. \
         The members stay where they are, each on its own behaviour again.",
        vec![param("team", T::Entity, "The team: its entity's id or name.").required()],
        "{removed: {id, name, entity (whether the team's own entity was removed too)}}",
        json!({"team": "Section"}),
    )
}

fn inspect_spec() -> CommandSpec {
    spec(
        "team.inspect",
        "Inspect Team",
        "The teams of the world (`design/ai.md`, *Teams*): their data, who leads now (the \
         leader named while it is there and standing, else the next member by id), every \
         member with whether it is there, down or taken over, its rank in the formation and \
         its half, and, while playing, whether the team is in contact, its bounding overwatch \
         (taking cover, or the step, the seconds left and which half moves) and the follower \
         its leader waits for (`waiting_for`: which member, since which tick and how many \
         seconds it waits at most). One team with `team`, every team without.",
        vec![param(
            "team",
            T::Entity,
            "The team: its entity's id or name.",
        )],
        "{teams: [{id, name, leader, leading, members: [{id, name, present, down, taken_over, \
         role, rank, half}], missing, spacing_m, share_delay_s, share_loss, bound_s, \
         report_moved_m, report_every_s, report_down, formation, playing, contact, overwatch, \
         waiting_for}]}",
        json!({"team": "Section"}),
    )
    .query()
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

/// The characters `members` names: an id, a name, or `tag:<tag>` for every character with
/// that tag, each once, in the order named; at most [`TEAM_MEMBERS_MAX`].
fn members_param(world: &World, p: &Params<'_>) -> Result<Vec<EntityId>, CommandError> {
    let Some(items) = p.value("members") else {
        return Ok(Vec::new());
    };
    let items = items
        .as_array()
        .ok_or_else(|| bad("`members` must be a list: [id or name, `tag:<tag>`, ...]"))?;
    if items.is_empty() || items.len() > TEAM_MEMBERS_MAX {
        return Err(bad(format!(
            "`members` lists {} references; give 1 to {TEAM_MEMBERS_MAX}",
            items.len()
        )));
    }
    let mut out = Vec::new();
    for item in items {
        let reference = match item {
            Value::Number(n) => n.as_u64().map(|n| n.to_string()).ok_or_else(|| {
                bad(format!(
                    "`members` holds {}; an id is a whole number from 1",
                    excerpt(&item.to_string())
                ))
            })?,
            Value::String(s) => s.clone(),
            other => {
                return Err(bad(format!(
                    "`members` holds {}; give a character's id or name, `tag:<tag>`, or a list \
                     of these",
                    excerpt(&other.to_string())
                )));
            }
        };
        if let Some(tag) = reference.strip_prefix(TAG_PREFIX) {
            let found: Vec<EntityId> = world
                .entities()
                .filter(|e| e.character().is_some() && e.has_tag(tag))
                .map(|e| e.id)
                .collect();
            if found.is_empty() {
                return Err(failed(format!(
                    "`members`: no character has the tag \"{}\"",
                    excerpt(tag)
                )));
            }
            for id in found {
                push_member(world, &mut out, id, &reference)?;
            }
            if out.len() > TEAM_MEMBERS_MAX {
                return Err(bad(format!(
                    "`members` lists {} characters; give 1 to {TEAM_MEMBERS_MAX}",
                    out.len()
                )));
            }
            continue;
        }
        let id = match world.find(&reference) {
            Ok(id) => id,
            Err(e) => return Err(failed(format!("`members`: {e}"))),
        };
        push_member(world, &mut out, id, &reference)?;
        if out.len() > TEAM_MEMBERS_MAX {
            return Err(bad(format!(
                "`members` lists {} characters; give 1 to {TEAM_MEMBERS_MAX}",
                out.len()
            )));
        }
    }
    Ok(out)
}

/// Adds `id` to the members named so far, once: a character named twice is a mistake the
/// command names rather than silently dropping.
fn push_member(
    world: &World,
    out: &mut Vec<EntityId>,
    id: EntityId,
    reference: &str,
) -> Result<(), CommandError> {
    if out.contains(&id) {
        let name = world
            .entity(id)
            .map_or_else(|| id.to_string(), |e| e.name.clone());
        return Err(bad(format!(
            "`members` names character {} (\"{}\") twice, as \"{reference}\"; give each once",
            id.0, name
        )));
    }
    out.push(id);
    Ok(())
}

/// Checks the members of a team in `world`: each is a character, all are of one side (the
/// leader's), and none is in another team (`except`).
fn check_members(
    world: &World,
    members: &[EntityId],
    leader: EntityId,
    except: Option<EntityId>,
) -> Result<(), CommandError> {
    for &id in members {
        let e = world
            .entity(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        if e.character().is_none() {
            return Err(bad(format!(
                "`members` names entity {} (\"{}\"), which is not a character; a team is made of \
                 characters",
                e.id, e.name
            )));
        }
    }
    // One side for the team: the leader's, else (a leader without one: a player, driven by
    // its own input) the first member's that has one. The leader itself is not held to it.
    let side = world.entity(leader).and_then(team_of).or_else(|| {
        members
            .iter()
            .find_map(|&id| world.entity(id).and_then(team_of))
    });
    if let Some(wrong) = members.iter().filter(|&&id| id != leader).find_map(|&id| {
        world
            .entity(id)
            .filter(|e| team_of(e) != side)
            .map(|e| (e.id, e.name.clone()))
    }) {
        return Err(bad(format!(
            "`members` names entity {} (\"{}\"), which is not of the leader's side; a team acts \
             together on one side (the behaviour's `team` or a `team:<tag>`)",
            wrong.0, wrong.1
        )));
    }
    for &id in members {
        let Some(e) = world.entity(id) else {
            continue;
        };
        if let Some((other, _)) = world
            .entities()
            .filter_map(|t| t.team().map(|team| (t, team)))
            .find(|(t, team)| Some(t.id) != except && team.members.contains(&id))
        {
            return Err(bad(format!(
                "`members` names entity {} (\"{}\"), which is already in team {} (\"{}\"); \
                 remove it there first",
                e.id, e.name, other.id, other.name
            )));
        }
    }
    Ok(())
}

/// A member without a behaviour gets one with the defaults; returns whether it was added.
fn give_behaviour(entity: &mut Entity) -> bool {
    if entity.behaviour().is_some() {
        return false;
    }
    entity.set_component(Component::Behaviour(Behaviour::default()));
    true
}

/// The numbers of a team as a command was given them: `None` for the ones left out.
#[derive(Default)]
struct Numbers {
    spacing_m: Option<f64>,
    share_delay_s: Option<f64>,
    share_loss: Option<f64>,
    bound_s: Option<f64>,
    report_moved_m: Option<f64>,
    report_every_s: Option<f64>,
    report_down: Option<bool>,
    formation: Option<Formation>,
}

/// The numbers of a team the parameters give, each within its range or an error naming it.
fn numbers(p: Params<'_>) -> Result<Numbers, CommandError> {
    Ok(Numbers {
        spacing_m: number(
            p,
            "spacing_m",
            TEAM_SPACING_MIN_M,
            TEAM_SPACING_MAX_M,
            " metres",
        )?,
        share_delay_s: number(p, "share_delay_s", 0.0, BEHAVIOUR_TIME_MAX_S, " seconds")?,
        share_loss: number(p, "share_loss", 0.0, 1.0, "")?,
        bound_s: number(
            p,
            "bound_s",
            TEAM_BOUND_MIN_S,
            BEHAVIOUR_TIME_MAX_S,
            " seconds",
        )?,
        report_moved_m: number(
            p,
            "report_moved_m",
            TEAM_REPORT_MOVED_MIN_M,
            TEAM_REPORT_MOVED_MAX_M,
            " metres",
        )?,
        report_every_s: number(
            p,
            "report_every_s",
            TEAM_REPORT_EVERY_MIN_S,
            BEHAVIOUR_TIME_MAX_S,
            " seconds",
        )?,
        report_down: p.bool("report_down")?,
        formation: match p.str("formation")? {
            Some(f) => Some(formation_named(f).ok_or_else(|| {
                bad(format!(
                    "`formation` is {}; it must be one of {}",
                    excerpt(f),
                    Formation::NAMES.join(", ")
                ))
            })?),
            None => None,
        },
    })
}

/// The formation of a name as a command takes it: as in JSON, and `column`, the game
/// master's word for the file (`gm.order`).
fn formation_named(name: &str) -> Option<Formation> {
    Formation::from_name(name).or_else(|| (name == "column").then_some(Formation::File))
}

/// Sets the numbers that were given.
fn set_numbers(team: &mut Team, given: &Numbers) {
    if let Some(v) = given.spacing_m {
        team.spacing_m = v;
    }
    if let Some(v) = given.share_delay_s {
        team.share_delay_s = v;
    }
    if let Some(v) = given.share_loss {
        team.share_loss = v;
    }
    if let Some(v) = given.bound_s {
        team.bound_s = v;
    }
    if let Some(v) = given.report_moved_m {
        team.report_moved_m = v;
    }
    if let Some(v) = given.report_every_s {
        team.report_every_s = v;
    }
    if let Some(v) = given.report_down {
        team.report_down = v;
    }
    if let Some(v) = given.formation {
        team.formation = v;
    }
}

/// The team as the answers give it, with how many members got a behaviour when any did.
fn team_json(entity: &Entity, team: &Team, given: u64) -> Value {
    let mut v = serde_json::to_value(team).unwrap_or_else(|_| json!({}));
    if let Some(object) = v.as_object_mut() {
        object.remove("type");
        object.insert("id".into(), json!(entity.id.0));
        object.insert("name".into(), json!(entity.name));
        object.insert("formation".into(), json!(team.formation.name()));
        if given > 0 {
            object.insert("behaviours_given".into(), json!(given));
        }
    }
    json!({ "team": v })
}

/// The team entity `p` names under `field`, with its component.
fn team_entity(world: &World, p: &Params<'_>, field: &str) -> Result<(Entity, Team), CommandError> {
    let id = p
        .entity_named(field, world)?
        .ok_or_else(|| bad(format!("missing `{field}` (id or name)")))?;
    let e = world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    let Some(team) = e.team() else {
        return Err(failed(format!(
            "`{field}` names entity {} (\"{}\"), which has no `team` component",
            e.id, e.name
        )));
    };
    Ok((e.clone(), team.clone()))
}

fn add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let members = members_param(&edit.world, &p)?;
    let named = p.entity_named("leader", &edit.world)?;
    let leader = match named {
        Some(id) => {
            if !members.contains(&id) {
                return Err(bad(format!(
                    "`leader` is entity {id}, which is not among `members`; give one of them or \
                     leave it out, and the first member leads"
                )));
            }
            id
        }
        None => members.first().copied().unwrap_or(EntityId(0)),
    };
    check_members(&edit.world, &members, leader, None)?;
    let given = numbers(p)?;
    let mut team = Team::of(members);
    team.leader = Some(leader);
    set_numbers(&mut team, &given);
    // Where the leader stands, when no place is given.
    let at = match crate::entity_cmds::placement(edit, &p)? {
        Some(position) => position,
        None => edit.world.entity(leader).map_or([0.0; 3], |e| e.position),
    };
    let name = p.str("name")?.unwrap_or("Team").to_string();
    let id = edit
        .world
        .add_entity(EntityDraft {
            name,
            position: at,
            components: vec![Component::Team(team.clone())],
            ..EntityDraft::default()
        })
        .map_err(|e| bad(e.to_string()))?;
    // A leader the data names gets none when it has none; left out, the first member leads
    // and gets one as any member does.
    let driven = gets_no_behaviour(edit, &team, named);
    let mut given = 0;
    for &m in &team.members {
        if driven.contains(&m) {
            continue;
        }
        if let Some(entity) = edit.world.entity_mut(m)
            && give_behaviour(entity)
        {
            given += 1;
        }
    }
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    entity
        .validate()
        .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", entity.name)))?;
    Ok(team_json(entity, &team, given))
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, mut team) = {
        let (entity, team) = team_entity(&edit.world, &p, "team")?;
        (entity.id, team)
    };
    let new_members = members_param(&edit.world, &p)?;
    if !new_members.is_empty() {
        team.members = new_members;
    }
    match p.is_null("leader") {
        true => team.leader = None,
        _ => {
            if let Some(leader) = p.entity_named("leader", &edit.world)? {
                if !team.members.contains(&leader) {
                    return Err(bad(format!(
                        "`leader` is entity {leader}, which is not among the members; give one \
                         of them or leave it out"
                    )));
                }
                team.leader = Some(leader);
            }
        }
    }
    let leader = team.leader.or(team.members.first().copied()).unwrap_or(id);
    check_members(&edit.world, &team.members, leader, Some(id))?;
    set_numbers(&mut team, &numbers(p)?);
    let entity = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    if let Some(name) = p.str("name")? {
        entity.name = name.to_string();
    }
    entity.set_component(Component::Team(team.clone()));
    // The leader is never given one here: one that has none was left without on purpose.
    let driven = gets_no_behaviour(edit, &team, team.leader);
    let mut given = 0;
    for &m in &team.members {
        if driven.contains(&m) {
            continue;
        }
        if let Some(member) = edit.world.entity_mut(m)
            && give_behaviour(member)
        {
            given += 1;
        }
    }
    let entity = edit
        .world
        .entity(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    entity
        .validate()
        .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", entity.name)))?;
    Ok(team_json(entity, &team, given))
}

fn remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let (id, entity) = {
        let (entity, _) = team_entity(&edit.world, &p, "team")?;
        (entity.id, entity.clone())
    };
    let target = edit
        .world
        .entity_mut(id)
        .ok_or_else(|| failed(format!("no entity {id}")))?;
    target.remove_component("team");
    let empty = target.components.is_empty();
    if empty {
        edit.world.remove_entity(id);
    }
    Ok(json!({"removed": {"id": id.0, "name": entity.name, "entity": empty }}))
}

fn overwatch_json(o: Overwatch) -> Value {
    match o {
        Overwatch::None => json!({"phase": "none"}),
        Overwatch::TakeCover { left_s } => json!({"phase": "take_cover", "left_s": left_s}),
        Overwatch::Bound { step, left_s } => json!({
            "phase": "bound", "step": step, "left_s": left_s,
            "moving_half": o.moving_half(),
        }),
    }
}

/// The follower a leader waits for, as `team.inspect` says it ([`WaitingFor`]): which member,
/// since which tick, and how many seconds the leader waits at most from now on.
fn waiting_json(world: &World, waiting: WaitingFor, tick: u64) -> Value {
    let left_s = (WAIT_MAX_S - tick.saturating_sub(waiting.since) as f64 * DT).max(0.0);
    json!({
        "id": waiting.who.0,
        "name": world.entity(waiting.who).map(|e| e.name.as_str()),
        "since_tick": waiting.since,
        "max_left_s": left_s,
    })
}

fn inspect(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let sim = session.live();
    let wanted = p.entity_named("team", world)?;
    let mut teams = Vec::new();
    for entity in world.entities().filter(|e| e.team().is_some()) {
        if wanted.is_some_and(|id| id != entity.id) {
            continue;
        }
        let Some(team) = entity.team() else {
            continue;
        };
        let live = team.live(world);
        let leader = team.leader_now(&live);
        let (acted, acting_leader) = sim
            .and_then(|s| s.team_members(entity.id))
            .map_or((live.clone(), leader), |(m, l)| (m, Some(l)));
        let members: Vec<Value> = team
            .members
            .iter()
            .map(|&id| {
                let e = world.entity(id);
                let index = acted.iter().position(|&m| m == id);
                json!({
                    "id": id.0,
                    "name": e.map(|e| e.name.as_str()),
                    "present": e.is_some(),
                    "down": e.is_some_and(Entity::is_down),
                    "taken_over": sim.is_some_and(|s| s.is_taken_over(id)),
                    "role": index.map(|_| if acting_leader == Some(id) { "leader" } else { "follower" }),
                    "rank": index.and_then(|_| team.rank(&acted, id)).map(|r| r as u64),
                    "half": index.map(|i| (i % 2) as u64),
                })
            })
            .collect();
        let missing: Vec<u64> = team
            .members
            .iter()
            .filter(|&&id| world.entity(id).is_none())
            .map(|id| id.0)
            .collect();
        let overwatch = sim.map_or(Overwatch::None, |s| {
            s.overwatch(entity.id).unwrap_or(Overwatch::None)
        });
        let waiting_for = sim
            .and_then(|s| s.waiting_for(entity.id))
            .map(|waiting| waiting_json(world, waiting, sim.map(|s| s.tick()).unwrap_or(0)));
        teams.push(json!({
            "id": entity.id.0,
            "name": entity.name,
            "leader": team.leader.map(|id| id.0),
            "leading": acting_leader.map(|id| id.0),
            "members": members,
            "missing": missing,
            "spacing_m": team.spacing_m,
            "share_delay_s": team.share_delay_s,
            "share_loss": team.share_loss,
            "bound_s": team.bound_s,
            "report_moved_m": team.report_moved_m,
            "report_every_s": team.report_every_s,
            "report_down": team.report_down,
            "formation": team.formation.name(),
            "playing": sim.is_some(),
            "contact": overwatch.in_contact(),
            "overwatch": overwatch_json(overwatch),
            "waiting_for": waiting_for,
        }));
    }
    if let Some(id) = wanted
        && teams.is_empty()
    {
        let e = world.entity(id);
        return Err(failed(format!(
            "`team`: entity {id} ({}) has no `team` component",
            e.map(|e| format!("\"{}\"", e.name))
                .unwrap_or_else(|| "not there".into())
        )));
    }
    Ok(json!({ "teams": teams }))
}

/// The team `id` is a member of, for `ai.inspect`: the first by the id of its entity; its
/// role and rank follow who leads among the members that act.
pub(crate) fn squad_of(world: &World, id: EntityId) -> Option<Value> {
    let entity = world
        .entities()
        .filter(|e| e.team().is_some_and(|t| t.members.contains(&id)))
        .min_by_key(|e| e.id)?;
    let team = entity.team()?;
    let live = team.live(world);
    let rank = team.rank(&live, id)?;
    Some(json!({
        "id": entity.id.0,
        "name": entity.name,
        "leader": team.leader_now(&live).map(|l| l.0),
        "role": if rank == 0 { "leader" } else { "follower" },
        "rank": rank as u64,
    }))
}
