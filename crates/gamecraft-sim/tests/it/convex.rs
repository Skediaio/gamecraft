//! The `convex` collider of a model: the hull of its mesh, handed over by the host
//! ([`World::set_model_hulls`]), is what a character, a ray, a projectile and a body meet,
//! where they met the box around it before. The oracles of the roadmap item (M4): a
//! character walks against a turned wedge and stops at its face, not at the face of its
//! box; a shot through the empty corner of that box passes; and a body rests and rolls on
//! the hull's faces.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::{add_character, flat_world, pos, walk};
use gamecraft_math::Portable;
use gamecraft_sim::{Event, EventKind, Sim, ray};
use gamecraft_world::{
    Body, Component, ConvexHull, EntityDraft, EntityId, Model, ModelBounds, ModelCollider,
    ModelHull, ModelHulls, Scale, World,
};
use std::collections::BTreeMap;

const PRISM: &str = "models/prism.glb";
const SLAB: &str = "models/slab.glb";
const RAMP: &str = "models/ramp.glb";
/// A character's radius, metres.
const R: f64 = 0.3;
const TOL: f64 = 1e-9;

/// A triangular prism 1 m tall: a right triangle in plan with its right angle at (3, 0),
/// its legs 3 m along x and z and its hypotenuse from (0, 0) to (3, 3), the slanted face
/// (the plane z = x, facing +z and -x). Its inside is where z is below x; everything in
/// the box around it with `z > x` is the empty corner.
fn prism_points() -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        [3.0, 0.0, 3.0],
        [0.0, 1.0, 0.0],
        [3.0, 1.0, 0.0],
        [3.0, 1.0, 3.0],
    ]
}

/// A ramp 2 m by 2 m: flat on top from z = 0 to z = 2 at the height `z / 2`, 1 m high at
/// its near edge, nothing above it towards its far edge.
fn ramp_points() -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
        [0.0, 1.0, 0.0],
        [2.0, 1.0, 0.0],
    ]
}

/// The hulls of both models as the host hands them over, with what the parts are made of.
fn hulls() -> BTreeMap<String, ModelHulls> {
    BTreeMap::from([
        (
            PRISM.to_string(),
            ModelHulls {
                hulls: vec![ModelHull {
                    name: "prism_LOD0".into(),
                    material: Some("concrete".into()),
                    hull: ConvexHull::build(&prism_points()).unwrap(),
                }],
                notes: Vec::new(),
            },
        ),
        (
            RAMP.to_string(),
            ModelHulls {
                hulls: vec![ModelHull {
                    name: "ramp".into(),
                    material: None,
                    hull: ConvexHull::build(&ramp_points()).unwrap(),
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
            PRISM.to_string(),
            ModelBounds {
                min: [0.0, 0.0, 0.0],
                max: [3.0, 1.0, 3.0],
            },
        ),
        (
            RAMP.to_string(),
            ModelBounds {
                min: [0.0, 0.0, 0.0],
                max: [2.0, 1.0, 2.0],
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
            name: "wedge".into(),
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

/// A flat world with the bounds and the hulls of both models handed over.
fn measured() -> World {
    let mut world = flat_world(0.0);
    world.set_model_bounds(bounds());
    world.set_model_hulls(hulls());
    world
}

/// A point of a model's own frame in the world: turned by the entity's yaw about the origin
/// of the entity, then moved to it (x and z; y is not turned by a yaw).
fn turned(l: [f64; 2], yaw: f64, at: [f64; 3]) -> [f64; 2] {
    let (s, c) = gamecraft_math::deg_to_rad(yaw).psin_cos();
    [at[0] + l[0] * c + l[1] * s, at[2] - l[0] * s + l[1] * c]
}

/// The world x and z of a point back in the frame of an entity at `at` turned by `yaw`.
fn local(p: [f64; 2], yaw: f64, at: [f64; 3]) -> [f64; 2] {
    let (s, c) = gamecraft_math::deg_to_rad(yaw).psin_cos();
    let (dx, dz) = (p[0] - at[0], p[1] - at[2]);
    [dx * c - dz * s, dx * s + dz * c]
}

/// The distance of `p` to the triangle (0, 0), (3, 0), (3, 3): negative inside it.
fn triangle_distance(p: [f64; 2]) -> f64 {
    let triangle = [[0.0, 0.0], [3.0, 0.0], [3.0, 3.0]];
    let segment = |a: [f64; 2], b: [f64; 2]| {
        let (abx, abz) = (b[0] - a[0], b[1] - a[1]);
        let length_sq = abx * abx + abz * abz;
        let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * abz) / length_sq).clamp(0.0, 1.0);
        let (qx, qz) = (a[0] + abx * t - p[0], a[1] + abz * t - p[1]);
        (qx * qx + qz * qz).sqrt()
    };
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    // The triangle is counter-clockwise in x, z: a point is inside when it lies to the
    // left of each edge.
    let inside = (0..3).all(|i| {
        let (o, a) = (triangle[i], triangle[(i + 1) % 3]);
        cross(o, a, p) >= 0.0
    });
    let mut nearest = f64::INFINITY;
    for i in 0..3 {
        nearest = nearest.min(segment(triangle[i], triangle[(i + 1) % 3]));
    }
    if inside { -nearest } else { nearest }
}

/// A character walking straight at the hypotenuse of the prism (at right angles to it),
/// from 3 m out: where it stops, and its path.
fn against_the_face(world: World, yaw: f64, at: [f64; 3]) -> ([f64; 3], Vec<[f64; 3]>) {
    // The outward normal of the hypotenuse, `(-1, 1) / sqrt 2`; the point of the hypotenuse
    // two thirds along it is (1.95, 1.95).
    let k = 2.0_f64.sqrt() / 2.0;
    let start = turned([1.95 - 3.0 * k, 1.95 + 3.0 * k], yaw, at);
    // Walking along the inward normal: forward is (-sin yaw, -cos yaw), so north-west is a
    // yaw of 315 degrees, turned with the model.
    let facing = (315.0 + yaw) % 360.0;
    let mut world = world;
    let id = add_character(&mut world, [start[0], 0.0, start[1]]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(facing)).unwrap();
    let mut path = Vec::new();
    for _ in 0..480 {
        sim.step(1);
        path.push(pos(&sim, id));
    }
    (pos(&sim, id), path)
}

#[test]
fn a_character_stops_at_the_face_of_a_turned_wedge_not_at_its_box() {
    // The model is turned 20 degrees: its hypotenuse is nowhere near a face of its box.
    let (yaw, at) = (20.0, [10.0, 0.0, 0.0]);
    let mut hulled = measured();
    with_model(
        &mut hulled,
        PRISM,
        at,
        yaw,
        ModelCollider::Convex { from: None },
        Vec::new(),
    );
    let (end, path) = against_the_face(hulled, yaw, at);
    let end_local = local([end[0], end[2]], yaw, at);
    // Its centre a radius from the face, two thirds along it: inside the box, in the empty
    // corner, where nothing that met the box would ever stand.
    let k = 2.0_f64.sqrt() / 2.0;
    let expected = [1.95 - R * k, 1.95 + R * k];
    assert!(
        (end_local[0] - expected[0]).abs() < 2e-3 && (end_local[1] - expected[1]).abs() < 2e-3,
        "stopped at {end_local:?}, the face is at {expected:?}"
    );
    assert!(end[1].abs() < TOL, "it stayed on the ground: {end:?}");
    // Every point of the path is outside the hull by its radius, to a rounding.
    for p in &path {
        let l = local([p[0], p[2]], yaw, at);
        assert!(
            triangle_distance(l) >= R - 1e-6,
            "the path entered the hull: {l:?} is {} from the face",
            triangle_distance(l)
        );
    }
    // And the path went into the empty corner of the box: inside the box, well outside the
    // triangle.
    assert!(
        path.iter().any(|p| {
            let l = local([p[0], p[2]], yaw, at);
            l[0] > 0.1 && l[0] < 2.9 && l[1] > 0.1 && l[1] < 2.9 && triangle_distance(l) > 0.5
        }),
        "no point of the path is in the empty corner of the box: {path:?}"
    );
    // The same walk against the box: it stops more than a metre away, outside the box.
    let mut boxed = measured();
    with_model(&mut boxed, PRISM, at, yaw, ModelCollider::Box, Vec::new());
    let (end, path) = against_the_face(boxed, yaw, at);
    let l = local([end[0], end[2]], yaw, at);
    let (dx, dz) = (l[0] - expected[0], l[1] - expected[1]);
    assert!(
        (dx * dx + dz * dz).sqrt() > 1.0,
        "the box stopped it at {l:?}, the hull at {expected:?}"
    );
    for p in &path {
        let l = local([p[0], p[2]], yaw, at);
        let outside = l[0] <= 0.1 || l[0] >= 2.9 || l[1] <= 0.1 || l[1] >= 2.9;
        assert!(outside, "the walk against the box entered it: {l:?}");
    }
}

#[test]
fn a_shot_through_the_empty_corner_of_the_box_passes() {
    let at = [0.0, 0.0, 0.0];
    // A ray at 0.75 m over the ramp's far half: inside its box, over its roof.
    let mut hulled = measured();
    let ramp = with_model(
        &mut hulled,
        RAMP,
        at,
        0.0,
        ModelCollider::Convex {
            from: Some("ramp".into()),
        },
        Vec::new(),
    );
    assert!(
        ray::cast(
            &hulled,
            None,
            [5.0, 0.75, 1.5],
            [-1.0, 0.0, 0.0],
            100.0,
            |_| false
        )
        .is_none(),
        "the ray met the box"
    );
    // A ray going north over the ramp at the same height meets the roof where it is 0.75 m
    // up, at z = 0.5: 4.5 m along, and out of the roof, up and towards the ray (the slope
    // rises 1 m over 2 m). The ramp is not gone.
    let found = ray::cast(
        &hulled,
        None,
        [1.0, 0.75, 5.0],
        [0.0, 0.0, -1.0],
        100.0,
        |_| false,
    )
    .expect("the ray over the ramp meets the roof");
    assert_eq!(found.entity, Some(ramp));
    assert!((found.hit.distance_m - 4.5).abs() < 1e-9, "{found:?}");
    assert!(
        (found.hit.normal[1] - 2.0 / 5.0_f64.sqrt()).abs() < 1e-9
            && (found.hit.normal[2] - 1.0 / 5.0_f64.sqrt()).abs() < 1e-9,
        "{found:?}"
    );
    // The same ray against the box is stopped by it, 3 m along.
    let mut boxed = measured();
    with_model(&mut boxed, RAMP, at, 0.0, ModelCollider::Box, Vec::new());
    let found = ray::cast(
        &boxed,
        None,
        [5.0, 0.75, 1.5],
        [-1.0, 0.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("the box stops the ray");
    assert!((found.hit.distance_m - 3.0).abs() < 1e-9, "{found:?}");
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
fn a_projectile_through_the_empty_corner_of_the_box_passes() {
    // A gun 6 m east of the ramp, its muzzle 0.75 m up, firing west: the round crosses the
    // box of the ramp over its roof and goes on to the ground behind it.
    let mut world = measured();
    let ramp = with_model(
        &mut world,
        RAMP,
        [0.0; 3],
        0.0,
        ModelCollider::Convex { from: None },
        Vec::new(),
    );
    let events = shoot(world, [6.0, 0.0, 1.5], 0.75, 90.0, 240);
    assert!(
        !events
            .iter()
            .any(|e| e.kind.name() == "hit" && e.kind.target() == Some(ramp)),
        "the round struck the ramp over its roof: {:?}",
        events
            .iter()
            .filter(|e| e.kind.name() == "hit")
            .collect::<Vec<_>>()
    );
    // The round is out of the world for good: no entity was struck in four seconds.
    assert!(
        !events
            .iter()
            .any(|e| e.kind.name() == "hit" && e.kind.target().is_some()),
        "the round struck an entity: {events:?}"
    );
    // With the box the round is stopped by it at x = 2.
    let mut boxed = measured();
    let ramp = with_model(
        &mut boxed,
        RAMP,
        [0.0; 3],
        0.0,
        ModelCollider::Box,
        Vec::new(),
    );
    let events = shoot(boxed, [6.0, 0.0, 1.5], 0.75, 90.0, 240);
    let hit = events
        .iter()
        .find(|e| e.kind.name() == "hit" && e.kind.target() == Some(ramp))
        .expect("the box stops the round");
    assert!(
        hit.tick <= 8,
        "the ramp is 4 m away at 800 m/s: {}",
        hit.tick
    );
}

#[test]
fn a_shot_at_the_slanted_face_of_a_wedge_strikes_it_as_what_it_is_made_of() {
    // The prism's inside is where z is below x; its slanted face is the plane z = x, facing
    // +z and -x. A gun 6 m north of it, 0.5 m up, firing south: the round meets that face
    // at (1, 0.5, 1), out of the face and towards the gun, and what it is made of is what
    // the host said the hull is: concrete. (The box around the prism it would meet a metre
    // sooner, at z = 3.)
    let mut world = measured();
    let wedge = with_model(
        &mut world,
        PRISM,
        [0.0; 3],
        0.0,
        ModelCollider::Convex { from: None },
        Vec::new(),
    );
    let events = shoot(world, [1.0, 0.0, 6.0], 0.5, 0.0, 4);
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
    assert_eq!(*target, Some(wedge));
    for (got, want) in point.iter().zip([1.0, 0.5, 1.0]) {
        assert!((got - want).abs() < 1e-3, "{hit:?}");
    }
    let along = 1.0 / 2.0_f64.sqrt();
    for (got, want) in normal.iter().zip([-along, 0.0, along]) {
        assert!((got - want).abs() < 1e-6, "{hit:?}");
    }
    assert_eq!(material.as_deref(), Some("concrete"), "{hit:?}");
    assert_eq!(hit.tick, 1, "{hit:?}");
}

#[test]
fn a_ball_rolls_off_the_sloped_face_of_a_ramp() {
    let mut world = measured();
    with_model(
        &mut world,
        RAMP,
        [0.0; 3],
        0.0,
        ModelCollider::Convex { from: None },
        Vec::new(),
    );
    let ball = world
        .add_entity(EntityDraft {
            name: "ball".into(),
            position: [1.0, 1.0, 1.5],
            components: vec![
                Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Sphere,
                    size: [0.4; 3],
                    ..gamecraft_world::Shape::default()
                }),
                Component::Body(Body::of_mass(1.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    let rest = sim.rigid_body(ball).expect("the ball is a body");
    // The roof at z = 1.5 is 0.25 m up and slopes away towards +z: the ball rolls off the
    // ramp's far edge and comes to rest on the ground beyond it, not on top of a box.
    assert!(rest.position[1] < 0.01, "{rest:?}");
    assert!(rest.position[2] > 2.0, "{rest:?}");
    // On the box the same ball stays on top of it, a radius above its 1 m.
    let mut boxed = measured();
    with_model(
        &mut boxed,
        RAMP,
        [0.0; 3],
        0.0,
        ModelCollider::Box,
        Vec::new(),
    );
    let ball = boxed
        .add_entity(EntityDraft {
            name: "ball".into(),
            position: [1.0, 1.0, 1.5],
            components: vec![
                Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Sphere,
                    size: [0.4; 3],
                    ..gamecraft_world::Shape::default()
                }),
                Component::Body(Body::of_mass(1.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(boxed).unwrap();
    for _ in 0..600 {
        sim.step(1);
    }
    // Resting, the library lets a body sink a little (a tenth of a millimetre at most).
    let rest = sim.rigid_body(ball).expect("the ball is a body");
    assert!((rest.position[1] - 1.0).abs() < 5e-4, "{rest:?}");
    assert!((rest.position[2] - 1.5).abs() < 0.05, "{rest:?}");
}

#[test]
fn a_model_with_one_hull_is_a_body_of_that_hull() {
    // The prism itself as a body, its base a little above the ground: it lands on its flat
    // base and stays, with the mass of the hull's volume (4.5 m3) at the default density.
    let mut world = measured();
    let prism = with_model(
        &mut world,
        PRISM,
        [10.0, 0.5, 10.0],
        30.0,
        ModelCollider::Convex { from: None },
        vec![Component::Body(Body::default())],
    );
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    let rest = sim.rigid_body(prism).expect("the prism is a body");
    // On its base: a tenth of a millimetre of settling at most, and it did not tip or
    // turn (a twentieth of a degree, the noise of the contacts of a landing).
    assert!((rest.position[1] - 0.0).abs() < 5e-4, "{rest:?}");
    assert!(
        rest.orientation.yaw_deg > 29.95 && rest.orientation.yaw_deg < 30.05,
        "{rest:?}"
    );
    assert!(rest.orientation.pitch_deg.abs() < 0.01, "{rest:?}");
    assert!(rest.orientation.roll_deg.abs() < 0.01, "{rest:?}");
    assert!(rest.sleeping, "{rest:?}");
}

#[test]
fn a_convex_model_without_hulls_is_its_box_and_says_why() {
    let mut world = flat_world(0.0);
    world.set_model_bounds(bounds());
    let prism = with_model(
        &mut world,
        PRISM,
        [10.0, 0.0, 10.0],
        0.0,
        ModelCollider::Convex { from: None },
        Vec::new(),
    );
    // Until the host hands them over: the bounding box, as before.
    let trouble = world
        .model_hull_trouble(world.entity(prism).unwrap())
        .unwrap();
    assert!(
        trouble.contains("hulls") && trouble.contains("bounding box"),
        "{trouble}"
    );
    let mut parts = Vec::new();
    world.model_parts_placed(world.entity(prism).unwrap(), &mut |part, material| {
        parts.push((part, material.map(str::to_string)));
    });
    assert_eq!(parts.len(), 1);
    assert!(matches!(parts[0].0, gamecraft_world::ModelPart::Box(_)));
    assert_eq!(parts[0].1, None);
    // A flat mesh has no hull: a note says so, and the model keeps its box.
    let mut flat = hulls();
    flat.get_mut(PRISM).unwrap().hulls.clear();
    flat.get_mut(PRISM).unwrap().notes = vec!["the mesh `prism_LOD0` is flat".into()];
    world.set_model_hulls(flat);
    let trouble = world
        .model_hull_trouble(world.entity(prism).unwrap())
        .unwrap();
    // A sentence that names the entity and the mesh.
    assert!(
        trouble.contains("entity 1 (\"wedge\")")
            && trouble.contains("`prism_LOD0`")
            && trouble.contains("flat")
            && trouble.contains("bounding box"),
        "{trouble}"
    );
    let mut parts = Vec::new();
    world.model_parts_placed(world.entity(prism).unwrap(), &mut |part, material| {
        parts.push((part, material.map(str::to_string)));
    });
    assert!(matches!(parts[0].0, gamecraft_world::ModelPart::Box(_)));
    // Naming a mesh there is no hull of: the box, and the mesh is named.
    world.set_model_hulls(hulls());
    world
        .entity_mut(prism)
        .unwrap()
        .model_mut()
        .unwrap()
        .collider = ModelCollider::Convex {
        from: Some("pebble".into()),
    };
    let trouble = world
        .model_hull_trouble(world.entity(prism).unwrap())
        .unwrap();
    assert!(
        trouble.contains("pebble") && trouble.contains("prism_LOD0"),
        "{trouble}"
    );
}

#[test]
fn the_hulls_and_the_defaults_are_part_of_the_state_hash_only_when_used() {
    // Two worlds alike but for the hulls they were handed: the one that meets hulls hashes
    // apart; the one that meets boxes does not, whatever it is handed.
    let make = |collider: ModelCollider, hulls: Option<BTreeMap<String, ModelHulls>>| {
        let mut world = flat_world(0.0);
        world.set_model_bounds(bounds());
        with_model(&mut world, RAMP, [0.0; 3], 0.0, collider, Vec::new());
        if let Some(hulls) = hulls {
            world.set_model_hulls(hulls);
        }
        let id = add_character(&mut world, [8.0, 0.0, 8.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(id, walk(90.0)).unwrap();
        for _ in 0..30 {
            sim.step(1);
        }
        sim.state_hash()
    };
    let box_before = make(ModelCollider::Box, None);
    let box_after = make(ModelCollider::Box, Some(hulls()));
    assert_eq!(box_before, box_after, "boxes do not read the hulls");
    let convex_without = make(ModelCollider::Convex { from: None }, None);
    let convex_with = make(ModelCollider::Convex { from: None }, Some(hulls()));
    assert_ne!(convex_without, convex_with, "the hulls move the character");
    assert_eq!(
        convex_with,
        make(ModelCollider::Convex { from: None }, Some(hulls()))
    );
    // The file's default collider: a model that says `auto` hashes apart once its file
    // says the model is a ramp.
    let auto = |default: Option<ModelCollider>| {
        let mut world = flat_world(0.0);
        world.set_model_bounds(bounds());
        world.set_model_hulls(hulls());
        with_model(
            &mut world,
            RAMP,
            [0.0; 3],
            0.0,
            ModelCollider::Auto,
            Vec::new(),
        );
        if let Some(default) = default {
            world.set_model_defaults(BTreeMap::from([(RAMP.to_string(), default)]));
        }
        let id = add_character(&mut world, [8.0, 0.0, 8.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(id, walk(90.0)).unwrap();
        for _ in 0..30 {
            sim.step(1);
        }
        sim.state_hash()
    };
    assert_ne!(auto(None), auto(Some(ModelCollider::Mesh)));
    assert_ne!(
        auto(Some(ModelCollider::Mesh)),
        auto(Some(ModelCollider::Convex { from: None }))
    );
    // A world without models hashes as it did, whatever is handed over.
    let plain = |hulls: Option<BTreeMap<String, ModelHulls>>| {
        let mut world = flat_world(0.0);
        if let Some(hulls) = hulls {
            world.set_model_hulls(hulls);
            world.set_model_defaults(BTreeMap::from([(RAMP.to_string(), ModelCollider::Mesh)]));
        }
        let id = add_character(&mut world, [8.0, 0.0, 8.0]);
        let mut sim = Sim::new(world).unwrap();
        sim.set_input(id, walk(90.0)).unwrap();
        for _ in 0..30 {
            sim.step(1);
        }
        sim.state_hash()
    };
    assert_eq!(plain(None), plain(Some(hulls())));
    // A model written without a collider is `auto`, other text than the `box` the engine
    // always wrote: a hand-written world that leaves it out hashes apart from the same world
    // with `box` spelled out, which hashes as it did before 2026-12-07.
    let spelled = |collider: ModelCollider| {
        let mut world = flat_world(0.0);
        world.set_model_bounds(bounds());
        with_model(&mut world, RAMP, [0.0; 3], 0.0, collider, Vec::new());
        Sim::new(world).unwrap().state_hash()
    };
    assert_ne!(spelled(ModelCollider::Auto), spelled(ModelCollider::Box));
}

/// The corners of a ball of `count` on a Fibonacci lattice, a metre from its centre.
fn ball_points(count: usize) -> Vec<[f64; 3]> {
    (0..count)
        .map(|k| {
            let y = 1.0 - 2.0 * (k as f64 + 0.5) / count as f64;
            let r = (1.0 - y * y).sqrt();
            let phi = std::f64::consts::PI * (1.0 + 5.0_f64.sqrt()) * k as f64;
            let (s, c) = phi.psin_cos();
            [r * c, y, r * s]
        })
        .collect()
}

/// The eight corners of a slab 10 m by 1 m by 10 m standing on the origin.
fn slab_points() -> Vec<[f64; 3]> {
    let mut points = Vec::new();
    for x in [-5.0, 5.0] {
        for y in [0.0, 1.0] {
            for z in [-5.0, 5.0] {
                points.push([x, y, z]);
            }
        }
    }
    points
}

/// What a hull costs next to a box (AGENTS.md rule 18). The work is counted and asserted: a
/// ray meets one plane per triangle of a hull (8 for the wedge where its box is 6, 76 for a
/// ball of 40 corners) after its direction is normalised once. The time is printed for the
/// record (`--nocapture`); it is asserted nowhere, as it is the machine's.
#[test]
fn the_cost_of_a_hull_next_to_a_box() {
    let wedge = ConvexHull::build(&prism_points()).unwrap();
    assert_eq!(wedge.face_count(), 8);
    // The same ball 2 m in radius about the middle of the box the ray is cast at.
    let ball = ConvexHull::build(
        &ball_points(40)
            .iter()
            .map(|p| [1.5 + 2.0 * p[0], 0.5 + 2.0 * p[1], 1.5 + 2.0 * p[2]])
            .collect::<Vec<_>>(),
    )
    .unwrap();
    assert_eq!(ball.vertex_count(), 40);
    assert_eq!(ball.face_count(), 76);
    let slab = ConvexHull::build(&slab_points()).unwrap();
    assert_eq!(slab.face_count(), 12);
    let origin = [6.0, 0.5, 1.2];
    let dir = [-1.0, 0.0, 0.0];
    let upright = gamecraft_math::Orientation::default();
    let casts = 200_000u32;
    // Nanoseconds a cast, and how many of them met something.
    let timed = |of: &mut dyn FnMut() -> Option<ray::RayHit>| {
        let mut hits = 0u32;
        let started = std::time::Instant::now();
        for _ in 0..casts {
            hits += u32::from(of().is_some());
        }
        (
            started.elapsed().as_secs_f64() * 1e9 / f64::from(casts),
            hits,
        )
    };
    let (box_ns, box_hits) = timed(&mut || {
        ray::ray_box_oriented(origin, dir, [1.5, 0.5, 1.5], [1.5, 0.5, 1.5], upright)
    });
    let (wedge_ns, wedge_hits) =
        timed(&mut || ray::ray_convex(origin, dir, wedge.points(), wedge.faces()));
    let (ball_ns, ball_hits) =
        timed(&mut || ray::ray_convex(origin, dir, ball.points(), ball.faces()));
    assert_eq!((box_hits, wedge_hits, ball_hits), (casts, casts, casts));
    // Thirty balls falling two metres onto the slab, as a box and as a hull: six hundred
    // ticks of each, in milliseconds a tick.
    let falling = |collider: ModelCollider| {
        let mut world = flat_world(0.0);
        world.set_model_bounds(BTreeMap::from([(
            SLAB.to_string(),
            ModelBounds {
                min: [-5.0, 0.0, -5.0],
                max: [5.0, 1.0, 5.0],
            },
        )]));
        world.set_model_hulls(BTreeMap::from([(
            SLAB.to_string(),
            ModelHulls {
                hulls: vec![ModelHull {
                    name: "slab".into(),
                    material: None,
                    hull: slab.clone(),
                }],
                notes: Vec::new(),
            },
        )]));
        with_model(&mut world, SLAB, [0.0; 3], 0.0, collider, Vec::new());
        for k in 0..30 {
            world
                .add_entity(EntityDraft {
                    name: "ball".into(),
                    position: [
                        -4.0 + (k % 6) as f64 * 1.6,
                        3.0,
                        -4.0 + (k / 6) as f64 * 1.6,
                    ],
                    components: vec![
                        Component::Shape(gamecraft_world::Shape {
                            kind: gamecraft_world::ShapeKind::Sphere,
                            size: [0.4; 3],
                            ..gamecraft_world::Shape::default()
                        }),
                        Component::Body(Body::of_mass(1.0)),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let mut sim = Sim::new(world).unwrap();
        let started = std::time::Instant::now();
        for _ in 0..600 {
            sim.step(1);
        }
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        started.elapsed().as_secs_f64() * 1e3 / 600.0
    };
    let box_ms = falling(ModelCollider::Box);
    let slab_ms = falling(ModelCollider::Convex { from: None });
    println!(
        "a ray: {box_ns:.0} ns against a box, {wedge_ns:.0} ns against a wedge of 8 \
         triangles, {ball_ns:.0} ns against a ball of 76; thirty balls falling onto a slab: \
         {box_ms:.3} ms a tick as a box, {slab_ms:.3} ms as a hull"
    );
    // The time itself is asserted nowhere: under a loaded gate it is three times what it is
    // on an idle machine (measured both ways on 2026-12-07), and the work is what is counted.
}

/// A socket of the prism at `at`, as the host measured it.
fn socket(at: [f64; 3]) -> gamecraft_world::Socket {
    gamecraft_world::Socket {
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
        hides: Vec::new(),
        joint: None,
        local: Default::default(),
        covers: Vec::new(),
    }
}

/// How the tests below mount a weight on the prism: on a socket of the model's frame, with
/// a collider of its own (a box of `size`, `offset` from the socket) or without, weighing
/// what it says or nothing.
struct Mount {
    /// The socket it stands on, and where the socket is in the model's frame.
    socket: (&'static str, [f64; 3]),
    /// Its collider: `None`, or a box of this size about this offset from the socket.
    collider: Option<([f64; 3], [f64; 3])>,
    /// What it weighs, kilograms.
    mass_kg: Option<f64>,
}

/// A mount in the empty corner of the prism's box (where the hull is not): `tip` at
/// (1.5, 0.5, 2.5), its box 0.4 x 1.0 x 0.4 m about the socket, so z from 2.3 to 2.7.
fn tip(collider: bool) -> Mount {
    Mount {
        socket: ("tip", [1.5, 0.5, 2.5]),
        collider: collider.then_some(([0.4, 1.0, 0.4], [0.0; 3])),
        mass_kg: None,
    }
}

/// The `roof` socket of the prism, in the middle of its roof.
const ROOF: [f64; 3] = [1.5, 1.0, 0.5];

/// The prism with the collider `own` at `at`, turned by `yaw`, the mount `mount` on it, and
/// `extra` components beside its model.
fn with_mount(
    world: &mut World,
    mount: Mount,
    at: [f64; 3],
    yaw: f64,
    own: ModelCollider,
    extra: Vec<Component>,
) -> EntityId {
    let Mount {
        socket: (name, at_socket),
        collider,
        mass_kg,
    } = mount;
    let collider =
        collider.map(|(size, offset)| gamecraft_world::AttachmentCollider::at(size, offset));
    world.set_model_sockets(BTreeMap::from([(
        PRISM.to_string(),
        BTreeMap::from([(name.to_string(), socket(at_socket))]),
    )]));
    let mut components = vec![Component::Model(Model {
        asset: PRISM.into(),
        scale: 1.0,
        solid: true,
        collider: own,
        visible: true,
        lod_distances_m: None,
        draw_distance_m: None,
        attachments: vec![gamecraft_world::Attachment {
            collider,
            mass_kg,
            ..gamecraft_world::Attachment::new(name, "models/weight.glb")
        }],
        wears: Vec::new(),
        emissive: None,
    })];
    components.extend(extra);
    world
        .add_entity(EntityDraft {
            name: "wedge".into(),
            position: at,
            rotation_y_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::ONE,
            components,
            layer: None,
        })
        .unwrap()
}

/// A character walking north along x = 1.5, from 5 m south of the prism's mount: where it
/// stops.
fn walked_at_the_mount(world: World) -> [f64; 3] {
    let mut world = world;
    let id = add_character(&mut world, [1.5, 0.0, 5.0]);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    sim.set_input(id, walk(0.0)).unwrap();
    sim.step(480);
    pos(&sim, id)
}

/// A mount's collider is the root's, whatever the root's own collider is: beside the hulls
/// of a `convex` root the mount's box is met where it stands, in the empty corner of the
/// root's box, and a ray names it by its path; the root keeps its hull (a ray that misses
/// the mount is stopped by the hypotenuse, not by the box); a root that is a box meets its
/// own face first, as before the hulls; and a character stops at the mount's box.
#[test]
fn a_mount_s_collider_joins_a_convex_root_and_a_ray_names_it() {
    let at = [0.0, 0.0, 0.0];
    // North along x = 1.5, half a metre up: through the empty corner of the prism's box,
    // where a 0.4 m mount centred at (1.5, 0.5, 2.5) stands, z from 2.3 to 2.7.
    let (origin, dir) = ([1.5, 0.5, 5.0], [0.0, 0.0, -1.0]);
    let convex = ModelCollider::Convex { from: None };

    // With the mount: its box is met first, 2.3 m along, and named; out of it at 2.7.
    let mut world = measured();
    let prism = with_mount(&mut world, tip(true), at, 0.0, convex.clone(), Vec::new());
    let strike = ray::strike_in(&world, None, None, origin, dir, 100.0, |_| false)
        .expect("the ray meets the mount");
    assert_eq!(strike.found.entity, Some(prism));
    assert_eq!(
        strike.found.attachment.as_deref(),
        Some(&["tip".to_string()][..]),
        "{strike:?}"
    );
    assert!(
        (strike.found.hit.distance_m - 2.3).abs() < TOL,
        "{strike:?}"
    );
    assert!(
        (strike.exit.unwrap().distance_m - 2.7).abs() < TOL,
        "{strike:?}"
    );
    for (n, want) in strike.found.hit.normal.into_iter().zip([0.0, 0.0, 1.0]) {
        assert!((n - want).abs() < TOL, "{strike:?}");
    }

    // The same root without the mount's collider: the hull is still the root's. The ray goes
    // on to the hypotenuse (the plane z = x) at z = 1.5, 3.5 m along, and names nothing: the
    // box around the hull would have stopped it at 3.
    let mut world = measured();
    let prism = with_mount(&mut world, tip(false), at, 0.0, convex.clone(), Vec::new());
    let found =
        ray::cast(&world, None, origin, dir, 100.0, |_| false).expect("the ray meets the hull");
    assert_eq!(found.entity, Some(prism));
    assert_eq!(found.attachment, None, "{found:?}");
    assert!((found.hit.distance_m - 3.5).abs() < TOL, "{found:?}");
    let k = 1.0 / 2.0_f64.sqrt();
    for (n, want) in found.hit.normal.into_iter().zip([-k, 0.0, k]) {
        assert!((n - want).abs() < TOL, "{found:?}");
    }

    // A root that is its box: its own face at z = 3, 2 m along, is met before the mount
    // behind it, and names nothing, as the union always did.
    let mut world = measured();
    let prism = with_mount(
        &mut world,
        tip(true),
        at,
        0.0,
        ModelCollider::Box,
        Vec::new(),
    );
    let found =
        ray::cast(&world, None, origin, dir, 100.0, |_| false).expect("the box stops the ray");
    assert_eq!(found.entity, Some(prism));
    assert_eq!(found.attachment, None, "{found:?}");
    assert!((found.hit.distance_m - 2.0).abs() < TOL, "{found:?}");

    // A character stops a radius in front of the mount's box; without the mount's collider
    // it walks on into the empty corner, past where the box stopped it, to the hull's face.
    let mut world = measured();
    with_mount(&mut world, tip(true), at, 0.0, convex.clone(), Vec::new());
    let stopped = walked_at_the_mount(world);
    assert!((stopped[2] - (2.7 + R)).abs() < 1e-4, "{stopped:?}");
    assert!((stopped[0] - 1.5).abs() < 1e-4, "{stopped:?}");
    let mut world = measured();
    with_mount(&mut world, tip(false), at, 0.0, convex.clone(), Vec::new());
    let walked_on = walked_at_the_mount(world);
    assert!(
        walked_on[2] < 2.7 + R - 0.1,
        "the mount's box stopped the character without a collider: {walked_on:?}"
    );
}

/// A body of one hull carries the collider and the mass of its mount: the hull stays the
/// body's shape (it rests on its base at its yaw), the body weighs the hull's volume and the
/// mount's 200 kg, its centre of mass lies where the mount puts it, and a ray through the
/// physics meets the mount's box and names it; taken off while the world runs, the body is
/// the hull's alone again.
#[test]
fn a_body_of_one_hull_weighs_its_mount_and_a_ray_through_the_physics_names_the_mount() {
    // The prism as a body of its hull: 4.5 m3 at 500 kg/m3 is 2250 kg, its centroid 0.5 m up.
    // The mount, 200 kg in a box 0.4 m tall standing on the hull's roof in the middle of the
    // roof at (1.5, 0.5) of the model's frame (inside the triangle: the body stands), its
    // centre 1.2 m up.
    let (yaw, at) = (30.0, [10.0, 0.5, 10.0]);
    let convex = ModelCollider::Convex { from: None };
    let mut world = measured();
    let prism = with_mount(
        &mut world,
        Mount {
            socket: ("roof", ROOF),
            collider: Some(([0.4; 3], [0.0, 0.2, 0.0])),
            mass_kg: Some(200.0),
        },
        at,
        yaw,
        convex,
        vec![Component::Body(Body::default())],
    );
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    let rest = sim
        .rigid_body(prism)
        .expect("the prism is a body of its hull");
    assert!(rest.sleeping, "{rest:?}");
    assert!(
        rest.orientation.yaw_deg > 29.95 && rest.orientation.yaw_deg < 30.05,
        "{rest:?}"
    );
    assert!((rest.mass_kg - 2450.0).abs() < 1e-6, "{rest:?}");
    // In the body's own frame (it lies a hair tilted): the hull's centroid at (2, 0.5, 1),
    // the middle of the triangle, half a metre up, and the mount's box at (1.5, 1.2, 0.5).
    let own_centre = |body: &gamecraft_sim::Rigid| {
        let from_base = [
            body.centre_of_mass[0] - body.position[0],
            body.centre_of_mass[1] - body.position[1],
            body.centre_of_mass[2] - body.position[2],
        ];
        body.orientation.unturn(from_base)
    };
    let expected = [
        (2250.0 * 2.0 + 200.0 * 1.5) / 2450.0,
        (2250.0 * 0.5 + 200.0 * 1.2) / 2450.0,
        (2250.0 * 1.0 + 200.0 * 0.5) / 2450.0,
    ];
    let loaded = own_centre(&rest);
    for axis in 0..3 {
        assert!(
            (loaded[axis] - expected[axis]).abs() < 1e-6,
            "{loaded:?} {expected:?}"
        );
    }
    // A ray from above the mount's centre: its top, 1.4 m above the base, naming the mount.
    let [x, z] = turned([1.5, 0.5], yaw, at);
    let hit = sim
        .raycast_moving(
            [x, 10.0, z],
            [0.0, -1.0, 0.0],
            20.0,
            gamecraft_sim::Groups::EVERYWHERE,
        )
        .expect("the ray meets the body");
    assert_eq!(hit.met, gamecraft_sim::Met::Body(prism));
    assert!((hit.point[1] - 1.4).abs() < 1e-3, "{hit:?}");
    assert_eq!(
        hit.attachment.as_deref(),
        Some(&["roof".to_string()][..]),
        "{hit:?}"
    );
    // The mount taken off while the world runs: the hull alone, 2250 kg, its centroid at
    // 0.5 m, and the ray meets the hull's roof at 1.0 m, naming nothing.
    let mut next = sim.world().clone();
    next.entity_mut(prism)
        .unwrap()
        .model_mut()
        .unwrap()
        .attachments
        .clear();
    sim.replace_world(next).unwrap();
    sim.step(300);
    let again = sim.rigid_body(prism).unwrap();
    assert!(again.sleeping, "{again:?}");
    assert!((again.mass_kg - 2250.0).abs() < 1e-6, "{again:?}");
    let alone = own_centre(&again);
    for axis in 0..3 {
        assert!(
            (alone[axis] - [2.0, 0.5, 1.0][axis]).abs() < 1e-6,
            "{alone:?}"
        );
    }
    let hit = sim
        .raycast_moving(
            [x, 10.0, z],
            [0.0, -1.0, 0.0],
            20.0,
            gamecraft_sim::Groups::EVERYWHERE,
        )
        .expect("the ray meets the hull");
    assert_eq!(hit.attachment, None, "{hit:?}");
    assert!((hit.point[1] - 1.0).abs() < 1e-3, "{hit:?}");
}
