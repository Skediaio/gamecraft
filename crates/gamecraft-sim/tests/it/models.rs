//! Models in the simulation: a solid model's bounding box blocks like a box, a model that is
//! not solid is walked through, and rays hit a model's collider box.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{add_character, box_distance, flat_world, pos, walk};
use gamecraft_math::Portable;
use gamecraft_sim::{Sim, ray};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Model, ModelBounds, ModelCollider, World,
};
use std::collections::BTreeMap;

const TOL: f64 = 1e-9;

/// A crate asset of 1.2 x 1.0 x 0.8 m standing on its origin, off-centre in x by 0.1 m.
const CRATE: ModelBounds = ModelBounds {
    min: [-0.5, 0.0, -0.4],
    max: [0.7, 1.0, 0.4],
};

fn with_model(
    world: &mut World,
    at: [f64; 3],
    yaw: f64,
    solid: bool,
    collider: ModelCollider,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: at,
            rotation_y_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: gamecraft_world::Scale::ONE,
            components: vec![Component::Model(Model {
                asset: "models/crate.glb".into(),
                scale: 2.0,
                solid,
                collider,
                visible: true,
                lod_distances_m: None,
                draw_distance_m: None,
                attachments: Vec::new(),
                wears: Vec::new(),
                emissive: None,
            })],
            layer: None,
        })
        .unwrap()
}

fn bounds() -> BTreeMap<String, ModelBounds> {
    BTreeMap::from([("models/crate.glb".to_string(), CRATE)])
}

fn walk_north(world: World, ticks: u32) -> ([f64; 3], Vec<[f64; 3]>) {
    let mut world = world;
    let id = add_character(&mut world, [0.2, 0.0, 0.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(0.0)).unwrap();
    let mut path = Vec::new();
    for _ in 0..ticks {
        sim.step(1);
        path.push(pos(&sim, id));
    }
    (pos(&sim, id), path)
}

#[test]
fn a_solid_model_blocks_like_its_turned_bounding_box() {
    for yaw in [30.0, 90.0] {
        let mut world = flat_world(0.0);
        with_model(&mut world, [0.0, 0.0, -4.0], yaw, true, ModelCollider::Box);
        world.set_model_bounds(bounds());
        let (end, path) = walk_north(world, 600);
        // Scaled by 2: half extents 1.2 and 0.8, the centre 0.2 m along the model's +X,
        // turned counter-clockwise seen from above.
        let (s, c) = gamecraft_math::deg_to_rad(yaw).psin_cos();
        let centre = [0.2 * c, -4.0 - 0.2 * s];
        for p in &path {
            let d = box_distance([p[0], p[2]], centre, [1.2, 0.8], yaw);
            assert!(
                d >= Character::default().radius_m - 1e-6,
                "{yaw}: {p:?}: {d}"
            );
        }
        if yaw == 90.0 {
            // Its local +X points north, so the centre is 0.2 m north of the base and the
            // near face 1.2 m south of the centre, at z = -3.0.
            let stop = -4.2 + 1.2 + Character::default().radius_m;
            assert!((end[2] - stop).abs() < 1e-6, "{end:?}");
        }
    }
}

#[test]
fn a_model_that_is_not_solid_or_has_no_bounds_is_walked_through() {
    for (solid, collider, give_bounds) in [
        (false, ModelCollider::Box, true),
        (true, ModelCollider::None, true),
        (true, ModelCollider::Box, false),
    ] {
        let mut world = flat_world(0.0);
        with_model(&mut world, [0.0, 0.0, -4.0], 0.0, solid, collider.clone());
        if give_bounds {
            world.set_model_bounds(bounds());
        }
        let (end, _) = walk_north(world, 600);
        assert!(
            end[2] < -10.0,
            "{solid} {collider:?} {give_bounds}: {end:?}"
        );
    }
}

#[test]
fn a_low_solid_model_is_a_step_to_stand_on() {
    let mut world = flat_world(0.0);
    let id = with_model(&mut world, [0.0, 0.0, -3.0], 0.0, true, ModelCollider::Box);
    world.set_model_bounds(BTreeMap::from([(
        "models/crate.glb".to_string(),
        ModelBounds {
            min: [-1.0, 0.0, -1.0],
            max: [1.0, 0.1, 1.0],
        },
    )]));
    let _ = id;
    let (_, path) = walk_north(world, 120);
    let top = path.iter().map(|p| p[1]).fold(f64::MIN, f64::max);
    assert!((top - 0.2).abs() < TOL, "it stood on the 0.2 m top: {top}");
}

#[test]
fn rays_hit_a_model_s_collider_box() {
    let mut world = flat_world(0.0);
    let id = with_model(&mut world, [0.0, 0.0, -4.0], 0.0, false, ModelCollider::Box);
    world.set_model_bounds(bounds());
    let found = ray::cast(
        &world,
        None,
        [0.4, 0.5, 0.0],
        [0.0, 0.0, -1.0],
        100.0,
        |_| false,
    )
    .unwrap();
    assert_eq!(found.entity, Some(id));
    assert!(
        (found.hit.distance_m - (4.0 - 0.8)).abs() < TOL,
        "{found:?}"
    );
    let mut none = flat_world(0.0);
    with_model(&mut none, [0.0, 0.0, -4.0], 0.0, true, ModelCollider::None);
    none.set_model_bounds(bounds());
    assert!(
        ray::cast(
            &none,
            None,
            [0.4, 0.5, 0.0],
            [0.0, 0.0, -1.0],
            100.0,
            |_| false
        )
        .is_none()
    );
}

#[test]
fn the_bounds_of_solid_models_are_part_of_the_state_hash() {
    let make = |b: ModelBounds| {
        let mut world = flat_world(0.0);
        with_model(&mut world, [0.0, 0.0, -4.0], 0.0, true, ModelCollider::Box);
        world.set_model_bounds(BTreeMap::from([("models/crate.glb".to_string(), b)]));
        Sim::new(world).unwrap().state_hash()
    };
    let mut wider = CRATE;
    wider.max[0] = 0.9;
    assert_ne!(make(CRATE), make(wider));
    assert_eq!(make(CRATE), make(CRATE));
    // A world without models hashes as before: bounds of assets nobody uses change nothing.
    let mut plain = flat_world(0.0);
    let before = Sim::new(plain.clone()).unwrap().state_hash();
    plain.set_model_bounds(bounds());
    assert_eq!(Sim::new(plain).unwrap().state_hash(), before);
}

#[test]
fn the_distances_of_a_model_s_levels_are_no_part_of_the_state_hash() {
    // What only changes a picture (where a model changes level, where it stops being drawn)
    // does not decide what moves next.
    let make = |lod: bool| {
        let mut world = flat_world(0.0);
        let id = with_model(&mut world, [0.0, 0.0, -4.0], 0.0, true, ModelCollider::Box);
        if lod {
            let mut m = world.entity(id).unwrap().model().unwrap().clone();
            m.lod_distances_m = Some(vec![40.0, 150.0]);
            m.draw_distance_m = Some(800.0);
            world
                .entity_mut(id)
                .unwrap()
                .set_component(Component::Model(m));
        }
        world.set_model_bounds(bounds());
        let text = world.to_json().unwrap();
        let hash = Sim::new(world).unwrap().state_hash();
        (hash, text)
    };
    let (plain, plain_text) = make(false);
    let (lod, lod_text) = make(true);
    assert_ne!(plain_text, lod_text, "the two worlds differ in their files");
    assert_eq!(plain, lod, "but not in what the simulation hashes");
}

// ---- An attachment's collider is its root's ----

/// A rifle 1 m long lying along its z (the muzzle forward, -Z), 0.06 m wide and 0.1 m high,
/// its base at the origin.
const RIFLE: ModelBounds = ModelBounds {
    min: [-0.03, 0.0, -0.5],
    max: [0.03, 0.1, 0.5],
};

/// The rifle's one socket: its muzzle, the middle of the front face.
fn rifle_sockets() -> BTreeMap<String, BTreeMap<String, gamecraft_world::Socket>> {
    BTreeMap::from([(
        "models/rifle.glb".to_string(),
        BTreeMap::from([(
            "muzzle".to_string(),
            gamecraft_world::Socket {
                position: [0.0, 0.05, -0.5],
                rotation: [0.0, 0.0, 0.0, 1.0],
                hides: Vec::new(),
                joint: None,
                local: Default::default(),
                covers: Vec::new(),
            },
        )]),
    )])
}

/// The rifle with a bayonet on its muzzle: a blade 0.4 m long forward of the muzzle and 0.02 m
/// thick, centred 0.2 m in front of the muzzle, that collides when `collider`. The rifle
/// stands with its base at `at`.
fn with_bayonet(world: &mut World, at: [f64; 3], own: ModelCollider, collider: bool) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Rifle".into(),
            position: at,
            components: vec![Component::Model(Model {
                asset: "models/rifle.glb".into(),
                scale: 1.0,
                solid: true,
                collider: own,
                visible: true,
                lod_distances_m: None,
                draw_distance_m: None,
                attachments: vec![gamecraft_world::Attachment {
                    collider: collider.then(|| {
                        gamecraft_world::AttachmentCollider::at([0.02, 0.02, 0.4], [0.0, 0.0, -0.2])
                    }),
                    ..gamecraft_world::Attachment::new("muzzle", "models/bayonet.glb")
                }],
                wears: Vec::new(),
                emissive: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world.set_model_bounds(BTreeMap::from([("models/rifle.glb".to_string(), RIFLE)]));
    world.set_model_sockets(rifle_sockets());
    world.entities().next().unwrap().id
}

/// A character walking south from 4 m north of the rifle at chest height: where it stops.
fn walked_into_rifle(own: ModelCollider, collider: bool) -> [f64; 3] {
    let mut world = flat_world(0.0);
    with_bayonet(&mut world, [0.0, 1.0, 0.0], own, collider);
    let id = add_character(&mut world, [0.0, 0.0, -4.0]);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, walk(180.0)).unwrap();
    sim.step(400);
    pos(&sim, id)
}

#[test]
fn a_character_stops_at_a_bayonet_s_tip_and_not_at_the_rifle_s_box() {
    let radius = Character::default().radius_m;
    // The rifle's own box alone: its muzzle at z = -0.5 stops the character a radius in
    // front of it.
    let plain = walked_into_rifle(ModelCollider::Box, false);
    assert!((plain[2] - (-0.5 - radius)).abs() < 1e-4, "{plain:?}");
    // With the bayonet's collider the tip is at z = -0.9: the character stops 0.4 m sooner.
    let tipped = walked_into_rifle(ModelCollider::Box, true);
    assert!((tipped[2] - (-0.9 - radius)).abs() < 1e-4, "{tipped:?}");
    assert!(plain[2] - tipped[2] > 0.39, "{plain:?} {tipped:?}");
    // The root's collision is the union: a rifle whose own collider is `none` is walked
    // through, and stops the character at the blade all the same.
    let union = walked_into_rifle(ModelCollider::None, true);
    assert!((union[2] - tipped[2]).abs() < 1e-6, "{union:?} {tipped:?}");
}

#[test]
fn a_shot_at_the_suppressor_hits_it_and_names_it() {
    // The rifle lies across the way (turned 90 degrees, its muzzle towards -X) with its
    // base at [0.7, 1.44, -3]: its own box is x 0.2 to 1.2, a suppressor on the muzzle
    // (0.04 m thick, 0.3 m long, centred 0.2 m in front of it) is x -0.15 to 0.15.
    let mut world = World::new("range", 11);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let rifle = with_bayonet(&mut world, [0.7, 1.44, -3.0], ModelCollider::Box, true);
    world.entity_mut(rifle).unwrap().rotation_y_deg = 90.0;
    // The suppressor's box is 1.48 to 1.50 m up and x -0.2 to 0.2, the rifle's own 1.44 to
    // 1.54 and x 0.2 to 1.2. A ray from in front of the muzzle along the shot's way, at 1.49,
    // meets the suppressor before the rifle, and names it by its path.
    let strike = ray::strike_in(
        &world,
        None,
        None,
        [-5.0, 1.49, -3.0],
        [1.0, 0.0, 0.0],
        100.0,
        |_| false,
    )
    .unwrap();
    assert_eq!(strike.found.entity, Some(rifle));
    assert_eq!(
        strike.found.attachment.as_deref(),
        Some(&["muzzle".to_string()][..])
    );
    assert!(
        (strike.found.hit.distance_m - 4.8).abs() < TOL,
        "{strike:?}"
    );
    // Its far side, and nothing of the rifle before its own box at 5.2 m.
    let exit = strike.exit.unwrap();
    assert!((exit.distance_m - 5.2).abs() < TOL, "{strike:?}");
    for (found, want) in strike.found.hit.normal.into_iter().zip([-1.0, 0.0, 0.0]) {
        assert!((found - want).abs() < TOL, "{strike:?}");
    }
    // A ray above the suppressor, through the rifle's own box, names no attachment.
    let own = ray::cast(
        &world,
        None,
        [-5.0, 1.52, -3.0],
        [1.0, 0.0, 0.0],
        100.0,
        |_| false,
    )
    .unwrap();
    assert_eq!(own.entity, Some(rifle));
    assert_eq!(own.attachment, None);
    assert!((own.hit.distance_m - 5.2).abs() < TOL, "{own:?}");

    // A round fired along that way: its hit event names the suppressor too.
    world.set_ammo_catalog(vec![
        serde_json::from_value(serde_json::json!({
            "id": "ball", "name": "a ball round", "calibre": "standard",
            "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0
        }))
        .unwrap(),
    ]);
    let gun = world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [-5.0, 0.0, -3.0],
            components: vec![Component::Launcher(gamecraft_world::Launcher {
                muzzle_velocity_mps: 800.0,
                mass_kg: 0.01,
                ballistic_coefficient: 200.0,
                dispersion_mrad: 0.0,
                rate_s: 0.1,
                magazine: 5,
                reload_s: 1.0,
                muzzle_height_m: 1.49,
                max_flight_s: 60.0,
                loadout: Some(vec![gamecraft_world::AmmoRun {
                    ammo: "ball".into(),
                    n: 1,
                }]),
                ..gamecraft_world::Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    // East, the way the ray went.
    sim.fire(gun, Some(-90.0), Some(0.0)).unwrap().unwrap();
    sim.step(60);
    let hits: Vec<gamecraft_sim::EventKind> = sim
        .take_events()
        .iter()
        .filter_map(|e| match &e.kind {
            gamecraft_sim::EventKind::Hit { .. } => Some(e.kind.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let gamecraft_sim::EventKind::Hit {
        target,
        attachment,
        point,
        ..
    } = &hits[0]
    else {
        panic!("{hits:?}")
    };
    assert_eq!(*target, Some(rifle));
    assert_eq!(attachment.as_deref(), Some(&["muzzle".to_string()][..]));
    assert!(
        (point[0] + 0.2).abs() < 1e-3 && (point[2] + 3.0).abs() < 0.05,
        "{hits:?}"
    );
}
