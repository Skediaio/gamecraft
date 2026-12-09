//! The `trimesh` collider of a model: the triangles of its collision meshes, handed over by
//! the host ([`World::set_model_meshes`]), are what a character, a ray, a projectile and a
//! body meet. The oracles of roadmap item 11: an L-shaped wall stops a character at its own
//! triangles and leaves its inner corner free, where the box around it blocked everything; a
//! shot through the empty quadrant of that box passes and one at a wall strikes it as what it
//! is made of; a bridge deck is walked on and under; a body lands on a deck; and a model with
//! a body is refused the collider.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{add_character, flat_world, pos, walk};
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim::{Event, EventKind, Groups, Met, Probe, Sim, ray};
use gamecraft_world::trimesh::MAX_MESH_TRIANGLES;
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Model, ModelBounds, ModelCollider, ModelMesh,
    ModelMeshes, Scale, TriMesh, World,
};
use std::collections::BTreeMap;

const RUIN: &str = "models/ruin.glb";
const BRIDGE: &str = "models/bridge.glb";
const ARCH: &str = "models/arch.glb";
const TOL: f64 = 1e-9;

/// The triangles of a quad `a b c d` in order round it, two.
fn quad(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    vec![[a, b, c], [a, c, d]]
}

/// An L-shaped wall 3 m high, drawn as two sides: one along x from 0 to 6 at z = 0, one
/// along z from 0 to 6 at x = 0. Its inner corner is the origin: everything with x > 0 and
/// z > 0 is free, and so is everything outside the L; the box around it is 6 by 6 m.
fn ruin_triangles() -> Vec<[[f64; 3]; 3]> {
    let (h, k) = (3.0, 6.0);
    let mut out = quad([0.0, 0.0, 0.0], [k, 0.0, 0.0], [k, h, 0.0], [0.0, h, 0.0]);
    out.extend(quad(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, k],
        [0.0, h, k],
        [0.0, h, 0.0],
    ));
    out
}

/// A bridge deck: a flat slab 2.5 m up, 6 m by 6 m, drawn as its top and its underside.
fn bridge_triangles() -> Vec<[[f64; 3]; 3]> {
    let (y, k) = (2.5, 6.0);
    let mut out = quad([0.0, y, 0.0], [k, y, 0.0], [k, y, k], [0.0, y, k]);
    out.extend(quad([0.0, y, 0.0], [0.0, y, k], [k, y, k], [k, y, 0.0]));
    out
}

/// An arch: a wall 6 m wide and 4 m high at z = 0 with an opening in its middle, 2 m wide
/// (x from 2 to 4), its sides straight up to 2 m and a half-circle of 1 m radius over them:
/// two piers, the band over the arch, and the two spandrels between the half-circle and the
/// band, each a fan of eight triangles from the corner above its pier.
fn arch_triangles() -> Vec<[[f64; 3]; 3]> {
    let z = 0.0;
    let mut out = quad([0.0, 0.0, z], [2.0, 0.0, z], [2.0, 4.0, z], [0.0, 4.0, z]);
    out.extend(quad(
        [4.0, 0.0, z],
        [6.0, 0.0, z],
        [6.0, 4.0, z],
        [4.0, 4.0, z],
    ));
    out.extend(quad(
        [2.0, 3.0, z],
        [4.0, 3.0, z],
        [4.0, 4.0, z],
        [2.0, 4.0, z],
    ));
    // A point of the half-circle about (3, 2): its top at 90 degrees, the left pier's top at
    // 180, the right pier's top at 0.
    let point = |deg: f64| {
        let rad = deg_to_rad(deg);
        [3.0 + rad.pcos(), 2.0 + rad.psin(), z]
    };
    for step in 0..8 {
        let (from, to) = (
            90.0 + 11.25 * f64::from(step),
            90.0 + 11.25 * f64::from(step + 1),
        );
        out.push([[2.0, 3.0, z], point(from), point(to)]);
    }
    for step in 0..8 {
        let (from, to) = (
            90.0 - 11.25 * f64::from(step),
            90.0 - 11.25 * f64::from(step + 1),
        );
        out.push([[4.0, 3.0, z], point(from), point(to)]);
    }
    out
}

/// The mesh of `triangles`: its corners and three indices per triangle.
fn mesh_of(triangles: &[[[f64; 3]; 3]]) -> TriMesh {
    TriMesh::new(
        triangles.iter().flatten().copied().collect(),
        (0..triangles.len() * 3).map(|i| i as u32).collect(),
    )
}

/// The meshes of both models as the host hands them over, with what they are made of.
fn meshes() -> BTreeMap<String, ModelMeshes> {
    BTreeMap::from([
        (
            RUIN.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "ruin_collider".into(),
                    material: Some("stone".into()),
                    mesh: mesh_of(&ruin_triangles()),
                }],
                notes: Vec::new(),
            },
        ),
        (
            BRIDGE.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "bridge_collider".into(),
                    material: None,
                    mesh: mesh_of(&bridge_triangles()),
                }],
                notes: Vec::new(),
            },
        ),
        (
            ARCH.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "Arch_collider".into(),
                    material: Some("brick".into()),
                    mesh: mesh_of(&arch_triangles()),
                }],
                notes: Vec::new(),
            },
        ),
    ])
}

/// The boxes the host measured for both models.
fn bounds() -> BTreeMap<String, ModelBounds> {
    BTreeMap::from([
        (
            RUIN.to_string(),
            ModelBounds {
                min: [0.0, 0.0, 0.0],
                max: [6.0, 3.0, 6.0],
            },
        ),
        (
            BRIDGE.to_string(),
            ModelBounds {
                min: [0.0, 2.5, 0.0],
                max: [6.0, 2.5, 6.0],
            },
        ),
        (
            ARCH.to_string(),
            ModelBounds {
                min: [0.0, 0.0, 0.0],
                max: [6.0, 4.0, 0.0],
            },
        ),
    ])
}

/// A model `asset` at `at`, turned by `yaw`, with `collider`, solid unless said otherwise.
fn with_model(
    world: &mut World,
    asset: &str,
    at: [f64; 3],
    yaw: f64,
    collider: ModelCollider,
    extra: Vec<Component>,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: asset.to_string(),
            position: at,
            rotation_y_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::ONE,
            components: {
                let mut components = vec![Component::Model(Model {
                    asset: asset.into(),
                    scale: 1.0,
                    solid: true,
                    collider,
                    visible: true,
                    lod_distances_m: None,
                    draw_distance_m: None,
                    attachments: Vec::new(),
                    wears: Vec::new(),
                    emissive: None,
                })];
                components.extend(extra);
                components
            },
            layer: None,
        })
        .unwrap()
}

/// A flat world with the bounds and the meshes of both models handed over.
fn measured() -> World {
    let mut world = flat_world(0.0);
    world.set_model_bounds(bounds());
    world.set_model_meshes(meshes());
    world
}

/// A sphere of `radius` with a body of 1 kg, its base at `at`.
fn ball(world: &mut World, at: [f64; 3], radius: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "ball".into(),
            position: [at[0], at[1] + radius, at[2]],
            components: vec![
                Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Sphere,
                    size: [2.0 * radius; 3],
                    ..gamecraft_world::Shape::default()
                }),
                Component::Body(Body::of_mass(1.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The pose of a shape standing upright, its centre at `at`.
fn upright(at: [f64; 3]) -> gamecraft_sim::Pose {
    gamecraft_sim::Pose {
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

/// A character walking `ticks` from `from` facing `yaw`: where it stops and its path.
fn walked(world: World, from: [f64; 3], yaw: f64, ticks: u32) -> ([f64; 3], Vec<[f64; 3]>) {
    let mut world = world;
    let id = add_character(&mut world, from);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.set_input(id, walk(yaw)).unwrap();
    let mut path = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        path.push(pos(&sim, id));
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    (pos(&sim, id), path)
}

#[test]
fn a_character_stops_at_the_triangles_of_an_l_and_its_inner_corner_is_free() {
    // North is -z. The L at (10, 0, 10): its north wall along x from 10 to 16 at z = 10,
    // its west wall along z from 10 to 16 at x = 10, and its free corner to the south-east
    // of (10, 10). Walking south at the north wall from 5 m away (a yaw of 180): the
    // character stops a radius from the wall, at z = 9.7, where the box around the L has
    // its north face too.
    let at = [10.0, 0.0, 10.0];
    let mut world = measured();
    with_model(
        &mut world,
        RUIN,
        at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let (end, _) = walked(world, [13.0, 0.0, 5.0], 180.0, 600);
    assert!(
        (end[0] - 13.0).abs() < 2e-3 && (end[2] - 9.7).abs() < 2e-3,
        "stopped at {end:?}"
    );
    assert!(end[1].abs() < TOL, "{end:?}");
    let mut world = measured();
    with_model(&mut world, RUIN, at, 0.0, ModelCollider::Box, Vec::new());
    let (end, _) = walked(world, [13.0, 0.0, 5.0], 180.0, 600);
    assert!((end[2] - 9.7).abs() < 2e-3, "the box stopped it at {end:?}");
    // Walking north-west into the inner corner from inside the L: the character goes on
    // until its circle rests against both walls, a radius from each; every step of the way
    // is in the quadrant the box called solid, where nothing could stand. With the box the
    // character is put out of that quadrant before it takes a step.
    let mut world = measured();
    with_model(
        &mut world,
        RUIN,
        at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let (end, path) = walked(world, [10.5, 0.0, 10.5], 45.0, 240);
    assert!(
        (end[0] - 10.3).abs() < 2e-3 && (end[2] - 10.3).abs() < 2e-3,
        "stopped at {end:?}, a radius from each wall is (10.3, 10.3)"
    );
    assert!(end[1].abs() < TOL, "{end:?}");
    for p in &path {
        assert!(p[0] > 10.0 && p[2] > 10.0, "left the free corner: {p:?}");
    }
    let mut boxed = measured();
    with_model(&mut boxed, RUIN, at, 0.0, ModelCollider::Box, Vec::new());
    let id = add_character(&mut boxed, [10.5, 0.0, 10.5]);
    let mut sim = Sim::new(boxed).unwrap();
    sim.set_input(id, walk(45.0)).unwrap();
    for _ in 0..240 {
        sim.step(1);
    }
    let end = pos(&sim, id);
    assert!(
        end[0] < 10.05 || end[2] < 10.05,
        "with the box the character stood inside the L's corner: {end:?}"
    );
    // Turned by a quarter, the L's walls lie along z at x = 10 (from z = 4 to 10) and along
    // x at z = 10: walking east (yaw 270) at the first stops at x = 9.7.
    let mut world = measured();
    with_model(
        &mut world,
        RUIN,
        at,
        90.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let (end, _) = walked(world, [5.0, 0.0, 7.0], 270.0, 600);
    assert!(
        (end[0] - 9.7).abs() < 2e-3 && (end[2] - 7.0).abs() < 2e-3,
        "stopped at {end:?}"
    );
}

#[test]
fn a_shot_through_the_free_quadrant_passes_and_one_at_a_wall_strikes_it_as_what_it_is_made_of() {
    let at = [10.0, 0.0, 10.0];
    let mut world = measured();
    let ruin = with_model(
        &mut world,
        RUIN,
        at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    // South at the north wall, a metre up: 5 m along, out of the wall and towards the ray.
    let found = ray::cast(
        &world,
        None,
        [13.0, 1.0, 5.0],
        [0.0, 0.0, 1.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the wall");
    assert_eq!(found.entity, Some(ruin));
    assert!((found.hit.distance_m - 5.0).abs() < 1e-9, "{found:?}");
    assert!(
        (found.hit.normal[2] + 1.0).abs() < 1e-9 && found.hit.normal[0].abs() < 1e-9,
        "{found:?}"
    );
    // North from behind the L, through 6 m of the free quadrant of the box: the first
    // triangle it meets is the north wall seen from behind, 7 m along, and the ray reports how thick the
    // L is there.
    let found = ray::cast(
        &world,
        None,
        [13.0, 1.0, 17.0],
        [0.0, 0.0, -1.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the wall through the free quadrant");
    assert!((found.hit.distance_m - 7.0).abs() < 1e-9, "{found:?}");
    // East through the free quadrant, inside the box: over nothing.
    assert!(
        ray::cast(
            &world,
            None,
            [13.0, 1.0, 13.0],
            [1.0, 0.0, 0.0],
            100.0,
            |_| false
        )
        .is_none(),
        "the ray met something in the free quadrant"
    );
    // West from the same place: the west wall at x = 10, 3 m along.
    let found = ray::cast(
        &world,
        None,
        [13.0, 1.0, 13.0],
        [-1.0, 0.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the west wall");
    assert!((found.hit.distance_m - 3.0).abs() < 1e-9, "{found:?}");
    // The same rays against the box: the one from behind is stopped at the box's south
    // face, a metre along, and the one inside starts in it.
    let mut boxed = measured();
    with_model(&mut boxed, RUIN, at, 0.0, ModelCollider::Box, Vec::new());
    let found = ray::cast(
        &boxed,
        None,
        [13.0, 1.0, 17.0],
        [0.0, 0.0, -1.0],
        100.0,
        |_| false,
    )
    .expect("the box stops the ray");
    assert!((found.hit.distance_m - 1.0).abs() < 1e-9, "{found:?}");
    let inside = ray::cast(
        &boxed,
        None,
        [13.0, 1.0, 13.0],
        [1.0, 0.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("inside the box");
    assert!(inside.hit.distance_m.abs() < 1e-9, "{inside:?}");
}

/// Fires one round from a gun at `at` with its muzzle `muzzle_m` up, facing `yaw`, and
/// steps `ticks`: every event.
fn shoot(world: World, at: [f64; 3], muzzle_m: f64, yaw: f64, ticks: u32) -> Vec<Event> {
    let mut world = world;
    let gun = world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: at,
            components: vec![Component::Launcher(gamecraft_world::Launcher {
                muzzle_height_m: muzzle_m,
                sound_range_m: 0.0,
                dispersion_mrad: 0.0,
                ..gamecraft_world::Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.fire(gun, Some(yaw), Some(0.0)).unwrap();
    let mut all = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        all.extend(sim.take_events());
    }
    all
}

#[test]
fn a_round_at_a_wall_strikes_it_as_stone_and_one_through_the_free_quadrant_passes() {
    let mut world = measured();
    let ruin = with_model(
        &mut world,
        RUIN,
        [10.0, 0.0, 10.0],
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    // A gun 6 m north of the north wall, its muzzle a metre up, firing south at it (a
    // yaw of 180).
    let events = shoot(world, [13.0, 0.0, 4.0], 1.0, 180.0, 4);
    let Some(hit) = events.iter().find(|e| e.kind.name() == "hit") else {
        panic!("the round struck nothing: {events:?}")
    };
    let EventKind::Hit {
        target,
        point,
        normal,
        material,
        ..
    } = &hit.kind
    else {
        panic!("not a hit: {hit:?}")
    };
    assert_eq!(*target, Some(ruin));
    for (got, want) in point.iter().zip([13.0, 1.0, 10.0]) {
        assert!((got - want).abs() < 2e-3, "{hit:?}");
    }
    for (got, want) in normal.iter().zip([0.0, 0.0, -1.0]) {
        assert!((got - want).abs() < 1e-6, "{hit:?}");
    }
    assert_eq!(material.as_deref(), Some("stone"), "{hit:?}");
    assert_eq!(hit.tick, 1, "{hit:?}");
    // A round east through the free quadrant, from inside the box: it strikes no entity.
    let mut world = measured();
    let ruin = with_model(
        &mut world,
        RUIN,
        [10.0, 0.0, 10.0],
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let events = shoot(world, [13.0, 0.0, 13.0], 1.0, 270.0, 240);
    assert!(
        !events
            .iter()
            .any(|e| e.kind.name() == "hit" && e.kind.target() == Some(ruin)),
        "the round struck the ruin through its free quadrant: {:?}",
        events
            .iter()
            .filter(|e| e.kind.name() == "hit")
            .collect::<Vec<_>>()
    );
    // With the box, a round fired at its face is stopped by it.
    let mut boxed = measured();
    let ruin = with_model(
        &mut boxed,
        RUIN,
        [10.0, 0.0, 10.0],
        0.0,
        ModelCollider::Box,
        Vec::new(),
    );
    let events = shoot(boxed, [13.0, 0.0, 4.0], 1.0, 180.0, 60);
    let hit = events
        .iter()
        .find(|e| e.kind.name() == "hit" && e.kind.target() == Some(ruin))
        .expect("the box stops the round");
    assert!(
        hit.tick <= 8,
        "the box is 6 m away at 800 m/s: {}",
        hit.tick
    );
}

#[test]
fn a_bridge_deck_is_walked_on_over_it_and_under_it() {
    let at = [20.0, 0.0, 20.0];
    let mut world = measured();
    with_model(
        &mut world,
        BRIDGE,
        at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    // On the deck: a character standing on it walks east across it and stays at its height.
    let (end, path) = walked(world, [21.0, 2.5, 23.0], 270.0, 60);
    assert!((end[1] - 2.5).abs() < TOL, "{end:?}");
    assert!(
        end[0] > 21.4 && end[0] < 25.9 && (end[2] - 23.0).abs() < 1e-6,
        "{end:?}"
    );
    assert!(path.iter().all(|p| (p[1] - 2.5).abs() < TOL), "{path:?}");
    // Under it: a character on the ground beneath walks where it will, at the ground, and
    // is never pushed out from under the deck.
    let mut world = measured();
    with_model(
        &mut world,
        BRIDGE,
        at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let (end, path) = walked(world.clone(), [21.0, 0.0, 23.0], 270.0, 60);
    assert!(end[1].abs() < TOL, "{end:?}");
    assert!(
        end[0] > 21.4 && end[0] < 25.9 && (end[2] - 23.0).abs() < 1e-6,
        "{end:?}"
    );
    assert!(path.iter().all(|p| p[1].abs() < TOL), "{path:?}");
    // A ray down onto the deck meets it where it is drawn; one up from under it too.
    let found = ray::cast(
        &world,
        None,
        [23.0, 6.0, 23.0],
        [0.0, -1.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the deck");
    assert!((found.hit.distance_m - 3.5).abs() < 1e-9, "{found:?}");
    assert!((found.hit.normal[1] - 1.0).abs() < 1e-9, "{found:?}");
    let found = ray::cast(
        &world,
        None,
        [23.0, 1.0, 23.0],
        [0.0, 1.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("the ray from under meets the deck");
    assert!((found.hit.distance_m - 1.5).abs() < 1e-9, "{found:?}");
    assert!((found.hit.normal[1] + 1.0).abs() < 1e-9, "{found:?}");
}

#[test]
fn a_body_lands_on_a_deck_and_a_model_with_a_body_is_refused_the_collider() {
    // A ball falling from 2 m above the deck rests on it.
    let mut world = measured();
    with_model(
        &mut world,
        BRIDGE,
        [20.0, 0.0, 20.0],
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let ball = ball(&mut world, [23.0, 2.5, 23.0], 0.2);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    let rest = sim.rigid_body(ball).expect("the ball is a body");
    // A body's position is where it stands: on the deck, at its height.
    assert!(
        (rest.position[1] - 2.5).abs() < 5e-3 && rest.sleeping,
        "{rest:?}"
    );
    assert!((rest.position[0] - 23.0).abs() < 0.05, "{rest:?}");
    // The deck itself as a body: the document refuses the collider on a model with a body,
    // naming the field, the collider and the one to take instead.
    let mut world = measured();
    let err = world
        .add_entity(EntityDraft {
            name: "deck".into(),
            position: [20.0, 3.0, 20.0],
            components: vec![
                Component::Model(Model {
                    asset: BRIDGE.into(),
                    solid: true,
                    collider: ModelCollider::Trimesh,
                    ..Model::of(BRIDGE)
                }),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .err()
        .map(|e| e.to_string())
        .expect("a body of a trimesh model is refused");
    assert!(
        err.contains("model.collider")
            && err.contains("trimesh")
            && err.contains("`convex`")
            && err.contains("body"),
        "{err}"
    );
}

#[test]
fn a_ball_driven_at_the_wall_of_an_l_is_held_a_radius_from_it_and_a_swept_ball_meets_it() {
    let ruin_at = [10.0, 0.0, 10.0];
    let mut world = measured();
    let ruin = with_model(
        &mut world,
        RUIN,
        ruin_at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    // A ball a fifth of a metre in radius, on the ground a metre south of the L's north
    // wall, driven north at a metre a second, its turn taken with it each tick (it slides):
    // the wall's triangles hold it on its side, a radius from the wall, for as long as it is
    // pushed. Let go, it stays there and goes to sleep. Where the box around the L was solid,
    // so nothing could lie. (A ball sent into the L's corner at an angle is no oracle: the
    // turn the walls leave in it rolls it away along one of them, and nothing stops a roll.)
    let ball = ball(&mut world, [13.0, 0.0, 11.0], 0.2);
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..120 {
        sim.set_body_velocity(ball, [0.0, 0.0, -1.0], [0.0; 3])
            .unwrap();
        sim.step(1);
        let now = sim.rigid_body(ball).expect("the ball is a body");
        assert!(
            now.centre_of_mass[2] >= 10.2 - 0.01,
            "through the wall: {now:?}"
        );
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.step(120);
    let rest = sim.rigid_body(ball).expect("the ball is a body");
    assert!(
        (rest.centre_of_mass[0] - 13.0).abs() <= 1e-3
            && (rest.centre_of_mass[1] - 0.2).abs() <= 0.01
            && (rest.centre_of_mass[2] - 10.2).abs() <= 0.01,
        "not held a radius from the wall: {rest:?}"
    );
    assert!(rest.sleeping, "{rest:?}");
    // A ball swept from 5 m north of the north wall to 5 m south of it, a metre up, meets
    // the wall where its triangles are: its surface on the wall a fifth of the way in from
    // its far end, out of the wall and towards it.
    let probe = Probe::Ball { radius: 0.2 };
    let hit = sim
        .shape_cast(
            &probe,
            upright([13.0, 1.0, 5.0]),
            [13.0, 1.0, 15.0],
            Groups::EVERYWHERE,
        )
        .unwrap()
        .expect("the sweep meets the wall");
    assert_eq!(hit.met, Met::Solid(ruin), "{hit:?}");
    assert!(!hit.inside && (hit.at - 0.48).abs() < 1e-9, "{hit:?}");
    for (got, want) in hit.point.iter().zip([13.0, 1.0, 10.0]) {
        assert!((got - want).abs() < 1e-6, "{hit:?}");
    }
    for (got, want) in hit.normal.iter().zip([0.0, 0.0, -1.0]) {
        assert!((got - want).abs() < 1e-6, "{hit:?}");
    }
    // Through the free quadrant of the box, east from inside the L: nothing.
    assert!(
        sim.shape_cast(
            &probe,
            upright([13.0, 1.0, 13.0]),
            [23.0, 1.0, 13.0],
            Groups::EVERYWHERE,
        )
        .unwrap()
        .is_none(),
        "the sweep met something in the free quadrant"
    );
    // A ray of the engine's own over the running world meets the same wall 5 m along, its
    // normal facing it (`raycast_moving` is for what moves: bodies and characters, and leaves
    // solids to this).
    let found = ray::cast(
        sim.world(),
        None,
        [13.0, 1.0, 5.0],
        [0.0, 0.0, 1.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the wall");
    assert_eq!(found.entity, Some(ruin), "{found:?}");
    assert!((found.hit.distance_m - 5.0).abs() < 1e-9, "{found:?}");
    for (got, want) in found.hit.normal.iter().zip([0.0, 0.0, -1.0]) {
        assert!((got - want).abs() < 1e-9, "{found:?}");
    }
    // The same sweep against the box starts inside it.
    let mut boxed = measured();
    with_model(
        &mut boxed,
        RUIN,
        ruin_at,
        0.0,
        ModelCollider::Box,
        Vec::new(),
    );
    let sim = Sim::new(boxed).unwrap();
    let hit = sim
        .shape_cast(
            &probe,
            upright([13.0, 1.0, 13.0]),
            [23.0, 1.0, 13.0],
            Groups::EVERYWHERE,
        )
        .unwrap()
        .expect("inside the box");
    assert!(hit.inside && hit.at.abs() < 1e-9, "{hit:?}");
}

#[test]
fn a_round_through_an_arch_s_opening_passes_and_one_at_its_pier_strikes_it_as_brick() {
    let at = [30.0, 0.0, 10.0];
    // Through the opening, a metre up: it strikes nothing of the arch and goes on.
    let mut world = measured();
    let arch = with_model(
        &mut world,
        ARCH,
        at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let events = shoot(world, [at[0] + 3.0, 0.0, at[2] + 6.0], 1.0, 0.0, 240);
    assert!(
        !events
            .iter()
            .any(|e| e.kind.name() == "hit" && e.kind.target() == Some(arch)),
        "the round through the opening struck the arch: {:?}",
        events
            .iter()
            .filter(|e| e.kind.name() == "hit")
            .collect::<Vec<_>>()
    );
    // At the left pier: out of its face and towards the gun, as brick.
    let mut world = measured();
    let arch = with_model(
        &mut world,
        ARCH,
        at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let events = shoot(world.clone(), [at[0] + 1.0, 0.0, at[2] + 6.0], 1.0, 0.0, 4);
    let Some(hit) = events.iter().find(|e| e.kind.name() == "hit") else {
        panic!("the round struck nothing: {events:?}")
    };
    let EventKind::Hit {
        target,
        point,
        normal,
        material,
        ..
    } = &hit.kind
    else {
        panic!("not a hit: {hit:?}")
    };
    assert_eq!(*target, Some(arch));
    for (got, want) in point.iter().zip([at[0] + 1.0, 1.0, at[2]]) {
        assert!((got - want).abs() < 2e-3, "{hit:?}");
    }
    for (got, want) in normal.iter().zip([0.0, 0.0, 1.0]) {
        assert!((got - want).abs() < 1e-6, "{hit:?}");
    }
    assert_eq!(material.as_deref(), Some("brick"), "{hit:?}");
    // Under the arch's curve, where a box could not leave the opening round: at x = 2.6 the
    // half-circle is 2.92 m up, so a ray a metre up there passes and one 2.95 m up, over its
    // shoulder, meets the spandrel 5 m along.
    assert!(
        ray::cast(
            &world,
            None,
            [at[0] + 2.6, 1.0, at[2] + 5.0],
            [0.0, 0.0, -1.0],
            100.0,
            |_| false
        )
        .is_none(),
        "the ray through the opening met the arch"
    );
    let found = ray::cast(
        &world,
        None,
        [at[0] + 2.6, 2.95, at[2] + 5.0],
        [0.0, 0.0, -1.0],
        100.0,
        |_| false,
    )
    .expect("the ray at the spandrel meets the arch");
    assert_eq!(found.entity, Some(arch));
    assert!((found.hit.distance_m - 5.0).abs() < 1e-9, "{found:?}");
}

/// A launcher of an M855 round, as the penetration tests fire it (`penetration.rs`).
fn m855() -> gamecraft_world::Launcher {
    gamecraft_world::Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        sight_height_m: None,
        zero_m: None,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: None,
        parts: None,
        ejects: None,
        drops: None,
        sound_db: None,
        fragmentation: None,
        sound_event: None,
        ..gamecraft_world::Launcher::default()
    }
}

/// The materials a round goes through wood and stops in a concrete block
/// (`docs/design/ballistics.md`), without the densities.
fn with_two_materials(w: &mut World) {
    for (name, resistance_mpa, hard, ricochet_deg, deflect_mrad_per_m) in [
        ("wood", 60.0, false, 5.0, 400.0),
        ("concrete_block", 450.0, true, 20.0, 250.0),
    ] {
        w.materials.insert(
            name.into(),
            gamecraft_world::Material {
                spall: None,
                effect: None,
                resistance_mpa,
                hard,
                ricochet_deg,
                deflect_mrad_per_m,
                density_kg_m3: None,
                wear: None,
            },
        );
    }
}

#[test]
fn a_round_meets_the_triangles_as_what_their_mesh_is_made_of_and_goes_through_as_a_wall() {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    with_two_materials(&mut world);
    const HOUSE: &str = "models/house.glb";
    world.set_model_bounds(BTreeMap::from([(
        HOUSE.to_string(),
        ModelBounds {
            min: [-2.0, 0.0, 0.0],
            max: [2.0, 3.0, 0.0],
        },
    )]));
    // A house of two meshes, each one side 3 m high and 2 m wide: a wall of concrete block
    // and a door of wood.
    world.set_model_meshes(BTreeMap::from([(
        HOUSE.to_string(),
        ModelMeshes {
            meshes: vec![
                ModelMesh {
                    name: "wall".into(),
                    material: Some("concrete_block".into()),
                    mesh: mesh_of(&quad(
                        [-2.0, 0.0, 0.0],
                        [0.0, 0.0, 0.0],
                        [0.0, 3.0, 0.0],
                        [-2.0, 3.0, 0.0],
                    )),
                },
                ModelMesh {
                    name: "door".into(),
                    material: Some("wood".into()),
                    mesh: mesh_of(&quad(
                        [0.0, 0.0, 0.0],
                        [2.0, 0.0, 0.0],
                        [2.0, 3.0, 0.0],
                        [0.0, 3.0, 0.0],
                    )),
                },
            ],
            notes: Vec::new(),
        },
    )]));
    let house_at = [10.0, 0.0, 10.0];
    let mut fired = world.clone();
    let house = with_model(
        &mut fired,
        HOUSE,
        house_at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let gun = |w: &mut World, x: f64| {
        w.add_entity(EntityDraft {
            name: "gun".into(),
            position: [x, 0.0, house_at[2] + 6.0],
            components: vec![Component::Launcher(m855())],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    // At the wall (concrete block, hard): the round stops, and it is said to be that.
    let gun_at_the_wall = gun(&mut fired, house_at[0] - 1.0);
    let mut sim = Sim::new(fired).unwrap();
    sim.fire(gun_at_the_wall, Some(0.0), Some(0.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..30 {
        sim.step(1);
        events.extend(sim.take_events());
    }
    let Some(hit) = events.iter().find(|e| e.kind.name() == "hit") else {
        panic!("the round at the wall struck nothing: {events:?}")
    };
    let EventKind::Hit {
        target,
        material,
        point,
        ..
    } = &hit.kind
    else {
        panic!("not a hit: {hit:?}")
    };
    assert_eq!(*target, Some(house));
    assert_eq!(material.as_deref(), Some("concrete_block"), "{hit:?}");
    for (got, want) in point.iter().zip([house_at[0] - 1.0, 1.5, house_at[2]]) {
        assert!((got - want).abs() < 2e-3, "{hit:?}");
    }
    // Through the door (wood, as thick as a side of the mesh is to a round): it goes
    // through, and it is said to be wood.
    let mut through = world.clone();
    with_model(
        &mut through,
        HOUSE,
        house_at,
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let gun_at_the_door = gun(&mut through, house_at[0] + 1.0);
    let mut sim = Sim::new(through).unwrap();
    sim.fire(gun_at_the_door, Some(0.0), Some(0.0)).unwrap();
    let mut events = Vec::new();
    for _ in 0..60 {
        sim.step(1);
        events.extend(sim.take_events());
    }
    let Some(through) = events.iter().find(|e| e.kind.name() == "penetrate") else {
        panic!(
            "the round at the door went through nothing: {:?}",
            events.iter().map(|e| e.kind.name()).collect::<Vec<_>>()
        )
    };
    let EventKind::Penetrate {
        target, material, ..
    } = &through.kind
    else {
        panic!("not a penetrate: {through:?}")
    };
    assert_eq!(*target, house, "{through:?}");
    assert_eq!(material.as_deref(), Some("wood"), "{through:?}");
}

#[test]
fn a_trimesh_model_without_meshes_is_its_box_and_says_why() {
    let mut world = flat_world(0.0);
    world.set_model_bounds(bounds());
    let ruin = with_model(
        &mut world,
        RUIN,
        [10.0, 0.0, 10.0],
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    // Until the host hands them over: the bounding box, and the sentence says so.
    let trouble = world
        .model_mesh_trouble(world.entity(ruin).unwrap())
        .unwrap();
    assert!(
        trouble.contains("entity 1 (\"")
            && trouble.contains("trimesh")
            && trouble.contains("bounding box"),
        "{trouble}"
    );
    // The physics keeps a world's fixed colliders while a body is there to meet them: a
    // loose ball far from the ruin puts the ruin's among them, and its trouble is said once.
    ball(&mut world, [40.0, 0.0, 40.0], 0.2);
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..5 {
        sim.step(1);
    }
    let said: Vec<_> = sim
        .problems()
        .iter()
        .filter(|p| p.contains("trimesh"))
        .collect();
    assert_eq!(said.len(), 1, "said once: {:?}", sim.problems());
    // A mesh the host could not take: the note names it, and the model keeps its box.
    let mut world = flat_world(0.0);
    world.set_model_bounds(bounds());
    let ruin = with_model(
        &mut world,
        RUIN,
        [10.0, 0.0, 10.0],
        0.0,
        ModelCollider::Trimesh,
        Vec::new(),
    );
    let mut left_out = meshes();
    left_out.get_mut(RUIN).unwrap().meshes.clear();
    left_out.get_mut(RUIN).unwrap().notes =
        vec!["the mesh `ruin_collider` has more than 65536 triangles".into()];
    world.set_model_meshes(left_out);
    let trouble = world
        .model_mesh_trouble(world.entity(ruin).unwrap())
        .unwrap();
    assert!(
        trouble.contains("`ruin_collider`") && trouble.contains("65536"),
        "{trouble}"
    );
    let mut parts = Vec::new();
    world.model_parts_placed(world.entity(ruin).unwrap(), &mut |part, material| {
        parts.push((part, material.map(str::to_string)));
    });
    assert_eq!(parts.len(), 1);
    assert!(matches!(parts[0].0, gamecraft_world::ModelPart::Box(_)));
    // Handed over: the mesh, placed for the entity, with what it is made of.
    world.set_model_meshes(meshes());
    let mut parts = Vec::new();
    world.model_parts_placed(world.entity(ruin).unwrap(), &mut |part, material| {
        parts.push((part, material.map(str::to_string)));
    });
    let gamecraft_world::ModelPart::Mesh(mesh) = &parts[0].0 else {
        panic!("not a mesh: {parts:?}")
    };
    assert_eq!(mesh.triangle_count(), 4);
    assert_eq!(mesh.bounds().unwrap().min, [10.0, 0.0, 10.0]);
    assert_eq!(parts[0].1.as_deref(), Some("stone"));
}

#[test]
fn the_meshes_are_part_of_the_state_hash_only_when_used() {
    // Two worlds alike but for the meshes they were handed: the one that meets triangles
    // hashes apart; the one that meets boxes does not, whatever it is handed.
    let make = |collider: ModelCollider, meshes: Option<BTreeMap<String, ModelMeshes>>| {
        let mut world = flat_world(0.0);
        world.set_model_bounds(bounds());
        with_model(&mut world, RUIN, [0.0; 3], 0.0, collider, Vec::new());
        if let Some(meshes) = meshes {
            world.set_model_meshes(meshes);
        }
        let id = add_character(&mut world, [3.0, 0.0, -5.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(id, walk(0.0)).unwrap();
        for _ in 0..60 {
            sim.step(1);
        }
        sim.state_hash()
    };
    let box_before = make(ModelCollider::Box, None);
    let box_after = make(ModelCollider::Box, Some(meshes()));
    assert_eq!(box_before, box_after, "boxes do not read the meshes");
    let trimesh_without = make(ModelCollider::Trimesh, None);
    let trimesh_with = make(ModelCollider::Trimesh, Some(meshes()));
    assert_ne!(
        trimesh_without, trimesh_with,
        "the triangles stop the character elsewhere"
    );
    assert_eq!(trimesh_with, make(ModelCollider::Trimesh, Some(meshes())));
    // Another mesh, another hash; and a world without models hashes as it did.
    let mut other = meshes();
    other.get_mut(RUIN).unwrap().meshes[0].mesh = mesh_of(&bridge_triangles());
    assert_ne!(trimesh_with, make(ModelCollider::Trimesh, Some(other)));
    let plain = |meshes: Option<BTreeMap<String, ModelMeshes>>| {
        let mut world = flat_world(0.0);
        if let Some(meshes) = meshes {
            world.set_model_meshes(meshes);
        }
        let id = add_character(&mut world, [8.0, 0.0, 8.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(id, walk(90.0)).unwrap();
        for _ in 0..30 {
            sim.step(1);
        }
        sim.state_hash()
    };
    assert_eq!(plain(None), plain(Some(meshes())));
}

/// A wall of `count` triangles: a vertical grid in the plane x = 0 over y and z from 0 to
/// 6 m, each square cut in two, exactly `count` when it is even.
fn wall_triangles(count: usize) -> Vec<[[f64; 3]; 3]> {
    let per = (count / 2).max(1);
    let side = (per as f64).sqrt().ceil() as usize;
    let step = 6.0 / side as f64;
    let mut out = Vec::new();
    for i in 0..side {
        for j in 0..side {
            if out.len() >= count {
                return out;
            }
            let (y, z) = (i as f64 * step, j as f64 * step);
            out.extend(quad(
                [0.0, y, z],
                [0.0, y + step, z],
                [0.0, y + step, z + step],
                [0.0, y, z + step],
            ));
        }
    }
    out
}

/// What a mesh costs next to a box (AGENTS.md rule 18). The work is counted and asserted: a
/// ray meets every triangle of a mesh until the nearest crossing is known (65 536 for the
/// most a mesh may hold), and a character walking at a wall of that many is looked at by the
/// cells of its grid: the walk ends where the wall is, whatever it is drawn with.
/// The time is printed for the record (`--nocapture`); it is asserted nowhere, as it is the
/// machine's.
#[test]
fn the_cost_of_a_mesh_next_to_a_box() {
    let wall = wall_triangles(MAX_MESH_TRIANGLES);
    assert_eq!(wall.len(), MAX_MESH_TRIANGLES);
    let mesh = mesh_of(&wall);
    assert!(mesh.is_valid());
    let origin = [-5.0, 3.0, 3.0];
    let dir = [1.0, 0.0, 0.0];
    let casts = 500u32;
    let timed = |of: &mut dyn FnMut() -> Option<ray::RayHit>| {
        let started = std::time::Instant::now();
        for _ in 0..casts {
            let _ = of().is_some();
        }
        started.elapsed().as_secs_f64() * 1e9 / f64::from(casts)
    };
    let (box_ns, box_hits) = {
        let mut hits = 0u32;
        let ns = timed(&mut || {
            let found = ray::ray_box(origin, dir, [0.0, 3.0, 3.0], [0.01, 3.0, 3.0], 0.0);
            hits += u32::from(found.is_some());
            found
        });
        (ns, hits)
    };
    let (mesh_ns, mesh_hits) = {
        let mut hits = 0u32;
        let ns = timed(&mut || {
            let found = ray::ray_mesh(origin, dir, &mesh);
            hits += u32::from(found.is_some());
            found
        });
        (ns, hits)
    };
    println!(
        "a ray against a thin box: {box_ns:.0} ns; against a wall of {} triangles: {mesh_ns:.0} ns",
        wall.len()
    );
    assert_eq!((box_hits, mesh_hits), (casts, casts));
    // A character walking 120 ticks at that wall, in milliseconds a tick.
    let walking = |count: usize| {
        let mut world = flat_world(0.0);
        world.set_model_bounds(BTreeMap::from([(
            "models/wall.glb".to_string(),
            ModelBounds {
                min: [0.0, 0.0, 0.0],
                max: [0.0, 6.0, 6.0],
            },
        )]));
        world.set_model_meshes(BTreeMap::from([(
            "models/wall.glb".to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "wall_collider".into(),
                    material: None,
                    mesh: mesh_of(&wall_triangles(count)),
                }],
                notes: Vec::new(),
            },
        )]));
        with_model(
            &mut world,
            "models/wall.glb",
            [0.0; 3],
            0.0,
            ModelCollider::Trimesh,
            Vec::new(),
        );
        let id = add_character(&mut world, [-1.5, 0.0, 3.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(id, walk(270.0)).unwrap();
        let started = std::time::Instant::now();
        let mut ticks = 0u32;
        for _ in 0..120 {
            sim.step(1);
            ticks += 1;
        }
        let ms = started.elapsed().as_secs_f64() * 1e3 / f64::from(ticks);
        (ms, pos(&sim, id))
    };
    let (small_ms, small_end) = walking(2);
    let (big_ms, big_end) = walking(MAX_MESH_TRIANGLES);
    println!(
        "a tick walking at a wall of 2 triangles: {small_ms:.3} ms; of {}: {big_ms:.3} ms",
        wall.len()
    );
    // Both walls cover the same 6 m by 6 m: the character stops at a radius from the
    // plane, the same way to the bit, whatever the wall is drawn with.
    for end in [&small_end, &big_end] {
        assert!(
            (end[0] + 0.3).abs() < 2e-3 && (end[2] - 3.0).abs() < 1e-6 && end[1].abs() < TOL,
            "{end:?}"
        );
    }
    assert_eq!(small_end.map(|v| v.to_bits()), big_end.map(|v| v.to_bits()));
}
