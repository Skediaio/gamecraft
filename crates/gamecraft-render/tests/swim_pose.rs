//! The pose in the water (`docs/design/water.md`, *The pose in the water*; `src/swim.rs`).
//!
//! On the engine's own mannequin (`examples/characters/mannequin.glb`, whose file holds no
//! clip of the water, so the whole body is turned): a swimmer is turned forward about the
//! level it floats at by the named angle, a diver going down is head down and one rising is
//! head up, each a rigid turn of the standing body, and a body that is down is drawn lying as
//! it always was, the middle of it at the surface where the simulation rests it. A model
//! with a clip named for the pose plays it, its chest at that level: the maths of it, without
//! a GPU, on the box mannequin of `common`. The stills are kept as `out/render-swim-pose*.png`
//! (`GAMECRAFT_OUT_DIR`). The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::skinned::{self, BODY, Mask, palettes_apart};
use common::{EYE, HIPS, clips, joint, locals_of, one_key, prone, stance_clips};
use gamecraft_render::keyframes::Clip;
use gamecraft_render::pose::{Motion, Pose, StancePose};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::swim::{
    self, DIVE_TILT_DEG, RISE_TILT_DEG, SWIM_TILT_DEG, WaterPose, WaterState,
};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Health, Swim, Water, World};
use glam::{Mat4, Quat, Vec3};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Where a body turns in the water on a default character: the level it floats at, 1.5 m over
/// its base.
const PIVOT: Vec3 = Vec3::new(0.0, 1.5, 0.0);

/// The body of a swimmer at the surface, going north.
fn swimming() -> BodyMotion {
    BodyMotion {
        swimming: true,
        velocity: [0.0, 0.0, -1.0],
        ..BodyMotion::default()
    }
}

/// The body of a diver going down at the diver's speed.
fn diving() -> BodyMotion {
    BodyMotion {
        swimming: true,
        under_water: true,
        velocity: [0.0, -1.0, 0.0],
        ..BodyMotion::default()
    }
}

/// The body of a diver rising at the buoyancy's.
fn rising() -> BodyMotion {
    BodyMotion {
        swimming: true,
        under_water: true,
        velocity: [0.0, 0.5, 0.0],
        ..BodyMotion::default()
    }
}

/// Where `up` points after the body was turned `tilt_deg` forward: (0, cos, -sin), by glam's
/// own turn about -X.
fn up_after(tilt_deg: f32) -> Vec3 {
    Quat::from_rotation_x((-tilt_deg).to_radians()) * Vec3::Y
}

/// A model without clips of the water: the whole body is turned.
fn no_clips() -> Vec<Clip> {
    Vec::new()
}

/// Where the pelvis' up points once the fit has placed the body, on the box mannequin.
fn up_of(sk: &gamecraft_render::pose::Skeleton, pose: &StancePose) -> Vec3 {
    pose.fit
        .transform_vector3(sk.globals(&pose.pose)[HIPS].transform_vector3(Vec3::Y))
        .normalize()
}

#[test]
fn a_swimmer_lies_forward_about_the_level_it_floats_at() {
    let sk = common::skeleton();
    let stance = stance_clips(&sk.rig, &clips());
    let none = no_clips();
    let eye = joint(EYE);
    let drawn = |water: WaterPose| {
        let motion = swim::motion_in_water(Motion::default(), water, false);
        // The same body, standing, as the pose is taken on it in the water.
        let base = sk.stance(&stance, &motion);
        let mut drawn = sk.stance(&stance, &motion);
        let played = WaterState::default().step(water, &none, 0.0);
        assert_eq!(
            played.tilt_deg,
            water.tilt_deg(),
            "the first picture is whole"
        );
        assert!(
            sk.swims(&mut drawn, &none, &played, &motion, PIVOT),
            "{water:?}"
        );
        (drawn, base)
    };
    let at = |pose: &StancePose, joint: usize| {
        pose.joint_position(&sk, joint)
            .unwrap_or_else(|| panic!("joint {joint}"))
    };
    // Where the pelvis' up points, once the fit has placed the body.
    let up_of = |pose: &StancePose| up_of(&sk, pose);
    for (water, tilt) in [
        (WaterPose::Swim, SWIM_TILT_DEG),
        (WaterPose::DiveDown, DIVE_TILT_DEG),
        (WaterPose::DiveUp, RISE_TILT_DEG),
    ] {
        let (pose, base) = drawn(water);
        // The whole body, turned about the level it floats at: every joint is where a turn
        // of the model's axes by that angle about it puts the joint of the standing body.
        for node in [
            HIPS,
            common::SPINE,
            common::NECK,
            common::HEAD,
            EYE,
            common::FOOT_R,
        ] {
            let want =
                swim::tilted(Mat4::IDENTITY, PIVOT, tilt).transform_point3(at(&base, joint(node)));
            let got = at(&pose, joint(node));
            assert!(
                (got - want).length() < 2e-5,
                "{water:?}: joint {node} at {got:?}, the turn's {want:?}"
            );
        }
        // The body's up went the way glam turns the standing body's about -X: forward.
        let up = up_of(&pose);
        let want = Quat::from_rotation_x((-tilt).to_radians()) * up_of(&base);
        assert!((up - want).length() < 1e-4, "{water:?}: up {up:?}");
        assert!(
            (up - up_after(tilt)).length() < 1e-4,
            "{water:?}: up {up:?}"
        );
        // The point it turns about stayed where it was.
        let on_level = base.fit.inverse().transform_point3(PIVOT);
        let still = pose.fit.transform_point3(on_level);
        assert!((still - PIVOT).length() < 2e-5, "{water:?}: {still:?}");
    }
    // A swimmer: its chest is at the surface, its eye is out of the water and ahead of the
    // point it turns about (its head is lifted), and its legs trail behind it under the
    // surface.
    let (swimmer, _) = drawn(WaterPose::Swim);
    let chest = at(&swimmer, joint(common::NECK));
    assert!(
        (chest - PIVOT).length() < 0.12,
        "the chest {chest:?}, the level {PIVOT:?}"
    );
    let at_eye = at(&swimmer, eye);
    assert!(
        (at_eye.y - 1.5).abs() < 0.12 && at_eye.z < -0.1,
        "the eye {at_eye:?}"
    );
    let top = swimmer.head_top(&sk).unwrap();
    assert!(top.y >= 1.5 && top.y < 1.75, "the top of the head {top:?}");
    let feet = at(&swimmer, joint(common::FOOT_L));
    assert!(
        feet.y > 1.0 && feet.y < 1.3 && feet.z > 1.2,
        "the feet {feet:?}"
    );
    // A diver going down: its eye is under the level and ahead; its feet are over it, behind.
    let (diver, _) = drawn(WaterPose::DiveDown);
    let at_eye = at(&diver, eye);
    assert!(at_eye.y < 1.4 && at_eye.z < 0.0, "the eye {at_eye:?}");
    let feet = at(&diver, joint(common::FOOT_L));
    assert!(feet.y > 2.3 && feet.z > 0.8, "the feet {feet:?}");
    // One rising: nearly upright, its eye above the level and ahead.
    let (riser, _) = drawn(WaterPose::DiveUp);
    let at_eye = at(&riser, eye);
    assert!(at_eye.y > 1.58 && at_eye.z < -0.1, "the eye {at_eye:?}");
}

#[test]
fn nothing_of_the_water_touches_a_body_out_of_it() {
    let sk = common::skeleton();
    let stance = stance_clips(&sk.rig, &clips());
    let none = no_clips();
    let motion = swim::motion_in_water(Motion::default(), WaterPose::None, false);
    let mut drawn = sk.stance(&stance, &motion);
    let played = WaterState::default().step(WaterPose::None, &none, 0.0);
    assert!(!played.draws());
    assert!(!sk.swims(&mut drawn, &none, &played, &motion, PIVOT));
    assert_eq!(drawn, sk.stance(&stance, &Motion::default()));
}

#[test]
fn a_model_with_a_clip_of_the_water_plays_it_with_its_chest_at_the_level() {
    let sk = common::skeleton();
    let stance = stance_clips(&sk.rig, &clips());
    // A `swim` clip: here the prone pose, the body lying along its facing, as a capture of a
    // stroke would lie.
    let stroke = one_key("swim", &locals_of(&prone(false), &sk.rig));
    let clips = vec![stroke.clone()];
    let chest = sk.node(sk.roles.chest).expect("a shoulder line");
    let motion = swim::motion_in_water(Motion::default(), WaterPose::Swim, true);
    let mut drawn = sk.stance(&stance, &motion);
    let played = WaterState::default().step(WaterPose::Swim, &clips, 0.0);
    assert_eq!(played.clip, Some((0, 0.0)));
    assert_eq!(
        played.tilt_deg, 0.0,
        "a clip of its own is not tilted on top of"
    );
    assert!(sk.swims(&mut drawn, &clips, &played, &motion, PIVOT));
    // What is drawn is the clip in the body's posture, brought so that its chest is at the
    // level the body floats at: nothing else of it is moved.
    let over = sk.in_posture(&Pose::from_clip(&sk.rig, &stroke, 0.0), &motion);
    let at = sk.globals(&over.pose)[chest].transform_point3(Vec3::ZERO);
    let want = StancePose {
        fit: Mat4::from_translation(PIVOT - over.fit.transform_point3(at)) * over.fit,
        ..over
    };
    assert!(palettes_apart(&drawn.palette(&sk), &want.palette(&sk)) < 1e-5);
    let got = drawn.joint_position(&sk, chest).unwrap();
    assert!((got - PIVOT).length() < 1e-5, "the chest {got:?}");
    // The clip lies along the water, not standing: the body's up is level, and its feet are
    // behind the chest, level with it.
    let up = up_of(&sk, &drawn);
    assert!(up.y.abs() < 0.1, "the clip's body stands {up:?}");
    let feet = drawn
        .joint_position(&sk, sk.joint("foot_l").unwrap())
        .unwrap();
    assert!(
        (feet.y - 1.5).abs() < 0.1 && feet.z > 0.8,
        "the feet {feet:?}"
    );
    // The clip's clock loops where it is drawn: the state's clock runs on.
    let mut state = WaterState::default();
    state.step(WaterPose::Swim, &clips, 0.0);
    let later = state.step(WaterPose::Swim, &clips, 7.0);
    assert_eq!(later.clip, Some((0, 7.0)));
}

/// The mannequin as a character with its `swim` block on at `at`; drowned (`health` 0) when
/// `health` is `Some`.
fn mannequin(world: &mut World, name: &str, at: [f64; 3], health: Option<f64>) -> EntityId {
    let mut components = vec![
        skinned::component(BODY),
        Component::Character(Character {
            swim: Some(Swim::on()),
            ..Character::default()
        }),
    ];
    if let Some(current) = health {
        components.push(Component::Health(Health {
            current,
            ..Health::default()
        }));
    }
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Five characters in a row 1.5 m apart, facing -Z, over flat ground: a swimmer at the
/// surface of water 3 m deep (its base 1.5 m under it), a diver going down, one rising, a
/// body that is down where the simulation rests it (0.3 m under the surface) and, for
/// comparison, one that stands in the water as a body out of it does. With `water`, the water
/// is in the world: without it, the same bodies are seen in the air.
fn row(water: bool) -> (World, gamecraft_world::HeightField, [EntityId; 5]) {
    let (bare, hf) = skinned::flat();
    let mut world = bare.clone();
    if water {
        world
            .add_entity(EntityDraft {
                name: "Pond".into(),
                position: [0.0, 3.0, 0.0],
                components: vec![Component::Water(Water::new(
                    0.0,
                    vec![[-40.0, -40.0], [40.0, -40.0], [40.0, 40.0], [-40.0, 40.0]],
                ))],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let ids = [
        mannequin(&mut world, "Swimmer", [-3.0, 1.5, 0.0], None),
        mannequin(&mut world, "Diver", [-1.5, 0.4, 0.0], None),
        mannequin(&mut world, "Riser", [0.0, 1.2, 0.0], None),
        mannequin(&mut world, "Drowned", [1.5, 2.7, 0.0], Some(0.0)),
        mannequin(&mut world, "Stander", [3.0, 0.0, 0.0], None),
    ];
    (world, hf, ids)
}

/// The bodies the host hands over for [`row`].
fn bodies(ids: [EntityId; 5]) -> BTreeMap<EntityId, BodyMotion> {
    [
        (ids[0], swimming()),
        (ids[1], diving()),
        (ids[2], rising()),
        // A body that is down floats in the simulation: the host says so, with the way the
        // water takes it (here a swimmer's pace north). The picture draws it lying as it
        // always did, and the water carries it: no clip of walking.
        (ids[3], swimming()),
        (ids[4], BodyMotion::default()),
    ]
    .into_iter()
    .collect()
}

fn row_view() -> Camera {
    Camera {
        position: [-4.6, 4.9, -7.6],
        target: [0.0, 2.1, 0.0],
        fov_y_deg: 50.0,
    }
}

/// A picture of `camera` at `time_s`, `size` pixels.
fn frame(r: &mut WorldRenderer, camera: Camera, time_s: f64, size: [u32; 2]) -> Picture {
    let [width, height] = size;
    r.render(&PictureRequest {
        width,
        height,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    frame(r, camera, time_s, [640, 360])
}

/// A picture of `camera` at `time_s`, `size` pixels, with every pose of the water at rest. The
/// renderer eases a body from the pose of the frame before and keeps that by entity id, so in
/// a world whose ids another world used (the row without the pond has the others' less one) a
/// body starts from that one's pose: the first gate with a GPU (2026-12-09) drew the riser of
/// that row nearly horizontal, on its way from the diver's 135 degrees to its 25. A frame's
/// clock runs at most a quarter of a second, which turns a body 67.5 degrees: the slowest
/// change, 135, is over in two frames, and three are asked, half a second apart.
fn settled(r: &mut WorldRenderer, camera: Camera, time_s: f64, size: [u32; 2]) -> Picture {
    let mut p = frame(r, camera, time_s, size);
    for step in 1..3 {
        p = frame(r, camera, time_s + 0.5 * f64::from(step), size);
    }
    p
}

fn evidence(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// A view of what lies at the origin broadside (a drowned body lies along X, its head to
/// the left), from behind it, a little over the ground.
fn broadside() -> Camera {
    Camera {
        position: [0.2, 1.5, 3.8],
        target: [0.0, 0.4, 0.0],
        fov_y_deg: 60.0,
    }
}

/// Rows over the ground under a body that a mask of it leaves out ([`seen_from`]): the ground
/// a body shades and the shadow it casts there lie within a hand's width of where it stands
/// or lies. A bounding box that took the shadow made a standing body out to be a metre deep
/// (the first gate with a GPU, 2026-12-09: 64 px wide against 110 tall).
const CLEAR_ROWS: usize = 16;

/// The body of one character of a world without water, from `camera`: what the picture shows
/// of it (against the same picture of the empty ground, over the rows [`CLEAR_ROWS`] above the
/// ground under the origin), and the picture.
fn seen_from(
    r: &mut WorldRenderer,
    bare: &World,
    hf: &gamecraft_world::HeightField,
    world: &World,
    id: EntityId,
    body: BodyMotion,
    camera: Camera,
) -> (Mask, Picture) {
    assert_eq!(r.sync(bare, Some(hf)), Vec::<String>::new());
    let empty = skinned::picture(r, camera, 0.0);
    assert_eq!(r.sync(world, Some(hf)), Vec::<String>::new());
    r.set_bodies(BTreeMap::from([(id, body)]));
    let p = settled(r, camera, 1.0, [320, 240]);
    let above = skinned::pixel(&camera, [0.0, 0.0, 0.0]).1.round() as usize;
    let mask =
        Mask::of(&p, &empty, above.saturating_sub(CLEAR_ROWS)).expect("a body in the picture");
    (mask, p)
}

#[test]
fn the_mannequin_in_the_water_turns_about_the_level_it_floats_at_and_the_drowned_lie() {
    let Some((_gpu, mut r)) = skinned::gpu() else {
        return;
    };
    let bytes = skinned::body();
    let data = skinned::parse(&bytes);
    let rig = data.rig.as_ref().expect("the body has a rig").clone();
    r.provide_asset(BODY, bytes);
    let (bare, hf) = skinned::flat();
    let (wet, _, ids) = row(true);
    let [swimmer, diver, riser, drowned, stander] = ids;

    // The pond, with the five in it: what a player sees.
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = still(&mut r, row_view(), 0.0);
    assert_eq!(r.sync(&wet, Some(&hf)), Vec::<String>::new());
    r.set_bodies(bodies(ids));
    let pond = still(&mut r, row_view(), 1.0);
    evidence("render-swim-pose-water.png", &pond);
    assert!(
        skinned::differing(&pond, &empty) > 2000,
        "the bodies are in it"
    );

    // What the renderer drew, against the maths: the swimmer is the standing body (the one
    // out of the water, posed as it is at the same moment) turned about the level it floats
    // at, whole: the one turn takes the pelvis and the leg alike...
    let palette = |id: EntityId| {
        r.character_palette(id)
            .unwrap_or_else(|| panic!("a body is posed"))
            .to_vec()
    };
    let hips = rig.skeleton.joint("pelvis").expect("the pelvis");
    let leg = rig.skeleton.joint("thigh_l").expect("the thigh");
    let standing = palette(stander);
    for (id, tilt) in [
        (swimmer, SWIM_TILT_DEG),
        (diver, DIVE_TILT_DEG),
        (riser, RISE_TILT_DEG),
    ] {
        let turned = palette(id);
        let of_hips = turned[hips] * standing[hips].inverse();
        let of_leg = turned[leg] * standing[leg].inverse();
        assert!(
            palettes_apart(&[of_hips], &[of_leg]) < 2e-4,
            "one turn for the whole body ({tilt} degrees)"
        );
        // ...about the level it floats at: the point the one turn leaves where it was (its
        // fixed point, found from the turn itself: whatever the fit did to the model, the
        // point of the character's under the pivot is the one that stays), and it points the
        // body's up the way a turn of that angle forward does.
        let (_, turn, at) = of_hips.to_scale_rotation_translation();
        let up = turn * Vec3::Y;
        let (c, s) = (up.y, -up.z);
        let det = (1.0 - c) * (1.0 - c) + s * s;
        let fixed = Vec3::new(
            0.0,
            ((1.0 - c) * at.y + s * at.z) / det,
            (-s * at.y + (1.0 - c) * at.z) / det,
        );
        assert!(
            (fixed - PIVOT).length() < 2e-3,
            "{tilt} degrees: the level it floats at went to {fixed:?}"
        );
        assert!(
            (up - up_after(tilt)).length() < 2e-3,
            "{tilt} degrees: up {up:?}, wanted {:?}",
            up_after(tilt)
        );
    }
    // A swimmer's feet trail behind it under the surface, a diver's are over the level it
    // turns about, as they leave a diving board (in the still it stands 0.4 m over the bed, so
    // its feet are just under the surface); a body that is down has none planted. The feet are
    // in world axes: over each one's base.
    for (id, base, low, high, back) in [(swimmer, 1.5, 1.0, 1.35, 1.2), (diver, 0.4, 2.3, 3.0, 0.8)]
    {
        let feet = r.character_feet(id).expect("feet");
        assert_eq!(feet.len(), 2);
        for foot in &feet {
            let over = foot.y - base;
            assert!(
                over > low && over < high && foot.z > back,
                "a foot at {foot:?}, {over} over its base"
            );
        }
    }
    assert!(r.character_feet(drowned).is_none(), "down: no foot planted");
    // The drowned body is posed as the standing body is, though the water takes it along at a
    // metre a second: no pose of the water goes on it, and carried as it is it plays no clip
    // of walking. (Where it lies, its middle at the surface, is the simulation's; lying is
    // the placement's, as it always was.)
    assert!(
        palettes_apart(&palette(drowned), &standing) < 2e-4,
        "a body that is down takes no pose of the water and walks not"
    );

    // The same five without the water, at rest: the poses themselves, to look at.
    let (dry, _, dry_ids) = row(false);
    assert_eq!(r.sync(&dry, Some(&hf)), Vec::<String>::new());
    r.set_bodies(bodies(dry_ids));
    let poses = settled(&mut r, row_view(), 2.0, [640, 360]);
    evidence("render-swim-pose-poses.png", &poses);

    // From the side, without the water (61 px a metre from `side`; the model is 1.8 m tall and
    // less than half a metre deep): a standing body is tall and thin in the picture, a swimmer
    // long and flat, and a drowned body too. What each mask came to is printed, and the stills
    // are kept to look at.
    let (mut world, _) = skinned::flat();
    let stander = mannequin(&mut world, "Stander", [0.0, 0.0, 0.0], None);
    let (stand, p) = seen_from(
        &mut r,
        &bare,
        &hf,
        &world,
        stander,
        BodyMotion::default(),
        skinned::side(),
    );
    evidence("render-swim-pose-side-stander.png", &p);
    println!("standing: {stand:?}");
    assert!(
        stand.height() > 2 * stand.width(),
        "tall and thin: {stand:?}"
    );
    let (mut world, _) = skinned::flat();
    let swimmer = mannequin(&mut world, "Swimmer", [0.0, 0.0, 0.0], None);
    let (swam, p) = seen_from(
        &mut r,
        &bare,
        &hf,
        &world,
        swimmer,
        swimming(),
        skinned::side(),
    );
    evidence("render-swim-pose-side-swimmer.png", &p);
    println!("swimming: {swam:?}");
    // Long and flat: turned 75 degrees about the level it floats at, the body lies along the
    // water, a metre and a half of it, and stands about a metre from the toes that hang lowest
    // to the top of the head: half again as long as it is tall, more than twice the depth of a
    // standing body, and not as tall as one.
    assert!(
        swam.width() * 2 > 3 * swam.height(),
        "long and flat: {swam:?}"
    );
    assert!(
        swam.width() > 2 * stand.width(),
        "{swam:?} against {stand:?}"
    );
    assert!(swam.height() < stand.height(), "{swam:?} against {stand:?}");
    // The top of a swimmer is at the surface (the level it floats at, and a hand's width
    // over it): lower in the picture than the top of the standing body, by what the turn takes
    // off its height.
    assert!(
        swam.y0 > stand.y0 + 2,
        "the top of the swimmer at row {}, of the standing body at {}",
        swam.y0,
        stand.y0
    );
    let (mut world, _) = skinned::flat();
    let drowned = mannequin(&mut world, "Drowned", [0.0, 0.0, 0.0], Some(0.0));
    let (dead, p) = seen_from(&mut r, &bare, &hf, &world, drowned, swimming(), broadside());
    evidence("render-swim-pose-side-drowned.png", &p);
    println!("drowned: {dead:?}");
    assert!(dead.width() > 2 * dead.height(), "long and flat: {dead:?}");
}
