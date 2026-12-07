//! The world's `materials` table through commands (`docs/design/ballistics.md`, *Materials*):
//! `material.set` and `material.remove`. They act on the running world as on the document
//! (AGENTS.md rule 6): a round fired after `material.set` meets the new numbers, a removal is
//! refused while a surface still names the material, the change is in the state hash and the
//! journal, and the document is untouched until the session keeps the result.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration};
use crate::spec::{CommandSpec, ParamType as T, excerpt, nearest, param, spec};
use gamecraft_world::limits::{MAX_MATERIAL_NAME_CHARS, MAX_MATERIALS};
use gamecraft_world::{
    Effect, EntityId, Material, MaterialUsers, Wear, World, WorldError, is_material_name,
};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: set_spec,
        handler: Handler::World(material_set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(material_remove),
    },
];

const NAME_DOC: &str = "The material's name: 1 to 64 ASCII letters, digits, `-` and `_`, such \
     as \"concrete_block\"; a `material` component, a plate, the ground and a model's collider \
     node name it by this name.";
/// How many users of a material a refusal lists, of each kind.
const MOST_NAMED: usize = 10;

/// The name a material is given by the `name` parameter, cut to what a sentence shows.
fn material_name(p: &Params<'_>) -> Result<String, CommandError> {
    let name = p
        .str("name")?
        .ok_or_else(|| bad("missing `name`: the material's name"))?;
    let shown = excerpt(name);
    if !is_material_name(name) {
        return Err(bad(format!(
            "`name` is \"{shown}\"; a material's name is 1 to {MAX_MATERIAL_NAME_CHARS} ASCII \
             letters, digits, `-` and `_`, such as \"concrete_block\""
        )));
    }
    Ok(name.to_owned())
}

/// The `wear` parameter: the block of a material whose plates degrade, as the file writes it.
fn wear_of(p: &Params<'_>) -> Result<Option<Wear>, CommandError> {
    let Some(v) = p.value("wear") else {
        return Ok(None);
    };
    serde_json::from_value::<Wear>(v.clone())
        .map(Some)
        .map_err(|e| {
            bad(format!(
                "`wear` must be the block {{radius_m, loss_m_per_j, fails_after_j?}}: {e}"
            ))
        })
}

/// The `effect` parameter: a preset with its overrides, as the file writes an effect.
fn effect_of(p: &Params<'_>) -> Result<Option<Effect>, CommandError> {
    let Some(v) = p.value("effect") else {
        return Ok(None);
    };
    serde_json::from_value::<Effect>(v.clone())
        .map(Some)
        .map_err(|e| {
            bad(format!(
                "`effect` must be an effect, a `preset` with any of its fields over it (or \
             {{\"preset\": \"none\"}}): {e}"
            ))
        })
}

/// The material's own checks, as the world makes them of its table, naming the parameters:
/// `materials.<name>.<field>` is `<field>` to the command.
fn checked(name: &str, material: &Material) -> Result<(), CommandError> {
    let mut probe = World::new("", 0);
    probe.materials.insert(name.to_owned(), material.clone());
    probe.validate().map_err(|e| {
        let at = format!("materials.{name}.");
        match e {
            WorldError::Invalid {
                field,
                value,
                expected,
                ..
            } => {
                let field = field.strip_prefix(&at).unwrap_or(&field).to_owned();
                bad(format!("`{field}` is {value}; {expected}"))
            }
            other => failed(other),
        }
    })
}

/// A material with every field, as `world.inspect` lists it and `material.set` answers.
pub(crate) fn material_json(m: &Material) -> Value {
    let mut json = json!({
        "resistance_mpa": m.resistance_mpa,
        "hard": m.hard,
        "ricochet_deg": m.ricochet_deg,
        "deflect_mrad_per_m": m.deflect_mrad_per_m,
        "density_kg_m3": m.density_kg_m3,
    });
    // Only a material that says so has these, as the file does.
    // Only a material that says so has these, as the file does.
    if let Value::Object(fields) = &mut json {
        if let Some(wear) = &m.wear {
            fields.insert("wear".to_owned(), json!(wear));
        }
        if let Some(effect) = &m.effect {
            fields.insert("effect".to_owned(), json!(effect));
        }
    }
    json
}

fn material_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = material_name(&p)?;
    let old = edit.world.material(&name).cloned();
    let was = old.as_ref();
    // A new material needs its resistance; one that is there keeps whatever is left out.
    let resistance_mpa = match p.f64("resistance_mpa")? {
        Some(v) => v,
        None => match was {
            Some(m) => m.resistance_mpa,
            None => {
                return Err(bad(
                    "missing `resistance_mpa` (megapascals): a material the world does not \
                     have yet needs its penetration resistance",
                ));
            }
        },
    };
    // A null takes the field off; left out, it is what it was.
    let density_kg_m3 = if p.is_null("density_kg_m3") {
        None
    } else {
        p.f64("density_kg_m3")?
            .or_else(|| was.and_then(|m| m.density_kg_m3))
    };
    let wear = if p.is_null("wear") {
        None
    } else {
        wear_of(&p)?.or_else(|| was.and_then(|m| m.wear.clone()))
    };
    let effect = if p.is_null("effect") {
        None
    } else {
        effect_of(&p)?.or_else(|| was.and_then(|m| m.effect.clone()))
    };
    let material = Material {
        resistance_mpa,
        hard: p.bool("hard")?.unwrap_or(was.is_some_and(|m| m.hard)),
        ricochet_deg: p
            .f64("ricochet_deg")?
            .unwrap_or(was.map_or(0.0, |m| m.ricochet_deg)),
        deflect_mrad_per_m: p
            .f64("deflect_mrad_per_m")?
            .unwrap_or(was.map_or(0.0, |m| m.deflect_mrad_per_m)),
        density_kg_m3,
        wear,
        effect,
    };
    checked(&name, &material)?;
    if was.is_none() && edit.world.materials.len() >= MAX_MATERIALS {
        return Err(failed(format!(
            "the world defines at most {MAX_MATERIALS} materials and has {}; remove one \
             (material.remove) before adding \"{name}\"",
            edit.world.materials.len()
        )));
    }
    edit.world.materials.insert(name.clone(), material.clone());
    let mut answer = material_json(&material);
    if let Value::Object(fields) = &mut answer {
        fields.insert("name".to_owned(), json!(name));
        fields.insert("created".to_owned(), json!(was.is_none()));
    }
    Ok(answer)
}

fn material_remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = material_name(&p)?;
    if edit.world.material(&name).is_none() {
        return Err(no_material(&name, edit.world.materials.keys().cloned()));
    }
    let users = edit.world.material_users(&name);
    if !users.is_empty() {
        return Err(failed(still_used(&name, &users, edit.before)));
    }
    edit.world.materials.remove(&name);
    Ok(Value::Null)
}

/// The error for a material the world does not have, naming the nearest one.
fn no_material(name: &str, known: impl Iterator<Item = String>) -> CommandError {
    let known: Vec<String> = known.take(10).collect();
    let what = if known.is_empty() {
        "no material has that name; the world's `materials` is empty (material.set adds one)"
            .to_string()
    } else {
        let hint = nearest(name, known.iter().map(String::as_str))
            .map(|n| format!("; did you mean \"{n}\"?"))
            .unwrap_or_default();
        format!(
            "no material has that name{hint}; the materials are: {}",
            known.join(", ")
        )
    };
    failed(format!("`name` is \"{name}\": {what}"))
}

/// `id` as a sentence names it: `4 "Wall"`.
fn named(world: &World, id: EntityId) -> String {
    match world.entity(id) {
        Some(e) => format!("{} \"{}\"", e.id, e.name),
        None => format!("entity {}", id.0),
    }
}

/// The first [`MOST_NAMED`] of a list, and how many more there are.
fn capped<T>(list: &[T]) -> (impl Iterator<Item = &T>, usize) {
    let more = list.len().saturating_sub(MOST_NAMED);
    (list.iter().take(MOST_NAMED), more)
}

/// Why a material cannot go while surfaces name it: each of them, by what names it.
fn still_used(name: &str, users: &MaterialUsers, world: &World) -> String {
    let mut said: Vec<String> = Vec::new();
    if users.ground {
        said.push(
            "the ground (its `material` in terrain.set names it, or the terrain recipe does)"
                .to_owned(),
        );
    }
    let (list, more) = capped(&users.made_of);
    for id in list {
        said.push(format!(
            "entity {} (its `material` component)",
            named(world, *id)
        ));
    }
    if more > 0 {
        said.push(format!(
            "and {more} more entities by their `material` component"
        ));
    }
    let (list, more) = capped(&users.plates);
    for (id, zones) in list {
        said.push(format!(
            "entity {} (a plate over {})",
            named(world, *id),
            zones.join(", ")
        ));
    }
    if more > 0 {
        said.push(format!("and {more} more entities by a plate"));
    }
    let (list, more) = capped(&users.model_parts);
    for (id, asset) in list {
        said.push(format!(
            "entity {} (a collider part of {asset}, by its node's extras.gamecraft.material)",
            named(world, *id)
        ));
    }
    if more > 0 {
        said.push(format!(
            "and {more} more entities by a collider part of their model"
        ));
    }
    format!(
        "the material \"{name}\" is still made into {} surface{}: {}; point those at another \
         material or take them off first (entity.set_component, entity.remove_component, \
         terrain.set), then remove it",
        users.len(),
        if users.len() == 1 { "" } else { "s" },
        said.join("; ")
    )
}

fn set_spec() -> CommandSpec {
    spec(
        "material.set",
        "Set Material",
        "Adds a material to the world's `materials` by name, or changes the one that has it: \
         only the fields given change, and a null `density_kg_m3`, `wear` or `effect` takes \
         the field off. Works on a running world too (AGENTS.md rule 6): from the next tick a \
         round meets the new numbers, so a game master turns a board that let every round \
         through into one that stops them between two shots; the change is in the state hash \
         and the journal, and the document is untouched until the session keeps the result.",
        vec![
            param("name", T::String, NAME_DOC).required(),
            param(
                "resistance_mpa",
                T::Number,
                "Penetration resistance: the energy a round leaves behind per metre of its \
                 path through the material and per square millimetre of its front \
                 (design/ballistics.md, *Materials*). Drywall 270, wood 60, sheet steel 5400, \
                 packed earth 100. Above 0 and at most 1000000. Required for a material the \
                 world does not have; left out, one that is there keeps its own.",
            )
            .unit("MPa"),
            param(
                "hard",
                T::Boolean,
                "A round's `penetrator` counts against it (steel, concrete, masonry, where \
                 mass per front says more than energy); soft materials take energy only. \
                 Default false; left out, what it was.",
            ),
            param(
                "ricochet_deg",
                T::Number,
                "A round that meets the surface at an angle below this, taken between its path \
                 and the surface, bounces off instead of going in. 0 to 90; default 0 (never); \
                 left out, what it was.",
            )
            .unit("deg"),
            param(
                "deflect_mrad_per_m",
                T::Number,
                "How much a round that goes through is turned: the half-angle of the cone it \
                 leaves in, per metre of its path through the material (at most 10 degrees \
                 whatever the path). 0 to 10000; default 0; left out, what it was.",
            )
            .unit("mrad/m"),
            param(
                "density_kg_m3",
                T::Number,
                "Its density, for what a pack weighs by it (a sandbag, a plate); the \
                 simulation does not read it. Above 0 and at most 30000. null: not said.",
            )
            .unit("kg/m³"),
            param(
                "wear",
                T::Object,
                "How a plate of it degrades as it is hit (design/ballistics.md, *Plates \
                 wear*): {radius_m, loss_m_per_j, fails_after_j?}. A material without it \
                 stops every round the same way. null: none.",
            ),
            param(
                "effect",
                T::Object,
                "What a surface of it does when something meets it (design/effects.md): a \
                 preset (smoke, dust, sparks, splash) with any of its fields over it, or \
                 {\"preset\": \"none\"} to raise nothing. null: the engine's default, sparks \
                 when it is `hard` and dust otherwise.",
            ),
        ],
        "{name, resistance_mpa, hard, ricochet_deg, deflect_mrad_per_m, density_kg_m3, wear?, \
         effect?, created}",
        json!({"name": "drywall", "resistance_mpa": 270, "deflect_mrad_per_m": 300}),
    )
}

fn remove_spec() -> CommandSpec {
    spec(
        "material.remove",
        "Remove Material",
        "Takes a material out of the world's `materials`. Refused, naming them, while a \
         surface still names it: the ground, an entity's `material` component, a plate a \
         character wears, or a collider part of a model's asset (a round that meets a name \
         the world does not have stops there, which no command may cause on a running world). \
         Works on a running world too (AGENTS.md rule 6): the change is in the state hash and \
         the journal, and the document is untouched until the session keeps the result.",
        vec![param("name", T::String, NAME_DOC).required()],
        "null",
        json!({"name": "drywall"}),
    )
}
