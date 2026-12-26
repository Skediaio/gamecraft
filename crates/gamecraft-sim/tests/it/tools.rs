//! Tools in the simulation (`docs/design/soil.md`, *Tools*): a bucket on a slider digs sand
//! and is stalled by rock; it keeps what it cuts up to its capacity and pushes the rest; a
//! blade pushes a ridge ahead of it that stands at its angle of repose; the ground is
//! conserved; a body weighs its load and the boom feels the bucket fill; a tilted bucket
//! lets its load go; and the hash follows the tools.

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
use gamecraft_sim::{FallKind, GRAVITY_MPS2, Sim, SimError, TOOL_CUT_CLEARANCE_M, TOOL_DUMP_TICKS};
use gamecraft_world::joint::{Fixed, LinearActuator, Prismatic, Revolute, RotaryActuator};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Joint, JointKind, Shape, ShapeKind, Soil, SoilEntry,
    SoilLoad, Terrain, TerrainSource, Tool, World,
};

/// The ground's cell in [`dig_world`], metres: a dig is as fine as the grid it is cut on.
const CELL: f64 = 0.25;
/// The grid's samples on an axis.
const SAMPLES: u32 = 129;
/// The tray's cutting edge: a metre wide, at the front of its bottom.
const EDGE: [[f64; 3]; 2] = [[-0.5, 0.0, -0.25], [0.5, 0.0, -0.25]];
/// The tray's base: its bottom 5 cm under the ground.
const TRAY_AT: [f64; 3] = [0.0, -0.05, 0.0];
/// Teeth: the same edge 5 cm below the tray's bottom, for ground the tray cannot cut: its
/// box then stands on the surface, as a bucket's does, and only its teeth are in the rock.
const TEETH: [[f64; 3]; 2] = [[-0.5, -0.05, -0.25], [0.5, -0.05, -0.25]];
const ON_THE_GROUND: [f64; 3] = [0.0, 0.0, 0.0];
/// Longer teeth, 15 cm: for the bucket under the boom, whose box stays clear of the ground
/// it cuts (a box of a jointed chain resting on the terrain surface is not held still by the
/// solver's first ticks, measured 2026-12-21: the same box 5 cm up is).
const LONG_TEETH: [[f64; 3]; 2] = [[-0.5, -0.15, -0.25], [0.5, -0.15, -0.25]];
/// Where the boom's bucket hangs to dig: its teeth 5 cm under the ground; and where it
/// hangs clear of the ground: its teeth 4 cm above it, its top a centimetre under the boom.
const DIGGING_AT: [f64; 3] = [2.0, 0.1, 0.0];
const CLEAR_AT: [f64; 3] = [2.0, 0.19, 0.0];
/// The tray: 1 x 0.3 x 0.5 m, 50 kg.
const TRAY_SIZE: [f64; 3] = [1.0, 0.3, 0.5];
const TRAY_KG: f64 = 50.0;
/// How fast the tray is driven, metres per second.
const SPEED: f64 = 0.2;
/// The sand's resistance over the edge at 5 cm, newtons: 2.5 MPa x 1 m x 0.05 m.
const SAND_AT_5_CM_N: f64 = Soil::SAND.cut_resistance_mpa * 1.0e6 * 1.0 * 0.05;
/// The tray's drive: four times what sand asks at 5 cm.
const STRONG_N: f64 = 4.0 * SAND_AT_5_CM_N;
/// What one sample of the grid holds at 5 cm of sand, cubic metres.
const NODE_M3: f64 = CELL * CELL * 0.05;
/// How deep a tray moving over the sand is cut: its teeth's 5 cm and the clearance a moving
/// tool cuts under them.
const MOVING_M: f64 = 0.05 + TOOL_CUT_CLEARANCE_M;
/// The columns of samples the tray's trench counts: its footprint and every cell it touches,
/// so a sample beyond each of its sides.
const COLUMNS: [f64; 7] = [-0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75];

/// Whether `x` lies between `lo` and `hi`, both exclusive.
fn between(x: f64, lo: f64, hi: f64) -> bool {
    (lo..hi).contains(&x)
}

/// A flat world, 32 m square at cells of [`CELL`], whose ground wears the layer `layer`: the
/// soil of that name (the engine's, or the world's own `rock`).
fn dig_world(layer: &str) -> World {
    let mut world = World::new("dig", 7);
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: CELL,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: layer.into(),
            color: [0.5, 0.4, 0.3],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    if layer == "rock" {
        world.soils.insert(
            "rock".into(),
            SoilEntry {
                density_kg_m3: Some(2200.0),
                repose_deg: Some(40.0),
                cut_resistance_mpa: Some(150.0),
                layer: Some("rock".into()),
                soft: Default::default(),
                packed_volume_share: None,
                falls: None,
                dust: None,
            },
        );
    }
    world
}

/// The tray's shape and body.
fn tray_body() -> Vec<Component> {
    vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: TRAY_SIZE,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(TRAY_KG)),
    ]
}

/// The slider of the tray: to the world, toward the tray's front, at [`SPEED`] with at most
/// `force_n`.
fn tray_slider(force_n: f64) -> Component {
    Component::Joint(Joint::to_world(JointKind::Prismatic(Prismatic {
        axis: [0.0, 0.0, -1.0],
        limits_m: None,
        actuator: Some(LinearActuator {
            speed_mps: SPEED,
            max_force_n: force_n,
            accel_mps2: None,
        }),
    })))
}

/// A tray: a box whose base is at `at`, on a slider to the world toward its front, carrying
/// the `tool`.
fn tray(world: &mut World, name: &str, at: [f64; 3], tool: Tool, force_n: f64) -> EntityId {
    let mut components = tray_body();
    components.push(tray_slider(force_n));
    components.push(Component::Tool(tool));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Drives the tray toward its front.
fn drive(sim: &mut Sim, tray: EntityId) -> Result<(), SimError> {
    sim.set_actuator_axes(tray, BTreeMap::from([(tray, 1.0)]))
}

/// The cut and the fill of the running world's soil layer, cubic metres (what of the fill the
/// wheels packed is the third number, none here).
fn ground(sim: &Sim) -> (f64, f64) {
    let (cut, fill, _) = sim.world().soil_volumes().unwrap();
    (cut, fill)
}

/// The sample `[col, row]` of the world's grid at world `(x, z)`.
fn sample(x: f64, z: f64) -> [u32; 2] {
    [
        ((x + 16.0) / CELL).round() as u32,
        ((z + 16.0) / CELL).round() as u32,
    ]
}

/// The world `(x, z)` of a sample `[col, row]`.
fn world_at(at: [u32; 2]) -> [f64; 2] {
    [
        f64::from(at[0]) * CELL - 16.0,
        f64::from(at[1]) * CELL - 16.0,
    ]
}

#[test]
fn sand_passes_and_rock_stalls() {
    // Sand: the tray digs a trench 5 cm deep; the ground it cut is exactly the trench.
    let mut world = dig_world("sand");
    let sand = tray(&mut world, "Tray", TRAY_AT, Tool::bucket(EDGE), STRONG_N);
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    drive(&mut sim, sand).unwrap();
    sim.step(300);
    let read = sim.tool(sand).unwrap();
    assert!(!read.held && !read.stalled, "{read:?}");
    assert!(between(read.depth_m, 0.04, 0.06), "{read:?}");
    assert!(
        (read.resistance_n - SAND_AT_5_CM_N).abs() < 1e-6 * SAND_AT_5_CM_N,
        "{read:?}"
    );
    let capacity = read.capacity_n.unwrap();
    assert!(
        (capacity - STRONG_N).abs() < 1.0,
        "the slider's force is the capacity: {capacity}"
    );
    // Seven columns (the tray and every cell it touches), from the floor it stood on at
    // the start to the face a cell before it: nine or ten rows. The six rows round where
    // it stood are cut the teeth's 5 cm (at rest, before it moved); the rows it moved over
    // are cut 7 cm: the teeth's 5 and the clearance a moving tool cuts under them.
    let rest_m3 = (6.0 * 0.05 + 3.0 * MOVING_M) / 0.05 * COLUMNS.len() as f64 * NODE_M3;
    let moved_m3 = (6.0 * 0.05 + 4.0 * MOVING_M) / 0.05 * COLUMNS.len() as f64 * NODE_M3;
    assert!(
        between(read.load_m3, rest_m3 - 1e-9, moved_m3 + 1e-9),
        "{read:?}"
    );
    assert!(read.pushed_m3 == 0.0, "{read:?}");
    let (cut, fill) = ground(&sim);
    assert!(
        (cut - read.load_m3).abs() < 1e-9,
        "cut {cut}, load {}",
        read.load_m3
    );
    assert!(fill < 1e-9, "a bucket keeps what it cuts: {fill}");
    // The tray went about a metre: a metre of travel less the ramp.
    let z = crate::common::pos(&sim, sand)[2];
    assert!(between(z, -1.05, -0.8), "the tray is at z {z}");
    // The trench is under the tray's way and a cell before it: the rows from where the
    // tray stood (and a cell behind it) to its start are cut the teeth's 5 cm, the rows it
    // moved over 7 cm; the ones further beside it and behind are not.
    let layer = sim.world().soil.as_ref().unwrap();
    let mut trench = 0;
    let mut deep = 0;
    for row in layer.iter() {
        let [x, sz] = world_at(row.at);
        let known = COLUMNS.contains(&x) && between(sz, -1.8, 0.6);
        if known {
            let at_rest = (row.cut_m - 0.05).abs() < 1e-9 && sz >= -0.75;
            let moving = (row.cut_m - MOVING_M).abs() < 1e-9 && sz <= -1.0;
            assert!(at_rest || moving, "{row:?}");
            deep += usize::from(moving);
            assert!(row.fill_m.abs() < 1e-12, "{row:?}");
            trench += 1;
        } else {
            panic!("cut outside the trench: {row:?}");
        }
    }
    assert!(deep >= 3 * COLUMNS.len(), "{deep} samples of {trench}");
    let rows = 9 * COLUMNS.len()..=10 * COLUMNS.len();
    assert!(
        rows.contains(&trench) && trench % COLUMNS.len() == 0,
        "{trench} samples of trench"
    );
    assert!(
        layer.get(sample(0.0, -1.5)).is_some(),
        "the face a cell before the edge"
    );
    assert!(
        layer.get(sample(0.0, -2.0)).is_none(),
        "no further than a cell before the edge"
    );
    // The ground follows: the field is the trench.
    let heights = sim.heights().unwrap();
    assert!((heights.height_at(0.0, -1.0).unwrap() + MOVING_M).abs() < 1e-5);
    assert!((heights.height_at(1.0, -1.0).unwrap()).abs() < 1e-9);

    // Rock: the same tray on its teeth, with the same drive, is stalled: nothing is cut,
    // and its slider holds it against the rock's push, to within its creep.
    let mut world = dig_world("rock");
    let rock = tray(
        &mut world,
        "Tray",
        ON_THE_GROUND,
        Tool::bucket(TEETH),
        STRONG_N,
    );
    let mut sim = Sim::new(world).unwrap();
    drive(&mut sim, rock).unwrap();
    sim.step(300);
    let read = sim.tool(rock).unwrap();
    assert!(read.held && read.stalled, "{read:?}");
    assert!(read.stall_ticks > 250, "{read:?}");
    assert!(
        read.resistance_n > 10.0 * read.capacity_n.unwrap(),
        "{read:?}"
    );
    assert_eq!(ground(&sim), (0.0, 0.0));
    assert!(sim.world().soil.is_none(), "nothing was cut");
    let z = crate::common::pos(&sim, rock)[2];
    assert!(z.abs() < 1e-3, "the tray did not advance: z {z}");
    assert!(!sim.actuator(rock).unwrap().stalled, "the slider is idle");
    let actuator = sim.actuator(rock).unwrap();
    assert!(
        !actuator.stalled,
        "an actuator told to hold is not stalled: {actuator:?}"
    );
    assert!(actuator.load.abs() < 0.95 * actuator.limit, "{actuator:?}");

    // A weaker drive in sand is held too, from its first tick: the capacity is the drive's.
    let mut world = dig_world("sand");
    let weak = tray(
        &mut world,
        "Tray",
        ON_THE_GROUND,
        Tool::bucket(TEETH),
        0.5 * SAND_AT_5_CM_N,
    );
    let mut sim = Sim::new(world).unwrap();
    drive(&mut sim, weak).unwrap();
    sim.step(120);
    let read = sim.tool(weak).unwrap();
    assert!(read.held && read.stalled, "{read:?}");
    assert!(ground(&sim).0 < 1e-9);
}

/// Teeth 5 cm in rock, on a slider that leads `rise_deg` over the level: how far the tray got
/// in two seconds, metres, and whether it was held at the end.
fn out_of_rock(rise_deg: f64) -> (f64, bool) {
    let mut world = dig_world("rock");
    let id = tray(
        &mut world,
        "Tray",
        ON_THE_GROUND,
        Tool::bucket(TEETH),
        STRONG_N,
    );
    let rise = deg_to_rad(rise_deg);
    let mut slider = tray_slider(STRONG_N);
    if let Component::Joint(joint) = &mut slider
        && let JointKind::Prismatic(prismatic) = &mut joint.kind
    {
        prismatic.axis = [0.0, rise.psin(), -rise.pcos()];
    }
    world.entity_mut(id).unwrap().set_component(slider);
    let mut sim = Sim::new(world).unwrap();
    drive(&mut sim, id).unwrap();
    sim.step(120);
    let [x, y, z] = sim.physics().pose(id).unwrap().position;
    ((x * x + y * y + z * z).sqrt(), sim.tool(id).unwrap().held)
}

#[test]
fn a_tool_its_drives_lift_comes_out_of_ground_it_cannot_cut() {
    // Along the ground and at 10 degrees up, the edge goes on into the rock before it: held.
    for rise_deg in [0.0, 10.0] {
        let (moved, held) = out_of_rock(rise_deg);
        assert!(held && moved < 0.02, "{rise_deg}: {moved} m, held {held}");
    }
    // Steeper than the ground before it breaks up to the surface (rock stands at 40 degrees,
    // so 45 - 40 / 2 = 25), it lifts what lies on it and comes out: 0.2 m/s for two seconds,
    // less the ramp.
    for rise_deg in [40.0, 60.0, 90.0] {
        let (moved, held) = out_of_rock(rise_deg);
        assert!(!held && moved > 0.3, "{rise_deg}: {moved} m, held {held}");
    }
}

#[test]
fn a_target_drives_the_dig_as_an_axis_does() {
    // `sim.input`'s `targets` moves an actuator without an axis: a bucket sent a metre
    // along its slider digs as one driven by an axis. (It cut nothing before 2026-12-21: a
    // drive was read from the axis alone, and the bucket curled into the ground uncut.)
    let mut world = dig_world("sand");
    let sent = tray(
        &mut world,
        "Tray",
        ON_THE_GROUND,
        Tool::bucket(TEETH),
        STRONG_N,
    );
    let mut sim = Sim::new(world).unwrap();
    sim.set_actuator_targets(sent, BTreeMap::from([(sent, 1.0)]))
        .unwrap();
    let mut cut = 0.0;
    for _ in 0..300 {
        sim.step(1);
        let read = sim.tool(sent).unwrap();
        assert!(!read.held && !read.stalled, "{read:?}");
        cut += read.cut_m3;
    }
    let read = sim.tool(sent).unwrap();
    assert!(cut > 0.05, "cut {cut}");
    assert!(
        read.load_m3 > 0.05 && (read.load_m3 - cut).abs() < 1e-9,
        "{read:?}"
    );
    let (lost, set_down) = ground(&sim);
    assert!((lost - cut).abs() < 1e-9, "{cut} cut, {lost} in the layer");
    assert_eq!(set_down, 0.0, "a bucket under its capacity pushes nothing");
    let z = crate::common::pos(&sim, sent)[2];
    assert!(z < -0.9, "the tray is at z {z}");
    // At its target the tool stands still: the face before it is cut once, as it arrives
    // (a cell, 0.02 m³), and nothing after that.
    sim.step(120);
    let rest = ground(&sim).0;
    assert!(rest - lost < 0.03, "{} cut on arriving", rest - lost);
    sim.step(120);
    assert_eq!(ground(&sim).0, rest, "the ground went on being cut at rest");
    let read = sim.tool(sent).unwrap();
    assert_eq!(read.motion_mps, 0.0, "{read:?}");
    assert!(!read.held && !read.stalled, "{read:?}");
}

#[test]
fn a_drive_holding_its_target_digs_its_face_once_and_nothing_more() {
    // Its teeth 5 cm under the sand, the tray's slider holds the target it was made at:
    // the tool stands still, whatever its drive is asked to correct its droop with. It
    // cuts the face before it and the floor under it, once, as a bucket standing in its
    // trench does (so its box does not chafe in uncut ground), and nothing after that.
    let mut world = dig_world("sand");
    let idle = tray(&mut world, "Tray", TRAY_AT, Tool::bucket(TEETH), STRONG_N);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    let (face, set_down) = ground(&sim);
    let read = sim.tool(idle).unwrap();
    assert!(face > 0.0 && face < 0.5, "{face} cut");
    assert_eq!(set_down, 0.0);
    assert!(!read.held && !read.stalled, "{read:?}");
    assert_eq!(read.motion_mps, 0.0, "{read:?}");
    sim.step(240);
    assert_eq!(ground(&sim).0, face, "the ground went on being cut at rest");
    let z = crate::common::pos(&sim, idle)[2];
    assert!(z.abs() < 1e-3, "the tray moved: z {z}");
}

#[test]
fn a_bucket_fills_to_its_capacity_and_pushes_the_rest() {
    let mut world = dig_world("sand");
    let mut tool = Tool::bucket(EDGE);
    tool.capacity_m3 = Some(0.06);
    let bucket = tray(&mut world, "Tray", TRAY_AT, tool, STRONG_N);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    let early = sim.tool(bucket).unwrap();
    let (cut, fill) = ground(&sim);
    assert!(
        (early.load_m3 - 0.06).abs() < 1e-9 && fill > 0.04,
        "{early:?}, cut {cut}, fill {fill}"
    );
    // Ten seconds of travel: far more sand than it holds.
    drive(&mut sim, bucket).unwrap();
    sim.step(600);
    let read = sim.tool(bucket).unwrap();
    assert!((read.load_m3 - 0.06).abs() < 1e-9, "{read:?}");
    assert!(read.carried_m3 == 0.0, "{read:?}");
    let (cut, fill) = ground(&sim);
    assert!(cut > 0.25, "it went on digging: {cut}");
    assert!(
        (cut - fill - 0.06).abs() < 1e-9,
        "cut {cut}, fill {fill}: what it does not hold it sets down"
    );
    // What it carries is sand and it weighs what sand does.
    let load = sim.world().entity(bucket).unwrap().load().unwrap();
    assert_eq!(load.soil, "sand");
    assert!((load.weighs_kg(0.0) - 0.06 * Soil::SAND.density_kg_m3).abs() < 1e-6);
}

#[test]
fn a_blade_pushes_a_ridge_that_stands_at_its_angle() {
    let mut world = dig_world("sand");
    let blade = tray(&mut world, "Blade", TRAY_AT, Tool::blade(EDGE), STRONG_N);
    let mut sim = Sim::new(world).unwrap();
    drive(&mut sim, blade).unwrap();
    let mut rolled = 0.0;
    for _ in 0..300 {
        sim.step(1);
        // What it pushes is told as it goes: on to the ridge before its edge.
        let read = sim.tool(blade).unwrap();
        for fall in sim.soil_falls() {
            assert_eq!((fall.entity, fall.how), (blade, FallKind::Push));
            assert_eq!(fall.volume_m3, read.pushed_m3);
            assert!(fall.lands[2] < fall.line[0][2], "ahead of it: {fall:?}");
            rolled += fall.volume_m3;
        }
    }
    assert!(rolled > 0.1, "{rolled} m3 rolled before the blade");
    let read = sim.tool(blade).unwrap();
    assert!(!read.held, "{read:?}");
    assert!(read.load_m3 == 0.0 && read.carried_m3 == 0.0, "{read:?}");
    let (cut, fill) = ground(&sim);
    // The trench is about 0.11 m3 of sand; the rest is its own ridge, taken at the back and
    // set down at the front again as the blade advances.
    assert!(between(cut, 0.15, 0.6), "cut {cut}");
    assert!(
        (cut - fill).abs() < 1e-9,
        "what a blade cuts is all set down: {cut} vs {fill}"
    );
    // The ridge is ahead of the blade: its top lies a cell and more before its edge.
    let z = crate::common::pos(&sim, blade)[2];
    let layer = sim.world().soil.as_ref().unwrap();
    let (mut apex, mut apex_at) = (0.0, [0.0, 0.0]);
    let mut ridge = 0;
    for s in layer.iter() {
        let at = world_at(s.at);
        if s.fill_m > apex {
            apex = s.fill_m;
            apex_at = at;
        }
        if s.fill_m > 1e-4 {
            ridge += 1;
        }
    }
    assert!(
        apex_at[1] < z - 0.3,
        "the ridge's top at {apex_at:?}, the blade at z {z}"
    );
    assert!((4..=2000).contains(&ridge), "{ridge} samples of ridge");
    assert!(between(apex, 0.02, 0.45), "apex {apex}");
    // At the angle of repose: no two neighbouring samples of the ridge stand further apart
    // than the distance between them times the tangent, a tenth over.
    let tan = deg_to_rad(Soil::SAND.repose_deg).ptan();
    let surface = |at: [u32; 2]| -> Option<f64> {
        layer
            .get(at)
            .map(|s| s.fill_m - s.cut_m)
            .or_else(|| (at[0] < SAMPLES && at[1] < SAMPLES).then_some(0.0))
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
                "a heap steeper than its angle: {:?} over {other:?}",
                s
            );
        }
    }
}

#[test]
fn the_ground_a_tool_moved_is_what_a_whole_rebuild_makes() {
    // The running world's ground after a dig is the ground its document builds: what
    // stopping the play would save.
    let mut world = dig_world("sand");
    let blade = tray(&mut world, "Blade", TRAY_AT, Tool::blade(EDGE), STRONG_N);
    let mut sim = Sim::new(world).unwrap();
    drive(&mut sim, blade).unwrap();
    sim.step(240);
    let running = sim.heights().unwrap();
    let whole = sim.world().build_ground().unwrap().unwrap();
    assert_eq!(running.heights(), whole.field.heights());
    assert_eq!(running.weights(), whole.field.weights());
}

/// A boom: 2 m along x, 300 kg, its base at [1, 0.5, 0], hinged to the world about z at its
/// near end's bottom (so its weight turns it with 300 x g x 1, and what hangs at its far end,
/// 2 m out, with its own weight x g x 2; its actuator is a quick one, as the actuators'
/// tests' are: a slow one, 2 degrees a second, rests 2 degrees under its load); and a bucket
/// on long teeth on a slider under its far end, toward the bucket's front, hanging at
/// `bucket_at`: its box stays clear of the boom above and of the ground below.
fn boom_world(
    bucket_at: [f64; 3],
    load: Option<SoilLoad>,
    capacity_m3: Option<f64>,
) -> (World, EntityId, EntityId) {
    const BOOM_KG: f64 = 300.0;
    const BUCKET_KG: f64 = 100.0;
    let mut world = dig_world("sand");
    let boom = world
        .add_entity(EntityDraft {
            name: "Boom".into(),
            position: [1.0, 0.5, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [2.0, 0.2, 0.2],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(BOOM_KG)),
                Component::Joint(Joint {
                    anchor: [-1.0, 0.0, 0.0],
                    ..Joint::to_world(JointKind::Revolute(Revolute {
                        axis: [0.0, 0.0, 1.0],
                        limits_deg: None,
                        motor: None,
                        actuator: Some(RotaryActuator {
                            speed_dps: 30.0,
                            max_torque_nm: 40_000.0,
                            accel_dps2: None,
                        }),
                    }))
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: TRAY_SIZE,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(BUCKET_KG)),
    ];
    components.push(Component::Joint(Joint {
        // The bucket's slider hangs from the boom's bottom at its far end, [2, 0.5, 0].
        anchor: [0.0, 0.5 - bucket_at[1], 0.0],
        other_anchor: Some([1.0, 0.0, 0.0]),
        ..Joint::to_entity(
            JointKind::Prismatic(Prismatic {
                axis: [0.0, 0.0, -1.0],
                limits_m: None,
                actuator: Some(LinearActuator {
                    speed_mps: SPEED,
                    max_force_n: 1.0e6,
                    accel_mps2: None,
                }),
            }),
            boom,
        )
    }));
    let mut tool = Tool::bucket(LONG_TEETH);
    tool.capacity_m3 = capacity_m3;
    components.push(Component::Tool(tool));
    if let Some(load) = load {
        components.push(Component::Load(load));
    }
    let bucket = world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: bucket_at,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (world, boom, bucket)
}

#[test]
fn a_body_weighs_its_load_and_the_boom_feels_the_bucket_fill() {
    // A load of the document is weighed from the start: the assembly is heavier by it.
    let load_kg = 0.2 * Soil::SAND.density_kg_m3;
    let (bare, boom, _) = boom_world(CLEAR_AT, None, None);
    let (laden, laden_boom, _) = boom_world(CLEAR_AT, Some(SoilLoad::new(0.2, "sand", None)), None);
    let mut a = Sim::new(bare).unwrap();
    let mut b = Sim::new(laden).unwrap();
    a.step(1);
    b.step(1);
    let (ma, mb) = (
        a.assembly(boom).unwrap().mass_kg,
        b.assembly(laden_boom).unwrap().mass_kg,
    );
    assert!(
        (mb - ma - load_kg).abs() < 1e-6,
        "{mb} - {ma} is not {load_kg}"
    );

    // A bucket under the boom that digs fills to a small capacity on its first tick (its
    // face and the floor before it) and, full, goes on making room for itself: what its
    // edge and body then take is pushed on before it, as a blade's ridge. The assembly is
    // heavier by
    // what it holds, and the boom, at rest, carries the bucket and its load at the same
    // arm. Both buckets are sent 0.6 m along their sliders: the digging one fills at
    // once, the clear one goes empty, and both end at rest, the same arm out. (A hinge
    // reads its load exactly at rest up to some way under its actuator's limit; a third
    // over it, here, the boom sinks a few degrees, sleeps, and says little.)
    let capacity = 0.06;
    let held_kg = capacity * Soil::SAND.density_kg_m3;
    let (clear, bare_boom, clear_bucket) = boom_world(CLEAR_AT, None, None);
    let (digging, boom, bucket) = boom_world(DIGGING_AT, None, Some(capacity));
    let mut bare = Sim::new(clear).unwrap();
    let mut sim = Sim::new(digging).unwrap();
    bare.set_actuator_targets(bare_boom, BTreeMap::from([(clear_bucket, 0.6)]))
        .unwrap();
    sim.set_actuator_targets(boom, BTreeMap::from([(bucket, 0.6)]))
        .unwrap();
    let mut pushed = 0.0;
    let mut filled_at = None;
    for tick in 1..=240 {
        bare.step(1);
        sim.step(1);
        let read = sim.tool(bucket).unwrap();
        pushed += read.pushed_m3;
        if filled_at.is_none() && read.load_m3 >= capacity - 1e-9 {
            filled_at = Some(tick);
        }
    }
    assert!(
        filled_at.is_some_and(|tick| (1..=200).contains(&tick)) && pushed > 0.0,
        "the bucket fills and makes room for itself: filled at {filled_at:?}, {pushed} pushed"
    );
    let t_bare = bare.actuator(bare_boom).unwrap().load;
    let t_laden = sim.actuator(boom).unwrap().load;
    let m_bare = bare.assembly(bare_boom).unwrap().mass_kg;
    let m_laden = sim.assembly(boom).unwrap().mass_kg;
    assert!(
        (m_laden - m_bare - held_kg).abs() < 1e-6,
        "mass {m_bare} to {m_laden}, load {held_kg}"
    );
    // The boom's own weight at 1 m and the bucket's at 2 m, wherever it is along its
    // slider; the load's at 2 m on top.
    let arm = 2.0;
    let own = (300.0 * 1.0 + 100.0 * arm) * GRAVITY_MPS2;
    assert!(
        (t_bare - own).abs() < 0.02 * own,
        "the boom carries the empty bucket: {t_bare}, {own} looked for"
    );
    let looked = held_kg * GRAVITY_MPS2 * arm;
    assert!(
        (t_laden - t_bare - looked).abs() < 0.1 * looked,
        "the boom carries {t_bare} and with the bucket filled {t_laden}: {} apart, {looked} \
         looked for",
        t_laden - t_bare
    );
}

#[test]
fn a_dig_and_dump_cycle_conserves_volume_at_every_tick() {
    // A bucket hinged to the world at its back top, its edge 5 cm under the sand, with a
    // curl actuator that can lift its edge through it. It fills in its first tick; curled
    // up past its dump angle (100 degrees by default) it lets its load go. What was taken
    // from the ground is in the bucket and on the ground together, at every tick.
    let mut world = dig_world("sand");
    let mut components = tray_body();
    components.push(Component::Joint(Joint {
        anchor: [0.0, TRAY_SIZE[1], TRAY_SIZE[2] * 0.5],
        ..Joint::to_world(JointKind::Revolute(Revolute {
            axis: [1.0, 0.0, 0.0],
            limits_deg: None,
            motor: None,
            actuator: Some(RotaryActuator {
                speed_dps: 60.0,
                max_torque_nm: 150_000.0,
                accel_dps2: None,
            }),
        }))
    }));
    components.push(Component::Tool(Tool::bucket(EDGE)));
    let bucket = world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: TRAY_AT,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    let (mut cut, mut fill, mut dumped) = (0.0, 0.0, 0.0);
    let mut filled_at = None;
    let mut dumping_at = None;
    for tick in 1..=200 {
        if tick == 30 {
            sim.set_actuator_axes(bucket, BTreeMap::from([(bucket, 1.0)]))
                .unwrap();
        }
        sim.step(1);
        let read = sim.tool(bucket).unwrap();
        (cut, fill) = ground(&sim);
        dumped += read.dumped_m3;
        if filled_at.is_none() && read.load_m3 > 0.0 {
            filled_at = Some(tick);
        }
        if dumping_at.is_none() && read.dumped_m3 > 0.0 {
            dumping_at = Some(tick);
        }
        assert!(
            (cut - read.load_m3 - fill).abs() < 1e-9,
            "tick {tick}: cut {cut}, in the bucket {}, set down {fill}",
            read.load_m3
        );
    }
    assert_eq!(filled_at, Some(1), "the bucket fills in its first tick");
    let started = dumping_at.expect("the bucket dumps");
    // Curling at 60 degrees a second, from a standing start on its ramp, brings it past
    // 100 degrees in about two seconds: the dump starts then and is over half a second
    // later.
    assert!(
        started > 30 + 100 && started < 30 + 135,
        "dumps at tick {started}"
    );
    assert!(
        dumped > 0.05 && dumped < 0.6,
        "what it let go is a scoop of the tray: {dumped}"
    );
    assert!(sim.world().entity(bucket).unwrap().load().is_none());
    assert!((cut - fill).abs() < 1e-9, "{cut} cut, {fill} set down");
}

#[test]
fn a_tilted_bucket_lets_its_load_go_over_half_a_second() {
    let held = SoilLoad::new(0.3, "sand", None);
    let bucket_in = |world: &mut World, pitch_deg: f64| {
        let mut components = tray_body();
        components.push(Component::Joint(Joint::to_world(JointKind::Fixed(
            Fixed {},
        ))));
        components.push(Component::Tool(Tool::bucket(EDGE)));
        components.push(Component::Load(held.clone()));
        world
            .add_entity(EntityDraft {
                name: "Bucket".into(),
                position: [0.0, 1.0, 0.0],
                pitch_deg,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    };
    // Tilted past 100 degrees, a metre up: it lets its load go at a thirtieth a tick, and
    // the heap is the load.
    let mut world = dig_world("sand");
    let bucket = bucket_in(&mut world, 120.0);
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let read = sim.tool(bucket).unwrap();
    assert!(between(read.tilt_deg, 119.0, 121.0), "{read:?}");
    assert!(
        (read.dumped_m3 - 0.3 / TOOL_DUMP_TICKS).abs() < 1e-9,
        "{read:?}"
    );
    assert!(
        read.cut_m3 == 0.0 && !read.held && read.depth_m == 0.0,
        "nothing to dig in the air: {read:?}"
    );
    sim.step(TOOL_DUMP_TICKS as u32);
    assert!(sim.world().entity(bucket).unwrap().load().is_none());
    let (cut, fill) = ground(&sim);
    assert!(cut < 1e-12, "{cut}");
    assert!((fill - 0.3).abs() < 1e-9, "the heap is the load: {fill}");
    // The heap is a cone at the bucket's foot, not a column.
    let layer = sim.world().soil.as_ref().unwrap();
    let apex = layer.iter().map(|s| s.fill_m).fold(0.0, f64::max);
    assert!(between(apex, 0.05, 0.6), "apex {apex}");
    // Upright, a bucket that starts with a load keeps it.
    let mut world = dig_world("sand");
    let bucket = bucket_in(&mut world, 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    assert_eq!(
        sim.world()
            .entity(bucket)
            .unwrap()
            .load()
            .unwrap()
            .volume_m3,
        0.3
    );
    assert!(sim.world().soil.is_none());
}

#[test]
fn the_hash_follows_the_tools_and_only_them() {
    let run = |force: f64| -> Vec<u64> {
        let mut world = dig_world("sand");
        let tray = tray(&mut world, "Tray", TRAY_AT, Tool::bucket(EDGE), force);
        let mut sim = Sim::new(world).unwrap();
        drive(&mut sim, tray).unwrap();
        let mut hashes = Vec::new();
        for _ in 0..4 {
            sim.step(60);
            hashes.push(sim.state_hash());
        }
        hashes
    };
    assert_eq!(run(STRONG_N), run(STRONG_N));
    assert_eq!(run(0.5 * SAND_AT_5_CM_N), run(0.5 * SAND_AT_5_CM_N));
    // Digging moves the hash; a world whose tool is held hashes as one that stands still.
    assert_ne!(run(STRONG_N), run(0.5 * SAND_AT_5_CM_N));
    // A world without a tool keeps the hash it had: the same bodies without the `tool`.
    let bare = |with: bool| {
        let mut world = dig_world("sand");
        let mut components = tray_body();
        if with {
            components.push(Component::Tool(Tool::bucket(EDGE)));
        }
        components.push(tray_slider(STRONG_N));
        let tray = world
            .add_entity(EntityDraft {
                name: "Tray".into(),
                position: [0.0, 0.05, 0.0],
                components,
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        drive(&mut sim, tray).unwrap();
        sim.step(120);
        sim.state_hash()
    };
    let (without, with) = (bare(false), bare(true));
    assert_ne!(without, with, "a tool is in the hash under its mark");
    assert_eq!(bare(false), without);
    assert_eq!(bare(true), with);
}
