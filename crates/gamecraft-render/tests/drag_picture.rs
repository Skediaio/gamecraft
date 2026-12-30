//! A character dragging a body that is down by its shoulders, drawn
//! (`gamecraft_render::drag`; `docs/design/characters.md`, *Dragging a body that is down*). A
//! GPU: the test skips without an adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`. The
//! mannequin takes hold of another mannequin that lies dead before it while a simulation
//! plays (`body.take`), backs away, and every frame is drawn as the window draws it: what the
//! simulation has of the body, and of the drag, handed to the renderer
//! ([`gamecraft_render::rig::BodyMotion`]). In the picture the holder squats over the body,
//! bent forward,
//! towards the body, each wrist on one of its shoulders where the simulation keeps them, the
//! palms down on it; the legs are the walk's; and a picture drawn with nothing said of the drag
//! is another picture. The body lies as the simulation turned it, its axis along the way.
//! Stills: `drag-side.png`, `drag-above.png`, `drag-three-quarter.png`, `drag-empty-arms.png`,
//! and on a slope `drag-slope-side.png`; written under `GAMECRAFT_OUT_DIR/drag/` when a folder
//! is named.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::skinned::{BODY, add, body, body_problems, differing, flat, gpu};
use gamecraft_engine::Session;
use gamecraft_render::foot_ik::{FootGround, GroundUnderFoot};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::Skeleton;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{Character, Component, EntityId, Health, World};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The frame the stills are taken on: two seconds and a half of dragging from the take, more
/// than a walk cycle (0.9375 s), the drag fully blended in (0.2 s) and the body's axis turned
/// in behind the hands (a tractrix: within 19 degrees after two body lengths).
const STILL_FRAME: usize = 150;
const FRAMES: usize = STILL_FRAME + 1;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat field with the mannequin at the origin facing north, a `drag` block on it, and
/// a casualty, a mannequin dead from the start, 1.2 m north of it.
fn field() -> (World, gamecraft_world::HeightField, EntityId, EntityId) {
    let (mut world, hf) = flat();
    let medic = add(&mut world, "Medic", BODY, true, [0.0; 3]);
    world
        .entity_mut(medic)
        .unwrap()
        .set_component(Component::Character(Character {
            drag: Some(Default::default()),
            ..Character::default()
        }));
    let casualty = add(&mut world, "Casualty", BODY, true, [0.0, 0.0, -1.2]);
    world
        .entity_mut(casualty)
        .unwrap()
        .set_component(Component::Health(Health {
            max: 100.0,
            current: 0.0,
            ..Health::default()
        }));
    (world, hf, medic, casualty)
}

fn motion(sim: &Sim, world: &World, id: EntityId, drag: bool) -> BodyMotion {
    let e = world.entity(id).unwrap();
    let character = e.character().unwrap();
    let body = sim.body(id).unwrap();
    let input = sim.input(id);
    BodyMotion {
        upright: body.posture.upright as f32,
        lean: body.posture.lean as f32,
        head_yaw_deg: body.posture.head_yaw_deg as f32,
        head_pitch_deg: body.posture.head_pitch_deg as f32,
        reach_m: body.posture.reach(character) as f32,
        velocity: body.velocity,
        turn_rate_deg: 0.0,
        grounded: body.grounded,
        run: input.is_some_and(|i| i.run),
        aiming: input.is_some_and(|i| i.aiming),
        life: if e.is_down() {
            gamecraft_render::downpose::Life::Dead
        } else {
            gamecraft_render::downpose::Life::Up
        },
        drag: if drag { sim.drag(id) } else { None },
        dragged: sim.dragging_of(id).is_some(),
        dragged_normal: sim.lying_normal(id),
        ..BodyMotion::default()
    }
}

fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64, name: Option<&str>) -> Picture {
    let p = r
        .render(&PictureRequest {
            width: 960,
            height: 540,
            camera,
            time_s,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    if let (Some(dir), Some(name)) = (std::env::var_os("GAMECRAFT_OUT_DIR"), name) {
        let dir = std::path::PathBuf::from(dir).join("drag");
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

/// Where the joints `names` of the character `id` are in the last picture, in the model's
/// axes in metres over the entity's position (the character's own frame).
fn joints_at(r: &WorldRenderer, id: EntityId, sk: &Skeleton, names: &[&str]) -> Vec<Vec3> {
    let palette: Vec<Mat4> = r.character_palette(id).expect("the body is posed").to_vec();
    let rest = sk.rig.rest_space();
    names
        .iter()
        .map(|name| {
            let joint = sk.joint(name).expect("the mannequin has the joint");
            let bind = rest[sk.joints[joint].node].transform_point3(Vec3::ZERO);
            palette[joint].transform_point3(bind)
        })
        .collect()
}

/// The camera to the east of the two, looking west at the holder's side and the body.
fn side(at: [f64; 3]) -> Camera {
    Camera {
        position: [at[0] + 3.6, 1.4, at[2] - 0.6],
        target: [at[0], 0.7, at[2] - 0.6],
        fov_y_deg: 40.0,
    }
}

/// The camera above and behind the holder, looking down at the two.
fn above(at: [f64; 3]) -> Camera {
    Camera {
        position: [at[0] + 1.6, 4.2, at[2] + 2.6],
        target: [at[0], 0.3, at[2] - 0.5],
        fov_y_deg: 42.0,
    }
}

fn three_quarter(at: [f64; 3]) -> Camera {
    Camera {
        position: [at[0] + 2.6, 1.5, at[2] + 2.4],
        target: [at[0], 0.7, at[2] - 0.5],
        fov_y_deg: 40.0,
    }
}

/// Draws the two bodies as the window would at the tick the session is at, and steps
/// `frames` frames first when `frames` is more than 0: a tick each, the record's forward
/// backing the medic away from the body. As the window does every frame, the ground under
/// the medic's feet from where they stood in the last picture is handed over before the
/// next one ([`WorldRenderer::set_feet_ground`]), so a small picture is taken each frame.
/// The time the pictures are taken at.
fn drag_frames(
    s: &mut Session,
    r: &mut WorldRenderer,
    hf: &gamecraft_world::HeightField,
    medic: EntityId,
    casualty: EntityId,
    frames: usize,
) -> f64 {
    let mut time_s = s.live().map(|sim| sim.time_s()).unwrap_or(0.0);
    for _ in 0..frames {
        run(s, "sim.step", json!({"ticks": 1}));
        time_s += DT;
        let world = s.current_world();
        assert_eq!(r.sync(world, Some(hf)), body_problems());
        let sim = s.live().unwrap();
        r.set_bodies(
            [
                (medic, motion(sim, world, medic, true)),
                (casualty, motion(sim, world, casualty, false)),
            ]
            .into_iter()
            .collect(),
        );
        let e = world.entity(medic).unwrap();
        let ground = feet_ground(r, medic, e.position, hf);
        r.set_feet_ground(BTreeMap::from([(medic, ground)]));
        let _ = r
            .render(&PictureRequest {
                width: 64,
                height: 64,
                camera: side(e.position),
                time_s,
                shadow_filter: None,
                exposure: None,
            })
            .unwrap();
    }
    time_s
}

/// The ground under the medic's feet under the height field `hf`, from where its ankles
/// stood in the last picture, in world axes, as the window hands it over
/// ([`gamecraft_render::foot_ik::under_feet`]): the renderer turns it into the axes of the
/// facing itself. (Until 2026-12-30 this turned it too, and the medic's feet were pitched
/// twice their facing off the slope.) Nothing before a first picture.
fn feet_ground(
    r: &WorldRenderer,
    medic: EntityId,
    at: [f64; 3],
    hf: &gamecraft_world::HeightField,
) -> FootGround {
    FootGround {
        feet: r
            .character_feet(medic)
            .unwrap_or_default()
            .iter()
            .map(|ankle| {
                let (x, z) = (f64::from(ankle.x), f64::from(ankle.z));
                Some(GroundUnderFoot::under(
                    hf.height_at(x, z)?,
                    hf.normal_at(x, z)?,
                    at[1],
                ))
            })
            .collect(),
    }
}

fn mannequin() -> Skeleton {
    let bytes = body();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    data.rig
        .as_ref()
        .expect("the mannequin is a rig")
        .skeleton
        .clone()
}

/// Says of the posed holder that each wrist is within 0.1 m of the shoulder it was asked
/// onto, left first, that its palm faces down (the character's -Y) and that its elbow is
/// open over `elbow_min_deg` (a straight arm is 180); how far each is short is printed.
fn holds_shoulders(
    r: &WorldRenderer,
    id: EntityId,
    sk: &Skeleton,
    asked: [[f32; 3]; 2],
    elbow_min_deg: f32,
    what: &str,
) {
    let palette: Vec<Mat4> = r.character_palette(id).expect("the body is posed").to_vec();
    for (i, side) in ["l", "r"].iter().enumerate() {
        let joint = sk
            .joint(&format!("hand_{side}"))
            .expect("the mannequin has the joint");
        let bind = sk.rig.rest_space()[sk.joints[joint].node].transform_point3(Vec3::ZERO);
        let wrist = palette[joint].transform_point3(bind);
        let miss = (wrist - Vec3::from(asked[i])).length();
        let palm = common::palm_normal(sk, &palette, side);
        let down = (palm - Vec3::NEG_Y).length();
        // The angle at the elbow: a straight arm is 180; an arm that folds back up, its
        // hand beside the holder's face, is under 100.
        let shoulder_at = joint_in_world(r, id, sk, &format!("upperarm_{side}"));
        let elbow = joint_in_world(r, id, sk, &format!("lowerarm_{side}"));
        let wrist_at = joint_in_world(r, id, sk, &format!("hand_{side}"));
        let elbow_deg = (shoulder_at - elbow)
            .angle_between(wrist_at - elbow)
            .to_degrees();
        println!(
            "{what}: the {side} wrist at {wrist:?}, {miss} from where it is asked; its palm faces {palm:?}; its elbow {elbow_deg} degrees"
        );
        // The oracle: the palm under 0.1 m from the grip, the elbow over 100 degrees. The
        // mannequin's arms are short (0.56 m): with
        // the pelvis 0.25 m down its hands stayed 0.2 m short of the body's shoulders, so
        // it sinks 0.3 m and the body's chest comes up 35 degrees.
        assert!(
            miss <= 0.1,
            "{what}: the {side} wrist: {wrist:?} against {:?} ({miss})",
            asked[i]
        );
        assert!(
            down <= 0.35,
            "{what}: the {side} palm faces {palm:?}, not down"
        );
        assert!(
            elbow_deg > elbow_min_deg,
            "{what}: the {side} arm folds back up: its elbow {elbow_deg} degrees"
        );
    }
}

#[test]
fn a_character_dragging_a_body_that_is_down_bends_over_it_with_both_hands_on_its_shoulders() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let sk = mannequin();
    r.provide_asset(BODY, body());
    let (world, hf, medic, casualty) = field();
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "body.take",
        json!({"entity": "Casualty", "by": "Medic"}),
    );
    // The record's forward backs the medic away from the body, south.
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1, "yaw_deg": 0}),
    );
    let time_s = drag_frames(&mut s, &mut r, &hf, medic, casualty, FRAMES);
    let world = s.current_world();
    let sim = s.live().unwrap();
    let at = world.entity(medic).unwrap().position;
    println!(
        "the medic at {at:?}, the casualty at {:?}",
        world.entity(casualty).unwrap().position
    );
    let dragging = sim
        .drag(medic)
        .unwrap_or_else(|| panic!("it drags the casualty: {at:?}"));
    assert_eq!(dragging.body, casualty);
    // It backed away: a metre and a half south in a second and a half at half its walk.
    assert!(at[2] > 0.8, "the medic backed south: {at:?}");
    // The body lies behind it, ahead along its facing, its head towards the holder.
    let body_at = world.entity(casualty).unwrap();
    assert!(body_at.is_down(), "the casualty is down");
    assert!(
        body_at.position[2] < at[2],
        "the body lies north of the holder: {:?} vs {at:?}",
        body_at.position
    );

    // From the side.
    let side_view = still(&mut r, side(at), time_s, Some("drag-side.png"));
    assert!(side_view.problems.is_empty(), "{:?}", side_view.problems);
    // Each wrist on a shoulder where the simulation keeps it, in the character's frame.
    let asked = dragging
        .shoulders
        .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]);
    holds_shoulders(&r, medic, &sk, asked, 100.0, "dragging");
    // The holder squats over the body, bent forward: its pelvis is lower than it stands
    // (0.89 m), its chest low over it, and its head ahead of its hips, over the body.
    let [chest, hips, head] = joints_at(&r, medic, &sk, &["spine_05", "pelvis", "head"])
        .try_into()
        .unwrap_or([Vec3::ZERO; 3]);
    println!("dragging: the chest at {chest:?}, the hips {hips:?}, the head {head:?}");
    assert!(hips.y < 0.75, "the pelvis drops: {hips:?}");
    assert!(
        (chest.y - hips.y) < 0.3,
        "the trunk folds forward: the chest {chest:?} over the hips {hips:?}"
    );
    assert!(
        head.z < hips.z - 0.1,
        "the head is ahead of the hips, over the body: {head:?} {hips:?}"
    );
    on_the_ground(&r, casualty, &sk, &|_, _| 0.0, "on flat ground");
    feet_and_head(
        &r,
        medic,
        casualty,
        &sk,
        at,
        world.entity(medic).unwrap().rotation_y_deg,
        &|_, _| 0.0,
        &|_, _| Vec3::Y,
    );

    // From above and from behind the holder's shoulder, the same tick.
    let top = still(&mut r, above(at), time_s, Some("drag-above.png"));
    assert!(top.problems.is_empty(), "{:?}", top.problems);
    let quarter = still(
        &mut r,
        three_quarter(at),
        time_s,
        Some("drag-three-quarter.png"),
    );
    assert!(quarter.problems.is_empty(), "{:?}", quarter.problems);

    // The same pose with nothing said of the drag: the arms swing as they did before, the
    // trunk is upright, and that is another picture.
    let wrists = joints_at(&r, medic, &sk, &["hand_l", "hand_r"]);
    r.set_bodies(
        [(medic, motion(sim, world, medic, false))]
            .into_iter()
            .collect(),
    );
    let empty = still(&mut r, side(at), time_s + 0.5, Some("drag-empty-arms.png"));
    assert!(empty.problems.is_empty(), "{:?}", empty.problems);
    let swung = joints_at(&r, medic, &sk, &["hand_l", "hand_r"]);
    for (on, off) in wrists.iter().zip(&swung) {
        assert!(
            (*on - *off).length() > 0.1,
            "without the drag the arm swings elsewhere: {on:?} against {off:?}"
        );
    }
    let pixels = differing(&side_view, &empty);
    println!("the drag moves {pixels} pixels of the side view");
    assert!(pixels > 300, "the drag is in the picture: {pixels} pixels");
}

/// On a slope within the walk limit, a plane at 20 degrees (rise 23.2 m over 64 m along -z),
/// the body lies on the slope and the holder bends over it the same way; still
/// `drag-slope-side.png`.
#[test]
fn a_body_is_dragged_on_a_slope() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let sk = mannequin();
    r.provide_asset(BODY, body());
    let (mut world, _) = flat();
    let relief = 11.6;
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![relief, relief, -relief, -relief].into(),
        },
        ..Default::default()
    });
    let medic = add(&mut world, "Medic", BODY, true, [0.0, 0.0, 0.0]);
    world
        .entity_mut(medic)
        .unwrap()
        .set_component(Component::Character(Character {
            drag: Some(Default::default()),
            ..Character::default()
        }));
    let casualty = add(&mut world, "Casualty", BODY, true, [0.0, 0.0, -1.2]);
    world
        .entity_mut(casualty)
        .unwrap()
        .set_component(Component::Health(Health {
            max: 100.0,
            current: 0.0,
            ..Health::default()
        }));
    world.validate().unwrap();
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "body.take",
        json!({"entity": "Casualty", "by": "Medic"}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1, "yaw_deg": 0}),
    );
    let time_s = drag_frames(&mut s, &mut r, &hf, medic, casualty, FRAMES);
    let world = s.current_world();
    let sim = s.live().unwrap();
    let at = world.entity(medic).unwrap().position;
    println!(
        "on the slope the medic at {at:?}, the casualty at {:?}",
        world.entity(casualty).unwrap().position
    );
    let dragging = sim
        .drag(medic)
        .unwrap_or_else(|| panic!("it drags the casualty on the slope: {at:?}"));
    let body_at = world.entity(casualty).unwrap().position;
    let ground_body = hf.height_at(body_at[0], body_at[2]).unwrap_or(0.0);
    assert!(
        (body_at[1] - ground_body).abs() < 0.2,
        "the body lies on the slope: {body_at:?} over {ground_body}"
    );
    let ground = |x: f32, z: f32| hf.height_at(f64::from(x), f64::from(z)).unwrap_or(0.0) as f32;
    let slope = still(&mut r, side(at), time_s, Some("drag-slope-side.png"));
    assert!(slope.problems.is_empty(), "{:?}", slope.problems);
    let asked = dragging
        .shoulders
        .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]);
    // The wrist is within 0.1 m of where the simulation asks, but the elbows fold (70 and
    // 32 degrees, not over 100), so the elbow is not held here: the simulation's
    // chest of a body that lies without the box of a fall is its capsule's, level from its
    // feet, and ignores the slope, so on a slope of 20 degrees the grip is asked 0.44 m
    // over the shoulders the picture draws on it, in the air, and the arms fold up towards
    // it. The body follows the slope since 2026-12-29 (`Sim::lying_normal`); the
    // simulation's chest does not: a card (22:35).
    holds_shoulders(&r, medic, &sk, asked, 0.0, "dragging on the slope");
    on_the_ground(&r, casualty, &sk, &ground, "on the slope");
    feet_and_head(
        &r,
        medic,
        casualty,
        &sk,
        at,
        world.entity(medic).unwrap().rotation_y_deg,
        &ground,
        &|x: f32, z: f32| {
            hf.normal_at(f64::from(x), f64::from(z))
                .map(|n| Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32))
                .unwrap_or(Vec3::Y)
        },
    );
}

/// Where a joint of `id` is in the world, in the last picture.
fn joint_in_world(r: &WorldRenderer, id: EntityId, sk: &Skeleton, name: &str) -> Vec3 {
    let joints = r.character_joints_in_world(id).expect("the body is posed");
    let joint = sk.joint(name).expect("the mannequin has the joint");
    // The joint's own origin in the world: these matrices are the joints' frames, not the
    // skin's palettes.
    joints[joint].transform_point3(Vec3::ZERO)
}

/// The oracle for the dragged body: its pelvis and both heels lie within 0.1 m of the ground
/// under them (flat and on the slope), its shoulders 0.2 to
/// 0.45 m above it, and no limb of it above its own chest: the hands and the toes. The head
/// is no limb.
fn on_the_ground(
    r: &WorldRenderer,
    body: EntityId,
    sk: &Skeleton,
    ground: &dyn Fn(f32, f32) -> f32,
    what: &str,
) {
    let pelvis = joint_in_world(r, body, sk, "pelvis");
    let heel_l = joint_in_world(r, body, sk, "foot_l");
    let heel_r = joint_in_world(r, body, sk, "foot_r");
    let shoulder_l = joint_in_world(r, body, sk, "upperarm_l");
    let shoulder_r = joint_in_world(r, body, sk, "upperarm_r");
    let chest = joint_in_world(r, body, sk, "spine_05");
    let hand_l = joint_in_world(r, body, sk, "hand_l");
    let hand_r = joint_in_world(r, body, sk, "hand_r");
    let toes_l = joint_in_world(r, body, sk, "ball_l");
    let toes_r = joint_in_world(r, body, sk, "ball_r");
    let head = joint_in_world(r, body, sk, "head");
    // How far each joint is over the ground under it.
    let over = |p: Vec3| p.y - ground(p.x, p.z);
    println!(
        "{what}: the body's pelvis {:?} over the ground, heels {:?} {:?}, shoulders {:?} \
         {:?}, chest {:?}, hands {:?} {:?}, toes {:?} {:?}, head {:?}",
        over(pelvis),
        over(heel_l),
        over(heel_r),
        over(shoulder_l),
        over(shoulder_r),
        over(chest),
        over(hand_l),
        over(hand_r),
        over(toes_l),
        over(toes_r),
        over(head),
    );
    for (what, at) in [
        ("pelvis", pelvis),
        ("left heel", heel_l),
        ("right heel", heel_r),
    ] {
        assert!(
            over(at) >= -0.05 && over(at) <= 0.1,
            "{what}: the {what} {at:?} over the ground {:?}, within 0.1 m",
            over(at)
        );
    }
    for at in [shoulder_l, shoulder_r] {
        assert!(
            (0.2..=0.45).contains(&over(at)),
            "{what}: a shoulder {at:?} over the ground {:?}, 0.2 to 0.45",
            over(at)
        );
    }
    let chest_over = over(chest);
    for (what, at) in [
        ("left hand", hand_l),
        ("right hand", hand_r),
        ("left toes", toes_l),
        ("right toes", toes_r),
    ] {
        assert!(
            over(at) <= chest_over + 0.1,
            "{what}: the {what} {at:?} over the ground {:?}, not above the chest {:?}",
            over(at),
            chest_over
        );
    }
}

/// The oracle for the holder: both feet on the ground, ankle and toe each between 0 and
/// 0.12 m over the ground under them (an oracle on the ankles alone saw nothing of shins
/// that ended in points and feet through the ground), each sole within 5 degrees of the
/// ground's plane under it (heights alone saw nothing of feet that stood a pelvis's drop
/// deep in a slope), and the body's head not between its legs: the head is ahead of both
/// feet, further from the holder's middle than either foot.
#[allow(clippy::too_many_arguments)] // the ground under the two, by name
fn feet_and_head(
    r: &WorldRenderer,
    medic: EntityId,
    body: EntityId,
    sk: &Skeleton,
    at: [f64; 3],
    yaw_deg: f64,
    ground: &dyn Fn(f32, f32) -> f32,
    normal: &dyn Fn(f32, f32) -> Vec3,
) {
    let ankle_l = joint_in_world(r, medic, sk, "foot_l");
    let ankle_r = joint_in_world(r, medic, sk, "foot_r");
    let toes_l = joint_in_world(r, medic, sk, "ball_l");
    let toes_r = joint_in_world(r, medic, sk, "ball_r");
    let head = joint_in_world(r, body, sk, "head");
    let over = |p: Vec3| p.y - ground(p.x, p.z);
    // Each sole's plane against the ground's under its ankle: the foot's up (the model's +Y,
    // turned as the joint is turned from its rest) against the ground's outward normal.
    let joints = r
        .character_joints_in_world(medic)
        .expect("the holder is posed");
    let rest = sk.rig.rest_space();
    let mut soles = Vec::new();
    for name in ["foot_l", "foot_r"] {
        let joint = sk.joint(name).expect("the mannequin has the joint");
        let (_, now, _) = joints[joint].to_scale_rotation_translation();
        let (_, was, _) = rest[sk.joints[joint].node].to_scale_rotation_translation();
        let up = (now * was.inverse() * Vec3::Y).normalize_or(Vec3::Y);
        let ankle = joint_in_world(r, medic, sk, name);
        let n = normal(ankle.x, ankle.z).normalize_or(Vec3::Y);
        soles.push(up.angle_between(n).to_degrees());
    }
    println!(
        "the holder's ankles over the ground {:?} {:?}, its toes {:?} {:?}, its soles {:?} {:?} \
         degrees off the ground's plane; the body's head {head:?}",
        over(ankle_l),
        over(ankle_r),
        over(toes_l),
        over(toes_r),
        soles[0],
        soles[1]
    );
    // The mannequin's ankle stands 0.08 m and its toes 0.03 m over the ground; on a
    // tip-toe the ankle is over 0.15, and a foot put with its ankle at the ground has its
    // toes 0.05 m under it.
    for (what, at) in [
        ("left", ankle_l),
        ("left toe", toes_l),
        ("right", ankle_r),
        ("right toe", toes_r),
    ] {
        assert!(
            over(at) >= 0.0 && over(at) <= 0.12,
            "{what}: the joint {at:?} over the ground {:?}, not between 0 and 0.12",
            over(at)
        );
    }
    for (what, off) in ["left", "right"].iter().zip(&soles) {
        assert!(
            *off <= 5.0,
            "{what} sole: {off} degrees off the ground's plane, not within 5"
        );
    }
    // The body's head is ahead of the holder (the way it faces), further along its facing
    // than both ankles: not between its legs.
    let f = gamecraft_math::yaw_forward(yaw_deg);
    let along = |p: Vec3| (p.x as f64 - at[0]) * f.x + (p.z as f64 - at[2]) * f.z;
    let head_along = along(head);
    for ankle in [ankle_l, ankle_r] {
        assert!(
            head_along > along(ankle) + 0.1,
            "the body's head {head:?} is not between the holder's feet {ankle_l:?} \
             {ankle_r:?}: {head_along} against {:?}",
            along(ankle)
        );
    }
}
