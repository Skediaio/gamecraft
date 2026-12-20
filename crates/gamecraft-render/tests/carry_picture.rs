//! A character walking with a held box, drawn (`gamecraft_render::carry`;
//! `docs/design/characters.md`, *Carrying a body*). A GPU: the test skips without an adapter
//! and fails with `GAMECRAFT_REQUIRE_GPU=1`. The mannequin takes a crate while a simulation
//! plays (`body.pick_up`), walks, and every frame is drawn as the window draws it: what the
//! simulation has of the body, and of the carry, handed to the renderer
//! ([`gamecraft_render::rig::BodyMotion`]). In the picture each wrist is on one of the
//! crate's side faces, where the simulation put it, the palms facing each other; the legs are
//! the walk's; and a picture drawn with nothing said of the carry (the arms swing as before)
//! is another picture. A narrow case is carried from under, both palms up under its bottom.
//! The stills are `carry-walk-side.png`, `carry-walk-front.png`, `carry-walk-three-quarter.png`
//! and, with nothing said of the carry, `carry-walk-empty-arms.png`; `carry-narrow-side.png`
//! and `carry-narrow-three-quarter.png` of the narrow case; and `carry-lantern.png` of a
//! lantern carried in one hand; written under `GAMECRAFT_OUT_DIR/carrygrip/` when a folder
//! is named.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::skinned::{BODY, add, body, body_problems, differing, flat, gpu};
use common::{fingers_dir, palm_normal};
use gamecraft_engine::Session;
use gamecraft_render::carry::{
    GRIP_FORWARD_M, GRIP_HEIGHT_SHARE, GRIP_MIN_ASIDE_M, GRIP_OFF_M, PALM_M,
};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::Skeleton;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{
    Body, CarryStyle, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Throw, World,
};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};

/// Frames the stills are taken on: a second and a half of walking from the take, more than a
/// walk cycle (0.9375 s), the carry fully blended in (0.2 s).
const STILL_FRAME: usize = 90;
const FRAMES: usize = STILL_FRAME + 1;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat field with the mannequin at the origin facing north, a `throw` block on it, and
/// a crate of 0.6 m and 16 kg in its reach.
fn field() -> (World, gamecraft_world::HeightField, EntityId, EntityId) {
    let (mut world, hf) = flat();
    let carrier = add(&mut world, "Carrier", BODY, true, [0.0; 3]);
    world
        .entity_mut(carrier)
        .unwrap()
        .set_component(Component::Character(Character {
            throw: Some(Throw::default()),
            ..Character::default()
        }));
    let crate_id = world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [0.2, 0.0, -0.7],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.6, 0.6, 0.6],
                    color: [0.55, 0.32, 0.12],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(16.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, carrier, crate_id)
}

/// The same field with a narrow case instead of the crate: 12 cm square and 24 cm deep, 6 kg,
/// too heavy for one hand and too narrow for its sides.
fn narrow_field() -> (World, gamecraft_world::HeightField, EntityId, EntityId) {
    let (mut world, hf) = flat();
    let carrier = add(&mut world, "Carrier", BODY, true, [0.0; 3]);
    world
        .entity_mut(carrier)
        .unwrap()
        .set_component(Component::Character(Character {
            throw: Some(Throw::default()),
            ..Character::default()
        }));
    let case = world
        .add_entity(EntityDraft {
            name: "Case".into(),
            position: [0.05, 0.0, -0.6],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.12, 0.12, 0.24],
                    color: [0.2, 0.35, 0.6],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(6.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, carrier, case)
}

/// What the simulation has of the character's body, as a host hands it over for a picture:
/// the posture as it stands (no display's interpolation here), its velocity, its input, and
/// the carry.
fn motion(sim: &Sim, world: &World, id: EntityId, carry: bool) -> BodyMotion {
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
        carry: if carry { sim.carry(id) } else { None },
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
        let dir = std::path::PathBuf::from(dir).join("carrygrip");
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
/// axes in metres over the entity's position (the character's own frame: x its right, y up,
/// z its back).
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

/// The camera to the character's right (east), looking at the crate and its body.
fn side(at: [f64; 3]) -> Camera {
    Camera {
        position: [at[0] + 3.4, 1.35, at[2] - 0.45],
        target: [at[0], 1.05, at[2] - 0.4],
        fov_y_deg: 38.0,
    }
}

/// The camera ahead of the character, looking back at it over the crate.
fn front(at: [f64; 3]) -> Camera {
    Camera {
        position: [at[0] + 0.2, 1.3, at[2] - 4.0],
        target: [at[0], 1.1, at[2] - 0.2],
        fov_y_deg: 38.0,
    }
}

/// Walks `frames` ticks, a frame each, drawn as the window draws it with what is carried;
/// the time the pictures are taken at.
fn walk(
    s: &mut Session,
    r: &mut WorldRenderer,
    hf: &gamecraft_world::HeightField,
    carrier: EntityId,
    frames: usize,
) -> f64 {
    run(s, "sim.input", json!({"entity": "Carrier", "forward": 1}));
    let mut time_s = 0.0;
    for _ in 0..frames {
        run(s, "sim.step", json!({"ticks": 1}));
        time_s += DT;
        let world = s.current_world();
        assert_eq!(r.sync(world, Some(hf)), body_problems());
        r.set_bodies(
            [(carrier, motion(s.live().unwrap(), world, carrier, true))]
                .into_iter()
                .collect(),
        );
    }
    time_s
}

/// The skeleton of the engine's mannequin, once its bytes are read.
fn mannequin() -> Skeleton {
    let bytes = body();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    data.rig
        .as_ref()
        .expect("the mannequin is a rig")
        .skeleton
        .clone()
}

/// Says of the posed character that each wrist is within 3 cm of where it is asked, left
/// first, that its palms face as asked and its fingers point forward.
fn grip_is(
    r: &WorldRenderer,
    id: EntityId,
    sk: &Skeleton,
    asked: [[f32; 3]; 2],
    palms: [[f32; 3]; 2],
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
        assert!(
            miss <= 0.03,
            "{what}: the {side} wrist: {wrist:?} against {:?} ({miss})",
            asked[i]
        );
        let palm = palm_normal(sk, &palette, side);
        let fingers = fingers_dir(sk, &palette, side);
        let turned = (palm - Vec3::from(palms[i])).length();
        let pointing = (fingers - Vec3::NEG_Z).length();
        println!(
            "{what}: the {side} wrist at {wrist:?}, {miss} from where it is asked; its palm faces {palm:?}, its fingers point {fingers:?}"
        );
        assert!(
            turned <= 0.03 && pointing <= 0.03,
            "{what}: the {side} hand is turned {palm:?}, its fingers {fingers:?}"
        );
    }
}

#[test]
fn a_character_walking_with_a_held_box_grips_its_sides() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let sk = mannequin();
    r.provide_asset(BODY, body());
    let (world, hf, carrier, crate_id) = field();
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Crate", "by": "Carrier"}),
    );
    let time_s = walk(&mut s, &mut r, &hf, carrier, FRAMES);
    let world = s.current_world();
    let sim = s.live().unwrap();
    let at = world.entity(carrier).unwrap().position;
    let carry = sim.carry(carrier).expect("it carries the crate");
    assert_eq!(carry.body, crate_id);
    // It walked: a metre and a half north in a second and a half, crate in hands.
    assert!(
        at[2] < -0.9,
        "the carrier walked north: {at:?} (the crate at {:?})",
        world.entity(crate_id).unwrap().position
    );
    assert!(
        sim.holding(carrier).is_some(),
        "the crate is still in its hands"
    );

    // From the side.
    let side_view = still(&mut r, side(at), time_s, Some("carry-walk-side.png"));
    assert!(side_view.problems.is_empty(), "{:?}", side_view.problems);
    // Each wrist on a side face of the crate where the simulation put it: a third of the
    // way up from its bottom, a little ahead of its near face, the palm off the face; the
    // palms face each other across the crate, the fingers forward.
    let x = carry.half[0] as f32 + GRIP_OFF_M;
    let y = carry.point[1] as f32 - carry.half[1] as f32 * (1.0 - 2.0 * GRIP_HEIGHT_SHARE);
    let z = carry.point[2] as f32 + carry.half[2] as f32 - GRIP_FORWARD_M;
    grip_is(
        &r,
        carrier,
        &sk,
        [[-x, y, z], [x, y, z]],
        [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]],
        "carrying the crate",
    );
    // The crate is drawn where the simulation has it: in the character's frame, ahead of it.
    let crate_at = world.entity(crate_id).unwrap().position;
    let ahead = at[2] - crate_at[2];
    assert!(
        (0.3..=0.9).contains(&ahead),
        "the crate hangs ahead of the carrier: {crate_at:?} against {at:?}"
    );

    // From the front and from the front's left, the same tick.
    let front_view = still(&mut r, front(at), time_s, Some("carry-walk-front.png"));
    assert!(front_view.problems.is_empty(), "{:?}", front_view.problems);
    let quarter = still(
        &mut r,
        three_quarter(at),
        time_s,
        Some("carry-walk-three-quarter.png"),
    );
    assert!(quarter.problems.is_empty(), "{:?}", quarter.problems);

    // The same walk with nothing said of the carry, half a second on (the time the blend
    // out takes): the arms swing as they did before, and that is another picture.
    let wrists = joints_at(&r, carrier, &sk, &["hand_l", "hand_r"]);
    r.set_bodies(
        [(carrier, motion(sim, world, carrier, false))]
            .into_iter()
            .collect(),
    );
    let empty = still(
        &mut r,
        side(at),
        time_s + 0.5,
        Some("carry-walk-empty-arms.png"),
    );
    assert!(empty.problems.is_empty(), "{:?}", empty.problems);
    let swung = joints_at(&r, carrier, &sk, &["hand_l", "hand_r"]);
    for (on, off) in wrists.iter().zip(&swung) {
        assert!(
            (*on - *off).length() > 0.1,
            "without the carry the arm swings elsewhere: {on:?} against {off:?}"
        );
    }
    let pixels = differing(&side_view, &empty);
    println!("the carry moves {pixels} pixels of the side view");
    assert!(pixels > 300, "the carry is in the picture: {pixels} pixels");
}

/// A case too narrow for its sides (12 cm) is carried from under its near lower edge: both
/// wrists under its bottom a fist apart, the palms up, the fingers forward, while its
/// carrier walks. Stills `carry-narrow-side.png` and `carry-narrow-three-quarter.png`.
#[test]
fn a_narrow_case_is_carried_from_under() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let sk = mannequin();
    r.provide_asset(BODY, body());
    let (world, hf, carrier, case) = narrow_field();
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Case", "by": "Carrier"}),
    );
    let time_s = walk(&mut s, &mut r, &hf, carrier, FRAMES);
    let world = s.current_world();
    let sim = s.live().unwrap();
    let at = world.entity(carrier).unwrap().position;
    let carry = sim.carry(carrier).expect("it carries the case");
    assert_eq!(carry.body, case);
    assert_eq!(
        carry.style,
        CarryStyle::TwoHands,
        "6 kg is too heavy for one hand"
    );
    assert!(
        (carry.half[0] as f32) < GRIP_MIN_ASIDE_M,
        "the case is too narrow for its sides: {:?}",
        carry.half
    );
    let side_view = still(&mut r, side(at), time_s, Some("carry-narrow-side.png"));
    assert!(side_view.problems.is_empty(), "{:?}", side_view.problems);
    // Each wrist under the case's bottom, a fist apart from the other, a little ahead of its
    // near face, the palm up under it, the fingers forward.
    let x = GRIP_MIN_ASIDE_M;
    let y = carry.point[1] as f32 - carry.half[1] as f32 - GRIP_OFF_M;
    let z = carry.point[2] as f32 + carry.half[2] as f32 - GRIP_FORWARD_M;
    grip_is(
        &r,
        carrier,
        &sk,
        [[-x, y, z], [x, y, z]],
        [[0.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        "carrying the narrow case",
    );
    let quarter = still(
        &mut r,
        three_quarter(at),
        time_s,
        Some("carry-narrow-three-quarter.png"),
    );
    assert!(quarter.problems.is_empty(), "{:?}", quarter.problems);
    // With nothing said of the carry, the arms swing: another picture.
    r.set_bodies(
        [(carrier, motion(sim, world, carrier, false))]
            .into_iter()
            .collect(),
    );
    let empty = still(&mut r, side(at), time_s + 0.5, None);
    assert!(empty.problems.is_empty(), "{:?}", empty.problems);
    let pixels = differing(&side_view, &empty);
    println!("the carry under the case moves {pixels} pixels of the side view");
    assert!(pixels > 300, "the carry is in the picture: {pixels} pixels");
}

/// The motivating case: a lantern (a light, small body that says nothing) is carried in the
/// left hand, over its shoulder, and the right arm is the stance's. A still,
/// `carry-lantern.png`.
#[test]
fn a_lantern_is_carried_in_the_left_hand_over_its_shoulder() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let sk = mannequin();
    r.provide_asset(BODY, body());
    let (mut world, hf) = flat();
    let carrier = add(&mut world, "Carrier", BODY, true, [0.0; 3]);
    world
        .entity_mut(carrier)
        .unwrap()
        .set_component(Component::Character(Character {
            throw: Some(Throw::default()),
            ..Character::default()
        }));
    let lantern = world
        .add_entity(EntityDraft {
            name: "Lantern".into(),
            position: [0.1, 0.0, -0.6],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [0.16, 0.16, 0.16],
                    color: [0.95, 0.75, 0.2],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(2.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "body.pick_up",
        json!({"entity": "Lantern", "by": "Carrier"}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    let world = s.current_world();
    let sim = s.live().unwrap();
    let carry = sim.carry(carrier).expect("it carries the lantern");
    assert_eq!(carry.body, lantern);
    assert_eq!(
        gamecraft_world::Body::of_mass(2.0).carry_style(2.0, 0.08),
        CarryStyle::OneHand,
        "a light, small body is carried in one hand by default"
    );
    assert_eq!(carry.style, CarryStyle::OneHand);
    assert_eq!(r.sync(world, Some(&hf)), body_problems());
    // The same standing character with nothing said of the carry first: the stance's arms.
    let time_s = 1.0;
    r.set_bodies(
        [(carrier, motion(sim, world, carrier, false))]
            .into_iter()
            .collect(),
    );
    let empty = still(&mut r, three_quarter([0.0; 3]), time_s, None);
    assert!(empty.problems.is_empty(), "{:?}", empty.problems);
    let before: Vec<Mat4> = r
        .character_palette(carrier)
        .expect("the body is posed")
        .to_vec();
    // Then with the carry, at the same time: the first picture of a carry is fully in.
    r.set_bodies(
        [(carrier, motion(sim, world, carrier, true))]
            .into_iter()
            .collect(),
    );
    let held = still(
        &mut r,
        three_quarter([0.0; 3]),
        time_s,
        Some("carry-lantern.png"),
    );
    assert!(held.problems.is_empty(), "{:?}", held.problems);
    let left = joints_at(&r, carrier, &sk, &["hand_l"])[0];
    // Over the near shoulder of the ball: halfway up its near side, a palm's length out.
    let r_ball = 0.08 * std::f32::consts::FRAC_1_SQRT_2;
    let p = PALM_M * std::f32::consts::FRAC_1_SQRT_2;
    let asked = Vec3::new(
        carry.point[0] as f32,
        carry.point[1] as f32 + r_ball + p,
        carry.point[2] as f32 + carry.half[2] as f32 * std::f32::consts::FRAC_1_SQRT_2 + p,
    );
    let miss = (left - asked).length();
    assert!(
        miss <= 0.03,
        "the left wrist over the lantern: {left:?} against {asked:?} ({miss})"
    );
    // The right arm and everything but the left arm are the stance's, to the bit.
    let after = r.character_palette(carrier).expect("the body is posed");
    let rest = sk.rig.rest_space();
    for name in [
        "upperarm_r",
        "lowerarm_r",
        "hand_r",
        "pelvis",
        "head",
        "thigh_l",
        "foot_r",
    ] {
        let j = sk.joint(name).unwrap();
        let bind = rest[sk.joints[j].node].transform_point3(Vec3::ZERO);
        assert_eq!(
            before
                .get(j)
                .copied()
                .unwrap()
                .transform_point3(bind)
                .to_array(),
            after
                .get(j)
                .copied()
                .unwrap()
                .transform_point3(bind)
                .to_array(),
            "`{name}` moved"
        );
    }
    assert!(
        differing(&empty, &held) > 100,
        "the carry is in the picture"
    );
}

/// A view from the front's left, a little above, of a character at `at`.
fn three_quarter(at: [f64; 3]) -> Camera {
    Camera {
        position: [at[0] - 2.2, 1.6, at[2] - 3.0],
        target: [at[0], 1.15, at[2] - 0.25],
        fov_y_deg: 38.0,
    }
}
