//! A machine whose bucket meets the ground is not thrown (`docs/design/soil.md`, *Tools*, the
//! resistance; `docs/design/physics.md`): the ground a tool's edge meets holds it back and
//! never gives it any energy, whoever carries the edge. The rig is an excavator of 25.2 t on
//! four sprung wheels, its tyres at 700 kPa, with 1.5 cubic metres of spoil (2.25 t) in its
//! bucket. With its arm stretched out level its rear axle carries a tenth of its weight, so a
//! machine let down onto its wheels tips over its front axle and its bucket meets the
//! ground: that is honest. There it may lie on its nose and its bucket, until its driver
//! draws the arm in or a crane (`vehicle.right`) sets it back.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::{DQuat, DVec3, deg_to_rad, wrap_deg_signed};
use gamecraft_sim::{GRAVITY_MPS2, Sim, TICK_HZ};
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// The boxes of the rig's bodies, by id from 1: undercarriage, house, boom, stick, bucket.
const SIZES: [[f64; 3]; 5] = [
    [2.6, 1.1, 4.6],
    [2.6, 1.3, 3.4],
    [0.42, 0.42, 5.7],
    [0.38, 0.38, 2.9],
    [2.0, 1.0, 1.1],
];
pub const MACHINE: EntityId = EntityId(1);
/// The joints of the ring, the boom, the stick and the bucket, by the body that hangs.
pub const JOINTS: [EntityId; 4] = [EntityId(2), EntityId(3), EntityId(4), EntityId(5)];
/// Where the boom, the stick and the bucket go, degrees: the arm drawn in, and held out.
pub const ARM_IN: [f64; 3] = [30.0, -60.0, -10.0];
pub const ARM_OUT: [f64; 3] = [49.0, -49.0, -10.0];
/// The stick drawn further in, no further than the machine needs to come back on its wheels:
/// the harder it lands on them, the more the reading below errs (12.7 kJ from -130 degrees).
const ARM_DRAWN: [f64; 3] = [30.0, -90.0, 0.0];
/// How much lower than the machine's own its wheels hang in the second case, metres.
pub const LOWER_M: f64 = 0.17;
/// How high the machine's hull starts over the ground, metres, beyond what its wheels are
/// lower: where its tyres and struts carry it, and let down from 9 cm over that.
pub const ON_ITS_TYRES_M: f64 = 0.09;
const LET_DOWN_M: f64 = 0.18;
/// How much energy the reading may find that nothing gave, joules: the
/// drives are read once a tick and pushed in every substep. It is what lifts the machine 2 cm;
/// a machine that was thrown won 3 million.
const LEEWAY_J: f64 = 5_000.0;

/// A body of the arm: a box of its size on a hinge with an actuator to body `holder`.
#[allow(clippy::too_many_arguments)]
fn part(
    id: u64,
    name: &str,
    position: [f64; 3],
    mass: Value,
    axis: [f64; 3],
    limits_deg: [f64; 2],
    drive: Option<[f64; 2]>,
    (holder, anchor, other_anchor): (u64, [f64; 3], [f64; 3]),
) -> Value {
    let mut joint = json!({"type": "joint", "kind": "revolute", "other": holder,
        "axis": axis, "anchor": anchor, "other_anchor": other_anchor,
        "limits_deg": limits_deg});
    if let Some([speed_dps, max_torque_nm]) = drive {
        joint["actuator"] = json!({"speed_dps": speed_dps, "max_torque_nm": max_torque_nm});
    }
    json!({"id": id, "name": name, "position": position, "components": [
        {"type": "shape", "kind": "box", "size": SIZES[id as usize - 1]},
        mass,
        {"type": "collision", "layer": "machine", "collides_with": []},
        joint,
    ]})
}

/// The arm's joints: driven toward their targets, or free on their pins.
#[derive(Clone, Copy, PartialEq)]
pub enum Arm {
    Goes([f64; 3]),
    Free,
}

/// The machine with its arm stretched out level, `over_m` over the ground on wheels that hang
/// `lower_m` lower under it than the machine's own do.
pub fn machine(arm: Arm, lower_m: f64, over_m: f64) -> Sim {
    playing(document(arm, lower_m, over_m), arm)
}

/// The world of [`machine`], as a document.
pub fn document(arm: Arm, lower_m: f64, over_m: f64) -> Value {
    let up = lower_m + over_m;
    let drive =
        |speed_dps: f64, torque_nm: f64| (arm != Arm::Free).then_some([speed_dps, torque_nm]);
    let wheel = |x: f64, z: f64| {
        json!({"position": [x, 0.622 - lower_m, z], "radius_m": 0.5, "stiffness": 294.0,
            "damping": 21.0, "drive": true, "wheel_mass_kg": 270.0,
            "tyre_pressure_kpa": 700.0, "tyre_width_m": 0.4, "tyre_sidewall_m": 0.225,
            "peak_friction": 2.0, "reference_load_n": 29430.0,
            "cornering_stiffness_n_per_rad": 382_590.0})
    };
    let undercarriage = json!({"id": 1, "name": "Undercarriage", "position": [0.0, up, 0.0],
        "components": [
        {"type": "shape", "kind": "box", "size": SIZES[0]},
        {"type": "body", "mass_kg": 12000.0, "centre_of_mass_offset_m": [0.0, -0.3, 0.0]},
        {"type": "collision", "layer": "machine", "collides_with": ["default"]},
        {"type": "vehicle", "wheel_substeps": 16,
         "wheels": [wheel(-1.9, -1.8), wheel(1.9, -1.8), wheel(-1.9, 1.8), wheel(1.9, 1.8)],
         "anti_roll": [{"wheels": [0, 1], "n_per_m": 504_000.0},
                       {"wheels": [2, 3], "n_per_m": 504_000.0}],
         "brakes": {"torque_nm": 60000.0, "bias": 0.5, "handbrake_wheels": [0, 1, 2, 3],
                    "handbrake_torque_nm": 60000.0}},
    ]});
    let across = [1.0, 0.0, 0.0];
    let house = part(
        2,
        "House",
        [0.0, 1.1 + up, 0.0],
        json!({"type": "body", "mass_kg": 8000.0, "centre_of_mass_offset_m": [0.0, 0.5, 1.2]}),
        [0.0, 1.0, 0.0],
        [-180.0, 180.0],
        drive(40.0, 150_000.0),
        (1, [0.0; 3], [0.0, 1.1, 0.0]),
    );
    let boom = part(
        3,
        "Boom",
        [0.0, 2.49 + up, -3.25],
        json!({"type": "body", "mass_kg": 2500.0}),
        across,
        [-70.0, 75.0],
        drive(20.0, 650_000.0),
        (2, [0.0, 0.21, 2.65], [0.0, 1.6, -0.6]),
    );
    let stick = part(
        4,
        "Stick",
        [0.0, 2.51 + up, -7.15],
        json!({"type": "body", "mass_kg": 1500.0}),
        across,
        [-150.0, 60.0],
        drive(35.0, 450_000.0),
        (3, [0.0, 0.19, 1.25], [0.0, 0.21, -2.65]),
    );
    let mut bucket = part(
        5,
        "Bucket",
        [0.0, 1.7 + up, -8.95],
        json!({"type": "body", "mass_kg": 1200.0}),
        across,
        [-150.0, 90.0],
        drive(60.0, 250_000.0),
        (4, [0.0, 1.0, 0.55], [0.0, 0.19, -1.25]),
    );
    bucket["components"].as_array_mut().unwrap().extend([
        json!({"type": "tool", "edge": [[-1.0, 0.0, -0.55], [1.0, 0.0, -0.55]],
            "capacity_m3": 1.5}),
        json!({"type": "load", "volume_m3": 1.5, "soil": "spoil"}),
    ]);
    let mut document: Value =
        serde_json::from_str(&World::new("thrown", 7).to_json().unwrap()).unwrap();
    document["next_entity_id"] = json!(6);
    document["entities"] = json!([undercarriage, house, boom, stick, bucket]);
    document["physics"] = json!({"layers": ["machine"]});
    document["soils"] = json!({"spoil": {"density_kg_m3": 1500.0, "repose_deg": 35.0,
        "cut_resistance_mpa": 0.12}});
    document["terrain"] = json!({"size_m": 64.0, "cell_m": 2.0,
        "source": {"kind": "flat", "height_m": 0.0}});
    document
}

/// The simulation of such a document, its arm on its way.
pub fn playing(document: Value, arm: Arm) -> Sim {
    let mut sim = Sim::new(World::from_json(&document.to_string()).unwrap()).unwrap();
    if let Arm::Goes([boom, stick, bucket]) = arm {
        let targets = JOINTS.into_iter().zip([0.0, boom, stick, bucket]);
        sim.set_actuator_targets(MACHINE, targets.collect())
            .unwrap();
    }
    sim
}

/// What the machine has of energy, joules: its weight's, its motion's and its struts' and
/// tyres'. The bodies are read as the boxes they are.
fn energy_j(sim: &Sim) -> f64 {
    let mut energy = 0.0;
    for (id, [x, y, z]) in (1..).map(EntityId).zip(SIZES) {
        let body = sim.rigid_body(id).unwrap();
        let mass = body.mass_kg;
        let speed_squared: f64 = body.velocity_mps.iter().map(|v| v * v).sum();
        energy += mass * (GRAVITY_MPS2 * body.centre_of_mass[1] + 0.5 * speed_squared);
        // How fast it turns about its own axes.
        let turn = sim.physics().pose(id).unwrap().rotation;
        let turn = DQuat::from_array(turn).inverse();
        let spin = body.angular_velocity_dps.map(deg_to_rad);
        let [a, b, c] = (turn * DVec3::from_array(spin)).to_array();
        energy += mass / 24.0
            * (a * a * (y * y + z * z) + b * b * (x * x + z * z) + c * c * (x * x + y * y));
    }
    for wheel in &sim.vehicle(MACHINE).unwrap().wheels {
        energy += 0.5 * 294.0 * 12_000.0 * wheel.compression_m * wheel.compression_m;
        energy +=
            0.5 * wheel.tyre_stiffness_n_per_m * wheel.tyre_deflection_m * wheel.tyre_deflection_m;
    }
    energy
}

/// What was seen of a machine while it was watched.
struct Seen {
    /// The most energy it won over any stretch of the time that its actuators did not give,
    /// joules.
    won_j: f64,
    /// For how many ticks its hull touched the ground.
    belly: u32,
    /// How many ticks before the end each wheel last stood on the ground.
    off: [u32; 4],
    /// The cosine of its lean at the end.
    upright: f64,
}

/// Whether the hull of the machine touches the ground.
pub fn on_its_belly(sim: &Sim) -> bool {
    sim.physics()
        .touching()
        .iter()
        .any(|touch| touch.a == MACHINE && touch.b.is_none())
}

fn watch(sim: &mut Sim, arm: Arm, ticks: u32) -> Seen {
    let read = |sim: &Sim| {
        JOINTS.map(|joint| match arm {
            Arm::Goes(_) => sim
                .actuator(joint)
                .map(|at| (at.position, at.load))
                .unwrap(),
            Arm::Free => (0.0, 0.0),
        })
    };
    // The struts and tyres say what they carry once they have been stepped.
    sim.step(2);
    let mut before = read(sim);
    let mut given = 0.0;
    let mut least = energy_j(sim);
    let mut seen = Seen {
        won_j: 0.0,
        belly: 0,
        off: [0; 4],
        upright: 0.0,
    };
    for _ in 0..ticks {
        sim.step(1);
        let now = read(sim);
        for ((from, _), (to, load)) in before.iter().zip(&now) {
            given += load * deg_to_rad(wrap_deg_signed(to - from));
        }
        before = now;
        let own = energy_j(sim) - given;
        least = least.min(own);
        seen.won_j = seen.won_j.max(own - least);
        seen.belly += u32::from(on_its_belly(sim));
        let wheels = &sim.vehicle(MACHINE).unwrap().wheels;
        for (off, wheel) in seen.off.iter_mut().zip(wheels) {
            *off = if wheel.contact { 0 } else { *off + 1 };
        }
    }
    let [x, _, z, _] = sim.physics().pose(MACHINE).unwrap().rotation;
    seen.upright = 1.0 - 2.0 * (x * x + z * z);
    seen
}

/// Every wheel of the machine is back on the ground and it stands upright.
fn stands(what: &str, seen: &Seen) {
    assert!(
        seen.off.iter().all(|off| *off <= TICK_HZ) && seen.upright > 0.99,
        "{what}: its wheels last stood on the ground {:?} ticks before the end, and the cosine \
         of its lean is {}",
        seen.off,
        seen.upright
    );
}

fn wins_nothing(what: &str, seen: &Seen) {
    assert!(
        seen.won_j < LEEWAY_J,
        "{what}: it won {} kJ that nothing gave it",
        seen.won_j / 1000.0
    );
}

#[test]
fn a_machine_on_its_tyres_works_a_full_bucket_and_stands() {
    for (what, targets) in [("arm in", ARM_IN), ("arm out", ARM_OUT)] {
        for lower_m in [0.0, LOWER_M] {
            let what = format!("{what}, wheels {lower_m} m lower");
            let arm = Arm::Goes(targets);
            let seen = watch(&mut machine(arm, lower_m, ON_ITS_TYRES_M), arm, 600);
            wins_nothing(&what, &seen);
            stands(&what, &seen);
            // On the wheels as they hang the hull is 0.1 m off the ground and its nose, half a
            // metre before the axle, dips to it as the machine rocks. Lower, nothing but
            // tyres may touch.
            if lower_m > 0.0 {
                assert_eq!(seen.belly, 0, "{what}: its hull touched the ground");
            }
        }
    }
}

#[test]
fn a_machine_that_tips_onto_its_full_bucket_is_not_thrown() {
    for (what, targets) in [("arm in", ARM_IN), ("arm out", ARM_OUT)] {
        let arm = Arm::Goes(targets);
        let mut sim = machine(arm, LOWER_M, LET_DOWN_M);
        wins_nothing(what, &watch(&mut sim, arm, 1200));
        // With its arm in, its driver draws the stick further in: the arm answers, the bucket
        // comes out of the ground and the machine is back on its wheels. With its arm out it
        // has gone over its nose, and no order to its arm brings it back.
        if targets == ARM_IN {
            order(&mut sim, ARM_DRAWN);
            let drawn = watch(&mut sim, arm, 900);
            wins_nothing("arm drawn in", &drawn);
            answers(&sim, ARM_DRAWN);
            stands("arm drawn in", &drawn);
        }
        // A crane empties the bucket and has either back on its wheels, its arm as it was
        // made: stretched out level, where a full bucket would tip it over again.
        let mut emptied = sim.world().clone();
        emptied
            .entity_mut(EntityId(5))
            .unwrap()
            .remove_component("load");
        sim.replace_world(emptied).unwrap();
        sim.right_vehicle(MACHINE, None).unwrap();
        order(&mut sim, ARM_IN);
        let righted = watch(&mut sim, arm, 600);
        wins_nothing(&format!("{what}, righted"), &righted);
        answers(&sim, ARM_IN);
        stands(&format!("{what}, righted"), &righted);
    }
}

/// Orders the boom, the stick and the bucket to `targets`, degrees.
fn order(sim: &mut Sim, targets: [f64; 3]) {
    let [_, arm @ ..] = JOINTS;
    sim.set_actuator_targets(MACHINE, arm.into_iter().zip(targets).collect())
        .unwrap();
}

/// The arm is where it was ordered, and the bucket out of the ground.
fn answers(sim: &Sim, targets: [f64; 3]) {
    let [_, arm @ ..] = JOINTS;
    for (joint, target) in arm.into_iter().zip(targets) {
        let at = sim.actuator(joint).unwrap().position;
        assert!(
            (at - target).abs() < 2.0,
            "{joint} is at {at} degrees, ordered to {target}"
        );
    }
    let bucket = sim.tool(EntityId(5)).unwrap();
    assert!(!bucket.held && bucket.depth_m == 0.0, "{bucket:?}");
}

/// A driver who has put the bucket too deep into firm ground to cut on lifts it out again
/// (it stayed there for good, held on its way up as on its way down, until 2026-12-24).
#[test]
fn a_bucket_too_deep_to_cut_comes_out_when_its_arm_is_ordered_up() {
    let arm = Arm::Goes(ARM_IN);
    let mut sim = machine(arm, LOWER_M, ON_ITS_TYRES_M);
    sim.step(600);
    order(&mut sim, [-50.0, -20.0, -10.0]);
    sim.step(480);
    let bucket = sim.tool(EntityId(5)).unwrap();
    assert!(bucket.held && bucket.depth_m > 0.3, "{bucket:?}");
    order(&mut sim, ARM_IN);
    let seen = watch(&mut sim, arm, 900);
    wins_nothing("arm up again", &seen);
    answers(&sim, ARM_IN);
    stands("arm up again", &seen);
}

#[test]
fn a_bucket_on_a_free_arm_that_falls_into_the_ground_is_not_thrown() {
    let seen = watch(
        &mut machine(Arm::Free, LOWER_M, ON_ITS_TYRES_M),
        Arm::Free,
        600,
    );
    wins_nothing("free arm", &seen);
    stands("free arm", &seen);
}
