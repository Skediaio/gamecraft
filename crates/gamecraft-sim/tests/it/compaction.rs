//! Compaction by wheels (`docs/design/soil.md`, *Compaction by wheels*): a wheel packs the
//! loose soil its rut goes through, the sample lies lower and denser with the same mass, a
//! second pass sinks less than the first and a tenth less still, passes converge and never
//! go below the firm ground, a wheel that stands still adds nothing, and two runs agree.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{CompactionWork, Sim, VehicleInput};
use gamecraft_world::limits::SOIL_PACKED_VOLUME_SHARE;
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Soil, SoilLayer, SoilSample, Vehicle,
    Wheel,
};

/// The heap: a metre of loose earth on the samples of these columns and rows (a 256 m square
/// about the origin, 4 m apart): 16 m wide, from 32 m to 112 m south of the origin, as in
/// `loose_soil.rs`.
const COLS: std::ops::RangeInclusive<u32> = 30..=34;
const ROWS: std::ops::RangeInclusive<u32> = 40..=60;
/// The sample under the car's track: x = 0, z = 64. The wheels at x = -0.8 and 0.8 are in the
/// cells on either side of it, whose triangles share it.
const TRACK: [u32; 2] = [32, 48];
/// Where every pass starts, at the heap's south end: the car faces -z (north) and drives
/// over the heap to its north end (z = 32).
const START_Z: f64 = 100.0;

/// The world with `fill_m` of loose `soil` on the heap.
fn heaped(soil: &str, fill_m: f64) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    let mut layer = SoilLayer::new();
    for row in ROWS.clone() {
        for col in COLS.clone() {
            layer.put(SoilSample::new([col, row], 0.0, fill_m, Some(soil)));
        }
    }
    world.soil = Some(layer);
    assert!(world.validate().is_ok());
    world
}

/// The car of `loose_soil.rs`: 1.2 t on four tyred wheels 0.35 m in radius at 220 kPa, its
/// steering wheels in front (the entity's -z, its facing) and its driven wheels behind. Two
/// axles: a pass of it packs a little more than the depth of its own rut, so every pass
/// goes on packing, each about a twenty-fifth of the one before it; a six-wheeled truck
/// packs the bed to its own rut's depth in one pass and has next to nothing left for the
/// second.
fn car(world: &mut gamecraft_world::World, y: f64) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, -1.3])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, 1.3])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, y, START_Z],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(1200.0)),
                Component::Vehicle(Vehicle {
                    brake_force_n: 10_000.0,
                    ..Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)])
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Where the car rests on firm ground, its springs settled.
fn car_rest_y() -> f64 {
    let mut world = common::flat_world(0.0);
    let car = car(&mut world, 0.3 + 0.35);
    let mut sim = Sim::new(world).unwrap();
    sim.step(180);
    sim.world().entity(car).unwrap().position[1]
}

/// The car on the heap of `fill_m` of `soil`, its wheels just touching it, settled for two
/// seconds, and a simulation of it.
fn car_on(soil: &str, fill_m: f64) -> (Sim, EntityId) {
    let mut world = heaped(soil, fill_m);
    let car = car(&mut world, car_rest_y() + fill_m);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.step(120);
    (sim, car)
}

/// The share of its volume the soil of the sample at `at` keeps where a wheel packed it.
fn keeps(sim: &Sim, at: [u32; 2]) -> f64 {
    let name = sim
        .world()
        .soil
        .as_ref()
        .and_then(|s| s.get(at))
        .and_then(|s| s.soil.as_deref())
        .unwrap_or("earth");
    sim.world().packed_volume_share(name)
}

/// How deep the ruts went in all at `at`, metres of loose soil: what the document says with
/// what is not written yet counted as written, over the share of its volume the packed soil
/// kept.
fn compacted_m(sim: &Sim, at: [u32; 2]) -> f64 {
    let sample = sim.world().soil.as_ref().and_then(|s| s.get(at)).unwrap();
    let share = keeps(sim, at);
    sample.after_rut(sim.unwritten_at(at), share).packed_m / share
}

/// The mass of the loose soil at `at`, kilograms: a sample owns 16 m2 here (4 m cells,
/// interior ones); the loose part lies at the soil's density and the compacted part is the
/// loose soil it was.
fn mass_kg(sim: &Sim, at: [u32; 2]) -> f64 {
    let sample = sim.world().soil.as_ref().and_then(|s| s.get(at));
    let Some(sample) = sample else {
        return 0.0;
    };
    let density = sim
        .world()
        .soil(sample.soil.as_deref().unwrap_or("earth"))
        .unwrap_or(Soil::EARTH)
        .density_kg_m3;
    let packed = sample.packed_m / keeps(sim, at);
    16.0 * density * (sample.fill_m - sample.packed_m + packed)
}

fn driving(throttle: f64) -> VehicleInput {
    VehicleInput {
        throttle,
        ..VehicleInput::ZERO
    }
}

fn stopped() -> VehicleInput {
    VehicleInput {
        brake: 1.0,
        ..VehicleInput::ZERO
    }
}

/// Where a pass starts: the car at rest on the ground as it is now at `z`, facing -z, its
/// wheels just touching it, settled for a second. A change of the running world that moves
/// the body: it starts again at rest where the new world puts it.
fn place(sim: &mut Sim, car: EntityId, z: f64) {
    let y = sim
        .ground()
        .and_then(|ground| ground.field.height_at(0.0, z))
        .unwrap_or(0.0)
        + car_rest_y();
    let mut world = sim.world().clone();
    let entity = world.entity_mut(car).unwrap();
    entity.position = [0.0, y, z];
    entity.rotation_y_deg = 0.0;
    entity.pitch_deg = 0.0;
    entity.roll_deg = 0.0;
    sim.replace_world(world).unwrap();
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(60);
}

/// One pass over the heap: the car set down at [`START_Z`] at rest, full throttle north
/// until its centre is past the heap's north end. Returns how much deeper the ruts went at
/// [`TRACK`] during the drive, in metres of loose soil, and the deepest a wheel's rut stood
/// in below the plane it was cast from.
fn pass(sim: &mut Sim, car: EntityId) -> (f64, f64) {
    place(sim, car, START_Z);
    let before = compacted_m(sim, TRACK);
    sim.set_vehicle_input(car, driving(1.0)).unwrap();
    let mut deepest = 0.0_f64;
    let mut ticks = 0;
    while ticks < 2400 && sim.world().entity(car).unwrap().position[2] >= 24.0 {
        sim.step(1);
        ticks += 1;
        for wheel in &sim.vehicle(car).unwrap().wheels {
            deepest = deepest.max(wheel.rut_depth_m);
        }
    }
    let z = sim.world().entity(car).unwrap().position[2];
    assert!(
        z < 24.0,
        "the car did not cross the heap: it is at z {z} after {ticks} ticks"
    );
    assert!(
        sim.world().entity(car).unwrap().position[0].abs() < 2.0,
        "the car left its track: {:?}",
        sim.world().entity(car).unwrap().position
    );
    (compacted_m(sim, TRACK) - before, deepest)
}

/// A pass as [`pass`], that returns the deepest a wheel's rut stood in over the stretch
/// round [`TRACK`] (its wheels between 48 m and 80 m south of the origin) instead of over
/// the whole heap: the same stretch, pass after pass.
fn rut_over_the_track(sim: &mut Sim, car: EntityId) -> (f64, f64) {
    place(sim, car, START_Z);
    let before = compacted_m(sim, TRACK);
    sim.set_vehicle_input(car, driving(1.0)).unwrap();
    let mut rut = 0.0_f64;
    let mut ticks = 0;
    while ticks < 2400 && sim.world().entity(car).unwrap().position[2] >= 24.0 {
        sim.step(1);
        ticks += 1;
        for wheel in &sim.vehicle(car).unwrap().wheels {
            if (48.0..=80.0).contains(&wheel.point[2]) {
                rut = rut.max(wheel.rut_depth_m);
            }
        }
    }
    assert!(
        sim.world().entity(car).unwrap().position[2] < 24.0,
        "the car did not cross the heap after {ticks} ticks"
    );
    (compacted_m(sim, TRACK) - before, rut)
}

/// Ten passes, each the same way over the heap (the car set down again at its south end):
/// what each added to the ruts at [`TRACK`] and the deepest rut each stood in, per pass.
fn ten_passes(soil: &str, fill_m: f64) -> (Sim, EntityId, Vec<(f64, f64)>) {
    let (mut sim, car) = car_on(soil, fill_m);
    let mut passes = Vec::new();
    for _ in 0..10 {
        passes.push(pass(&mut sim, car));
    }
    (sim, car, passes)
}

/// Red on the base of this branch, with what it had: the ground at the track lies where it
/// was tipped after ten passes (nothing packed it).
#[test]
fn the_ground_at_the_track_is_lower_after_the_passes_than_the_loose_soil_tipped() {
    let (mut sim, car) = car_on("earth", 1.0);
    for _ in 0..10 {
        pass(&mut sim, car);
    }
    let fill = sim
        .world()
        .soil
        .as_ref()
        .unwrap()
        .fill_at(TRACK[0], TRACK[1]);
    assert!(
        fill < 1.0 - 1.0e-3,
        "the ground lies at {fill} after ten passes"
    );
}

#[test]
fn a_pass_packs_the_loose_soil_and_the_ground_lies_lower() {
    let (mut sim, car) = car_on("earth", 1.0);
    pass(&mut sim, car);
    let layer = sim.world().soil.as_ref().unwrap();
    let track = layer.get(TRACK).unwrap();
    assert!(
        track.fill_m < 1.0 - 1.0e-3 && track.fill_m > 0.9,
        "the track lies at {}",
        track.fill_m
    );
    assert!(
        layer.get([32, 39]).is_none(),
        "north of the heap nothing lies"
    );
    assert_eq!(
        layer.get([30, TRACK[1]]).map(|s| s.fill_m),
        Some(1.0),
        "a sample no wheel went over"
    );
    assert!(sim.compaction().work().writes >= 1);
    assert!(sim.world().soil_volumes().unwrap().2 > 0.1);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn the_second_pass_sinks_less_than_the_first_and_the_tenth_less_still() {
    let (sim, _car, passes) = ten_passes("earth", 1.0);
    let depth = |k: usize| passes[k].0;
    // The first pass packs the depth its wheels sank: as the ground gives way under a wheel
    // it sinks on into its rut, so a pass ends with a bed as thick as the rut; the second
    // passes over a bed as thick as its rut and packs next to nothing, the tenth less still.
    assert!(
        depth(0) > 0.03 && depth(0) < 0.3,
        "the first pass packed {}",
        depth(0)
    );
    assert!(
        depth(1) > 1.0e-7 && depth(1) < 0.1 * depth(0),
        "the second pass packed {}",
        depth(1)
    );
    assert!(
        depth(2) < depth(1),
        "the third packed {} after {}",
        depth(2),
        depth(1)
    );
    assert!(depth(9) < depth(1), "the tenth packed {}", depth(9));
    // (Past the third the depth each pass adds is nothing: the bed is as thick as the rut.)
    // The wheels still stand in the rut they drive in: it is as deep as ever on every pass.
    for (k, (_, deepest)) in passes.iter().enumerate() {
        assert!(
            *deepest > 0.02 && *deepest < 0.3,
            "pass {}: the rut stood {} deep",
            k + 1,
            deepest
        );
    }
    // What a wheel finds now: a little less of the metre is left to pack at the track.
    let sample = sim.world().soil.as_ref().unwrap().get(TRACK).unwrap();
    let left = sample
        .after_rut(sim.unwritten_at(TRACK), keeps(&sim, TRACK))
        .fill_m
        - sample.packed_m;
    assert!(left < 0.96 && left > 0.9, "{left}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn mass_is_conserved_per_sample_over_the_passes() {
    let world = heaped("earth", 1.0);
    let density = world.soil("earth").unwrap().density_kg_m3;
    let (sim, _car, passes) = ten_passes("earth", 1.0);
    assert!(passes[0].0 > 0.01, "the passes packed nothing");
    let layer = sim.world().soil.as_ref().unwrap();
    for row in ROWS {
        for col in COLS {
            let at = [col, row];
            let sample = layer.get(at).unwrap();
            let mass = mass_kg(&sim, at);
            assert!(
                (mass - density * 16.0).abs() < 1.0e-9 * density * 16.0,
                "sample {at:?}: {mass} kg against {}",
                density * 16.0
            );
            assert!(sample.fill_m <= 1.0 && sample.fill_m >= 0.9, "{sample:?}");
        }
    }
    // The layer's whole volume went down by what was packed: 1680 m3 of earth as it lies,
    // less (105 samples of 16 m2), and what it weighs is what 1680 m3 of loose earth did.
    let (_, fill, packed) = sim.world().soil_volumes().unwrap();
    let weighed = fill + packed * (1.0 / SOIL_PACKED_VOLUME_SHARE - 1.0);
    assert_eq!(keeps(&sim, TRACK), SOIL_PACKED_VOLUME_SHARE);
    assert!((weighed - 1680.0).abs() < 1.0e-6, "{weighed}");
    assert!(fill < 1680.0 - 1.0 && fill > 1600.0, "{fill}");
}

#[test]
fn repeated_passes_never_sink_below_the_firm_ground() {
    // A metre of earth: the bed converges above the firm ground, well short of the whole
    // layer.
    let (sim, _car, passes) = ten_passes("earth", 1.0);
    let layer = sim.world().soil.as_ref().unwrap();
    for row in ROWS {
        for col in COLS {
            let sample = layer.get([col, row]).unwrap();
            assert!(sample.rise_m() > 0.9, "sample [{col}, {row}]: {sample:?}");
        }
    }
    assert!(
        compacted_m(&sim, TRACK) < 0.2,
        "the bed is deeper than 20 cm"
    );
    assert!(passes[9].0 <= passes[1].0);
    // A thin dressing of sand, 12 cm, is hardly felt (the loose share fades with its depth)
    // and is packed a little at a time: the first pass more than the second, never more than
    // what lies there, and the ground stays above the firm ground.
    let (mut sim, car) = car_on("sand", 0.12);
    let first = rut_over_the_track(&mut sim, car);
    let whole = compacted_m(&sim, TRACK);
    assert!(whole > 0.002 && whole < 0.12, "packed {whole} of 0.12");
    let second = rut_over_the_track(&mut sim, car);
    let third = rut_over_the_track(&mut sim, car);
    assert!(
        second.0 < first.0 && second.0 >= 0.0,
        "{} then {}",
        first.0,
        second.0
    );
    assert!(third.0 <= second.0, "{} then {}", third.0, second.0);
    // The packed sand holds the wheels up: the rut over it is shallower than the first one,
    // on every later pass.
    assert!(
        second.1 < first.1 && third.1 < first.1,
        "the ruts stood {}, {} and {} deep",
        first.1,
        second.1,
        third.1
    );
    assert!(compacted_m(&sim, TRACK) <= 0.12 + 1.0e-9);
    let sample = sim
        .world()
        .soil
        .as_ref()
        .unwrap()
        .get(TRACK)
        .unwrap()
        .clone();
    assert!(sample.rise_m() > 0.1, "{sample:?}");
}

#[test]
fn a_wheel_that_stands_still_in_its_rut_adds_nothing() {
    let (mut sim, car) = car_on("earth", 1.0);
    sim.set_vehicle_input(car, stopped()).unwrap();
    sim.step(180);
    // The car sank while it was set down and that is written; from its rest nothing more is
    // written, however long it stands, and the ground under it stops moving.
    let work = sim.compaction().work();
    let fill = sim
        .world()
        .soil
        .as_ref()
        .unwrap()
        .fill_at(TRACK[0], TRACK[1]);
    assert!(work.writes >= 1, "{work:?}");
    sim.step(600);
    let after = sim.compaction().work();
    assert_eq!(
        (after.writes, after.samples, after.settled_m3),
        (work.writes, work.samples, work.settled_m3)
    );
    assert!(after.pending <= 16, "{after:?}");
    assert_eq!(
        sim.world()
            .soil
            .as_ref()
            .unwrap()
            .fill_at(TRACK[0], TRACK[1]),
        fill
    );
}

#[test]
fn the_notes_are_in_the_state_hash_and_two_runs_agree() {
    let (a, _, passes) = ten_passes("earth", 1.0);
    let (b, _, again) = ten_passes("earth", 1.0);
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(
        passes.iter().map(|p| p.0.to_bits()).collect::<Vec<_>>(),
        again.iter().map(|p| p.0.to_bits()).collect::<Vec<_>>()
    );
    // A world whose wheels packed nothing: no note, no write.
    let mut firm = common::flat_world(0.0);
    let car = car(&mut firm, car_rest_y());
    let mut sim = Sim::new(firm).unwrap();
    sim.set_vehicle_input(car, driving(1.0)).unwrap();
    sim.step(300);
    assert!(sim.compaction().is_empty());
    assert_eq!(
        sim.compaction().work(),
        CompactionWork {
            pending: 0,
            writes: 0,
            samples: 0,
            settled_m3: 0.0
        }
    );
}

/// A soil says how much of its volume it keeps where a wheel packed it (`packed_volume_share`,
/// `docs/design/soil.md`, *Compaction by wheels*). Two heaps of earth as soft as each other,
/// one of a soil that keeps 0.6 of what a rut goes through and one that keeps 0.9: the same
/// car sinks into both, but the first lies lower after every pass and its bed is thinner, so
/// the pass after packs more of it than of the second, and in all all the more; the mass is
/// kept in both.
#[test]
fn a_soil_that_keeps_less_of_its_volume_packs_more_per_pass_than_one_that_keeps_more() {
    let heap_that_keeps = |share: f64| {
        let mut world = heaped("earth", 1.0);
        world.soils.insert(
            "earth".to_owned(),
            gamecraft_world::SoilEntry {
                packed_volume_share: Some(share),
                falls: None,
                dust: None,
                ..Default::default()
            },
        );
        assert!(world.validate().is_ok());
        let car = car(&mut world, car_rest_y() + 1.0);
        let mut sim = Sim::new(world).unwrap();
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        sim.step(120);
        (sim, car)
    };
    let fill_at = |sim: &Sim| {
        sim.world()
            .soil
            .as_ref()
            .unwrap()
            .fill_at(TRACK[0], TRACK[1])
    };
    let (mut low, low_car) = heap_that_keeps(0.6);
    let (mut high, high_car) = heap_that_keeps(0.9);
    assert_eq!(keeps(&low, TRACK), 0.6);
    assert_eq!(keeps(&high, TRACK), 0.9);
    // The first pass: the same car, as soft a heap, so a rut of the same order in both; the
    // ground of the soil that keeps less gives way further under it.
    let low_first = pass(&mut low, low_car).0;
    let high_first = pass(&mut high, high_car).0;
    assert!(low_first > 0.03 && low_first < 0.3, "packed {low_first}");
    assert!(high_first > 0.03 && high_first < 0.3, "packed {high_first}");
    assert!(
        low_fill_check(&low, &high),
        "after a pass the ground lies at {} and {}",
        fill_at(&low),
        fill_at(&high)
    );
    // The second pass: several times as much of what is left in the soil that keeps less.
    let low_second = pass(&mut low, low_car).0;
    let high_second = pass(&mut high, high_car).0;
    assert!(
        low_second > 1.5 * high_second,
        "the second pass packed {low_second} and {high_second}"
    );
    // In all: the two passes of the rule's closed form are 1.4 of a rut's depth against 1.1
    // (a fifth more at the least), and the measure says more, for the second rut in the lower
    // soil is the deeper.
    let low_total = compacted_m(&low, TRACK);
    let high_total = compacted_m(&high, TRACK);
    assert!(
        low_total > 1.2 * high_total,
        "in all {low_total} against {high_total}"
    );
    assert!(
        low_fill_check(&low, &high),
        "the ground lies at {} and {}",
        fill_at(&low),
        fill_at(&high)
    );
    // The mass at the track is what was tipped, in both, to the bit's tolerance.
    for (sim, at) in [
        (&low, TRACK),
        (&high, TRACK),
        (&low, [32, 50]),
        (&high, [32, 50]),
    ] {
        let mass = mass_kg(sim, at);
        assert!(
            (mass - 1500.0 * 16.0).abs() < 1.0e-9 * 1500.0 * 16.0,
            "{at:?}: {mass} kg"
        );
    }
    assert!(low.problems().is_empty(), "{:?}", low.problems());
    assert!(high.problems().is_empty(), "{:?}", high.problems());
}

/// Whether the track of the heap whose soil keeps 0.6 lies more than a centimetre lower than
/// the one whose soil keeps 0.9.
fn low_fill_check(low: &Sim, high: &Sim) -> bool {
    let fill = |sim: &Sim| {
        sim.world()
            .soil
            .as_ref()
            .unwrap()
            .fill_at(TRACK[0], TRACK[1])
    };
    fill(low) < fill(high) - 0.01
}
