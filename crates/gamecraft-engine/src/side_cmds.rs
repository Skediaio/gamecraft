//! How the sides of the world stand to each other (`gamecraft_world::sides`,
//! `docs/design/ai.md`, *Sides*): `side.relation` sets the relation of two sides, on the
//! document and on the running world; `world.inspect` shows the section ([`sides_json`]).

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, excerpt, nearest, param, spec};
use gamecraft_world::{Relation, World};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: relation_spec,
    handler: Handler::World(relation),
}];

fn relation_spec() -> CommandSpec {
    spec(
        "side.relation",
        "Set Side Relation",
        "Sets how two sides stand to each other, the same both ways: `enemy` is fought on \
         sight, `friend` is not fought and fire is held for them, `neutral` is neither. A \
         side is what a character's behaviour `team` or `team:<name>` tag says (or a name the \
         `sides` section of the document gives); a character without a side is nobody's friend \
         and nobody's enemy, and cannot be named. Works on the running world too (AGENTS.md \
         rule 6): a character that sees an enemy reacts from the next tick, and what a \
         behaviour knew of a side it no longer fights is gone at once. The pair stands as set \
         until it is set again; two sides whose pair is not named stand as the section's \
         default (`enemy` unless the document says otherwise). One undo step while editing; \
         in the journal while playing.",
        vec![
            param(
                "a",
                T::String,
                "A side the world has: the `team` of a behaviour or the name in a `team:` tag \
                 of one of its entities, or a side its `sides` section names.",
            )
            .required(),
            param(
                "b",
                T::String,
                "The other side, as `a`; not the same one (a side is its own friend).",
            )
            .required(),
            param(
                "relation",
                T::String,
                "How they stand to each other from now on.",
            )
            .allowed(&Relation::NAMES)
            .required(),
        ],
        "{a, b, relation, was}",
        json!({"a": "blue", "b": "red", "relation": "friend"}),
    )
}

fn required<'a>(p: &Params<'a>, name: &str) -> Result<&'a str, CommandError> {
    p.str(name)?
        .ok_or_else(|| bad(format!("missing `{name}` (string)")))
}

/// `given` must be a side the world has; else the error names the parameter and the nearest
/// side.
fn side_named<'a>(
    parameter: &str,
    given: &'a str,
    sides: &'a BTreeSet<String>,
) -> Result<&'a str, CommandError> {
    if sides.contains(given) {
        return Ok(given);
    }
    let known: Vec<&str> = sides.iter().take(20).map(String::as_str).collect();
    let what = if known.is_empty() {
        "no character is of a side and the `sides` section names none (a behaviour's `team` \
         or a `team:<name>` tag gives a character one)"
            .to_string()
    } else {
        let hint = nearest(given, known.iter().copied())
            .map(|near| format!("; did you mean \"{near}\"?"))
            .unwrap_or_default();
        format!(
            "no entity is of that side and the `sides` section does not name it{hint}; the \
             sides are: {}",
            known.join(", ")
        )
    };
    Err(bad(format!(
        "`{parameter}` is \"{}\": {what}",
        excerpt(given)
    )))
}

fn relation(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let a = required(&p, "a")?;
    let b = required(&p, "b")?;
    let said = required(&p, "relation")?;
    let Some(relation) = Relation::of(said) else {
        return Err(bad(format!(
            "`relation` is \"{}\"; it must be one of {}",
            excerpt(said),
            Relation::NAMES
                .iter()
                .map(|n| format!("\"{n}\""))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    };
    let sides = edit.world.side_names();
    let a = side_named("a", a, &sides)?;
    let b = side_named("b", b, &sides)?;
    if a == b {
        let others: Vec<&str> = sides
            .iter()
            .map(String::as_str)
            .filter(|side| *side != a)
            .take(20)
            .collect();
        return Err(bad(format!(
            "`b` is \"{}\", the side `a` names; a side is its own friend, name two different \
             sides{}",
            excerpt(b),
            if others.is_empty() {
                String::new()
            } else {
                format!(" (another side: {})", others.join(", "))
            }
        )));
    }
    let was = edit.world.relation(a, b);
    edit.world.sides.set(a, b, relation);
    Ok(json!({"a": a, "b": b, "relation": relation, "was": was}))
}

/// The `sides` section of `world` as `world.inspect` shows it: `{default, pairs}`, each pair
/// once (`a` the side that sorts first), as the document holds it.
pub(crate) fn sides_json(world: &World) -> Value {
    json!({
        "default": world.sides.default,
        "pairs": world
            .sides
            .named()
            .map(|(a, b, relation)| json!({"a": a, "b": b, "relation": relation}))
            .collect::<Vec<_>>(),
    })
}
