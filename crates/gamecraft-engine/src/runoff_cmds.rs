//! Water on the ground (`docs/design/run-water.md`): `water.pour`, `water.source`,
//! `runoff.set` and `query.water_depth`.
//!
//! Water a source, the rain or a pour puts on the ground runs over the height field in
//! cells ([`gamecraft_sim::runoff`]): downhill, into puddles, into the ground, and away into
//! the air. A pour writes what stands into the document's `runoff.cells` where nobody plays;
//! while the world plays the running world takes them over at once into its layer, which is
//! the truth then (AGENTS.md rule 6), and clears the document's again. A source is an entity
//! with a `runoff_source` component: a cubic metres a second into the cell under it. The
//! layer's numbers are the document's `runoff` section (`runoff.set`). What stands is asked
//! for with `query.water_depth`; a tyre on the ground and a character wading read it
//! (`vehicle.inspect` says so per wheel, `sim.state` counts it).

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Edit, Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::limits::{
    RUNOFF_CELL_MAX_M, RUNOFF_CELL_MIN_M, RUNOFF_CELLS_MAX, RUNOFF_DEPTH_MAX_M,
    RUNOFF_EVAPORATION_MAX_MPS, RUNOFF_POUR_MAX_M3, RUNOFF_RAIN_MAX_M_PER_S,
    RUNOFF_SOIL_STORE_MAX_M, RUNOFF_SOURCE_RATE_MAX_M3_PER_S,
};
use gamecraft_world::{
    Component, EVAPORATION_MPS_DEFAULT, EntityDraft, RAIN_M_PER_S_DEFAULT, Runoff, RunoffCell,
    RunoffSource, SOIL_STORE_M_DEFAULT, surface_at, water_areas,
};
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: pour_spec,
        handler: Handler::World(pour),
    },
    Registration {
        spec: source_spec,
        handler: Handler::World(source),
    },
    Registration {
        spec: set_spec,
        handler: Handler::World(set),
    },
    Registration {
        spec: depth_spec,
        handler: Handler::Query(depth),
    },
];

/// What the layer does, for the summaries.
const RUNS: &str = "On the ground the water runs: downhill from cell to cell, into puddles \
     and off the terrain's edge, into the ground under it (a soil takes it, asphalt and concrete \
     take none) and into the air once it stops raining (design/run-water.md).";

/// The `points` parameter of `query.water_depth`, as the spec documents it.
const POINTS_DOC: &str = "[[x, z], ...] points on the ground plane, in metres, at most 256: \
 the depth is read at each. Left out: every cell that holds water or a soaked ground, the \
 layer's (at most its cap) and, on a map with a sheet of rain water, the sheet's.";

fn pour_spec() -> CommandSpec {
    spec(
        "water.pour",
        "Pour Water",
        "Pours `volume_m3` of water on the ground at `at`: it stands in the cell of the \
         water layer there and runs from where it stands. Where nobody plays it is written \
         into the document's `runoff.cells`, as water standing there; while the world plays \
         the running world's layer takes it at once and the document keeps no cell (the game \
         master's move). While the world plays and the layer is full, the pour takes the \
         place of the cell that holds the least water under the drawn depth: the film's water \
         goes to the air. Off the terrain, or where a `water` component's water stands, \
         nothing is given: an error names what is wrong.",
        vec![
            param(
                "at",
                T::Point2,
                "Where the water is poured, on the ground plane.",
            )
            .required(),
            param(
                "volume_m3",
                T::Number,
                &format!(
                    "How much water, cubic metres: above 0 and at most {RUNOFF_POUR_MAX_M3}. A \
                     tank truck empties 10, a fire hose a tenth of one in a second. What stands \
                     deeper than {RUNOFF_DEPTH_MAX_M} m in the cell is refused with the most it \
                     takes."
                ),
            )
            .unit("m³")
            .required(),
        ],
        "{at: [x, z], volume_m3, cell: [ix, iz], cell_m, depth_m}: `depth_m` is how deep the \
         water stands in the cell after the pour (while playing: in the running world's layer).",
        json!({"at": [4, 2], "volume_m3": 2}),
    )
}

fn pour(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let Some(at) = p.point2("at")? else {
        return Err(bad("`at` is required: [x, z] on the ground plane"));
    };
    let Some(volume) = p.f64("volume_m3")? else {
        return Err(bad("`volume_m3` is required: how much water, in m³"));
    };
    if !volume.is_finite() || volume <= 0.0 || volume > RUNOFF_POUR_MAX_M3 {
        return Err(bad(format!(
            "`volume_m3` is {volume}: above 0 and at most {RUNOFF_POUR_MAX_M3}"
        )));
    }
    let ground = edit
        .ground(at[0], at[1])
        .map_err(|e| bad(format!("`at` [{}, {}]: {e}", at[0], at[1])))?;
    // Under a water component's surface nothing is held: the pour is refused by name.
    if let Some(under) = surface_at(&water_areas(&edit.world), at[0], at[1])
        && under.level > ground
    {
        let name = edit
            .world
            .entity(under.area.entity)
            .map(|e| e.name.as_str())
            .unwrap_or("");
        return Err(bad(format!(
            "`at` [{}, {}] is under the water of `{}` (entity {}): pour it on the ground",
            at[0], at[1], name, under.area.entity
        )));
    }
    let runoff = edit.world.runoff.get_or_insert_with(Runoff::default);
    let cell_m = runoff.cell_size();
    let Some(cell) = Runoff::cell_of(cell_m, at[0], at[1]) else {
        return Err(bad(format!(
            "`at` [{}, {}] is no cell of the layer: within {} cells of the origin",
            at[0],
            at[1],
            gamecraft_world::limits::RUNOFF_CELL_INDEX_MAX
        )));
    };
    let area = cell_m * cell_m;
    let index = runoff
        .cells
        .binary_search_by(|c| c.cell.cmp(&cell))
        .unwrap_or_else(|at_index| at_index);
    let before = runoff
        .cells
        .get(index)
        .filter(|c| c.cell == cell)
        .map_or(0.0, |c| c.depth_m);
    let depth_m = before + volume / area;
    if depth_m > RUNOFF_DEPTH_MAX_M {
        return Err(bad(format!(
            "`volume_m3` is {volume}: with what stands there it would be {depth_m} m deep in \
             one cell of {cell_m} m, above the {RUNOFF_DEPTH_MAX_M} m a cell holds; at most {} \
             fits there",
            (RUNOFF_DEPTH_MAX_M - before) * area
        )));
    }
    if before == 0.0 {
        if runoff.cells.len() >= RUNOFF_CELLS_MAX {
            return Err(bad(format!(
                "the document holds {} cells of water, the most it keeps ({RUNOFF_CELLS_MAX}): \
                 pour where a cell is, set a greater `cell_m` with runoff.set, or play the \
                 world, where the layer makes room for a pour",
                runoff.cells.len()
            )));
        }
        runoff.cells.insert(
            index,
            RunoffCell {
                cell,
                depth_m,
                wetness: 0.0,
            },
        );
    } else if let Some(c) = runoff.cells.get_mut(index) {
        c.depth_m = depth_m;
    }
    let answer = json!({
        "at": at,
        "volume_m3": volume,
        "cell": cell,
        "cell_m": cell_m,
        "depth_m": depth_m,
    });
    if edit.is_playing() {
        // The layer's word of it, once the running world took the cells over.
        let [x, z] = at;
        edit.after(move |result, session| {
            if let Some(sim) = session.live_mut()
                && let Some(map) = result.as_object_mut()
            {
                map.insert("depth_m".into(), json!(sim.runoff_depth_at(x, z)));
                map.insert("on_grid_m3".into(), json!(sim.runoff().on_grid_m3()));
            }
        });
    }
    Ok(answer)
}

fn source_spec() -> CommandSpec {
    spec(
        "water.source",
        "Water Source",
        "Places a source of water on the ground at `at`: an entity with a `runoff_source` \
         component, which gives `rate_m3_per_s` into the cell of the water layer under it \
         while the world plays, wherever it stands. A spring, a pump, a burst main. It is \
         removed with `entity.remove`, and `entity.set_component` changes its rate. Water the \
         rain cannot pour comes from one.",
        vec![
            param(
                "at",
                T::Point2,
                "Where the source stands, on the ground plane. It stands on the ground there.",
            )
            .required(),
            param(
                "rate_m3_per_s",
                T::Number,
                &format!(
                    "How much water comes out, cubic metres a second: above 0 and at most \
                     {RUNOFF_SOURCE_RATE_MAX_M3_PER_S}. A fire hose gives 0.05, a tank truck \
                     emptying 1, a burst main 5."
                ),
            )
            .unit("m³/s")
            .required(),
            param("name", T::String, "The entity's name. Left out: `Source`."),
        ],
        &format!("{{entity, name, at: [x, z], rate_m3_per_s}}. {RUNS}"),
        json!({"at": [-6, 3], "rate_m3_per_s": 0.05, "name": "Spring"}),
    )
}

fn source(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    let Some(at) = p.point2("at")? else {
        return Err(bad("`at` is required: [x, z] on the ground plane"));
    };
    let Some(rate) = p.f64("rate_m3_per_s")? else {
        return Err(bad(
            "`rate_m3_per_s` is required: how much water a second, in m³/s",
        ));
    };
    if !rate.is_finite() || rate <= 0.0 || rate > RUNOFF_SOURCE_RATE_MAX_M3_PER_S {
        return Err(bad(format!(
            "`rate_m3_per_s` is {rate}: above 0 and at most {RUNOFF_SOURCE_RATE_MAX_M3_PER_S}"
        )));
    }
    let ground = edit
        .ground(at[0], at[1])
        .map_err(|e| bad(format!("`at` [{}, {}]: {e}", at[0], at[1])))?;
    let name = p.str("name")?.unwrap_or("Source").to_string();
    let id = edit
        .world
        .add_entity(EntityDraft {
            name: name.clone(),
            position: [at[0], ground, at[1]],
            components: vec![Component::RunoffSource(RunoffSource {
                rate_m3_per_s: rate,
            })],
            ..EntityDraft::default()
        })
        .map_err(|e| bad(e.to_string()))?;
    Ok(json!({
        "entity": id,
        "name": name,
        "at": at,
        "rate_m3_per_s": rate,
    }))
}

fn set_spec() -> CommandSpec {
    spec(
        "runoff.set",
        "Set Runoff",
        "Sets the numbers of the water layer, the document's `runoff` section: the side of \
         its cells and how it rains, soaks and dries; only the fields given change, on the \
         document or, while playing, on the running world (a changed `cell_m` puts the water \
         on the new cells at once). The answer has the four as they stand, the defaults where \
         nothing was said. Not undoable while playing.",
        vec![
            param(
                "cell_m",
                T::Number,
                &format!(
                    "The side of a cell of the layer, metres: {RUNOFF_CELL_MIN_M} to \
                     {RUNOFF_CELL_MAX_M}. A finer cell follows the ground closer and costs \
                     more: the layer keeps at most {RUNOFF_CELLS_MAX} cells."
                ),
            )
            .unit("m"),
            param(
                "rain_m_per_s",
                T::Number,
                &format!(
                    "How hard `rain` 1 rains, metres of water a second: above 0 and at most \
                     {RUNOFF_RAIN_MAX_M_PER_S}. The default {RAIN_M_PER_S_DEFAULT} is 7.2 cm an \
                     hour, a heavy shower."
                ),
            )
            .unit("m/s"),
            param(
                "evaporation_mps",
                T::Number,
                &format!(
                    "How fast standing water dries into the air once it stops raining, metres a \
                     second: above 0 and at most {RUNOFF_EVAPORATION_MAX_MPS}. The default \
                     {EVAPORATION_MPS_DEFAULT} dries a puddle 5 cm deep in seventeen minutes."
                ),
            )
            .unit("m/s"),
            param(
                "soil_store_m",
                T::Number,
                &format!(
                    "How much water the ground under a cell takes before it is soaked, metres of \
                     depth: above 0 and at most {RUNOFF_SOIL_STORE_MAX_M}. The default \
                     {SOIL_STORE_M_DEFAULT}."
                ),
            )
            .unit("m"),
        ],
        "{runoff: {cell_m, rain_m_per_s, evaporation_mps, soil_store_m}}",
        json!({"rain_m_per_s": 0.00004, "evaporation_mps": 0.0001}),
    )
}

fn set(edit: &mut Edit<'_>, p: Params<'_>) -> Result<Value, CommandError> {
    if ["cell_m", "rain_m_per_s", "evaporation_mps", "soil_store_m"]
        .iter()
        .all(|name| !p.has(name) && !p.is_null(name))
    {
        return Err(bad(
            "give at least one of `cell_m`, `rain_m_per_s`, `evaporation_mps` and `soil_store_m`",
        ));
    }
    let mut runoff = edit.world.runoff.clone().unwrap_or_default();
    let number =
        |p: &Params<'_>, name: &str, max: f64| -> Result<Option<Option<f64>>, CommandError> {
            if p.is_null(name) {
                return Ok(Some(None));
            }
            match p.f64(name)? {
                None => Ok(None),
                Some(v) => {
                    if !v.is_finite() || v <= 0.0 || v > max {
                        return Err(bad(format!("`{name}` is {v}: above 0 and at most {max}")));
                    }
                    Ok(Some(Some(v)))
                }
            }
        };
    for (given, slot) in [
        (number(&p, "cell_m", RUNOFF_CELL_MAX_M)?, &mut runoff.cell_m),
        (
            number(&p, "rain_m_per_s", RUNOFF_RAIN_MAX_M_PER_S)?,
            &mut runoff.rain_m_per_s,
        ),
        (
            number(&p, "evaporation_mps", RUNOFF_EVAPORATION_MAX_MPS)?,
            &mut runoff.evaporation_mps,
        ),
        (
            number(&p, "soil_store_m", RUNOFF_SOIL_STORE_MAX_M)?,
            &mut runoff.soil_store_m,
        ),
    ] {
        if let Some(v) = given {
            *slot = v;
        }
    }
    // The document's own check, on an empty world, names what the ranges above cannot (a
    // `cell_m` below its minimum).
    let mut numbers = runoff.clone();
    numbers.cells.clear();
    crate::world_cmds::probe(|w| w.runoff = Some(numbers))?;
    edit.world.runoff = Some(runoff);
    let runoff = edit.world.runoff.clone().unwrap_or_default();
    Ok(json!({"runoff": {
        "cell_m": runoff.cell_size(),
        "rain_m_per_s": runoff.rain_rate(),
        "evaporation_mps": runoff.evaporation(),
        "soil_store_m": runoff.store_m(),
    }}))
}

fn depth_spec() -> CommandSpec {
    spec(
        "query.water_depth",
        "Water Depth",
        "How deep the water stands on the ground at `points`, and how soaked the ground under \
         it is: of the running world's layer while the world plays, else of the document's \
         `runoff.cells`. Each point says its cell, `depth_m`, `wetness` and its `state` (dry, \
         wet, or mud: soft ground soaked to half, or under more than 2 cm of water), what a \
         tyre and a wading character read there. With `ledger`, what became of all the water \
         the running world was given.",
        vec![
            param("points", T::Array, POINTS_DOC),
            param(
                "ledger",
                T::Boolean,
                "Also the ledger of the running world's layer: given, soaked, percolated, \
                 evaporated, spilled and refused, in m³. Default false. Nothing while nobody \
                 plays.",
            ),
        ],
        "{cell_m, sheet_cell_m?, water: [{at: [x, z], cell: [ix, iz], depth_m, wetness, state}], \
         cells, ledger: {given_m3, soaked_m3, percolated_m3, evaporated_m3, spilled_m3, \
         refused_m3}?}",
        json!({"points": [[0, 0], [10, 4]]}),
    )
    .query()
}

fn depth(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let points = match p.value("points") {
        None => None,
        Some(Value::Array(points)) => {
            if points.len() > POINTS_MAX {
                return Err(bad(format!(
                    "`points` has {} points: at most {POINTS_MAX}",
                    points.len()
                )));
            }
            Some(points)
        }
        Some(_) => return Err(bad("`points` is a list of [x, z] points")),
    };
    // A point as it stands in the document (its `runoff.cells` and `runoff.sheet`), else as
    // the running world's layer and sheet hold it. `cell_m` is the size of the cell the point
    // was read at: the layer's, or the sheet's for a cell of the sheet.
    let world = session.current_world();
    let sheet_cell_m = match session.live() {
        Some(sim) => sim.runoff().sheet_cell_m(),
        None => world.runoff.clone().unwrap_or_default().sheet_cell_size(),
    };
    // The size of the cell a point is read at: the sheet's where the map has one and the
    // layer holds no cell there, else the layer's.
    let read_at = |x: f64, z: f64| -> f64 {
        match session.live() {
            Some(sim) => sim.runoff().read_cell_m_at(x, z),
            None => {
                let runoff = world.runoff.clone().unwrap_or_default();
                if Runoff::cell_of(runoff.cell_size(), x, z)
                    .is_some_and(|cell| runoff.find(cell).is_ok())
                {
                    runoff.cell_size()
                } else {
                    runoff.sheet_cell_size().unwrap_or(runoff.cell_size())
                }
            }
        }
    };
    let read = |x: f64, z: f64, cell_m: f64| -> Result<Value, CommandError> {
        if !x.is_finite() || !z.is_finite() {
            return Err(bad(format!(
                "`points` holds [{x}, {z}]: two finite numbers each"
            )));
        }
        let (depth_m, wetness, state) = match session.live() {
            Some(sim) => (
                sim.runoff().depth_at(x, z),
                sim.runoff().wetness_at(x, z),
                sim.runoff_state_at(x, z),
            ),
            None => {
                let runoff = world.runoff.clone().unwrap_or_default();
                let soft = world.surface(world.ground_material_name()).soft.is_some();
                let state = gamecraft_world::cell_state(
                    runoff.wetness_at(x, z),
                    runoff.depth_at(x, z),
                    soft,
                    world.environment.ground_wetness(),
                );
                (runoff.depth_at(x, z), runoff.wetness_at(x, z), state)
            }
        };
        Ok(json!({
            "at": [x, z],
            "cell": Runoff::cell_of(cell_m, x, z).map(Value::from).unwrap_or(Value::Null),
            "depth_m": depth_m,
            "wetness": wetness,
            "state": state.name(),
        }))
    };
    let water: Vec<Value> = match &points {
        Some(points) => points
            .iter()
            .map(|point| match point.as_array() {
                Some(point) if point.len() == 2 => {
                    let x = point.first().and_then(Value::as_f64).unwrap_or(f64::NAN);
                    let z = point.get(1).and_then(Value::as_f64).unwrap_or(f64::NAN);
                    // The cell named is the one the depth was read from: the layer's where
                    // it holds one, else the sheet's.
                    let cell_m = read_at(x, z);
                    read(x, z, cell_m)
                }
                _ => Err(bad("`points` is a list of [x, z] points")),
            })
            .collect::<Result<_, _>>()?,
        None => {
            // Every cell of the layer and of the sheet, each at its own size.
            let cells: Vec<([f64; 2], f64)> = match session.live() {
                Some(sim) => {
                    let fine = sim.runoff().cell_m();
                    let sheet = sim.runoff().sheet_cell_m().unwrap_or(fine);
                    sim.runoff()
                        .read()
                        .map(|r| (Runoff::centre_of(r.cell, fine), fine))
                        .chain(
                            sim.runoff()
                                .sheet_read()
                                .map(|r| (Runoff::centre_of(r.cell, sheet), sheet)),
                        )
                        .collect()
                }
                None => world
                    .runoff
                    .iter()
                    .flat_map(|runoff| {
                        let fine = runoff.cell_size();
                        let sheet = runoff.sheet_cell_size().unwrap_or(fine);
                        runoff
                            .cells
                            .iter()
                            .map(move |c| (Runoff::centre_of(c.cell, fine), fine))
                            .chain(
                                runoff
                                    .sheet
                                    .iter()
                                    .map(move |c| (Runoff::centre_of(c.cell, sheet), sheet)),
                            )
                    })
                    .collect(),
            };
            cells
                .into_iter()
                .map(|([x, z], cell_m)| read(x, z, cell_m))
                .collect::<Result<_, _>>()?
        }
    };
    let cell_m = session
        .live()
        .map(|sim| sim.runoff().cell_m())
        .unwrap_or_else(|| world.runoff.clone().unwrap_or_default().cell_size());
    let mut answer = json!({
        "cell_m": cell_m,
        "cells": water.len(),
        "water": water,
    });
    // Only on a map with a sheet: a smaller map keeps the answer it always had.
    if let (Some(sheet_cell_m), Some(map)) = (sheet_cell_m, answer.as_object_mut()) {
        map.insert("sheet_cell_m".into(), json!(sheet_cell_m));
    }
    if p.bool("ledger")? == Some(true)
        && let Some(map) = answer.as_object_mut()
    {
        map.insert(
            "ledger".into(),
            match session.live() {
                Some(sim) => {
                    let ledger = sim.runoff().ledger();
                    json!({
                        "given_m3": ledger.given_m3,
                        "soaked_m3": ledger.soaked_m3,
                        "percolated_m3": ledger.percolated_m3,
                        "evaporated_m3": ledger.evaporated_m3,
                        "spilled_m3": ledger.spilled_m3,
                        "refused_m3": ledger.refused_m3,
                    })
                }
                None => Value::Null,
            },
        );
    }
    Ok(answer)
}

/// At most this many points a query reads.
const POINTS_MAX: usize = 256;
