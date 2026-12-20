//! Water that runs over the terrain (`docs/design/run-water.md`): the layer is state of the
//! running world, hashed with it, and the document keeps its cells only when the run ends;
//! a pour goes where the ground is and nowhere else; the rain ponds a whole sweep of the
//! terrain in bounded work a tick; a source feeds the ground while the world plays and stops
//! with its component; water that comes under a `water` component is spilled, not held.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use gamecraft_sim::{Ledger, RAIN_VISITS_PER_STEP, RUNOFF_STEP_TICKS, RunoffError, Sim, TICK_HZ};
use gamecraft_world::{Component, EntityDraft, RAIN_M_PER_S_DEFAULT, RunoffSource, Water};

/// A flat world whose ground is asphalt, at `rain`.
fn asphalt(rain: f64) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    // The ground's material is one of the world's; the surface under that name is the engine's.
    world.materials.insert(
        "asphalt".to_owned(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 2.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(1600.0),
            wear: None,
        },
    );
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some("asphalt".to_owned());
    }
    world.environment.rain = rain;
    world
}

/// The ticks of `seconds`.
fn ticks(seconds: u32) -> u32 {
    seconds * TICK_HZ
}

#[test]
fn a_pour_is_state_of_the_run_and_the_document_keeps_it_when_asked() {
    let mut sim = Sim::new(common::flat_world(0.0)).unwrap();
    assert!(sim.runoff().is_empty(), "no water on the ground");
    let before = sim.state_hash();
    sim.pour_water([0.0, 0.0], 4.0).unwrap();
    assert!(!sim.runoff().is_empty());
    assert!(sim.runoff_depth_at(0.0, 0.0) > 0.0);
    // The state hash covers the water on the ground.
    assert_ne!(sim.state_hash(), before);
    // 15 s later it has spread and the ground has taken a little; nothing else left.
    sim.step(300);
    let on_grid = sim.runoff().on_grid_m3();
    assert!(on_grid > 3.9 && on_grid <= 4.0, "{on_grid}");
    assert!((sim.runoff().ledger().given_m3 - 4.0).abs() < 1e-9);
    // The run ends: the document keeps the cells, and takes no number the document did not
    // name (the layer's defaults are the document's).
    let world = sim.into_world();
    let kept = world.runoff.clone().unwrap();
    let area = kept.cell_size() * kept.cell_size();
    let kept_m3: f64 = kept.cells.iter().map(|cell| cell.depth_m * area).sum();
    assert!(
        (kept_m3 - on_grid).abs() < 1e-9,
        "{kept_m3} against {on_grid}"
    );
    assert!(!kept.cells.is_empty());
    // The next run takes the document's cells over, and the document keeps them no more.
    let again = Sim::new(world).unwrap();
    let again_grid = again.runoff().on_grid_m3();
    assert!(
        (again_grid - on_grid).abs() < 1e-9,
        "{again_grid} against {on_grid}: {:?}",
        again.runoff().ledger()
    );
    assert!(
        again
            .world()
            .runoff
            .as_ref()
            .is_none_or(|r| r.cells.is_empty())
    );
}

#[test]
fn a_pour_that_is_wrong_gives_nothing() {
    let mut sim = Sim::new(common::flat_world(0.0)).unwrap();
    let before = sim.state_hash();
    for (at, volume_m3) in [
        ([0.0, 0.0], -1.0),
        ([f64::NAN, 0.0], 1.0),
        ([0.0, 0.0], f64::INFINITY),
    ] {
        assert!(sim.pour_water(at, volume_m3).is_err());
    }
    assert!(sim.runoff().is_empty());
    assert_eq!(sim.state_hash(), before);
}

#[test]
fn rain_ponds_a_whole_sweep_of_the_ground_in_bounded_work_a_tick() {
    // 256 m of terrain in cells of 4 m: 4096 cells, a sweep of 16 steps of the layer.
    let mut sim = Sim::new(asphalt(1.0)).unwrap();
    let cells = 64 * 64;
    let steps = cells / RAIN_VISITS_PER_STEP;
    let (mut max_visits, mut max_cells) = (0, 0);
    let mut given = 0.0;
    for _ in 0..(steps as u64 * RUNOFF_STEP_TICKS) as u32 {
        sim.step(1);
        let work = sim.tick_work();
        max_visits = max_visits.max(work.runoff_visits);
        max_cells = max_cells.max(work.runoff_cells);
        assert!(work.runoff_visits <= RAIN_VISITS_PER_STEP as u64);
        assert!(work.runoff_cells <= gamecraft_world::limits::RUNOFF_CELLS_MAX as u64);
        given = sim.runoff().ledger().given_m3;
    }
    assert_eq!(max_visits, RAIN_VISITS_PER_STEP as u64);
    assert_eq!(max_cells, cells as u64);
    // Every cell of the terrain holds the rain of one sweep: the sweep is a permutation.
    assert_eq!(sim.runoff().read().count(), cells);
    // What a sweep gives the whole terrain: the rain's depth over its area.
    let seconds = steps as f64 * gamecraft_sim::RUNOFF_STEP_DT;
    let want = RAIN_M_PER_S_DEFAULT * seconds * cells as f64 * 16.0;
    assert!((given - want).abs() < 1e-9, "{given} against {want}");
    // The rain stops: the film dries into the air and the layer empties.
    let mut quiet = sim.world().clone();
    quiet.environment.rain = 0.0;
    sim.replace_world(quiet).unwrap();
    let depth_m = RAIN_M_PER_S_DEFAULT * seconds;
    let dries_in =
        (depth_m / gamecraft_world::EVAPORATION_MPS_DEFAULT / gamecraft_sim::RUNOFF_STEP_DT).ceil()
            as u32
            + 2;
    sim.step(dries_in * RUNOFF_STEP_TICKS as u32);
    assert!(sim.runoff().is_empty(), "{:?}", sim.runoff().ledger());
    let ledger: Ledger = sim.runoff().ledger();
    assert!(ledger.evaporated_m3 > 0.0);
    assert!(
        (ledger.given_m3 - ledger.evaporated_m3).abs() < 1e-9,
        "{ledger:?}"
    );
}

#[test]
fn a_source_feeds_the_ground_while_the_world_plays_and_stops_with_its_component() {
    let mut world = asphalt(0.0);
    let spring = world
        .add_entity(EntityDraft {
            name: "Spring".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::RunoffSource(RunoffSource { rate_m3_per_s: 1.0 })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(ticks(1));
    let given = sim.runoff().ledger().given_m3;
    // A second of a cubic metre a second, to a step.
    assert!(
        (given - 1.0).abs() < gamecraft_sim::RUNOFF_STEP_DT,
        "{given}"
    );
    assert!(sim.runoff_depth_at(0.0, 0.0) > 0.0);
    // The source leaves the world: no more water comes.
    let mut without = sim.world().clone();
    without
        .entity_mut(spring)
        .unwrap()
        .remove_component("runoff_source");
    sim.replace_world(without).unwrap();
    let given_before = sim.runoff().ledger().given_m3;
    sim.step(ticks(1));
    assert_eq!(sim.runoff().ledger().given_m3, given_before);
    // What came is still there, under the spring.
    assert!(sim.runoff_depth_at(0.0, 0.0) > 0.0);
}

#[test]
fn water_poured_where_a_water_component_stands_is_spilled_not_held() {
    let mut world = common::flat_world(0.0);
    world
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [40.0, 0.0, 40.0],
            components: vec![Component::Water(Water {
                level_m: 0.5,
                outline: vec![[-8.0, -8.0], [8.0, -8.0], [8.0, 8.0], [-8.0, 8.0]],
                ..Water::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    assert!(matches!(
        sim.pour_water([40.0, 40.0], 2.0),
        Err(RunoffError::UnderWater(_))
    ));
    assert!(sim.runoff().is_empty());
    // Beside the pond the ground holds what it is given, until it runs into the pond.
    sim.pour_water([30.0, 40.0], 2.0).unwrap();
    assert!(sim.runoff_depth_at(30.0, 40.0) > 0.0);
    sim.step(ticks(30));
    let ledger = sim.runoff().ledger();
    assert!(ledger.spilled_m3 > 1.7, "{ledger:?}");
    // What is left is a thin film that runs off a flat edge slowly.
    assert!(sim.runoff_depth_at(30.0, 40.0) <= 0.01, "{ledger:?}");
    assert!(sim.runoff().on_grid_m3() < 0.2, "{ledger:?}");
}
