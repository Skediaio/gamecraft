//! A way towards what moves handed to a behaviour (`gamecraft_sim::steer`): a fighter without
//! one walks straight and asks for it, a handed one is walked corner after corner, a blocked
//! one holds, a way for another goal is asked again, the way goes with the `path`, it is
//! checked and it is in the state hash; and characters that steer give way to one another
//! (`gamecraft_sim::avoid`) while nobody else is ever moved.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, settle};
use gamecraft_sim::{Sim, SimError, Steer};
use gamecraft_world::{
    Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Launcher, ShapeKind,
    WalkStyle,
};

const TOUCH_EPSILON_M: f64 = 0.01;

fn on_the_mesh(team: &str) -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Idle,
        path: WalkStyle::Nav,
        team: team.to_owned(),
        engage_range_m: 2.0,
        reaction_s: 0.0,
        search_s: 0.0,
        ..Behaviour::default()
    }
}

fn add(w: &mut World, name: &str, at: [f64; 3], yaw_deg: f64, behaviour: Behaviour) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        position: at,
        rotation_y_deg: yaw_deg,
        components: vec![
            Component::Character(Character::default()),
            Component::Behaviour(behaviour),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

use gamecraft_world::World;

/// A red fighter 10 m south of a blue one, both facing north (the blue one does not see the
/// red one behind it); the red one asks for the mesh.
fn fight() -> (Sim, EntityId, EntityId) {
    let mut w = flat_world(0.0);
    let red = add(&mut w, "red", [0.0, 0.0, 10.0], 0.0, on_the_mesh("red"));
    let blue = add(&mut w, "blue", [0.0, 0.0, 0.0], 0.0, on_the_mesh("blue"));
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    (sim, red, blue)
}

/// The ground point of a position.
fn xz(p: [f64; 3]) -> [f64; 2] {
    [p[0], p[2]]
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn without_a_way_a_fighter_walks_straight_and_asks_for_one() {
    let (mut sim, red, _) = fight();
    let mut asked = Vec::new();
    for _ in 0..60 {
        sim.step(1);
        asked.extend(sim.wanted());
    }
    assert_eq!(
        asked,
        (0..60).map(|_| (red, [0.0, 0.0, 0.0])).collect::<Vec<_>>(),
        "it asks every tick, for where its enemy is"
    );
    let p = pos(&sim, red);
    assert!((4.5..5.5).contains(&p[2]), "straight at it: {p:?}");
    assert_eq!(p[0], 0.0);
    assert!(sim.steers().next().is_none());
    assert_eq!(sim.steer(red), None);
}

#[test]
fn a_handed_way_is_walked_corner_after_corner_and_is_in_the_hash() {
    let (mut plain, _, _) = fight();
    let (mut sim, red, blue) = fight();
    let goal = pos(&sim, blue);
    sim.set_steer(
        red,
        Steer::new(
            goal,
            vec![[0.0, 10.0], [3.0, 7.0], [3.0, 1.0], [0.0, 0.0]],
            None,
        ),
    )
    .unwrap();
    assert_ne!(sim.state_hash(), plain.state_hash(), "the way is hashed");
    let mut went_round = false;
    for _ in 0..300 {
        sim.step(1);
        plain.step(1);
        went_round |= pos(&sim, red)[0] > 2.5;
    }
    assert!(went_round, "it walked the corners: {:?}", pos(&sim, red));
    assert!(
        horizontal(pos(&sim, red), goal) <= 2.2,
        "{:?}",
        pos(&sim, red)
    );
    assert_ne!(sim.state_hash(), plain.state_hash());
    // The plain one went straight.
    assert_eq!(pos(&plain, red)[0], 0.0);
}

#[test]
fn a_blocked_way_holds_the_character_where_it_is() {
    let (mut sim, red, blue) = fight();
    let goal = pos(&sim, blue);
    sim.set_steer(red, Steer::new(goal, Vec::new(), Some("no way".to_owned())))
        .unwrap();
    let holds = pos(&sim, red);
    for _ in 0..120 {
        sim.step(1);
        assert_eq!(pos(&sim, red), holds, "it holds");
        assert_eq!(
            sim.wanted().count(),
            0,
            "the goal did not move: not asked again"
        );
    }
    assert_eq!(sim.steer(red).unwrap().blocked(), Some("no way"));
    // A way at last: walked.
    sim.set_steer(red, Steer::new(goal, vec![[0.0, 10.0], [0.0, 0.0]], None))
        .unwrap();
    assert_eq!(sim.steer(red).unwrap().blocked(), None);
    for _ in 0..120 {
        sim.step(1);
    }
    assert!(
        horizontal(pos(&sim, red), goal) <= 2.2,
        "{:?}",
        pos(&sim, red)
    );
}

#[test]
fn a_way_for_another_goal_is_asked_again_and_walked_as_far_as_it_leads() {
    let (mut sim, red, blue) = fight();
    let goal = pos(&sim, blue);
    sim.set_steer(
        red,
        Steer::new(goal, vec![[0.0, 10.0], [4.0, 8.0], [4.0, 0.0]], None),
    )
    .unwrap();
    sim.step(1);
    assert_eq!(sim.wanted().count(), 0, "for this goal: not asked");
    // The enemy goes 10 m east: another place than the way leads to.
    let mut next = sim.world().clone();
    next.entity_mut(blue).unwrap().position = [10.0, 0.0, 0.0];
    sim.replace_world(next).unwrap();
    sim.step(1);
    assert_eq!(
        sim.wanted().collect::<Vec<_>>(),
        vec![(red, [10.0, 0.0, 0.0])]
    );
    let p = pos(&sim, red);
    assert!(
        p[0] > 0.0 && p[0] < 4.5,
        "it still walks the old way: {p:?}"
    );
    // The new way comes: asked no more.
    sim.set_steer(
        red,
        Steer::new([10.0, 0.0, 0.0], vec![[p[0], p[2]], [10.0, 0.0]], None),
    )
    .unwrap();
    sim.step(1);
    assert_eq!(sim.wanted().count(), 0);
}

#[test]
fn a_way_pushed_off_is_asked_again_from_where_the_character_stands() {
    let (mut sim, red, blue) = fight();
    let goal = pos(&sim, blue);
    sim.set_steer(red, Steer::new(goal, vec![[0.0, 10.0], [0.0, 0.0]], None))
        .unwrap();
    sim.step(1);
    assert_eq!(sim.wanted().count(), 0);
    let mut aside = sim.world().clone();
    aside.entity_mut(red).unwrap().position = [3.0, 0.0, 9.0];
    sim.replace_world(aside).unwrap();
    sim.step(1);
    assert_eq!(
        sim.wanted().collect::<Vec<_>>(),
        vec![(red, goal)],
        "off its way: a new one from where it stands"
    );
}

#[test]
fn a_way_goes_with_the_path_and_the_character() {
    let (mut sim, red, blue) = fight();
    let goal = pos(&sim, blue);
    sim.set_steer(red, Steer::new(goal, vec![xz(goal)], None))
        .unwrap();
    let mut next = sim.world().clone();
    next.entity_mut(red)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            path: WalkStyle::Straight,
            ..on_the_mesh("red")
        }));
    sim.replace_world(next).unwrap();
    assert_eq!(sim.steer(red), None, "straight: no way to walk");
    assert_eq!(
        sim.set_steer(red, Steer::new(goal, vec![xz(goal)], None)),
        Err(SimError::NotSteering(red))
    );
    // Back on the mesh, handed one again; the character gone, the way gone.
    let mut next = sim.world().clone();
    next.entity_mut(red)
        .unwrap()
        .set_component(Component::Behaviour(Behaviour {
            path: WalkStyle::Nav,
            ..on_the_mesh("red")
        }));
    sim.replace_world(next).unwrap();
    sim.set_steer(red, Steer::new(goal, vec![xz(goal)], None))
        .unwrap();
    assert!(sim.steer(red).is_some());
    let (mut sim2, red2, blue2) = fight();
    let goal2 = pos(&sim2, blue2);
    sim2.set_steer(red2, Steer::new(goal2, vec![xz(goal2)], None))
        .unwrap();
    let mut gone = sim2.world().clone();
    gone.remove_entity(red2).unwrap();
    sim2.replace_world_whole(gone).unwrap();
    assert_eq!(sim2.steer(red2), None, "gone with the character");
}

#[test]
fn set_steer_checks_what_it_is_given() {
    let (mut sim, red, blue) = fight();
    let goal = pos(&sim, blue);
    let way = || Steer::new(goal, vec![xz(goal)], None);
    assert_eq!(
        sim.set_steer(EntityId(99), way()),
        Err(SimError::NoEntity(EntityId(99)))
    );
    let mut plain = flat_world(0.0);
    let gun = plain
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Launcher(Launcher::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim3 = Sim::new(plain).unwrap();
    assert_eq!(
        sim3.set_steer(gun, way()),
        Err(SimError::NotACharacter(gun))
    );
    let mut straight = on_the_mesh("red");
    straight.path = WalkStyle::Straight;
    let mut next = sim.world().clone();
    next.entity_mut(red)
        .unwrap()
        .set_component(Component::Behaviour(straight));
    sim.replace_world(next).unwrap();
    assert_eq!(sim.set_steer(red, way()), Err(SimError::NotSteering(red)));
    let mut back = on_the_mesh("red");
    back.path = WalkStyle::Nav;
    let mut next = sim.world().clone();
    next.entity_mut(red)
        .unwrap()
        .set_component(Component::Behaviour(back));
    sim.replace_world(next).unwrap();
    let too_long = "x".repeat(501);
    let cases = [
        Steer::new(goal, vec![xz(goal)], Some("blocked and corners".to_owned())),
        Steer::new(goal, Vec::new(), Some(too_long)),
        Steer::new(goal, vec![[f64::NAN, 0.0]], None),
        Steer::new([f64::INFINITY, 0.0, 0.0], vec![xz(goal)], None),
        Steer::new(goal, vec![[0.0, 0.0]; 4097], None),
    ];
    for bad in cases {
        let e = sim.set_steer(red, bad).unwrap_err();
        assert!(matches!(e, SimError::BadSteer(_)), "{e}");
        assert!(e.to_string().starts_with("bad steer: "), "{e}");
        assert_eq!(sim.steer(red), None, "nothing changed");
    }
    sim.set_steer(red, Steer::new(goal, vec![[0.0, 0.0]; 4096], None))
        .unwrap();
    assert_eq!(sim.steer(red).unwrap().corners.len(), 4096);
}

// ---------------------------------------------------------------------------------------------
// Giving way

/// A launcher on a post in a corner.
fn add_gun(w: &mut World) -> EntityId {
    w.add_entity(EntityDraft {
        name: "gun".into(),
        position: [120.0, 0.0, -120.0],
        components: vec![Component::Launcher(Launcher::default())],
        ..EntityDraft::default()
    })
    .unwrap()
}

fn home_seeker() -> Behaviour {
    Behaviour {
        mode: BehaviourMode::Idle,
        path: WalkStyle::Nav,
        search_s: 0.0,
        ..Behaviour::default()
    }
}

/// A corridor 3 m wide along x from -15 to 15, with West and East (walking the mesh) whose
/// homes are its two ends, a third character with no behaviour standing at `middle` (it
/// hears nothing and never moves), and a gun: West and East are sent home by its shot.
fn corridor(middle: [f64; 3]) -> (Sim, EntityId, EntityId, EntityId, EntityId) {
    let mut w = flat_world(0.0);
    add_shape(
        &mut w,
        ShapeKind::Box,
        [30.0, 3.0, 1.0],
        [0.0, 0.0, -2.0],
        0.0,
        true,
    );
    add_shape(
        &mut w,
        ShapeKind::Box,
        [30.0, 3.0, 1.0],
        [0.0, 0.0, 2.0],
        0.0,
        true,
    );
    let west = add(&mut w, "west", [-10.0, 0.0, -0.1], 0.0, home_seeker());
    let east = add(&mut w, "east", [10.0, 0.0, 0.1], 0.0, home_seeker());
    let mid = add_character(&mut w, middle);
    let gun = add_gun(&mut w);
    let mut sim = Sim::new(w).unwrap();
    settle(&mut sim);
    // Sent to the far ends of the corridor by hand (their posts stay where they stood).
    let mut next = sim.world().clone();
    next.entity_mut(west).unwrap().position = [9.0, 0.0, -0.1];
    next.entity_mut(east).unwrap().position = [-9.0, 0.0, 0.1];
    sim.replace_world(next).unwrap();
    (sim, west, east, mid, gun)
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (a[0] - b[0], a[2] - b[2]);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn two_that_walk_home_through_a_corridor_pass_without_overlapping() {
    let (mut sim, west, east, _, gun) = corridor([0.0, 0.0, 60.0]);
    sim.fire(gun, None, None).unwrap();
    let mut passed = false;
    let mut home_at = 0;
    for ticks in 1..=30 * 60 {
        sim.step(1);
        let (w, e) = (pos(&sim, west), pos(&sim, east));
        assert!(
            apart(w, e) >= 0.6 - TOUCH_EPSILON_M,
            "their discs overlap at tick {ticks}: {w:?} {e:?}"
        );
        passed |= w[0] < e[0];
        if horizontal(w, [-10.0, 0.0, -0.1]) <= 1.0 && horizontal(e, [10.0, 0.0, 0.1]) <= 1.0 {
            home_at = ticks;
            break;
        }
    }
    assert!(passed, "they never passed each other");
    assert!(home_at > 0 && home_at <= 20 * 60, "home at tick {home_at}");
}

#[test]
fn one_that_still_stands_is_walked_round_and_never_moved() {
    // A character that does not steer, standing in the middle of the corridor.
    let (mut sim, west, east, mid, gun) = corridor([0.0, 0.0, 0.0]);
    let stood = pos(&sim, mid);
    sim.fire(gun, None, None).unwrap();
    let mut home_at = 0;
    for ticks in 1..=30 * 60 {
        sim.step(1);
        let (w, e, m) = (pos(&sim, west), pos(&sim, east), pos(&sim, mid));
        assert_eq!(m, stood, "one that does not steer is never moved");
        assert!(
            apart(w, e) >= 0.6 - TOUCH_EPSILON_M
                && apart(w, m) >= 0.6 - TOUCH_EPSILON_M
                && apart(e, m) >= 0.6 - TOUCH_EPSILON_M,
            "discs overlap at tick {ticks}: {w:?} {e:?} {m:?}"
        );
        if horizontal(w, [-10.0, 0.0, -0.1]) <= 1.0 && horizontal(e, [10.0, 0.0, 0.1]) <= 1.0 {
            home_at = ticks;
            break;
        }
    }
    assert!(home_at > 0 && home_at <= 25 * 60, "home at tick {home_at}");
}

#[test]
fn a_blocked_one_has_the_right_of_way_over_one_with_a_higher_id() {
    // West (the lower id) holds: its way has no corner. East goes home round it.
    let (mut sim, west, east, _, gun) = corridor([0.0, 0.0, 60.0]);
    let goal = pos(&sim, west);
    sim.set_steer(
        west,
        Steer::new(goal, Vec::new(), Some("no way".to_owned())),
    )
    .unwrap();
    sim.fire(gun, None, None).unwrap();
    // West is asked a way home and holds where it is (none comes); East passes it.
    let mut home_at = 0;
    for ticks in 1..=30 * 60 {
        sim.step(1);
        let (w, e) = (pos(&sim, west), pos(&sim, east));
        assert!(
            apart(w, e) >= 0.6 - TOUCH_EPSILON_M,
            "their discs overlap at tick {ticks}: {w:?} {e:?}"
        );
        assert_eq!(w, [9.0, 0.0, -0.1], "West holds where it was sent: {w:?}");
        if horizontal(e, [10.0, 0.0, 0.1]) <= 1.0 {
            home_at = ticks;
            break;
        }
    }
    assert!(home_at > 0 && home_at <= 20 * 60, "home at tick {home_at}");
}
