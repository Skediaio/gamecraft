//! An actuator reaches its target and holds it under any load within its limit, and goes
//! the way that reaches it (`docs/design/physics.md`, *Actuators*): the tool-dig
//! excavator's (`gamecraft-wasmcheck`'s `tool-dig` scene, as data here) stick ordered in
//! under a laden bucket, the bucket lifted out through its ridge, the boom moving alone,
//! a hinge half a turn from its target, and a slider under nine tenths of its limit.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use gamecraft_sim::{GRAVITY_MPS2, Sim, SimError};
use gamecraft_world::joint::{LinearActuator, Prismatic, Revolute, RotaryActuator};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Collision, Component, DEFAULT_LAYER, EntityDraft, EntityId, Joint, JointKind, Layers,
    Shape, ShapeKind, SoilEntry, Terrain, TerrainSource, Tool, World,
};

/// How far a hinge's actuator may swing past its target under a load, degrees: a degree,
/// twice the half degree a bare hinge keeps (`tests/it/actuators.rs`), for a joint whose
/// load changes as its bucket tears through soil.
const OVERSHOOT_DEG: f64 = 1.0;
/// How far a hinge's actuator may rest from its target while another joint of its chain
/// moves, and after, degrees.
const HOLD_DEG: f64 = 0.5;
/// The same of a slider, metres: five millimetres.
const SLIDER_M: f64 = 0.005;

/// The collision layer of the parts of a machine: they meet `default` (the ground) and not
/// each other.
const MACHINE_LAYER: &str = "machine";

/// The loose sand of the tool-dig scene, megapascals.
const LOOSE_SAND_MPA: f64 = 0.3;
/// What the digging excavator's bucket holds, cubic metres.
const DIG_BUCKET_CAPACITY_M3: f64 = 0.6;
/// The sand's density, kilograms per cubic metre.
const SAND_KG_M3: f64 = 1600.0;

/// A part of a machine: a box body of `size` and `mass_kg`, its base at `at`, on the
/// machine's layer, with the joints given.
fn machine_part(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    at: [f64; 3],
    mass_kg: f64,
    joints: Vec<Joint>,
) -> EntityId {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
        Component::Collision(Collision {
            layer: Some(MACHINE_LAYER.to_owned()),
            collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
        }),
    ];
    components.extend(joints.into_iter().map(Component::Joint));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A hinge about z of the part to `other`: `anchor` in the part's own frame meets
/// `other_anchor` in `other`'s; an actuator of `speed_dps` and `max_torque_nm` within
/// `limits_deg`.
fn hinge(
    other: EntityId,
    anchor: [f64; 3],
    other_anchor: [f64; 3],
    limits_deg: [f64; 2],
    speed_dps: f64,
    max_torque_nm: f64,
) -> Joint {
    Joint {
        anchor,
        other_anchor: Some(other_anchor),
        ..Joint::to_entity(
            JointKind::Revolute(Revolute {
                axis: [0.0, 0.0, 1.0],
                limits_deg: Some(limits_deg),
                motor: None,
                actuator: Some(RotaryActuator {
                    speed_dps,
                    max_torque_nm,
                    accel_dps2: None,
                }),
            }),
            other,
        )
    }
}

/// A slewing ring about y of the part to `other`: a hinge's actuator on the upright axis.
fn ring(
    other: EntityId,
    anchor: [f64; 3],
    other_anchor: [f64; 3],
    limits_deg: [f64; 2],
    speed_dps: f64,
    max_torque_nm: f64,
) -> Joint {
    Joint {
        anchor,
        other_anchor: Some(other_anchor),
        ..Joint::to_entity(
            JointKind::Revolute(Revolute {
                axis: [0.0, 1.0, 0.0],
                limits_deg: Some(limits_deg),
                motor: None,
                actuator: Some(RotaryActuator {
                    speed_dps,
                    max_torque_nm,
                    accel_dps2: None,
                }),
            }),
            other,
        )
    }
}

/// The digging excavator of the tool-dig scene, as that scene has it: a 4 t undercarriage,
/// a 1200 kg upper on a slewing ring (15 degrees a second, 20 000 N·m), a 300 kg boom
/// hinged to the upper (30 a second, 300 000 N·m, -80 to 60), a 150 kg stick hinged to the
/// boom's end (150 000 N·m, -150 to 120) and a 150 kg bucket of 1 m hinged to the stick's
/// (120 000 N·m, -150 to 90) with a cutting edge along its front bottom and a capacity of
/// 0.6 m³. `[slew, upper, boom, stick, bucket]`: `slew` is the body the four are driven by.
fn digger(world: &mut World) -> [EntityId; 5] {
    let slew = machine_part(
        world,
        "Undercarriage",
        [2.6, 0.8, 2.0],
        [0.0, 0.0, 0.0],
        4000.0,
        Vec::new(),
    );
    let upper = machine_part(
        world,
        "Upper",
        [1.8, 1.0, 1.6],
        [0.0, 0.8, 0.0],
        1200.0,
        vec![ring(
            slew,
            [0.0, 0.0, 0.0],
            [0.0, 0.8, 0.0],
            [-180.0, 180.0],
            15.0,
            20_000.0,
        )],
    );
    let boom = machine_part(
        world,
        "Boom",
        [3.0, 0.3, 0.3],
        [1.9, 1.8, 0.0],
        300.0,
        vec![hinge(
            upper,
            [-1.5, 0.15, 0.0],
            [0.4, 1.15, 0.0],
            [-80.0, 60.0],
            30.0,
            300_000.0,
        )],
    );
    let stick = machine_part(
        world,
        "Stick",
        [1.5, 0.3, 0.3],
        [4.1, 1.8, 0.0],
        150.0,
        vec![hinge(
            boom,
            [-0.75, 0.15, 0.0],
            [1.45, 0.15, 0.0],
            [-150.0, 120.0],
            30.0,
            150_000.0,
        )],
    );
    let mut tool = Tool::bucket([[0.5, 0.0, -0.5], [0.5, 0.0, 0.5]]);
    tool.capacity_m3 = Some(DIG_BUCKET_CAPACITY_M3);
    let bucket = world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: [5.3, 0.95, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(150.0)),
                Component::Collision(Collision {
                    layer: Some(MACHINE_LAYER.to_owned()),
                    collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
                }),
                Component::Joint(hinge(
                    stick,
                    [-0.5, 1.0, 0.0],
                    [0.7, 0.15, 0.0],
                    [-150.0, 90.0],
                    30.0,
                    120_000.0,
                )),
                Component::Tool(tool),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    [slew, upper, boom, stick, bucket]
}

/// The tool-dig scene's world: flat ground of loose sand at cells of 25 cm, the machine on
/// its own collision layer.
fn dig_world() -> World {
    let mut world = World::new("actuator-hold", 7);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: 0.25,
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
            repose_deg: Some(32.0),
            cut_resistance_mpa: Some(LOOSE_SAND_MPA),
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
        },
    );
    world
}

/// The excavator of the tool-dig scene, its simulation and its parts.
struct Rig {
    sim: Sim,
    slew: EntityId,
    #[allow(dead_code)]
    upper: EntityId,
    boom: EntityId,
    stick: EntityId,
    bucket: EntityId,
}

impl Rig {
    fn new() -> Rig {
        let mut world = dig_world();
        let [slew, upper, boom, stick, bucket] = digger(&mut world);
        world.validate().unwrap();
        Rig {
            sim: Sim::new(world).unwrap(),
            slew,
            upper,
            boom,
            stick,
            bucket,
        }
    }

    /// Sends one actuator's target.
    fn order(&mut self, actuator: EntityId, target: f64) {
        self.sim
            .set_actuator_targets(self.slew, BTreeMap::from([(actuator, target)]))
            .unwrap();
    }

    /// Where an actuator is, degrees.
    fn at(&self, actuator: EntityId) -> f64 {
        self.sim.actuator(actuator).unwrap().position
    }

    /// What the bucket holds, cubic metres.
    fn load(&self) -> f64 {
        self.sim.tool(self.bucket).unwrap().load_m3
    }

    /// A line of an actuator's trace: where it is and going, what it is asked, what it
    /// pushes with beyond the chain's weight, the scale of its motor's target, how fast it
    /// went when told and what it carries.
    fn line(&self, tick: u32, actuator: EntityId) -> String {
        let read = self.sim.actuator(actuator).unwrap();
        let kept = self.sim.actuator_kept(actuator).unwrap_or_default();
        format!(
            "t{tick}: {:.3} -> {:.2}, asked {:.2} deg/s, push {:.0}, scale {:.1}, moved {:.2}, \
             load {:.0}, brake {:.0}, stalled {}\n",
            read.position,
            read.target,
            kept.commanded.to_degrees(),
            kept.push,
            kept.scale,
            kept.moved_at_command.to_degrees(),
            read.load,
            kept.brake,
            read.stalled,
        )
    }

    /// The dig of the tool-dig scene: the stick curls in to 60 and the boom comes down to
    /// -30 over the ground, and the bucket curls to -90 through the sand until it is full.
    fn dig(&mut self) {
        self.order(self.stick, 60.0);
        self.sim.step(240);
        self.order(self.boom, -30.0);
        self.sim.step(180);
        assert_eq!(self.load(), 0.0, "nothing is cut on the way down");
        self.order(self.bucket, -90.0);
        self.sim.step(360);
        let load = self.load();
        assert!(
            (load - DIG_BUCKET_CAPACITY_M3).abs() < 1e-9,
            "the bucket holds {load} m³ after the dig, not {DIG_BUCKET_CAPACITY_M3}"
        );
    }

    /// Steps `ticks` and gives the trace of `actuator` every ten ticks.
    fn traced(&mut self, actuator: EntityId, ticks: u32) -> String {
        let mut trace = String::new();
        for tick in 1..=ticks {
            self.sim.step(1);
            if tick % 10 == 0 {
                trace.push_str(&self.line(tick, actuator));
            }
        }
        trace
    }
}

#[test]
fn the_stick_ordered_in_under_a_laden_bucket_stays_within_its_tolerance() {
    let mut rig = Rig::new();
    rig.dig();
    let dug = rig.at(rig.stick);
    assert!(
        (dug - 60.0).abs() <= HOLD_DEG,
        "the dig left the stick at {dug}, not 60 within {HOLD_DEG}"
    );
    // The stick comes further in, the bucket full of sand in the ground: it must end at
    // its target, and never swing past it by more than the tolerance.
    rig.order(rig.stick, 100.0);
    let mut past = f64::NEG_INFINITY;
    let mut trace = String::new();
    for tick in 1..=300 {
        rig.sim.step(1);
        let at = rig.at(rig.stick);
        past = past.max(at - 100.0);
        if tick % 10 == 0 {
            trace.push_str(&rig.line(tick, rig.stick));
        }
    }
    let end = rig.at(rig.stick);
    assert!(
        past <= OVERSHOOT_DEG,
        "the stick swung {:.1} degrees past 100 (tolerance {OVERSHOOT_DEG}); ended at \
         {:.2}\n{trace}",
        past,
        end
    );
    assert!(
        (end - 100.0).abs() <= HOLD_DEG,
        "the stick ended at {end}, not 100 within {HOLD_DEG}\n{trace}"
    );
}

#[test]
fn the_bucket_lifted_out_through_its_ridge_leaves_the_stick_within_its_tolerance() {
    let mut rig = Rig::new();
    rig.dig();
    // The boom alone lifts the arm: the bucket tears up through the ridge it pushed, and
    // the stick, holding its 60 under the laden bucket, must stay within the tolerance
    // of it all the way.
    rig.order(rig.boom, 30.0);
    let mut farthest = 0.0_f64;
    let mut trace = String::new();
    for tick in 1..=210 {
        rig.sim.step(1);
        farthest = farthest.max((rig.at(rig.stick) - 60.0).abs());
        if tick % 10 == 0 {
            trace.push_str(&rig.line(tick, rig.stick));
            trace.push_str(&rig.line(tick, rig.boom));
        }
    }
    let boom = rig.at(rig.boom);
    assert!(
        (boom - 30.0).abs() <= 1.0,
        "the boom ended at {boom}, not 30: the lift did not happen\n{trace}"
    );
    assert!(
        farthest <= OVERSHOOT_DEG,
        "the stick left its 60 by {:.1} degrees as the bucket came out through its ridge \
         (tolerance {OVERSHOOT_DEG})\n{trace}",
        farthest,
    );
}

#[test]
fn the_boom_moving_alone_leaves_the_stick_at_its_target() {
    let mut rig = Rig::new();
    rig.dig();
    // The boom alone lifts the arm, and the stick, under the laden bucket, ends where it
    // was: no creep while another joint of its chain moves, none after.
    rig.order(rig.boom, 30.0);
    let trace = rig.traced(rig.stick, 210);
    let lifted = rig.at(rig.stick);
    rig.sim.step(120);
    let rested = rig.at(rig.stick);
    let last = rig.line(330, rig.stick);
    assert!(
        (lifted - 60.0).abs() <= HOLD_DEG && (rested - 60.0).abs() <= HOLD_DEG,
        "the stick rested {:.2} degrees from 60 after the lift and {:.2} two seconds on \
         (tolerance {HOLD_DEG})\n{trace}{last}",
        lifted - 60.0,
        rested - 60.0,
    );
}

/// A boom hinged to the world about z: 300 kg, 3 m, its actuator of 30 degrees a second
/// and 40 000 N·m within `limits_deg` (none: free).
fn free_boom(limits_deg: Option<[f64; 2]>) -> (Sim, EntityId) {
    let mut world = World::new("way-round", 7);
    let boom = world
        .add_entity(EntityDraft {
            name: "Boom".into(),
            position: [1.5, 2.0, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [3.0, 0.3, 0.3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(300.0)),
                Component::Joint(Joint {
                    anchor: [-1.5, 0.15, 0.0],
                    ..Joint::to_world(JointKind::Revolute(Revolute {
                        axis: [0.0, 0.0, 1.0],
                        limits_deg,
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
    world.validate().unwrap();
    (Sim::new(world).unwrap(), boom)
}

/// Where the boom goes for `ticks`: its lowest and highest angle and where it ends.
fn travel(sim: &mut Sim, boom: EntityId, ticks: u32) -> (f64, f64, f64, bool) {
    let mut lowest = f64::INFINITY;
    let mut highest = f64::NEG_INFINITY;
    let mut through_zero = false;
    for _ in 0..ticks {
        sim.step(1);
        let at = sim.actuator(boom).unwrap().position;
        lowest = lowest.min(at);
        highest = highest.max(at);
        through_zero |= at.abs() < 5.0;
    }
    (
        lowest,
        highest,
        sim.actuator(boom).unwrap().position,
        through_zero,
    )
}

#[test]
fn a_hinge_half_a_turn_from_its_target_goes_the_way_that_reaches_it() {
    // Within limits -150 to 90: a hinge at -90 ordered to 90 is half a turn from it either
    // way, and one way ends in its limit. It goes the other: up through 0 to 90, and is
    // never below where it started.
    let (mut sim, boom) = free_boom(Some([-150.0, 90.0]));
    sim.set_actuator_targets(boom, BTreeMap::from([(boom, -90.0)]))
        .unwrap();
    sim.step(240);
    let start = sim.actuator(boom).unwrap().position;
    assert!(
        (start + 90.0).abs() < 0.5,
        "the hinge is at {start}, not -90"
    );
    sim.set_actuator_targets(boom, BTreeMap::from([(boom, 90.0)]))
        .unwrap();
    let (lowest, highest, end, _) = travel(&mut sim, boom, 400);
    assert!(
        (end - 90.0).abs() < 0.5,
        "ordered from -90 to 90 the hinge ended at {end} (lowest {lowest}, highest \
         {highest}): it went the way of its limit"
    );
    assert!(lowest > -91.0, "the hinge went down to {lowest} first");

    // Without limits a hinge takes the shorter way; half a turn from its target either
    // way, it takes the way a positive speed turns: up through 0.
    let (mut sim, boom) = free_boom(None);
    sim.set_actuator_targets(boom, BTreeMap::from([(boom, -90.0)]))
        .unwrap();
    sim.step(240);
    sim.set_actuator_targets(boom, BTreeMap::from([(boom, 90.0)]))
        .unwrap();
    let (lowest, highest, end, _) = travel(&mut sim, boom, 400);
    assert!(
        (end - 90.0).abs() < 0.5 && lowest > -91.0 && highest < 91.0,
        "half a turn from its target a free hinge ended at {end} (lowest {lowest}, highest \
         {highest})"
    );

    // Within limits -170 to 170: the shorter way from -170 to 170 runs through 180, which
    // is outside them. It goes the long way round, through 0, and reaches its target.
    let (mut sim, boom) = free_boom(Some([-170.0, 170.0]));
    sim.set_actuator_targets(boom, BTreeMap::from([(boom, -170.0)]))
        .unwrap();
    sim.step(480);
    let start = sim.actuator(boom).unwrap().position;
    assert!(
        (start + 170.0).abs() < 0.5,
        "the hinge is at {start}, not -170"
    );
    sim.set_actuator_targets(boom, BTreeMap::from([(boom, 170.0)]))
        .unwrap();
    let (lowest, _, end, through_zero) = travel(&mut sim, boom, 900);
    assert!(
        (end - 170.0).abs() < 0.5 && through_zero && lowest > -171.0,
        "ordered from -170 to 170 within its limits the hinge ended at {end} (lowest \
         {lowest}, through 0: {through_zero})"
    );

    // A target outside the limits is still refused by name.
    let why = sim
        .set_actuator_targets(boom, BTreeMap::from([(boom, 171.0)]))
        .unwrap_err();
    assert!(matches!(why, SimError::BadInput(_)), "{why}");
    assert!(why.to_string().contains("171"), "{why}");
}

#[test]
fn a_slider_under_nine_tenths_of_its_limit_reaches_its_target_and_holds_it() {
    // A 0.2 m box on an upright slider to the world, lifting a weight of nine tenths of
    // the actuator's 2000 N: it reaches 0.3 m within the tolerance and stays there.
    const LIMIT_N: f64 = 2000.0;
    const TARGET_M: f64 = 0.3;
    let weight_kg = 0.9 * LIMIT_N / GRAVITY_MPS2;
    let mut world = World::new("slider-load", 7);
    let weight = world
        .add_entity(EntityDraft {
            name: "Weight".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.2; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(weight_kg)),
                Component::Joint(Joint {
                    anchor: [0.0, 0.1, 0.0],
                    ..Joint::to_world(JointKind::Prismatic(Prismatic {
                        axis: [0.0, 1.0, 0.0],
                        limits_m: Some([-0.5, 0.5]),
                        actuator: Some(LinearActuator {
                            speed_mps: 0.3,
                            max_force_n: LIMIT_N,
                            accel_mps2: None,
                        }),
                    }))
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.set_actuator_targets(weight, BTreeMap::from([(weight, TARGET_M)]))
        .unwrap();
    let mut past = f64::NEG_INFINITY;
    let mut trace = String::new();
    for tick in 1..=240 {
        sim.step(1);
        let read = sim.actuator(weight).unwrap();
        past = past.max(read.position - TARGET_M);
        if tick % 20 == 0 {
            trace.push_str(&format!(
                "t{tick}: {:.4} m, load {:.0} N, stalled {}\n",
                read.position, read.load, read.stalled
            ));
        }
    }
    let read = sim.actuator(weight).unwrap();
    assert!(
        past <= SLIDER_M && (read.position - TARGET_M).abs() <= SLIDER_M,
        "the slider went {:.4} m past {TARGET_M} and ended at {:.4} (tolerance \
         {SLIDER_M})\n{trace}",
        past,
        read.position
    );
    assert!(
        !read.stalled,
        "nine tenths of the limit is not a stall: {read:?}"
    );
}
