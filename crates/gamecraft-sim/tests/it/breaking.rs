//! Breaking in the simulation (`docs/design/physics.md`, *Felling and breaking*): an entity
//! with a `breakable` component is replaced by cubes whose volumes add up to its own, laid
//! out and thrown from the seed (the same seed gives the same pieces, to the bit, and the same
//! state after), which fly, land and lie as bodies; a saved world keeps them where they lie;
//! a breakable a hit brought to no health breaks by itself; what cannot be broken is refused.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{Sim, SimError, breaking::break_entity};
use gamecraft_world::limits::BREAK_PIECES_MAX;
use gamecraft_world::{
    Breakable, Component, EntityDraft, EntityId, Health, Scale, Shape, ShapeKind, World,
};

const GROUND: f64 = 0.0;

fn field() -> World {
    common::flat_world(GROUND)
}

/// A breakable entity: a `shape` of `kind` and `size` at `position`, turned by `yaw_deg`,
/// scaled by `scale`, breaking into `count` pieces from `seed`.
#[allow(clippy::too_many_arguments)]
fn breakable(
    world: &mut World,
    name: &str,
    kind: ShapeKind,
    size: [f64; 3],
    scale: [f64; 3],
    position: [f64; 3],
    yaw_deg: f64,
    count: u32,
    seed: u64,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            rotation_y_deg: yaw_deg,
            scale: Scale {
                x: scale[0],
                y: scale[1],
                z: scale[2],
            },
            components: vec![
                Component::Shape(Shape {
                    kind,
                    size,
                    color: [0.3, 0.5, 0.7],
                    ..Shape::default()
                }),
                Component::Breakable(Breakable {
                    count,
                    seed,
                    material: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A world with three breakables: a box, a sphere and a cylinder, each 1 m wide and 1 m
/// high before their scale, apart from one another, and a crate that is not breakable.
fn yard() -> (World, EntityId, EntityId, EntityId, EntityId) {
    let mut world = field();
    let b = breakable(
        &mut world,
        "Box",
        ShapeKind::Box,
        [2.0, 1.0, 0.5],
        [1.0; 3],
        [0.0, GROUND, 0.0],
        30.0,
        8,
        0,
    );
    let s = breakable(
        &mut world,
        "Ball",
        ShapeKind::Sphere,
        [1.0; 3],
        [2.0, 1.0, 1.0],
        [10.0, GROUND, 0.0],
        0.0,
        5,
        3,
    );
    let c = breakable(
        &mut world,
        "Drum",
        ShapeKind::Cylinder,
        [1.0, 2.0, 1.0],
        [1.0, 0.5, 1.0],
        [20.0, GROUND, 0.0],
        0.0,
        1,
        0,
    );
    let plain = breakable(
        &mut world,
        "Crate",
        ShapeKind::Box,
        [1.0; 3],
        [1.0; 3],
        [30.0, GROUND, 0.0],
        0.0,
        8,
        0,
    );
    world
        .entity_mut(plain)
        .unwrap()
        .remove_component("breakable");
    (world, b, s, c, plain)
}

/// The volume of the entity `id`'s shape, its scale applied, as
/// [`gamecraft_sim::breaking::volume_of`] gives it.
fn volume(world: &World, id: EntityId) -> f64 {
    gamecraft_sim::breaking::volume_of(world.entity(id).unwrap()).unwrap()
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

/// Steps until `done` says so, and says how many ticks it took.
fn until(sim: &mut Sim, mut done: impl FnMut(&Sim) -> bool, most: u32) -> u32 {
    let mut ticks = 0;
    while !done(sim) && ticks < most {
        sim.step(1);
        ticks += 1;
    }
    ticks
}

/// The positions of the entities of `world`, by name, sorted: what tells two layouts apart.
fn layout(world: &World) -> Vec<(String, [u64; 3], [u64; 4])> {
    let mut out: Vec<_> = world
        .entities()
        .map(|e| {
            (e.name.clone(), e.position.map(f64::to_bits), {
                let q = e.orientation().quaternion();
                [q.x, q.y, q.z, q.w].map(f64::to_bits)
            })
        })
        .collect();
    out.sort();
    out
}

#[test]
fn what_breaks_into_pieces_shares_its_volume_out_among_them() {
    let (world, b, s, c, _) = yard();
    for (id, count) in [(b, 8), (s, 5), (c, 1)] {
        let mut world = world.clone();
        let shape = world.entity(id).unwrap().shape().unwrap().clone();
        let scale = world.entity(id).unwrap().scale;
        let collider = gamecraft_world::ShapeCollider::of(&shape, scale).0;
        let expected = collider.volume_m3();
        assert_eq!(volume(&world, id), expected);
        let broken = break_entity(&mut world, id).unwrap();
        assert_eq!(broken.entity, id);
        assert_eq!(broken.volume_m3, expected);
        assert_eq!(broken.pieces.len(), usize::try_from(count).unwrap());
        assert!(broken.fills(), "{broken:?}");
        assert!(close(broken.pieces_volume_m3(), expected, 1e-12 * expected));
        // The entity is gone and its pieces are in the world, each a cube of its side with a
        // body, in its layer and its colour.
        assert!(world.entity(id).is_none());
        for piece in &broken.pieces {
            let e = world.entity(piece.entity).unwrap();
            assert!(
                e.name.starts_with(&format!("{} piece ", broken.name)),
                "{}",
                e.name
            );
            let shape = e.shape().unwrap();
            assert_eq!(shape.kind, ShapeKind::Box);
            assert_eq!(shape.size, [piece.side_m; 3]);
            assert_eq!(shape.color, [0.3, 0.5, 0.7]);
            assert!(e.body().is_some());
            assert_eq!(e.layer, None);
            // Its cube's volume, the side cubed: the share it was given to rounding.
            let cube_m3 = gamecraft_sim::breaking::volume_of(e).unwrap();
            assert!(
                close(cube_m3, piece.volume_m3, 1e-12 * piece.volume_m3),
                "{cube_m3} against {}",
                piece.volume_m3
            );
        }
    }
}

#[test]
fn every_count_from_one_to_the_most_shares_a_box_out() {
    let mut world = field();
    let size = [2.0, 1.0, 1.0];
    let expected = 2.0;
    for count in [1u32, 2, 3, 7, 8, 9, 27, BREAK_PIECES_MAX] {
        let id = breakable(
            &mut world,
            "Box",
            ShapeKind::Box,
            size,
            [1.0; 3],
            [f64::from(count) * 10.0, GROUND, 0.0],
            0.0,
            count,
            u64::from(count),
        );
        let broken = break_entity(&mut world, id).unwrap();
        assert_eq!(broken.pieces.len(), usize::try_from(count).unwrap());
        assert_eq!(broken.volume_m3, expected);
        assert!(broken.fills(), "{count}: {broken:?}");
        assert!(
            broken
                .pieces
                .iter()
                .all(|p| p.side_m.is_finite() && p.side_m > 0.0)
        );
        // No two pieces start inside one another: in the frame of what broke (every piece
        // is turned as it was), the centres of two cubes are a side apart on some axis.
        let orientation = world.entity(broken.pieces[0].entity).unwrap().orientation();
        for (at, a) in broken.pieces.iter().enumerate() {
            for b in &broken.pieces[at + 1..] {
                let pa = world.entity(a.entity).unwrap().position;
                let pb = world.entity(b.entity).unwrap().position;
                let apart = orientation.unturn([pa[0] - pb[0], pa[1] - pb[1], pa[2] - pb[2]]);
                assert!(
                    apart
                        .iter()
                        .any(|v| v.abs() >= (a.side_m + b.side_m) / 2.0 - 1e-9),
                    "{count}: {pa:?} {pb:?} {apart:?}"
                );
            }
        }
    }
}

/// The volume of the entity `id`'s shape as it stands.
fn broken_volume(id: EntityId, world: &World) -> f64 {
    let shape = world.entity(id).unwrap().shape().unwrap();
    gamecraft_world::ShapeCollider::of(shape, world.entity(id).unwrap().scale)
        .0
        .volume_m3()
}

#[test]
fn the_same_seed_gives_the_same_pieces_and_the_same_state_and_another_seed_another_layout() {
    let (world, b, _, _, _) = yard();
    let mut a = Sim::new(world.clone()).unwrap();
    let mut twin = Sim::new(world.clone()).unwrap();
    let mut other = Sim::new(world.clone()).unwrap();
    let first = a.break_entity(b).unwrap();
    let second = twin.break_entity(b).unwrap();
    assert_eq!(first, second);
    // Another seed: as many, the same volume, laid out and thrown otherwise.
    let mut world_other = other.world().clone();
    world_other
        .entity_mut(b)
        .unwrap()
        .breakable_mut()
        .unwrap()
        .seed = 9;
    let whole_m3 = broken_volume(b, &world_other);
    other.replace_world(world_other).unwrap();
    let third = other.break_entity(b).unwrap();
    assert_eq!(third.pieces.len(), first.pieces.len());
    assert_eq!(
        third.pieces_volume_m3().to_bits(),
        first.pieces_volume_m3().to_bits(),
        "the same volume shared out otherwise"
    );
    assert_eq!(third.pieces_volume_m3(), whole_m3);
    assert_eq!(first.pieces_volume_m3(), broken_volume(b, &world));
    assert_ne!(third.pieces, first.pieces);
    assert_ne!(layout(a.world()), layout(other.world()));
    // The same seed: the same pieces fly the same way to the same state.
    assert_eq!(layout(a.world()), layout(twin.world()));
    a.step(240);
    twin.step(240);
    other.step(240);
    assert_eq!(a.state_hash(), twin.state_hash());
    assert_ne!(a.state_hash(), other.state_hash());
    for sim in [&a, &twin, &other] {
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    }
}

#[test]
fn pieces_are_bodies_that_fly_land_and_lie() {
    let (world, b, _, _, plain) = yard();
    let mut sim = Sim::new(world).unwrap();
    let broken = sim.break_entity(b).unwrap();
    assert!(sim.world().entity(b).is_none());
    assert!(sim.world().entity(plain).is_some());
    // Thrown: moving at once.
    sim.step(1);
    for piece in &broken.pieces {
        let body = sim.rigid_body(piece.entity).unwrap();
        assert!(!body.sleeping, "{piece:?}");
        assert!(
            body.velocity_mps.iter().any(|v| v.abs() > 0.01),
            "{piece:?}"
        );
    }
    // Landed: every piece on the ground, at rest, inside the world.
    let ticks = until(
        &mut sim,
        |sim| {
            broken
                .pieces
                .iter()
                .all(|p| sim.rigid_body(p.entity).unwrap().sleeping)
        },
        900,
    );
    assert!(ticks < 900, "a piece never came to rest");
    // Each lies on its face or on another piece: none sunk into the ground, none higher
    // than the pieces stacked, none flown off, and at least one on the ground.
    let biggest = broken.pieces.iter().map(|p| p.side_m).fold(0.0, f64::max);
    let mut on_ground = 0;
    for piece in &broken.pieces {
        let body = sim.rigid_body(piece.entity).unwrap();
        let e = sim.world().entity(piece.entity).unwrap();
        let half = piece.side_m / 2.0;
        let turned = e.orientation();
        let extent_y = half
            * (turned.turn([1.0, 0.0, 0.0])[1].abs()
                + turned.turn([0.0, 1.0, 0.0])[1].abs()
                + turned.turn([0.0, 0.0, 1.0])[1].abs());
        // Its centre: its collider's, half a side over the base the entity stands on.
        let up = turned.turn([0.0, half, 0.0]);
        let centre = [
            e.position[0] + up[0],
            e.position[1] + up[1],
            e.position[2] + up[2],
        ];
        let lowest = centre[1] - extent_y;
        assert!(lowest >= GROUND - 0.02, "{piece:?} sunk: centre {centre:?}");
        let stack = biggest * (broken.pieces.len() - 1) as f64;
        assert!(
            lowest <= GROUND + stack + 0.02,
            "{piece:?} floats: lowest {lowest}, centre {centre:?}"
        );
        assert!(
            centre[0].abs() < 100.0 && centre[2].abs() < 100.0,
            "{centre:?}"
        );
        assert!(body.velocity_mps.iter().all(|v| v.abs() < 1e-3));
        if lowest <= GROUND + 0.02 {
            on_ground += 1;
        }
    }
    assert!(on_ground >= 1, "no piece on the ground");
    assert_eq!(sim.rigid_bodies().count(), broken.pieces.len());
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn pieces_stay_where_they_lie_through_save_and_load() {
    let (world, b, _, _, _) = yard();
    let mut sim = Sim::new(world).unwrap();
    let broken = sim.break_entity(b).unwrap();
    until(
        &mut sim,
        |sim| {
            broken
                .pieces
                .iter()
                .all(|p| sim.rigid_body(p.entity).unwrap().sleeping)
        },
        900,
    );
    let lay: Vec<[f64; 3]> = broken
        .pieces
        .iter()
        .map(|p| sim.world().entity(p.entity).unwrap().position)
        .collect();
    let text = sim.world().to_json().unwrap();
    let loaded = World::from_json(&text).unwrap();
    assert!(loaded.entity(b).is_none());
    for (piece, lay) in broken.pieces.iter().zip(&lay) {
        assert_eq!(loaded.entity(piece.entity).unwrap().position, *lay);
        assert!(loaded.entity(piece.entity).unwrap().body().is_some());
    }
    let mut again = Sim::new(loaded.clone()).unwrap();
    let mut twin = Sim::new(loaded).unwrap();
    again.step(180);
    twin.step(180);
    assert_eq!(again.state_hash(), twin.state_hash());
    for (piece, lay) in broken.pieces.iter().zip(&lay) {
        let now = again.world().entity(piece.entity).unwrap().position;
        assert!(
            close(now[0], lay[0], 0.01) && close(now[2], lay[2], 0.01),
            "{lay:?} {now:?}"
        );
    }
    assert!(sim.problems().is_empty() && again.problems().is_empty());
}

#[test]
fn a_breakable_at_no_health_breaks_by_itself() {
    let (mut world, b, _, _, plain) = yard();
    for id in [b, plain] {
        world
            .entity_mut(id)
            .unwrap()
            .set_component(Component::Health(Health::default()));
    }
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    assert!(sim.world().entity(b).is_some());
    assert!(sim.world().entity(plain).is_some());
    // Brought to no health: it breaks at once, and the crate that is not breakable stays.
    let mut next = sim.world().clone();
    next.entity_mut(b)
        .unwrap()
        .set_component(Component::Health(Health {
            current: 0.0,
            ..Health::default()
        }));
    next.entity_mut(plain)
        .unwrap()
        .set_component(Component::Health(Health {
            current: 0.0,
            ..Health::default()
        }));
    sim.replace_world(next).unwrap();
    sim.step(1);
    assert!(sim.world().entity(b).is_none());
    assert!(sim.world().entity(plain).is_some());
    assert_eq!(sim.rigid_bodies().count(), 8);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn what_cannot_be_broken_is_refused_and_changes_nothing() {
    let (world, b, _, _, plain) = yard();
    let mut sim = Sim::new(world).unwrap();
    let before = sim.state_hash();
    let sentence = |why: SimError| why.to_string();
    // An id nothing has.
    let error = sim.break_entity(EntityId(9999)).unwrap_err();
    assert!(
        matches!(error, SimError::NoEntity(EntityId(9999))),
        "{error}"
    );
    // Not breakable.
    let error = sentence(sim.break_entity(plain).unwrap_err());
    assert!(error.contains("not breakable"), "{error}");
    assert_eq!(sim.state_hash(), before);
    assert_eq!(sim.world().entity_count(), 4);
    // Breakable without a shape to share out: refused by the document, and by the simulation
    // should one get there.
    let mut next = sim.world().clone();
    next.entity_mut(plain).unwrap().components = vec![Component::Breakable(Breakable::default())];
    assert!(next.validate().is_err());
    // A prism has no volume to share: refused by the document.
    let mut next = sim.world().clone();
    next.entity_mut(plain).unwrap().components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Prism,
            outline: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
            height_m: Some(1.0),
            ..Shape::default()
        }),
        Component::Breakable(Breakable::default()),
    ];
    assert!(next.validate().is_err());
    // A character does not break into pieces.
    let mut next = sim.world().clone();
    let hero = common::add_character(&mut next, [0.0, GROUND, 5.0]);
    next.entity_mut(hero)
        .unwrap()
        .set_component(Component::Breakable(Breakable::default()));
    assert!(next.validate().is_err());
    // A count the document refuses.
    let mut next = sim.world().clone();
    next.entity_mut(b).unwrap().breakable_mut().unwrap().count = BREAK_PIECES_MAX + 1;
    assert!(next.validate().is_err());
    // The one that can be broken, is.
    let broken = sim.break_entity(b).unwrap();
    assert_eq!(broken.pieces.len(), 8);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

/// The one event of the kind `name` in `events`.
fn one(events: &[gamecraft_sim::Event], name: &str) -> gamecraft_sim::EventKind {
    let found: Vec<&gamecraft_sim::Event> =
        events.iter().filter(|e| e.kind.name() == name).collect();
    assert_eq!(
        found.len(),
        1,
        "{name}: {:?}",
        events.iter().map(|e| e.kind.name()).collect::<Vec<_>>()
    );
    found[0].kind.clone()
}

/// A launcher on a post 20 m south of the origin, firing a pistol-class round north along -z
/// from `height` metres up: 8 g at 360 m/s, no spread, and `damage_per_joule` the launcher's.
fn gun(world: &mut World, height: f64, damage_per_joule: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [0.0, GROUND, 20.0],
            components: vec![Component::Launcher(gamecraft_world::Launcher {
                muzzle_velocity_mps: 360.0,
                mass_kg: 0.008,
                ballistic_coefficient: 70.0,
                dispersion_mrad: 0.0,
                rate_s: 0.1,
                magazine: 17,
                reload_s: 2.0,
                damage_per_joule,
                muzzle_height_m: height,
                max_flight_s: 10.0,
                sound_range_m: 0.0,
                ..gamecraft_world::Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_broken_crate_is_said_once_on_the_tick_of_the_breaking_naming_its_pieces_count() {
    let (world, b, _, _, _) = yard();
    let mut sim = Sim::new(world).unwrap();
    let tick = sim.tick();
    let broken = sim.break_entity(b).unwrap();
    let events = sim.take_events();
    let gamecraft_sim::EventKind::EntityBroken {
        target,
        name,
        pieces,
        who,
    } = one(&events, "entity_broken")
    else {
        panic!("an entity_broken: {events:?}")
    };
    // What broke, its name (the pieces'), how many pieces, and nobody: the game master's own.
    assert_eq!(target, b);
    assert_eq!(name, "Box");
    assert_eq!(pieces, broken.pieces.len());
    assert_eq!(pieces, 8);
    assert_eq!(who, None);
    assert_eq!(events[0].tick, tick, "{events:?}");
    // Not said again while the pieces fly and lie.
    let mut again = 0;
    for _ in 0..240 {
        sim.step(1);
        again += sim
            .take_events()
            .iter()
            .filter(|e| e.kind.name() == "entity_broken")
            .count();
    }
    assert_eq!(again, 0);
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}

#[test]
fn a_breakable_a_round_brought_to_no_health_is_said_on_the_tick_of_the_hit_by_the_shooter() {
    let mut world = field();
    let crate_ = breakable(
        &mut world,
        "Crate",
        ShapeKind::Box,
        [1.0; 3],
        [1.0; 3],
        [0.0, GROUND, 0.0],
        0.0,
        8,
        0,
    );
    world
        .entity_mut(crate_)
        .unwrap()
        .set_component(Component::Health(Health::default()));
    let gun = gun(&mut world, 0.5, 1.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    sim.take_events();
    sim.fire(gun, Some(0.0), Some(0.0)).unwrap();
    let mut all = Vec::new();
    let mut at = None;
    for _ in 0..120 {
        sim.step(1);
        all.extend(sim.take_events());
        if at.is_none() {
            at = all.iter().position(|e| e.kind.name() == "hit");
        }
        if at.is_some() {
            break;
        }
    }
    let at = at.expect("the round never hit");
    assert!(
        matches!(all[at].kind, gamecraft_sim::EventKind::Hit { target: Some(t), .. } if t == crate_)
    );
    let gamecraft_sim::EventKind::EntityBroken {
        target,
        name,
        pieces,
        who,
    } = one(&all, "entity_broken")
    else {
        panic!("an entity_broken: {all:?}")
    };
    assert_eq!(
        (target, name.as_str(), pieces, who),
        (crate_, "Crate", 8, Some(gun))
    );
    let after = all
        .iter()
        .position(|e| matches!(e.kind, gamecraft_sim::EventKind::EntityBroken { .. }))
        .unwrap();
    assert!(after > at, "the breaking comes before its hit: {all:?}");
    assert_eq!(all[after].tick, all[at].tick, "{all:?}");
    assert!(sim.world().entity(crate_).is_none());
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());

    // A breakable a change brings to no health (no round did it): said once, by nobody.
    let mut world = field();
    let crate_ = breakable(
        &mut world,
        "Chest",
        ShapeKind::Box,
        [1.0; 3],
        [1.0; 3],
        [0.0, GROUND, 0.0],
        0.0,
        3,
        1,
    );
    world
        .entity_mut(crate_)
        .unwrap()
        .set_component(Component::Health(Health::default()));
    let mut sim = Sim::new(world).unwrap();
    sim.step(2);
    sim.take_events();
    let mut next = sim.world().clone();
    next.entity_mut(crate_)
        .unwrap()
        .set_component(Component::Health(Health {
            current: 0.0,
            ..Health::default()
        }));
    sim.replace_world(next).unwrap();
    sim.step(1);
    let events = sim.take_events();
    let gamecraft_sim::EventKind::EntityBroken {
        target,
        name,
        pieces,
        who,
    } = one(&events, "entity_broken")
    else {
        panic!("an entity_broken: {events:?}")
    };
    assert_eq!(
        (target, name.as_str(), pieces, who),
        (crate_, "Chest", 3, None)
    );
    assert_eq!(events[0].tick, sim.tick(), "{events:?}");
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
}
