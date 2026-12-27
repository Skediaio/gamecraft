//! A body that falls (`docs/design/death.md`, *Step 1*, *Tests*): the fall that is chosen, and
//! that the box of the body stays on this side of walls, railings and doors, on the ground and
//! on slopes, lands in the time a free fall takes, lies still, and is met where it lies.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use crate::common;

use common::{add_shape, flat_world, noise_world, pos, walk};
use gamecraft_math::{DQuat, DVec3, Rng, yaw_forward};
use gamecraft_sim::collapse::{FALL_PROBES_A_TICK, FallStage, Fallen, SETTLING_MAX};
use gamecraft_sim::stance::Stance;
use gamecraft_sim::{BrainState, DT, EventKind, Input, Sim};
use gamecraft_world::limits::{COLLAPSE_MASS_MAX_KG, COLLAPSE_MASS_MIN_KG, COLLAPSE_PUSH_MAX};
use gamecraft_world::{
    Behaviour, BehaviourMode, BodySide, Character, ClipFall, Collapse, Component, Door, DoorWant,
    EntityDraft, EntityId, FallStance, Health, HitZone, HitZones, Launcher, LiesOn, Model,
    ModelBounds, ModelClip, ModelCollider, ModelMesh, ModelMeshes, Shape, ShapeKind, Tags, Terrain,
    TerrainSource, TriMesh, World,
};

/// The record says how the body stood when it went down (`Fallen::began_prone`,
/// `Fallen::began_in`), for the picture: a host hands over the posture of a body that lies, so
/// the stance it fell from is the simulation's to say. Read-only: no hash changes.
#[test]
fn a_fall_s_record_says_whether_the_body_already_lay_prone_and_the_box_it_began_in() {
    let mut world = flat_world(0.0);
    let stood = man(&mut world, [0.0, 0.0, 0.0], 0.0);
    let lay = man(&mut world, [4.0, 0.0, 0.0], 0.0);
    // A gun at the height of a body that lies: over it otherwise.
    let low_gun = EntityDraft {
        name: "gun".into(),
        position: [4.0, 0.0, -0.36],
        components: vec![Component::Launcher(Launcher {
            muzzle_velocity_mps: 922.0,
            mass_kg: 0.00402,
            dispersion_mrad: 0.0,
            damage_per_joule: 1.0,
            muzzle_height_m: 0.2,
            sound_range_m: 0.0,
            ..Launcher::default()
        })],
        ..EntityDraft::default()
    };
    let gun_lay = world.add_entity(low_gun).unwrap();
    let gun_stood = gun(&mut world, [0.0, 0.0, 0.0], 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(
        lay,
        Input {
            stance: Stance::Prone,
            ..Input::default()
        },
    )
    .unwrap();
    // Until it lies: its box is no taller than a body that lies.
    for _ in 0..600 {
        sim.step(1);
        if sim.posture(lay).is_some_and(|p| p.upright < 0.25) {
            break;
        }
    }
    let upright = sim.posture(lay).map_or(1.0, |p| p.upright);
    assert!(upright < 0.25, "it lies: {upright}");
    // Both downed from ahead, in one tick.
    sim.step(1);
    sim.fire(gun_lay, Some(180.0), Some(0.0)).unwrap();
    sim.fire(gun_stood, Some(180.0), Some(0.0)).unwrap();
    sim.step(1);
    assert!(
        sim.world().entity(lay).is_some_and(|e| e.is_down()),
        "the prone body went down"
    );
    let lay_record = sim.fallen(lay).expect("it fell");
    assert!(lay_record.began_prone(), "it lay prone when it went down");
    near_box(
        lay_record.began_in(),
        [0.6, 1.8, 0.25],
        "a box as long as it is tall",
    );

    // The one that stood, downed in the same tick.
    assert!(
        sim.world().entity(stood).is_some_and(|e| e.is_down()),
        "the standing body went down"
    );
    let stood_record = sim.fallen(stood).expect("it fell");
    assert!(!stood_record.began_prone(), "it stood when it went down");
    near_box(
        stood_record.began_in(),
        [0.6, 1.8, 0.25],
        "its collider's height long",
    );
    let hash = sim.state_hash();
    // Reading changes nothing.
    let _ = (
        stood_record.began_prone(),
        stood_record.began_in(),
        stood_record.down_s(),
    );
    sim.step(1);
    assert_ne!(
        sim.state_hash(),
        hash,
        "the world goes on (the reads did not freeze it)"
    );
}

fn near_box(got: [f64; 3], want: [f64; 3], what: &str) {
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 1.0e-6, "{what}: {got:?} against {want:?}");
    }
}

/// How far a corner may be in what is solid, metres.
const IN_M: f64 = 0.05;
/// Free fall, metres per second squared.
const G: f64 = 9.81;

fn health(current: f64) -> Component {
    Component::Health(Health {
        max: 100.0,
        current,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    })
}

/// A character that falls, at `at`, facing `yaw_deg`.
fn man(world: &mut World, at: [f64; 3], yaw_deg: f64) -> EntityId {
    world.environment.wind_speed_mps = 0.0;
    world
        .add_entity(EntityDraft {
            name: "man".into(),
            position: at,
            rotation_y_deg: yaw_deg,
            components: vec![Component::Character(Character::falling()), health(100.0)],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A gun right by the body at `at`, on the side `from_deg` of it, that kills with one round.
fn gun(world: &mut World, at: [f64; 3], from_deg: f64) -> EntityId {
    let f = yaw_forward(from_deg);
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [at[0] + 0.36 * f.x, at[1], at[2] + 0.36 * f.z],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                dispersion_mrad: 0.0,
                damage_per_joule: 1.0,
                muzzle_height_m: 1.1,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A run of `world` in which `who` is hit from the side `from_deg` in the second tick.
fn hit_from(mut world: World, who: EntityId, from_deg: f64) -> Sim {
    let at = world.entity(who).unwrap().position;
    let gun = gun(&mut world, at, from_deg);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    sim.fire(gun, Some(from_deg + 180.0), Some(0.0)).unwrap();
    sim.step(1);
    assert!(
        sim.world().entity(who).unwrap().is_down(),
        "the round from {from_deg} did not down it"
    );
    sim
}

fn kill(sim: &mut Sim, who: EntityId) {
    let mut next = sim.world().clone();
    next.entity_mut(who).unwrap().set_component(health(0.0));
    sim.replace_world(next).unwrap();
}

fn corners(f: &Fallen) -> Vec<DVec3> {
    let turn = DQuat::from_array(f.pose.rotation);
    let centre = DVec3::from_array(f.pose.position);
    let half = DVec3::from_array(f.size) * 0.5;
    let mut out = Vec::new();
    for x in [-1.0, 1.0] {
        for y in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                out.push(centre + turn * (half * DVec3::new(x, y, z)));
            }
        }
    }
    out
}

/// Steps until `who` rests, `check` after every tick; the ticks it took.
fn until_rest(sim: &mut Sim, who: EntityId, most: u64, check: impl Fn(&Sim, &Fallen)) -> u64 {
    for tick in 0..most {
        let fallen = sim.fallen(who).expect("it fell");
        check(sim, fallen);
        if fallen.stage == FallStage::Resting {
            return tick;
        }
        sim.step(1);
    }
    panic!("not at rest after {most} ticks: {:?}", sim.fallen(who));
}

fn apart(a: f64, b: f64) -> f64 {
    gamecraft_math::wrap_deg_signed(a - b).abs()
}

// ---------------------------------------------------------------- 1: the choice

#[test]
fn a_body_falls_away_from_what_hit_it() {
    for (from, fall, lies) in [
        (0.0, "fall_back", LiesOn::Supine),
        (180.0, "fall_front", LiesOn::Prone),
        (90.0, "fall_right", LiesOn::Supine),
        (-90.0, "fall_left", LiesOn::Supine),
    ] {
        for yaw in [0.0, 37.0, 200.0] {
            let mut world = flat_world(0.0);
            let who = man(&mut world, [0.0; 3], yaw);
            let mut sim = hit_from(world, who, yaw + from);
            let f = sim.fallen(who).unwrap().clone();
            assert_eq!((f.fall.as_str(), f.own, f.lies), (fall, true, lies));
            assert!(apart(f.to_deg, yaw + from + 180.0) < 1.0, "{f:?}");
            until_rest(&mut sim, who, 300, |_, _| {});
            let f = sim.fallen(who).unwrap();
            let up = DQuat::from_array(f.pose.rotation) * DVec3::Y;
            let head = gamecraft_math::yaw_of(up.x, up.z).unwrap();
            assert!(up.y.abs() < 0.05, "it lies: {up:?}");
            assert!(apart(head, yaw + from + 180.0) < 5.0, "{head} for {from}");
            // What it lies on is down: its chest is away from the ground, or on it.
            let chest = DQuat::from_array(f.pose.rotation) * DVec3::NEG_Z;
            let up_or_down = if lies == LiesOn::Prone { -1.0 } else { 1.0 };
            assert!(chest.y * up_or_down > 0.99, "{chest:?} for {lies:?}");
        }
    }
}

fn model(asset: &str, collider: ModelCollider) -> Model {
    Model {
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
    }
}

const SOLDIER: &str = "models/soldier.glb";

fn clip(name: &str, stance: FallStance, from: BodySide, moving: Option<bool>) -> ModelClip {
    ModelClip {
        name: name.into(),
        duration_s: 1.0,
        loops: false,
        fall: Some(Box::new(ClipFall {
            stance: vec![stance],
            hit_from: vec![from],
            moving,
            head: from.opposite(),
            lies: LiesOn::Supine,
            down_s: 0.8,
            size: Some([0.7, 1.75, 0.3]),
        })),
    }
}

#[test]
fn the_falls_of_a_model_are_chosen_by_stance_side_and_movement() {
    let mut world = flat_world(0.0);
    let who = man(&mut world, [0.0; 3], 0.0);
    world
        .entity_mut(who)
        .unwrap()
        .set_component(Component::Model(model(SOLDIER, ModelCollider::default())));
    world.set_model_clips(BTreeMap::from([(
        SOLDIER.to_string(),
        vec![
            clip(
                "stand_front",
                FallStance::Stand,
                BodySide::Front,
                Some(false),
            ),
            clip("run_front", FallStance::Stand, BodySide::Front, Some(true)),
            clip("stand_back", FallStance::Stand, BodySide::Back, None),
            clip("crouch_front", FallStance::Crouch, BodySide::Front, None),
            clip("crouch_left", FallStance::Crouch, BodySide::Left, None),
        ],
    )]));
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let first = |sim: &Sim, from: f64| sim.inspect_collapse(who, Some(from)).unwrap().fall;
    assert_eq!(first(&sim, 0.0), "stand_front");
    assert_eq!(first(&sim, 180.0), "stand_back");
    // Nothing for the left while it stands: the stance goes before the side.
    let plan = sim.inspect_collapse(who, Some(90.0)).unwrap();
    assert_eq!(plan.from, Some(BodySide::Left));
    assert!(plan.fall.starts_with("stand_") || plan.fall == "run_front");
    assert!(!plan.falls[0].fits[1]);
    // It runs ahead.
    sim.set_input(who, walk(0.0)).unwrap();
    sim.step(60);
    let plan = sim.inspect_collapse(who, Some(0.0)).unwrap();
    assert_eq!((plan.fall.as_str(), plan.moving), ("run_front", true));
    // It crouches.
    sim.set_input(
        who,
        gamecraft_sim::Input {
            stance: gamecraft_sim::Stance::Crouch,
            ..Default::default()
        },
    )
    .unwrap();
    sim.step(60);
    assert_eq!(first(&sim, 0.0), "crouch_front");
    assert_eq!(first(&sim, 90.0), "crouch_left");
    // Reading it changed nothing.
    let hash = sim.state_hash();
    let _ = first(&sim, 0.0);
    assert_eq!(sim.state_hash(), hash);
}

#[test]
fn without_the_block_nobody_falls() {
    let mut world = flat_world(0.0);
    let who = man(&mut world, [0.0; 3], 0.0);
    world
        .entity_mut(who)
        .unwrap()
        .character_mut()
        .unwrap()
        .collapse = None;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    kill(&mut sim, who);
    sim.step(60);
    assert!(sim.fallen(who).is_none());
    assert!(sim.inspect_collapse(who, None).is_none());
}

// ---------------------------------------------------------------- 2: walls

/// No corner of the box is in the solid box `size` whose base is at `base` (not turned) by
/// more than [`IN_M`], and none of its middle line is past it on the way `out`.
fn outside(f: &Fallen, base: [f64; 3], size: [f64; 3]) {
    // Points all over the box: a thin railing passes between corners.
    let turn = DQuat::from_array(f.pose.rotation);
    let centre = DVec3::from_array(f.pose.position);
    let half = DVec3::from_array(f.size) * 0.5;
    let steps = |n: i32| (0..=n).map(move |i| 2.0 * f64::from(i) / f64::from(n) - 1.0);
    for y in steps(36) {
        for x in steps(4) {
            for z in steps(2) {
                let p = centre + turn * (half * DVec3::new(x, y, z));
                let deep = [
                    0.5 * size[0] - (p.x - base[0]).abs(),
                    (p.y - base[1]).min(base[1] + size[1] - p.y),
                    0.5 * size[2] - (p.z - base[2]).abs(),
                ]
                .into_iter()
                .fold(f64::INFINITY, f64::min);
                assert!(deep <= IN_M, "{deep:.3} m in it at {p:?}: {f:?}");
            }
        }
    }
}

#[test]
fn a_body_never_goes_beyond_a_wall() {
    // The wall's face is 0.4 m north of the man.
    for n in 0..16 {
        let from = 22.5 * f64::from(n);
        let mut world = flat_world(0.0);
        add_shape(
            &mut world,
            ShapeKind::Box,
            [8.0, 3.0, 0.2],
            [0.0, 0.0, -0.5],
            0.0,
            true,
        );
        let who = man(&mut world, [0.0; 3], 0.0);
        let mut sim = hit_from(world, who, from);
        until_rest(&mut sim, who, 400, |_, f| {
            for corner in corners(f) {
                assert!(corner.z > -0.4 - IN_M, "hit from {from}: {corner:?} {f:?}");
            }
        });
    }
}

#[test]
fn a_body_never_goes_beyond_a_wall_of_triangles() {
    const WALL: &str = "models/wall.glb";
    // The two faces of a wall 8 m wide, 3 m high and 0.2 m thick, its base at the origin.
    let mut points = Vec::new();
    let mut triangles: Vec<u32> = Vec::new();
    for z in [-0.1, 0.1] {
        let first = points.len() as u32;
        points.extend([[-4.0, 0.0, z], [4.0, 0.0, z], [4.0, 3.0, z], [-4.0, 3.0, z]]);
        triangles.extend([0, 1, 2, 0, 2, 3].map(|n| first + n));
    }
    let mesh = TriMesh::new(points, triangles);
    for n in 0..16 {
        let from = 22.5 * f64::from(n);
        let mut world = flat_world(0.0);
        world.set_model_bounds(BTreeMap::from([(
            WALL.to_string(),
            ModelBounds {
                min: [-4.0, 0.0, -0.1],
                max: [4.0, 3.0, 0.1],
            },
        )]));
        world.set_model_meshes(BTreeMap::from([(
            WALL.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "wall_collider".into(),
                    material: None,
                    mesh: mesh.clone(),
                }],
                notes: Vec::new(),
            },
        )]));
        world
            .add_entity(EntityDraft {
                name: "wall".into(),
                position: [0.0, 0.0, -0.5],
                components: vec![Component::Model(model(WALL, ModelCollider::Trimesh))],
                ..EntityDraft::default()
            })
            .unwrap();
        let who = man(&mut world, [0.0; 3], 0.0);
        let mut sim = hit_from(world, who, from);
        until_rest(&mut sim, who, 400, |_, f| {
            for corner in corners(f) {
                assert!(corner.z > -0.4 - IN_M, "hit from {from}: {corner:?} {f:?}");
            }
        });
    }
}

#[test]
fn a_body_in_a_corner_stays_in_it() {
    for n in 0..16 {
        let from = 22.5 * f64::from(n);
        let mut world = flat_world(0.0);
        for (size, at) in [
            ([8.0, 3.0, 0.2], [0.0, 0.0, -0.5]),
            ([0.2, 3.0, 8.0], [-0.5, 0.0, 0.0]),
        ] {
            add_shape(&mut world, ShapeKind::Box, size, at, 0.0, true);
        }
        let who = man(&mut world, [0.0; 3], 0.0);
        let mut sim = hit_from(world, who, from);
        until_rest(&mut sim, who, 400, |_, f| {
            for corner in corners(f) {
                assert!(
                    corner.z > -0.4 - IN_M && corner.x > -0.4 - IN_M,
                    "hit from {from}: {corner:?} {f:?}"
                );
            }
        });
    }
}

#[test]
fn a_body_by_a_bridge_railing_stays_on_the_deck() {
    // A deck 3 m over the water with a railing 6 cm thick and 1.1 m high, 0.6 m from the feet:
    // the layout a game met it in, where the head ended 1.2 m outside.
    let rail = ([12.0, 1.1, 0.06], [0.0, 3.0, -0.63]);
    for n in 0..16 {
        let from = 22.5 * f64::from(n);
        let mut world = flat_world(-4.0);
        add_shape(
            &mut world,
            ShapeKind::Box,
            [12.0, 0.4, 4.0],
            [0.0, 2.6, 1.3],
            0.0,
            true,
        );
        add_shape(&mut world, ShapeKind::Box, rail.0, rail.1, 0.0, true);
        world
            .add_entity(EntityDraft {
                name: "river".into(),
                components: vec![Component::Water(gamecraft_world::Water::new(
                    0.0,
                    vec![[-20.0, -20.0], [20.0, -20.0], [20.0, 20.0], [-20.0, 20.0]],
                ))],
                ..EntityDraft::default()
            })
            .unwrap();
        let who = man(&mut world, [0.0, 3.0, 0.0], 0.0);
        let mut sim = hit_from(world, who, from);
        until_rest(&mut sim, who, 400, |_, f| outside(f, rail.1, rail.0));
        for corner in corners(sim.fallen(who).unwrap()) {
            assert!(corner.z > -0.6 - IN_M, "hit from {from}: {corner:?}");
            assert!(corner.y > 3.0 - IN_M, "hit from {from}: {corner:?}");
        }
    }
}

/// A shop front along x at `z`: two walls and a door of 0.9 m between them.
fn shop_front(world: &mut World, z: f64, door: Door) -> EntityId {
    for x in [-3.45, 3.45] {
        add_shape(
            world,
            ShapeKind::Box,
            [6.0, 3.0, 0.3],
            [x, 0.0, z],
            0.0,
            true,
        );
    }
    world
        .add_entity(EntityDraft {
            name: "door".into(),
            position: [0.0, 0.0, z],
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
        .unwrap()
}

#[test]
fn a_body_before_a_closed_door_stays_before_it() {
    // The door's face 0.75 m from the feet: the other layout, where only the feet showed.
    for n in 0..16 {
        let from = 22.5 * f64::from(n);
        let mut world = flat_world(0.0);
        shop_front(&mut world, -0.77, Door::new());
        let who = man(&mut world, [0.0; 3], 0.0);
        let mut sim = hit_from(world, who, from);
        until_rest(&mut sim, who, 400, |_, f| {
            for corner in corners(f) {
                assert!(corner.z > -0.75 - IN_M, "hit from {from}: {corner:?} {f:?}");
            }
        });
    }
}

#[test]
fn a_body_that_ran_at_a_wall_stops_at_it() {
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [8.0, 3.0, 0.2],
        [0.0, 0.0, -5.1],
        0.0,
        true,
    );
    let who = man(&mut world, [0.0; 3], 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(
        who,
        gamecraft_sim::Input {
            run: true,
            ..walk(0.0)
        },
    )
    .unwrap();
    while pos(&sim, who)[2] > -4.0 {
        sim.step(1);
    }
    kill(&mut sim, who);
    sim.step(1);
    assert_ne!(sim.fallen(who).unwrap().velocity.linear, [0.0; 3]);
    until_rest(&mut sim, who, 400, |_, f| {
        for corner in corners(f) {
            assert!(corner.z > -5.0 - IN_M, "{corner:?} {f:?}");
        }
    });
}

// ---------------------------------------------------------------- 3, 4: the ground

#[test]
fn a_body_is_never_through_the_ground() {
    let mut rng = Rng::new(11);
    let mut world = noise_world(5, 12.0, 24.0);
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    let mut men = Vec::new();
    for _ in 0..200 {
        let [x, z] = [0, 1].map(|_| rng.range(-100.0, 100.0));
        let at = [x, field.height_at(x, z).unwrap(), z];
        men.push(man(&mut world, at, rng.range(-180.0, 180.0)));
    }
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    // In turns: more than may settle at once is another test's.
    for some in men.chunks(40) {
        let mut next = sim.world().clone();
        for id in some {
            next.entity_mut(*id).unwrap().set_component(health(0.0));
        }
        sim.replace_world(next).unwrap();
        for tick in 0..420 {
            sim.step(1);
            for id in some {
                let f = sim.fallen(*id).unwrap();
                for corner in corners(f) {
                    let ground = sim
                        .heights()
                        .unwrap()
                        .height_at(corner.x, corner.z)
                        .unwrap();
                    assert!(
                        corner.y > ground - IN_M,
                        "tick {tick}: {:.3} m under at {corner:?}: {f:?}",
                        ground - corner.y
                    );
                }
            }
        }
        for id in some {
            assert_eq!(sim.fallen(*id).unwrap().stage, FallStage::Resting);
        }
    }
}

/// A plane that rises to the north by `deg`.
fn slope(deg: f64) -> World {
    let mut world = World::new("slope", 7);
    let rise = 32.0 * gamecraft_math::Portable::ptan(gamecraft_math::deg_to_rad(deg));
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![rise, rise, -rise, -rise].into(),
        },
        ..Default::default()
    });
    world
}

#[test]
fn a_body_lies_along_the_slope_and_rests() {
    for deg in [0.0, 8.0, 14.0, 20.0] {
        for from in [0.0, 90.0, 180.0, 225.0] {
            let mut world = slope(deg);
            let who = man(&mut world, [0.0; 3], 0.0);
            let mut sim = hit_from(world, who, from);
            let ticks = until_rest(&mut sim, who, 300, |_, _| {});
            assert!(ticks < 300);
            let f = sim.fallen(who).unwrap();
            let turn = DQuat::from_array(f.pose.rotation);
            let normal = {
                let n = turn * DVec3::Z;
                if n.y < 0.0 { -n } else { n }
            };
            let (sin, cos) = gamecraft_math::Portable::psin_cos(gamecraft_math::deg_to_rad(deg));
            let off = normal.dot(DVec3::new(0.0, cos, sin)).min(1.0);
            let off = gamecraft_math::rad_to_deg(gamecraft_math::Portable::pacos(off));
            assert!(
                off < 2.0,
                "{deg} degrees, hit from {from}: {off:.2} off, {f:?}"
            );
        }
    }
}

// ---------------------------------------------------------------- 5: off the ground

#[test]
fn a_body_in_the_air_falls_as_everything_does() {
    let mut world = flat_world(0.0);
    let who = man(&mut world, [0.0, 12.0, 0.0], 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(2);
    kill(&mut sim, who);
    sim.step(1);
    let start = sim.fallen(who).unwrap().clone();
    assert_eq!(start.stage, FallStage::Settling);
    for n in 1..60u32 {
        sim.step(1);
        let f = sim.fallen(who).unwrap();
        let t = f64::from(n) * DT;
        let v = start.velocity.linear[1];
        let want = start.pose.position[1] + v * t - 0.5 * G * t * t;
        // Two ticks of its speed.
        let slack = 2.0 * DT * (v.abs() + G * t) + 1e-3;
        let has = f.pose.position[1];
        assert!((has - want).abs() < slack, "tick {n}: {has} for {want}");
    }
    until_rest(&mut sim, who, 600, |_, _| {});
    let f = sim.fallen(who).unwrap();
    assert!(f.pose.position[1] < 0.35, "it lies on the ground: {f:?}");
}

#[test]
fn a_body_at_an_edge_ends_on_the_ground_or_on_the_ledge() {
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [6.0, 3.0, 6.0],
        [0.0, 0.0, 3.0],
        0.0,
        true,
    );
    // Hit from behind, 0.2 m from the edge: its head goes out over it.
    let who = man(&mut world, [0.0, 3.0, 0.2], 0.0);
    let mut sim = hit_from(world, who, 180.0);
    until_rest(&mut sim, who, 900, |_, _| {});
    let f = sim.fallen(who).unwrap();
    assert!(f.pose.position[1] < 0.35, "it went over the edge: {f:?}");
    let entity = sim.world().entity(who).unwrap();
    assert!(entity.position[1].abs() < 0.2, "{:?}", entity.position);
}

// ---------------------------------------------------------------- 6: doors

#[test]
fn a_door_stops_at_a_body_and_an_opening_one_moves_it() {
    // Open, with the body across the doorway.
    let mut world = flat_world(0.0);
    let door = shop_front(
        &mut world,
        0.0,
        Door {
            open: true,
            ..Door::new()
        },
    );
    let who = man(&mut world, [0.0, 0.0, 0.8], 0.0);
    man(&mut world, [0.0, 0.0, 2.6], 0.0);
    let mut sim = hit_from(world, who, 180.0);
    until_rest(&mut sim, who, 400, |_, _| {});
    assert_eq!(sim.door_blocked_by(door), Some(who));

    // Closed, with the body on the side its panel opens to.
    let mut world = flat_world(0.0);
    let door = shop_front(&mut world, 0.0, Door::new());
    let who = man(&mut world, [0.45, 0.0, -0.5], -90.0);
    let opener = man(&mut world, [0.0, 0.0, 1.0], 0.0);
    let mut sim = hit_from(world, who, -90.0);
    until_rest(&mut sim, who, 400, |_, _| {});
    let lay = sim.fallen(who).unwrap().pose.position;
    sim.door_move(opener, door, DoorWant::Open).unwrap();
    sim.step(400);
    assert_eq!(sim.fallen(who).unwrap().stage, FallStage::Resting);
    let panel = sim.world().entity(door).unwrap();
    let f = sim.fallen(who).unwrap();
    let turn = {
        let half = 0.5 * gamecraft_math::deg_to_rad(panel.rotation_y_deg);
        let (sin, cos) = gamecraft_math::Portable::psin_cos(half);
        DQuat::from_xyzw(0.0, sin, 0.0, cos)
    };
    for corner in corners(f) {
        let p = turn.conjugate() * (corner - DVec3::from_array(panel.position));
        let deep = (0.45 - p.x.abs()).min(0.02 - p.z.abs());
        assert!(deep <= IN_M, "{deep:.3} in the panel: {f:?}");
    }
    assert_ne!(f.pose.position, lay, "the panel came through where it lay");
}

// ---------------------------------------------------------------- 7: what it lies on

#[test]
fn a_body_falls_when_what_it_lies_on_goes() {
    let mut world = flat_world(0.0);
    let table = add_shape(
        &mut world,
        ShapeKind::Box,
        [6.0, 2.0, 6.0],
        [0.0; 3],
        0.0,
        true,
    );
    let who = man(&mut world, [0.0, 2.0, 0.0], 0.0);
    let mut sim = hit_from(world, who, 0.0);
    until_rest(&mut sim, who, 400, |_, _| {});
    let f = sim.fallen(who).unwrap();
    assert_eq!(f.rests_on().collect::<Vec<_>>(), vec![table]);
    assert!(f.pose.position[1] > 2.0);
    let rested = |sim: &mut Sim| {
        let events = sim.take_events();
        events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::CameToRest { who: w, .. } if w == who))
            .count()
    };
    assert_eq!(rested(&mut sim), 1);
    let mut next = sim.world().clone();
    next.remove_entity(table).unwrap();
    sim.replace_world(next).unwrap();
    sim.step(1);
    assert_eq!(sim.fallen(who).unwrap().stage, FallStage::Settling);
    until_rest(&mut sim, who, 400, |_, _| {});
    assert!(sim.fallen(who).unwrap().pose.position[1] < 0.3);
    assert_eq!(rested(&mut sim), 0, "it is said once for a fall");
}

// ---------------------------------------------------------------- 8: what meets it

#[test]
fn a_round_meets_the_body_where_it_lies() {
    let shots = |height: f64, z: f64| {
        let mut world = flat_world(0.0);
        let who = man(&mut world, [0.0; 3], 0.0);
        world
            .entity_mut(who)
            .unwrap()
            .set_component(Component::HitZones(HitZones {
                zones: HitZone::defaults().to_vec(),
            }));
        // To the east of it, firing west across the body, which lies to the south.
        let side = world
            .add_entity(EntityDraft {
                name: "side gun".into(),
                position: [6.0, 0.0, z],
                components: vec![Component::Launcher(Launcher {
                    muzzle_velocity_mps: 900.0,
                    dispersion_mrad: 0.0,
                    muzzle_height_m: height,
                    sound_range_m: 0.0,
                    ..Launcher::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = hit_from(world, who, 0.0);
        until_rest(&mut sim, who, 400, |_, _| {});
        sim.take_events();
        sim.fire(side, Some(90.0), Some(0.0)).unwrap();
        sim.step(12);
        sim.take_events().into_iter().find_map(|e| match e.kind {
            EventKind::Hit {
                target: Some(met),
                zone,
                ..
            } if met == who => Some(zone.unwrap_or_default()),
            _ => None,
        })
    };
    assert_eq!(shots(0.12, 1.7).as_deref(), Some("head"));
    assert!(shots(0.12, 0.9).is_some());
    assert_eq!(shots(1.2, 0.0), None, "it stood there");
    assert_eq!(shots(0.12, -0.6), None, "nothing lies on that side");
}

// ---------------------------------------------------------------- 9, 11: the same every time

/// A busy place: a slope of boxes, a ledge, a door, and deaths in it over time.
fn busy() -> (World, Vec<EntityId>) {
    let mut world = noise_world(3, 4.0, 30.0);
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    let mut men = Vec::new();
    for n in 0..12 {
        let [x, z] = [f64::from(n % 4) * 5.0, f64::from(n / 4) * 5.0];
        let y = field.height_at(x, z).unwrap();
        add_shape(
            &mut world,
            ShapeKind::Box,
            [1.4, 0.8, 1.4],
            [x, y - 0.1, z],
            20.0 * f64::from(n),
            true,
        );
        men.push(man(&mut world, [x, y + 0.7, z], 30.0 * f64::from(n)));
    }
    (world, men)
}

#[test]
fn the_same_deaths_give_the_same_hash_and_a_copy_goes_on_alike() {
    let (world, men) = busy();
    let mut a = Sim::new(world.clone()).unwrap();
    let mut b = Sim::new(world).unwrap();
    let mut copy = None;
    for tick in 0..400u32 {
        if tick % 20 == 5
            && let Some(id) = men.get(tick as usize / 20)
        {
            kill(&mut a, *id);
            kill(&mut b, *id);
            if let Some(copy) = &mut copy {
                kill(copy, *id);
            }
        }
        if tick == 66 {
            copy = Some(a.clone());
        }
        a.step(1);
        b.step(1);
        assert_eq!(a.state_hash(), b.state_hash(), "tick {tick}");
        if let Some(copy) = &mut copy {
            copy.step(1);
            assert_eq!(a.state_hash(), copy.state_hash(), "the copy, tick {tick}");
        }
    }
    assert_eq!(a.all_fallen().len(), men.len());
}

#[test]
fn a_kept_world_has_its_dead_where_they_lay() {
    let (world, men) = busy();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    for id in &men {
        kill(&mut sim, *id);
    }
    sim.step(500);
    let lay: Vec<_> = men
        .iter()
        .map(|id| sim.fallen(*id).unwrap().clone())
        .collect();
    let kept = sim.into_world();
    let text = kept.to_json().unwrap();
    let kept: World = World::from_json(&text).unwrap();
    let mut again = Sim::new(kept).unwrap();
    again.step(30);
    for (id, was) in men.iter().zip(&lay) {
        let now = again.fallen(*id).unwrap();
        assert_eq!((now.pose, now.size), (was.pose, was.size));
        assert_eq!(now.stage, FallStage::Resting);
        assert_eq!(
            (&now.fall, now.own, now.lies),
            (&was.fall, was.own, was.lies)
        );
    }
    assert!(
        !again
            .take_events()
            .iter()
            .any(|e| matches!(e.kind, EventKind::CameToRest { .. }))
    );
}

#[test]
fn sixty_five_deaths_in_a_tick_stay_within_the_caps() {
    let mut world = flat_world(0.0);
    let men: Vec<EntityId> = (0..65)
        .map(|n| {
            let at = [f64::from(n % 9) * 1.2, 0.0, f64::from(n / 9) * 1.2];
            man(&mut world, at, 40.0 * f64::from(n))
        })
        .collect();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let mut next = sim.world().clone();
    for id in &men {
        next.entity_mut(*id).unwrap().set_component(health(0.0));
    }
    sim.replace_world(next).unwrap();
    for _ in 0..400 {
        sim.step(1);
        assert!(sim.tick_work().fall_probes <= FALL_PROBES_A_TICK);
        let settling = sim
            .all_fallen()
            .values()
            .filter(|f| f.stage == FallStage::Settling)
            .count();
        assert!(settling <= SETTLING_MAX, "{settling} settle at once");
    }
    assert_eq!(sim.all_fallen().len(), 65);
    assert!(
        sim.all_fallen()
            .values()
            .all(|f| f.stage == FallStage::Resting)
    );
}

// ---------------------------------------------------------------- up again, water, a push

#[test]
fn one_that_is_up_again_stands_on_free_ground() {
    let mut world = flat_world(0.0);
    let who = man(&mut world, [0.0; 3], 0.0);
    let mut sim = hit_from(world, who, 0.0);
    until_rest(&mut sim, who, 400, |_, _| {});
    let mut next = sim.world().clone();
    next.entity_mut(who).unwrap().set_component(health(50.0));
    sim.replace_world(next).unwrap();
    assert!(sim.fallen(who).is_none());
    sim.set_input(who, walk(0.0)).unwrap();
    let from = pos(&sim, who);
    sim.step(60);
    assert!(pos(&sim, who)[2] < from[2] - 0.5, "it walks again");
}

#[test]
fn a_push_carries_a_body_and_a_real_round_does_not() {
    let went = |push: f64| {
        let mut world = flat_world(0.0);
        let who = man(&mut world, [0.0; 3], 0.0);
        world
            .entity_mut(who)
            .unwrap()
            .character_mut()
            .unwrap()
            .collapse = Some(Collapse {
            push,
            ..Collapse::default()
        });
        let mut sim = hit_from(world, who, 0.0);
        until_rest(&mut sim, who, 600, |_, _| {});
        pos(&sim, who)[2]
    };
    assert!(went(1.0).abs() < 0.05, "a round throws nobody");
    assert!(went(50.0) > 0.2, "a game that asks for it gets it");
}

/// What a squad of three does in 20 s against a near and a far man, who fall or not: each
/// shot (tick, shooter), each change of a target (tick, shooter, whom) and each man down
/// (tick, who).
struct Fight {
    shots: Vec<(u64, EntityId)>,
    targets: Vec<(u64, EntityId, Option<EntityId>)>,
    downs: Vec<(u64, EntityId)>,
    men: [EntityId; 2],
}

fn fight(falls: bool) -> Fight {
    let mut world = flat_world(0.0);
    world.environment.wind_speed_mps = 0.0;
    world.environment.time_of_day_h = 12.0;
    let mut soldier = |name: &str, at: [f64; 3], falls: bool, more: Vec<Component>| {
        let character = if falls {
            Character::falling()
        } else {
            Character::default()
        };
        let mut components = vec![Component::Character(character), health(100.0)];
        components.extend(more);
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let squad = [-3.0, 0.0, 3.0].map(|x| {
        soldier(
            "red",
            [x, 0.0, 0.0],
            false,
            vec![
                Component::Launcher(Launcher {
                    muzzle_velocity_mps: 800.0,
                    mass_kg: 0.004,
                    dispersion_mrad: 0.0,
                    rate_s: 0.5,
                    magazine: 50,
                    damage_per_joule: 0.03,
                    muzzle_height_m: 1.5,
                    ..Launcher::default()
                }),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Guard,
                    team: "red".into(),
                    view_range_m: 150.0,
                    spot_time_s: 0.5,
                    reaction_s: 0.3,
                    ..Behaviour::default()
                }),
            ],
        )
    });
    let men = [[0.0, 0.0, -40.0], [12.0, 0.0, -60.0]].map(|at| {
        let blue = Component::Tags(Tags {
            tags: vec!["team:blue".into()],
        });
        soldier("blue", at, falls, vec![blue])
    });
    let mut sim = Sim::new(world).unwrap();
    let mut out = Fight {
        shots: Vec::new(),
        targets: Vec::new(),
        downs: Vec::new(),
        men,
    };
    let mut aims = [None; 3];
    for _ in 0..1200 {
        sim.step(1);
        let tick = sim.tick();
        for shots in sim.take_fired() {
            if shots.fired.fires() {
                out.shots.push((tick, shots.entity));
            }
        }
        for event in sim.take_events() {
            if let EventKind::Down { target, .. } = event.kind {
                out.downs.push((tick, target));
            }
        }
        for (red, aim) in squad.iter().zip(&mut aims) {
            let now = match sim.brain(*red).unwrap().state {
                BrainState::Alert { target, .. } | BrainState::Engage { target } => Some(target),
                _ => None,
            };
            // Down counts from the first tick: the tick after it, nobody has him as a target.
            if let Some(target) = now
                && let Some((since, _)) = out.downs.iter().find(|(_, who)| *who == target)
            {
                assert!(
                    tick <= since + 1,
                    "{red:?} aims at a man down since {since}"
                );
            }
            if now != *aim {
                out.targets.push((tick, *red, now));
                *aim = now;
            }
        }
        if falls {
            for (_, who) in &out.downs {
                assert!(sim.fallen(*who).is_some(), "it falls from its first tick");
            }
        }
    }
    out
}

#[test]
fn a_squad_goes_on_to_its_next_target_as_fast_when_bodies_fall() {
    let (on, off) = (fight(true), fight(false));
    let down: Vec<EntityId> = on.downs.iter().map(|(_, who)| *who).collect();
    assert_eq!(down, on.men, "each goes down once, the near one first");
    assert_eq!(on.downs, off.downs, "at the same ticks");
    assert_eq!(on.targets, off.targets);
    assert_eq!(on.shots, off.shots);
}

#[test]
fn a_body_at_an_edge_has_room_to_fall_over_it() {
    // The ledge is what it stands on: not in its way, whatever its end carves of its edge.
    let mut world = flat_world(0.0);
    add_shape(
        &mut world,
        ShapeKind::Box,
        [6.0, 3.0, 6.0],
        [0.0, 0.0, 3.0],
        0.0,
        true,
    );
    let who = man(&mut world, [0.0, 3.0, 0.2], 0.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let plan = sim.inspect_collapse(who, Some(180.0)).unwrap();
    assert_eq!(
        (plan.fall.as_str(), plan.to_deg),
        ("fall_front", 0.0),
        "{plan:#?}"
    );
    // Onto the ledge, away from the edge, there is room too; the railing of the deck test
    // is not what anybody stands on, and stays in the way.
    let plan = sim.inspect_collapse(who, Some(0.0)).unwrap();
    assert_eq!(plan.fall, "fall_back", "{plan:#?}");
}

// ---------------------------------------------------------------- hostile input

/// Whether every number of a record is a number.
fn sound(f: &Fallen) -> bool {
    f.size
        .iter()
        .chain(&f.pose.position)
        .chain(&f.pose.rotation)
        .chain(&f.velocity.linear)
        .chain(&f.velocity.angular)
        .all(|v| v.is_finite())
}

#[test]
fn a_body_of_its_lightest_and_of_its_heaviest_falls_and_rests() {
    for (mass_kg, push) in [
        (COLLAPSE_MASS_MIN_KG, COLLAPSE_PUSH_MAX),
        (COLLAPSE_MASS_MAX_KG, 0.0),
    ] {
        let mut world = flat_world(0.0);
        let who = man(&mut world, [0.0; 3], 0.0);
        world
            .entity_mut(who)
            .unwrap()
            .character_mut()
            .unwrap()
            .collapse = Some(Collapse {
            mass_kg,
            push,
            ..Collapse::default()
        });
        let mut sim = hit_from(world, who, 0.0);
        let ticks = until_rest(&mut sim, who, 600, |_, f| assert!(sound(f), "{f:?}"));
        assert!(ticks < 600, "{mass_kg} kg");
        assert!(
            sim.world()
                .entity(who)
                .is_some_and(|e| e.position.iter().all(|v| v.is_finite()))
        );
    }
}

#[test]
fn a_mass_or_a_push_outside_its_limits_is_refused() {
    for (collapse, field) in [
        (
            Collapse {
                mass_kg: COLLAPSE_MASS_MIN_KG - 0.5,
                ..Collapse::default()
            },
            "character.collapse.mass_kg",
        ),
        (
            Collapse {
                mass_kg: COLLAPSE_MASS_MAX_KG + 0.5,
                ..Collapse::default()
            },
            "character.collapse.mass_kg",
        ),
        (
            Collapse {
                mass_kg: f64::NAN,
                ..Collapse::default()
            },
            "character.collapse.mass_kg",
        ),
        (
            Collapse {
                mass_kg: 0.0,
                ..Collapse::default()
            },
            "character.collapse.mass_kg",
        ),
        (
            Collapse {
                push: -0.1,
                ..Collapse::default()
            },
            "character.collapse.push",
        ),
        (
            Collapse {
                push: COLLAPSE_PUSH_MAX + 0.5,
                ..Collapse::default()
            },
            "character.collapse.push",
        ),
    ] {
        let mut world = flat_world(0.0);
        let mut character = Character::falling();
        character.collapse = Some(collapse);
        let error = world
            .add_entity(EntityDraft {
                name: "man".into(),
                position: [0.0; 3],
                components: vec![Component::Character(character)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
}

#[test]
fn a_body_nearly_without_height_falls_and_rests() {
    for height_m in [0.001, 1e-6] {
        let mut world = flat_world(0.0);
        let mut character = Character::falling();
        character.height_m = height_m;
        character.radius_m = 0.5 * height_m;
        character.eye_height_m = height_m;
        let who = world
            .add_entity(EntityDraft {
                name: "man".into(),
                position: [0.0; 3],
                components: vec![Component::Character(character), health(100.0)],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        kill(&mut sim, who);
        sim.step(1);
        assert!(sound(sim.fallen(who).unwrap()), "{height_m} m");
        let ticks = until_rest(&mut sim, who, 600, |_, f| assert!(sound(f), "{f:?}"));
        assert!(ticks < 600, "{height_m} m");
        assert!(
            sim.world()
                .entity(who)
                .is_some_and(|e| e.position.iter().all(|v| v.is_finite()))
        );
    }
}

#[test]
fn a_body_removed_while_it_falls_leaves_nothing_behind() {
    for stage in [FallStage::Falling, FallStage::Settling, FallStage::Resting] {
        let mut world = flat_world(0.0);
        let who = man(&mut world, [0.0; 3], 0.0);
        let other = man(&mut world, [3.0, 0.0, 3.0], 0.0);
        let mut sim = hit_from(world, who, 0.0);
        kill(&mut sim, other);
        let mut seen = 0;
        while sim.fallen(who).unwrap().stage != stage {
            seen += 1;
            assert!(seen < 900, "never {stage:?}: {:?}", sim.fallen(who));
            sim.step(1);
        }
        let mut next = sim.world().clone();
        next.remove_entity(who).unwrap();
        sim.replace_world(next).unwrap();
        assert!(sim.fallen(who).is_none(), "{stage:?}");
        for _ in 0..300 {
            sim.step(1);
            assert!(sim.fallen(who).is_none(), "{stage:?}");
            assert!(sim.world().entity(who).is_none());
        }
        assert!(sim.fallen(other).is_some(), "the other one is left lying");
        assert!(sim.all_fallen().keys().all(|id| *id != who));
    }
}

// ---------------------------------------------------------------- 9: what a prefab leaves off

/// A prefab may leave a component off an instance (`removed_components`, 2026-12-26): the
/// instance has no trace of it. With its `health` left off, nothing can down a character that
/// has the block, so nothing falls: the round that downs the instance which kept its health
/// leaves it standing, as it leaves an entity that never had a health. The instance is that
/// entity as the simulation reads it, all but the link to its prefab; and the state hash being
/// taken of the running world's text too (`still`), the two hash apart on the link alone: with
/// the link the same, every tick hashes alike. `collapse` itself is a block of the `character`,
/// not a component to leave out (`gamecraft-world`,
/// `a_block_of_a_component_is_no_component_type_to_take_off`).
#[test]
fn an_instance_whose_prefab_left_off_its_health_stays_up_as_an_entity_without_it() {
    use gamecraft_world::{Prefab, Spawn};
    let soldier = || Prefab {
        id: "soldier".into(),
        name: "man".into(),
        components: vec![Component::Character(Character::falling()), health(100.0)],
        children: vec![],
    };
    // A run of one round. `whole`: an instance of the prefab, whole or with its health taken
    // off as `entity.remove_component` does; else an entity that never had the component.
    // `link`: that entity is given the instance's link to the prefab.
    let run = |whole: Option<bool>, link: bool| {
        let mut world = flat_world(0.0);
        world.put_prefab(soldier()).unwrap();
        let who = match whole {
            Some(whole) => {
                let id = world
                    .spawn_prefab(
                        "soldier",
                        Spawn {
                            name: Some("man".into()),
                            position: [0.0; 3],
                            ..Spawn::default()
                        },
                    )
                    .unwrap()
                    .id;
                if !whole {
                    world
                        .entity_mut(id)
                        .unwrap()
                        .remove_component("health")
                        .unwrap();
                    assert_eq!(world.removed_components_of(id), vec!["health".to_owned()]);
                }
                id
            }
            None => {
                let id = world
                    .add_entity(EntityDraft {
                        name: "man".into(),
                        position: [0.0; 3],
                        components: vec![Component::Character(Character::falling())],
                        ..EntityDraft::default()
                    })
                    .unwrap();
                if link {
                    world.entity_mut(id).unwrap().prefab = Some("soldier".into());
                }
                id
            }
        };
        let e = world.entity(who).unwrap();
        assert!(
            e.character().unwrap().collapse.is_some(),
            "it has the block"
        );
        assert_eq!(e.health().is_some(), whole == Some(true));
        world.environment.wind_speed_mps = 0.0;
        let gun = gun(&mut world, [0.0; 3], 90.0);
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        sim.fire(gun, Some(270.0), Some(0.0)).unwrap();
        let mut hashes = Vec::new();
        for _ in 0..180 {
            sim.step(1);
            hashes.push(sim.state_hash());
        }
        (sim, who, hashes)
    };
    let (left_off, a, hashes_a) = run(Some(false), false);
    let (plain, b, hashes_b) = run(None, false);
    let (whole, c, _) = run(Some(true), false);
    // The whole instance is downed by the round and falls.
    assert!(
        whole.world().entity(c).is_some_and(|e| e.is_down()),
        "the round downed the instance that kept its health"
    );
    assert!(whole.fallen(c).is_some(), "and its body fell");
    assert!(
        whole.posture(c).is_some_and(|p| p.laid.is_some()),
        "and lies"
    );
    // The one without its health is not downed and does not fall...
    for (sim, who, what) in [(&left_off, a, "the instance"), (&plain, b, "the entity")] {
        let e = sim.world().entity(who).unwrap();
        assert!(e.health().is_none(), "{what}: still no health");
        assert!(!e.is_down(), "{what}: not down");
        assert!(sim.fallen(who).is_none(), "{what}: nothing fell");
        assert!(
            sim.posture(who).is_none_or(|p| p.laid.is_none()),
            "{what}: it stands"
        );
    }
    // ...and is the entity that never had it, as the simulation reads them: all but the link.
    let mut as_entity = left_off.world().entity(a).unwrap().clone();
    as_entity.prefab = None;
    assert_eq!(
        as_entity,
        *plain.world().entity(b).unwrap(),
        "the instance without its health is the entity without it, but for the link"
    );
    // The state hash is taken of the running world's text too, so the two hash apart from the
    // first tick on the link alone: with the link the same, all 180 ticks hash alike.
    assert_ne!(hashes_a, hashes_b, "two documents hash apart");
    let (_, _, hashes_linked) = run(None, true);
    assert_eq!(
        hashes_a, hashes_linked,
        "the same document gives the same run, to the bit"
    );
}
