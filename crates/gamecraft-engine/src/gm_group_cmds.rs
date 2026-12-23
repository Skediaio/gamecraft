//! `gm.group`: characters become a group a game master steers as one, and a group keeps a
//! formation and a stance (`docs/guide/game-master.md`, *Groups*). A group is data of the
//! world, not of a window: the tags `group:<name>` and `formation:<name>` on each member (and
//! `stance:<name>`, as `gm.order` writes it), so `tag:group:<name>` names it in every command
//! that takes a tag, and a save, a journal and a second game master all see the same groups.

use crate::error::{CommandError, bad, failed};
use crate::gm_cmds::{order_targets, stay_low_of, stay_low_param};
use crate::params::Params;
use crate::play_cmds::STANCES;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, excerpt, param, spec};
use gamecraft_sim::behaviour::{STANCE_TAG_PREFIX, STAY_LOW_TAG};
use gamecraft_world::{Component, Entity, Tags};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: group_spec,
    handler: Handler::World(group),
}];

/// The tag of a group's members starts with this.
pub(crate) const GROUP_TAG_PREFIX: &str = "group:";
/// The tag of the formation a group keeps starts with this.
pub(crate) const FORMATION_TAG_PREFIX: &str = "formation:";
/// Most characters of a group's name.
const MAX_GROUP_NAME_CHARS: usize = 40;
/// What `formation` takes: one of the formations of `gm.order`, or `none`.
const GROUP_FORMATIONS: [&str; 4] = ["none", "line", "wedge", "column"];

/// The value of the first tag of `entity` that starts with `prefix`.
pub(crate) fn tagged<'a>(entity: &'a Entity, prefix: &str) -> Option<&'a str> {
    entity.tags().iter().find_map(|t| t.strip_prefix(prefix))
}

fn group_spec() -> CommandSpec {
    spec(
        "gm.group",
        "Game Master Group",
        "Makes characters a group and sets what a group keeps; only what is given changes, and \
         at least one of `group`, `formation` and `stance` must be. `group` names it: each \
         character gets the tag `group:<name>` in place of the group it was of, so \
         `tag:group:<name>` orders it as one (gm.order, ai.set, gm.waypoint); an empty name \
         takes the characters out of their group. `formation` is the formation the group is \
         sent in when an order names none (the tag `formation:<name>`, read by the window's \
         game master; `none` takes it off). `stance` is the stance they keep, as gm.order's, and \
         `stay_low` whether on their way to cover in contact too. \
         gm.overview lists `group` and `formation` with each character. Works on the running \
         world as on the document.",
        vec![
            param(
                "entity",
                T::Any,
                "Who: a character's id or name, `tag:<tag>` for every character with that tag, \
                 or a list of these (at most 256).",
            )
            .required(),
            param(
                "group",
                T::String,
                "The group's name, 1 to 40 characters without a space or a colon; empty: no \
                 group.",
            ),
            param("formation", T::String, "The formation the group keeps.")
                .allowed(&GROUP_FORMATIONS),
            param("stance", T::String, "The stance the characters keep.").allowed(&STANCES),
            stay_low_param(),
        ],
        "{grouped: [{id, name, group, formation, stance, stay_low?}]}",
        json!({"entity": "Scout", "group": "alpha", "formation": "wedge"}),
    )
}

fn group(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p.str("group")?;
    let formation = p.str("formation")?;
    let stance = p.str("stance")?;
    let stay_low = stay_low_of(&p, stance)?;
    if name.is_none() && formation.is_none() && stance.is_none() {
        return Err(bad(
            "give at least one of `group` (its name), `formation` and `stance`",
        ));
    }
    if let Some(name) = name
        && (name.chars().count() > MAX_GROUP_NAME_CHARS
            || name.chars().any(|c| c.is_whitespace() || c == ':'))
    {
        return Err(bad(format!(
            "`group` is \"{}\"; a group's name has 1 to {MAX_GROUP_NAME_CHARS} characters \
             without a space or a colon (\"alpha\", \"north-gate\"), or is empty for no group",
            excerpt(name)
        )));
    }
    let targets = order_targets(&edit.world, &p)?;
    let mut grouped = Vec::new();
    for id in targets {
        let entity = edit
            .world
            .entity_mut(id)
            .ok_or_else(|| failed(format!("no entity {id}")))?;
        let had = entity.tags().to_vec();
        let mut tags = had.clone();
        let mut put = |prefix: &str, value: Option<&str>| {
            tags.retain(|t| !t.starts_with(prefix));
            if let Some(value) = value {
                tags.push(format!("{prefix}{value}"));
            }
        };
        if let Some(name) = name {
            put(GROUP_TAG_PREFIX, (!name.is_empty()).then_some(name));
        }
        if let Some(formation) = formation {
            put(
                FORMATION_TAG_PREFIX,
                (formation != "none").then_some(formation),
            );
        }
        if let Some(stance) = stance {
            put(STANCE_TAG_PREFIX, (stance != "stand").then_some(stance));
            tags.retain(|t| t != STAY_LOW_TAG);
            if stay_low {
                tags.push(STAY_LOW_TAG.into());
            }
        }
        if tags != had {
            entity.set_component(Component::Tags(Tags { tags }));
            entity
                .validate()
                .map_err(|e| bad(format!("entity {id} (\"{}\"): {e}", entity.name)))?;
        }
        let mut said = json!({
            "id": id.0,
            "name": entity.name,
            "group": tagged(entity, GROUP_TAG_PREFIX),
            "formation": tagged(entity, FORMATION_TAG_PREFIX),
            "stance": tagged(entity, STANCE_TAG_PREFIX).unwrap_or("stand"),
        });
        if entity.tags().iter().any(|t| t == STAY_LOW_TAG)
            && let Some(object) = said.as_object_mut()
        {
            object.insert("stay_low".into(), json!(true));
        }
        grouped.push(said);
    }
    Ok(json!({"grouped": grouped}))
}
