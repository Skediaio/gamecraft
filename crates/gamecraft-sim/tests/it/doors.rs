//! Doors that open while the simulation runs (`gamecraft_sim::doors`,
//! `docs/design/navigation.md`, *Doors*): a closed door blocks a walker and a ray as its
//! solid box does, an open one does not; the panel swings over `open_s` seconds and its
//! entity's pose follows; a closing door stops at a character and goes on when the way is
//! free; a locked door is refused without the key and opened with it; `interact` toggles a
//! door and says which; a behaviour opens the door on its route and walks through; a
//! take-over keeps the swing, the same after a listed change as after a whole one; the
//! state hash follows the swing and nothing else; and the document's pose is the closed one.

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
    .map(|found| found.entity)
    .flatten()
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
        _ => None,
    })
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
    assert!(at >= 55 && at < 150, "{at}");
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
