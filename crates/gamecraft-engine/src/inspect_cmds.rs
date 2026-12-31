//! `world.inspect`: everything about the current world as JSON.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: inspect_spec,
    handler: Handler::Query(inspect),
}];

/// Most entities one `world.inspect` lists.
pub const MAX_INSPECT_LIMIT: u64 = 1000;
/// Entities `world.inspect` lists when `limit` is left out.
const DEFAULT_INSPECT_LIMIT: u64 = 200;

fn inspect_spec() -> CommandSpec {
    spec(
        "world.inspect",
        "Inspect World",
        "Describes the current world (the running world while playing): name, seed, terrain, \
         environment, sun, moon and sidereal time, the view it is played in, the materials, its sound settings \
         (sound.set), its collision layers (collision_layers: default first; physics.set), how the sides stand to each other (sides: {default, pairs: [{a, b, relation}]}; side.relation), the prefabs, the scenario's variables, objectives and trigger count \
         (scenario.inspect has the triggers), and its entities in id order, a page at a time.",
        vec![
            param(
                "entities",
                T::Boolean,
                "List the entities; false leaves the list out.",
            )
            .default(json!(true)),
            param("limit", T::Integer, "Most entities listed, 1 to 1000.").default(json!(200)),
            param("offset", T::Integer, "Entities skipped first, in id order.").default(json!(0)),
        ],
        "{name, seed, revision, playing, tick (null when not playing), terrain: null | \
         {size_m, cell_m, source, layers: [names], paint_rules, edits (counts; terrain.edits \
         lists them), cols, rows, min_height_m, max_height_m, material? (the ground's, when it \
         names one)}, materials?: {name: {resistance_mpa, hard, ricochet_deg, \
         deflect_mrad_per_m, density_kg_m3, wear?: {radius_m, loss_m_per_j, fails_after_j?}}} (the \
         world's table, when it has one, every field, the wear only for a material that \
         declares it; \
         design/ballistics.md), surfaces?: {name: {friction, rolling_resistance?, soft?: {n, \
         k_c_pa, k_phi_pa, cohesion_pa, friction_angle_deg, slip_sinkage_m, recovery_mps, softening}}} \
         (the world's own, when it defines any: what a tyre finds on a surface of that material, \
         and the ground a wheel sinks into where it is soft; the engine's named ones, asphalt \
         to snow, are not listed; design/vehicle-dynamics.md), deformation?: {cells, \
         deepest_m} (the ruts a kept run left in the document; design/vehicle-dynamics.md, \
         *Step 4*), \
         environment, sun: \
         {azimuth_deg, elevation_deg, direction, above_horizon}, moon: {azimuth_deg, \
         elevation_deg, direction, above_horizon, illuminated, waxing, phase_angle_deg}, \
         sidereal_deg, sides: {default: \"friend\" | \"neutral\" | \"enemy\", pairs: [{a, b, relation}]}, \
         view: {start, third_person, \
         crosshair, game_master, hud_profiles?, fov_y_deg?, camera?}, sound: null | {threshold_db, air_db_per_km, solid_db, footstep: {stride_m, \
         walk_db, run_db, crouch_db, prone_db}, impact_db, flyby_m}, entity_count, vars: {name: value}, objectives: [{id, title, status, \
         hidden}], trigger_count, prefabs: [{id, name, components, children, instances, \
         instance_count}], entities: [{id, name, \
         position, rotation_y_deg, pitch_deg? and roll_deg? (only when they are not 0, as in \
         the file), scale, prefab?, parent?, layer? (left out: the default layer), \
         components (effective)}], \
         truncated, history: {can_undo, \
         can_redo}}",
        json!({"limit": 10}),
    )
    .query()
}

fn inspect(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let list = p.bool("entities")?.unwrap_or(true);
    let limit = p.u64("limit")?.unwrap_or(DEFAULT_INSPECT_LIMIT);
    if !(1..=MAX_INSPECT_LIMIT).contains(&limit) {
        return Err(bad(format!(
            "`limit` is {limit}; it must be from 1 to {MAX_INSPECT_LIMIT}; page with `offset`"
        )));
    }
    let offset = p.u64("offset")?.unwrap_or(0);
    let world = session.current_world();
    let terrain = match &world.terrain {
        None => Value::Null,
        Some(t) => {
            let source = serde_json::to_value(&t.source).map_err(failed)?;
            let mut v = Map::new();
            v.insert("size_m".into(), json!(t.size_m));
            v.insert("cell_m".into(), json!(t.cell_m));
            v.insert("source".into(), source);
            let layers: Vec<&str> = t.layers.iter().map(|l| l.name.as_str()).collect();
            v.insert("layers".into(), json!(layers));
            v.insert("paint_rules".into(), json!(t.paint_rules.len()));
            v.insert("edits".into(), json!(t.edits.len()));
            if let Some(material) = &t.material {
                v.insert("material".into(), json!(material));
            }
            if let Some(field) = session.current_heights() {
                let (lo, hi) = field.height_range();
                v.insert("cols".into(), json!(field.cols()));
                v.insert("rows".into(), json!(field.rows()));
                v.insert("min_height_m".into(), json!(f64::from(lo)));
                v.insert("max_height_m".into(), json!(f64::from(hi)));
            }
            Value::Object(v)
        }
    };
    let sun = world.environment.sun();
    let summary = json!({
        "name": world.name,
        "seed": world.seed,
        "revision": session.revision(),
        "playing": session.is_playing(),
        "tick": session.live().map(|s| s.tick()),
        "terrain": terrain,
        "environment": crate::world_cmds::environment_json(&world.environment)?,
        "view": crate::view_cmds::view_json(&world.view),
        "sound": crate::sound_cmds::sound_of(world),
        "audio": crate::audio_cmds::audio_of(world),
        "collision_layers": crate::physics_cmds::layers_json(world),
        "sides": crate::side_cmds::sides_json(world),
        "sun": {
            "azimuth_deg": sun.azimuth_deg,
            "elevation_deg": sun.elevation_deg,
            "direction": sun.direction,
            "above_horizon": sun.elevation_deg > 0.0,
        },
        "moon": crate::world_cmds::moon_json(&world.environment),
        // The local sidereal time: the right ascension on the meridian (the stars' clock).
        "sidereal_deg": world.environment.sidereal_rotation(),
        "entity_count": world.entity_count(),
        "vars": serde_json::to_value(&world.vars).map_err(failed)?,
        "objectives": serde_json::to_value(&world.objectives).map_err(failed)?,
        "trigger_count": world.triggers.len(),
        "history": {"can_undo": session.can_undo(), "can_redo": session.can_redo()},
    });
    let Value::Object(mut out) = summary else {
        return Err(failed("the world summary is not an object"));
    };
    let prefabs = world
        .prefabs
        .iter()
        .map(|prefab| crate::prefab_cmds::prefab_json(world, prefab))
        .collect::<Result<Vec<_>, _>>()?;
    out.insert("prefabs".into(), Value::Array(prefabs));
    if !world.materials.is_empty() {
        let mut materials = Map::new();
        for (name, m) in &world.materials {
            // Every field, whatever the file leaves out as the default: an agent reads this.
            materials.insert(name.clone(), crate::material_cmds::material_json(m));
        }
        out.insert("materials".into(), Value::Object(materials));
    }
    // Those the packs give, by name only: material.list has their numbers.
    if !world.pack_materials().is_empty() {
        let names: Vec<&String> = world.pack_materials().keys().collect();
        out.insert("pack_materials".into(), json!(names));
    }
    // The world's own surfaces, every field; the engine's named ones are not listed.
    if !world.surfaces.is_empty() {
        let surfaces: Map<String, Value> = world
            .surfaces
            .iter()
            .map(|(name, surface)| {
                let mut json = json!({ "friction": surface.friction });
                if let (Value::Object(fields), Some(rolling)) =
                    (&mut json, surface.rolling_resistance)
                {
                    fields.insert("rolling_resistance".into(), json!(rolling));
                }
                if let Some(soft) = surface.soft
                    && let Value::Object(fields) = &mut json
                {
                    fields.insert("soft".into(), json!(soft));
                }
                (name.clone(), json)
            })
            .collect();
        out.insert("surfaces".into(), Value::Object(surfaces));
    }
    // How the world is shared, where it says so (`network.set`).
    if world.network.is_some() {
        out.insert(
            "network".into(),
            crate::network_cmds::network_json(world.network.as_ref()),
        );
    }
    // The ruts the document keeps (a run a session kept): how many cells, and the deepest.
    if let Some(deformation) = &world.deformation {
        let deepest_m = deformation
            .cells
            .iter()
            .map(|cell| cell.depth_m)
            .fold(0.0, f64::max);
        out.insert(
            "deformation".into(),
            json!({"cells": deformation.cells.len(), "deepest_m": deepest_m}),
        );
    }
    // The water layer's numbers and the cells the document keeps (`design/run-water.md`):
    // while the world plays the running world's layer holds them (`query.water_depth`).
    if let Some(runoff) = &world.runoff {
        out.insert(
            "runoff".into(),
            json!({
                "cell_m": runoff.cell_size(),
                "rain_m_per_s": runoff.rain_rate(),
                "evaporation_mps": runoff.evaporation(),
                "soil_store_m": runoff.store_m(),
                "cells": runoff.cells.len(),
                "on_grid_m3": runoff
                    .cells
                    .iter()
                    .map(|cell| cell.depth_m)
                    .sum::<f64>()
                    * runoff.cell_size()
                    * runoff.cell_size(),
            }),
        );
        // The sheet of rain water a kept run left (`design/run-water.md`, *The sheet*): only
        // where the document keeps one.
        // The sheet of rain water a kept run left (`design/run-water.md`, *The sheet*): only
        // where the document keeps one.
        if let (Some(sheet_cell_m), Some(map)) = (
            runoff.sheet_cell_size(),
            out.get_mut("runoff").and_then(Value::as_object_mut),
        ) {
            map.insert(
                "sheet".into(),
                json!({
                    "cell_m": sheet_cell_m,
                    "cells": runoff.sheet.len(),
                    "on_grid_m3": runoff
                        .sheet
                        .iter()
                        .map(|cell| cell.depth_m)
                        .sum::<f64>()
                        * sheet_cell_m
                        * sheet_cell_m,
                }),
            );
        }
    }
    // The world's sheets, as the file holds them (`design/sprites.md`).
    if !world.sheets.is_empty() {
        let sheets: Map<String, Value> = world
            .sheets
            .iter()
            .map(|(name, sheet)| {
                (
                    name.clone(),
                    json!({"image": sheet.image, "grid": sheet.grid}),
                )
            })
            .collect();
        out.insert("sheets".into(), Value::Object(sheets));
    }
    if list {
        let skip = usize::try_from(offset).unwrap_or(usize::MAX);
        let take = usize::try_from(limit).unwrap_or(0);
        let mut entities = Vec::new();
        for e in world.entities().skip(skip).take(take) {
            entities.push(serde_json::to_value(e).map_err(failed)?);
        }
        out.insert("entities".into(), Value::Array(entities));
        out.insert(
            "truncated".into(),
            json!(skip.saturating_add(take) < world.entity_count()),
        );
    }
    Ok(Value::Object(out))
}
