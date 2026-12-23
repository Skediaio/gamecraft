//! Two fights far apart are two fights: what one group does changes nothing of another that
//! neither sees, hears nor is told of it. The groups stand 800 m apart, each a pair that
//! shoots at each other over a panel its rounds go through (so every round is turned by a
//! draw); the first group is changed, and everything the second one is and does stays the same
//! to the bit, tick by tick.
//!
//! Far couplings that are the game's own meaning are kept out by the scene: a view range the
//! gap is beyond (also for a runner, seen twice as far), shots heard half as far as the gap,
//! no team across it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{EventKind, Sim};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
    MadeOf, Material, Shape, ShapeKind, Terrain, TerrainSource, World,
};

/// How long the fights are followed: 10 s.
const TICKS: usize = 600;
/// How far the two of a group stand apart, metres.
const APART_M: f64 = 60.0;

/// A pair that shoots at each other.
#[derive(Clone, Copy)]
struct Group {
    red: EntityId,
    blue: EntityId,
}

/// A flat kilometre in daylight without wind, with a board a round goes through.
fn range() -> World {
    let mut w = World::new("far-groups", 11);
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    w.materials.insert(
        "board".into(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 60.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 400.0,
            density_kg_m3: None,
            wear: None,
        },
    );
    w
}

/// A soldier of `team` at `at`, looking along `yaw_deg`, who does not go down in the test.
fn soldier(w: &mut World, name: &str, team: &str, at: [f64; 3], yaw_deg: f64) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health {
                max: 100_000.0,
                current: 100_000.0,
                ..Health::default()
            }),
            Component::Launcher(Launcher {
                muzzle_velocity_mps: 800.0,
                mass_kg: 0.0109,
                ballistic_coefficient: 200.0,
                dispersion_mrad: 1.0,
                rate_s: 0.3,
                magazine: 10,
                reload_s: 1.0,
                damage_per_joule: 0.05,
                max_flight_s: 2.0,
                sound_range_m: 400.0,
                diameter_mm: Some(7.8),
                penetrator: 0.5,
                ..Launcher::default()
            }),
            Component::Behaviour(Behaviour {
                mode: BehaviourMode::Guard,
                team: team.into(),
                view_range_m: 150.0,
                engage_range_m: 150.0,
                spot_time_s: 1.0,
                reaction_s: 0.2,
                aim_error_mrad: 3.0,
                ..Behaviour::default()
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A board 1.4 m high: eyes meet over it, a round at the chest goes through it.
fn board(w: &mut World, name: &str, at: [f64; 3]) {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        components: vec![
            Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [6.0, 1.4, 0.05],
                solid: true,
                ..Shape::default()
            }),
            Component::Material(MadeOf {
                material: "board".into(),
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
}

/// A pair about `[x, z]`, facing each other along z, a board before each.
fn group(w: &mut World, name: &str, [x, z]: [f64; 2]) -> Group {
    let far = z - APART_M;
    let red = soldier(w, &format!("{name} red"), "red", [x, 0.0, z], 0.0);
    let blue = soldier(w, &format!("{name} blue"), "blue", [x, 0.0, far], 180.0);
    board(w, &format!("{name} board red"), [x, 0.0, z - 1.5]);
    board(w, &format!("{name} board blue"), [x, 0.0, far + 1.5]);
    Group { red, blue }
}

/// The scene: the first group in the west, the one that is followed in the east.
fn scene() -> (World, Group, Group) {
    let mut w = range();
    let a = group(&mut w, "a", [-400.0, 0.0]);
    let b = group(&mut w, "b", [400.0, 0.0]);
    (w, a, b)
}

/// Everything `group` is and does in one tick, each thing by its name. A round is told by its
/// shooter and its flight, not by its id, which counts the rounds of the whole world.
fn state(sim: &Sim, group: Group) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for id in [group.red, group.blue] {
        let e = sim.world().entity(id).unwrap();
        let mut say = |what: &str, value: String| out.push((format!("{} {what}", e.name), value));
        say("position", format!("{:?}", e.position));
        say("rotation", format!("{:?}", e.rotation_y_deg));
        say("health", format!("{:?}", e.health()));
        say("body", format!("{:?}", sim.body(id)));
        say("input", format!("{:?}", sim.input(id)));
        say("magazine", format!("{:?}", sim.magazine(id)));
        say("state", format!("{:?}", sim.brain(id).unwrap().state));
        say("knowledge", format!("{:?}", sim.ai(id)));
        let rounds: Vec<_> = sim
            .projectiles()
            .iter()
            .filter(|p| p.shooter == id)
            .map(|p| (p.position, p.velocity, p.age_s, p.turns))
            .collect();
        say("rounds", format!("{rounds:?}"));
    }
    out
}

/// One run: the states of the followed group, a tick each, and the ids of its rounds that went
/// through a board.
struct Run {
    states: Vec<Vec<(String, String)>>,
    through: Vec<u64>,
}

fn run(w: World, followed: Group) -> Run {
    let mut sim = Sim::new(w).unwrap();
    let mut states = Vec::with_capacity(TICKS);
    let mut through = Vec::new();
    for _ in 0..TICKS {
        sim.step(1);
        states.push(state(&sim, followed));
        for event in sim.take_events() {
            if let EventKind::Penetrate {
                projectile,
                shooter,
                ..
            } = event.kind
                && (shooter == followed.red || shooter == followed.blue)
            {
                through.push(projectile);
            }
        }
    }
    Run { states, through }
}

/// The followed group is the same in both runs to the bit, though its rounds have other ids;
/// the first tick and thing that differ otherwise.
fn assert_untouched(before: &Run, after: &Run) {
    assert!(
        before.through.len() > 10,
        "its rounds go through the boards: {}",
        before.through.len()
    );
    assert_ne!(
        before.through, after.through,
        "the other group's change moves the numbers of the rounds, or the test proves nothing"
    );
    for (tick, (was, is)) in before.states.iter().zip(&after.states).enumerate() {
        for ((what, was), (_, is)) in was.iter().zip(is) {
            assert_eq!(was, is, "tick {}: {what} differs", tick + 1);
        }
    }
}

#[test]
fn a_step_aside_far_away_changes_nothing_here() {
    let (w, _, b) = scene();
    let before = run(w, b);
    let (mut w, a, b) = scene();
    w.entity_mut(a.blue).unwrap().position[2] -= 1.0;
    assert_untouched(&before, &run(w, b));
}

#[test]
fn a_third_fight_far_away_changes_nothing_here() {
    let (w, _, b) = scene();
    let before = run(w, b);
    let (mut w, _, b) = scene();
    group(&mut w, "c", [0.0, 480.0]);
    assert_untouched(&before, &run(w, b));
}

#[test]
fn one_fewer_far_away_changes_nothing_here() {
    let (w, _, b) = scene();
    let before = run(w, b);
    let (mut w, a, b) = scene();
    w.remove_entity(a.blue).unwrap();
    assert_untouched(&before, &run(w, b));
}
