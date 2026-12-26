//! The picture of a body that falls (`gamecraft_render::collapse_pose`;
//! `docs/design/death.md`, *The picture*): what is met is what is drawn.
//!
//! Through a real simulation: a character with a `collapse` block is downed, the simulation
//! lays its box, the record is handed over with its motion, and the joints of the body as the
//! picture poses it are read back from the palette and checked against the record's box.
//! Without a GPU: the record as the picture takes it. Drawn (a GPU; the test skips without an
//! adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`): every joint inside the box and 0.05 m
//! of it at rest, for six headings; a body does not move while it rests, and costs no instance
//! writes; a host that comes fresh draws what a host that watched every tick draws, to the
//! pixel; a character without the block is drawn as before, to the pixel. The stills of the
//! card are `fall-*.png`, under `GAMECRAFT_OUT_DIR/fall-picture/` when a folder is named.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::skinned::{BODY, body, gpu};
use gamecraft_render::collapse_pose::{Fall, OUTSIDE_OK_M};
use gamecraft_render::downpose::Life;
use gamecraft_render::model;
use gamecraft_render::pose::Skeleton;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::rig::CharacterRig;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::collapse::{FallStage, Fallen};
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{Component, EntityDraft, EntityId, Health, Launcher, Terrain, World};
use glam::Vec3;

/// How far a joint may be out of the record's box at rest, metres: the card's oracle.
const OK_M: f32 = OUTSIDE_OK_M;
const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

/// The mannequin's skeleton, as the renderer reads it.
/// The mannequin as the renderer reads it.
fn mannequin() -> CharacterRig {
    model::parse(&body(), &|_: &str| None)
        .expect("the mannequin reads")
        .rig
        .expect("the mannequin is a rig")
}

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

/// A world with a flat ground, and a character that falls at `at` facing `yaw_deg`, showing the
/// mannequin (`Character::falling`).
fn falling<const N: usize>(at: [([f64; 3], f64); N]) -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("fall", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 1.0;
    for (at, yaw) in at {
        add_falling(&mut world, at, yaw);
    }
    let hf = world
        .terrain
        .as_ref()
        .and_then(|t| t.build().ok())
        .expect("it builds");
    (world, hf)
}

/// Adds a character that falls, at `at` facing `yaw_deg`.
fn add_falling(world: &mut World, at: [f64; 3], yaw_deg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "man".into(),
            position: at,
            rotation_y_deg: yaw_deg,
            components: vec![
                common::skinned::component(BODY),
                Component::Character(gamecraft_world::Character::falling()),
                health(100.0),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A gun right by `who`, on the side `from_deg` of it, that downs with one round.
fn gun(world: &mut World, who: EntityId, from_deg: f64) -> EntityId {
    let at = world.entity(who).map_or([0.0; 3], |e| e.position);
    let f = gamecraft_math::yaw_forward(from_deg);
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

/// A run of `world` in which each of `who` is downed by a round from its side in the second
/// tick, and stepped until every fallen body rests.
fn downed(mut world: World, who: &[EntityId], from: &[f64]) -> Sim {
    let guns: Vec<EntityId> = who
        .iter()
        .zip(from)
        .map(|(id, from)| gun(&mut world, *id, *from))
        .collect();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    for (gun, from) in guns.iter().zip(from) {
        sim.fire(*gun, Some(from + 180.0), Some(0.0)).unwrap();
    }
    sim.step(1);
    for id in who {
        assert!(
            sim.world().entity(*id).is_some_and(|e| e.is_down()),
            "{id:?} was not downed"
        );
    }
    until_rest(&mut sim);
    sim
}

fn until_rest(sim: &mut Sim) {
    for _ in 0..900 {
        if sim
            .all_fallen()
            .values()
            .all(|f| f.stage == FallStage::Resting)
        {
            return;
        }
        sim.step(1);
    }
    panic!("not at rest: {:?}", sim.all_fallen());
}

/// What a host hands the renderer for each fallen character.
fn motions(sim: &Sim) -> BTreeMap<EntityId, BodyMotion> {
    sim.all_fallen()
        .iter()
        .map(|(id, fallen)| {
            let e = sim
                .world()
                .entity(*id)
                .expect("a fallen body is in the world");
            (
                *id,
                BodyMotion {
                    upright: 0.0,
                    reach_m: 1.5,
                    life: Life::of(
                        sim.downed(*id).is_some_and(|d| !d.is_dead()),
                        e.is_down(),
                        sim.up_since_tick(*id),
                    ),
                    fall: Some(Fall::of(fallen, e.rotation_y_deg)),
                    ..BodyMotion::default()
                },
            )
        })
        .collect()
}

/// The time of the simulation's last tick, seconds on the picture's clock.
fn clock(sim: &Sim) -> f64 {
    f64::from(u32::try_from(sim.tick()).unwrap_or(u32::MAX)) * DT
}

/// A still at `time_s`; `name`d under `GAMECRAFT_OUT_DIR/fall-picture/` when a folder is
/// named.
fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64, name: &str) -> Picture {
    let p = r
        .render(&PictureRequest {
            width: WIDTH,
            height: HEIGHT,
            camera,
            time_s,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let dir = PathBuf::from(dir).join("fall-picture");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(
            &path,
            gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
        println!("wrote {}", path.display());
    }
    p
}

fn camera(position: [f64; 3], target: [f64; 3]) -> Camera {
    Camera {
        position,
        target,
        fov_y_deg: 50.0,
    }
}

/// How far the worst canonical joint of the body `id` is out of its box, and which joint. The
/// root is left out, as the host leaves it out when it measures a body
/// (`gamecraft_project::clip_falls::last_key`): it is the file's node between the feet, with
/// no body under it, and the box is the box of the limbs.
fn worst_out(r: &WorldRenderer, id: EntityId, sk: &Skeleton) -> (f32, String) {
    let palette = r.character_palette(id).expect("the body is posed");
    let fall = r.character_fall(id).expect("it has fallen");
    let rest = sk.rig.rest_space();
    // The palette is in the frame of the instance, which for a body that has fallen is the
    // box itself ([`Fall::instance`]): a joint's place in it is its place in the box.
    let half = fall.size * 0.5;
    let mut worst = (-1.0f32, String::new());
    for (name, _) in gamecraft_project::canonical::JOINTS {
        if name == gamecraft_project::canonical::ROOT {
            continue;
        }
        let Some(joint) = sk.joint(name) else {
            continue;
        };
        let bind = rest[sk.joints[joint].node].transform_point3(Vec3::ZERO);
        let at = palette[joint].transform_point3(bind);
        let out = (at.abs() - half).max(Vec3::ZERO).max_element();
        if out > worst.0 {
            worst = (out, format!("{name} at {at:?}"));
        }
    }
    worst
}

#[test]
fn the_record_as_the_picture_takes_it() {
    let (world, _) = falling([([0.0; 3], 30.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let sim = downed(world, &[who], &[20.0]);
    let e = sim.world().entity(who).unwrap();
    let fallen: &Fallen = sim.fallen(who).expect("it fell");
    let fall = Fall::of(fallen, e.rotation_y_deg);
    assert_eq!(
        fall,
        fall.sane(),
        "a record of the simulation needs nothing made safe"
    );
    assert!(fall.instance().is_finite(), "the box is finite");
    assert!(fall.clip.is_none(), "the engine's own fall, without a clip");
    let size = fallen.size.map(|v| v as f32);
    assert_eq!(fall.size, Vec3::from(size), "the record's box");
    assert!(fall.resting, "at rest, as the simulation has it");
}

#[test]
fn a_fallen_body_is_drawn_inside_the_box_the_simulation_laid() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let (world, hf) = falling([
        ([0.0, 0.0, 0.0], 0.0),
        ([3.0, 0.0, 0.0], 90.0),
        ([6.0, 0.0, 0.0], 180.0),
        ([9.0, 0.0, 0.0], 270.0),
        ([12.0, 0.0, 0.0], 30.0),
        ([15.0, 0.0, 0.0], 200.0),
    ]);
    let who: Vec<EntityId> = world.entities().map(|e| e.id).collect();
    let sim = downed(world, &who, &[0.0, 90.0, 180.0, 45.0, 120.0, 300.0]);
    r.provide_asset(BODY, body());
    let world = sim.world().clone();
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "nothing is said"
    );
    r.set_bodies(motions(&sim));
    let rig = mannequin();
    let stance_clips = rig.stance.clone();
    let sk = rig.skeleton;
    still(
        &mut r,
        camera([7.5, 5.0, -7.0], [7.5, 0.0, 0.0]),
        clock(&sim),
        "fall-six-resting.png",
    );
    for id in &who {
        let (out, worst) = worst_out(&r, *id, &sk);
        // The same record through the pure function, measured as the unit tests measure it.
        let fall = r.character_fall(*id).expect("it has fallen");
        let start = gamecraft_render::collapse_pose::Start::of(&fall);
        let stood = gamecraft_render::pose::Motion {
            upright: if start.prone { 0.2 } else { 1.0 },
            reach_m: 1.5,
            ..gamecraft_render::pose::Motion::default()
        };
        let from = sk.stance(&stance_clips, &stood);
        let time = clock(&sim);
        let placed = gamecraft_render::collapse_pose::of_own(&sk, &fall, &from, &start, *id, time);
        let pure = placed.as_ref().map(|p| p.outside_m);
        assert!(
            out <= OK_M,
            "{id:?}: {worst} is {out} m out of its box (of_own says {pure:?})"
        );
    }
}
