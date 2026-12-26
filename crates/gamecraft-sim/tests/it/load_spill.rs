//! A load that slides and spills (`docs/design/soil.md`, *Bodies that carry*): the walls of a
//! body hold what lies level in it, and what lies above them is a heap that spills over the
//! edge that drops lowest, by tilt or by a lateral acceleration, once the soil's slope that
//! way passes its angle of repose; a body's tail is a side without a wall, and the whole load
//! leaves through it past that slope; a tipped load, and a bucket's dump, land as a heap at
//! the soil's angle of repose, taller than the strip a tip used to lay down; and volume and
//! mass are conserved at every tick.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim::{
    FallKind, GRAVITY_MPS2, Sim, TOOL_BODY_DUMP_TICKS, TOOL_DUMP_GAP_M, TOOL_DUMP_STRIP_M,
    TOOL_HEAP_SKIRT_M, TOOL_SPILL_TICKS,
};
use gamecraft_world::joint::{
    Fixed, Joint, JointKind, LinearActuator, Prismatic, Revolute, RotaryActuator,
};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Collision, Component, DEFAULT_LAYER, EntityDraft, EntityId, Shape, ShapeKind, Soil,
    SoilEntry, SoilLoad, Terrain, TerrainSource, Tool, World,
};

/// The ground's cell, metres.
const CELL: f64 = 0.25;
/// The truck body: 2.4 m wide, 0.2 m thick and 5.6 m long, its tail at its +z end.
const BED: [f64; 3] = [2.4, 0.2, 5.6];
/// The body's tail: along its rear end, at mid-thickness.
const TAIL: [[f64; 3]; 2] = [[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]];
/// The same body with its tail at its front end.
const TAIL_IN_FRONT: [[f64; 3]; 2] = [[-1.2, 0.1, -2.8], [1.2, 0.1, -2.8]];
const SAND_KG_M3: f64 = 1600.0;
const MACHINE: &str = "machine";

fn machine_layer() -> Component {
    Component::Collision(Collision {
        layer: Some(MACHINE.to_owned()),
        collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
    })
}

/// A flat world, 32 m square at cells of [`CELL`], whose ground is sand of `repose_deg`,
/// with the collision layer `machine` for the parts of a machine.
fn sand_world(repose_deg: f64) -> World {
    let mut world = World::new("load-spill", 13);
    world.physics = Some(gamecraft_world::Layers {
        layers: vec![MACHINE.to_owned()],
        ..gamecraft_world::Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: CELL,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.76, 0.68, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world.soils.insert(
        "sand".into(),
        SoilEntry {
            density_kg_m3: Some(SAND_KG_M3),
            repose_deg: Some(repose_deg),
            cut_resistance_mpa: None,
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
            falls: None,
            dust: None,
        },
    );
    world
}

/// A body is made with: its load, how much its walls hold when level (`capacity_m3`), its
/// walls' height where set, and how it stands or hangs.
#[derive(Clone)]
struct BodySpec {
    load: Option<SoilLoad>,
    capacity_m3: f64,
    wall_m: Option<f64>,
    tail: [[f64; 3]; 2],
    pitch_deg: f64,
    roll_deg: f64,
    /// Its joint: `None` for one fixed to the world.
    hinge: Option<Joint>,
}

impl Default for BodySpec {
    fn default() -> Self {
        BodySpec {
            load: None,
            capacity_m3: 4.0,
            wall_m: None,
            tail: TAIL,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            hinge: None,
        }
    }
}

/// A body: the box of [`BED`] standing at `at` as `spec` says, fixed to the world or on the
/// joint `spec` gives.
fn body_in(world: &mut World, name: &str, at: [f64; 3], spec: BodySpec) -> EntityId {
    let BodySpec {
        load,
        capacity_m3,
        wall_m,
        tail,
        pitch_deg,
        roll_deg,
        hinge,
    } = spec;
    let mut tool = Tool::body(tail);
    tool.capacity_m3 = Some(capacity_m3);
    tool.wall_m = wall_m;
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: BED,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(800.0)),
        machine_layer(),
    ];
    if let Some(load) = load {
        components.push(Component::Load(load));
    }
    components.push(Component::Joint(
        hinge.unwrap_or_else(|| Joint::to_world(JointKind::Fixed(Fixed {}))),
    ));
    components.push(Component::Tool(tool));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            pitch_deg,
            roll_deg,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The hinge of a body at its tail: about x, through the tail's midpoint at mid-thickness,
/// with an actuator of `speed_dps` and `torque_nm` within `limits_deg`, to the world. Tipped
/// by it, the body's front rises and its tail stays: the low side.
fn tail_hinge(limits_deg: [f64; 2], speed_dps: f64, torque_nm: f64, anchor: [f64; 3]) -> Joint {
    Joint {
        anchor,
        ..Joint::to_world(JointKind::Revolute(Revolute {
            axis: [1.0, 0.0, 0.0],
            limits_deg: Some(limits_deg),
            motor: None,
            actuator: Some(RotaryActuator {
                speed_dps,
                max_torque_nm: torque_nm,
                accel_dps2: None,
            }),
        }))
    }
}

/// A slider of the world along `axis` (in the body's own frame), to the world, with an
/// actuator that ramps to `speed_mps` at `accel_mps2` and may push with 60 kN: enough for a
/// laden bed (2.7 t) at one g.
fn slider(axis: [f64; 3], speed_mps: f64, accel_mps2: f64) -> Joint {
    Joint::to_world(JointKind::Prismatic(Prismatic {
        axis,
        limits_m: Some([-30.0, 30.0]),
        actuator: Some(LinearActuator {
            speed_mps,
            max_force_n: 60_000.0,
            accel_mps2: Some(accel_mps2),
        }),
    }))
}

/// The cut and the fill of the running world's soil layer, cubic metres.
fn ground(sim: &Sim) -> (f64, f64) {
    let (cut, fill, _) = sim.world().soil_volumes().unwrap();
    (cut, fill)
}

/// The load of `id`, cubic metres; 0 without one.
fn load_of(sim: &Sim, id: EntityId) -> f64 {
    sim.world()
        .entity(id)
        .and_then(|e| e.load())
        .map_or(0.0, |load| load.volume_m3)
}

/// What counts as soil lying somewhere, metres: the slump pass leaves traces of a few
/// millimetres at the edge of where it worked (a dusting), and those lie nowhere.
const TRACE_M: f64 = 0.01;

/// The samples `[col, row]` with loose soil on them, with how high it lies.
fn loose(sim: &Sim) -> Vec<([u32; 2], f64)> {
    sim.world()
        .soil
        .as_ref()
        .map(|layer| {
            layer
                .iter()
                .filter(|s| s.fill_m > 0.0)
                .map(|s| (s.at, s.fill_m))
                .collect()
        })
        .unwrap_or_default()
}

/// The world `(x, z)` of a sample `[col, row]`.
fn world_at(at: [u32; 2]) -> [f64; 2] {
    [
        f64::from(at[0]) * CELL - 16.0,
        f64::from(at[1]) * CELL - 16.0,
    ]
}

/// The highest loose soil, and where.
fn apex_of(sim: &Sim) -> (f64, [f64; 2]) {
    loose(sim)
        .into_iter()
        .map(|(at, height)| (height, world_at(at)))
        .fold(
            (0.0, [0.0; 2]),
            |best, here| {
                if here.0 > best.0 { here } else { best }
            },
        )
}

/// The volume `volume_m3` of a soil of `repose_deg` poured at a point, as a cone: its
/// height and the radius of its foot.
fn cone(volume_m3: f64, repose_deg: f64) -> (f64, f64) {
    let tan = deg_to_rad(repose_deg).ptan();
    let height = (3.0 * volume_m3 * tan * tan / std::f64::consts::PI).pcbrt();
    (height, height / tan)
}

/// No two neighbouring samples of the loose soil stand further apart than the distance
/// between them times the tangent of `repose_deg`, a tenth over: the heap stands at its angle.
fn at_repose(sim: &Sim, repose_deg: f64, what: &str) {
    let tan = deg_to_rad(repose_deg).ptan();
    let samples = 128;
    let layer = sim.world().soil.clone().unwrap_or_default();
    let surface = |at: [u32; 2]| -> Option<f64> {
        layer
            .get(at)
            .map(|s| s.fill_m - s.cut_m)
            .or_else(|| (at[0] < samples && at[1] < samples).then_some(0.0))
    };
    for s in layer.iter() {
        if s.fill_m <= 0.0 {
            continue;
        }
        for (dc, dr, distance) in [(1, 0, CELL), (0, 1, CELL), (1, 1, CELL * 2.0f64.sqrt())] {
            let other = [s.at[0] + dc, s.at[1] + dr];
            let Some(other) = surface(other) else {
                continue;
            };
            let here = s.fill_m - s.cut_m;
            assert!(
                here - other <= distance * tan * 1.1 + 1e-3,
                "{what}: a heap steeper than its angle: {s:?} over {other:?}"
            );
        }
    }
}

#[test]
fn a_full_body_on_a_slope_keeps_its_load_wall_side_down_and_spills_tail_side_down() {
    // Sand of a repose of 30 degrees; the body's tip angle stays the default 35. On a slope
    // of 33, steeper than the repose and under the tip angle: with its tail downhill the
    // whole load leaves through the tail (a side without a wall); with its front wall or a
    // side wall downhill the walls hold the load; at 28, under the repose, the tail holds
    // it too.
    const REPOSE: f64 = 30.0;
    const LOAD: f64 = 1.2;
    let mut world = sand_world(REPOSE);
    let tail_down = body_in(
        &mut world,
        "TailDown",
        [-8.0, 3.0, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(LOAD, "sand", None)),
            pitch_deg: 33.0,
            ..BodySpec::default()
        },
    );
    let front_down = body_in(
        &mut world,
        "FrontDown",
        [0.0, 3.0, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(LOAD, "sand", None)),
            pitch_deg: -33.0,
            ..BodySpec::default()
        },
    );
    let side_down = body_in(
        &mut world,
        "SideDown",
        [8.0, 3.0, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(LOAD, "sand", None)),
            roll_deg: 33.0,
            ..BodySpec::default()
        },
    );
    let tail_down_under = body_in(
        &mut world,
        "TailDownUnderRepose",
        [-8.0, 3.0, 12.0],
        BodySpec {
            load: Some(SoilLoad::new(LOAD, "sand", None)),
            pitch_deg: 28.0,
            ..BodySpec::default()
        },
    );
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    let held = [
        (tail_down, "tail"),
        (front_down, "front"),
        (side_down, "left"),
        (tail_down_under, "tail"),
    ];
    let mut let_go_ticks = 0;
    let mut seen_side = [false; 4];
    for tick in 1..=180 {
        sim.step(1);
        let (_, fill) = ground(&sim);
        let total: f64 = held.iter().map(|(id, _)| load_of(&sim, *id)).sum();
        assert!(
            (total + fill - 4.0 * LOAD).abs() < 1e-9,
            "tick {tick}: {total} held, {fill} on the ground"
        );
        for (i, (id, side)) in held.iter().enumerate() {
            let read = sim.tool(*id).unwrap();
            if read.presses_on == *side {
                seen_side[i] = true;
            }
        }
        let read = sim.tool(tail_down).unwrap();
        if read.dumped_m3 > 0.0 {
            let_go_ticks += 1;
        }
    }
    for (i, seen) in seen_side.iter().enumerate() {
        assert!(seen, "body {i} never pressed on its low side");
    }
    assert_eq!(
        load_of(&sim, tail_down),
        0.0,
        "tail side down, past the repose, the load spills"
    );
    assert_eq!(
        let_go_ticks, TOOL_BODY_DUMP_TICKS as u32,
        "over a second, as a tip"
    );
    for id in [front_down, side_down, tail_down_under] {
        assert_eq!(
            load_of(&sim, id),
            LOAD,
            "walls down, or the tail under the repose, the load stays: {:?}",
            sim.tool(id)
        );
    }
    let (_, fill) = ground(&sim);
    assert!((fill - LOAD).abs() < 1e-9, "{fill} on the ground");
    // Beyond the tail (which lies at 2.8 m times the cosine of the tilt), clear of it by the
    // gap, and as wide as the heap's foot.
    let (_, foot) = cone(LOAD, REPOSE);
    let tail_z = 2.8 * deg_to_rad(33.0).pcos();
    for (at, height) in loose(&sim)
        .into_iter()
        .filter(|(_, height)| *height > TRACE_M)
    {
        let [x, z] = world_at(at);
        assert!(
            (x + 8.0).abs() <= foot + CELL
                && z >= tail_z + TOOL_DUMP_GAP_M + TOOL_HEAP_SKIRT_M - CELL,
            "the spill lies beyond TailDown's tail, at [{x}, {z}]: {height}"
        );
    }
    assert!(
        (sim.assembly(tail_down).unwrap().mass_kg - 800.0).abs() < 1e-6,
        "the empty body weighs 800 kg"
    );
    assert!(
        (sim.assembly(front_down).unwrap().mass_kg - 800.0 - LOAD * SAND_KG_M3).abs() < 1e-6,
        "the laden body weighs its load"
    );
}

#[test]
fn a_heaped_body_keeps_its_struck_load_behind_its_walls_and_spills_its_surplus_over_the_low_wall() {
    // The same slope, front wall down: a body carrying 2 m³ over walls that hold 1 m³ level
    // keeps that cubic metre and its surplus goes over the front wall, onto the ground
    // before the body; at 28, under the repose, the heap stays.
    const REPOSE: f64 = 30.0;
    let mut world = sand_world(REPOSE);
    let heaped = body_in(
        &mut world,
        "Heaped",
        [0.0, 3.0, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(2.0, "sand", None)),
            capacity_m3: 1.0,
            pitch_deg: -33.0,
            ..BodySpec::default()
        },
    );
    let heaped_under = body_in(
        &mut world,
        "HeapedUnderRepose",
        [8.0, 3.0, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(2.0, "sand", None)),
            capacity_m3: 1.0,
            pitch_deg: -28.0,
            ..BodySpec::default()
        },
    );
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    let mut spill_ticks = 0;
    for tick in 1..=180 {
        sim.step(1);
        let read = sim.tool(heaped).unwrap();
        assert_eq!(read.presses_on, "front", "tick {tick}: {read:?}");
        assert_eq!(read.dumped_m3, 0.0, "no tip: {read:?}");
        if read.spilled_m3 > 0.0 {
            spill_ticks += 1;
        }
        let (_, fill) = ground(&sim);
        let total = load_of(&sim, heaped) + load_of(&sim, heaped_under);
        assert!(
            (total + fill - 4.0).abs() < 1e-9,
            "tick {tick}: {total} held, {fill} on the ground"
        );
    }
    assert_eq!(
        spill_ticks, TOOL_SPILL_TICKS as u32,
        "the surplus goes over half a second, at the rate it began with"
    );
    assert!(
        (load_of(&sim, heaped) - 1.0).abs() < 1e-9,
        "the walls hold their cubic metre: {}",
        load_of(&sim, heaped)
    );
    assert_eq!(
        load_of(&sim, heaped_under),
        2.0,
        "under the repose the heap stays"
    );
    let (_, fill) = ground(&sim);
    assert!((fill - 1.0).abs() < 1e-9, "{fill} on the ground");
    // Before the front wall (at -2.8 m times the cosine of the tilt), clear of it by the
    // gap, and as wide as the heap's foot.
    let (_, foot) = cone(1.0, REPOSE);
    let front_z = -2.8 * deg_to_rad(33.0).pcos();
    for (at, height) in loose(&sim)
        .into_iter()
        .filter(|(_, height)| *height > TRACE_M)
    {
        let [x, z] = world_at(at);
        assert!(
            x.abs() <= foot + CELL && z <= front_z - TOOL_DUMP_GAP_M - TOOL_HEAP_SKIRT_M + CELL,
            "the surplus lies before the front wall, at [{x}, {z}]: {height}"
        );
    }
    let mass = sim.assembly(heaped).unwrap().mass_kg;
    assert!(
        (mass - 800.0 - SAND_KG_M3).abs() < 1e-6,
        "the body weighs what its walls hold: {mass}"
    );
}

#[test]
fn a_brake_of_one_g_with_a_heaped_load_spills_it_over_the_front_or_the_tail_by_geometry() {
    // A bed heaped with 1.2 m³ over walls of 1 m³, on a slider along its own axes. In the
    // load's frame a brake and an acceleration are the same push: a slider that accelerates
    // along the bed's length at one g is a bed braked at one g from the other direction.
    // Pushed toward its front wall, the surplus goes over the wall before the bed and the
    // cubic metre behind the walls stays; pushed toward the tail, which has no wall, the
    // whole load leaves through it; pushed toward a side wall at one g, the surplus goes
    // over that side; pushed at three tenths of a g, under what friction holds, nothing
    // moves.
    const LOAD: f64 = 1.2;
    const STRUCK: f64 = 1.0;
    const REPOSE: f64 = Soil::SAND.repose_deg;
    // The bed, the sides it pressed on past the repose, and the middle of the tail's edge
    // at the first and the last tick soil left it.
    let run = |tail: [[f64; 3]; 2],
               axis: [f64; 3],
               accel: f64|
     -> (
        Sim,
        EntityId,
        std::collections::BTreeSet<&'static str>,
        [[f64; 2]; 2],
    ) {
        let mut world = sand_world(REPOSE);
        let bed = body_in(
            &mut world,
            "Bed",
            [0.0, 2.0, 0.0],
            BodySpec {
                load: Some(SoilLoad::new(LOAD, "sand", None)),
                capacity_m3: STRUCK,
                tail,
                hinge: Some(slider(axis, 10.5, accel)),
                ..BodySpec::default()
            },
        );
        world.validate().unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        assert_eq!(load_of(&sim, bed), LOAD, "at rest, the heap stays");
        sim.set_actuator_targets(bed, BTreeMap::from([(bed, 30.0)]))
            .unwrap();
        let mut max_slope_deg: f64 = 0.0;
        let mut pressed = std::collections::BTreeSet::new();
        let mut tail_at = [[f64::NAN; 2]; 2];
        for tick in 1..=75 {
            sim.step(1);
            let read = sim.tool(bed).unwrap();
            if read.dumped_m3 > 0.0 || read.spilled_m3 > 0.0 {
                let middle = [
                    (read.edge[0][0] + read.edge[1][0]) * 0.5,
                    (read.edge[0][2] + read.edge[1][2]) * 0.5,
                ];
                if tail_at[0][0].is_nan() {
                    tail_at[0] = middle;
                }
                tail_at[1] = middle;
            }
            max_slope_deg = max_slope_deg.max(read.slope_deg);
            if read.slope_deg > REPOSE {
                assert_ne!(read.presses_on, "", "tick {tick}: {read:?}");
                pressed.insert(read.presses_on);
            }
            let (_, fill) = ground(&sim);
            assert!(
                (load_of(&sim, bed) + fill - LOAD).abs() < 1e-9,
                "tick {tick}: {} held, {fill} on the ground",
                load_of(&sim, bed)
            );
            assert!(
                read.dumped_m3 == 0.0 || read.spilled_m3 == 0.0,
                "tick {tick}: a tick tips or spills, not both: {read:?}"
            );
        }
        if accel >= GRAVITY_MPS2 {
            assert!(
                max_slope_deg > REPOSE,
                "the push is past the repose: the slope read {max_slope_deg}"
            );
        } else {
            assert!(
                max_slope_deg <= REPOSE,
                "a gentle push stays under the repose: the slope read {max_slope_deg}"
            );
        }
        (sim, bed, pressed, tail_at)
    };
    let check_accel = |sim: &Sim, bed: EntityId, accel: f64, what: &str| {
        let a = sim.actuator(bed).unwrap();
        assert!(
            (a.accel - accel).abs() < 1e-9,
            "{what}: the actuator ramps at {} m/s²",
            a.accel
        );
    };

    // Braked from forward: the load presses on the front wall.
    let (sim, bed, pressed, tail_at) = run(TAIL, [0.0, 0.0, 1.0], GRAVITY_MPS2);
    check_accel(&sim, bed, GRAVITY_MPS2, "the brake");
    assert_eq!(pressed.into_iter().collect::<Vec<_>>(), ["front"]);
    assert!(
        (load_of(&sim, bed) - STRUCK).abs() < 1e-9,
        "the walls hold their cubic metre: {}",
        load_of(&sim, bed)
    );
    let (_, fill) = ground(&sim);
    assert!((fill - (LOAD - STRUCK)).abs() < 1e-9, "{fill} spilled");
    // Before the front wall, at its farthest back (the bed moved on while it spilled), clear
    // of it by the gap, and as wide as the heap's foot.
    let (_, foot) = cone(LOAD - STRUCK, REPOSE);
    let front = tail_at[1][1] + 5.6;
    for (at, height) in loose(&sim)
        .into_iter()
        .filter(|(_, height)| *height > TRACE_M)
    {
        let [x, z] = world_at(at);
        assert!(
            x.abs() <= foot + CELL && z <= front - TOOL_DUMP_GAP_M - TOOL_HEAP_SKIRT_M + CELL,
            "the spill lies before the front wall, at [{x}, {z}] with the wall at {front}: {height}"
        );
    }
    at_repose(&sim, REPOSE, "the spill before the front wall");

    // Braked from reverse: the load presses on the tail, which has no wall.
    let (sim, bed, pressed, tail_at) = run(TAIL_IN_FRONT, [0.0, 0.0, 1.0], GRAVITY_MPS2);
    assert_eq!(pressed.into_iter().collect::<Vec<_>>(), ["tail"]);
    assert!(
        load_of(&sim, bed) < LOAD / 30.0,
        "the tail lets the whole load go: {}",
        load_of(&sim, bed)
    );
    let (_, fill) = ground(&sim);
    assert!(
        (fill - (LOAD - load_of(&sim, bed))).abs() < 1e-9,
        "{fill} on the ground"
    );
    // Beyond the tail at its farthest (the bed moved on while it let go), clear of it by
    // the gap, and as wide as the heap's foot.
    let (_, foot) = cone(LOAD, REPOSE);
    for (at, height) in loose(&sim)
        .into_iter()
        .filter(|(_, height)| *height > TRACE_M)
    {
        let [x, z] = world_at(at);
        assert!(
            x.abs() <= foot + CELL
                && z <= tail_at[1][1] - TOOL_DUMP_GAP_M - TOOL_HEAP_SKIRT_M + CELL,
            "the heap lies beyond the tail, which ended at {}: [{x}, {z}] {height}",
            tail_at[1][1]
        );
    }

    // A turn: pushed toward a side wall at one g, the surplus goes over that side.
    let (sim, bed, pressed, tail_at) = run(TAIL, [1.0, 0.0, 0.0], GRAVITY_MPS2);
    assert_eq!(pressed.into_iter().collect::<Vec<_>>(), ["left"]);
    assert!(
        (load_of(&sim, bed) - STRUCK).abs() < 1e-9,
        "the walls hold their cubic metre: {}",
        load_of(&sim, bed)
    );
    let (_, fill) = ground(&sim);
    assert!((fill - (LOAD - STRUCK)).abs() < 1e-9, "{fill} spilled");
    // Beyond the left wall where the bed stood when it spilled last (it moved on along x),
    // clear of it by the gap (less a cell), and along the bed's side.
    let (_, foot) = cone(LOAD - STRUCK, REPOSE);
    for (at, height) in loose(&sim)
        .into_iter()
        .filter(|(_, height)| *height > TRACE_M)
    {
        let [x, z] = world_at(at);
        assert!(
            x <= tail_at[1][0] - 1.2 - TOOL_DUMP_GAP_M + CELL && z.abs() <= 2.8 + foot + CELL,
            "the spill lies beyond the left wall, at [{x}, {z}]: {height}"
        );
    }

    // Three tenths of a g: under what friction holds (tan 34 is 0.67), nothing moves.
    let (sim, bed, pressed, _) = run(TAIL, [0.0, 0.0, 1.0], 0.3 * GRAVITY_MPS2);
    assert!(
        pressed.is_empty(),
        "under the repose the slope names no side"
    );
    assert_eq!(load_of(&sim, bed), LOAD, "a gentle brake spills nothing");
    assert!(sim.world().soil.is_none(), "nothing reached the ground");
    let mass = sim.assembly(bed).unwrap().mass_kg;
    assert!(
        (mass - 800.0 - LOAD * SAND_KG_M3).abs() < 1e-6,
        "the body weighs its whole load: {mass}"
    );
}

#[test]
fn one_ticks_jolt_toward_the_tail_lets_no_load_go() {
    // A laden bed that comes up to speed in a tick or two and rolls on: more than one g
    // toward its tail, where friction holds two thirds of one, but over no longer than that,
    // as when a truck's tyres touch down. A load that friction holds slides a centimetre or
    // two in that time: none of it leaves.
    const LOAD: f64 = 1.0;
    let mut world = sand_world(Soil::SAND.repose_deg);
    let bed = body_in(
        &mut world,
        "Bed",
        [0.0, 2.0, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(LOAD, "sand", None)),
            capacity_m3: LOAD,
            hinge: Some(slider([0.0, 0.0, -1.0], 0.35, 30.0)),
            ..BodySpec::default()
        },
    );
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.set_actuator_targets(bed, BTreeMap::from([(bed, 10.0)]))
        .unwrap();
    let mut z = sim.world().entity(bed).unwrap().position[2];
    let mut speed = 0.0;
    let mut jolt: f64 = 0.0;
    for tick in 1..=60 {
        sim.step(1);
        let now = sim.world().entity(bed).unwrap().position[2];
        let moves = (now - z) * 60.0;
        jolt = jolt.max((moves - speed).abs() * 60.0);
        (z, speed) = (now, moves);
        assert_eq!(load_of(&sim, bed), LOAD, "tick {tick}: the load stays");
    }
    assert!(jolt > GRAVITY_MPS2, "a jolt of {jolt} m/s2");
    assert!(sim.world().soil.is_none(), "nothing reached the ground");
}

#[test]
fn a_tipped_load_lands_as_a_heap_at_repose_taller_than_the_strip_it_was() {
    // A body of 1.2 m³ of sand (a repose of 34), hinged to the world at its tail and tipped
    // by its actuator to 50. Past the soil's slope its load leaves through the tail over a
    // second and lands as a heap: its peak is at least one and a half times the height of
    // the strip the tip used to lay down (the load over a strip as wide as the tail and a
    // cell, one metre deep), at most the cone a point pour of the load makes, and its sides
    // stand at the angle of repose. Volume and mass are kept at every tick.
    const LOAD: f64 = 1.2;
    const REPOSE: f64 = Soil::SAND.repose_deg;
    let strip_height = LOAD / ((TAIL[1][0] - TAIL[0][0]) + CELL) / TOOL_DUMP_STRIP_M;
    let (cone_height, cone_radius) = cone(LOAD, REPOSE);
    let mut world = sand_world(REPOSE);
    let bed = body_in(
        &mut world,
        "Bed",
        [0.0, 1.6, 0.0],
        BodySpec {
            load: Some(SoilLoad::new(LOAD, "sand", None)),
            hinge: Some(tail_hinge([0.0, 60.0], 15.0, 200_000.0, [0.0, 0.1, 2.75])),
            ..BodySpec::default()
        },
    );
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    assert_eq!(load_of(&sim, bed), LOAD, "upright, it holds its load");
    assert!(sim.world().soil.is_none());
    sim.set_actuator_targets(bed, BTreeMap::from([(bed, 50.0)]))
        .unwrap();
    let mut dumped = 0.0;
    let mut ticks_letting = 0;
    let mut peak_m: f64 = 0.0;
    for tick in 1..=400 {
        sim.step(1);
        let read = sim.tool(bed).unwrap();
        assert!(read.spilled_m3 == 0.0, "a tip, not a spill: {read:?}");
        dumped += read.dumped_m3;
        if read.dumped_m3 > 0.0 {
            ticks_letting += 1;
        } else if ticks_letting > 0 {
            break;
        }
        let (_, fill) = ground(&sim);
        assert!(
            (load_of(&sim, bed) + fill - LOAD).abs() < 1e-9,
            "tick {tick}: {} held, {fill} on the ground, {dumped} let go",
            load_of(&sim, bed)
        );
        // What the body weighs follows what it holds, tick by tick.
        let mass = sim.assembly(bed).unwrap().mass_kg;
        assert!(
            (mass - 800.0 - load_of(&sim, bed) * SAND_KG_M3).abs() < 1e-6,
            "tick {tick}: the body weighs {mass} kg holding {} m³",
            load_of(&sim, bed)
        );
        let (apex, _) = apex_of(&sim);
        peak_m = peak_m.max(apex);
    }
    assert_eq!(ticks_letting, TOOL_BODY_DUMP_TICKS as u32, "over a second");
    assert!(
        (dumped - LOAD).abs() < 1e-9 && load_of(&sim, bed) == 0.0,
        "{dumped} let go"
    );
    let (apex, at) = apex_of(&sim);
    assert!(
        apex >= 1.5 * strip_height,
        "the heap's peak {apex} at {at:?} is under one and a half times the strip's \
         {strip_height} (a point pour's cone: {cone_height})"
    );
    assert!(
        apex <= cone_height + 0.02,
        "no heap stands taller than a cone of its volume: {apex} over {cone_height}"
    );
    // Beyond the tail, a gap and the heap's foot behind it: the middle of the foot.
    assert!(
        at[0].abs() <= CELL
            && at[1] >= TAIL[0][2] + TOOL_DUMP_GAP_M + TOOL_HEAP_SKIRT_M
            && at[1] <= TAIL[0][2] + TOOL_DUMP_GAP_M + TOOL_HEAP_SKIRT_M + cone_radius + CELL,
        "the peak at {at:?}"
    );
    at_repose(&sim, REPOSE, "the tipped heap");
    let (_, fill) = ground(&sim);
    assert!((fill - LOAD).abs() < 1e-9, "the heap is the load: {fill}");
    assert!(
        peak_m <= cone_height + 0.02,
        "no tick's peak over the cone's: {peak_m}"
    );
    let mass = sim.assembly(bed).unwrap().mass_kg;
    assert!((mass - 800.0).abs() < 1e-6, "the empty body weighs {mass}");
}

#[test]
fn a_buckets_dump_lands_as_a_heap_too() {
    // A bucket that lets 0.3 m³ go from a metre up lands it as a cone at the sand's angle:
    // its peak within two and a half cells of a point pour's, and taller than the disc the
    // dump used to spread it over (half a metre: 0.3 m before it settled).
    const LOAD: f64 = 0.3;
    const REPOSE: f64 = Soil::SAND.repose_deg;
    let (cone_height, _) = cone(LOAD, REPOSE);
    let mut world = sand_world(REPOSE);
    let bucket = world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: [0.0, 2.0, 0.0],
            pitch_deg: 120.0,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0, 0.3, 0.5],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(50.0)),
                Component::Joint(Joint::to_world(JointKind::Fixed(Fixed {}))),
                Component::Tool(Tool::bucket([[-0.5, 0.0, -0.25], [0.5, 0.0, -0.25]])),
                Component::Load(SoilLoad::new(LOAD, "sand", None)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    let mut dumped = 0.0;
    for tick in 1..=90 {
        sim.step(1);
        let read = sim.tool(bucket).unwrap();
        dumped += read.dumped_m3;
        let (_, fill) = ground(&sim);
        assert!(
            (load_of(&sim, bucket) + fill - LOAD).abs() < 1e-9,
            "tick {tick}: {} held, {fill} on the ground",
            load_of(&sim, bucket)
        );
    }
    assert!((dumped - LOAD).abs() < 1e-9, "{dumped} let go");
    let (apex, at) = apex_of(&sim);
    assert!(
        apex >= 1.5 * 0.3 && apex <= cone_height + 0.02,
        "a heap of {apex} at {at:?}: the disc gave about 0.3, a point pour's cone {cone_height}"
    );
    assert!(
        at[0].abs() <= CELL && at[1].abs() <= CELL,
        "under the opening: {at:?}"
    );
    at_repose(&sim, REPOSE, "the bucket's heap");
    let (_, fill) = ground(&sim);
    assert!((fill - LOAD).abs() < 1e-9, "the heap is the load: {fill}");
}

#[test]
fn what_leaves_a_body_is_told_as_it_falls() {
    // A body tipped 50 degrees over its tail and one that spills over a wall: every tick, what
    // the falls say is what the tool let go, over the line it left by, down to the ground
    // beyond it; and once nothing leaves, nothing is told.
    const LOAD: f64 = 1.2;
    for (pitch_deg, roll_deg, how) in [(50.0, 0.0, FallKind::Dump), (0.0, 34.5, FallKind::Spill)] {
        let mut world = sand_world(30.0);
        let body = body_in(
            &mut world,
            "Body",
            [0.0, 3.0, 0.0],
            BodySpec {
                load: Some(SoilLoad::new(LOAD, "sand", None)),
                capacity_m3: if how == FallKind::Dump { 4.0 } else { 1.0 },
                pitch_deg,
                roll_deg,
                ..BodySpec::default()
            },
        );
        let mut sim = Sim::new(world).unwrap();
        let mut told = 0.0;
        for tick in 0..240 {
            sim.step(1);
            let read = sim.tool(body).unwrap();
            let left = read.dumped_m3 + read.spilled_m3;
            let falls = sim.soil_falls();
            let volume: f64 = falls.iter().map(|fall| fall.volume_m3).sum();
            assert!((volume - left).abs() < 1e-12, "tick {tick}: {falls:?}");
            told += volume;
            for fall in falls {
                assert_eq!((fall.entity, fall.how, &*fall.soil), (body, how, "sand"));
                assert_eq!(fall.onto, None);
                let ground = sim
                    .heights()
                    .unwrap()
                    .height_at(fall.lands[0], fall.lands[2])
                    .unwrap();
                assert!((fall.lands[1] - ground).abs() < 1e-9, "{fall:?}");
                // Clear of the line it left by, by the gap a dump keeps.
                let away =
                    [0, 2].map(|k| fall.lands[k] - (fall.line[0][k] + fall.line[1][k]) * 0.5);
                let away = away[0].phypot(away[1]);
                assert!(away > TOOL_DUMP_GAP_M * 0.5, "{away} m off: {fall:?}");
                let high = fall.line[0][1].min(fall.line[1][1]);
                assert!(high > ground, "it falls: {fall:?}");
            }
        }
        assert!((told - (LOAD - load_of(&sim, body))).abs() < 1e-9, "{told}");
        assert!(told > 0.1, "{how:?}: {told}");
        assert!(sim.soil_falls().is_empty(), "it is over");
    }
}
