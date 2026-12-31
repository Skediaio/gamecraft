//! The world's `materials` and `surfaces` tables through commands (`docs/design/ballistics.md`,
//! *Materials*; `docs/design/physics.md`, *Vehicles*): `material.set` and `material.remove`,
//! `material.list`, `surface.set` and `surface.remove`. The two edits act on the running world
//! as on the document (AGENTS.md rule 6): a round fired after `material.set` meets the new
//! numbers, a removal is refused while a surface still names the material (the ground: the
//! terrain's own `material` or a terrain layer's `made_of`), the change is in the state hash
//! and the journal, and the document is untouched until the session keeps the result. Until
//! 2026-12-07 the tables could only be edited in a world's file, so a world built with
//! commands alone could not say its ground is grass or mud (`examples/ridgeback-run`).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::road_cmds::parse_object;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, excerpt, nearest, param, spec};
use crate::world_cmds::probe;
use gamecraft_world::limits::{MAX_MATERIAL_NAME_CHARS, MAX_MATERIALS};
use gamecraft_world::{
    Effect, EffectPreset, EntityId, Material, MaterialUsers, SoftGround, Spall, Surface, Wear,
    World, WorldError, is_material_name,
};
use serde_json::{Map, Value, json};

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

const NAME_DOC: &str = "The material's name: 1 to 64 ASCII letters, digits, `-` and `_`, such \
     as \"concrete_block\"; a `material` component, a plate, the ground (the terrain's own \
     `material` or a terrain layer's `made_of`) and a model's collider node name it by this \
     name.";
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

/// The `spall` parameter: the block of a material whose plates throw fragments off their
/// back face, as the file writes it.
fn spall_of(p: &Params<'_>) -> Result<Option<Spall>, CommandError> {
    let Some(v) = p.value("spall") else {
        return Ok(None);
    };
    serde_json::from_value::<Spall>(v.clone())
        .map(Some)
        .map_err(|e| {
            bad(format!(
                "`spall` must be the block {{fragments, mass_kg, speed_mps, cone_deg, depth_m}}: \
                 {e}"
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
/// `materials.<name>.<field>` is `<field>` to the command. Its effect may be one of `presets`.
fn checked(
    name: &str,
    material: &Material,
    presets: Vec<EffectPreset>,
) -> Result<(), CommandError> {
    let mut probe = World::new("", 0);
    probe.set_effect_presets(presets);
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
        if let Some(spall) = &m.spall {
            fields.insert("spall".to_owned(), json!(spall));
        }
        if let Some(effect) = &m.effect {
            fields.insert("effect".to_owned(), json!(effect));
        }
    }
    json
}

fn material_set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = material_name(&p)?;
    // The world's own entry, or the pack's: then the world gets an entry of its own over it.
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
    let spall = if p.is_null("spall") {
        None
    } else {
        spall_of(&p)?.or_else(|| was.and_then(|m| m.spall.clone()))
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
        spall,
        effect,
    };
    checked(&name, &material, edit.world.pack_effect_presets())?;
    let created = !edit.world.materials.contains_key(&name);
    if created && edit.world.materials.len() >= MAX_MATERIALS {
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
        fields.insert("created".to_owned(), json!(created));
    }
    Ok(answer)
}

fn material_remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = material_name(&p)?;
    let of_a_pack = edit.world.pack_materials().contains_key(&name);
    if !edit.world.materials.contains_key(&name) {
        if of_a_pack {
            return Err(failed(format!(
                "`name` is \"{name}\": the material is a pack's (its materials.json), not the \
                 world's own; material.set gives the world an entry of its own over it"
            )));
        }
        return Err(no_material(&name, edit.world.materials.keys().cloned()));
    }
    // What names it finds the pack's again when a pack has one.
    let users = edit.world.material_users(&name);
    if !users.is_empty() && !of_a_pack {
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
    let (list, more) = capped(&users.layers);
    for (index, layer) in list {
        said.push(format!(
            "the terrain layer {index} (\"{layer}\") (its `made_of`: terrain.layers says what \
             a layer is made of)"
        ));
    }
    if more > 0 {
        said.push(format!("and {more} more terrain layers by their `made_of`"));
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
        "Adds a material to the world's `materials` by name, or changes the one that has it \
         (one a pack gives in its materials.json becomes an entry of the world's own over it): \
         only the fields given change, and a null `density_kg_m3`, `wear`, `spall` or `effect` \
         takes the field off. Works on a running world too (AGENTS.md rule 6): from the next tick a \
         round meets the new numbers, so a game master turns a board that let every round \
         through into one that stops them between two shots, or makes a plate spall between \
         two shots; the change is in the state hash \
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
                "spall",
                T::Object,
                "What a plate of it throws off its back face when a round stops in it or goes \
                 through it (design/ballistics.md, *Spall*): {fragments, mass_kg, speed_mps, \
                 cone_deg, depth_m}, how many fragments, the mass of one in kilograms, its speed \
                 in metres a second, the half-angle of the cone they leave in about the round's \
                 direction and how far each goes through tissue in metres. Never more energy in \
                 all than the round left in the plate. A material without it throws nothing. \
                 null: none.",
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
         spall?, effect?, created}",
        json!({"name": "drywall", "resistance_mpa": 270, "deflect_mrad_per_m": 300}),
    )
}

fn remove_spec() -> CommandSpec {
    spec(
        "material.remove",
        "Remove Material",
        "Takes a material out of the world's `materials`; a name a pack gives in its \
         materials.json finds the pack's from then on. Refused otherwise, naming them, while a \
         surface still names it: the ground (the terrain's own material or a terrain layer's \
         `made_of`), an entity's `material` component, a plate a character wears, or a collider \
         part of a model's asset (a round that meets a name the world does not have stops \
         there, which no command may cause on a running world). \
         Works on a running world too (AGENTS.md rule 6): the change is in the state hash and \
         the journal, and the document is untouched until the session keeps the result.",
        vec![param("name", T::String, NAME_DOC).required()],
        "null",
        json!({"name": "drywall"}),
    )
}

fn material_list_spec() -> CommandSpec {
    spec(
        "material.list",
        "List Materials",
        "The world's `materials` (what a round meets, what things are made of) and its \
         `surfaces` (what a tyre finds on a material: the world's own entries; the engine's \
         named ones are not listed: asphalt, concrete, gravel, grass, mud, deep_mud, sand, \
         ploughed_field, snow, ice). `from_packs` has the materials the packs give (their \
         materials.json) that the world has no entry of its own for: a name finds them too. \
         `unknown` has the names that parts of models and pieces of breakables give and that \
         neither has: those stop every round. The document does not change.",
        vec![],
        "{materials: {name: {resistance_mpa, hard?, ricochet_deg?, deflect_mrad_per_m?, \
         density_kg_m3?, wear?, spall?, effect?}}, from_packs?: {name: as in materials}, \
         unknown?: [{material, asset?, entity, name, entities, nearest?}], surfaces: {name: \
         {friction, rolling_resistance?, soft?}}}",
        json!({}),
    )
    .query()
}

fn material_list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let mut materials = Map::new();
    for (name, material) in &world.materials {
        materials.insert(name.clone(), material_json(material));
    }
    let from_packs: Map<String, Value> = world
        .pack_materials()
        .iter()
        .filter(|(name, _)| !world.materials.contains_key(*name))
        .map(|(name, material)| (name.clone(), material_json(material)))
        .collect();
    let mut surfaces = Map::new();
    for (name, surface) in &world.surfaces {
        let shown = serde_json::to_value(surface).map_err(failed)?;
        surfaces.insert(name.clone(), shown);
    }
    let mut out = Map::new();
    out.insert("materials".to_owned(), Value::Object(materials));
    if !from_packs.is_empty() {
        out.insert("from_packs".to_owned(), Value::Object(from_packs));
    }
    let unknown = world.unknown_materials(world.entities());
    if !unknown.is_empty() {
        out.insert("unknown".to_owned(), json!(unknown));
    }
    out.insert("surfaces".to_owned(), Value::Object(surfaces));
    Ok(Value::Object(out))
}

/// Adds `warnings` to the answer of a command that placed the entities `first` and up in
/// `world`: what their parts are said to be made of that nothing gives. Nothing without any.
pub(crate) fn warn_of_unknown(world: &World, first: EntityId, answer: &mut Map<String, Value>) {
    let placed = (first.0..world.next_entity_id().0).filter_map(|id| world.entity(EntityId(id)));
    let unknown = world.unknown_materials(placed);
    if !unknown.is_empty() {
        let said: Vec<String> = unknown.iter().map(ToString::to_string).collect();
        answer.insert("warnings".to_owned(), json!(said));
    }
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
                 to 0.5, recovery_mps?: 0 to 0.1, softening?: 0 to 1} (Bekker's and \
                 Mohr-Coulomb's constants, and `softening`, the share of its strength the \
                 ground loses when a cell of the runoff layer soaks it, design/run-water.md: \
                 sand 0.1, a ploughed field 0.4, mud 0.5, a snow road 0.6; `{}` is the \
                 engine's damp loam); null: firm ground.",
            ),
            param(
                "soak_mps",
                T::Number,
                "How fast the ground takes water once it is soaked, metres a second, 0 to 0.01: \
                 what a puddle drains into it at its slowest (design/run-water.md). Asphalt, \
                 concrete and ice take nothing (0), so any rain ponds on them; gravel and sand \
                 0.0001 take a shower as it falls; mud 0.000005. Left out: the engine's row \
                 for the name, else 0.000015.",
            ),
            param(
                "manning_n",
                T::Number,
                "Manning's roughness of a sheet of water over the ground, 0.001 to 1: how \
                 fast water runs off it (design/run-water.md). Asphalt 0.012, gravel 0.025, \
                 grass 0.15, a ploughed field 0.2. Left out: the engine's row for the name, \
                 else 0.05.",
            ),
        ],
        "{material, surface: {friction, rolling_resistance?, soft?, soak_mps?, manning_n?}}",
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
                ("softening", json!(0.5)),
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
        soak_mps: p.f64("soak_mps")?,
        manning_n: p.f64("manning_n")?,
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
