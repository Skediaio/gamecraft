//! Doors that open while the simulation runs (`gamecraft_sim::doors`,
//! `docs/design/navigation.md`, *Doors*): a closed door blocks a walker and a ray as its
//! solid box does, an open one does not; the panel swings over `open_s` seconds and its
//! entity's pose follows; a closing door stops at a character and goes on when the way is
//! free; a locked door is refused without the key and opened with it; `interact` toggles a
//! door and says which; a behaviour opens the door on its route and walks through; a
//! take-over keeps the swing, the same after a listed change as after a whole one; the
//! state hash follows the swing and nothing else; and the document's pose is the closed one.
//!
//! Doors that close (`docs/design/navigation.md`, *Closing by itself*, *Closing behind*, *A
//! key holder*): a door with `close_after_s` closes by itself `close_after_s` after it stood
//! open, to the tick, by the same swing, and waits for a character in its sweep; a behaviour
//! with `close_behind` closes the door it opened on its way once it is through and clear, and
//! never before it passed; a door left open stays open; a key holder at a locked door unlocks
//! it and opens it (`door_unlocked`, `door_opened`), by `interact` as on its way; and the
//! countdown and who will close are in the state hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, flat_world, pos, settle, walk};
use gamecraft_sim::physics::{Groups, Pose, Probe};
use gamecraft_sim::walk::Stretch;
use gamecraft_sim::{EventKind, Input, LinkStart, Sim, ray};
use gamecraft_world::{
    Behaviour, BehaviourMode, Component, Container, Door, EntityDraft, EntityId, Item, Shape,
    ShapeKind, Slot, WalkStyle,
};

/// A door standing across x at the origin (its panel along x, 0.9 m wide, 2 m high, 4 cm
/// thick), facing -z: its front is -z, its back +z. With a wall on each side of it, a
/// doorway 0.9 m wide in a wall along x.
fn doorway(world: &mut gamecraft_world::World, door: Door) -> EntityId {
    let id = world
        .add_entity(EntityDraft {
            name: "Door".into(),
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.9, 2.0, 0.04],
                    ..Shape::default()
                }),
                Component::Door(door),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    for x in [-3.45, 3.45] {
        world
            .add_entity(EntityDraft {
                name: "Wall".into(),
                position: [x, 0.0, 0.0],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [6.0, 3.0, 0.3],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    id
}

/// The entity the ray from `from` to `to` meets first over the running world, through the
/// simulation's index.
fn hit(sim: &Sim, from: [f64; 3], to: [f64; 3]) -> Option<EntityId> {
    let dir = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let length = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    let unit = [dir[0] / length, dir[1] / length, dir[2] / length];
    ray::cast_in(
        sim.world(),
        sim.heights(),
        Some(sim.index()),
        from,
        unit,
        length,
        |_| false,
    )
    .and_then(|found| found.entity)
}

fn door_pose(sim: &Sim, door: EntityId) -> ([f64; 3], f64) {
    let e = sim.world().entity(door).unwrap();
    (e.position, e.rotation_y_deg)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// The door event of `kind` in `events`, as `(who, target)`.
fn door_event(events: &[gamecraft_sim::Event], kind: &str) -> Option<(Option<EntityId>, EntityId)> {
    events.iter().find_map(|e| match &e.kind {
        EventKind::DoorOpened { who, target } if kind == "door_opened" => Some((*who, *target)),
        EventKind::DoorClosed { who, target } if kind == "door_closed" => Some((*who, *target)),
        EventKind::DoorLockedRefused { who, target } if kind == "door_locked_refused" => {
            Some((*who, *target))
        }
        EventKind::DoorUnlocked { who, target } if kind == "door_unlocked" => Some((*who, *target)),
        _ => None,
    })
}

/// The tick of the event of `kind` in `events`, if any.
fn event_tick(events: &[gamecraft_sim::Event], kind: &str) -> Option<u64> {
    events
        .iter()
        .find_map(|e| (e.kind.name() == kind).then_some(e.tick))
}

fn rest(at: [f64; 3]) -> Pose {
    Pose {
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

fn groups() -> Groups {
    Groups { on: 1, with: 1 }
}

/// Whether a probe at `at` meets the door in the physics.
fn meets(sim: &Sim, door: EntityId, at: [f64; 3]) -> bool {
    let probe = Probe::Ball { radius: 0.05 };
    let (met, _) = sim.overlap(&probe, rest(at), groups()).unwrap();
    met.iter().any(|(id, _)| *id == door)
}

#[test]
fn a_closed_door_blocks_a_walker_and_a_ray_and_an_open_one_does_not() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let hero = add_character(&mut world, [0.0, 0.0, 1.5]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // The ray through the doorway, at the height of a chest, meets the door.
    assert_eq!(hit(&sim, [0.0, 1.2, 3.0], [0.0, 1.2, -3.0]), Some(door));
    assert!(meets(&sim, door, [0.0, 1.0, 0.0]));
    // The walker stops at the panel: its disc touches the panel's back face.
    sim.set_input(hero, walk(0.0)).unwrap();
    sim.step(120);
    let z = pos(&sim, hero)[2];
    assert!(near(z, 0.32), "{z}");
    assert_eq!(sim.door(door).unwrap().angle_deg, 0.0);
    // The door is asked by the character at it: it swings over a second.
    sim.door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    assert!(sim.world().entity(door).unwrap().door().unwrap().open);
    assert_eq!(door_pose(&sim, door), ([0.0, 0.0, 0.0], 0.0));
    sim.step(30);
    let state = sim.door(door).unwrap();
    assert!(state.on_the_way && state.open && !state.locked);
    assert!(
        state.angle_deg > 40.0 && state.angle_deg < 50.0,
        "{state:?}"
    );
    assert_eq!(state.asked_by, Some(hero));
    // Half way the panel is turned 45 degrees: off the closed panel's place.
    assert!(!meets(&sim, door, [0.0, 1.0, 0.0]));
    sim.step(30);
    let events = sim.take_events();
    assert_eq!(door_event(&events, "door_opened"), Some((Some(hero), door)));
    // Raised in the tick the panel arrived: a second of swing after the ask.
    let arrived = sim.tick();
    assert_eq!(events.last().unwrap().tick, arrived);
    assert_eq!(arrived, 1 + 120 + 60);
    let state = sim.door(door).unwrap();
    assert!(!state.on_the_way && near(state.angle_deg, 90.0));
    assert_eq!(state.asked_by, None);
    // The entity stands where the open panel is: turned 90 degrees, its centre round the
    // hinge.
    let (open, open_yaw) = door_pose(&sim, door);
    assert!(near(open[0], -0.45) && near(open[2], -0.45), "{open:?}");
    assert!(near(open_yaw, 90.0));
    // The ray through the doorway is clear, and the walker goes through.
    assert_ne!(hit(&sim, [0.0, 1.2, 3.0], [0.0, 1.2, -3.0]), Some(door));
    // The fixed collider followed the panel: where the open panel stands, it meets the door.
    assert!(meets(&sim, door, [-0.45, 1.0, -0.45]));
    sim.step(120);
    assert!(pos(&sim, hero)[2] < -1.0, "{:?}", pos(&sim, hero));
}

#[test]
fn a_closing_door_stops_at_a_character_and_goes_on_when_the_way_is_free() {
    let mut world = flat_world(0.0);
    let door = doorway(
        &mut world,
        Door {
            open: true,
            ..Door::new()
        },
    );
    let hero = add_character(&mut world, [0.0, 0.0, -3.0]);
    let other = add_character(&mut world, [2.5, 0.0, -2.5]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // Open from the start: the panel stands open.
    assert!(near(sim.door(door).unwrap().angle_deg, 90.0));
    // `other` walks into the doorway and stands there.
    sim.set_input(other, walk(135.0)).unwrap();
    for _ in 0..200 {
        sim.step(1);
        if pos(&sim, other)[0] < 0.1 {
            break;
        }
    }
    let p = pos(&sim, other);
    assert!(
        p[0] > -0.3 && p[0] < 0.3 && p[2] < 0.0 && p[2] > -0.7,
        "{p:?}"
    );
    sim.set_input(other, Input::default()).unwrap();
    sim.step(5);
    // The door would close on `other`: said before anything moves.
    assert_eq!(sim.door_blocked_by(door), Some(other));
    // The hero, too far to reach the door from behind, is refused.
    assert!(
        sim.door_move(hero, door, gamecraft_world::DoorWant::Close)
            .unwrap_err()
            .to_string()
            .contains("reach")
    );
    // The hero walks round to the door and tries again: within reach, the door starts
    // closing and stops at the character in the doorway.
    sim.set_input(hero, walk(180.0)).unwrap();
    for _ in 0..120 {
        sim.step(1);
        if pos(&sim, hero)[2] > -1.5 {
            break;
        }
    }
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    assert!(pos(&sim, hero)[2] > -1.5, "{:?}", pos(&sim, hero));
    sim.door_move(hero, door, gamecraft_world::DoorWant::Close)
        .unwrap();
    for _ in 0..60 {
        sim.step(1);
        if sim.door(door).unwrap().held_by == Some(other) {
            break;
        }
    }
    let state = sim.door(door).unwrap();
    assert_eq!(state.held_by, Some(other), "{state:?}");
    assert!(state.on_the_way && state.angle_deg > 0.0, "{state:?}");
    let held_at = state.angle_deg;
    assert!(held_at < 80.0, "it stopped soon: {held_at}");
    sim.step(30);
    assert_eq!(sim.door(door).unwrap().angle_deg, held_at, "it waits");
    assert!(
        sim.take_events()
            .iter()
            .all(|e| !matches!(e.kind, EventKind::DoorClosed { .. }))
    );
    // The way free: it closes, and the event says who closed it.
    sim.set_input(other, walk(45.0)).unwrap();
    let mut closed = None;
    for _ in 0..240 {
        sim.step(1);
        if closed.is_none() {
            closed = door_event(&sim.take_events(), "door_closed");
        }
    }
    assert_eq!(closed, Some((Some(hero), door)));
    assert!(near(sim.door(door).unwrap().angle_deg, 0.0));
    assert_eq!(sim.door(door).unwrap().held_by, None);
    let (pose, yaw) = door_pose(&sim, door);
    assert_eq!(pose, [0.0; 3]);
    assert!(near(yaw, 0.0) || near(yaw, 360.0));
}

#[test]
fn a_door_that_swings_the_other_way_never_closes_on_a_character_either() {
    // A door that swings into its front on its right hinge (a negative swing): closing, its
    // panel stops at a character in its sweep as any door does, and is not held while it
    // opens.
    let mut world = flat_world(0.0);
    let door = doorway(
        &mut world,
        Door {
            open: true,
            swing_deg: -90.0,
            hinge: gamecraft_world::Hinge::Right,
            ..Door::new()
        },
    );
    let hero = add_character(&mut world, [0.0, 0.0, -3.0]);
    // Standing where the panel sweeps when it closes.
    let other = add_character(&mut world, [0.25, 0.0, -0.4]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(near(sim.door(door).unwrap().angle_deg, -90.0));
    assert_eq!(sim.door_blocked_by(door), Some(other));
    // The hero comes within reach and asks it closed: it stops at `other`.
    sim.set_input(hero, walk(180.0)).unwrap();
    for _ in 0..120 {
        sim.step(1);
        if pos(&sim, hero)[2] > -1.5 {
            break;
        }
    }
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    sim.door_move(hero, door, gamecraft_world::DoorWant::Close)
        .unwrap();
    for _ in 0..60 {
        sim.step(1);
        if sim.door(door).unwrap().held_by == Some(other) {
            break;
        }
    }
    let state = sim.door(door).unwrap();
    assert_eq!(state.held_by, Some(other), "{state:?}");
    assert!(state.on_the_way && state.angle_deg < 0.0, "{state:?}");
    let held_at = state.angle_deg;
    sim.step(30);
    assert_eq!(sim.door(door).unwrap().angle_deg, held_at, "it waits");
    assert!(
        sim.take_events()
            .iter()
            .all(|e| !matches!(e.kind, EventKind::DoorClosed { .. }))
    );
    // The way free: it closes, and the event says who closed it.
    sim.set_input(other, walk(0.0)).unwrap();
    let mut closed = None;
    for _ in 0..240 {
        sim.step(1);
        if closed.is_none() {
            closed = door_event(&sim.take_events(), "door_closed");
        }
    }
    assert_eq!(closed, Some((Some(hero), door)));
    assert!(near(sim.door(door).unwrap().angle_deg, 0.0));
}

#[test]
fn a_locked_door_is_refused_without_the_key_and_opened_with_it() {
    let mut world = flat_world(0.0);
    let key = world
        .add_entity(EntityDraft {
            name: "Key".into(),
            components: vec![Component::Item(Item::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let door = doorway(
        &mut world,
        Door {
            locked: true,
            key: Some(key),
            ..Door::new()
        },
    );
    let hero = world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [0.0, 0.0, 1.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Container(Container {
                    slots: vec![Slot::named("pocket")],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.stow(key, hero, "pocket").unwrap();
    // The key in the pocket: the door opens for the hero.
    let mut sim = Sim::new(world.clone()).unwrap();
    settle(&mut sim);
    sim.door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    assert!(door_event(&sim.take_events(), "door_locked_refused").is_none());
    // Without the key: refused, and the event says who tried what.
    assert!(world.unstow(key));
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let refused = sim.door_move(hero, door, gamecraft_world::DoorWant::Open);
    assert!(refused.unwrap_err().to_string().contains("locked"));
    assert_eq!(
        door_event(&sim.take_events(), "door_locked_refused"),
        Some((Some(hero), door))
    );
    sim.step(10);
    assert_eq!(sim.door(door).unwrap().angle_deg, 0.0);
    assert!(!sim.world().entity(door).unwrap().door().unwrap().open);
}

#[test]
fn interact_toggles_a_door_and_the_prompt_says_which() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let hero = add_character(&mut world, [0.0, 0.0, 1.2]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // Facing the door (north, -z): the prompt says what the press does.
    assert_eq!(sim.reached_interactable(hero), Some(door));
    assert_eq!(sim.reached_prompt(hero), Some("Open door"));
    let press = || Input {
        interact: true,
        ..Input::default()
    };
    sim.set_input(hero, press()).unwrap();
    sim.step(1);
    assert!(sim.world().entity(door).unwrap().door().unwrap().open);
    sim.step(60);
    assert!(door_event(&sim.take_events(), "door_opened").is_some());
    assert_eq!(sim.reached_prompt(hero), Some("Close door"));
    // Let go and press again once it is open: it closes.
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    sim.set_input(hero, press()).unwrap();
    sim.step(61);
    assert!(!sim.world().entity(door).unwrap().door().unwrap().open);
    assert!(door_event(&sim.take_events(), "door_closed").is_some());
    // A locked door: the prompt says so, and the press is refused with the event.
    let mut world = sim.into_world();
    world.entity_mut(door).unwrap().door_mut().unwrap().locked = true;
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.reached_prompt(hero), Some("Locked"));
    sim.set_input(hero, press()).unwrap();
    sim.step(1);
    assert!(!sim.world().entity(door).unwrap().door().unwrap().open);
    assert_eq!(
        door_event(&sim.take_events(), "door_locked_refused"),
        Some((Some(hero), door))
    );
}

/// A patrol at `[0, 0, 1.5]` whose route leads through the door to `[0, -2]`.
fn through_the_door(world: &mut gamecraft_world::World, door: EntityId) -> (Sim, EntityId) {
    let hero = world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [0.0, 0.0, 1.5],
            components: vec![
                Component::Character(Default::default()),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Patrol,
                    route: vec![[0.0, -2.0]],
                    path: WalkStyle::Nav,
                    ..Behaviour::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world.clone()).unwrap();
    settle(&mut sim);
    sim.set_walk(
        hero,
        vec![Stretch::linked(
            0,
            vec![[0.0, 1.0], [0.0, -1.0], [0.0, -2.0]],
            // The way through the door starts at the corner before it and lands at the one
            // behind it.
            vec![
                Some(LinkStart {
                    kind: gamecraft_world::LinkKind::Door,
                    landing: [0.0, 0.0, -1.0],
                    entity: Some(door),
                }),
                None,
                None,
            ],
        )],
    )
    .unwrap();
    (sim, hero)
}

#[test]
fn a_behaviour_opens_the_door_on_its_route_and_walks_through() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let (mut sim, hero) = through_the_door(&mut world, door);
    let mut opened_at = None;
    let mut hashes = Vec::new();
    for tick in 0..300 {
        sim.step(1);
        hashes.push(sim.state_hash());
        if opened_at.is_none()
            && door_event(&sim.take_events(), "door_opened") == Some((Some(hero), door))
        {
            opened_at = Some(tick);
        }
        if pos(&sim, hero)[2] < -1.2 {
            break;
        }
    }
    // The door opened for the hero, and it went through: a moment to reach the door, a
    // second for the swing, a moment to walk on.
    let at = opened_at.expect("the door opened");
    assert!((55..150).contains(&at), "{at}");
    assert!(pos(&sim, hero)[2] < -1.2, "{:?}", pos(&sim, hero));
    // The same route again: the same hashes.
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let (mut again, _) = through_the_door(&mut world, door);
    let mut again_hashes = Vec::new();
    for _ in 0..hashes.len() {
        again.step(1);
        again_hashes.push(again.state_hash());
    }
    assert_eq!(hashes, again_hashes);
}

#[test]
fn a_take_over_keeps_the_swing_and_a_listed_one_is_a_whole_one() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let hero = add_character(&mut world, [0.0, 0.0, 1.0]);
    // A dynamic body, so that the order of the colliders in the library matters.
    world
        .add_entity(EntityDraft {
            name: "Ball".into(),
            position: [5.0, 3.0, 5.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [0.3, 0.3, 0.3],
                    ..Shape::default()
                }),
                Component::Body(Default::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world.clone()).unwrap();
    settle(&mut sim);
    sim.door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    sim.step(20);
    let angle = sim.door(door).unwrap().angle_deg;
    assert!(angle > 0.0 && angle < 90.0);
    // The running world handed back: the swing goes on from where it was.
    sim.replace_world(sim.world().clone()).unwrap();
    assert_eq!(sim.door(door).unwrap().angle_deg, angle);
    // A change that locks the door meanwhile: the panel goes on opening (a lock keeps a
    // door from being opened, it does not close it), and the lock is taken over.
    let mut changed = sim.world().clone();
    changed.entity_mut(door).unwrap().door_mut().unwrap().locked = true;
    sim.replace_world(changed).unwrap();
    assert_eq!(sim.door(door).unwrap().angle_deg, angle);
    assert!(sim.door(door).unwrap().locked);
    sim.step(50);
    assert!(near(sim.door(door).unwrap().angle_deg, 90.0));
    // A door the change moved: it stands open at its new place, round its hinge there.
    let mut moved = sim.world().clone();
    let entity = moved.entity_mut(door).unwrap();
    entity.position = [4.0, 0.0, 4.0];
    entity.rotation_y_deg = 30.0;
    sim.replace_world(moved).unwrap();
    assert!(near(sim.door(door).unwrap().angle_deg, 90.0));
    let (pose, yaw) = door_pose(&sim, door);
    assert!(
        !near(pose[0], 4.0),
        "the open panel is round the hinge: {pose:?}"
    );
    assert!(near(yaw, 120.0), "{yaw}");
    // The whole take-over of a change gives the state of the listed one, to the bit.
    let mut listed = Sim::new(world.clone()).unwrap();
    let mut whole = Sim::new(world).unwrap();
    settle(&mut listed);
    settle(&mut whole);
    listed
        .door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    whole
        .door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    listed.step(70);
    whole.step(70);
    let mut changed = whole.world().clone();
    changed.entity_mut(door).unwrap().door_mut().unwrap().locked = true;
    whole.replace_world_whole(changed).unwrap();
    let mut changed = listed.world().clone();
    changed.entity_mut(door).unwrap().door_mut().unwrap().locked = true;
    listed.replace_world(changed).unwrap();
    assert_eq!(listed.state_hash(), whole.state_hash());
}

#[test]
fn the_hash_follows_the_swing_and_the_document_pose_is_the_closed_one() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let hero = add_character(&mut world, [0.0, 0.0, 1.0]);
    let mut a = Sim::new(world.clone()).unwrap();
    let mut b = Sim::new(world).unwrap();
    settle(&mut a);
    settle(&mut b);
    assert_eq!(a.state_hash(), b.state_hash());
    let before = b.state_hash();
    a.door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    // The ask alone is in the hash: who asked and where the panel is on its way to.
    assert_ne!(a.state_hash(), before);
    a.step(1);
    assert_ne!(a.state_hash(), b.state_hash());
    // Every tick of the swing moves the hash; a world that only stands does not move.
    let mut last = a.state_hash();
    for _ in 0..60 {
        a.step(1);
        assert_ne!(a.state_hash(), last);
        last = a.state_hash();
    }
    // The panel arrived: from here the hash moves with the tick alone, as a world without
    // a swing does (two that stand in lockstep keep equal hashes).
    let mut twin = Sim::new(b.world().clone()).unwrap();
    twin.step(11);
    b.step(10);
    assert_eq!(b.state_hash(), twin.state_hash());
    // A world with a door hashes as one without the component does not (the swing is kept
    // apart, and the panel is a solid either way).
    let mut bare = flat_world(0.0);
    let door = doorway(&mut bare, Door::new());
    let mut with = Sim::new(bare.clone()).unwrap();
    settle(&mut with);
    bare.entity_mut(door).unwrap().remove_component("door");
    let mut without = Sim::new(bare).unwrap();
    settle(&mut without);
    assert_ne!(with.state_hash(), without.state_hash());
    // The document's pose is the closed one: the panel is put to rest for it.
    assert!(near(a.door(door).unwrap().angle_deg, 90.0));
    a.put_doors_to_rest();
    let (pose, yaw) = door_pose(&a, door);
    assert_eq!(pose, [0.0; 3]);
    assert!(near(yaw, 0.0) || near(yaw, 360.0));
    assert!(a.world().entity(door).unwrap().door().unwrap().open);
}

#[test]
fn a_door_out_of_reach_or_a_door_that_is_none_is_refused() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let hero = add_character(&mut world, [0.0, 0.0, 5.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    let err = sim
        .door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap_err()
        .to_string();
    assert!(err.contains("reach"), "{err}");
    let err = sim
        .door_move(hero, EntityId(99), gamecraft_world::DoorWant::Open)
        .unwrap_err()
        .to_string();
    assert!(err.contains("door"), "{err}");
    assert_eq!(sim.door(EntityId(99)), None);
    assert_eq!(sim.doors().collect::<Vec<_>>(), vec![door]);
    // The game master reaches as far as need be: the component's `open` set by a command is
    // followed at the take-over, with nobody named for the event.
    let mut changed = sim.world().clone();
    changed.entity_mut(door).unwrap().door_mut().unwrap().open = true;
    sim.replace_world(changed).unwrap();
    sim.step(1);
    assert!(sim.door(door).unwrap().angle_deg > 0.0);
    assert_eq!(sim.door(door).unwrap().asked_by, None);
    sim.step(60);
    assert_eq!(
        door_event(&sim.take_events(), "door_opened"),
        Some((None, door))
    );
}

/// A door that stands open from the start (`open` true) with `close_after_s`: the timer is
/// armed when the simulation takes the world over, from tick 0.
fn self_closing(open: bool, close_after_s: f64) -> Door {
    Door {
        open,
        close_after_s: Some(close_after_s),
        ..Door::new()
    }
}

#[test]
fn a_door_with_close_after_s_closes_by_itself_to_the_tick() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, self_closing(false, 2.0));
    let hero = add_character(&mut world, [0.0, 0.0, 1.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // Closed: the door says after how long it closes, and counts nothing down.
    let state = sim.door(door).unwrap();
    assert_eq!(state.close_after_s, Some(2.0));
    assert_eq!(state.closes_in_s, None);
    assert_eq!(state.closes_by, None);
    assert!(
        !sim.take_events()
            .iter()
            .any(|e| e.kind.name() == "door_closed")
    );
    // Asked open at tick 1 (a character at it, not on its way: nothing waits for it): the
    // panel arrives at tick 61.
    sim.door_move(hero, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    sim.step(60);
    let events = sim.take_events();
    assert_eq!(event_tick(&events, "door_opened"), Some(61));
    let state = sim.door(door).unwrap();
    assert!(near(state.angle_deg, 90.0) && !state.on_the_way);
    // Open: the countdown runs from the arrival, two seconds to the tick.
    assert_eq!(state.closes_in_s, Some(2.0));
    assert_eq!(state.closes_by, None);
    assert_eq!(state.held_by, None);
    sim.step(119);
    let state = sim.door(door).unwrap();
    assert!(near(state.angle_deg, 90.0), "{state:?}");
    assert_eq!(state.closes_in_s, Some(1.0 / 60.0));
    // Tick 181 is the tick it is due: the panel still stands open, and from the next tick it
    // closes: 61 + 2 s + 1 s of swing = tick 241, to the tick.
    sim.step(1);
    let state = sim.door(door).unwrap();
    assert!(near(state.angle_deg, 90.0), "{state:?}");
    assert_eq!(state.closes_in_s, Some(0.0));
    assert!(
        sim.take_events()
            .iter()
            .all(|e| e.kind.name() != "door_closed")
    );
    sim.step(1);
    let state = sim.door(door).unwrap();
    assert!(near(state.angle_deg, 88.5), "{state:?}");
    assert!(state.on_the_way && !state.open);
    assert_eq!(state.closes_in_s, None);
    assert_eq!(state.asked_by, None);
    sim.step(59);
    let events = sim.take_events();
    assert_eq!(door_event(&events, "door_closed"), Some((None, door)));
    assert_eq!(event_tick(&events, "door_closed"), Some(241));
    let state = sim.door(door).unwrap();
    assert!(near(state.angle_deg, 0.0) && !state.open);
    assert_eq!(state.close_after_s, Some(2.0));
    assert_eq!(state.closes_in_s, None);
    assert_eq!(state.closes_by, None);
    // It stays closed: nothing opens it again.
    sim.step(300);
    assert!(near(sim.door(door).unwrap().angle_deg, 0.0));
}

#[test]
fn a_self_closing_door_waits_for_a_character_in_its_sweep() {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, self_closing(true, 2.0));
    let other = add_character(&mut world, [0.0, 0.0, -3.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    // Open from the start: the countdown runs from the take-over, and is due at tick 120.
    assert_eq!(sim.door(door).unwrap().closes_in_s, Some(2.0 - 1.0 / 60.0));
    // `other` walks into the doorway and stands there: in the sweep of the closing panel.
    sim.set_input(other, walk(180.0)).unwrap();
    for _ in 0..100 {
        sim.step(1);
        if pos(&sim, other)[2] > -0.5 {
            break;
        }
    }
    sim.set_input(other, Input::default()).unwrap();
    let p = pos(&sim, other);
    assert!(p[2] > -0.5 && p[2] < 0.0, "{p:?}");
    assert_eq!(sim.door_blocked_by(door), Some(other));
    sim.step(200);
    // Due, and waiting: it stands open, says who keeps it, and that its time is up.
    let state = sim.door(door).unwrap();
    assert!(
        near(state.angle_deg, 90.0) && !state.on_the_way,
        "{state:?}"
    );
    assert_eq!(state.closes_in_s, Some(0.0));
    assert_eq!(state.held_by, Some(other));
    assert!(
        sim.take_events()
            .iter()
            .all(|e| e.kind.name() != "door_closed")
    );
    // The way free: it closes, by itself (nobody asked).
    sim.set_input(other, walk(180.0)).unwrap();
    let mut closed = None;
    for _ in 0..240 {
        sim.step(1);
        if closed.is_none() {
            closed = door_event(&sim.take_events(), "door_closed");
        }
    }
    assert_eq!(closed, Some((None, door)));
    assert!(near(sim.door(door).unwrap().angle_deg, 0.0));
    assert_eq!(sim.door(door).unwrap().held_by, None);
    assert_eq!(sim.door(door).unwrap().closes_in_s, None);
}

/// A patrol at `start` whose route leads through the door to the point `far` metres beyond
/// it on the z axis, walking the mesh; with `close_behind` it closes the door behind it.
fn patrol_through(
    world: &mut gamecraft_world::World,
    name: &str,
    start: [f64; 3],
    far: f64,
    close_behind: bool,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: start,
            components: vec![
                Component::Character(Default::default()),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Patrol,
                    route: vec![[0.0, far]],
                    path: WalkStyle::Nav,
                    close_behind,
                    ..Behaviour::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The walk through the door for a patrol coming from the side where z is `side` times the
/// door's centre: the door's link starts at the corner a metre before the panel and lands at
/// the one a metre behind it, then the point of the route two metres on.
fn walk_through(door: EntityId, side: f64) -> Vec<Stretch> {
    vec![Stretch::linked(
        0,
        vec![[0.0, side], [0.0, -side], [0.0, -2.0 * side]],
        vec![
            Some(LinkStart {
                kind: gamecraft_world::LinkKind::Door,
                landing: [0.0, 0.0, -side],
                entity: Some(door),
            }),
            None,
            None,
        ],
    )]
}

/// Whether the character `who` is past the door: its disc clear of the panel's plane, on the
/// side the sign of `side` names.
fn past(door_side: f64, z: f64) -> bool {
    z * door_side < -0.32
}

#[test]
fn a_behaviour_with_close_behind_closes_the_door_once_it_is_through_and_clear() {
    let (hashes, hero_z_at_close, ticks) = close_behind_play();
    let (opened_at, closed_at, said_closes_by) = ticks;
    assert!(said_closes_by, "the door said who will close it");
    let closed_at = closed_at.expect("the hero closed the door behind it");
    let opened_at = opened_at.expect("the door opened for the hero");
    // It closed behind the hero once it was through: the panel arrived open first, and 59
    // ticks of closing at the soonest after that.
    assert!(closed_at >= opened_at + 59, "{closed_at} {opened_at}");
    // Through and clear of the sweep when it began to close.
    assert!(hero_z_at_close < -1.0, "{}", hero_z_at_close);
    // The same life: the same hashes, who will close and the countdown with them.
    let (again, _, _) = close_behind_play();
    assert_eq!(hashes, again);
}

/// A patrol with `close_behind` through the door: the hash of every tick until the door
/// closed behind it, where the hero stood then, and when the door opened, when it closed and
/// whether the door said who would close it.
#[allow(clippy::type_complexity)]
fn close_behind_play() -> (Vec<u64>, f64, (Option<u64>, Option<u64>, bool)) {
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, Door::new());
    let hero = patrol_through(&mut world, "hero", [0.0, 0.0, 1.5], -2.0, true);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_walk(hero, walk_through(door, 1.0)).unwrap();
    let mut hashes = Vec::new();
    let mut opened_at = None;
    let mut closed_at = None;
    let mut said_closes_by = false;
    let mut hero_z_at_close = 0.0;
    for tick in 0..600 {
        sim.step(1);
        hashes.push(sim.state_hash());
        let events = sim.take_events();
        if opened_at.is_none() && door_event(&events, "door_opened") == Some((Some(hero), door)) {
            opened_at = Some(tick);
        }
        let state = sim.door(door).unwrap();
        // Never before the hero is through the doorway: while it stands before the panel the
        // door is not closing.
        if !past(1.0, pos(&sim, hero)[2]) {
            assert!(
                !(state.on_the_way && !state.open),
                "closing before the hero passed: {state:?} at tick {tick}"
            );
        }
        if state.closes_by == Some(hero) {
            said_closes_by = true;
            assert_eq!(
                state.closes_in_s, None,
                "no time is set for a door closed behind"
            );
        }
        if closed_at.is_none() && door_event(&events, "door_closed") == Some((Some(hero), door)) {
            closed_at = Some(tick);
            // Through and clear of the sweep when it began to close.
            hero_z_at_close = pos(&sim, hero)[2];
            break;
        }
    }
    if closed_at.is_none() {
        return (
            hashes,
            hero_z_at_close,
            (opened_at, closed_at, said_closes_by),
        );
    }
    let state = sim.door(door).unwrap();
    assert!(!state.open && near(state.angle_deg, 0.0), "{state:?}");
    assert_eq!(state.closes_by, None);
    assert_eq!(state.closes_in_s, None);
    assert!(!sim.world().entity(door).unwrap().door().unwrap().open);
    // The next patrol, without the habit, comes the other way: it opens the door again and
    // leaves it open.
    let mut world = sim.into_world();
    let second = patrol_through(&mut world, "second", [0.0, 0.0, -3.0], 2.0, false);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(near(sim.door(door).unwrap().angle_deg, 0.0));
    sim.set_walk(second, walk_through(door, -1.0)).unwrap();
    let mut opened_again = None;
    for tick in 0..600 {
        sim.step(1);
        let events = sim.take_events();
        if opened_again.is_none()
            && door_event(&events, "door_opened") == Some((Some(second), door))
        {
            opened_again = Some(tick);
        }
        if past(-1.0, pos(&sim, second)[2]) && opened_again.is_some() {
            break;
        }
    }
    assert!(
        opened_again.is_some(),
        "the door opened again for the second patrol"
    );
    assert_eq!(sim.door(door).unwrap().closes_by, None);
    sim.step(240);
    let state = sim.door(door).unwrap();
    assert!(
        state.open && near(state.angle_deg, 90.0),
        "left open: {state:?}"
    );
    assert!(
        sim.take_events()
            .iter()
            .all(|e| e.kind.name() != "door_closed")
    );
    (
        hashes,
        hero_z_at_close,
        (opened_at, closed_at, said_closes_by),
    )
}

#[test]
fn a_self_closing_door_never_closes_before_the_behaviour_that_opened_it_passed() {
    // A door that closes half a second after it stood open: sooner than the patrol is through
    // the doorway, so the door waits for it.
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, self_closing(false, 0.5));
    let hero = patrol_through(&mut world, "hero", [0.0, 0.0, 1.5], -2.0, false);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_walk(hero, walk_through(door, 1.0)).unwrap();
    let mut closed = None;
    let mut due_while_waiting = false;
    for tick in 0..600 {
        sim.step(1);
        let events = sim.take_events();
        let state = sim.door(door).unwrap();
        if closed.is_none() {
            if !past(1.0, pos(&sim, hero)[2]) {
                assert!(
                    !(state.on_the_way && !state.open),
                    "closing before the hero passed: {state:?} at tick {tick}"
                );
                due_while_waiting |= state.closes_in_s == Some(0.0);
            }
            if door_event(&events, "door_closed").is_some() {
                closed = Some(tick);
                assert!(
                    past(1.0, pos(&sim, hero)[2]),
                    "the door closed while the hero was at z = {}",
                    pos(&sim, hero)[2]
                );
                assert!(pos(&sim, hero)[2] < -1.0);
                break;
            }
        }
    }
    // The hero takes about a second to pass; the door's time was up before it was through.
    assert!(
        due_while_waiting,
        "the time was up while the hero had not passed"
    );
    let closed = closed.expect("the door closed by itself once the hero had passed");
    assert!(closed > 60 + 30, "{closed}");
    assert_eq!(
        sim.take_events()
            .iter()
            .filter(|e| e.kind.name() == "door_closed")
            .count(),
        0
    );
    let state = sim.door(door).unwrap();
    assert!(near(state.angle_deg, 0.0) && !state.open, "{state:?}");
    assert_eq!(state.closes_by, None);
}

#[test]
fn a_self_closing_door_waits_no_longer_for_a_behaviour_that_went_away() {
    // The patrol asked the door open and then was driven away from it: the door waits for it
    // only while it is near the door, and closes by itself.
    let mut world = flat_world(0.0);
    let door = doorway(&mut world, self_closing(false, 0.5));
    let hero = patrol_through(&mut world, "hero", [0.0, 0.0, 1.5], -2.0, false);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.set_walk(hero, walk_through(door, 1.0)).unwrap();
    for _ in 0..200 {
        sim.step(1);
        if sim.door(door).unwrap().asked_by == Some(hero) {
            break;
        }
    }
    assert_eq!(sim.door(door).unwrap().asked_by, Some(hero));
    sim.take_events();
    // Driven back along the way it came, past the door's reach.
    sim.set_input(hero, walk(180.0)).unwrap();
    let mut closed = None;
    for tick in 0..300 {
        sim.step(1);
        if door_event(&sim.take_events(), "door_closed").is_some() {
            closed = Some(tick);
            break;
        }
    }
    let closed = closed.expect("the door closed by itself once the hero went away");
    assert!(pos(&sim, hero)[2] > 2.0, "{:?}", pos(&sim, hero));
    // Asked in the first ticks, open 60 later, due 30 after that, the swing back 60.
    assert!(closed <= 200, "{closed}");
    assert!(near(sim.door(door).unwrap().angle_deg, 0.0));
    assert_eq!(sim.door(door).unwrap().closes_in_s, None);
}

#[test]
fn a_key_holder_at_a_locked_door_on_its_way_unlocks_it_and_opens_it() {
    let mut world = flat_world(0.0);
    let key = world
        .add_entity(EntityDraft {
            name: "Key".into(),
            components: vec![Component::Item(Item::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let door = doorway(
        &mut world,
        Door {
            locked: true,
            key: Some(key),
            ..Door::new()
        },
    );
    let hero = patrol_through(&mut world, "hero", [0.0, 0.0, 1.5], -2.0, false);
    world
        .entity_mut(hero)
        .unwrap()
        .set_component(Component::Container(Container {
            slots: vec![Slot::named("pocket")],
            ..Container::default()
        }));
    world.stow(key, hero, "pocket").unwrap();
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert!(sim.door(door).unwrap().locked);
    sim.set_walk(hero, walk_through(door, 1.0)).unwrap();
    let mut unlocked_at = None;
    let mut opened_at = None;
    for tick in 0..600 {
        sim.step(1);
        let events = sim.take_events();
        if unlocked_at.is_none() && door_event(&events, "door_unlocked") == Some((Some(hero), door))
        {
            unlocked_at = Some(tick);
        }
        if opened_at.is_none() && door_event(&events, "door_opened") == Some((Some(hero), door)) {
            opened_at = Some(tick);
        }
        assert!(
            door_event(&events, "door_locked_refused").is_none(),
            "the hero holds the key"
        );
        if past(1.0, pos(&sim, hero)[2]) {
            break;
        }
    }
    let unlocked_at = unlocked_at.expect("the key holder unlocked the door");
    let opened_at = opened_at.expect("and opened it");
    // The ask, the unlock and the panel's first turn are one tick; the arrival 59 after.
    assert_eq!(
        opened_at,
        unlocked_at + 59,
        "the swing starts with the unlock"
    );
    assert!(!sim.door(door).unwrap().locked, "unlocked from then on");
    assert!(!sim.world().entity(door).unwrap().door().unwrap().locked);
    assert!(past(1.0, pos(&sim, hero)[2]), "the hero went through");
    // The door stays unlocked and open behind it: a character without the key opens it now.
    let mut world = sim.into_world();
    world.entity_mut(door).unwrap().door_mut().unwrap().open = false;
    let other = add_character(&mut world, [0.0, 0.0, 1.0]);
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    sim.door_move(other, door, gamecraft_world::DoorWant::Open)
        .unwrap();
    assert!(door_event(&sim.take_events(), "door_locked_refused").is_none());
}

#[test]
fn a_key_holder_unlocks_a_locked_door_with_interact_too() {
    let mut world = flat_world(0.0);
    let key = world
        .add_entity(EntityDraft {
            name: "Key".into(),
            components: vec![Component::Item(Item::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let door = doorway(
        &mut world,
        Door {
            locked: true,
            key: Some(key),
            ..Door::new()
        },
    );
    let hero = world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [0.0, 0.0, 1.2],
            components: vec![
                Component::Character(Default::default()),
                Component::Container(Container {
                    slots: vec![Slot::named("pocket")],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.stow(key, hero, "pocket").unwrap();
    let mut sim = Sim::new(world).unwrap();
    settle(&mut sim);
    assert_eq!(sim.reached_prompt(hero), Some("Locked"));
    sim.set_input(
        hero,
        Input {
            interact: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    let events = sim.take_events();
    assert_eq!(
        door_event(&events, "door_unlocked"),
        Some((Some(hero), door))
    );
    assert!(sim.world().entity(door).unwrap().door().unwrap().open);
    assert!(!sim.door(door).unwrap().locked);
    // From now on it is a door like any other: the prompt offers to close it.
    sim.set_input(hero, Input::default()).unwrap();
    sim.step(1);
    assert_eq!(sim.reached_prompt(hero), Some("Close door"));
}

#[test]
fn the_countdown_is_in_the_state_hash() {
    // Two doors open at the same angle with the same component, one standing open since the
    // take-over and one swung open since: their countdowns differ, and the hash says so.
    let open = || {
        let mut world = flat_world(0.0);
        doorway(&mut world, self_closing(true, 2.0));
        world
    };
    let shut = || {
        let mut world = flat_world(0.0);
        doorway(&mut world, self_closing(false, 2.0));
        world
    };
    let mut a = Sim::new(open()).unwrap();
    let mut b = Sim::new(shut()).unwrap();
    settle(&mut a);
    settle(&mut b);
    b.replace_world(open()).unwrap();
    a.step(60);
    b.step(60);
    let door = a.doors().next().unwrap();
    let (sa, sb) = (a.door(door).unwrap(), b.door(door).unwrap());
    assert!(near(sa.angle_deg, 90.0) && near(sb.angle_deg, 90.0));
    // Due at tick 120 for the one open from the start, at tick 181 for the other.
    assert_eq!(sa.closes_in_s, Some(59.0 / 60.0));
    assert_eq!(sb.closes_in_s, Some(2.0));
    assert_eq!(
        a.world().entity(door).unwrap().door(),
        b.world().entity(door).unwrap().door()
    );
    assert_ne!(a.state_hash(), b.state_hash(), "the countdown is hashed");
    // Two that live the same life hash the same, countdown and all, until the door closed.
    let mut twin = Sim::new(open()).unwrap();
    settle(&mut twin);
    twin.step(60);
    for _ in 0..200 {
        a.step(1);
        twin.step(1);
        assert_eq!(a.state_hash(), twin.state_hash());
    }
    assert!(near(a.door(door).unwrap().angle_deg, 0.0), "closed by now");
}

/// A door `door` in `world`: a panel 0.9 m wide, 2 m high and 4 cm thick, its entity at the
/// closed pose `[x, y, z, yaw_deg]` as a document puts it, scaled by `scale`.
fn door_at(
    world: &mut gamecraft_world::World,
    name: &str,
    door: Door,
    closed: [f64; 4],
    scale: gamecraft_world::Scale,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: [closed[0], closed[1], closed[2]],
            rotation_y_deg: closed[3],
            scale,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.9, 2.0, 0.04],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Door(door),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// `(name, door, closed pose, scale)`: doors standing open every way a door can, and one
/// that stands closed.
fn doors() -> [(&'static str, Door, [f64; 4], gamecraft_world::Scale); 5] {
    [
        (
            "Left hinge, a quarter turn",
            Door {
                open: true,
                ..Door::default()
            },
            [0.0, 0.0, 0.0, 0.0],
            gamecraft_world::Scale::ONE,
        ),
        (
            "Right hinge, a quarter turn",
            Door {
                open: true,
                hinge: gamecraft_world::Hinge::Right,
                ..Door::default()
            },
            [10.0, 0.0, 0.0, 0.0],
            gamecraft_world::Scale::ONE,
        ),
        (
            "Half way, turned 37 degrees",
            Door {
                open: true,
                swing_deg: 45.0,
                ..Door::default()
            },
            [4.0, 0.0, -8.0, 37.0],
            gamecraft_world::Scale::ONE,
        ),
        (
            "Wide, turned and scaled",
            Door {
                open: true,
                swing_deg: -135.0,
                ..Door::default()
            },
            [-6.0, 0.0, 5.0, -120.0],
            gamecraft_world::Scale {
                x: 1.2,
                y: 1.0,
                z: 2.5,
            },
        ),
        (
            "Closed",
            Door::default(),
            [20.0, 0.0, 0.0, 90.0],
            gamecraft_world::Scale::ONE,
        ),
    ]
}

#[test]
fn a_world_that_is_not_running_poses_its_open_doors_as_a_simulation_does() {
    let doors = doors();
    let mut world = flat_world(0.0);
    let ids: Vec<EntityId> = doors
        .iter()
        .map(|(name, door, closed, scale)| door_at(&mut world, name, *door, *closed, *scale))
        .collect();
    // The doors that stand open, in id order: the closed one is not among them.
    let open = gamecraft_sim::doors_standing_open(&world);
    assert_eq!(open, ids[..4]);
    for (i, &id) in ids.iter().enumerate() {
        assert_eq!(
            gamecraft_sim::door_stands_open(&world, id),
            i < 4,
            "{}",
            doors[i].0
        );
    }
    // Posed as a simulation started from the document poses them: the take-over's pose, to
    // the bit, for each.
    let standing = gamecraft_sim::world_with_doors_standing(&world, &open).unwrap();
    let sim = Sim::new(world.clone()).unwrap();
    for (i, &id) in ids.iter().enumerate() {
        let document = world.entity(id).unwrap();
        let read = standing.entity(id).unwrap();
        let running = sim.world().entity(id).unwrap();
        assert_eq!(read.position, running.position, "{}", doors[i].0);
        assert_eq!(
            read.rotation_y_deg, running.rotation_y_deg,
            "{}",
            doors[i].0
        );
        // An open door is not where the document puts it.
        if i < 4 {
            assert_ne!(read.position, document.position, "{}", doors[i].0);
        }
        // The document itself is as it was: every entity at its closed pose, `open` saying
        // where the panel stands.
        let [x, y, z, yaw] = doors[i].2;
        assert_eq!(document.position, [x, y, z], "{}", doors[i].0);
        assert_eq!(document.rotation_y_deg, yaw, "{}", doors[i].0);
        assert_eq!(document.door().unwrap().open, doors[i].1.open);
    }
    // Everything else is the very same entity.
    assert_eq!(standing.entities().count(), world.entity_count());
    // A world where no door stands open has nothing to pose: None, and the world itself is
    // read.
    let mut closed = flat_world(0.0);
    let id = door_at(
        &mut closed,
        "Closed",
        Door::default(),
        [0.0, 0.0, 0.0, 0.0],
        gamecraft_world::Scale::ONE,
    );
    assert!(gamecraft_sim::doors_standing_open(&closed).is_empty());
    assert!(gamecraft_sim::world_with_doors_standing(&closed, &[id]).is_none());
    // A door whose panel is not a panel (the shape made round) is no door that stands open
    // with a panel: nothing to swing, so nothing is posed.
    let mut round = flat_world(0.0);
    let id = door_at(
        &mut round,
        "Open, no panel",
        Door {
            open: true,
            ..Door::default()
        },
        [0.0, 0.0, 0.0, 0.0],
        gamecraft_world::Scale::ONE,
    );
    if let Some(shape) = round.entity_mut(id).unwrap().shape_mut() {
        shape.kind = ShapeKind::Sphere;
    }
    assert!(!gamecraft_sim::door_stands_open(&round, id));
    assert!(gamecraft_sim::world_with_doors_standing(&round, &[id]).is_none());
}
