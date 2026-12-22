//! Water that runs over the terrain (`docs/design/run-water.md`): the document's `runoff`
//! section is written only where it says something, a bad number names its field, the kept
//! cells re-grid, a cell's wetness picks a surface, and the engine's rows say how the ground
//! takes water.

use crate::limits::{RUNOFF_CELLS_MAX, RUNOFF_DEPTH_MAX_M};
use crate::runoff::cell_state;
use crate::tests::example_world;
use crate::{
    CHEZY_PER_MANNING, Component, EntityDraft, EntityId, Runoff, RunoffCell, RunoffSource,
    SoftGround, Surface, Terrain, TerrainSource, World,
};
use gamecraft_math::Portable;
use serde_json::{Value, json};

fn site() -> World {
    let mut w = World::new("site", 7);
    w.terrain = Some(Terrain::new(
        64.0,
        2.0,
        TerrainSource::Flat { height_m: 0.0 },
    ));
    w
}

fn puddle(cell: [i64; 2], depth_m: f64, wetness: f64) -> RunoffCell {
    RunoffCell {
        cell,
        depth_m,
        wetness,
    }
}

fn error(w: &mut World) -> String {
    w.validate().unwrap_err().to_string()
}

fn set_runoff(w: &mut World, runoff: Runoff) -> String {
    w.runoff = Some(runoff);
    error(w)
}

fn document(w: &World) -> Value {
    serde_json::from_str(&w.to_json().unwrap()).unwrap()
}

#[test]
fn the_document_writes_the_layer_only_where_it_says_something() {
    // Nothing said: no section, and a world with the empty layer writes the same text.
    let plain = site();
    assert!(document(&plain).get("runoff").is_none());
    let mut same = site();
    same.runoff = Some(Runoff::default());
    assert_eq!(same.to_json().unwrap(), plain.to_json().unwrap());
    // A number said, and a cell: written, and read back the same.
    let mut w = site();
    w.runoff = Some(Runoff {
        cell_m: Some(8.0),
        cells: vec![puddle([1, -2], 0.05, 0.25), puddle([2, -2], 0.0, 0.5)],
        ..Runoff::default()
    });
    let text = w.to_json().unwrap();
    assert_eq!(
        document(&w)["runoff"],
        json!({"cell_m": 8.0, "cells": [
            {"cell": [1, -2], "depth_m": 0.05, "wetness": 0.25},
            {"cell": [2, -2], "depth_m": 0.0, "wetness": 0.5}
        ]})
    );
    assert_eq!(World::from_json(&text).unwrap(), w);
    w.validate().unwrap();
    // The water is found from a point, at the layer's own cell size.
    let layer = w.runoff_layer().unwrap();
    assert_eq!(layer.cell_size(), 8.0);
    assert_eq!(layer.depth_at(14.0, -12.0), 0.05);
    assert_eq!(layer.wetness_at(20.0, -12.0), 0.5);
    assert_eq!(layer.depth_at(-30.0, 30.0), 0.0);
    assert_eq!(Runoff::default().cell_size(), 4.0);
    assert_eq!(Runoff::default().rain_rate(), 2.0e-5);
    assert_eq!(Runoff::default().evaporation(), 5.0e-5);
    assert_eq!(Runoff::default().store_m(), 0.002);
}

#[test]
fn a_number_that_is_not_allowed_names_its_field() {
    let mut w = site();
    let e = set_runoff(
        &mut w,
        Runoff {
            cell_m: Some(0.5),
            ..Runoff::default()
        },
    );
    assert!(
        e.contains("runoff.cell_m") && e.contains("0.5") && e.contains("1"),
        "{e}"
    );
    let e = set_runoff(
        &mut w,
        Runoff {
            cell_m: Some(65.0),
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.cell_m") && e.contains("64"), "{e}");
    let e = set_runoff(
        &mut w,
        Runoff {
            rain_m_per_s: Some(0.0),
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.rain_m_per_s"), "{e}");
    let e = set_runoff(
        &mut w,
        Runoff {
            evaporation_mps: Some(2.0e-3),
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.evaporation_mps"), "{e}");
    let e = set_runoff(
        &mut w,
        Runoff {
            soil_store_m: Some(-1.0),
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.soil_store_m"), "{e}");
    // Cells: out of order, alike, too deep, too wet, off the terrain, and without a terrain.
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([2, 0], 0.1, 0.0), puddle([1, 0], 0.1, 0.0)],
            ..Runoff::default()
        },
    );
    assert!(
        e.contains("runoff.cells[1].cell") && e.contains("in order"),
        "{e}"
    );
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([1, 0], 0.1, 0.0), puddle([1, 0], 0.2, 0.0)],
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.cells[1].cell"), "{e}");
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([1, 0], RUNOFF_DEPTH_MAX_M + 1.0, 0.0)],
            ..Runoff::default()
        },
    );
    assert!(
        e.contains("runoff.cells[0].depth_m") && e.contains("50"),
        "{e}"
    );
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([1, 0], 0.1, 1.5)],
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.cells[0].wetness"), "{e}");
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([1, 0], 0.1, f64::NAN)],
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.cells[0].wetness"), "{e}");
    // Nothing said of a cell that holds no water and no soak.
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([1, 0], 0.0, 0.0)],
            ..Runoff::default()
        },
    );
    assert!(e.contains("runoff.cells[0]"), "{e}");
    // A 64 m terrain about the origin: cells of 4 m run from -8 to 7.
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([8, 0], 0.1, 0.0)],
            ..Runoff::default()
        },
    );
    assert!(
        e.contains("runoff.cells[0].cell") && e.contains("terrain's square") && e.contains("64"),
        "{e}"
    );
    let e = set_runoff(
        &mut w,
        Runoff {
            cells: vec![puddle([-9, 0], 0.1, 0.0)],
            ..Runoff::default()
        },
    );
    assert!(e.contains("terrain's square"), "{e}");
    // At the cap, and past it: a square of 1 km holds 256 x 256 cells of 4 m.
    let mut big = World::new("big", 7);
    big.terrain = Some(Terrain::new(
        1024.0,
        4.0,
        TerrainSource::Flat { height_m: 0.0 },
    ));
    let cells: Vec<RunoffCell> = (0..RUNOFF_CELLS_MAX as i64)
        .map(|i| puddle([i / 256 - 128, i % 256 - 128], 0.001, 0.0))
        .collect();
    big.runoff = Some(Runoff {
        cells: cells.clone(),
        ..Runoff::default()
    });
    big.validate().unwrap();
    let mut more = cells.clone();
    more.push(puddle([0, 0], 0.001, 0.0));
    big.runoff = Some(Runoff {
        cells: more,
        ..Runoff::default()
    });
    let e = error(&mut big);
    assert!(e.contains("runoff.cells") && e.contains("32768"), "{e}");
    // Without a terrain no cell is kept.
    let mut bare = World::new("bare", 7);
    bare.terrain = None;
    let e = set_runoff(
        &mut bare,
        Runoff {
            cells: vec![puddle([0, 0], 0.1, 0.0)],
            ..Runoff::default()
        },
    );
    assert!(
        e.contains("runoff.cells") && e.contains("no terrain"),
        "{e}"
    );
}

#[test]
fn the_cells_regrid_into_the_cells_that_hold_their_centres() {
    // Two cells of 4 m into one of 8 m: the water of both, and the soak by area.
    let fine = Runoff {
        cells: vec![puddle([0, 0], 0.1, 0.2), puddle([1, 0], 0.3, 0.6)],
        ..Runoff::default()
    };
    let coarse = fine.regridded(8.0);
    assert_eq!(
        coarse.cells,
        vec![puddle([0, 0], 0.1 * 16.0 / 64.0 + 0.3 * 16.0 / 64.0, 0.4)]
    );
    assert_eq!(coarse.cell_m, Some(8.0));
    // One cell of 4 m into the cell of 2 m that holds its centre: all its water, four times
    // as deep.
    let one = Runoff {
        cells: vec![puddle([1, 1], 0.08, 0.5)],
        ..Runoff::default()
    };
    let finer = one.regridded(2.0);
    assert_eq!(finer.cells, vec![puddle([3, 3], 0.32, 0.5)]);
    // The same size: the same layer.
    assert_eq!(one.regridded(4.0), one);
    let sized = Runoff::default().regridded(8.0);
    assert!(sized.cells.is_empty());
    assert_eq!(sized.cell_m, Some(8.0));
}

#[test]
fn how_much_soaked_ground_gives_way_is_the_ground_s_own() {
    // The strength of soft ground is its two moduli and its cohesion: soaked (wetness 1) each
    // keeps `1 - softening` of itself, the same share. The rest is not strength and stays.
    let keeps = |ground: SoftGround| {
        let wet = ground.softened(1.0);
        assert_eq!(
            (
                wet.n,
                wet.friction_angle_deg,
                wet.slip_sinkage_m,
                wet.recovery_mps,
            ),
            (
                ground.n,
                ground.friction_angle_deg,
                ground.slip_sinkage_m,
                ground.recovery_mps,
            )
        );
        [
            wet.k_c_pa / ground.k_c_pa,
            wet.k_phi_pa / ground.k_phi_pa,
            wet.cohesion_pa / ground.cohesion_pa,
        ]
    };
    let near = |got: f64, want: f64, name: &str| {
        assert!((got - want).abs() < 1e-12, "{name}: {got} against {want}");
    };
    // Sand drains: its strength is its friction, which water barely touches, so soaked it
    // keeps nine tenths of it.
    for share in keeps(SoftGround::SAND) {
        near(share, 0.9, "sand");
    }
    // Mud and deep mud, the engine's damp and saturated loams: half, as every ground lost
    // until the ground said so itself. A tilled loam keeps three fifths.
    for ground in [SoftGround::MUD, SoftGround::DEEP_MUD] {
        for share in keeps(ground) {
            near(share, 0.5, "mud");
        }
    }
    for share in keeps(SoftGround::PLOUGHED_FIELD) {
        near(share, 0.6, "a ploughed field");
    }
    // A snow road under water is melting: wet snow is on its way to slush, which holds
    // nearly nothing.
    for share in keeps(SoftGround::SNOW) {
        near(share, 0.4, "a snow road");
    }
    // Half soaked, half the loss.
    near(
        SoftGround::SAND.softened(0.5).k_phi_pa / SoftGround::SAND.k_phi_pa,
        0.95,
        "sand at half soaked",
    );
    // The engine's gravel is firm: soaked under water there is no soft ground to weaken, and
    // only the tyre's grip reads the water.
    let gravel = Surface::named("gravel").unwrap();
    assert_eq!(gravel.in_runoff(1.0, 1.0, 0.05).soft, None);
    // A `soft` block that leaves `softening` out takes the default, half: a world's clay, read
    // with the engine's mud's numbers. A world says it per surface, and it is written only
    // where said.
    let own = World::from_json(
        r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1, "surfaces":
        {"clay": {"friction": 0.5, "soft": {"k_phi_pa": 300000.0}},
         "gravel": {"friction": 0.6, "rolling_resistance": 0.025, "soft": {"softening": 0.1}}}}"#,
    )
    .unwrap();
    let clay = own.surface(Some("clay")).soft.unwrap();
    assert_eq!((clay.softening, clay.k_phi_pa), (0.5, 300000.0));
    for share in keeps(own.surface(Some("gravel")).soft.unwrap()) {
        near(share, 0.9, "the world's soft gravel");
    }
    let json: Value = serde_json::from_str(&own.to_json().unwrap()).unwrap();
    assert_eq!(
        json["surfaces"]["clay"]["soft"],
        json!({"k_phi_pa": 300000.0})
    );
    assert_eq!(
        json["surfaces"]["gravel"]["soft"],
        json!({"softening": 0.1})
    );
    assert_eq!(
        World::from_json(&own.to_json().unwrap()).unwrap().surfaces,
        own.surfaces
    );
    own.validate().unwrap();
    // Out of range, or not a number: refused by its field.
    for value in [-0.1, 1.5] {
        let mut w = example_world();
        w.surfaces.insert(
            "clay".into(),
            Surface {
                soft: Some(SoftGround {
                    softening: value,
                    ..SoftGround::MUD
                }),
                ..Surface::grip(0.5)
            },
        );
        assert!(
            error(&mut w).contains("surfaces.clay.soft.softening"),
            "{value}"
        );
    }
    // A wetness that is no number weakens nothing; neither does a softening that is none (a
    // document is refused one: above), nor does the ground lose its own softening by it. A
    // softening past 1, which only code can make, soaks the ground whole.
    assert_eq!(SoftGround::SAND.softened(f64::NAN), SoftGround::SAND);
    let odd = SoftGround {
        softening: f64::NAN,
        ..SoftGround::SAND
    };
    let wet = odd.softened(1.0);
    assert_eq!(
        (wet.k_c_pa, wet.k_phi_pa, wet.cohesion_pa),
        (
            SoftGround::SAND.k_c_pa,
            SoftGround::SAND.k_phi_pa,
            SoftGround::SAND.cohesion_pa
        )
    );
    let whole = SoftGround {
        softening: 7.0,
        ..SoftGround::SAND
    }
    .softened(1.0);
    assert_eq!(
        (whole.k_c_pa, whole.k_phi_pa, whole.cohesion_pa),
        (0.0, 0.0, 0.0)
    );
}

#[test]
fn the_state_of_a_cell_follows_its_wetness_its_water_and_its_ground() {
    use crate::runoff::CellState::{Dry, Mud, Wet};
    assert_eq!(cell_state(0.05, 0.0, false, 0.0), Dry);
    assert_eq!(cell_state(0.09, 0.0, true, 0.0), Dry);
    // The rain's wetness counts: a dry cell under a wet ground is wet.
    assert_eq!(cell_state(0.0, 0.0, false, 0.1), Wet);
    assert_eq!(cell_state(0.1, 0.0, false, 0.0), Wet);
    // Water standing, however little.
    assert_eq!(cell_state(0.0, 0.001, false, 0.0), Wet);
    // Mud: soft ground from half soaked, or under more than 2 cm of water; firm ground never.
    assert_eq!(cell_state(0.5, 0.0, true, 0.0), Mud);
    assert_eq!(cell_state(0.49, 0.0, true, 0.0), Wet);
    assert_eq!(cell_state(0.0, 0.021, true, 0.0), Mud);
    assert_eq!(cell_state(0.0, 0.02, true, 0.0), Wet);
    assert_eq!(cell_state(0.9, 0.0, false, 0.0), Wet);
    assert_eq!(cell_state(0.9, 0.5, false, 0.0), Wet);
    assert_eq!(cell_state(0.3, 0.0, true, 0.8), Mud);
    // No number: dry, and the names are the ones the query writes.
    assert_eq!(cell_state(f64::NAN, 0.0, false, f64::NAN), Dry);
    assert_eq!((Dry.name(), Wet.name(), Mud.name()), ("dry", "wet", "mud"));
}

#[test]
fn a_wet_cell_costs_a_tyre_grip_and_weakens_the_ground() {
    let mud = Surface::named("mud").unwrap();
    // No water standing: the wet surface's grip and rolling resistance, to the bit, and a
    // cell's soak weakens its soft ground (a fifth at 0.4); nothing at all: the surface itself.
    let damp = mud.in_runoff(0.4, 0.0, 0.0);
    assert_eq!(damp.friction, mud.wet(0.4).friction);
    assert_eq!(damp.rolling_resistance, mud.wet(0.4).rolling_resistance);
    assert!((damp.soft.unwrap().k_phi_pa - SoftGround::MUD.k_phi_pa * 0.8).abs() < 1e-9);
    assert_eq!(mud.in_runoff(0.0, 0.0, 0.0), mud);
    // Soaked mud under 5 cm of water: the rain's loss, a quarter more for the water, and
    // the rolling resistance of a rut plus what the water adds beyond the film a cell holds
    // (4.8 cm of the 5 cm: the film is the ground being wet, not a puddle).
    let soaked = mud.in_runoff(1.0, 0.0, 0.05);
    assert!(
        (soaked.friction - 0.6 * 0.7 * 0.75).abs() < 1e-12,
        "{}",
        soaked.friction
    );
    assert!((soaked.rolling_resistance.unwrap() - (0.02 + 0.02 * 0.48)).abs() < 1e-12);
    // The film itself, and less: the wet ground's surface, to the bit, whatever soaks it.
    let asphalt = Surface::named("asphalt").unwrap();
    assert_eq!(
        asphalt.in_runoff(0.0, 0.6, crate::limits::RUNOFF_FILM_M),
        asphalt.wet(0.6)
    );
    assert_eq!(asphalt.in_runoff(0.3, 0.0, 0.001), asphalt.wet(0.3));
    assert_eq!(asphalt.in_runoff(0.0, 0.0, 0.002), asphalt);
    let soft = soaked.soft.unwrap();
    assert!((soft.k_phi_pa - SoftGround::MUD.k_phi_pa * 0.5).abs() < 1e-9);
    assert!((soft.k_c_pa - SoftGround::MUD.k_c_pa * 0.5).abs() < 1e-9);
    assert!((soft.cohesion_pa - SoftGround::MUD.cohesion_pa * 0.5).abs() < 1e-9);
    assert_eq!(soft.n, SoftGround::MUD.n);
    assert_eq!(soft.friction_angle_deg, SoftGround::MUD.friction_angle_deg);
    // Half a centimetre: 3 mm beyond the film, three twentieths of the standing loss.
    let damp = asphalt.in_runoff(0.0, 0.0, 0.005);
    assert!(
        (damp.friction - (1.0 - 0.25 * 0.15)).abs() < 1e-12,
        "{}",
        damp.friction
    );
    assert!((damp.rolling_resistance.unwrap() - (0.012 + 0.02 * 0.03)).abs() < 1e-12);
    // A surface that names no rolling resistance keeps the vehicle's own; firm ground stays
    // firm; a wetness out of range is clamped.
    let bare = Surface::grip(1.0).in_runoff(7.0, 0.0, 0.3);
    // The rain's own wetting costs a tyre grip and weakens no ground: only a cell's soak does.
    let rained = mud.in_runoff(0.0, 1.0, 0.0);
    assert_eq!(rained, mud.wet(1.0));
    let soaked_dry = mud.in_runoff(1.0, 0.0, 0.0);
    assert_eq!(soaked_dry.friction, mud.wet(1.0).friction);
    assert!((soaked_dry.soft.unwrap().k_phi_pa - SoftGround::MUD.k_phi_pa * 0.5).abs() < 1e-9);
    assert_eq!(bare.rolling_resistance, None);
    assert_eq!(bare.soft, None);
    assert!((bare.friction - 0.7 * 0.75).abs() < 1e-12);
    assert_eq!(SoftGround::SAND.softened(f64::NAN), SoftGround::SAND);
    assert_eq!(SoftGround::SAND.softened(-1.0), SoftGround::SAND);
    assert!((CHEZY_PER_MANNING - 0.05f64.ppowf(1.0 / 6.0)).abs() < 1e-9);
}

#[test]
fn the_engine_s_rows_say_how_the_ground_takes_water() {
    let rows: [(&str, f64, f64); 9] = [
        ("asphalt", 0.0, 0.012),
        ("concrete", 0.0, 0.012),
        ("ice", 0.0, 0.010),
        ("gravel", 1.0e-4, 0.025),
        ("sand", 1.0e-4, 0.020),
        ("grass", 1.5e-5, 0.15),
        ("mud", 5.0e-6, 0.10),
        ("deep_mud", 2.0e-6, 0.12),
        ("ploughed_field", 2.0e-5, 0.20),
    ];
    for (name, soak, n) in rows {
        let surface = Surface::named(name).unwrap();
        assert_eq!(surface.soak_mps(), soak, "{name}");
        assert_eq!(surface.manning_n(), n, "{name}");
    }
    assert_eq!(Surface::FULL.soak_mps(), 1.5e-5);
    assert_eq!(Surface::FULL.manning_n(), 0.05);
    // A world's entry replaces the engine's row whole: one that says nothing of the water
    // takes the engine's default, not the row's.
    let mut w = example_world();
    w.surfaces.insert(
        "mud".into(),
        Surface {
            friction: 0.5,
            ..Surface::grip(0.5)
        },
    );
    assert_eq!(w.surface(Some("mud")).soak_mps(), 1.5e-5);
    w.surfaces.insert(
        "clay".into(),
        Surface {
            soak_mps: Some(1.0e-3),
            manning_n: Some(0.08),
            ..Surface::grip(0.5)
        },
    );
    assert_eq!(w.surface(Some("clay")).soak_mps(), 1.0e-3);
    assert_eq!(w.surface(Some("clay")).manning_n(), 0.08);
    w.validate().unwrap();
    // The two fields are written only where said, and checked.
    let clay: Value = serde_json::to_value(w.surface(Some("clay"))).unwrap();
    assert_eq!(
        clay,
        json!({"friction": 0.5, "soak_mps": 0.001, "manning_n": 0.08})
    );
    let bad: Result<Surface, _> =
        serde_json::from_value(json!({"friction": 0.5, "soak_mps": -1.0}));
    assert!(bad.is_ok());
    w.surfaces.insert(
        "clay".into(),
        serde_json::from_value(json!({"friction": 0.5, "soak_mps": -1.0})).unwrap(),
    );
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("surfaces.clay.soak_mps"), "{e}");
    w.surfaces.insert(
        "clay".into(),
        serde_json::from_value(json!({"friction": 0.5, "manning_n": 0.0})).unwrap(),
    );
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("surfaces.clay.manning_n"), "{e}");
}

#[test]
fn a_source_is_a_component_named_among_the_ones_the_engine_lists() {
    assert!(Component::KINDS.contains(&"runoff_source"));
    assert_eq!(Component::KINDS.len(), 42);
    let source = Component::RunoffSource(RunoffSource {
        rate_m3_per_s: 20.0,
    });
    assert_eq!(source.kind(), "runoff_source");
    assert_eq!(
        serde_json::to_value(&source).unwrap(),
        json!({"type": "runoff_source", "rate_m3_per_s": 20.0})
    );
    let back: Component =
        serde_json::from_value(json!({"type": "runoff_source", "rate_m3_per_s": 1.0})).unwrap();
    assert_eq!(
        back,
        Component::RunoffSource(RunoffSource { rate_m3_per_s: 1.0 })
    );
    // The component is on the entity, and a rate of nothing is refused by name.
    let mut w = site();
    let id: EntityId = w
        .add_entity(EntityDraft {
            name: "Spring".into(),
            components: vec![Component::RunoffSource(RunoffSource { rate_m3_per_s: 0.5 })],
            ..EntityDraft::default()
        })
        .unwrap();
    assert_eq!(
        w.entity(id).unwrap().runoff_source().unwrap().rate_m3_per_s,
        0.5
    );
    w.validate().unwrap();
    let entity = w.entity_mut(id).unwrap();
    let at = entity
        .components
        .iter()
        .position(|c| c.kind() == "runoff_source")
        .unwrap();
    entity.components[at] = Component::RunoffSource(RunoffSource { rate_m3_per_s: 0.0 });
    let e = error(&mut w);
    assert!(
        e.contains("runoff_source.rate_m3_per_s") && e.contains("entity 1"),
        "{e}"
    );
}
