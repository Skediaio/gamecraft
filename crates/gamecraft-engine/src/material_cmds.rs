//! The materials and the surfaces of a world by command: `material.add`, `material.remove`
//! and `material.list`, `surface.set` and `surface.remove` (`docs/design/ballistics.md`,
//! `docs/design/physics.md`, *Vehicles*). Until 2026-12-07 the two tables could only be edited
//! in a world's file, so a world built with commands alone could not say its ground is grass
//! or mud (`examples/ridgeback-run` needs both).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::road_cmds::parse_object;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use crate::world_cmds::probe;
use gamecraft_world::{Material, SoftGround, Surface, Wear, is_material_name};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: material_add_spec,
        handler: Handler::World(material_add),
    },
    Registration {
        spec: material_remove_spec,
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
    Ok(json!({"name": name, "material": material_json(&edit.world, &name)}))
}

/// One material as `material.list` and `material.add` show it: its fields as the document
/// writes them.
fn material_json(world: &gamecraft_world::World, name: &str) -> Value {
    world
        .materials
        .get(name)
        .and_then(|m| serde_json::to_value(m).ok())
        .unwrap_or(Value::Null)
}

fn material_remove_spec() -> CommandSpec {
    spec(
        "material.remove",
        "Remove Material",
        "Takes a material out of the world's `materials`. It refuses while something names \
         it: the terrain's `material`, a terrain layer's `made_of` or an entity's `made_of`; \
         give those another material first. One undo step.",
        vec![param("name", T::String, "The material's name.").required()],
        "{name}",
        json!({"name": "drywall"}),
    )
}

fn material_remove(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let name = p.str("name")?.unwrap_or_default().to_owned();
    if !edit.world.materials.contains_key(&name) {
        let known: Vec<&str> = edit.world.materials.keys().map(String::as_str).collect();
        let hint = crate::spec::nearest(&name, known.iter().copied())
            .map(|n| format!("; the nearest is \"{n}\""))
            .unwrap_or_default();
        let list = if known.is_empty() {
            "the world has no materials; material.add makes one".to_owned()
        } else {
            format!("the world's materials are {}", known.join(", "))
        };
        return Err(bad(format!("no material is called {name:?}{hint}; {list}")));
    }
    // What names it: the ground first, then the layers, then the entities in id order.
    let mut namers: Vec<String> = Vec::new();
    if edit.world.ground_material_name() == Some(name.as_str()) {
        namers.push("the terrain's `material`".to_owned());
    }
    if let Some(terrain) = &edit.world.terrain {
        for (i, layer) in terrain.layers.iter().enumerate() {
            if layer.made_of.as_deref() == Some(name.as_str()) {
                namers.push(format!("the terrain layer {i} (`{}`)", layer.name));
            }
        }
    }
    for entity in edit.world.entities() {
        if let Some(made_of) = entity.made_of()
            && made_of.material == name
        {
            namers.push(format!(
                "the entity {} ({})",
                entity.id.0,
                if entity.name.is_empty() {
                    "unnamed"
                } else {
                    entity.name.as_str()
                }
            ));
        }
    }
    if !namers.is_empty() {
        return Err(bad(format!(
            "material {name:?} is named by {}; give those another material first (terrain.set, \
             terrain.layers, entity.set_component)",
            namers.join(", ")
        )));
    }
    edit.world.materials.remove(&name);
    Ok(json!({"name": name}))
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
