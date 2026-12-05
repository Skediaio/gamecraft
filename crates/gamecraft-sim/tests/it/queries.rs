//! The physics queries while a simulation runs (`docs/design/physics.md`, *Queries* and
//! *Layers*): `Sim::raycast_moving`, `Sim::shape_cast`, `Sim::overlap` and `Sim::contacts`
//! answer for bodies at the pose of the tick, characters, solids and the terrain, through the
//! collision layers when asked, sorted and the same from one run to the next; two colliders
//! meet only when each lets the other through, and layers enter the hash only where they are
//! set; a body that asks for them raises a `hit` event when a contact begins; and hostile
//! numbers are refused.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, add_shape, flat_world, pos, walk};
use gamecraft_sim::{EventKind, Groups, Kind, Met, Probe, Sim, query_groups};
use gamecraft_world::{
    Body, Collision, Component, EntityDraft, EntityId, Layers, Shape, ShapeKind, World,
};

const EVERYWHERE: Groups = Groups::EVERYWHERE;
/// The step of a tick, seconds.
const DT: f64 = 1.0 / 60.0;

/// A box of `size` with a `body` component, its base at `position`, on the layers `collision`
/// names.
fn body_box(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    position: [f64; 3],
    body: Body,
    collision: Option<Collision>,
) -> EntityId {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(body),
    ];
    if let Some(collision) = collision {
        components.push(Component::Collision(collision));
    }
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A crate of 1 m with a body of `mass_kg`, its base `bottom_m` above the ground at (x, 0).
fn crate_at(world: &mut World, name: &str, mass_kg: f64, x: f64, bottom_m: f64) -> EntityId {
    body_box(
        world,
        name,
        [1.0; 3],
        [x, bottom_m, 0.0],
        Body::of_mass(mass_kg),
        None,
    )
}

/// On the layer `layer`, colliding with `with` only.
fn on(layer: &str, with: &[&str]) -> Option<Collision> {
    Some(Collision {
        layer: Some(layer.to_string()),
        collides_with: Some(with.iter().map(|w| w.to_string()).collect()),
    })
}

/// On the layer `layer`, colliding with every layer.
fn just(layer: &str) -> Option<Collision> {
    Some(Collision {
        layer: Some(layer.to_string()),
        collides_with: None,
    })
}

/// A world with the layers `a` and `b` besides `default`.
fn layered(mut world: World) -> World {
    world.physics = Some(Layers::of(&["a", "b"]));
    world
}

fn upright(position: [f64; 3]) -> gamecraft_sim::Pose {
    gamecraft_sim::Pose {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

fn sphere(radius: f64) -> Probe {
    Probe::Ball { radius }
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn assert_vec(got: [f64; 3], want: [f64; 3]) {
    assert!(
        got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 1.0e-5),
        "{got:?} is not {want:?}"
    );
}

/// The layers `names` names in `sim`.
fn looking_at(sim: &Sim, names: &[&str]) -> Groups {
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    query_groups(sim.layers(), Some(&names)).unwrap()
}

fn sweep(
    sim: &Sim,
    from: [f64; 3],
    to: [f64; 3],
    probe: &Probe,
) -> Option<gamecraft_sim::QueryHit> {
    sim.shape_cast(probe, upright(from), to, EVERYWHERE)
        .unwrap()
}

fn overlap(sim: &Sim, at: [f64; 3], probe: &Probe) -> (Vec<(EntityId, Met)>, bool) {
    sim.overlap(probe, upright(at), EVERYWHERE).unwrap()
}

fn ids(found: &[(EntityId, Met)]) -> Vec<EntityId> {
    found.iter().map(|(id, _)| *id).collect()
}

/// Steps until the body sleeps, at most `ticks`.
fn asleep(sim: &mut Sim, id: EntityId, ticks: u32) {
    for _ in 0..ticks {
        sim.step(1);
        if sim.rigid_body(id).is_some_and(|rigid| rigid.sleeping) {
            return;
        }
    }
    panic!("the body never sleeps: {:?}", sim.rigid_body(id));
}

// ---------------------------------------------------------------------------------------------
// Rays and sweeps: closed forms

#[test]
fn a_ray_down_onto_a_resting_crate_hits_its_top_at_the_known_height() {
    let mut world = flat_world(0.0);
    let crate_id = crate_at(&mut world, "Crate", 20.0, 0.0, 0.5);
    let mut sim = Sim::new(world).unwrap();
    asleep(&mut sim, crate_id, 600);
    // It settled a few millimetres off where it landed; its base is on the ground.
    let base = pos(&sim, crate_id)[1];
    assert!(near(base, 0.0, 1.0e-3), "{base}");
    let hit = sim
        .raycast_moving([0.2, 5.0, 0.1], [0.0, -1.0, 0.0], 100.0, EVERYWHERE)
        .unwrap();
    assert_eq!(hit.met, Met::Body(crate_id));
    assert!(near(hit.at, 5.0 - 1.0, 5.0e-3), "{hit:?}");
    assert!(near(hit.point[1], 1.0, 1.0e-3), "{hit:?}");
    assert!(
        hit.point
            .iter()
            .zip([0.2, hit.point[1], 0.1])
            .all(|(g, w)| near(*g, w, 5.0e-3)),
        "{hit:?}"
    );
    assert_vec(hit.normal, [0.0, 1.0, 0.0]);
    assert!(!hit.inside);
    // Its side, met from the east: the face at x = 0.5, 4.5 m from where the ray starts.
    let hit = sim
        .raycast_moving([5.0, base + 0.5, 0.0], [-1.0, 0.0, 0.0], 100.0, EVERYWHERE)
        .unwrap();
    assert_eq!(hit.met, Met::Body(crate_id));
    assert!(near(hit.at, 4.5, 5.0e-3), "{hit:?}");
    assert_vec(hit.normal, [1.0, 0.0, 0.0]);
    // Past it, and above it: nothing. The terrain and the solids are not this ray's (the
    // document's ray answers for them), so a ray down beside the crate meets nothing.
    assert!(
        sim.raycast_moving([3.0, 5.0, 0.0], [0.0, -1.0, 0.0], 100.0, EVERYWHERE)
            .is_none()
    );
    assert!(
        sim.raycast_moving([0.0, 5.0, 0.0], [0.0, 1.0, 0.0], 100.0, EVERYWHERE)
            .is_none()
    );
    // Moved between two steps, it is asked where it is now.
    sim.teleport_body(crate_id, Some([30.0, 0.0, 0.0]), None)
        .unwrap();
    let hit = sim
        .raycast_moving([30.2, 5.0, 0.1], [0.0, -1.0, 0.0], 100.0, EVERYWHERE)
        .unwrap();
    assert_eq!(hit.met, Met::Body(crate_id));
    assert!(near(hit.at, 4.0, 1.0e-6), "{hit:?}");
}

#[test]
fn a_sphere_cast_onto_a_wall_touches_when_its_centre_is_the_radius_away() {
    let mut world = flat_world(0.0);
    // A wall 8 m long, 3 m high and 0.4 m thick, its south face at z = 2.8.
    let wall = add_shape(
        &mut world,
        ShapeKind::Box,
        [8.0, 3.0, 0.4],
        [0.0, 0.0, 3.0],
        0.0,
        true,
    );
    let sim = Sim::new(world).unwrap();
    // A world nobody moves in: the physics holds no collider yet, the document answers.
    assert_eq!(sim.physics().kind(wall), None);
    let hit = sweep(&sim, [0.0, 1.0, 0.0], [0.0, 1.0, 3.0], &sphere(0.3)).unwrap();
    assert_eq!(hit.met, Met::Solid(wall));
    // The centre is 0.3 m from the face at z = 2.5: 2.5 m of the 3 m way.
    assert!(near(hit.at, 2.5 / 3.0, 1.0e-6), "{hit:?}");
    assert!(near(hit.point[2], 2.8, 1.0e-5), "{hit:?}");
    assert!(near(hit.point[1], 1.0, 1.0e-5), "{hit:?}");
    assert_vec(hit.normal, [0.0, 0.0, -1.0]);
    assert!(!hit.inside);
    // Short of it: nothing.
    assert!(sweep(&sim, [0.0, 1.0, 0.0], [0.0, 1.0, 2.4], &sphere(0.3)).is_none());
    // Started inside the wall: met at once, where it stands.
    let hit = sweep(&sim, [0.0, 1.0, 3.0], [0.0, 1.0, 8.0], &sphere(0.3)).unwrap();
    assert_eq!(hit.met, Met::Solid(wall));
    assert!(hit.inside && hit.at == 0.0, "{hit:?}");
    assert_vec(hit.point, [0.0, 1.0, 3.0]);
    assert_vec(hit.normal, [0.0, 0.0, -1.0]);
    // Over the wall: the ground, met where its surface is.
    let hit = sweep(&sim, [0.0, 5.0, 0.0], [0.0, -5.0, 0.0], &sphere(0.5)).unwrap();
    assert_eq!(hit.met, Met::Terrain);
    assert!(near(hit.at, 0.45, 1.0e-6), "{hit:?}");
    assert_vec(hit.point, [0.0, 0.0, 0.0]);
    assert_vec(hit.normal, [0.0, 1.0, 0.0]);
    // The same answers in a world something moves in, where the physics holds the wall.
    let mut world = sim.into_world();
    crate_at(&mut world, "Crate", 20.0, 30.0, 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    assert_eq!(sim.physics().kind(wall), Some(Kind::Fixed));
    let hit = sweep(&sim, [0.0, 1.0, 0.0], [0.0, 1.0, 3.0], &sphere(0.3)).unwrap();
    assert_eq!(hit.met, Met::Solid(wall));
    assert!(near(hit.at, 2.5 / 3.0, 1.0e-6), "{hit:?}");
    assert!(sweep(&sim, [0.0, 1.0, 0.0], [0.0, 1.0, 2.4], &sphere(0.3)).is_none());
    let hit = sweep(&sim, [0.0, 1.0, 3.0], [0.0, 1.0, 8.0], &sphere(0.3)).unwrap();
    assert!(hit.inside && hit.at == 0.0, "{hit:?}");
}

#[test]
fn a_turned_shape_is_swept_as_it_is_turned() {
    let mut world = flat_world(0.0);
    let wall = add_shape(
        &mut world,
        ShapeKind::Box,
        [8.0, 3.0, 0.4],
        [0.0, 0.0, 3.0],
        0.0,
        true,
    );
    let sim = Sim::new(world).unwrap();
    // A box 1 m wide and 4 m long in z: its front is 2 m ahead of its centre, so it touches
    // the wall's north face at z = 3.2 when the centre is at 5.2: 4.8 m of the 10 m way.
    let long = Probe::Box {
        half: [0.5, 0.5, 2.0],
    };
    let hit = sim
        .shape_cast(
            &long,
            upright([0.0, 1.0, 10.0]),
            [0.0, 1.0, 0.0],
            EVERYWHERE,
        )
        .unwrap();
    let hit = hit.unwrap();
    assert_eq!(hit.met, Met::Solid(wall));
    assert!(near(hit.at, 0.48, 1.0e-6), "{hit:?}");
    assert!(near(hit.point[2], 3.2, 1.0e-5), "{hit:?}");
    // Turned a quarter: its short side leads, 0.5 m ahead of the centre: 3.7 m from where
    // it touches.
    let quarter = 2.0f64.sqrt() / 2.0;
    let turned = gamecraft_sim::Pose {
        position: [0.0, 1.0, 10.0],
        rotation: [0.0, quarter, 0.0, quarter],
    };
    let hit = sim
        .shape_cast(&long, turned, [0.0, 1.0, 0.0], EVERYWHERE)
        .unwrap();
    let hit = hit.unwrap();
    assert_eq!(hit.met, Met::Solid(wall));
    assert!(near(hit.at, 0.63, 1.0e-6), "{hit:?}");
    assert_vec(hit.normal, [0.0, 0.0, 1.0]);
}

#[test]
fn a_sweep_and_an_overlap_meet_a_character() {
    let mut world = flat_world(0.0);
    let hero = add_character(&mut world, [10.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    // Before the first step and after it alike: the capsule is where the character stands.
    for stepped in [false, true] {
        if stepped {
            sim.step(30);
        }
        let hit = sweep(&sim, [10.0, 1.2, 5.0], [10.0, 1.2, -5.0], &sphere(0.25)).unwrap();
        assert_eq!(hit.met, Met::Character(hero));
        // The capsule's radius is 0.3: the sphere touches it at 0.55 from the axis.
        assert!(near(hit.at, (5.0 - 0.55) / 10.0, 1.0e-5), "{hit:?}");
        assert!(near(hit.point[2], 0.3, 1.0e-5), "{hit:?}");
        assert_vec(hit.normal, [0.0, 0.0, 1.0]);
        let ray = sim
            .raycast_moving([10.0, 1.2, 5.0], [0.0, 0.0, -1.0], 100.0, EVERYWHERE)
            .unwrap();
        assert_eq!(ray.met, Met::Character(hero));
        assert!(near(ray.at, 4.7, 1.0e-6), "{ray:?}");
        let (found, terrain) = overlap(&sim, [10.0, 1.2, 0.0], &sphere(0.1));
        assert_eq!(ids(&found), vec![hero]);
        assert!(!terrain);
        assert_eq!(found[0].1, Met::Character(hero));
    }
}

// ---------------------------------------------------------------------------------------------
// Overlaps and contacts

#[test]
fn an_overlap_of_a_box_around_three_crates_lists_them_by_id() {
    let mut world = flat_world(0.0);
    let first = crate_at(&mut world, "First", 20.0, -2.0, 0.0);
    let second = crate_at(&mut world, "Second", 20.0, 0.0, 0.0);
    let third = crate_at(&mut world, "Third", 20.0, 2.0, 0.0);
    let far = crate_at(&mut world, "Far", 20.0, 5.5, 0.0);
    let hero = add_character(&mut world, [4.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.step(120);
    // 6 m by 0.8 m by 0.8 m around the middle crate's centre: the three, not the fourth.
    let probe = Probe::Box {
        half: [3.0, 0.4, 0.4],
    };
    let (found, terrain) = overlap(&sim, [0.0, 0.5, 0.0], &probe);
    assert_eq!(ids(&found), vec![first, second, third]);
    assert!(
        found.iter().all(|(_, met)| matches!(met, Met::Body(_))),
        "{found:?}"
    );
    assert!(!terrain);
    // Into the ground too: said so, once.
    let probe = Probe::Box {
        half: [3.0, 0.6, 0.4],
    };
    let (found, terrain) = overlap(&sim, [0.0, 0.5, 0.0], &probe);
    assert_eq!(ids(&found), vec![first, second, third]);
    assert!(terrain);
    // A body and a character in the same box, each once, in id order.
    let (found, _) = overlap(
        &sim,
        [4.75, 0.5, 0.0],
        &Probe::Box {
            half: [1.25, 0.5, 1.5],
        },
    );
    assert_eq!(ids(&found), vec![far, hero]);
    assert!(matches!(found[1].1, Met::Character(id) if id == hero));
    // Nothing there.
    let (found, terrain) = overlap(&sim, [-20.0, 3.0, 0.0], &sphere(0.5));
    assert_eq!((found.len(), terrain), (0, false));
    // An error for what is no shape.
    assert!(
        sim.overlap(&sphere(0.0), upright([0.0, 1.0, 0.0]), EVERYWHERE)
            .is_err()
    );
    let there = upright([f64::NAN, 1.0, 0.0]);
    assert!(sim.overlap(&sphere(0.5), there, EVERYWHERE).is_err());
}

#[test]
fn contacts_of_a_crate_on_the_ground_give_an_up_normal_and_the_impulse_of_its_weight() {
    let mut world = flat_world(0.0);
    let crate_id = crate_at(&mut world, "Crate", 20.0, 0.0, 0.5);
    let hero = add_character(&mut world, [5.0, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    // In the air: nothing.
    assert_eq!(sim.contacts(crate_id).unwrap().len(), 0);
    asleep(&mut sim, crate_id, 600);
    let contacts = sim.contacts(crate_id).unwrap();
    assert_eq!(contacts.len(), 1, "{contacts:?}");
    let contact = contacts[0];
    assert_eq!(contact.other, None, "the terrain");
    // The ground pushes the crate up: the normal within a degree of up.
    let up = contact.normal[1];
    assert!(up > 0.99985, "{contact:?}");
    // The impulse: about the weight over one step (it came to rest in the step before).
    let weight = 20.0 * gamecraft_sim::GRAVITY_MPS2 * DT;
    assert!(
        contact.impulse_ns > 0.5 * weight && contact.impulse_ns < 2.0 * weight,
        "{contact:?}: the weight over a step is {weight}"
    );
    assert!(contact.depth_m < 1.0e-3, "{contact:?}");
    assert!(near(contact.point[1], 0.0, 1.0e-3), "{contact:?}");
    // Not a body: an error that says what it is for.
    let err = sim.contacts(hero).unwrap_err().to_string();
    assert!(err.contains("is not a rigid body"), "{err}");
}

#[test]
fn contacts_are_sorted_and_the_same_from_one_run_to_the_next() {
    let run = |ticks: u32| {
        let mut world = flat_world(0.0);
        let ground = crate_at(&mut world, "Ground", 20.0, 0.0, 0.0);
        let top = crate_at(&mut world, "Top", 10.0, 0.0, 1.5);
        let beside = crate_at(&mut world, "Beside", 20.0, 1.5, 0.0);
        let mut sim = Sim::new(world).unwrap();
        sim.step(ticks);
        (
            ground,
            top,
            beside,
            sim.contacts(ground).unwrap(),
            sim.contacts(top).unwrap(),
            sim.contacts(beside).unwrap(),
            sim.state_hash(),
        )
    };
    let (ground, top, _beside, under, above, aside, hash) = run(240);
    let (_, _, _, under2, above2, aside2, hash2) = run(240);
    assert_eq!(hash, hash2);
    assert_eq!(under, under2);
    assert_eq!(above, above2);
    assert_eq!(aside, aside2);
    // The crate on the ground touches the ground and the one on top of it: by id, the
    // terrain last.
    let others: Vec<Option<EntityId>> = under.iter().map(|c| c.other).collect();
    assert_eq!(others, vec![Some(top), None], "{under:?}");
    // The one on top pushes it down, the ground pushes it up, with the impulse of its weight
    // and that of the crate over a step.
    let (on_top, on_ground) = (under[0], under[1]);
    assert!(on_top.normal[1] < -0.999, "{under:?}");
    assert!(near(on_top.point[1], 1.0, 1.0e-3), "{under:?}");
    assert!(on_ground.normal[1] > 0.999, "{under:?}");
    let weight = 30.0 * gamecraft_sim::GRAVITY_MPS2 * DT;
    assert!(
        on_ground.impulse_ns > 0.5 * weight && on_ground.impulse_ns < 2.0 * weight,
        "{under:?}: the weight over a step is {weight}"
    );
    assert!(
        on_top.impulse_ns > 0.5 * weight / 3.0 && on_top.impulse_ns < 2.0 * weight / 3.0,
        "{under:?}: the crate over a step is {}",
        weight / 3.0
    );
    // The one on top: only the crate under it, pushing it up.
    assert_eq!(above.len(), 1, "{above:?}");
    assert_eq!(above[0].other, Some(ground));
    assert!(near(above[0].point[1], 1.0, 1.0e-3), "{above:?}");
    assert!(above[0].normal[1] > 0.999, "{above:?}");
    // The one beside it touches only the ground: pushed up.
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(aside[0].other, None, "{aside:?}");
    assert!(aside[0].normal[1] > 0.999, "{aside:?}");
}

// ---------------------------------------------------------------------------------------------
// Layers

fn falling_crate_onto_another(with: Option<&str>) -> (Sim, EntityId, EntityId) {
    let mut world = layered(flat_world(0.0));
    // On `a`, letting `b` through: whether they meet is up to the crate that falls.
    let under = body_box(
        &mut world,
        "Under",
        [1.0; 3],
        [0.0, 0.0, 0.0],
        Body::of_mass(50.0),
        on("a", &["a", "b"]),
    );
    let over = body_box(
        &mut world,
        "Over",
        [1.0; 3],
        [0.0, 1.5, 0.0],
        Body::of_mass(10.0),
        Some(Collision {
            layer: Some("b".to_string()),
            collides_with: with.map(|w| vec![w.to_string()]),
        }),
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(300);
    (sim, under, over)
}

#[test]
fn two_colliders_meet_only_when_each_lets_the_other_through() {
    // `b` does not let `a` through: the crate falls through the other and lands on the
    // ground, although `a` would let `b` through.
    let (sim, _under, over) = falling_crate_onto_another(Some("b"));
    assert!(
        near(pos(&sim, over)[1], 0.0, 1.0e-3),
        "{:?}",
        pos(&sim, over)
    );
    assert!(
        sim.contacts(over)
            .unwrap()
            .iter()
            .all(|c| c.other.is_none()),
        "{:?}",
        sim.contacts(over).unwrap()
    );
    // `b` lets `a` through too: it comes to rest on the other crate.
    let (sim, under, over) = falling_crate_onto_another(Some("a"));
    assert!(
        near(pos(&sim, over)[1], 1.0, 1.0e-3),
        "{:?}",
        pos(&sim, over)
    );
    let contacts = sim.contacts(over).unwrap();
    assert_eq!(contacts.len(), 1, "{contacts:?}");
    assert_eq!(contacts[0].other, Some(under));
    // Without a `collides_with` it collides with every layer: on top as well.
    let (sim, _under, over) = falling_crate_onto_another(None);
    assert!(
        near(pos(&sim, over)[1], 1.0, 1.0e-3),
        "{:?}",
        pos(&sim, over)
    );
}

#[test]
fn a_ray_filtered_to_a_layer_skips_the_rest() {
    let mut world = layered(flat_world(0.0));
    let east = body_box(
        &mut world,
        "East",
        [1.0; 3],
        [0.0, 0.0, 0.0],
        Body::of_mass(20.0),
        on("a", &["a", "b", "default"]),
    );
    let west = body_box(
        &mut world,
        "West",
        [1.0; 3],
        [-3.0, 0.0, 0.0],
        Body::of_mass(20.0),
        on("b", &["a", "b", "default"]),
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(60);
    let from = [-8.0, 0.5, 0.0];
    let ray = |sim: &Sim, layers: Option<&[&str]>| {
        let groups = match layers {
            None => EVERYWHERE,
            Some(names) => looking_at(sim, names),
        };
        sim.raycast_moving(from, [1.0, 0.0, 0.0], 100.0, groups)
            .unwrap()
    };
    // Every layer: the west crate first, its face at x = -3.5.
    assert_eq!(ray(&sim, None).met, Met::Body(west));
    assert!(near(ray(&sim, None).at, 4.5, 5.0e-3));
    // Only `a`: the west crate is skipped, the east one is met.
    let hit = ray(&sim, Some(&["a"]));
    assert_eq!(hit.met, Met::Body(east));
    assert!(near(hit.at, 7.5, 5.0e-3), "{hit:?}");
    assert_eq!(ray(&sim, Some(&["b"])).met, Met::Body(west));
    assert!(
        sim.raycast_moving(from, [1.0, 0.0, 0.0], 100.0, looking_at(&sim, &["default"]))
            .is_none()
    );
    // The same for a sweep and an overlap.
    let hit = sim
        .shape_cast(
            &sphere(0.25),
            upright([-8.0, 0.5, 0.0]),
            [8.0, 0.5, 0.0],
            looking_at(&sim, &["a"]),
        )
        .unwrap();
    assert_eq!(hit.unwrap().met, Met::Body(east));
    let (found, _) = sim
        .overlap(
            &Probe::Box {
                half: [4.0, 0.4, 0.4],
            },
            upright([-1.5, 0.5, 0.0]),
            looking_at(&sim, &["b"]),
        )
        .unwrap();
    assert_eq!(ids(&found), vec![west]);
    // A layer the world does not have: an error naming it.
    let names = vec!["nope".to_string()];
    let err = query_groups(sim.layers(), Some(&names))
        .unwrap_err()
        .to_string();
    assert!(err.contains("nope") && err.contains("a, b"), "{err}");
    assert!(query_groups(sim.layers(), Some(&[])).is_err());
}

#[test]
fn a_character_meets_a_body_only_when_their_layers_let_each_other_through() {
    let walk_east = |world: World| {
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        let hero = sim
            .world()
            .entities()
            .find(|entity| entity.character().is_some())
            .map(|entity| entity.id)
            .unwrap();
        let crate_id = sim
            .world()
            .entities()
            .find(|entity| entity.body().is_some())
            .map(|entity| entity.id)
            .unwrap();
        sim.set_input(hero, walk(270.0)).unwrap();
        sim.step(480);
        (pos(&sim, hero)[0], pos(&sim, crate_id)[0])
    };
    // The crate lets `default` through, where the character is: it is pushed along.
    let mut world = layered(flat_world(0.0));
    add_character(&mut world, [-2.0, 0.0, 0.0]);
    body_box(
        &mut world,
        "Crate",
        [1.0; 3],
        [0.0, 0.0, 0.0],
        Body::of_mass(20.0),
        on("a", &["a", "default"]),
    );
    let (x, crate_x) = walk_east(world);
    // The crate slides on ahead of the walk; the character followed it well past where it
    // stood.
    assert!(
        x > 0.5 && crate_x > 1.0,
        "the character pushes the crate: hero at {x}, crate at {crate_x}"
    );
    // The crate lets `a` and `b` through, not `default`, where a character without a layer
    // is: the character walks through it, and it stays.
    let mut world = layered(flat_world(0.0));
    add_character(&mut world, [-2.0, 0.0, 0.0]);
    body_box(
        &mut world,
        "Crate",
        [1.0; 3],
        [0.0, 0.0, 0.0],
        Body::of_mass(20.0),
        on("a", &["a", "b"]),
    );
    let (x, crate_x) = walk_east(world);
    assert!(
        x > 3.0 && near(crate_x, 0.0, 1.0e-3),
        "the character walked through the crate: hero at {x}, crate at {crate_x}"
    );
    // A character on a layer the crate does not let through, whatever its own layers.
    let mut world = layered(flat_world(0.0));
    world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [-2.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Collision(on("b", &["a", "b", "default"]).unwrap()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    body_box(
        &mut world,
        "Crate",
        [1.0; 3],
        [0.0, 0.0, 0.0],
        Body::of_mass(20.0),
        on("a", &["a"]),
    );
    let (x, crate_x) = walk_east(world);
    assert!(
        x > 3.0 && near(crate_x, 0.0, 1.0e-3),
        "the character walked through the crate: hero at {x}, crate at {crate_x}"
    );
    // And one whose own layers leave the crate out, though the crate lets it through.
    let mut world = layered(flat_world(0.0));
    world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [-2.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Collision(on("b", &["b"]).unwrap()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    body_box(
        &mut world,
        "Crate",
        [1.0; 3],
        [0.0, 0.0, 0.0],
        Body::of_mass(20.0),
        on("a", &["a", "b", "default"]),
    );
    let (x, crate_x) = walk_east(world);
    assert!(
        x > 3.0 && near(crate_x, 0.0, 1.0e-3),
        "the character walked through the crate: hero at {x}, crate at {crate_x}"
    );
}

#[test]
fn layers_enter_the_hash_only_where_they_are_set() {
    let hashes = |table: bool, collision: Option<Collision>| {
        let mut world = flat_world(0.0);
        if table {
            world.physics = Some(Layers::of(&["a", "b"]));
        }
        let crate_id = crate_at(&mut world, "Crate", 20.0, 0.0, 0.5);
        if let Some(collision) = collision {
            world
                .entity_mut(crate_id)
                .unwrap()
                .set_component(Component::Collision(collision));
        }
        let mut sim = Sim::new(world).unwrap();
        let start = sim.state_hash();
        sim.step(120);
        (start, sim.state_hash())
    };
    let plain = hashes(false, None);
    let again = hashes(false, None);
    assert_eq!(plain, again, "the same world, the same hashes");
    // The table alone is document data, in the running world's text like the triggers: the
    // world is another one, and hashes as such, at rest and after it stepped.
    let tabled = hashes(true, None);
    assert_ne!(tabled.0, plain.0);
    assert_ne!(tabled.1, plain.1);
    // A layer on the crate: again, with the table and without it (`default` needs none).
    assert_ne!(hashes(false, Some(just("default").unwrap())).0, plain.0);
    assert_ne!(hashes(true, Some(just("a").unwrap())).1, plain.1);
}

#[test]
fn a_take_over_that_changes_the_layers_re_layers_the_colliders() {
    let (mut sim, under, over) = falling_crate_onto_another(Some("a"));
    assert!(
        near(pos(&sim, over)[1], 1.0, 1.0e-3),
        "{:?}",
        pos(&sim, over)
    );
    // A game master gives the world a new table, in which the crate on top ignores the one
    // below: it falls through.
    let mut world = sim.world().clone();
    world.physics = Some(Layers::of(&["x", "y"]));
    world
        .entity_mut(under)
        .unwrap()
        .set_component(Component::Collision(on("x", &["x"]).unwrap()));
    world
        .entity_mut(over)
        .unwrap()
        .set_component(Component::Collision(on("y", &["y"]).unwrap()));
    sim.replace_world(world).unwrap();
    assert_eq!(sim.layers().names(), ["default", "x", "y"]);
    sim.step(300);
    assert!(
        near(pos(&sim, over)[1], 0.0, 2.0e-3),
        "the crate fell through: {:?}",
        pos(&sim, over)
    );
}

// ---------------------------------------------------------------------------------------------
// Events and hostile input

/// A `hit` event: the tick, who, the target, the normal, the impulse, the depth and the
/// point.
type Hit = (
    u64,
    EntityId,
    Option<EntityId>,
    [f64; 3],
    f64,
    f64,
    [f64; 3],
);

/// The `hit` events of the next `ticks`.
fn hits_of(sim: &mut Sim, ticks: u32) -> Vec<Hit> {
    let mut hits = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        for event in sim.take_events() {
            if let EventKind::BodyHit {
                who,
                target,
                normal,
                impulse_ns,
                depth_m,
                point,
            } = event.kind
            {
                hits.push((event.tick, who, target, normal, impulse_ns, depth_m, point));
            }
        }
    }
    hits
}

#[test]
fn a_body_that_asks_for_events_raises_a_hit_when_a_contact_begins() {
    let fallen = |events: bool, above: Option<f64>| {
        let mut world = flat_world(0.0);
        let mut body = Body::of_mass(20.0);
        body.events = events;
        body.events_above_impulse_ns = above;
        let crate_id = body_box(&mut world, "Crate", [1.0; 3], [0.0, 5.0, 0.0], body, None);
        let mut sim = Sim::new(world).unwrap();
        (crate_id, hits_of(&mut sim, 240))
    };
    let (crate_id, hits) = fallen(true, None);
    // Once: the tick it lands. The crate of 20 kg fell 5 m: the impulse is about its mass
    // times the speed it landed with, well over the 50 N.s a body asks for by default.
    assert_eq!(hits.len(), 1, "{hits:?}");
    let (tick, who, target, normal, impulse_ns, depth_m, point) = hits[0];
    assert_eq!((who, target), (crate_id, None));
    assert!(normal[1] > 0.999, "{hits:?}");
    assert!(depth_m > 0.0 && depth_m < 0.2, "{hits:?}");
    assert!(near(point[1], 0.0, 0.1), "{hits:?}");
    let speed = (2.0 * gamecraft_sim::GRAVITY_MPS2 * 5.0f64).sqrt();
    assert!(
        impulse_ns > 0.8 * 20.0 * speed && impulse_ns < 1.5 * 20.0 * speed,
        "{impulse_ns} against {}",
        20.0 * speed
    );
    // It landed after about a second.
    assert!((50..70).contains(&tick), "{hits:?}");
    // Resting on the ground is not a new contact, and its impulse is far below the bar anyway.
    let (_, none) = fallen(false, None);
    assert!(none.is_empty(), "{none:?}");
    let (_, none) = fallen(true, Some(1.0e6));
    assert!(none.is_empty(), "{none:?}");
    // One body that asks, one that does not, touching each other: one event, for the one that
    // asks, naming the other.
    let mut world = flat_world(0.0);
    let under = body_box(
        &mut world,
        "Under",
        [1.0; 3],
        [0.0, 0.0, 0.0],
        Body::of_mass(50.0),
        None,
    );
    let mut body = Body::of_mass(10.0);
    body.events = true;
    body.events_above_impulse_ns = Some(0.0);
    let top = body_box(&mut world, "Top", [1.0; 3], [0.0, 1.5, 0.0], body, None);
    let mut sim = Sim::new(world).unwrap();
    let hits = hits_of(&mut sim, 240);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!((hits[0].1, hits[0].2), (top, Some(under)), "{hits:?}");
    // The crate under it pushes the one on top up, with the impulse of its landing.
    assert!(hits[0].3[1] > 0.999, "{hits:?}");
    assert!(
        hits[0].4 > 10.0 * (2.0 * gamecraft_sim::GRAVITY_MPS2 * 0.5f64).sqrt() * 0.8,
        "{hits:?}"
    );
}

#[test]
fn hostile_queries_are_refused() {
    let mut world = flat_world(0.0);
    let crate_id = crate_at(&mut world, "Crate", 20.0, 0.0, 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    // Shapes without a size.
    for probe in [
        Probe::Box {
            half: [0.0, 1.0, 1.0],
        },
        Probe::Box {
            half: [1.0, f64::INFINITY, 1.0],
        },
        Probe::Box {
            half: [1.0, -1.0, 1.0],
        },
        Probe::Ball { radius: 0.0 },
        Probe::Ball { radius: f64::NAN },
        Probe::Capsule {
            half_height: 1.0,
            radius: 0.0,
        },
    ] {
        assert!(
            sim.shape_cast(
                &probe,
                upright([0.0, 1.0, 5.0]),
                [0.0, 1.0, 0.0],
                EVERYWHERE
            )
            .is_err()
        );
        assert!(
            sim.overlap(&probe, upright([0.0, 1.0, 5.0]), EVERYWHERE)
                .is_err()
        );
    }
    // Places and ways that are nowhere.
    let probe = sphere(0.25);
    assert!(
        sim.shape_cast(
            &probe,
            upright([0.0, 1.0, 5.0]),
            [0.0, 1.0, 5.0],
            EVERYWHERE
        )
        .is_err()
    );
    assert!(
        sim.shape_cast(
            &probe,
            upright([0.0, 1.0, 5.0]),
            [0.0, f64::NAN, 0.0],
            EVERYWHERE
        )
        .is_err()
    );
    assert!(
        sim.shape_cast(
            &probe,
            upright([f64::NEG_INFINITY, 1.0, 5.0]),
            [0.0, 1.0, 0.0],
            EVERYWHERE
        )
        .is_err()
    );
    assert!(
        sim.overlap(&probe, upright([0.0, f64::INFINITY, 0.0]), EVERYWHERE)
            .is_err()
    );
    let turned = gamecraft_sim::Pose {
        position: [0.0, 1.0, 5.0],
        rotation: [0.0, 0.0, 0.0, 2.0],
    };
    assert!(
        sim.shape_cast(&probe, turned, [0.0, 1.0, 0.0], EVERYWHERE)
            .is_err()
    );
    assert!(
        sim.shape_cast(
            &probe,
            upright([1.0e30, 1.0, 5.0]),
            [0.0, 1.0, 0.0],
            EVERYWHERE
        )
        .is_err()
    );
    // A ray of no direction, or a length that is nothing.
    assert!(
        sim.raycast_moving([0.0, 1.0, 5.0], [0.0, 0.0, 0.0], 100.0, EVERYWHERE)
            .is_none()
    );
    assert!(
        sim.raycast_moving([0.0, f64::NAN, 5.0], [0.0, 0.0, -1.0], 100.0, EVERYWHERE)
            .is_none()
    );
    assert!(
        sim.raycast_moving([0.0, 1.0, 5.0], [0.0, 0.0, -1.0], 0.0, EVERYWHERE)
            .is_none()
    );
    // Contacts of what is no body.
    assert!(sim.contacts(EntityId(9999)).is_err());
    assert!(sim.contacts(crate_id).is_ok());
    // Nothing of it moved the world.
    let _ = sim.state_hash();
}
