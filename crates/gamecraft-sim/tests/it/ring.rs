//! A machine that swings a full bucket on its slewing ring (`docs/design/physics.md`,
//! *Actuators*; `docs/design/vehicle-dynamics.md`, *What a push moves*): the ring stops at its
//! order and rests there, its push does not go from one end of its limit to the other while
//! the machine is parked, and the machine stands on its tyres alone. The rig is that of
//! `thrown.rs`.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use crate::thrown::{
    ARM_IN, ARM_OUT, Arm, JOINTS, LOWER_M, MACHINE, ON_ITS_TYRES_M, document, machine,
    on_its_belly, playing,
};
use gamecraft_sim::Sim;
use serde_json::json;

/// How far a joint may be from its order at rest, and the ring past it with the arm drawn in
/// or the undercarriage held fast, degrees.
const STOPS_DEG: f64 = 0.1;
/// How far past its order the ring may go with the arm held out, degrees: a wheel lifts in the
/// swing, and as it ends the machine rocks back under its arm harder than the ring's whole
/// limit holds.
const ROCKED_PAST_DEG: f64 = 5.0;
/// How far a joint may be from its order at rest on a machine nothing brakes, degrees: it
/// rocks slowly on its free tyres and the ring holds against that.
const ROCKING_DEG: f64 = 0.15;
/// How long a swing gets, and how long the rest after it is watched, ticks.
const SWING_TICKS: u32 = 420;
const REST_TICKS: u32 = 300;

/// What a swing did.
#[derive(Debug, Default)]
struct Swung {
    /// How far the ring went past its order, degrees.
    past_deg: f64,
    /// How far each joint was from its order after the swing, at the most, degrees.
    rest_deg: [f64; 4],
    /// How many times after the swing the ring's push went from one end of its limit to the
    /// other.
    flips: u32,
    /// For how many ticks the hull touched the ground.
    belly: u32,
}

fn swing(sim: &mut Sim, target: f64) -> Swung {
    let ring = |sim: &Sim| sim.actuator(JOINTS[0]).unwrap();
    let way = (target - ring(sim).position).signum();
    sim.set_actuator_targets(MACHINE, BTreeMap::from([(JOINTS[0], target)]))
        .unwrap();
    let mut swung = Swung::default();
    for _ in 0..SWING_TICKS {
        sim.step(1);
        swung.past_deg = swung.past_deg.max(way * (ring(sim).position - target));
        swung.belly += u32::from(on_its_belly(sim));
    }
    let mut last = 0.0;
    for _ in 0..REST_TICKS {
        sim.step(1);
        swung.belly += u32::from(on_its_belly(sim));
        for (rest_deg, joint) in swung.rest_deg.iter_mut().zip(JOINTS) {
            let read = sim.actuator(joint).unwrap();
            *rest_deg = rest_deg.max((read.position - read.target).abs());
        }
        let read = ring(sim);
        if read.load.abs() >= 0.9 * read.limit {
            swung.flips += u32::from(last * read.load < 0.0);
            last = read.load;
        }
    }
    swung
}

/// There and back, once the machine has settled with its arm at `arm`.
fn there_and_back(sim: &mut Sim) -> [Swung; 2] {
    sim.step(900);
    [88.0, 0.0].map(|target| swing(sim, target))
}

#[test]
fn a_parked_machine_swings_a_full_bucket_to_its_order_and_rests() {
    for (what, targets, past_deg) in [
        ("arm in", ARM_IN, STOPS_DEG),
        ("arm out", ARM_OUT, ROCKED_PAST_DEG),
    ] {
        let mut sim = machine(Arm::Goes(targets), LOWER_M, ON_ITS_TYRES_M);
        sim.set_parking_brake(MACHINE, true).unwrap();
        for swung in there_and_back(&mut sim) {
            assert!(
                swung.past_deg <= past_deg
                    && swung.rest_deg.iter().all(|rest| *rest <= STOPS_DEG)
                    && swung.flips == 0
                    && swung.belly == 0,
                "{what}: {swung:?}"
            );
        }
    }
}

#[test]
fn a_machine_nothing_brakes_rocks_slowly_and_its_ring_holds() {
    for (what, targets, past_deg) in [
        ("arm in", ARM_IN, STOPS_DEG),
        ("arm out", ARM_OUT, ROCKED_PAST_DEG),
    ] {
        let mut sim = machine(Arm::Goes(targets), LOWER_M, ON_ITS_TYRES_M);
        for swung in there_and_back(&mut sim) {
            assert!(
                swung.past_deg <= past_deg
                    && swung.rest_deg.iter().all(|rest| *rest <= ROCKING_DEG)
                    && swung.belly == 0,
                "{what}: {swung:?}"
            );
        }
    }
}

#[test]
fn a_ring_on_a_base_that_does_not_give_stops_at_its_order_whatever_it_carries() {
    // The same machine without wheels and a thousand times as heavy below: what the ring goes
    // past its order with the arm out is the machine's rocking and not a stop planned late.
    // Only the ring is asserted: on such a base the stick sways about its order
    // (`docs/design/physics.md`, *Actuators*, open).
    for (what, targets) in [("arm in", ARM_IN), ("arm out", ARM_OUT)] {
        let arm = Arm::Goes(targets);
        let mut document = document(arm, 0.0, 0.0);
        let undercarriage = &mut document["entities"][0]["components"];
        undercarriage[1]["mass_kg"] = json!(12.0e6);
        undercarriage
            .as_array_mut()
            .unwrap()
            .retain(|component| component["type"] != "vehicle");
        for swung in there_and_back(&mut playing(document, arm)) {
            assert!(
                swung.past_deg <= STOPS_DEG && swung.rest_deg[0] <= STOPS_DEG && swung.flips == 0,
                "{what}: {swung:?}"
            );
        }
    }
}

#[test]
fn a_copy_made_in_the_middle_of_a_swing_goes_on_as_its_original() {
    let mut sim = machine(Arm::Goes(ARM_OUT), LOWER_M, ON_ITS_TYRES_M);
    sim.set_parking_brake(MACHINE, true).unwrap();
    sim.step(300);
    sim.set_actuator_targets(MACHINE, BTreeMap::from([(JOINTS[0], 88.0)]))
        .unwrap();
    sim.step(150);
    let mut copy = sim.clone();
    assert_eq!(copy.state_hash(), sim.state_hash());
    for tick in 0..240 {
        sim.step(1);
        copy.step(1);
        assert_eq!(copy.state_hash(), sim.state_hash(), "tick {tick}");
    }
}
