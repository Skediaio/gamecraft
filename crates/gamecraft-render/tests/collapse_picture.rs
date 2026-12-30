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

use common::skinned::{BODY, body, differing, gpu, gpu_pair};
use common::soldier::{WEAPON, read, slot, sockets_of};
use gamecraft_render::collapse_pose::{Fall, OUTSIDE_OK_M};
use gamecraft_render::downpose::Life;
use gamecraft_render::model;
use gamecraft_render::pose::Skeleton;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::rig::CharacterRig;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::collapse::{FallStage, Fallen};
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Launcher, Model, Terrain, Weapons, World,
};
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
    falling_slice(&at)
}

/// [`falling`] for any number of characters.
fn falling_slice(at: &[([f64; 3], f64)]) -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("fall", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.35;
    for &(at, yaw) in at {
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

/// The ground of the simulation's world, as the renderer takes it.
fn hf_of(sim: &Sim) -> gamecraft_world::HeightField {
    sim.world()
        .terrain
        .as_ref()
        .and_then(|t| t.build().ok())
        .expect("the ground builds")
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
    if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR").filter(|_| !name.is_empty()) {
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
        camera([7.5, 9.0, -9.5], [7.5, 0.0, 0.6]),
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

/// A body that rests stays where it is: the same picture half a second of breath later, and no
/// instance written in its place in between, though the bodies are handed over every frame as a
/// host does.
#[test]
fn a_body_that_rests_does_not_move_and_costs_no_instance_writes() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let (world, _) = falling([([0.0, 0.0, 0.0], 20.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let sim = downed(world, &[who], &[350.0]);
    r.provide_asset(BODY, body());
    let world = sim.world().clone();
    let hf = hf_of(&sim);
    r.sync(&world, Some(&hf));
    r.set_bodies(motions(&sim));
    let camera = camera([-2.2, 2.4, -3.6], [0.3, 0.2, 0.4]);
    let time = clock(&sim);
    let a = still(&mut r, camera, time, "fall-rest-0.png");
    let before = r.instance_writes();
    for _ in 0..10 {
        r.set_bodies(motions(&sim));
        let _ = still(&mut r, camera, time, "fall-rest-1.png");
    }
    let b = still(&mut r, camera, time, "fall-rest-1.png");
    assert_eq!(differing(&a, &b), 0, "a resting body does not move");
    assert_eq!(
        r.instance_writes(),
        before,
        "a resting body costs no instance writes"
    );
}

/// A host that comes fresh, with the world, the record and nothing else, draws what a host that
/// watched every tick of the fall draws: to the pixel.
#[test]
fn a_fresh_host_draws_what_a_watching_host_draws() {
    let Some((_guard, mut watching, mut fresh)) = gpu_pair() else {
        return;
    };
    let (mut world, _) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let gun = gun(&mut world, who, 30.0);
    let mut sim = Sim::new(world).unwrap();
    let hf = hf_of(&sim);
    watching.provide_asset(BODY, body());
    fresh.provide_asset(BODY, body());
    let camera = camera([-2.6, 2.6, -4.2], [0.2, 0.2, 0.4]);
    let mut watched = None;
    for tick in 0..200 {
        if tick == 1 {
            sim.fire(gun, Some(210.0), Some(0.0)).unwrap();
        }
        sim.step(1);
        let world = sim.world().clone();
        watching.sync(&world, Some(&hf));
        watching.set_bodies(motions(&sim));
        // No still of the ticks along the way: the one at rest is compared.
        let _ = still(&mut watching, camera, clock(&sim), "");
        if sim
            .fallen(who)
            .is_some_and(|f| f.stage == FallStage::Resting)
        {
            // The picture that is compared, after the tick it came to rest in.
            watched = Some(still(
                &mut watching,
                camera,
                clock(&sim),
                "fall-watched.png",
            ));
            break;
        }
    }
    let watched = watched.expect("pictures were taken");
    assert!(
        sim.fallen(who)
            .is_some_and(|f| f.stage == FallStage::Resting),
        "it came to rest while watched"
    );
    let world = sim.world().clone();
    assert_eq!(
        fresh.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "nothing is said"
    );
    fresh.set_bodies(motions(&sim));
    let came_fresh = still(&mut fresh, camera, clock(&sim), "fall-fresh.png");
    // Where they differ, as a picture: red where the watching host's differs from the fresh one.
    let mut diff = came_fresh.clone();
    for (d, (a, b)) in diff.rgba.as_chunks_mut::<4>().0.iter_mut().zip(
        watched
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(came_fresh.rgba.as_chunks::<4>().0.iter()),
    ) {
        let apart = a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 2);
        d.fill(if apart { 255 } else { 0 });
        if apart {
            d[1] = 0;
            d[2] = 0;
            d[3] = 255;
        }
    }
    diff.problems = Vec::new();
    if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let dir = PathBuf::from(dir).join("fall-picture");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("fall-fresh-diff.png"),
            gamecraft_render::encode_png(&diff.rgba, diff.width, diff.height).unwrap(),
        )
        .unwrap();
    }
    assert_eq!(
        differing(&watched, &came_fresh),
        0,
        "the same picture, to the pixel"
    );
}

/// A character whose block has no `collapse` is drawn as it always was: it never gets a record
/// ([`gamecraft_sim::Sim::fallen`] is `None` for it), so the renderer has no fall for it and
/// takes the path it took before the card (`character_pose`, `lying`), which `get_up`,
/// `down_pose` and `body_models` draw unchanged. Here: it lies with its pelvis on the ground,
/// as before, and the same body given a record would be drawn otherwise, so the card is not
/// drawing nothing.
#[test]
fn a_character_without_the_block_is_drawn_as_before() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let (mut world, hf) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    // Without the block.
    world
        .entity_mut(who)
        .unwrap()
        .set_component(Component::Character(Character::default()));
    let gun = gun(&mut world, who, 30.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    sim.fire(gun, Some(210.0), Some(0.0)).unwrap();
    sim.step(60);
    assert!(
        sim.world().entity(who).is_some_and(|e| e.is_down()),
        "it went down"
    );
    assert!(sim.fallen(who).is_none(), "but nobody falls: no record");
    r.provide_asset(BODY, body());
    let world = sim.world().clone();
    r.sync(&world, Some(&hf));
    let lying = BodyMotion {
        upright: 0.0,
        reach_m: 1.5,
        life: Life::of(
            sim.downed(who).is_some_and(|d| !d.is_dead()),
            true,
            sim.up_since_tick(who),
        ),
        ..BodyMotion::default()
    };
    r.set_bodies(BTreeMap::from([(who, lying)]));
    let camera = camera([-2.6, 2.6, -4.2], [0.2, 0.2, 0.4]);
    let before = still(&mut r, camera, 1.0, "fall-no-block.png");
    assert!(r.character_fall(who).is_none(), "no record, no box");
    let pelvis_low = {
        let palette = r.character_palette(who).expect("posed");
        let rig = mannequin();
        let rest = rig.skeleton.rig.rest_space();
        let joint = rig.skeleton.joint("pelvis").expect("the joint");
        let bind = rest[rig.skeleton.joints[joint].node].transform_point3(Vec3::ZERO);
        palette[joint].transform_point3(bind).y
    };
    assert!(
        pelvis_low < 0.6,
        "lying as before: the pelvis near the ground ({pelvis_low})"
    );
    // The same body, down, with a record handed over as a falling character's would be: the
    // picture is another, or the card drew nothing.
    let (other, _) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let falling_who = other
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let other = downed(other, &[falling_who], &[30.0]);
    let mut with_record = motions(&other);
    let motion = with_record.remove(&falling_who).expect("its motion");
    with_record.insert(who, motion);
    r.set_bodies(with_record);
    let after = still(&mut r, camera, 1.0, "fall-with-record.png");
    assert!(
        differing(&before, &after) > 200,
        "a body with a record is drawn in its box, not as it lay before"
    );
}

/// One body at rest, close, from its feet and from its side: for the eye (the stills
/// `fall-one-*.png`). Asserts nothing but that it is drawn.
#[test]
fn stills_of_one_body_at_rest() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let (world, _) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let sim = downed(world, &[who], &[180.0]);
    r.provide_asset(BODY, body());
    let world = sim.world().clone();
    let hf = hf_of(&sim);
    r.sync(&world, Some(&hf));
    r.set_bodies(motions(&sim));
    let time = clock(&sim);
    let fall = r.character_fall(who).expect("it has fallen");
    let c = fall.centre;
    let along = fall.turn * Vec3::Y;
    let target = [f64::from(c.x), f64::from(c.y), f64::from(c.z)];
    // From the side of the body, low.
    let side = fall.turn * Vec3::X;
    still(
        &mut r,
        camera(
            [
                target[0] + 2.2 * f64::from(side.x),
                target[1] + 0.9,
                target[2] + 2.2 * f64::from(side.z),
            ],
            target,
        ),
        time,
        "fall-one-side.png",
    );
    // From above.
    still(
        &mut r,
        camera([target[0], target[1] + 3.2, target[2] + 0.01], target),
        time,
        "fall-one-above.png",
    );
    // From the feet, low.
    let feet = [
        target[0] - 1.1 * f64::from(along.x),
        target[1] + 0.5,
        target[2] - 1.1 * f64::from(along.z),
    ];
    still(&mut r, camera(feet, target), time, "fall-one-feet.png");
}

/// The roll of the view of the body `who`, as a host takes it from the simulation
/// (`Laid::eye_roll_deg`, level at rest).
fn eye_roll(sim: &Sim, who: EntityId) -> f64 {
    let resting = sim
        .fallen(who)
        .is_some_and(|f| f.stage == FallStage::Resting);
    sim.posture(who)
        .and_then(|p| p.laid)
        .map_or(0.0, |laid| laid.eye_roll_deg(resting))
}

/// The eye of a body that lies rolls with it (`docs/design/death.md`, *The picture*): the roll
/// the simulation's record gives, held to thirty degrees while the body moves and level at
/// rest.
#[test]
fn the_eye_rolls_with_the_box_and_is_level_at_rest() {
    let (world, _) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    // Downed from its side, so that it ends on a side.
    let mut world = world;
    let gun = gun(&mut world, who, 90.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    sim.fire(gun, Some(270.0), Some(0.0)).unwrap();
    sim.step(1);
    assert!(
        sim.world().entity(who).is_some_and(|e| e.is_down()),
        "it went down"
    );
    // While it moves: the roll follows the shoulder line, held to thirty.
    let mut most = 0.0f64;
    for _ in 0..40 {
        let roll = eye_roll(&sim, who);
        assert!(
            roll.is_finite() && roll.abs() <= 30.0 + 1e-9,
            "held: {roll}"
        );
        most = most.max(roll.abs());
        sim.step(1);
    }
    until_rest(&mut sim);
    assert_eq!(
        eye_roll(&sim, who),
        0.0,
        "at rest the view is level and free"
    );
    let lies = sim.fallen(who).map(|f| f.lies);
    if lies == Some(gamecraft_world::LiesOn::Side) {
        assert!(
            (most - 30.0).abs() < 1e-6,
            "on a side, while it moved: held to thirty ({most})"
        );
    }
}

/// A star model in the world: a box or a wedge `asset`, solid, at `at`, turned by `yaw_deg`,
/// drawn from `bytes`.
fn solid(world: &mut World, name: &str, asset: &str, at: [f64; 3], yaw_deg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            rotation_y_deg: yaw_deg,
            components: vec![Component::Model(Model {
                asset: asset.into(),
                scale: 1.0,
                solid: true,
                collider: gamecraft_world::ModelCollider::Box,
                visible: true,
                lod_distances_m: None,
                draw_distance_m: None,
                attachments: Vec::new(),
                wears: Vec::new(),
                emissive: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A world whose ground is a slope: level for `x < 0`, rising one in `slope` for `x > 0`, over
/// `size_m`, with a character that falls at `at`.
fn slope_world(at: [f64; 3], yaw_deg: f64, slope: f64, size_m: f64) -> World {
    let mut world = World::new("fall", 1);
    let n = 5u32;
    let heights: Vec<f64> = (0..n)
        .flat_map(|row| {
            (0..n).map(move |col| {
                let x = -0.5 * size_m + f64::from(col) * size_m / f64::from(n - 1);
                let _ = row;
                x.max(0.0) * slope
            })
        })
        .collect();
    world.terrain = Some(Terrain {
        size_m,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Grid {
            cols: n,
            rows: n,
            heights: heights.into(),
        },
        ..Default::default()
    });
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.35;
    add_falling(&mut world, at, yaw_deg);
    world
}

const RAIL: &str = "models/rail.glb";
const WALL: &str = "models/wall.glb";
const STEP: &str = "models/step.glb";
const STONE: [f32; 3] = [0.55, 0.55, 0.52];
const WOOD: [f32; 3] = [0.5, 0.36, 0.2];

/// The stills the card names (`docs/design/death.md`, *The picture*): a body downed by a bridge
/// railing, before a doorway, on a slope and on stairs; in each, every joint inside the box the
/// simulation laid and 0.05 m of it. `fall-scene-*.png`.
#[test]
fn stills_of_a_body_by_a_railing_a_doorway_a_slope_and_stairs() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let rig = mannequin();
    let stance_clips = rig.stance.clone();
    let sk = rig.skeleton;
    let hf_of_world = |world: &World| {
        world
            .terrain
            .as_ref()
            .and_then(|t| t.build().ok())
            .expect("the ground builds")
    };

    // A scene: its world, where the body is downed from, the camera, and the still's name.
    let mut scenes: Vec<(World, f64, Camera, &str)> = Vec::new();
    {
        // A bridge railing: a body hit from the deck falls onto the deck, not over the rail.
        let (mut world, _) = falling([([0.0, 0.0, 0.0], 0.0)]);
        solid(&mut world, "Rail", RAIL, [0.0, 0.0, -0.6], 0.0);
        scenes.push((
            world,
            0.0,
            camera([-2.0, 1.5, 1.7], [0.0, 0.25, -0.1]),
            "fall-scene-railing.png",
        ));
    }
    {
        // A doorway: a wall with an opening a body does not fit through sideways.
        let (mut world, _) = falling([([0.0, 0.0, 0.0], 0.0)]);
        solid(&mut world, "Wall", WALL, [-2.3, 0.0, -0.6], 0.0);
        solid(&mut world, "Wall", WALL, [2.3, 0.0, -0.6], 0.0);
        scenes.push((
            world,
            0.0,
            camera([1.9, 1.5, 2.3], [0.0, 0.3, -0.4]),
            "fall-scene-doorway.png",
        ));
    }
    {
        // A slope: a body on ground that rises one in six towards -x lies along it.
        let world = slope_world([0.0, 0.0, 0.0], 90.0, -1.0 / 6.0, 32.0);
        scenes.push((
            world,
            180.0,
            camera([-2.0, 1.6, -1.9], [0.0, 0.3, 0.0]),
            "fall-scene-slope.png",
        ));
    }
    {
        // Stairs: three steps, a body downed at the foot of them.
        let (mut world, _) = falling([([0.0, 0.0, 0.0], 0.0)]);
        for k in 0..3 {
            solid(
                &mut world,
                "Step",
                STEP,
                [0.0, f64::from(k) * 0.18, -0.6 - f64::from(k) * 0.3],
                0.0,
            );
        }
        scenes.push((
            world,
            0.0,
            camera([-1.8, 1.5, 1.7], [0.0, 0.3, -0.4]),
            "fall-scene-stairs.png",
        ));
    }

    r.provide_asset(BODY, body());
    r.provide_asset(RAIL, common::skinned::rigid_box([8.0, 1.1, 0.12], WOOD));
    r.provide_asset(WALL, common::skinned::rigid_box([4.0, 3.0, 0.2], STONE));
    r.provide_asset(STEP, common::skinned::rigid_box([4.0, 0.18, 0.3], STONE));

    for (world, from, camera, name) in scenes {
        let who = world
            .entities()
            .find(|e| e.character().is_some())
            .expect("the character")
            .id;
        let hf = hf_of_world(&world);
        let sim = downed(world, &[who], &[from]);
        r.sync(sim.world(), Some(&hf));
        r.set_bodies(motions(&sim));
        still(&mut r, camera, clock(&sim), name);
        let fall = r.character_fall(who).expect("it has fallen");
        let (out, worst) = worst_out(&r, who, &sk);
        let start = gamecraft_render::collapse_pose::Start::of(&fall);
        let stood = gamecraft_render::pose::Motion {
            upright: if start.prone { 0.2 } else { 1.0 },
            reach_m: 1.5,
            ..gamecraft_render::pose::Motion::default()
        };
        let from = sk.stance(&stance_clips, &stood);
        let placed =
            gamecraft_render::collapse_pose::of_own(&sk, &fall, &from, &start, who, clock(&sim));
        assert!(
            out <= OK_M,
            "{name}: {worst} is {out} m out of its box (of_own says {:?})",
            placed.as_ref().map(|p| p.outside_m)
        );
    }
}

/// The mannequin with a clip of a fall in its file: `fall_back`, a second long, the hips
/// turned a quarter about x from the first tick on so the body lies on its back with its
/// trunk along +Z, its feet staying at the origin. Two keys: the rest, and that.
fn fall_body() -> Vec<u8> {
    let bytes = body();
    let (text, bin) = gamecraft_project::model::split_glb(&bytes).expect("a glb");
    let mut bin: Vec<u8> = bin.unwrap_or_default().to_vec();
    let mut doc: serde_json::Value = serde_json::from_slice(text).expect("json");
    fn node(doc: &serde_json::Value, name: &str) -> usize {
        doc["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .position(|n| n["name"] == name)
            .unwrap_or_else(|| panic!("the mannequin has a joint `{name}`"))
    }
    fn turn_of(doc: &serde_json::Value, node: usize) -> [f32; 4] {
        doc["nodes"][node]["rotation"]
            .as_array()
            .map(|v| {
                let mut t = [0.0f32; 4];
                for (k, x) in v.iter().enumerate().take(4) {
                    t[k] = x.as_f64().map_or(0.0, |x| x as f32);
                }
                t
            })
            .unwrap_or([0.0, 0.0, 0.0, 1.0])
    }
    let hips = node(&doc, "pelvis");
    let rest = doc["nodes"][hips]["translation"].clone();
    let at = [0.0f32, 0.25, 0.0];
    let times = common::glb::accessor(&mut doc, &mut bin, "SCALAR", 2, &[0.0, 1.0]);
    doc["accessors"][times]["min"] = serde_json::json!(0.0);
    doc["accessors"][times]["max"] = serde_json::json!(1.0);
    let from = rest
        .as_array()
        .map(|v| {
            v.iter()
                .filter_map(|x| x.as_f64())
                .map(|x| x as f32)
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| vec![0.0; 3]);
    let places = [from.as_slice(), &at].concat();
    let place = common::glb::accessor(&mut doc, &mut bin, "VEC3", 2, &places);
    let quarter = glam::Quat::from_rotation_x(std::f32::consts::FRAC_PI_2).to_array();
    let turns = [glam::Quat::IDENTITY.to_array(), quarter].concat();
    let turn = common::glb::accessor(&mut doc, &mut bin, "VEC4", 2, &turns);
    // The rest pose's arms stand out from the body: the clip brings them in beside it, as a
    // fall of the pack would, so the body fits the 0.6 m box.
    let mut samplers = vec![
        serde_json::json!({"input": times, "output": place}),
        serde_json::json!({"input": times, "output": turn}),
    ];
    let mut channels = vec![
        serde_json::json!({"sampler": 0, "target": {"node": hips, "path": "translation"}}),
        serde_json::json!({"sampler": 1, "target": {"node": hips, "path": "rotation"}}),
    ];
    for (name, sign) in [("upperarm_l", 0.75f32), ("upperarm_r", -0.75)] {
        let arm = node(&doc, name);
        let rest = turn_of(&doc, arm);
        let turned = glam::Quat::from_rotation_z(sign);
        let end = (glam::Quat::from_array(rest) * turned).to_array();
        let turns = [rest.as_slice(), end.as_slice()].concat();
        let t = common::glb::accessor(&mut doc, &mut bin, "VEC4", 2, &turns);
        samplers.push(serde_json::json!({"input": times, "output": t}));
        channels.push(serde_json::json!({
            "sampler": samplers.len() - 1,
            "target": {"node": arm, "path": "rotation"}
        }));
    }
    doc["animations"]
        .as_array_mut()
        .expect("animations")
        .push(serde_json::json!({
            "name": "fall_back",
            "samplers": samplers,
            "channels": channels
        }));
    doc["buffers"] = serde_json::json!([{"byteLength": bin.len()}]);
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A fall of the pack: the model's own clip, played from the tick the body went down on the
/// simulation's clock, the file's swing taken out and the record's frame put in, held on its
/// last key (`docs/design/death.md`, *With a clip of the pack*). Through a real simulation, the
/// clip handed over as the host hands it: at rest the record names the clip, every joint is
/// inside the box the host measured, and the still is another picture than the engine's own
/// fall. `fall-clip-rest.png`.
#[test]
fn a_clip_of_the_pack_is_played_from_the_record_and_ends_in_its_box() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let rig = mannequin();
    let stance_clips = rig.stance.clone();
    let sk = rig.skeleton;
    let (mut world, hf) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let glb = fall_body();
    // The box of the clip, as the host measures it in its last key ([`pack_fall`]).
    let clips = pack_fall(
        &glb,
        gamecraft_world::BodySide::Back,
        gamecraft_world::LiesOn::Supine,
    );
    let size = clips
        .get(BODY)
        .and_then(|c| c.first())
        .and_then(|c| c.fall.as_deref())
        .and_then(|f| f.size)
        .expect("the clip's box, as the host measured it");
    world.set_model_clips(clips);
    let sim = downed(world, &[who], &[0.0]);
    let record = sim.fallen(who).expect("it fell");
    assert_eq!(
        (record.fall.as_str(), record.own),
        ("fall_back", false),
        "the record names the pack's clip, not the engine's own"
    );
    r.provide_asset(BODY, glb);
    let world = sim.world().clone();
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "nothing is said"
    );
    r.set_bodies(motions(&sim));
    let time = clock(&sim);
    still(
        &mut r,
        camera([-1.9, 1.4, 1.5], [0.0, 0.25, 0.5]),
        time,
        "fall-clip-rest.png",
    );
    let fall = r.character_fall(who).expect("it has fallen");
    assert_eq!(fall.clip.as_ref().map(|c| c.as_str()), Some("fall_back"));
    let (out, worst) = worst_out(&r, who, &sk);
    let start = gamecraft_render::collapse_pose::Start::of(&fall);
    let stood = gamecraft_render::pose::Motion {
        upright: 1.0,
        reach_m: 1.5,
        ..gamecraft_render::pose::Motion::default()
    };
    let from = sk.stance(&stance_clips, &stood);
    let placed = gamecraft_render::collapse_pose::of_own(&sk, &fall, &from, &start, who, time);
    assert!(
        out <= OK_M,
        "{worst} is {out} m out of the box the host measured, {size:?} (the engine's own fall \
         would say {:?})",
        placed.as_ref().map(|p| p.outside_m)
    );
}

/// The eye of a body that lies by a wall is on the free side of it, with the ray that finds what
/// is solid (`docs/design/death.md`, *The picture*): `collapse_pose::eye_off_the_wall` fed by
/// `obstruct::solid_cast` on a real simulation. A body downed beside a solid wall, a hand's
/// breadth from the box: the eye moves away from the wall, by no more than half the box is
/// thick, and does not move when the wall is not there.
#[test]
fn the_eye_of_a_body_by_a_wall_is_on_the_free_side_with_the_solid_ray() {
    let (mut world, hf) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    // A wall a hand's breadth from the body's side: the body lies with its trunk along z (hit
    // from the front, its head away from the gun), so the wall runs along z beside the box,
    // 4 m long, turned a quarter, at x = 0.45 and over the box's length.
    // What the host measured of the wall's file: the ray meets a model by its bounds.
    world.set_model_bounds(BTreeMap::from([(
        "models/wall.glb".to_string(),
        gamecraft_world::ModelBounds {
            min: [-2.0, 0.0, -0.1],
            max: [2.0, 3.0, 0.1],
        },
    )]));
    solid(
        &mut world,
        "Wall",
        "models/wall.glb",
        [0.45, 0.0, 0.9],
        90.0,
    );
    let sim = downed(world, &[who], &[0.0]);
    let fall = r_fall(&sim, who);
    let free = eye_off(&sim, who, &hf, &fall);
    let plain = sim.eye(who).expect("an eye");
    // The eye moves along the box's width, which is x here, and nowhere else.
    let moved = (free[0] - plain[0]).abs();
    near_xyz(free, plain, 1, "the eye does not move along the body");
    near_xyz(free, plain, 2, "nor through the box");
    assert!(
        (free[0] - plain[0]) < -0.01,
        "the eye moves away from the wall at +x: {free:?} from {plain:?} (moved {moved})"
    );
    assert!(
        moved <= f64::from(0.5 * fall.size.z) + 1e-3,
        "by no more than half the box is thick: {moved}"
    );
    // Without the wall: the eye stays.
    let (world, hf) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let sim = downed(world, &[who], &[0.0]);
    let fall = r_fall(&sim, who);
    let free = eye_off(&sim, who, &hf, &fall);
    let plain = sim.eye(who).expect("an eye");
    // To a millimetre: the way through the box is f32, the simulation's eye f64.
    for axis in 0..3 {
        near_xyz(free, plain, axis, "no wall, no move");
    }
}

/// Where `a` and `b` differ, as a picture: red where they do. Written when a folder is named.
fn write_diff(a: &Picture, b: &Picture, name: &str) {
    let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR") else {
        return;
    };
    let mut diff = a.clone();
    for (d, (x, y)) in diff.rgba.as_chunks_mut::<4>().0.iter_mut().zip(
        a.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.rgba.as_chunks::<4>().0.iter()),
    ) {
        let apart = x.iter().zip(y).any(|(p, q)| p.abs_diff(*q) > 2);
        d.fill(if apart { 255 } else { 0 });
        if apart {
            d[1] = 0;
            d[2] = 0;
            d[3] = 255;
        }
    }
    let dir = PathBuf::from(dir).join("fall-picture");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(name),
        gamecraft_render::encode_png(&diff.rgba, diff.width, diff.height).unwrap(),
    )
    .unwrap();
}

/// Two places are the same along the axis `axis` (0 is x), to a centimetre.
fn near_xyz(a: [f64; 3], b: [f64; 3], axis: usize, what: &str) {
    assert!(
        (a[axis] - b[axis]).abs() < 0.01,
        "{what}: {a:?} against {b:?}"
    );
}

/// The mannequin's file with one clip more, an empty one (the hips' rotation on its rest, one
/// key): another upload of the body, the same skeleton, rest pose and clips, so the renderer
/// loads it and the pose is the same.
fn body_with_a_clip_more() -> Vec<u8> {
    let bytes = body();
    let (text, bin) = gamecraft_project::model::split_glb(&bytes).expect("a glb");
    let mut bin: Vec<u8> = bin.unwrap_or_default().to_vec();
    let mut doc: serde_json::Value = serde_json::from_slice(text).expect("json");
    // A clip more: the hips' rotation on its rest, one key. The file is another, everything
    // the engine looks for is still there, and the pose is the same.
    let hips = doc["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .position(|n| n["name"] == "pelvis")
        .expect("the mannequin has a joint `pelvis`");
    let times = common::glb::accessor(&mut doc, &mut bin, "SCALAR", 1, &[0.0]);
    let turn = common::glb::accessor(&mut doc, &mut bin, "VEC4", 1, &[0.0, 0.0, 0.0, 1.0]);
    doc["animations"]
        .as_array_mut()
        .expect("animations")
        .push(serde_json::json!({
            "name": "another_clip",
            "samplers": [{"input": times, "output": turn}],
            "channels": [{"sampler": 0, "target": {"node": hips, "path": "rotation"}}]
        }));
    doc["buffers"] = serde_json::json!([{"byteLength": bin.len()}]);
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The record of `who` as the renderer takes it.
fn r_fall(sim: &Sim, who: EntityId) -> Fall {
    let record = sim.fallen(who).expect("it fell");
    let facing = sim.world().entity(who).map_or(0.0, |e| e.rotation_y_deg);
    Fall::of(record, facing)
}

/// The eye of `who` on the free side of a wall, by the solid ray of the running world.
fn eye_off(sim: &Sim, who: EntityId, hf: &gamecraft_world::HeightField, fall: &Fall) -> [f64; 3] {
    use gamecraft_math::DVec3 as DV;
    let plain = sim.eye(who).expect("an eye");
    let cast = gamecraft_render::obstruct::solid_cast(
        sim.world(),
        Some(hf),
        Some(sim.index()),
        sim.layers(),
        who,
    );
    let cast = |from: [f64; 3], along: [f64; 3], reach: f64| -> Option<f64> {
        cast(DV::from_array(from), DV::from_array(along), reach)
    };
    gamecraft_render::collapse_pose::eye_off_the_wall_in(fall, plain, &cast)
}

/// Work while a corpse lies somewhere (`docs/design/death.md`, *Cost*): 60 standing men and 40
/// bodies dead at rest, one picture in which no box moved. Counted, no clock: how many character
/// groups were placed again, how many times a fallen body's pose was made again, how many
/// instances written. A frame in which no box moved makes no list again, and a dead body at rest
/// keeps the pose it lies in.
#[test]
fn a_frame_in_which_no_box_moved_makes_no_list_again_and_a_dead_body_keeps_its_pose() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    const STANDING: usize = 60;
    const DEAD: usize = 40;
    const N: usize = STANDING + DEAD;
    // A hundred characters on a grid: the first sixty stand, the last forty are downed.
    let mut at: Vec<([f64; 3], f64)> = Vec::with_capacity(N);
    for k in 0..N {
        at.push(([3.0 * (k % 10) as f64, 0.0, 3.0 * (k / 10) as f64], 0.0));
    }
    let (world, hf) = falling::<N>(at.try_into().unwrap_or([([0.0; 3], 0.0); N]));
    let mut who: Vec<EntityId> = world.entities().map(|e| e.id).collect();
    who.sort_by_key(|id| id.0);
    let dead: Vec<EntityId> = who.iter().skip(STANDING).copied().collect();
    let from: Vec<f64> = dead.iter().map(|_| 0.0).collect();
    // Downed, and dead: health 0 on the running world (a character with collapse that is down
    // and dies of it at once: no clock of its own); the record stays with the run.
    let mut sim = downed(world, &dead, &from);
    {
        let mut world = sim.world().clone();
        for id in &dead {
            world
                .entity_mut(*id)
                .unwrap()
                .set_component(Component::Health(Health {
                    max: 100.0,
                    current: 0.0,
                    armor: 0.0,
                    blood_volume_ml: None,
                    bleed_down_share: None,
                    incapacitation: None,
                }));
        }
        sim.replace_world(world).unwrap();
    }
    until_rest(&mut sim);
    for id in &dead {
        assert!(sim.is_dead(*id), "{id:?} is dead");
        assert!(sim.fallen(*id).is_some(), "{id:?} keeps its record");
    }
    r.provide_asset(BODY, body());
    let world = sim.world().clone();
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "nothing is said"
    );
    let bodies = motions(&sim);
    r.set_bodies(bodies.clone());
    let camera = camera([15.0, 12.0, -6.0], [13.5, 0.0, 13.5]);
    let time = clock(&sim);
    // The first picture makes the poses; the one after it, in which nothing moved, must not.
    let _ = still(&mut r, camera, time, "fall-hundred-rest.png");
    let (placed0, posed0, writes0) = (r.fallen_placed(), r.fallen_posed(), r.instance_writes());
    let _ = still(&mut r, camera, time, "");
    let (placed1, posed1, writes1) = (r.fallen_placed(), r.fallen_posed(), r.instance_writes());
    println!(
        "COUNT 60 standing and 40 dead at rest, one picture in which no box moved: groups placed \
         again {}, fallen poses made again {}, instances written {} (the picture before: {}, {}, {})",
        placed1 - placed0,
        posed1 - posed0,
        writes1 - writes0,
        placed0,
        posed0,
        writes0
    );
    assert_eq!(
        placed1 - placed0,
        0,
        "a frame in which no box moved makes no list again"
    );
    assert_eq!(
        posed1 - posed0,
        0,
        "a dead body at rest keeps the pose it lies in"
    );
    assert_eq!(writes1 - writes0, 0, "and writes no instance");
}

/// The pose a picture keeps of a body that lies still is keyed by the body's **model** and
/// which upload of it this is (`docs/design/death.md`, *Cost*; the review's 6b and 6d). Another
/// model on the entity, or the file provided again while the body lies there: the picture is a
/// fresh host's, to the pixel, and after the file is provided again the pose is made anew (the
/// count rises by one) and then stands still. The count is what sees the key: with the old key
/// (the record and the scale only) the picture is the same too, because the engine's own fall
/// writes every joint, but the count does not rise.
#[test]
fn a_kept_pose_is_forgotten_when_the_model_of_the_body_changes() {
    const PLANK: &str = "models/plank.glb";
    let Some((_guard, mut kept, mut fresh)) = gpu_pair() else {
        return;
    };
    let camera = camera([-2.2, 1.6, -2.0], [0.0, 0.25, 0.5]);
    // A body dead at rest.
    let (world, hf) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let mut sim = downed(world, &[who], &[0.0]);
    {
        let mut world = sim.world().clone();
        world
            .entity_mut(who)
            .unwrap()
            .set_component(Component::Health(Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        sim.replace_world(world).unwrap();
    }
    until_rest(&mut sim);
    assert!(sim.is_dead(who), "dead at rest");
    for r in [&mut kept, &mut fresh] {
        r.provide_asset(BODY, body());
        r.provide_asset(PLANK, common::skinned::rigid_plank());
    }
    // The picture that warms the keeping, then the one that would use it.
    let world = sim.world().clone();
    kept.sync(&world, Some(&hf));
    kept.set_bodies(motions(&sim));
    let _ = still(&mut kept, camera, clock(&sim), "");
    let poses_before = kept.fallen_posed();
    let _ = still(&mut kept, camera, clock(&sim), "");
    assert_eq!(
        kept.fallen_posed(),
        poses_before,
        "kept: nothing made again"
    );

    // Another model on the entity, on the running world so the record stays: a plank, no
    // joints of the engine's.
    {
        let mut other = sim.world().clone();
        let e = other.entity(who).expect("it");
        let mut model = e.model().cloned().expect("a model");
        model.asset = PLANK.to_string();
        other
            .entity_mut(who)
            .unwrap()
            .set_component(Component::Model(model));
        sim.replace_world(other).unwrap();
    }
    assert!(sim.fallen(who).is_some(), "the record stays with the run");
    kept.sync(sim.world(), Some(&hf));
    kept.set_bodies(motions(&sim));
    fresh.sync(sim.world(), Some(&hf));
    fresh.set_bodies(motions(&sim));
    let time = clock(&sim);
    let a = still(&mut kept, camera, time, "fall-kept-other-model.png");
    let b = still(&mut fresh, camera, time, "fall-fresh-other-model.png");
    assert_eq!(
        differing(&a, &b),
        0,
        "another model: the picture is a fresh host's, to the pixel"
    );
    // The count does not see this one: a plank has no rig, so the body is never posed and
    // nothing is made anew. It sees the file provided again, below.
    // The file provided again while the body lies there (another animation in it). The
    // picture after it is a fresh host's, and the count sees the key let go.
    let (world, hf) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let mut sim = downed(world, &[who], &[0.0]);
    {
        let mut world = sim.world().clone();
        world
            .entity_mut(who)
            .unwrap()
            .set_component(Component::Health(Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        sim.replace_world(world).unwrap();
    }
    until_rest(&mut sim);
    for r in [&mut kept, &mut fresh] {
        r.sync(sim.world(), Some(&hf));
        r.set_bodies(motions(&sim));
    }
    let _ = still(&mut kept, camera, clock(&sim), "");
    let _ = still(&mut fresh, camera, clock(&sim), "");
    let again = body_with_a_clip_more();
    kept.provide_asset(BODY, again.clone());
    fresh.provide_asset(BODY, again);
    // The model is made again at the next sync, as a host's is.
    assert_eq!(
        kept.sync(sim.world(), Some(&hf)),
        Vec::<String>::new(),
        "nothing is said"
    );
    assert_eq!(fresh.sync(sim.world(), Some(&hf)), Vec::<String>::new());
    let time = clock(&sim);
    let posed_before = kept.fallen_posed();
    // The picture after an upload builds the model; the one after that poses the body anew:
    // the count sees the key let go (the review's 6d). Then it stands still again.
    let _ = still(&mut kept, camera, time, "");
    let _ = still(&mut fresh, camera, time, "");
    let a = still(&mut kept, camera, time, "fall-kept-again.png");
    let b = still(&mut fresh, camera, time, "fall-fresh-again.png");
    let _ = still(&mut kept, camera, time, "");
    let posed_after = kept.fallen_posed();
    assert!(
        posed_after > posed_before,
        "after the file is provided again the pose is made anew: {} -> {posed_after}",
        posed_before
    );
    let _ = still(&mut kept, camera, time, "");
    let _ = still(&mut kept, camera, time, "");
    assert_eq!(
        kept.fallen_posed(),
        posed_after,
        "and then it stands still again"
    );
    write_diff(&a, &b, "fall-6b-again-diff.png");
    assert_eq!(
        differing(&a, &b),
        0,
        "the file provided again: the picture is a fresh host's, to the pixel"
    );
}

/// A body dead at rest: downed by a round and dead of it at once (health 0 on the running
/// world, so the record stays with the run and the body does not breathe), its fall ended. The
/// run, who it is, and the ground's field.
fn dead_at_rest() -> (Sim, EntityId, gamecraft_world::HeightField) {
    let (world, hf) = falling([([0.0, 0.0, 0.0], 0.0)]);
    let who = world
        .entities()
        .map(|e| e.id)
        .next()
        .expect("the character");
    let mut sim = downed(world, &[who], &[0.0]);
    {
        let mut world = sim.world().clone();
        world
            .entity_mut(who)
            .unwrap()
            .set_component(Component::Health(Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        sim.replace_world(world).unwrap();
    }
    assert!(sim.is_dead(who), "dead at rest");
    (sim, who, hf)
}

/// A model that was read ahead of the frames, as a host's thread reads it
/// (`read_model_ahead`), and is taken by the build that uploads it while a body lies there: the
/// pose is made anew **once**, at the upload, and then stands still, picture after picture. The
/// key of a kept pose holds the revision of the hand-over, which rises once per file handed over
/// (`WorldRenderer::provide_asset`) and at no picture; a read handed over ahead builds and
/// uploads nothing and leaves it alone. The count is what sees it: over the pictures after the
/// file came `fallen_posed` rises by exactly one and not at all over the five after that, and
/// the build took the thread's read and made none of its own.
#[test]
fn a_model_read_ahead_and_taken_while_a_body_lies_there_poses_it_anew_once() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let camera = camera([-2.2, 1.6, -2.0], [0.0, 0.25, 0.5]);
    let (sim, who, hf) = dead_at_rest();
    assert!(sim.fallen(who).is_some(), "it lies there");
    let bytes = body();
    let files: BTreeMap<String, Vec<u8>> = BTreeMap::from([(BODY.to_string(), bytes.clone())]);
    // The body lies there. Without the file there is no rig, so nothing of it is posed.
    let world = sim.world().clone();
    let said = r.sync(&world, Some(&hf));
    r.set_bodies(motions(&sim));
    let time = clock(&sim);
    for _ in 0..3 {
        let _ = still(&mut r, camera, time, "");
    }
    println!(
        "COUNT without the file: poses made {}, reads {:?}",
        r.fallen_posed(),
        r.model_reads()
    );
    assert_eq!(r.fallen_posed(), 0, "no file, no rig, no pose");
    assert_eq!(r.model_reads(), (0, 0), "nothing was read");
    // A host's thread reads the model ahead of the frame that uploads it, and the host hands
    // the read and its file over together, as its hand-over does: the build takes the thread's
    // read in the place of its own (a build that tried and could not, for want of the file,
    // lets the read go). The file comes once.
    r.provide_model_ahead(gamecraft_render::read_model_ahead(BODY, &files));
    r.provide_asset(BODY, bytes);
    let said_after = r.sync(&world, Some(&hf));
    let mut poses = Vec::new();
    for _ in 0..6 {
        let _ = still(&mut r, camera, time, "");
        poses.push(r.fallen_posed());
    }
    let (taken, made) = r.model_reads();
    println!(
        "COUNT a model read ahead and taken while a body lies there: poses made after each \
         picture {poses:?}; reads taken from the thread's {taken}, made on the frame {made}; the \
         syncs said {said:?} and {said_after:?}"
    );
    assert!(taken > 0, "the build took the read made ahead");
    assert_eq!(made, 0, "and made none itself");
    assert_eq!(
        poses.iter().copied().max(),
        Some(1),
        "the pose was made once, not again at every picture: {poses:?}"
    );
    assert_eq!(poses.last(), Some(&1), "and then it stood still: {poses:?}");
}

/// The clip the file holds, as the host read it: a fall for a body that stood whose head goes
/// `head` and that ends on `lies`, with the box the host measures round its last key
/// (`gamecraft_project::clip_falls::last_key`): not a number guessed here.
fn pack_fall(
    glb: &[u8],
    head: gamecraft_world::BodySide,
    lies: gamecraft_world::LiesOn,
) -> gamecraft_world::ModelClips {
    let (_, bin) = gamecraft_project::model::split_glb(glb).expect("a glb");
    let bin = bin.unwrap_or_default();
    let gltf = gltf::Gltf::from_slice(glb).expect("the file reads");
    let buffers: Vec<Option<Vec<u8>>> = std::iter::once(Some(bin.to_vec()))
        .chain((1..gltf.buffers().len()).map(|_| None))
        .collect();
    let names = BTreeMap::new();
    let source = gamecraft_project::retarget::Source::from_gltf(&gltf.document, &buffers, 0, 60.0)
        .expect("the clip samples");
    let measured = gamecraft_project::clip_falls::last_key(&source, &names)
        .expect("the clip's last key has a head, feet and shoulders");
    gamecraft_world::ModelClips::from([(
        BODY.to_string(),
        vec![gamecraft_world::ModelClip {
            name: "fall_back".into(),
            duration_s: 1.0,
            loops: false,
            fall: Some(Box::new(gamecraft_world::ClipFall {
                stance: vec![gamecraft_world::FallStance::Stand],
                hit_from: gamecraft_world::BodySide::ALL.to_vec(),
                moving: None,
                head,
                lies,
                down_s: 1.0,
                size: Some(measured.size),
            })),
        }],
    )])
}

/// The sides a round comes from, every 45 degrees: a body falls ahead, sideways and back.
const FROM_DEG: [f64; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];

/// The clip of the pack as the renderer reads it: `fall_back` of the mannequin's file.
fn clip_of(glb: &[u8]) -> (CharacterRig, gamecraft_render::keyframes::Clip) {
    let parsed = model::parse(glb, &|_: &str| None).expect("the mannequin with its clip reads");
    let rig = parsed.rig.expect("a rig");
    let animation = parsed.animation.as_ref().expect("the file has clips");
    let clip = animation
        .clip("fall_back")
        .and_then(|c| animation.clips.get(c))
        .expect("the clip `fall_back`")
        .clone();
    (rig, clip)
}

/// The fall of the clip that drifted before the fix: the head goes ahead (the way the body
/// faced), the body ends on its side. The simulation's record of it has `head_deg` 0 and lies
/// on its side, the numbers `collapse_pose::tests::the_fit_of_a_clip_is_affine_to_the_bit`
/// keeps: its fit's last row came out as 0 0 0 1.0000001 at the seventh tick of the fall.
fn ahead_side_clips() -> gamecraft_world::ModelClips {
    pack_fall(
        &fall_body(),
        gamecraft_world::BodySide::Front,
        gamecraft_world::LiesOn::Side,
    )
}

/// A world with a character every 3 m along x, each downed by a round from the side
/// `FROM_DEG[i]` in the second tick, all showing the mannequin with its clip, falling ahead
/// on its side ([`ahead_side_clips`]).
fn eight_falling() -> (World, gamecraft_world::HeightField, Vec<EntityId>) {
    let at = places(&FROM_DEG);
    let (mut world, hf) = falling_slice(&at);
    let who: Vec<EntityId> = world.entities().map(|e| e.id).collect();
    world.set_model_clips(ahead_side_clips());
    (world, hf, who)
}

/// Where a character downed from each of `sides` stands: every 3 m along x, in the order of
/// [`FROM_DEG`].
fn places(sides: &[f64]) -> Vec<([f64; 3], f64)> {
    sides
        .iter()
        .map(|from| {
            let x = -10.5 + 3.0 * FROM_DEG.iter().position(|f| f == from).unwrap_or(0) as f64;
            ([x, 0.0, 0.0], 0.0)
        })
        .collect()
}

/// The example weapon in each character's right hand (`common::soldier::slot`): the picture
/// places it at the body's fit, instance by instance, where the renderer's assertion on a
/// matrix that is not affine is.
fn arm(world: &mut World, who: &[EntityId]) {
    world.set_model_sockets(sockets_of(&[
        (BODY, &body()),
        (WEAPON, &read("examples/models/example-weapon.glb")),
    ]));
    for id in who {
        if let Some(e) = world.entity_mut(*id) {
            e.components.push(Component::Weapons(Weapons {
                slots: vec![slot("hand_r")],
                active: 0,
            }));
        }
    }
}

/// Downs every character from its side, and gives the guns.
fn down_all(world: &mut World, who: &[EntityId]) -> Vec<EntityId> {
    who.iter()
        .zip(FROM_DEG)
        .map(|(id, from)| gun(world, *id, from))
        .collect()
}

/// The sides among `FROM_DEG` whose fall, at some tick, has a fit whose last row is not
/// exactly 0, 0, 0, 1 ([`gamecraft_render::collapse_pose::of_clip`]), with the tick and the row.
fn drifting_sides() -> Vec<(f64, u64, [f32; 4])> {
    let glb = fall_body();
    let (rig, clip) = clip_of(&glb);
    let sk = &rig.skeleton;
    let (mut world, _, who) = eight_falling();
    let guns = down_all(&mut world, &who);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    for (gun, from) in guns.iter().zip(FROM_DEG) {
        sim.fire(*gun, Some(from + 180.0), Some(0.0)).unwrap();
    }
    sim.step(1);
    for id in &who {
        assert!(
            sim.world().entity(*id).is_some_and(|e| e.is_down()),
            "{id:?} was not downed"
        );
    }
    let mut found = Vec::new();
    for _ in 0..900 {
        for (id, from) in who.iter().zip(FROM_DEG) {
            let (Some(fallen), Some(e)) = (sim.fallen(*id), sim.world().entity(*id)) else {
                continue;
            };
            let fall = Fall::of(fallen, e.rotation_y_deg);
            let start = gamecraft_render::collapse_pose::Start::of(&fall);
            let stood = gamecraft_render::pose::Motion {
                upright: if start.prone { 0.2 } else { 1.0 },
                reach_m: 1.5,
                ..gamecraft_render::pose::Motion::default()
            };
            let stance = sk.stance(&rig.stance, &stood);
            let scale = stance.fit.transform_vector3(Vec3::X).length();
            if let Some(placed) = gamecraft_render::collapse_pose::of_clip(
                sk,
                &fall,
                &start,
                &clip,
                clock(&sim),
                scale,
            ) {
                let fit = placed.fit;
                let row = [fit.x_axis.w, fit.y_axis.w, fit.z_axis.w, fit.w_axis.w];
                if row != [0.0, 0.0, 0.0, 1.0] {
                    found.push((from, sim.tick(), row));
                }
            }
        }
        if sim
            .all_fallen()
            .values()
            .all(|f| f.stage == FallStage::Resting)
        {
            break;
        }
        sim.step(1);
    }
    found
}

/// The fit of a clip is affine to the bit at every tick of a real fall, from every side a
/// round can come: the last row of what the renderer is given for a body that falls in a clip
/// of the pack is exactly 0, 0, 0, 1. Until 2026-12-30 it came out as 0 0 0 1.0000001 on the
/// seventh tick of a fall ahead on its side (the general f32 inverse of the frame it is made
/// from), and the renderer's assertion on a matrix that is not affine ended the window.
#[test]
fn the_fit_of_a_clip_is_affine_at_every_tick_of_a_real_fall() {
    let found = drifting_sides();
    assert!(
        found.is_empty(),
        "a fit whose last row is not affine: {found:?}"
    );
}

/// Every tick of a fall in a clip of the pack is drawn: characters with the example weapon in
/// hand are downed, and every tick until all rest the host hands the records over and a picture
/// is made, as a window does. The side whose fit drifted before the fix (a fall ahead, on its
/// side) is drawn alone while any drifts, so the fault is seen as it was: the renderer's
/// assertion on the weapon's instance matrix, placed at the body's fit, ended the window at the
/// ninth tick. Now the renderer takes every instance and says nothing: nothing is refused
/// ([`WorldRenderer::instances_refused`]). Once no side drifts, every side is drawn. At rest
/// every joint of every body is in its box. `fall-clip-eight-<n>.png` every fifteenth tick.
#[test]
fn every_tick_of_a_fall_in_a_clip_is_drawn() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let glb = fall_body();
    let sk = clip_of(&glb).0.skeleton;
    // Each side once, in the order they were downed from.
    let mut drifting: Vec<f64> = Vec::new();
    for (from, _, _) in drifting_sides() {
        if !drifting.contains(&from) {
            drifting.push(from);
        }
    }
    let sides = if drifting.is_empty() {
        FROM_DEG.to_vec()
    } else {
        drifting
    };
    let (mut world, hf) = falling_slice(&places(&sides));
    let who: Vec<EntityId> = world.entities().map(|e| e.id).collect();
    world.set_model_clips(ahead_side_clips());
    arm(&mut world, &who);
    let guns: Vec<EntityId> = who
        .iter()
        .zip(&sides)
        .map(|(id, from)| gun(&mut world, *id, *from))
        .collect();
    let mut sim = Sim::new(world).unwrap();
    r.provide_asset(BODY, glb);
    r.provide_asset(WEAPON, read("examples/models/example-weapon.glb"));
    sim.step(1);
    for (gun, from) in guns.iter().zip(&sides) {
        sim.fire(*gun, Some(from + 180.0), Some(0.0)).unwrap();
    }
    sim.step(1);
    for id in &who {
        assert!(
            sim.world().entity(*id).is_some_and(|e| e.is_down()),
            "{id:?} was not downed"
        );
    }
    let world = sim.world().clone();
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "nothing is said"
    );
    let camera = camera([0.0, 9.0, 12.0], [0.0, 0.2, 0.0]);
    let mut ticks = 0u32;
    let mut poses: Vec<Vec<Vec<f32>>> = Vec::new();
    loop {
        r.set_bodies(motions(&sim));
        let time = clock(&sim);
        let picture = r
            .render(&PictureRequest {
                width: 480,
                height: 270,
                camera,
                time_s: time,
                shadow_filter: None,
                exposure: None,
            })
            .expect("a picture of every tick of the fall");
        assert!(
            picture.problems.is_empty(),
            "tick {}: {:?}",
            sim.tick(),
            picture.problems
        );
        // The record of every body, once it has one, names the pack's clip.
        for id in &who {
            if let Some(fallen) = sim.fallen(*id) {
                assert_eq!(
                    (fallen.fall.as_str(), fallen.own),
                    ("fall_back", false),
                    "{id:?}: the record names the pack's clip"
                );
            }
        }
        let palette: Vec<Vec<f32>> = who
            .iter()
            .map(|id| {
                r.character_palette(*id)
                    .expect("every body is posed")
                    .iter()
                    .flat_map(|m| m.to_cols_array())
                    .collect()
            })
            .collect();
        if poses.last() != Some(&palette) {
            poses.push(palette);
        }
        if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR")
            && ticks.is_multiple_of(15)
        {
            let dir = PathBuf::from(dir).join("fall-picture");
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("fall-clip-eight-{ticks:03}.png"));
            std::fs::write(
                &path,
                gamecraft_render::encode_png(&picture.rgba, picture.width, picture.height).unwrap(),
            )
            .unwrap();
            println!("wrote {}", path.display());
        }
        let resting = sim
            .all_fallen()
            .values()
            .all(|f| f.stage == FallStage::Resting);
        if resting {
            break;
        }
        sim.step(1);
        ticks += 1;
        assert!(ticks < 900, "not at rest: {:?}", sim.all_fallen());
    }
    assert!(ticks >= 55, "the fall took {ticks} ticks");
    assert!(
        poses.len() >= 40,
        "the clip plays over the fall: {} poses",
        poses.len()
    );
    for id in &who {
        let (out, worst) = worst_out(&r, *id, &sk);
        assert!(
            out <= OK_M,
            "{id:?}: {worst} is {out} m out of the box at rest"
        );
    }
    assert_eq!(r.instances_refused(), 0, "nothing was refused");
}
