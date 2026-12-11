//! Skinned meshes read (`docs/design/characters.md`, *Drawing*; `gamecraft_project::skin`):
//! a model whose glTF mesh has a skin keeps the positions of the file and carries its joints
//! and weights, a skin is read with its joints, their names and its inverse bind matrices, a
//! skin of more joints than a palette holds is refused and said, and the mannequin is a rig on
//! the canonical skeleton with its four stance clips and its locomotion clips. The numbers
//! that prove it are CPU numbers (the parse): no renderer is made here, so this is one of the
//! CPU test files of `xtask/src/gpu_tests.rs`. The models are built in the test, except the
//! mannequin (`examples/characters/mannequin.glb`, `tools/characters/mannequin.py`). A clip
//! list beside the mannequin gives retargeted motion capture (`docs/design/mocap.md`): in
//! front of the file's own clips, a clip of their name in their place, and what does not
//! build a sentence. How what is read is drawn is `tests/skinned_poses.rs`,
//! `tests/skinned_gear.rs`, `tests/skinned_clips.rs` and `tests/mocap.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::skinned::*;

#[path = "../../gamecraft-project/tests/common/walk.rs"]
#[allow(dead_code)]
mod walk;

use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::locomotion::{Band, Mode, State};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::Pose;
use gamecraft_render::rig::BodyMotion;
use glam::Mat4;
use serde_json::{Value, json};

/// A primitive of a node with a skin keeps the positions and the normals of the file (the
/// transform of its node is not applied), carries its joints and weights, is a list of its own
/// per skin, and moves with no animated node. The skin is read with its joints, their names and
/// their inverse bind matrices; the usual export binds in the rest pose.
#[test]
fn a_skinned_primitive_keeps_its_positions_and_carries_its_skin() {
    let data = parse(&skinned_plank());
    assert_eq!(data.skins.len(), 1, "one skin");
    let skin = &data.skins[0];
    assert_eq!(skin.name.as_deref(), Some("PlankSkin"));
    assert_eq!(skin.joints, vec![JOINT_A, JOINT_B]);
    assert_eq!(skin.names, ["joint_a", "joint_b"]);
    assert!(skin.bind_is_rest, "the bind pose is the rest pose");
    let ibm: Vec<f64> = skin.inverse_bind[1]
        .to_cols_array()
        .iter()
        .map(|&x| x as f64)
        .collect();
    assert!(
        ibm.iter()
            .zip(moved(0.0, -1.0, 0.0))
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "{ibm:?}"
    );
    assert_eq!(data.prims.len(), 1, "one prim: {:?}", data.prims);
    let prim = &data.prims[0];
    assert_eq!(prim.skin, Some(0));
    assert_eq!(prim.mover, None, "never an animated node's");
    assert_eq!(prim.positions.len(), 8);
    for (p, c) in prim.positions.iter().zip(CORNERS) {
        assert_eq!(*p, c, "where the file has it");
    }
    assert_eq!(prim.normals.len(), 8, "made when the file has none");
    assert_eq!(prim.joints[0], [0, 0, 0, 0]);
    assert!((prim.weights[0][0] - 1.0).abs() < 1e-6);
    assert_eq!(prim.joints[1], [1, 0, 0, 0], "heaviest first");
    assert!((prim.weights[1][0] - 0.75).abs() < 1e-6);
    assert!((prim.weights[1][1] - 0.25).abs() < 1e-6);
    assert_eq!(prim.indices.len(), 36);
    assert_eq!(data.triangles(), 12);
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    // The size is measured in the bind pose, where the file has the vertices: the box's
    // diagonal, 2 m by 0.2 m by 0.1 m.
    assert!(
        (data.lods.size_m - 2.0125).abs() < 0.01,
        "{}",
        data.lods.size_m
    );
}

/// The transform of a skinned mesh's node is not applied (the glTF skinning rule): a plank
/// whose node is moved and turned reads where the file has it, where its rigid twin reads
/// moved and turned.
#[test]
fn the_transform_of_a_skinned_node_is_not_applied() {
    let turned = plank(
        json!({"name": "Plank", "mesh": 0, "skin": 0, "translation": [5.0, 0.0, 0.0]}),
        &[identity(), moved(0.0, -1.0, 0.0)],
    );
    let data = parse(&turned);
    assert_eq!(data.prims[0].skin, Some(0));
    assert_eq!(
        data.prims[0].positions[1],
        [2.0, 0.0, 0.0],
        "not moved by its node"
    );
    let rigid = parse(&rigid_twin(&turned));
    assert!(rigid.skins.is_empty());
    assert_eq!(rigid.prims[0].skin, None);
    assert_eq!(
        rigid.prims[0].positions[1],
        [7.0, 0.0, 0.0],
        "moved by its node"
    );
}

/// A rigid model is as before: no skin, no joints, its primitive's `skin` is `None`.
#[test]
fn a_model_without_skins_reads_as_before() {
    let data = parse(&rigid_plank());
    assert!(data.skins.is_empty());
    assert_eq!(data.prims.len(), 1);
    assert_eq!(data.prims[0].skin, None);
    assert!(data.prims[0].joints.is_empty());
    assert!(data.prims[0].weights.is_empty());
    assert_eq!(data.prims[0].positions[1], [2.0, 0.0, 0.0]);
}

/// A skin of more joints than a palette holds is refused by the reader: its primitives are
/// rigid ones, as before, and the sentence is in the warnings; nothing of it reaches the GPU.
#[test]
fn a_refused_skin_is_drawn_rigid_and_said() {
    let mut bytes = skinned_plank();
    let (text, bin) = split_glb(&bytes).unwrap();
    let bin = bin.unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    // 257 joints: nodes `joint_k` under the armature, all but the first two without a mesh.
    let mut joints = vec![JOINT_A, JOINT_B];
    let mut children = doc["nodes"][ARMATURE]["children"]
        .as_array()
        .unwrap()
        .clone();
    {
        let nodes = doc["nodes"].as_array_mut().unwrap();
        for k in 0..257 {
            let at = nodes.len();
            nodes.push(json!({"name": format!("joint_{k}")}));
            children.push(json!(at));
            joints.push(at);
        }
    }
    doc["nodes"][ARMATURE]["children"] = json!(children);
    doc["skins"][0]["joints"] = json!(joints);
    let ibm = vec![identity(); joints.len()];
    // The inverse bind matrices accessor again, with a matrix per joint.
    let mut bigger = bin.to_vec();
    bigger.extend_from_slice(&matrices(&ibm));
    let view = doc["bufferViews"].as_array().unwrap().len();
    doc["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": bin.len(), "byteLength": ibm.len() * 64
    }));
    let accessor = doc["accessors"].as_array().unwrap().len();
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "bufferView": view,
        "componentType": F32,
        "count": ibm.len(),
        "type": "MAT4",
    }));
    doc["skins"][0]["inverseBindMatrices"] = json!(accessor);
    bytes = pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bigger)).unwrap();
    let data = parse(&bytes);
    assert!(data.skins.is_empty(), "refused: {:?}", data.skins);
    assert_eq!(data.prims.len(), 1);
    assert_eq!(data.prims[0].skin, None, "rigid");
    assert!(data.prims[0].joints.is_empty());
    assert_eq!(data.prims[0].positions[1], [2.0, 0.0, 0.0]);
    let said: Vec<&String> = data
        .warnings
        .iter()
        .filter(|w| w.contains("refused") && w.contains("256"))
        .collect();
    assert_eq!(said.len(), 1, "{:?}", data.warnings);
}

/// Two skins make two lists under one material: each is drawn with its own palette.
#[test]
fn two_skins_are_two_prims_under_one_material() {
    let a = plank(
        json!({"name": "Plank", "mesh": 0, "skin": 0}),
        &[identity(), identity()],
    );
    let (text, bin) = split_glb(&a).unwrap();
    let bin = bin.unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    // A second skin over the same two joints, and a second node showing the same mesh with it,
    // moved a metre up (a rigid node would be: the skinning rule ignores it).
    let second = doc["nodes"].as_array().unwrap().len();
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "Plank2", "mesh": 0, "skin": 1, "translation": [0.0, 1.0, 0.0]
    }));
    let mut children = doc["nodes"][ARMATURE]["children"]
        .as_array()
        .unwrap()
        .clone();
    children.push(json!(second));
    doc["nodes"][ARMATURE]["children"] = json!(children);
    let mut skins = doc["skins"].as_array().unwrap().clone();
    skins[0]["name"] = json!("PlankSkin");
    let mut again = skins[0].clone();
    again["name"] = json!("PlankSkin2");
    skins.push(again);
    doc["skins"] = json!(skins);
    let data = parse(&pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(bin)).unwrap());
    assert_eq!(data.skins.len(), 2);
    assert_eq!(data.skins[1].name.as_deref(), Some("PlankSkin2"));
    let mut skins: Vec<Option<usize>> = data.prims.iter().map(|p| p.skin).collect();
    skins.sort();
    assert_eq!(skins, [Some(0), Some(1)], "two lists under one material");
    assert_eq!(data.prims[0].positions, data.prims[1].positions);
}

/// The mannequin is read skinned: one skin of the 74 canonical joints with their names, every
/// vertex bound to four joints of it, the bind pose the rest pose, and one list for the sixteen
/// body regions (they share one material and one skin).
#[test]
fn the_mannequin_is_read_skinned() {
    let data = parse(&body());
    assert_eq!(data.skins.len(), 1);
    let skin = &data.skins[0];
    assert_eq!(skin.joints.len(), 74);
    assert_eq!(skin.names.len(), 74);
    assert_eq!(skin.names.first().map(String::as_str), Some("root"));
    assert_eq!(skin.names.get(73).map(String::as_str), Some("ball_r"));
    assert!(skin.names.iter().any(|n| n == "pelvis"));
    assert!(skin.bind_is_rest);
    assert!(skin.inverse_bind.iter().all(|m| m.is_finite()));
    assert_eq!(
        data.prims.len(),
        1,
        "the regions share one material and one skin"
    );
    let prim = &data.prims[0];
    assert_eq!(prim.skin, Some(0));
    assert_eq!(prim.joints.len(), prim.positions.len());
    assert_eq!(prim.weights.len(), prim.positions.len());
    assert!(prim.joints.iter().flatten().all(|&j| usize::from(j) < 74));
    let min_y = prim
        .positions
        .iter()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min);
    let max_y = prim
        .positions
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(min_y.abs() < 1e-3, "the soles on the ground: {min_y}");
    assert!((max_y - 1.80).abs() < 0.01, "1.80 m tall: {max_y}");
    println!(
        "mannequin: {} joints, {} vertices, {} triangles, {} prims",
        skin.joints.len(),
        prim.positions.len(),
        prim.indices.len() / 3,
        data.prims.len()
    );
}

/// The mannequin is a character's rig: the stance roles are found by the canonical names, the
/// head's centre and radius come from the rest pose and the box, the four stance clips are
/// there, and the palette of the bind pose (the rest pose under identity) is the identity.
#[test]
fn the_mannequin_is_posed_on_the_canonical_skeleton() {
    let data = parse(&body());
    assert_eq!(data.warnings, prone_fallbacks(""), "{:?}", data.warnings);
    let rig = data.rig.as_ref().expect("the body has a rig");
    let skeleton = &rig.skeleton;
    assert_eq!(skeleton.len(), 74, "one palette slot a joint");
    for (role, name) in [
        (skeleton.roles.hips, "pelvis"),
        (skeleton.roles.chest, "neck_01"),
        (skeleton.roles.head, "head"),
        (skeleton.roles.eye, "eyes"),
    ] {
        assert_eq!(role, skeleton.joint(name), "the role of `{name}`");
    }
    assert_eq!(skeleton.roles.legs.len(), 2);
    assert_eq!(Some(skeleton.roles.legs[0].hip), skeleton.joint("thigh_l"));
    assert_eq!(Some(skeleton.roles.legs[1].foot), skeleton.joint("foot_r"));
    assert!((f64::from(skeleton.stand_height()) - 1.80).abs() < 0.01);
    assert!((0.09..0.14).contains(&skeleton.head_radius));
    assert_eq!(rig.stance.keys().len(), 4, "four stance clips");
    assert!(rig.stance.missing().is_empty());
    assert_eq!(data.warnings, prone_fallbacks(""), "{:?}", data.warnings);
    // The bind pose: the rest pose's globals against the inverse bind matrices.
    let bind = skeleton.palette(&skeleton.rig.rest_space());
    assert_eq!(bind.len(), 74);
    for (j, m) in bind.iter().enumerate() {
        let off = (*m - Mat4::IDENTITY).to_cols_array();
        assert!(
            off.iter().all(|d| d.abs() < 1e-5),
            "joint {j} (`{}`) is not the identity in the bind pose: {off:?}",
            skeleton.joints[j].name
        );
    }
    println!(
        "rig: {} joints, palette {} bytes, stand height {:.3} m",
        skeleton.len(),
        skeleton.palette_bytes(),
        skeleton.stand_height()
    );
}

/// The mannequin's locomotion clips are found by name with their declared speeds, and nothing
/// falls back in the bands they cover.
#[test]
fn the_mannequin_has_its_locomotion_clips() {
    let data = parse(&body());
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    for (band, mode, name) in [
        (Band::Stand, Mode::Idle, "idle"),
        (Band::Stand, Mode::Move, "walk"),
        (Band::Stand, Mode::Run, "run"),
        (Band::Crouch, Mode::Idle, "crouch_idle"),
        (Band::Crouch, Mode::Move, "crouch_walk"),
    ] {
        assert_eq!(
            set.plays(State::new(band, mode)),
            Some(name),
            "{}",
            State::new(band, mode).name()
        );
    }
    for (name, speed) in [("walk", 1.6), ("run", 5.0), ("crouch_walk", 0.96)] {
        let info = set.info(name).expect("declared");
        assert!(
            (info.speed_mps.unwrap_or(0.0) - speed).abs() < 1e-3,
            "{name}: {info:?}"
        );
        assert_eq!(info.looped, Some(true), "{name} loops");
    }
    assert_eq!(set.info("idle").and_then(|i| i.looped), Some(true));
    // The prone states fall back to the stance pose: said, and nothing else is.
    let said: Vec<&String> = set
        .sentences()
        .iter()
        .filter(|s| !s.contains("prone"))
        .collect();
    assert!(said.is_empty(), "{:?}", set.sentences());
    println!("locomotion sentences: {:?}", set.sentences());
}

// ------------------------------------------------------------------------ a clip list beside the model

/// A clip list beside the mannequin (`<model>.clips.json`), as `anim.import {to: true}`
/// writes one.
fn list_of(clips: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"gamecraft_clips": 1, "clips": clips})).unwrap()
}

/// The mannequin read with a clip list beside it and the files a host hands over: the BVH
/// walk of `walk.rs` when `handed` is true.
fn with_list(list: &[u8], handed: bool) -> ModelData {
    let bvh = walk::bvh().into_bytes();
    model::parse_with_clips(
        &body(),
        &|path: &str| (handed && path == "walk.bvh").then(|| bvh.clone()),
        &[],
        &[],
        None,
        Some(list),
        &|_: &str| None,
    )
    .expect("the model reads")
}

/// What was said of a clip list: the sentences of the load that speak of a clip.
fn clip_sentences(data: &ModelData) -> Vec<&String> {
    data.warnings
        .iter()
        .filter(|w| w.contains("clip"))
        .collect()
}

/// The clip `name` of what was read.
fn clip_of<'a>(data: &'a ModelData, name: &str) -> &'a gamecraft_render::keyframes::Clip {
    data.animation
        .as_ref()
        .expect("the file has its animation")
        .clips
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("the model has a clip `{name}`"))
}

/// The palette of a clip at a moment, on a body that walks at `speed`: what the renderer
/// draws (`in_posture`).
fn palette_of(data: &ModelData, name: &str, t_s: f64, speed_mps: f32) -> Vec<Mat4> {
    let rig = data.rig.as_ref().expect("the body has a rig");
    let forward = gamecraft_math::yaw_forward(0.0);
    let speed = f64::from(speed_mps);
    let motion = BodyMotion {
        velocity: [forward.x * speed, 0.0, forward.z * speed],
        ..BodyMotion::default()
    }
    .motion(&gamecraft_world::Character::default(), 0.0);
    rig.skeleton
        .in_posture(
            &Pose::from_clip(&rig.skeleton.rig, clip_of(data, name), t_s),
            &motion,
        )
        .palette(&rig.skeleton)
}

/// A clip list beside the model gives retargeted clips in front of the file's own: a new
/// name supplements them, keyed by the nodes of the skin, and the file's own clips play as
/// before. Nothing is said.
#[test]
fn a_clip_list_beside_the_model_gives_clips_in_front_of_the_file_s_own() {
    let data = with_list(
        &list_of(json!([{"name": "stride", "source": "walk.bvh"}])),
        true,
    );
    assert!(clip_sentences(&data).is_empty(), "{:?}", data.warnings);
    let clips = &data
        .animation
        .as_ref()
        .expect("the file has its animation")
        .clips;
    assert_eq!(
        clips.first().map(|c| c.name.as_str()),
        Some("stride"),
        "in front: {:?}",
        clips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>()
    );
    assert!(
        clips.iter().skip(1).any(|c| c.name == "walk"),
        "the file's own stand behind"
    );
    let stride = clip_of(&data, "stride");
    assert!(
        (f64::from(stride.duration) - 1.0).abs() < 1e-3,
        "{}",
        stride.duration
    );
    let skin = &data.skins[0];
    assert!(!stride.channels.is_empty());
    for channel in &stride.channels {
        assert!(
            channel.node < skin.joints.len(),
            "a channel keyed by a node of the skin: {:?}",
            channel.node
        );
        assert_eq!(channel.times.len(), walk::FRAMES, "a key a frame");
    }
    // The root's track is a translation, a joint's a rotation: as the file's own clips are.
    assert!(
        stride
            .channels
            .iter()
            .any(|c| c.path == gamecraft_render::keyframes::Path::Translation)
            && stride
                .channels
                .iter()
                .any(|c| c.path == gamecraft_render::keyframes::Path::Rotation)
    );
    // The locomotion plays the file's own `walk` at the speed the file declares.
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    assert_eq!(set.plays(State::new(Band::Stand, Mode::Move)), Some("walk"));
    assert!(
        (set.info("walk").and_then(|i| i.speed_mps).unwrap_or(0.0) - 1.6).abs() < 1e-3,
        "the file's own walk"
    );
    assert_eq!(rig.stance.keys().len(), 4, "four stance clips");
}

/// A clip of the list named like one of the file's own is played in its place: the body that
/// walks plays the retargeted walk, at the speed the motion had, and its pose is another than
/// the file's own at the same moment. The other clips are the file's.
#[test]
fn a_clip_of_the_list_named_like_one_of_the_file_s_is_played_in_its_place() {
    let data = with_list(
        &list_of(json!([{"name": "walk", "source": "walk.bvh"}])),
        true,
    );
    assert!(clip_sentences(&data).is_empty(), "{:?}", data.warnings);
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let info = set.info("walk").expect("declared");
    let speed = f64::from(info.speed_mps.expect("the clip has a speed"));
    assert!(
        (speed - walk::SPEED_MPS).abs() < 0.02,
        "{speed}, the file's own says 1.6"
    );
    assert_eq!(info.looped, Some(true), "the cycle closes");
    assert_eq!(
        set.clips()
            .iter()
            .filter(|c| c.name == "walk")
            .map(|c| c.duration)
            .collect::<Vec<_>>(),
        vec![1.0],
        "the retargeted cycle of 1 s is the walk, once"
    );
    for (name, speed) in [("run", 5.0), ("crouch_walk", 0.96)] {
        assert!(
            (set.info(name).and_then(|i| i.speed_mps).unwrap_or(0.0) - speed).abs() < 1e-3,
            "the file's own `{name}`"
        );
    }
    assert_eq!(rig.stance.keys().len(), 4, "four stance clips");
    // It is another walk than the file's: a quarter into the cycle the palettes are apart,
    // and the retargeted cycle closes (a cycle on, the pose is the first again).
    let own = parse(&body());
    let speed = speed as f32;
    let apart = palettes_apart(
        &palette_of(&own, "walk", 0.25, speed),
        &palette_of(&data, "walk", 0.25, speed),
    );
    println!("the file's own walk and the retargeted one, a quarter on: {apart:+.4}");
    assert!(apart > 0.05, "the palettes are the same: {apart}");
    let seam = palettes_apart(
        &palette_of(&data, "walk", 0.0, speed),
        &palette_of(&data, "walk", 1.0, speed),
    );
    println!("the retargeted walk, a cycle on: {seam:+.4}");
    assert!(seam < 0.02, "the cycle does not close: {seam}");
    // A stride swings: half a cycle on, the legs have changed places.
    let half = palettes_apart(
        &palette_of(&data, "walk", 0.0, speed),
        &palette_of(&data, "walk", 0.5, speed),
    );
    println!("the retargeted walk, half a cycle on: {half:+.4}");
    assert!(half > 0.08, "the walk does not swing: {half}");
}

/// What the list names and the host did not hand over does not build: a sentence says so, and
/// the file's own clip of that name plays. A list that is not one is a sentence too.
#[test]
fn a_clip_that_does_not_build_is_a_sentence_and_the_file_s_clip_plays() {
    let data = with_list(
        &list_of(json!([{"name": "walk", "source": "walk.bvh"}])),
        false,
    );
    let said = clip_sentences(&data);
    assert!(
        said.iter().any(|w| w.contains("`walk.bvh` was not handed")),
        "{:?}",
        data.warnings
    );
    assert!(
        said.iter().any(|w| w.contains("clip `walk`")),
        "it names the clip: {:?}",
        data.warnings
    );
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    assert_eq!(set.plays(State::new(Band::Stand, Mode::Move)), Some("walk"));
    assert!(
        (set.info("walk").and_then(|i| i.speed_mps).unwrap_or(0.0) - 1.6).abs() < 1e-3,
        "the file's own walk"
    );
    // A list that is not one.
    let data = with_list(b"{ not a list", true);
    assert!(
        clip_sentences(&data)
            .iter()
            .any(|w| w.contains("clip list")),
        "{:?}",
        data.warnings
    );
    let set = data
        .rig
        .as_ref()
        .expect("the body has a rig")
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    assert!(
        (set.info("walk").and_then(|i| i.speed_mps).unwrap_or(0.0) - 1.6).abs() < 1e-3,
        "the file's own walk"
    );
}

/// A recipe of a clip file renames the clip it takes (`decisions.md`, 2026-12-11): it plays
/// under the recipe's `name`, in front of the file's own as a retargeted clip is, so a recipe
/// named like one of them takes its place, and the name the file's own clip has is no clip of
/// the model.
#[test]
fn a_recipe_of_a_clip_file_renames_the_clip_and_takes_the_place_of_a_clip_of_that_name() {
    // A clip of a head turning, at a speed of its own (the file's walk says 1.6).
    let nod = json!({"gamecraft_clip": 1, "name": "nod", "speed_mps": 1.1, "times": [0, 0.5, 1.0],
        "tracks": [{"joint": "head", "rotation": [[0, 0, 0, 1], [0.087, 0, 0, 0.996], [0, 0, 0, 1]]},
                   {"joint": "pelvis", "translation": [[0, 0.9, 0], [0, 0.9, 0], [0, 0.9, 0]]}]});
    let nod = serde_json::to_vec(&nod).unwrap();
    let list = list_of(json!([
        {"name": "walk", "clip": "nod.clip.json"},
        {"name": "bow", "clip": "nod.clip.json"}
    ]));
    let data = model::parse_with_clips(
        &body(),
        &|path: &str| (path == "nod.clip.json").then(|| nod.clone()),
        &[],
        &[],
        None,
        Some(&list),
        &|_: &str| None,
    )
    .expect("the model reads");
    let said: Vec<&String> = data
        .warnings
        .iter()
        .filter(|w| {
            w.contains("left out")
                || w.contains("not built")
                || w.contains("not applied")
                || w.contains("ignored")
        })
        .collect();
    assert!(said.is_empty(), "{:?}", data.warnings);
    let clips = &data
        .animation
        .as_ref()
        .expect("the file has its animation")
        .clips;
    let names: Vec<&str> = clips.iter().map(|c| c.name.as_str()).collect();
    assert!(
        !names.contains(&"nod"),
        "the file's own name is no clip of the model: {names:?}"
    );
    assert!(
        names.contains(&"bow"),
        "the recipe's other name is: {names:?}"
    );
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    // The recipe named `walk` took the place of the file's own walk: the clip is the file's,
    // its head turning 10 degrees, its pelvis still and its speed 1.1 where the file's walk
    // says 1.6. The name it says of itself is said when the model is loaded.
    let walks: Vec<&gamecraft_render::keyframes::Clip> =
        set.clips().iter().filter(|c| c.name == "walk").collect();
    assert_eq!(walks.len(), 1, "the walk, once");
    assert_eq!(walks[0].duration, 1.0);
    assert_eq!(walks[0].channels.len(), 2, "a head and a pelvis");
    for channel in &walks[0].channels {
        assert_eq!(channel.times.len(), 3, "a key a key of the file");
    }
    let info = set.info("walk").expect("declared");
    assert_eq!(info.speed_mps, Some(1.1), "the file's clip, not the walk");
    let skin = &data.skins[0];
    let head = skin
        .names
        .iter()
        .position(|n| n == "head")
        .and_then(|at| skin.joints.get(at).copied())
        .expect("the skin has a head");
    assert!(
        walks[0]
            .channels
            .iter()
            .any(|c| c.node == head && c.path == gamecraft_render::keyframes::Path::Rotation),
        "the head turns: {:?}",
        walks[0].channels
    );
    // The recipe under its own name is a clip of the model, for a play by name, keys and all.
    let bow = clip_of(&data, "bow");
    assert_eq!(bow.channels.len(), 2);
    assert!(bow.channels.iter().all(|c| c.times.len() == 3));
    assert!(
        data.warnings.iter().any(|w| w
            == "clip `walk`: nod.clip.json is a clip file: it is \
played as it is, as `walk` (its own name is `nod`)"),
        "{:?}",
        data.warnings
    );
    // The other clips are the file's own.
    assert!(
        (set.info("run").and_then(|i| i.speed_mps).unwrap_or(0.0) - 5.0).abs() < 1e-3,
        "the file's own run"
    );
    assert_eq!(rig.stance.keys().len(), 4, "four stance clips");
}
