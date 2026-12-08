//! The materials and the surfaces of a world by command: `material.add` and `material.list`,
//! `surface.set` and `surface.remove` (`docs/design/ballistics.md`, `docs/design/physics.md`,
//! *Vehicles*). Until 2026-12-07 the two tables could only be edited
//! in a world's file, so a world built with commands alone could not say its ground is grass
//! or mud (`examples/ridgeback-run` needs both).

//! The world's `materials` table through commands (`docs/design/ballistics.md`, *Materials*):
//! `material.set` and `material.remove`. They act on the running world as on the document
//! (AGENTS.md rule 6): a round fired after `material.set` meets the new numbers, a removal is
//! refused while a surface still names the material, the change is in the state hash and the
//! journal, and the document is untouched until the session keeps the result.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::road_cmds::parse_object;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, nearest, param, spec};
use crate::world_cmds::probe;
use gamecraft_world::limits::{MAX_MATERIAL_NAME_CHARS, MAX_MATERIALS};
use gamecraft_world::{
    Effect, EntityId, Material, MaterialUsers, SoftGround, Surface, Wear, World, WorldError,
    is_material_name,
};
use serde_json::{Value, json};

pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: material_add_spec,
        handler: Handler::World(material_add),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(material_set),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::World(material_remove),
    },
    Registration {
        spec: material_list_spec,
        handler: Handler::Query(material_list),
    },
    Registration {
        spec: surface_set_spec,
        handler: Handler::World(surface_set),
    },
    Registration {
        spec: surface_remove_spec,
        handler: Handler::World(surface_remove),
    },
];

/// The resistance of a material a command leaves to its default: packed sand, so a name a
/// pack gives its ground for the tyres' sake stops a round as the ground did before.
const DEFAULT_RESISTANCE_MPA: f64 = 100.0;

fn material_add_spec() -> CommandSpec {
    spec(
        "material.add",
        "Add Material",
        "Adds a material to the world's `materials` by name, or replaces the one of that name: \
         what a round meets going through it, and what a tyre, a foot or a query finds where \
         something is made of it (an entity's `made_of`, the terrain's `material`, a terrain \
         layer's `made_of`). The name is the surface's too: the engine knows asphalt, concrete, \
         gravel, grass, mud, deep_mud, sand, ploughed_field, snow and ice by name, and a \
         surface of the world's own is set with surface.set. One undo step.",
        vec![
            param(
                "name",
                T::String,
                "The material's name: 1 to 64 ASCII letters, digits, `-` and `_`, such as \
                 \"mud\"; what `made_of`, `terrain.set` and the surfaces name.",
            )
            .required(),
            param(
                "resistance_mpa",
                T::Number,
                "Penetration resistance: the energy a round leaves per metre of its path and \
                 per square millimetre of its front, above 0 and at most 1e6. Drywall 270, \
                 wood 60, sheet steel 5400, packed sand 100.",
            )
            .unit("MPa")
            .default(json!(DEFAULT_RESISTANCE_MPA)),
            param(
                "hard",
                T::Boolean,
                "A round's penetrator counts against it (steel, concrete, masonry). Default \
                 false.",
            )
            .default(json!(false)),
            param(
                "ricochet_deg",
                T::Number,
                "A round meeting the surface at an angle below this bounces off: 0 to 90. \
                 Default 0.",
            )
            .unit("deg")
            .default(json!(0.0)),
            param(
                "deflect_mrad_per_m",
                T::Number,
                "How much a round that goes through is turned: the half-angle of the cone it \
                 leaves in, per metre of its path, 0 to 10000. Default 0.",
            )
            .unit("mrad/m")
            .default(json!(0.0)),
            param(
                "density_kg_m3",
                T::Number,
                "Its density, above 0 and at most 30000: what a pack weighs things by. Left \
                 out: not said.",
            )
            .unit("kg/m³"),
            param(
                "wear",
                T::Any,
                "How a plate of it degrades as it is hit: {radius_m: above 0 and at most 1, \
                 loss_m_per_j: above 0 and at most 0.01, fails_after_j?: above 0 and at most \
                 100000}; left out, it never wears.",
            ),
            param(
                "effect",
                T::Any,
                "What a surface of it does when something meets it: the burst a projectile's \
                 hit raises and what wheels rolling on it raise when it is not `hard`, as \
                 effect.add takes an effect ({preset?, ...}); `none` raises nothing. Left out: \
                 sparks when it is `hard`, dust otherwise.",
            ),
        ],
        "{name, material: {resistance_mpa, hard?, ricochet_deg?, deflect_mrad_per_m?, \
         density_kg_m3?, wear?, effect?}}",
        json!({"name": "mud", "resistance_mpa": 2.0, "density_kg_m3": 1600.0}),
    )
}

/// `effect` as given: `None` when left out, `Some(None)` for `none`, else the effect.
fn effect(p: &Params<'_>) -> Result<Option<Option<gamecraft_world::Effect>>, CommandError> {
    if p.is_null("effect") {
        return Ok(Some(None));
    }
    let Some(Value::String(word)) = p.value("effect") else {
        let Some(v) = p.value("effect") else {
            return Ok(None);
        };
        let valid = [("preset", json!("dust"))];
        return Ok(Some(Some(parse_object(v, "effect", &valid)?)));
    };
    if word != "none" {
        return Err(bad(format!(
            "`effect` must be an effect object or \"none\", got the string {word:?}"
        )));
    }
    Ok(Some(None))
}

fn material_add(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p.str("name")?.unwrap_or_default().to_owned();
    if !is_material_name(&name) {
        let shown: String = name.chars().take(40).collect();
        return Err(bad(format!(
            "`name` is {shown:?}; it must name a material: 1 to 64 ASCII letters, digits, `-` \
             and `_`, such as \"mud\""
        )));
    }
    let wear = match p.value("wear") {
        None => None,
        Some(v) if v.is_null() => None,
        Some(v) => {
            let valid = [
                ("radius_m", json!(0.025)),
                ("loss_m_per_j", json!(0.0001)),
                ("fails_after_j", json!(80.0)),
            ];
            Some(parse_object::<Wear>(v, "wear", &valid)?)
        }
    };
    let material = Material {
        resistance_mpa: p.f64("resistance_mpa")?.unwrap_or(DEFAULT_RESISTANCE_MPA),
        hard: p.bool("hard")?.unwrap_or(false),
        ricochet_deg: p.f64("ricochet_deg")?.unwrap_or(0.0),
        deflect_mrad_per_m: p.f64("deflect_mrad_per_m")?.unwrap_or(0.0),
        density_kg_m3: p.f64("density_kg_m3")?,
        wear,
        effect: effect(&p)?.flatten(),
    };
    // The material's own check on an empty world names the field and the nearest valid value
    // for what the spec cannot say (the ranges).
    let name_cloned = name.clone();
    probe(|w| {
        w.materials.insert(name_cloned.clone(), material.clone());
    })?;
    edit.world.materials.insert(name.clone(), material);
    Ok(json!({"name": name, "material": material_by_name(&edit.world, &name)}))
}

/// One material as `material.list` and `material.add` show it: its fields as the document
/// writes them.
fn material_by_name(world: &gamecraft_world::World, name: &str) -> Value {
    world
        .materials
        .get(name)
        .and_then(|m| serde_json::to_value(m).ok())
        .unwrap_or(Value::Null)
}

fn material_list_spec() -> CommandSpec {
    spec(
        "material.list",
        "List Materials",
        "The world's `materials` (what a round meets, what things are made of) and its \
         `surfaces` (what a tyre finds on a material: the world's own entries; the engine's \
         named ones are not listed: asphalt, concrete, gravel, grass, mud, deep_mud, sand, \
         ploughed_field, snow, ice). The document does not change.",
        vec![],
        "{materials: {name: {resistance_mpa, hard?, ricochet_deg?, deflect_mrad_per_m?, \
         density_kg_m3?, wear?, effect?}}, surfaces: {name: {friction, rolling_resistance?, \
         soft?}}}",
        json!({}),
    )
    .query()
}

fn material_list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let mut materials = serde_json::Map::new();
    for (name, material) in &world.materials {
        let shown = serde_json::to_value(material).map_err(failed)?;
        materials.insert(name.clone(), shown);
    }
    let mut surfaces = serde_json::Map::new();
    for (name, surface) in &world.surfaces {
        let shown = serde_json::to_value(surface).map_err(failed)?;
        surfaces.insert(name.clone(), shown);
    }
    Ok(json!({
        "materials": Value::Object(materials),
        "surfaces": Value::Object(surfaces),
    }))
}

fn surface_set_spec() -> CommandSpec {
    spec(
        "surface.set",
        "Set Surface",
        "Sets the world's entry of `surfaces` for a material, or replaces it: what a tyre \
         finds on ground made of that material, in place of the engine's row for its name \
         (asphalt, concrete, gravel, grass, mud, deep_mud, sand, ploughed_field, snow, ice). \
         `friction` is the share of a tyre's grip the surface leaves; `soft` makes the ground \
         give way (a wheel sinks by Bekker's relation, leaves a rut and pays the rut's \
         resistance); `soft: null` takes that away. The name need not be in `materials`: a \
         surface is named where no round ever meets it. One undo step.",
        vec![
            param(
                "material",
                T::String,
                "The name of the material the surface is of: 1 to 64 ASCII letters, digits, `-` \
                 and `_`.",
            )
            .required(),
            param(
                "friction",
                T::Number,
                "The share of a tyre's peak grip the surface leaves, above 0 and at most 5: 1 \
                 dry asphalt, 0.6 gravel, 0.45 grass, 0.1 ice. Under rain every surface keeps \
                 `1 - 0.3 rain` of it.",
            )
            .required(),
            param(
                "rolling_resistance",
                T::Number,
                "What a wheel pays to roll on it, as a share of its load, 0 to 1, in place of \
                 the vehicle's own; 0.012 asphalt, 0.065 grass. Left out: the vehicle's own.",
            ),
            param(
                "soft",
                T::Any,
                "The ground that gives way: {n?: 0.1 to 1.5, k_c_pa?: 1 to 1e8, k_phi_pa?: 1 to \
                 1e9, cohesion_pa?: 0 to 1e6, friction_angle_deg?: 0 to 60, slip_sinkage_m?: 0 \
                 to 0.5, recovery_mps?: 0 to 0.1} (Bekker's and Mohr-Coulomb's constants; `{}` \
                 is the engine's damp loam); null: firm ground.",
            ),
        ],
        "{material, surface: {friction, rolling_resistance?, soft?}}",
        json!({"material": "clay", "friction": 0.5, "rolling_resistance": 0.03,
               "soft": {"n": 0.6, "k_c_pa": 8000.0, "k_phi_pa": 1200000.0, "cohesion_pa": 2500.0,
                        "friction_angle_deg": 24.0}}),
    )
}

fn surface_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p.str("material")?.unwrap_or_default().to_owned();
    if !is_material_name(&name) {
        let shown: String = name.chars().take(40).collect();
        return Err(bad(format!(
            "`material` is {shown:?}; it must name a material: 1 to 64 ASCII letters, digits, \
             `-` and `_`, such as \"mud\""
        )));
    }
    let soft = match p.value("soft") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let valid = [
                ("n", json!(0.7)),
                ("k_c_pa", json!(5270.0)),
                ("k_phi_pa", json!(1515040.0)),
                ("cohesion_pa", json!(1720.0)),
                ("friction_angle_deg", json!(29.0)),
                ("slip_sinkage_m", json!(0.03)),
                ("recovery_mps", json!(0.0005)),
            ];
            Some(parse_object::<SoftGround>(v, "soft", &valid)?)
        }
    };
    let surface = Surface {
        friction: p
            .f64("friction")?
            .ok_or_else(|| bad("missing `friction`"))?,
        rolling_resistance: p.f64("rolling_resistance")?,
        soft,
    };
    let name_cloned = name.clone();
    probe(|w| {
        w.surfaces.insert(name_cloned.clone(), surface);
    })?;
    edit.world.surfaces.insert(name.clone(), surface);
    Ok(json!({"material": name, "surface": surface}))
}

fn surface_remove_spec() -> CommandSpec {
    spec(
        "surface.remove",
        "Remove Surface",
        "Takes the world's entry of `surfaces` for a material away: a tyre finds the engine's \
         row for the name again, or the whole of its grip where the engine knows no such \
         name. One undo step.",
        vec![param("material", T::String, "The material's name.").required()],
        "{material}",
        json!({"material": "clay"}),
    )
}

fn surface_remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p.str("material")?.unwrap_or_default().to_owned();
    if edit.world.surfaces.remove(&name).is_none() {
        let known: Vec<&str> = edit.world.surfaces.keys().map(String::as_str).collect();
        let hint = crate::spec::nearest(&name, known.iter().copied())
            .map(|n| format!("; the nearest is \"{n}\""))
            .unwrap_or_default();
        let list = if known.is_empty() {
            "the world sets no surface of its own".to_owned()
        } else {
            format!("its surfaces are {}", known.join(", "))
        };
        return Err(bad(format!(
            "the world sets no surface for {name:?}{hint}; {list}"
        )));
    }
    Ok(json!({"material": name}))
}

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
    for (index, name_of_layer) in &users.layers {
        said.push(format!(
            "the terrain layer {index} (`{name_of_layer}`) (its `made_of`)"
        ));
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
