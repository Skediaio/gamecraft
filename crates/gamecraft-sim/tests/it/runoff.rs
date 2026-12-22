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
use gamecraft_world::{
    Component, EntityDraft, EntityId, RAIN_M_PER_S_DEFAULT, RunoffSource, Water,
};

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
    // In thirty seconds more than half of it has run into the pond and is spilt. (Until
    // 2026-12-21 this said 1.7 m3: the flow went east and south only, so the cell poured on
    // sent half of its water the pond's way at once. The flow goes over every face now, and
    // the sheet spreads west and north as well: measured, 1.40 m3 of the 2 m3 in the pond,
    // 0.11 m3 soaked, 0.18 m3 dried and 0.30 m3 a thin sheet on the ground.)
    assert!(ledger.spilled_m3 > 1.0, "{ledger:?}");
    assert!(
        ledger.spilled_m3 < 2.0,
        "some of it is still on the ground: {ledger:?}"
    );
    // What is left is a thin sheet that soaks and dries and runs on slowly.
    let on_grid = sim.runoff().on_grid_m3();
    assert!(
        sim.runoff_depth_at(30.0, 40.0) <= 0.01,
        "{ledger:?} {:?}",
        sim.runoff_depth_at(30.0, 40.0)
    );
    assert!(on_grid < 0.4, "{ledger:?} {on_grid}");
}

const MASS_KG: f64 = 1200.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
const DEFAULT_BRAKE_N: f64 = 10_000.0;

/// A flat world whose ground is the engine's surface `material`.
fn ground(material: &str) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    world.materials.insert(
        material.to_owned(),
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
        terrain.material = Some(material.to_owned());
    }
    world
}

/// The car of `tyre_grip.rs`: a box of `MASS_KG` on four tyred wheels at 220 kPa, its
/// steering wheels in front and its driven wheels behind.
fn car(world: &mut gamecraft_world::World, position: [f64; 3]) -> EntityId {
    let front = |x: f64| gamecraft_world::Wheel {
        steer: true,
        tyre_pressure_kpa: Some(220.0),
        ..gamecraft_world::Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| gamecraft_world::Wheel {
        drive: true,
        tyre_pressure_kpa: Some(220.0),
        ..gamecraft_world::Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position,
            components: vec![
                Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..gamecraft_world::Shape::default()
                }),
                Component::Body(gamecraft_world::Body::of_mass(MASS_KG)),
                Component::Vehicle(gamecraft_world::Vehicle {
                    brake_force_n: DEFAULT_BRAKE_N,
                    ..gamecraft_world::Vehicle::on(vec![
                        front(-0.8),
                        front(0.8),
                        rear(-0.8),
                        rear(0.8),
                    ])
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The car on mud at x = 2, so that its four wheels (x 1.2 and 2.8, z 98.7 and 101.3) stand
/// in the two cells of the layer z 96 to 100 and z 100 to 104, with `depth_m` of water
/// `wetness` soaked in both when `wet`; a simulation of it, started.
fn car_on_mud(depth_m: f64, wetness: f64) -> (Sim, EntityId) {
    let mut world = ground("mud");
    if depth_m > 0.0 || wetness > 0.0 {
        world.runoff = Some(gamecraft_world::Runoff {
            cells: [24, 25]
                .map(|iz| gamecraft_world::RunoffCell {
                    cell: [0, iz],
                    depth_m,
                    wetness,
                })
                .to_vec(),
            ..gamecraft_world::Runoff::default()
        });
    }
    let car = car(&mut world, [2.0, REST_M + RADIUS_M, 100.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

/// How deep the wheels' ruts are, added up.
fn ruts(sim: &mut Sim) -> f64 {
    [(1.2, 98.7), (2.8, 98.7), (1.2, 101.3), (2.8, 101.3)]
        .into_iter()
        .map(|(x, z)| sim.rut_depth_at(x, z))
        .sum()
}

#[test]
fn a_tyre_on_a_wet_cell_loses_grip_and_its_wheel_sinks_deeper() {
    // Dry: mud's own grip.
    let (sim, id) = car_on_mud(0.0, 0.0);
    let dry = sim.vehicle(id).unwrap();
    assert!(
        (dry.wheels[0].grip - 0.6).abs() < 1e-12,
        "{}",
        dry.wheels[0].grip
    );
    // Soaked to 0.8 under 3 cm of water: the rain's loss at that wetness, and a quarter more
    // for the water standing.
    let (sim, id) = car_on_mud(0.03, 0.8);
    let wet = sim.vehicle(id).unwrap();
    let want = 0.6 * (1.0 - 0.3 * 0.8) * (1.0 - gamecraft_world::STANDING_GRIP_LOSS);
    for wheel in &wet.wheels {
        assert!(
            (wheel.grip - want).abs() < 1e-12,
            "{} against {want}",
            wheel.grip
        );
        assert_eq!(wheel.surface.as_deref(), Some("mud"));
    }
    // The soaked ground is half as strong again weaker: the car sinks deeper into it.
    let (mut dry, _) = car_on_mud(0.0, 0.0);
    let (mut wet, _) = car_on_mud(0.03, 0.8);
    dry.step(600);
    wet.step(600);
    let (dry_ruts, wet_ruts) = (ruts(&mut dry), ruts(&mut wet));
    assert!(dry_ruts > 0.0, "{dry_ruts}");
    assert!(wet_ruts > 1.2 * dry_ruts, "{wet_ruts} against {dry_ruts}");
    // The rain's own wetting weakens no ground, and a drizzle the soaked mud can take ponds
    // nothing: the same ruts, to the bit. (A heavy rain on mud ponds, and then softens it.)
    let mut rained = ground("mud");
    rained.environment.rain = 0.2;
    rained.environment.wetness = Some(1.0);
    let _ = car(&mut rained, [2.0, REST_M + RADIUS_M, 100.0]);
    let mut rained = Sim::new(rained).unwrap();
    rained.step(600);
    assert!(
        rained.runoff().is_empty(),
        "a drizzle soaks into soaked mud"
    );
    assert_eq!(ruts(&mut rained), dry_ruts);
}

/// A parked car standing on a soaked ground: the world's ground is `material` (an entry of
/// its own when `surface` is given, else the engine's row), the two cells under its wheels
/// soaked to `wetness` under `depth_m` of water when either is above 0; a simulation of it,
/// started.
fn car_standing_on(
    material: &str,
    surface: Option<gamecraft_world::Surface>,
    depth_m: f64,
    wetness: f64,
) -> (Sim, EntityId) {
    let mut world = ground(material);
    if let Some(surface) = surface {
        world.surfaces.insert(material.to_owned(), surface);
    }
    if depth_m > 0.0 || wetness > 0.0 {
        world.runoff = Some(gamecraft_world::Runoff {
            cells: [24, 25]
                .map(|iz| gamecraft_world::RunoffCell {
                    cell: [0, iz],
                    depth_m,
                    wetness,
                })
                .to_vec(),
            ..gamecraft_world::Runoff::default()
        });
    }
    let car = car(&mut world, [2.0, REST_M + RADIUS_M, 100.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, car)
}

#[test]
fn soaked_ground_gives_way_as_much_as_its_kind_says() {
    // A ground's `softening` says how much of its strength it loses when soaked
    // (`docs/design/run-water.md`, *Grip and footing*). Sinkage follows the modulus to a
    // power below 1, so a share of the strength is a smaller share of the rut.
    let ruts_of = |material: &str, surface: Option<gamecraft_world::Surface>, wetness: f64| {
        let (mut sim, _) = car_standing_on(material, surface, 0.03, wetness);
        sim.step(600);
        ruts(&mut sim)
    };
    // Sand drains: soaked, it keeps nine tenths of its strength, and the ruts grow by less
    // than a seventh (0.9 to the power of -2 / (2 n + 1), 1.07 for a round tyre).
    let dry = ruts_of("sand", None, 0.0);
    let wet = ruts_of("sand", None, 1.0);
    assert!(dry > 0.0, "{dry}");
    assert!(wet > dry, "{wet} against {dry}");
    assert!(wet < 1.15 * dry, "{wet} against {dry}");
    // A world's soft gravel that says it drains, as a pack writes one: the same.
    let gravel = gamecraft_world::Surface {
        soft: Some(gamecraft_world::SoftGround {
            softening: 0.1,
            ..gamecraft_world::SoftGround::MUD
        }),
        ..gamecraft_world::Surface::grip(0.6)
    };
    let dry = ruts_of("gravel", Some(gravel), 0.0);
    let wet = ruts_of("gravel", Some(gravel), 1.0);
    assert!(wet > dry, "{wet} against {dry}");
    assert!(wet < 1.15 * dry, "{wet} against {dry}");
    // A world's clay whose block leaves `softening` out: half, as the engine's mud, and the
    // ruts grow by a fifth at least.
    let clay = gamecraft_world::Surface {
        soft: Some(gamecraft_world::SoftGround {
            k_phi_pa: 300_000.0,
            ..gamecraft_world::SoftGround::MUD
        }),
        ..gamecraft_world::Surface::grip(0.5)
    };
    let dry = ruts_of("clay", Some(clay), 0.0);
    let wet = ruts_of("clay", Some(clay), 1.0);
    assert!(wet > 1.2 * dry, "{wet} against {dry}");
    // The engine's gravel is firm: soaked or dry, no rut at all, to the bit.
    assert_eq!(ruts_of("gravel", None, 0.0), 0.0);
    assert_eq!(ruts_of("gravel", None, 1.0), 0.0);
    // Under the rain alone no ground softens: the layer holds no cell (sand takes a shower as
    // it falls), and the ruts are the dry ones within a per cent (a resting car's load shifts
    // a little with the wet tyre's grip; the ground itself is not weaker, `gamecraft-world`).
    let mut rained = ground("sand");
    rained.environment.rain = 0.5;
    rained.environment.wetness = Some(1.0);
    let _ = car(&mut rained, [2.0, REST_M + RADIUS_M, 100.0]);
    let mut rained = Sim::new(rained).unwrap();
    rained.step(600);
    assert!(
        rained.runoff().is_empty(),
        "sand takes a shower as it falls"
    );
    let dry = ruts_of("sand", None, 0.0);
    assert!(
        (ruts(&mut rained) - dry).abs() < 0.01 * dry,
        "{} against {dry}",
        ruts(&mut rained)
    );
}

#[test]
fn a_character_wades_in_runoff_as_in_a_pond() {
    // A metre of water in the cell x 0 to 4, z 0 to 4 (waist-deep: 0.7 of its speed).
    let mut world = asphalt(0.0);
    world.runoff = Some(gamecraft_world::Runoff {
        cells: vec![gamecraft_world::RunoffCell {
            cell: [0, 0],
            depth_m: 1.0,
            wetness: 0.0,
        }],
        ..gamecraft_world::Runoff::default()
    });
    let inside = common::add_character(&mut world, [2.0, 0.0, 2.0]);
    let outside = common::add_character(&mut world, [-6.0, 0.0, 2.0]);
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.water_depth(inside), Some(1.0));
    assert_eq!(sim.water_depth(outside), None);
    // One tick of walking, before the layer's first step: 0.7 of the way.
    let speed = gamecraft_world::Character::default().walk_speed_mps;
    sim.set_input(inside, common::walk(-90.0)).unwrap();
    sim.set_input(outside, common::walk(-90.0)).unwrap();
    sim.step(1);
    let dx = |sim: &Sim, id| common::pos(sim, id)[0];
    assert!(
        ((dx(&sim, inside) - 2.0) - 0.7 * speed * gamecraft_sim::DT).abs() < 1e-9,
        "{}",
        dx(&sim, inside)
    );
    assert!(((dx(&sim, outside) + 6.0) - speed * gamecraft_sim::DT).abs() < 1e-9);
    // 2 m of water is too deep to wade: a walker is refused at the cell's edge.
    let mut world = asphalt(0.0);
    world.runoff = Some(gamecraft_world::Runoff {
        cells: vec![gamecraft_world::RunoffCell {
            cell: [0, 0],
            depth_m: 2.0,
            wetness: 0.0,
        }],
        ..gamecraft_world::Runoff::default()
    });
    // A walker a twentieth of a metre from the edge: one tick brings it to the edge, the
    // next is refused. (Both before the layer's first step, which spreads the water.)
    let walker = common::add_character(&mut world, [-0.05, 0.0, 2.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(walker, common::walk(-90.0)).unwrap();
    sim.step(2);
    let x = common::pos(&sim, walker)[0];
    assert!(
        (x - (-0.05 + speed * gamecraft_sim::DT)).abs() < 1e-9,
        "{x}"
    );
    assert_eq!(sim.water_depth(walker), None);
}
