//! Getting up from a clip (`gamecraft_render::getup`; `docs/design/animation.md`, *Down and
//! alive, and getting up*). A pack names a get-up clip of a character's file, `get_up` or
//! `get_up_supine`, with its length (its keys) and its two moments (`interruptible_s`,
//! `weight_bearing_s`); the engine plays it and falls back to its own 1.5 s blend without
//! one. Without a GPU, on the engine's own mannequin (`examples/characters/mannequin.glb`)
//! with the test clip (`tests/fixtures/get-up.clip.json`, made by
//! `tools/characters/get_up_clip.py`): the rig reads its clips by name with the moments
//! resolved; the posture of a lying picture; the phases on the picture's clock; the pose at
//! known times of the clip, counted where the clip's own key poses put the body. Drawn (a GPU;
//! the test skips without an adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`): a body gets up
//! with the clip of its pack beside a body without one, and a third is cut short by walking.
//! The stills are `get-up-*.png`, written under `GAMECRAFT_OUT_DIR/get-up/` when a folder is
//! named.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use common::bits;
use common::skinned::{BODY, add, body, differing, flat, gpu};
use gamecraft_render::downpose::{GET_UP_S, Life, Lying};
use gamecraft_render::getup::ease as smooth;
use gamecraft_render::getup::{
    GET_UP_BLEND_S, GetUp, GetUpClips, Phase, Rising, cut_at, phase, posture_of,
};

use gamecraft_project::skin::Lying as Posture;
use gamecraft_project::skin::Moments;
use gamecraft_render::keyframes::Clip;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, Pose, Skeleton, StancePose};
use gamecraft_render::rig::{BodyMotion, CharacterRig};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::DT;
use gamecraft_world::{Component, EntityId, Health, World};
use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};
use serde_json::{Value, json};

fn repo(path: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

const CLIP: &str = "get-up.clip.json";
const PLAIN: &str = "characters/plain.glb";

/// The test clip, as the generator wrote it.
fn fixture() -> Vec<u8> {
    std::fs::read(repo(
        "crates/gamecraft-render/tests/fixtures/get-up.clip.json",
    ))
    .unwrap()
}

/// The test clip with its own `name` field set to `clip` (a clip-list recipe renames the
/// clip to the recipe's `name`, so this only makes the file's own name agree with it).
fn fixture_named(clip: &str) -> Vec<u8> {
    let mut doc: Value = serde_json::from_slice(&fixture()).unwrap();
    doc["name"] = json!(clip);
    serde_json::to_vec(&doc).unwrap()
}

/// A clip list beside the mannequin, as a pack writes one: the test clip as `get_up`, with
/// its moments; more recipes after it.
fn list(moments: Value, more: Value) -> Vec<u8> {
    let mut clips = vec![json!({
        "name": "get_up",
        "clip": CLIP,
        "interruptible_s": moments[0],
        "weight_bearing_s": moments[1],
    })];
    if let Some(extra) = more.as_array() {
        clips.extend(extra.iter().cloned());
    }
    serde_json::to_vec(&json!({"gamecraft_clips": 1, "clips": clips})).unwrap()
}

/// The mannequin read with a clip list beside it and the test clip handed over.
const SUPINE_CLIP: &str = "get-up-supine.clip.json";

fn with_list(list: &[u8]) -> ModelData {
    model::parse_with_clips(
        &body(),
        &|path: &str| match path {
            CLIP => Some(fixture()),
            SUPINE_CLIP => Some(fixture_named("get_up_supine")),
            _ => None,
        },
        &[],
        &[],
        None,
        Some(list),
        &|_: &str| None,
    )
    .expect("the model reads")
}

/// The mannequin with the test clip as its `get_up`, interruptible from 0.9 s and bearing
/// weight from 1.0 s.
fn listed() -> ModelData {
    with_list(&list(json!([0.9, 1.0]), json!([])))
}

fn rig_of(data: &ModelData) -> &CharacterRig {
    data.rig.as_ref().expect("the mannequin is a rig")
}

fn clip_of<'a>(data: &'a ModelData, name: &str) -> &'a Clip {
    data.animation
        .as_ref()
        .expect("the file has its animation")
        .clips
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("the model has a clip `{name}`"))
}

/// Two phases at the same place: the same one, their times and shares within a millionth.
fn same(got: Phase, wanted: Phase) {
    match (got, wanted) {
        (Phase::Over, Phase::Over) => {}
        (Phase::In { t_s: a, share: x }, Phase::In { t_s: b, share: y })
        | (Phase::Out { t_s: a, share: x }, Phase::Out { t_s: b, share: y }) => {
            assert!((a - b).abs() <= 1e-6, "{got:?} against {wanted:?}");
            assert!((x - y).abs() <= 1e-6, "{got:?} against {wanted:?}");
        }
        (Phase::Clip { t_s: a }, Phase::Clip { t_s: b }) => {
            assert!((a - b).abs() <= 1e-6, "{got:?} against {wanted:?}");
        }
        _ => panic!("{got:?} against {wanted:?}"),
    }
}

fn near(a: f64, b: f64, tolerance: f64, what: &str) {
    assert!(
        (a - b).abs() <= tolerance,
        "{what}: {a} against {b} (tolerance {tolerance})"
    );
}

fn near_at(at: Vec3, [x, y, z]: [f64; 3], tolerance: f64, what: &str) {
    for ((got, want), axis) in at.to_array().iter().zip([x, y, z]).zip(["x", "y", "z"]) {
        assert!(
            (f64::from(*got) - want).abs() <= tolerance,
            "{what}: {axis} is {got}, wanted {want} (tolerance {tolerance}); at {at:?}"
        );
    }
}

/// Where the joint `name` is in a pose, in metres over the entity's position.
fn joint_at(sk: &Skeleton, pose: &StancePose, name: &str) -> Vec3 {
    pose.joint_position(sk, sk.joint(name).expect("the mannequin has the joint"))
        .expect("the joint is placed")
}

/// The GLB's JSON and its binary chunk.
fn glb_parts(bytes: &[u8]) -> (Value, Vec<u8>) {
    let (json_len, kind) = (
        u32::from_le_bytes(bytes[12..16].try_into().unwrap()),
        &bytes[16..20],
    );
    assert_eq!(kind, b"JSON", "the first chunk is the JSON");
    let start = 20;
    let doc: Value = serde_json::from_slice(&bytes[start..start + json_len as usize]).unwrap();
    let bin_at = start + json_len as usize + 8;
    let bin_len = u32::from_le_bytes(
        bytes[start + json_len as usize..bin_at - 4]
            .try_into()
            .unwrap(),
    );
    (doc, bytes[bin_at..bin_at + bin_len as usize].to_vec())
}

/// A GLB of the mannequin whose JSON is `doc`, over its own binary chunk.
fn glb_of(doc: &Value, bin: &[u8]) -> Vec<u8> {
    let mut text = serde_json::to_vec(doc).unwrap();
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut bin = bin.to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut out = Vec::new();
    // Header, JSON chunk, BIN chunk: the total goes in front once known.
    out.extend_from_slice(&0x46546c67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4e4f534au32.to_le_bytes());
    out.extend_from_slice(&text);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004e4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    let total = out.len() as u32;
    out[8..12].copy_from_slice(&total.to_le_bytes());
    out
}

/// The mannequin with one more animation: a copy of `of`, named `name`, saying `said` in
/// its `extras.gamecraft`.
fn with_animation(name: &str, of: &str, said: Value) -> Vec<u8> {
    let (mut doc, bin) = glb_parts(&body());
    let animations = doc["animations"].as_array_mut().unwrap();
    let mut copy = animations
        .iter()
        .find(|a| a["name"] == of)
        .expect("the mannequin has the animation")
        .clone();
    copy["name"] = json!(name);
    copy["extras"] = json!({"gamecraft": said});
    animations.push(copy);
    glb_of(&doc, &bin)
}

// ---- What the rig reads -------------------------------------------------------------------------------

#[test]
fn a_rig_holds_the_get_up_clips_of_its_pack_by_name_with_their_moments() {
    // A clip list beside the model: the test clip as `get_up` with its moments, and as
    // `get_up_supine` with a moment beyond the clip and none for the weight.
    let data = with_list(&list(
        json!([0.9, 1.0]),
        json!([{"name": "get_up_supine", "clip": SUPINE_CLIP, "interruptible_s": 5.0}]),
    ));
    let rig = rig_of(&data);
    let length = f64::from(clip_of(&data, "get_up").duration);
    near(length, 2.4, 1e-3, "the clip's length is its last key");
    let prone = rig.get_up.prone.as_ref().expect("the prone get-up is read");
    assert_eq!(prone.from, Posture::Prone);
    near(prone.length_s, 2.4, 1e-6, "its length");
    near(
        prone.interruptible_s,
        0.9,
        1e-6,
        "interruptible from 0.9 s, as the recipe says",
    );
    near(
        prone.weight_bearing_s,
        1.0,
        1e-6,
        "bearing weight from 1.0 s",
    );
    assert_eq!(prone.clip.name, "get_up");
    let supine = rig.get_up.supine.as_ref().unwrap_or_else(|| {
        panic!(
            "the supine get-up is read; clips: {:?}; said: {:?}",
            data.animation.as_ref().map(|a| a
                .clips
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()),
            data.warnings
        )
    });
    assert_eq!(supine.from, Posture::Supine);
    near(
        supine.interruptible_s,
        2.4,
        1e-6,
        "a moment beyond the clip is the clip's length",
    );
    near(
        supine.weight_bearing_s,
        2.4,
        1e-6,
        "a moment the recipe does not give is the clip's length",
    );
    assert_eq!(rig.get_up.get(Posture::Prone), Some(prone));
    assert_eq!(rig.get_up.get(Posture::Supine), Some(supine));
    assert!(!rig.get_up.is_empty());

    // The file's own, without a list: no get-up.
    let plain: ModelData = model::parse(&body(), &|_: &str| None).expect("the mannequin reads");
    let rig = rig_of(&plain);
    assert_eq!(
        rig.get_up,
        GetUpClips::default(),
        "the mannequin names no get-up"
    );
    assert!(rig.get_up.is_empty());
    assert_eq!(rig.get_up.get(Posture::Prone), None);

    // A clip of one key is a still pose, not a get-up.
    let still = Clip {
        name: "get_up".to_string(),
        duration: 0.0,
        ..clip_of(&plain, "pose_stand").clone()
    };
    assert_eq!(GetUp::of(still, Moments::default()), None);

    // What the locomotion says of a clip says nothing of get-ups: the moments stay with the rig.
    let set = rig.locomotion.as_ref().expect("the mannequin walks");
    assert_eq!(
        set.info("walk").expect("declared").get_up,
        Moments::default()
    );
}

#[test]
fn a_get_up_declared_in_the_file_s_extras_is_read_too() {
    // The mannequin's `idle` copied as `get_up`, with the moments in its extras.
    let bytes = with_animation(
        "get_up",
        "idle",
        json!({"interruptible_s": 0.3, "weight_bearing_s": 0.4}),
    );
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    let get_up = rig_of(&data)
        .get_up
        .prone
        .as_ref()
        .expect("the get-up is read");
    let idle = clip_of(&data, "idle");
    near(
        get_up.length_s,
        f64::from(idle.duration),
        1e-9,
        "its length is the animation's",
    );
    near(
        get_up.interruptible_s,
        0.3,
        1e-9,
        "interruptible from 0.3 s",
    );
    near(
        get_up.weight_bearing_s,
        0.4,
        1e-9,
        "bearing weight from 0.4 s",
    );

    // A moment of another kind than a number is as good as one that is absent: the length.
    let bytes = with_animation(
        "get_up",
        "idle",
        json!({"interruptible_s": "soon", "weight_bearing_s": -1.0}),
    );
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    let get_up = rig_of(&data)
        .get_up
        .prone
        .as_ref()
        .expect("the get-up is read");
    near(
        get_up.interruptible_s,
        get_up.length_s,
        1e-9,
        "never: the clip's length",
    );
    near(
        get_up.weight_bearing_s,
        get_up.length_s,
        1e-9,
        "at its end: the clip's length",
    );
}

// ---- How the body lies --------------------------------------------------------------------------------

/// Where the renderer draws a body down at the origin: rolled on to its left side, lifted
/// off the ground; `roll_deg` about the ground axis through it.
fn lying_instance(roll_deg: f64) -> Mat4 {
    DMat4::from_scale_rotation_translation(
        DVec3::splat(1.0),
        DQuat::from_rotation_z(roll_deg.to_radians()),
        DVec3::new(0.0, 0.3, 0.0),
    )
    .as_mat4()
}

/// The picture a body lay in, as the renderer keeps it: the prone stance pose under that
/// instance, with its fit.
fn lying_picture(sk: &Skeleton, rig: &CharacterRig, roll_deg: f64) -> Lying {
    let motion = Motion {
        upright: 0.0,
        reach_m: 1.5,
        grounded: true,
        ..Motion::default()
    };
    let drawn = sk.stance(&rig.stance, &motion);
    Lying {
        instance: lying_instance(roll_deg),
        fit: drawn.fit,
        pose: drawn.pose,
    }
}

#[test]
fn the_posture_of_a_lying_picture_is_read_from_where_its_belly_turns() {
    let plain: ModelData = model::parse(&body(), &|_: &str| None).expect("the mannequin reads");
    let sk = &rig_of(&plain).skeleton;
    // As the engine's own fall lays a body: on its side, the belly to the east or the west.
    assert_eq!(
        posture_of(&lying_picture(sk, rig_of(&plain), 90.0), sk),
        Some(Posture::Prone)
    );
    assert_eq!(
        posture_of(&lying_picture(sk, rig_of(&plain), -90.0), sk),
        Some(Posture::Prone)
    );
    assert_eq!(
        posture_of(&lying_picture(sk, rig_of(&plain), 0.0), sk),
        Some(Posture::Prone)
    );
    // On its back: the belly to the sky.
    assert_eq!(
        posture_of(&lying_picture(sk, rig_of(&plain), 180.0), sk),
        Some(Posture::Supine)
    );
    // Rolled well on to its back from its side, and well on to its front.
    assert_eq!(
        posture_of(&lying_picture(sk, rig_of(&plain), 135.0), sk),
        Some(Posture::Supine)
    );
    assert_eq!(
        posture_of(&lying_picture(sk, rig_of(&plain), 45.0), sk),
        Some(Posture::Prone)
    );
    // Lifted a little off the ground on either side of its side, as a lying body is: still
    // face down as far as a get-up is concerned.
    for roll in [80.0, 100.0, 110.0] {
        assert_eq!(
            posture_of(&lying_picture(sk, rig_of(&plain), roll), sk),
            Some(Posture::Prone),
            "{roll}"
        );
    }
    // A picture that is not finite says nothing.
    let mut broken = lying_picture(sk, rig_of(&plain), 90.0);
    broken.instance = Mat4::NAN;
    assert_eq!(posture_of(&broken, sk), None);
}

// ---- The clock ----------------------------------------------------------------------------------------

fn test_get_up() -> GetUp {
    let data = listed();
    rig_of(&data)
        .get_up
        .prone
        .clone()
        .expect("the prone get-up")
}

#[test]
fn the_get_up_runs_its_phases_on_the_pictures_clock() {
    let get_up = test_get_up();
    near(get_up.length_s, 2.4, 1e-6, "the test clip is 2.4 s");
    let since = 100.0;
    let at = |t: f64| phase(&get_up, since, since + t, None);
    // Before its start and at it: the picture the body lay in (the way in, at 0).
    same(
        at(-1.0),
        Phase::In {
            t_s: 0.0,
            share: 0.0,
        },
    );
    same(
        at(0.0),
        Phase::In {
            t_s: 0.0,
            share: 0.0,
        },
    );
    // The way in over GET_UP_BLEND_S: the clip's time, and the share eased as the engine's
    // own get-up is (halfway, a half).
    let half = 0.5 * GET_UP_BLEND_S;
    same(
        at(half),
        Phase::In {
            t_s: half,
            share: 0.5,
        },
    );
    same(at(0.9), Phase::Clip { t_s: 0.9 });
    same(at(2.0), Phase::Clip { t_s: 2.0 });
    // The way out over the last GET_UP_BLEND_S: the clip runs on (it is not frozen), and
    // the share goes to the stance.
    same(
        at(2.3),
        Phase::Out {
            t_s: 2.3,
            share: 0.5,
        },
    );
    same(at(2.5), Phase::Over);
    same(at(9.0), Phase::Over);
    // What each phase does.
    for t in [0.0, half, 0.9, 2.0] {
        assert!(at(t).holds(), "{t}: the clip holds the body");
        assert!(at(t).shown());
        assert_eq!(
            at(t).bears_weight(&get_up),
            t >= get_up.weight_bearing_s,
            "{t}"
        );
    }
    // The way out: on it what the character does shows, and the body is on the road to
    // the stance.
    let t = 2.3;
    assert!(
        !at(t).holds(),
        "{t}: on the way out what the character does shows"
    );
    assert!(at(t).shown());
    assert!(
        at(t).bears_weight(&get_up),
        "{t}: the way out is the road to the stance"
    );
    let over = at(2.5);
    assert!(!over.holds() && !over.shown());
    assert!(over.bears_weight(&get_up), "over: the body is on its feet");
    assert_eq!(over.t_s(), None);

    // A short clip: the blends are at most half of it, and the way out is still there.
    let short = GetUp {
        length_s: 0.3,
        ..test_get_up()
    };
    let at = |t: f64| phase(&short, since, since + t, None);
    same(
        at(0.075),
        Phase::In {
            t_s: 0.075,
            share: 0.5,
        },
    );
    same(
        at(0.16),
        Phase::Out {
            t_s: 0.16,
            share: smooth(0.01 / 0.15),
        },
    );
    same(at(0.35), Phase::Over);

    // A clock or a clip that is not a number is over.
    let nan = GetUp {
        length_s: f64::NAN,
        ..test_get_up()
    };
    assert_eq!(phase(&nan, since, since + 1.0, None), Phase::Over);
    let zero = GetUp {
        length_s: 0.0,
        ..test_get_up()
    };
    assert_eq!(phase(&zero, since, since + 1.0, None), Phase::Over);
    assert_eq!(phase(&get_up, f64::NAN, 1.0, None), Phase::Over);
    assert_eq!(phase(&get_up, since, f64::INFINITY, None), Phase::Over);
}

#[test]
fn an_action_cuts_the_clip_from_its_moment_and_not_before() {
    let get_up = test_get_up();
    let since = 50.0;
    let fresh = Rising::default();
    // Nothing cuts it while the character does nothing.
    assert_eq!(
        cut_at(&get_up, since, since + 1.5, fresh, false, false),
        None
    );
    // Before the moment, what the character does waits.
    assert_eq!(
        cut_at(&get_up, since, since + 0.5, fresh, true, false),
        None
    );
    // From the moment, at the first picture the action is seen on.
    assert_eq!(
        cut_at(&get_up, since, since + 0.95, fresh, true, false),
        Some(since + 0.95)
    );
    // The first picture of the rise, with the action under way: the moment itself.
    assert_eq!(
        cut_at(&get_up, since, since + 1.3, fresh, true, true),
        Some(since + 0.9)
    );
    // A cut once made stands, whatever comes after.
    let cut = Rising {
        cut_at_s: Some(since + 0.95),
    };
    assert_eq!(
        cut_at(&get_up, since, since + 2.0, cut, false, false),
        Some(since + 0.95)
    );
    // Without a moment said, never.
    let never = GetUp {
        interruptible_s: get_up.length_s,
        ..get_up.clone()
    };
    assert_eq!(cut_at(&never, since, since + 2.0, fresh, true, false), None);
    // A clock that is not a number cuts nothing.
    assert_eq!(cut_at(&get_up, f64::NAN, 1.0, fresh, true, false), None);

    // The phases under a cut made at 0.95 s: the clip stands where it was cut, and the way
    // out takes GET_UP_BLEND_S from there to the stance.
    let cut = Some(since + 0.95);
    let at = |t: f64| phase(&get_up, since, since + t, cut);
    same(at(0.5), Phase::Clip { t_s: 0.5 });
    same(
        at(0.95),
        Phase::Out {
            t_s: 0.95,
            share: 0.0,
        },
    );
    same(
        at(1.05),
        Phase::Out {
            t_s: 0.95,
            share: 0.5,
        },
    );
    same(at(1.16), Phase::Over);
    same(at(2.0), Phase::Over);
    // A cut beyond the clip's own way out is no cut: the clip ends as it would.
    let late = Some(since + 2.3);
    same(
        phase(&get_up, since, since + 2.3, late),
        Phase::Out {
            t_s: 2.3,
            share: 0.5,
        },
    );
}

// ---- The pose -----------------------------------------------------------------------------------------

fn stance(sk: &Skeleton, rig: &CharacterRig) -> StancePose {
    sk.stance(&rig.stance, &Motion::default())
}

/// The clip's pose at `t_s`, as the rig samples it: the oracle for the clip's phases.
fn clip_pose(sk: &Skeleton, get_up: &GetUp, t_s: f64) -> Pose {
    Pose::from_clip(&sk.rig, &get_up.clip, t_s)
}

#[test]
fn the_pose_is_the_clip_s_at_its_times_counted_and_the_picture_it_lay_in_at_its_start() {
    let data = listed();
    let sk = &rig_of(&data).skeleton;
    let get_up = rig_of(&data).get_up.prone.as_ref().unwrap();
    let from = lying_picture(sk, rig_of(&data), 90.0);
    let stance = stance(sk, rig_of(&data));
    let motion = Motion::default();
    let show = |p: Phase| {
        sk.gets_up(&from, Mat4::IDENTITY, &stance, get_up, p, &motion)
            .expect("a finite pose is drawn")
    };

    // At 0 it is the picture the body lay in: its locals, as the standing instance draws them.
    let start = show(Phase::In {
        t_s: 0.0,
        share: 0.0,
    });
    let lying = StancePose {
        pose: from.pose.clone(),
        fit: Mat4::IDENTITY * from.instance * from.fit,
        report: Default::default(),
    };
    assert_eq!(
        bits(&start.palette(sk)),
        bits(&lying.palette(sk)),
        "the way in starts in the lying picture, to the bit"
    );

    // The clip's phases are the clip's sampled pose, to the bit, in the model's frame at
    // the standing instance, the model at its own height and nothing shifted.
    for t_s in [0.45, 1.0, 1.6] {
        let drawn = show(Phase::Clip { t_s });
        let oracle = clip_pose(sk, get_up, t_s);
        assert_eq!(
            drawn.pose, oracle,
            "{t_s}: the clip's pose at its time, to the bit"
        );
        assert_eq!(
            drawn.fit,
            Mat4::IDENTITY,
            "{t_s}: the model's frame, nothing shifted"
        );
        assert_eq!(
            drawn.report,
            Default::default(),
            "{t_s}: the report says nothing"
        );
    }
    // The way in, halfway: between the lying picture and the clip's pose at the same time,
    // as the engine's own get-up blends (`Skeleton::rises`).
    let half = show(Phase::In {
        t_s: 0.1,
        share: 0.5,
    });
    let mut oracle = StancePose {
        pose: clip_pose(sk, get_up, 0.1),
        fit: Mat4::IDENTITY,
        report: Default::default(),
    };
    assert!(sk.rises(&from, Mat4::IDENTITY, &mut oracle, 0.5));
    assert_eq!(
        bits(&half.palette(sk)),
        bits(&oracle.palette(sk)),
        "the way in blends"
    );

    // Counted, where the clip's own key poses put the body (model frame, Y up, facing -Z;
    // the numbers are the generator's, `tools/characters/get_up_clip.py`): all fours at
    // 0.45 s, the hands on the ground and the pelvis low and back; up on both knees at 1.0 s,
    // the head high and the hands off the ground; rising over the feet at 1.6 s.
    let all_fours = show(Phase::Clip { t_s: 0.45 });
    near_at(
        joint_at(sk, &all_fours, "pelvis"),
        [0.0, 0.30, -0.84],
        0.02,
        "all fours: the pelvis",
    );
    near_at(
        joint_at(sk, &all_fours, "hand_l"),
        [-0.25, 0.06, -1.22],
        0.03,
        "all fours: the left hand on the ground",
    );
    near_at(
        joint_at(sk, &all_fours, "hand_r"),
        [0.25, 0.06, -1.22],
        0.03,
        "all fours: the right hand on the ground",
    );
    near_at(
        joint_at(sk, &all_fours, "ball_l"),
        [-0.12, 0.01, 0.14],
        0.03,
        "all fours: the toes on the ground",
    );
    let knees = show(Phase::Clip { t_s: 1.0 });
    near_at(
        joint_at(sk, &knees, "pelvis"),
        [0.02, 0.42, -0.42],
        0.02,
        "on the knees: the pelvis",
    );
    near_at(
        joint_at(sk, &knees, "head"),
        [0.02, 1.07, -0.65],
        0.04,
        "on the knees: the head",
    );
    assert!(
        joint_at(sk, &knees, "calf_l").y < 0.15 && joint_at(sk, &knees, "calf_r").y < 0.15,
        "on the knees: the knees on the ground ({:?}, {:?})",
        joint_at(sk, &knees, "calf_l"),
        joint_at(sk, &knees, "calf_r")
    );
    assert!(
        joint_at(sk, &knees, "hand_l").y > 0.4 && joint_at(sk, &knees, "hand_r").y > 0.4,
        "on the knees: the hands are off the ground"
    );
    let rising = show(Phase::Clip { t_s: 1.6 });
    near_at(
        joint_at(sk, &rising, "pelvis"),
        [0.01, 0.76, -0.20],
        0.02,
        "rising: the pelvis",
    );
    near_at(
        joint_at(sk, &rising, "foot_l"),
        [-0.15, 0.085, -0.02],
        0.03,
        "rising: the left foot flat under the body",
    );
    // The head takes the look: turned 30 degrees to the left, the head's joint turns about
    // the model's up, and nothing else moves.
    let looking = Motion {
        head_yaw_deg: 30.0,
        ..Motion::default()
    };
    let turned = sk
        .gets_up(
            &from,
            Mat4::IDENTITY,
            &stance,
            get_up,
            Phase::Clip { t_s: 1.0 },
            &looking,
        )
        .unwrap();
    let straight = show(Phase::Clip { t_s: 1.0 });
    let sk_head = sk.joint("head").unwrap();
    let before = straight.pose.globals(&sk.rig)[sk.joints[sk_head].node];
    let after = turned.pose.globals(&sk.rig)[sk.joints[sk_head].node];
    let (_, to_quat, _) = (after * before.inverse()).to_scale_rotation_translation();
    let (axis, angle) = to_quat.to_axis_angle();
    near(
        f64::from(axis.dot(Vec3::Y).abs()),
        1.0,
        1e-3,
        "the head turns about the model's up",
    );
    near(
        f64::from(angle.to_degrees()),
        30.0,
        0.05,
        "by the look's angle",
    );
    assert_eq!(
        turned.fit, straight.fit,
        "the look moves nothing else of the frame"
    );

    // Over: nothing is drawn of it.
    assert_eq!(
        sk.gets_up(&from, Mat4::IDENTITY, &stance, get_up, Phase::Over, &motion),
        None
    );

    // A lying picture that is not finite changes nothing.
    let mut broken = lying_picture(sk, rig_of(&data), 90.0);
    broken.fit = Mat4::NAN;
    assert_eq!(
        sk.gets_up(
            &broken,
            Mat4::IDENTITY,
            &stance,
            get_up,
            Phase::In {
                t_s: 0.0,
                share: 0.0
            },
            &motion
        ),
        None,
        "the way in from a picture that is not a number draws nothing of the clip"
    );
}

#[test]
fn the_way_out_blends_from_where_the_clip_stands_to_the_stance() {
    let data = listed();
    let sk = &rig_of(&data).skeleton;
    let get_up = rig_of(&data).get_up.prone.as_ref().unwrap();
    let from = lying_picture(sk, rig_of(&data), 90.0);
    let stance = stance(sk, rig_of(&data));
    let motion = Motion::default();
    // The clip cut at 1.0 s: at the cut it is the clip's pose; halfway it is what the
    // engine's own blend gives from the clip's pose (as a picture the body lay in, drawn at
    // the standing instance) to the stance; and then it is over.
    let frozen = StancePose {
        pose: clip_pose(sk, get_up, 1.0),
        fit: Mat4::IDENTITY,
        report: Default::default(),
    };
    let held = Lying {
        instance: Mat4::IDENTITY,
        fit: frozen.fit,
        pose: frozen.pose.clone(),
    };
    let at_cut = sk
        .gets_up(
            &from,
            Mat4::IDENTITY,
            &stance,
            get_up,
            Phase::Out {
                t_s: 1.0,
                share: 0.0,
            },
            &motion,
        )
        .unwrap();
    assert_eq!(
        bits(&at_cut.palette(sk)),
        bits(&frozen.palette(sk)),
        "at the cut, the clip's pose, to the bit"
    );
    let halfway = sk
        .gets_up(
            &from,
            Mat4::IDENTITY,
            &stance,
            get_up,
            Phase::Out {
                t_s: 1.0,
                share: 0.5,
            },
            &motion,
        )
        .unwrap();
    let mut oracle = stance.clone();
    assert!(sk.rises(&held, Mat4::IDENTITY, &mut oracle, 0.5));
    assert_eq!(
        bits(&halfway.palette(sk)),
        bits(&oracle.palette(sk)),
        "the way out blends as the engine's own does"
    );
    assert_eq!(
        halfway.report, stance.report,
        "the report stays the stance's"
    );
    let pelvis = joint_at(sk, &halfway, "pelvis");
    assert!(
        pelvis.y > 0.45 && pelvis.y < 0.95,
        "halfway out of a kneel the pelvis is between the knee and standing: {pelvis:?}"
    );
    // The clip's own end: the way out runs the clip on to its last key, where it stands.
    let end = sk
        .gets_up(
            &from,
            Mat4::IDENTITY,
            &stance,
            get_up,
            Phase::Out {
                t_s: 2.3,
                share: 0.5,
            },
            &motion,
        )
        .unwrap();
    let standing = StancePose {
        pose: clip_pose(sk, get_up, 2.3),
        fit: Mat4::IDENTITY,
        report: Default::default(),
    };
    let stood = Lying {
        instance: Mat4::IDENTITY,
        fit: standing.fit,
        pose: standing.pose,
    };
    let mut oracle = stance.clone();
    assert!(sk.rises(&stood, Mat4::IDENTITY, &mut oracle, 0.5));
    assert_eq!(bits(&end.palette(sk)), bits(&oracle.palette(sk)));
    // A stance that is not finite draws nothing of the way out.
    let mut broken = stance.clone();
    broken.fit = Mat4::NAN;
    assert_eq!(
        sk.gets_up(
            &from,
            Mat4::IDENTITY,
            &broken,
            get_up,
            Phase::Out {
                t_s: 1.0,
                share: 0.5
            },
            &motion
        ),
        None
    );
}

#[test]
fn without_a_clip_a_rig_gets_up_as_it_always_did() {
    let plain: ModelData = model::parse(&body(), &|_: &str| None).expect("the mannequin reads");
    let rig = rig_of(&plain);
    assert!(rig.get_up.is_empty());
    // Nothing to play: the engine's own get-up is what is left, over GET_UP_S.
    near(GET_UP_S, 1.5, 1e-9, "the engine's own get-up is 1.5 s");
    near(GET_UP_BLEND_S, 0.2, 1e-9, "a clip's blends are shorter");
}

// ---- Drawn --------------------------------------------------------------------------------------------

/// A still from `camera` at `time_s`: written under `GAMECRAFT_OUT_DIR/get-up/` when a
/// folder is named and `name` is some.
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
        let dir = std::path::PathBuf::from(dir).join("get-up");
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

/// The whole row, from ahead of it: three bodies side by side, lying towards the camera
/// when they are down.
fn row() -> Camera {
    Camera {
        position: [1.6, 1.9, -4.8],
        target: [1.6, 0.45, -0.5],
        fov_y_deg: 50.0,
    }
}

/// What is said of the models at load and in every picture: the clip list's one sentence.
fn said() -> Vec<String> {
    vec![format!(
        "Model `{BODY}`: clip `get_up`: {CLIP} is a clip file: it is played as it is"
    )]
}

fn set_health(world: &mut World, id: EntityId, current: f64) {
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Health(Health {
            max: 100.0,
            current,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        }));
}

fn down_body(life: Life) -> BodyMotion {
    BodyMotion {
        upright: 0.0,
        reach_m: 1.5,
        life,
        ..BodyMotion::default()
    }
}

fn revived(since: f64) -> BodyMotion {
    BodyMotion {
        life: Life::GettingUp { since_s: since },
        ..BodyMotion::default()
    }
}

/// Where the joint `name` of the body `id` is in the last picture, in the model's axes after
/// the fit.
fn joint_in_picture(r: &WorldRenderer, id: EntityId, sk: &Skeleton, name: &str) -> Vec3 {
    let palette = r.character_palette(id).expect("the body is posed");
    let rest = sk.rig.rest_space();
    let joint = sk.joint(name).expect("the mannequin has the joint");
    let bind = rest[sk.joints[joint].node].transform_point3(Vec3::ZERO);
    palette[joint].transform_point3(bind)
}

fn palette_bits(r: &WorldRenderer, id: EntityId) -> Vec<[u32; 16]> {
    bits(r.character_palette(id).expect("the body is posed"))
}

#[test]
fn a_body_gets_up_with_the_clip_of_its_pack_and_one_without_a_clip_as_before() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    let sk = data
        .rig
        .as_ref()
        .expect("the mannequin is a rig")
        .skeleton
        .clone();
    // Two files of the mannequin: one with the test clip beside it (`get_up`, interruptible
    // from 0.9 s, bearing weight from 1.0 s), and one without.
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset(
        &format!("{BODY}{}", gamecraft_project::retarget::LIST_SUFFIX),
        list(json!([0.9, 1.0]), json!([])),
    );
    r.provide_asset(&format!("characters/{CLIP}"), fixture());
    r.provide_asset(PLAIN, bytes);

    // Three bodies side by side: A gets up with the clip, B without one, C with the clip and
    // walking from before its moment.
    let (mut world, hf) = flat();
    let a = add(&mut world, "With clip", BODY, true, [0.0, 0.0, 0.0]);
    let b = add(&mut world, "Without clip", PLAIN, true, [1.6, 0.0, 0.0]);
    let c = add(&mut world, "Cut short", BODY, true, [3.2, 0.0, 0.0]);
    for id in [a, b, c] {
        set_health(&mut world, id, 0.0);
    }
    // Said of the clip list: the test clip is a clip file, played as it is.
    assert_eq!(
        r.sync(&world, Some(&hf)),
        said(),
        "nothing else is said of the models"
    );
    let camera = row();
    r.set_bodies(
        [
            (a, down_body(Life::DownAlive)),
            (b, down_body(Life::DownAlive)),
            (c, down_body(Life::DownAlive)),
        ]
        .into_iter()
        .collect(),
    );
    let lying = still(&mut r, camera, 1.0, Some("get-up-0-lying.png"));
    assert_eq!(
        lying.problems,
        said(),
        "nothing else is said of the models in the picture"
    );
    let lying_pelvis = joint_in_picture(&r, b, &sk, "pelvis");
    assert!(
        lying_pelvis.y < 0.5,
        "down, the pelvis is on the ground: {lying_pelvis:?}"
    );

    // Revived the tick after that picture.
    let since = 1.0 + DT;
    for id in [a, b, c] {
        set_health(&mut world, id, 30.0);
    }
    r.sync(&world, Some(&hf));
    let walking = BodyMotion {
        velocity: [0.0, 0.0, -1.2],
        ..revived(since)
    };
    r.set_bodies(
        [(a, revived(since)), (b, revived(since)), (c, walking)]
            .into_iter()
            .collect(),
    );

    // The start: A is in the picture it lay in.
    let start = still(&mut r, camera, since, Some("get-up-1-start.png"));
    assert_eq!(
        start.problems,
        said(),
        "nothing else is said of the models in the picture"
    );
    let start_pelvis = joint_in_picture(&r, a, &sk, "pelvis");
    assert!(
        start_pelvis.y < 0.5,
        "at its start the clip's body is still in the picture it lay in: {start_pelvis:?}"
    );

    // All fours, 0.45 s in: the clip's own key pose, counted; the walking body shows the
    // same pose to the bit (the clip holds it).
    let _ = still(&mut r, camera, since + 0.45, Some("get-up-2-hands.png"));
    let hands_pelvis = joint_in_picture(&r, a, &sk, "pelvis");
    near_at(
        hands_pelvis,
        [0.0, 0.30, -0.84],
        0.02,
        "all fours: the pelvis",
    );
    assert!(
        joint_in_picture(&r, a, &sk, "hand_l").y < 0.1
            && joint_in_picture(&r, a, &sk, "hand_r").y < 0.1,
        "all fours: both hands on the ground"
    );
    assert_eq!(
        palette_bits(&r, a),
        palette_bits(&r, c),
        "before its moment the clip holds the body: walking does not show"
    );

    // The fallback halfway, 0.75 s in: between where it lay and where it stands.
    let halfway = still(
        &mut r,
        camera,
        since + 0.5 * GET_UP_S,
        Some("get-up-3-fallback-halfway.png"),
    );
    assert_eq!(
        halfway.problems,
        said(),
        "nothing else is said of the models in the picture"
    );
    let half_pelvis = joint_in_picture(&r, b, &sk, "pelvis");
    println!("the pelvis lies at {lying_pelvis:?}, the fallback has it halfway at {half_pelvis:?}");
    assert!(
        half_pelvis.y > lying_pelvis.y + 0.15 && half_pelvis.z > lying_pelvis.z + 0.1,
        "the fallback is on its way up and ahead from where it lay: {half_pelvis:?} from \
         {lying_pelvis:?}"
    );

    // Up on the knees, 1.0 s in: the clip's key pose; the walking body was cut at this
    // picture, where the clip stands.
    let _ = still(&mut r, camera, since + 1.0, Some("get-up-4-knees.png"));
    let knees_pelvis = joint_in_picture(&r, a, &sk, "pelvis");
    near_at(
        knees_pelvis,
        [0.02, 0.42, -0.42],
        0.02,
        "on the knees: the pelvis",
    );
    assert!(
        joint_in_picture(&r, a, &sk, "head").y > 1.0,
        "on the knees: the head is high"
    );
    let c_knees = joint_in_picture(&r, c, &sk, "pelvis");
    assert!(
        (c_knees - knees_pelvis).length() < 1e-4,
        "at the cut the clip stands where it was: {c_knees:?} against {knees_pelvis:?}"
    );

    // 0.1 s after the cut: the walking body is halfway out of the kneel, well above the clip's.
    let cut = still(&mut r, camera, since + 1.1, Some("get-up-5-cut.png"));
    assert_eq!(
        cut.problems,
        said(),
        "nothing else is said of the models in the picture"
    );
    let a_knees = joint_in_picture(&r, a, &sk, "pelvis");
    let c_out = joint_in_picture(&r, c, &sk, "pelvis");
    assert!(
        c_out.y > a_knees.y + 0.1 && c_out.y < 0.95,
        "cut: the body is on its way to standing, above the clip's kneel: {c_out:?} against {a_knees:?}"
    );
    assert!(
        palette_bits(&r, a) != palette_bits(&r, c),
        "cut: another pose than the clip's"
    );

    // Rising over the feet, 1.6 s in; the walking body stands and walks.
    let _ = still(&mut r, camera, since + 1.6, Some("get-up-6-rise.png"));
    near_at(
        joint_in_picture(&r, a, &sk, "pelvis"),
        [0.01, 0.76, -0.20],
        0.02,
        "rising: the pelvis",
    );
    assert!(
        joint_in_picture(&r, c, &sk, "pelvis").y > 0.85,
        "cut: it walks on its feet"
    );

    // The end (the clip is 2.4 s): all three stand, A and B to the bit in the same idle
    // pose of one clock.
    let end = still(&mut r, camera, since + 2.6, Some("get-up-7-stand.png"));
    assert_eq!(
        end.problems,
        said(),
        "nothing else is said of the models in the picture"
    );
    for (id, who) in [(a, "the clip's body"), (b, "the fallback's")] {
        let pelvis = joint_in_picture(&r, id, &sk, "pelvis");
        assert!(
            pelvis.y > 0.9 && pelvis.z.abs() < 0.08,
            "{who} stands: {pelvis:?}"
        );
    }
    // The third walks: its walk's bob has the pelvis a little lower than standing tall.
    let walking_pelvis = joint_in_picture(&r, c, &sk, "pelvis");
    assert!(
        walking_pelvis.y > 0.85 && walking_pelvis.z.abs() < 0.08,
        "the cut's walks on its feet: {walking_pelvis:?}"
    );
    assert_eq!(
        palette_bits(&r, a),
        palette_bits(&r, b),
        "over, the clip's body is the stance the fallback's is, to the bit"
    );
    assert!(
        differing(&end, &lying) > 1000,
        "the row is another picture than the lying one"
    );
}
