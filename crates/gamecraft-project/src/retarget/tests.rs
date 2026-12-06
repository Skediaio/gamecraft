//! The retargeting on the synthetic walk of `tests/common/walk.rs`: the same walk as a BVH
//! file and as a glTF animation (other rest rotations, a wrapper node, another unit) gives
//! the same clip, with its speed, its facing, its contacts and no sliding foot; and what is
//! refused is refused by name.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../tests/common/walk.rs"]
mod walk;

use std::collections::BTreeMap;

use super::*;

fn bvh_source() -> Source {
    let motion = crate::bvh::parse(walk::bvh().as_bytes()).expect("the file reads");
    Source::from_bvh(&motion, "walk", 0.01).expect("the motion reads")
}

fn gltf_source() -> Source {
    let bytes = walk::gltf();
    let (doc, bin) = crate::model::open(&bytes).expect("the glTF opens");
    let buffers = embedded_buffers(&doc, bin.as_deref()).expect("its buffers are in the file");
    Source::from_gltf(&doc, &buffers, 0, 30.0).expect("the animation reads")
}

#[test]
fn the_walk_retargets_with_its_speed_its_facing_and_its_contacts() {
    let target = Target::canonical();
    let (clip, report) =
        retarget(&bvh_source(), &target, "walk", &Options::default()).expect("it retargets");
    assert_eq!(report.scheme, "cmu");
    // The skeleton's leg is measured on its rest pose (0.8836 m: the thigh is not straight).
    let leg = Target::canonical().leg_length_m().unwrap();
    assert!((leg - walk::TARGET_LEG_M).abs() < 1e-3, "{leg}");
    assert!(
        (report.scale - leg / walk::SOURCE_LEG_M).abs() < 1e-9,
        "{:?}",
        report.scale
    );
    assert!((report.source_leg_m - walk::SOURCE_LEG_M).abs() < 1e-9);
    assert!((report.skeleton_leg_m - leg).abs() < 1e-9);
    // The root travels 120 cm a cycle of 1 s, and the rig's legs are the skeleton's length,
    // so the scale is 1 and the clip keeps the capture's 1.2 m/s.
    assert!(
        (report.speed_mps - walk::SPEED_MPS).abs() < 0.02,
        "{:?}",
        report.speed_mps
    );
    assert_eq!(report.speed_from, "the root's travel");
    // On the skeleton's legs the capture's 1.2 m a cycle is 1.2 m times the scale.
    assert!((report.root_travel_m - 1.2 * report.scale).abs() < 1e-6);
    // The capture walks along +Z, so it is turned 180 degrees to face -Z.
    assert!(
        (report.facing_deg - 180.0).abs() < 1e-6,
        "{}",
        report.facing_deg
    );
    assert_eq!(report.facing_from, "the root's travel");
    assert!(
        report.turn_rate_deg.abs() < 1e-9,
        "{}",
        report.turn_rate_deg
    );
    assert!(report.loops, "{report:?}");
    assert!(
        report.seam_m < 1e-3 && report.seam_deg < 1e-3,
        "{:?}",
        (report.seam_m, report.seam_deg)
    );
    assert_eq!(report.frames, walk::FRAMES);
    assert!((report.fps - 30.0).abs() < 1e-6);
    // The left foot is planted from 0 to about 0.5 s, the right from about 0.5 to 1 s, and
    // neither slides while the body walks at the clip's speed.
    let left = report
        .contacts
        .iter()
        .find(|c| c.foot == "foot_l")
        .expect("a left contact");
    let right = report
        .contacts
        .iter()
        .find(|c| c.foot == "foot_r")
        .expect("a right contact");
    assert!(
        left.from_s <= 1e-9 && (left.to_s - 0.5).abs() < 0.05,
        "{left:?}"
    );
    assert!(
        (right.from_s - 0.5).abs() < 0.05 && (right.to_s - 1.0).abs() < 1e-6,
        "{right:?}"
    );
    // The rig's hip joints sit about 10 cm from where the skeleton's do, and the pelvis
    // twists 4 degrees: directions copied joint for joint then leave a planted foot sliding
    // at 6 in 100 of the clip's speed. Pinning it with the leg is not done here.
    assert!(
        left.slide_mps < 0.10 && right.slide_mps < 0.10,
        "{:?}",
        report.contacts
    );
    // The clip: a key a frame, the root's position and every mapped joint's rotation; the
    // hip joints of the file map to nothing, the twist joints of the skeleton to nothing.
    assert_eq!(clip.frames(), walk::FRAMES);
    assert_eq!(
        clip.track("pelvis").unwrap().translation.len(),
        walk::FRAMES
    );
    assert!(clip.track("pelvis").unwrap().rotation.is_empty());
    assert_eq!(clip.track("thigh_l").unwrap().rotation.len(), walk::FRAMES);
    assert!(clip.track("thigh_l").unwrap().translation.is_empty());
    assert!(
        clip.track("thigh_twist_01_l").is_none(),
        "a twist joint follows its parent"
    );
    assert!(report.unmapped.iter().any(|n| n == "LHipJoint"));
    assert!(report.still.iter().any(|n| n == "thigh_twist_01_l"));
    assert!(
        report
            .mapped
            .contains(&("LeftFoot".to_string(), "foot_l".to_string()))
    );
    assert_eq!(report.not_in_skeleton, Vec::<String>::new());
    // The root is in place: its first and last keys are the same point.
    let root = &clip.track("pelvis").unwrap().translation;
    let (a, b) = (root[0], root[root.len() - 1]);
    assert!(
        ((a[0] - b[0]).abs() + (a[2] - b[2]).abs()) < 1e-5,
        "{a:?} {b:?}"
    );
    // The check finds nothing wrong: the feet reach the ground and are still in the world.
    let verdict = check(&clip, &target, CONTACT_HEIGHT_M).expect("it checks");
    assert!(verdict.problems.is_empty(), "{:?}", verdict.problems);
    assert!(
        verdict.lowest_foot_m.abs() < 0.01,
        "{}",
        verdict.lowest_foot_m
    );
    assert_eq!(verdict.planted.len(), 2, "{:?}", verdict.planted);
}

#[test]
fn the_gltf_walk_is_the_bvh_walk() {
    let target = Target::canonical();
    let (bvh, bvh_report) =
        retarget(&bvh_source(), &target, "walk", &Options::default()).expect("the BVH retargets");
    let (gltf, gltf_report) =
        retarget(&gltf_source(), &target, "walk", &Options::default()).expect("the glTF retargets");
    // The glTF already faces -Z under its wrapper, so nothing turns it.
    assert_eq!(gltf_report.facing_from, "the root's travel");
    assert!(
        gltf_report.facing_deg.abs() < 1e-6,
        "{}",
        gltf_report.facing_deg
    );
    // The glTF's wrapper scales by a float 0.01: the same scale to a rounding.
    assert!((gltf_report.scale - bvh_report.scale).abs() < 1e-6);
    assert!((gltf_report.speed_mps - bvh_report.speed_mps).abs() < 1e-5);
    assert_eq!(gltf_report.scheme, "cmu");
    assert!(
        gltf_report.unmapped.iter().any(|n| n == "Armature"),
        "{:?}",
        gltf_report.unmapped
    );
    assert_eq!(gltf.tracks.len(), bvh.tracks.len());
    for track in &bvh.tracks {
        let other = gltf
            .track(&track.joint)
            .unwrap_or_else(|| panic!("{} is missing", track.joint));
        if !track.translation.is_empty() {
            for (a, b) in track.translation.iter().zip(&other.translation) {
                assert!(
                    (a[0] - b[0]).abs() < 1e-4
                        && (a[1] - b[1]).abs() < 1e-4
                        && (a[2] - b[2]).abs() < 1e-4,
                    "{}: {a:?} {b:?}",
                    track.joint
                );
            }
        } else {
            for (a, b) in track.rotation.iter().zip(&other.rotation) {
                let d = apart_deg(*a, *b);
                assert!(d < 0.05, "{}: {d} degrees apart", track.joint);
            }
        }
    }
    assert_eq!(gltf_report.contacts.len(), 2, "{:?}", gltf_report.contacts);
    let verdict = check(&gltf, &target, CONTACT_HEIGHT_M).expect("it checks");
    assert!(verdict.problems.is_empty(), "{:?}", verdict.problems);
}

#[test]
fn the_recipe_numbers_win_over_what_the_poses_say() {
    let target = Target::canonical();
    let options = Options {
        speed_mps: Some(1.4),
        loop_: Some(false),
        facing_deg: Some(90.0),
        ..Options::default()
    };
    let (clip, report) =
        retarget(&bvh_source(), &target, "turned", &options).expect("it retargets");
    assert_eq!(report.speed_from, "given");
    assert!((report.speed_mps - 1.4).abs() < 1e-12);
    assert!((report.facing_deg - 90.0).abs() < 1e-12);
    assert_eq!(report.facing_from, "given");
    assert!(!report.loops && report.loop_from == "given");
    assert!((clip.speed_mps - 1.4).abs() < 1e-12);
    // Turned 90 degrees instead of 180: every key of the thigh differs from the unturned one.
    let (plain, _) = retarget(&bvh_source(), &target, "walk", &Options::default()).unwrap();
    let (a, b) = (
        plain.track("thigh_l").unwrap().rotation[0],
        clip.track("thigh_l").unwrap().rotation[0],
    );
    // A 30 degree swing about X turned 90 degrees is a swing about Z: 42 degrees apart.
    assert!(apart_deg(a, b) > 30.0, "{}", apart_deg(a, b));
    // The planted feet now slide, because the body walks at 1.4 m/s over a step of 1.18.
    let verdict = check(&clip, &target, CONTACT_HEIGHT_M).unwrap();
    assert!(
        verdict.problems.iter().any(|p| p.contains("slides")),
        "{:?}",
        verdict.problems
    );
}

#[test]
fn a_capture_in_place_is_read_with_the_convention_and_the_given_speed() {
    let mut source = bvh_source();
    // Take the root's travel out of every frame: a capture in place.
    let hips = source.joints.iter().position(|j| j.name == "Hips").unwrap();
    for pose in &mut source.poses {
        let back = pose.position[hips][2];
        for p in &mut pose.position {
            p[2] -= back;
        }
    }
    let target = Target::canonical();
    let (_, report) =
        retarget(&source, &target, "walk", &Options::default()).expect("it retargets");
    assert_eq!(report.facing_from, "the file's convention");
    assert!((report.facing_deg - 180.0).abs() < 1e-12);
    assert_eq!(report.speed_from, "no travel: the capture is in place");
    assert_eq!(report.speed_mps, 0.0);
    assert!(
        report.notes.iter().any(|n| n.contains("in place")),
        "{:?}",
        report.notes
    );
    // No foot is still in the world of a capture in place at speed 0.
    assert!(report.contacts.is_empty(), "{:?}", report.contacts);
    assert!(
        report.notes.iter().any(|n| n.contains("no foot is still")),
        "{:?}",
        report.notes
    );
    let options = Options {
        speed_mps: Some(1.18),
        ..Options::default()
    };
    let (clip, report) = retarget(&source, &target, "walk", &options).expect("it retargets");
    assert_eq!(report.speed_from, "given");
    // The legs still step as before: at the given speed the planted feet are still.
    assert_eq!(report.contacts.len(), 2, "{:?}", report.contacts);
    let verdict = check(&clip, &target, CONTACT_HEIGHT_M).unwrap();
    assert!(verdict.problems.is_empty(), "{:?}", verdict.problems);
}

#[test]
fn what_is_missing_is_refused_by_name() {
    let target = Target::canonical();
    // The file names its head `Headless`: `head` is missing, and the error says so; a map
    // that gives the name maps it.
    let text = walk::bvh().replace("JOINT Head\n", "JOINT Headless\n");
    let motion = crate::bvh::parse(text.as_bytes()).expect("the file reads");
    let source = Source::from_bvh(&motion, "walk", 0.01).unwrap();
    let err = retarget(&source, &target, "walk", &Options::default()).unwrap_err();
    assert!(
        err.contains("`head`") && err.contains("`Headless`") && err.contains("`LHipJoint`"),
        "{err}"
    );
    let mut map = BTreeMap::new();
    map.insert("Headless".to_string(), "head".to_string());
    let options = Options {
        map,
        ..Options::default()
    };
    assert!(retarget(&source, &target, "walk", &options).is_ok());
    for (options, said) in [
        (
            Options {
                facing_deg: Some(f64::NAN),
                ..Options::default()
            },
            "facing_deg",
        ),
        (
            Options {
                scale: Some(0.0),
                ..Options::default()
            },
            "scale",
        ),
        (
            Options {
                speed_mps: Some(-1.0),
                ..Options::default()
            },
            "speed_mps",
        ),
        (
            Options {
                contact_speed_mps: 50.0,
                ..Options::default()
            },
            "contact_speed_mps",
        ),
    ] {
        let err = retarget(&bvh_source(), &target, "walk", &options).unwrap_err();
        assert!(err.contains(said), "{err}");
    }
    assert!(retarget(&bvh_source(), &target, "  ", &Options::default()).is_err());
    // A skeleton without legs is refused before anything is computed.
    let mut legless = Target::canonical();
    legless.joints.retain(|j| !j.name.starts_with("foot_"));
    let err = retarget(&bvh_source(), &legless, "walk", &Options::default()).unwrap_err();
    assert!(err.contains("`foot_l`"), "{err}");
}

#[test]
fn a_gltf_source_is_refused_in_words() {
    let bytes = walk::gltf();
    let (doc, bin) = crate::model::open(&bytes).unwrap();
    let none = vec![None; doc.buffers().count()];
    let err = Source::from_gltf(&doc, &none, 0, 30.0).unwrap_err();
    assert!(err.contains("buffer could not be read"), "{err}");
    let buffers = embedded_buffers(&doc, bin.as_deref()).unwrap();
    let err = Source::from_gltf(&doc, &buffers, 3, 30.0).unwrap_err();
    assert!(
        err.contains("animation 3") && err.contains("1 animations"),
        "{err}"
    );
    let err = Source::from_gltf(&doc, &buffers, 0, 0.0).unwrap_err();
    assert!(err.contains("fps"), "{err}");
    assert_eq!(animation_index(&doc, Some("WALK")).unwrap(), 0);
    let err = animation_index(&doc, Some("run")).unwrap_err();
    assert!(err.contains("`run`") && err.contains("`walk`"), "{err}");
    assert_eq!(animation_index(&doc, Some("0")).unwrap(), 0);
}

#[test]
fn clip_files_round_trip_and_are_refused_in_words() {
    let target = Target::canonical();
    let (clip, _) = retarget(&bvh_source(), &target, "walk", &Options::default()).unwrap();
    let json = clip.to_json();
    let text = serde_json::to_string(&json).unwrap();
    assert_eq!(Clip::from_json(&json).unwrap(), clip);
    let said = |value: &serde_json::Value| Clip::from_json(value).unwrap_err();
    use serde_json::json;
    assert!(
        said(&json!({"gamecraft_clip": 2, "name": "a", "times": [0.0], "tracks": []}))
            .contains("`gamecraft_clip` is 1")
    );
    assert!(
        said(
            &json!({"gamecraft_clip": 1, "name": "a", "times": [0.0], "tracks": [], "speed": 1.0})
        )
        .contains("`speed` is not a key")
    );
    let bad_track = json!({"gamecraft_clip": 1, "name": "a", "times": [0.0, 0.1], "tracks": [{"joint": "thigh", "rotation": [[0,0,0,1],[0,0,0,1]]}]});
    // A track naming no joint of the skeleton is still a clip file; `check` refuses it (below).
    assert!(Clip::from_json(&bad_track).is_ok());
    let not_unit = json!({"gamecraft_clip": 1, "name": "a", "times": [0.0], "tracks": [{"joint": "head", "rotation": [[0,0,0,2]]}]});
    assert!(said(&not_unit).contains("unit quaternion"));
    let short = json!({"gamecraft_clip": 1, "name": "a", "times": [0.0, 0.1], "tracks": [{"joint": "head", "rotation": [[0,0,0,1]]}]});
    assert!(said(&short).contains("1 keys for 2 times"));
    let both = json!({"gamecraft_clip": 1, "name": "a", "times": [0.0], "tracks": [{"joint": "head", "rotation": [[0,0,0,1]], "translation": [[0,0,0]]}]});
    assert!(said(&both).contains("not both"));
    let times = json!({"gamecraft_clip": 1, "name": "a", "times": [0.1, 0.0], "tracks": [{"joint": "head", "rotation": [[0,0,0,1],[0,0,0,1]]}]});
    assert!(said(&times).contains("`times` does not start at 0"));
    // A track that moves no joint of the skeleton is refused with the nearest one.
    let stray = json!({"gamecraft_clip": 1, "name": "a", "times": [0.0], "tracks": [{"joint": "thigh", "rotation": [[0,0,0,1]]}]});
    assert_eq!(Clip::from_json(&stray).unwrap().tracks[0].joint, "thigh");
    let err = check(&Clip::from_json(&stray).unwrap(), &target, CONTACT_HEIGHT_M).unwrap_err();
    assert!(
        err.contains("track `thigh` moves no joint") && err.contains("`thigh_l`"),
        "{err}"
    );
    assert!(text.len() < 60_000, "{} bytes", text.len());
}

#[test]
fn the_clip_list_round_trips_and_builds_through_the_host() {
    let target = Target::canonical();
    let bvh = walk::bvh().into_bytes();
    let glb = walk::gltf();
    let recipe = Recipe {
        name: "walk".to_string(),
        source: Some("walk.bvh".to_string()),
        clip: None,
        animation: None,
        unit_m: Some(0.01),
        fps: None,
        options: Options::default(),
    };
    let gltf_recipe = Recipe {
        name: "captured".to_string(),
        source: Some("capture.glb".to_string()),
        clip: None,
        animation: Some("walk".to_string()),
        unit_m: None,
        fps: Some(30.0),
        options: Options {
            speed_mps: Some(1.2),
            ..Options::default()
        },
    };
    let list = write_list(&[recipe.clone(), gltf_recipe.clone()]);
    let bytes = serde_json::to_vec(&list).unwrap();
    let read = read_list(&bytes).expect("the list reads");
    assert_eq!(read[0], recipe);
    assert_eq!(read[1].animation, Some("walk".to_string()));
    assert_eq!(read[1].options.speed_mps, Some(1.2));
    // Both `source` and `clip` is refused.
    let mut both = recipe.clone();
    both.clip = Some("other.clip.json".to_string());
    let err = read_list(&serde_json::to_vec(&write_list(&[both])).unwrap()).unwrap_err();
    assert!(err.contains("not both"), "{err}");
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    files.insert("walk.bvh".to_string(), bvh.clone());
    files.insert("capture.glb".to_string(), glb.clone());
    let clip_text = {
        let mut read_file = |path: &str| {
            files
                .get(path)
                .cloned()
                .ok_or_else(|| format!("{path}: no such file beside the model"))
        };
        let (clip, report) = build(&recipe, &target, &mut read_file).expect("the recipe builds");
        assert!((report.speed_mps - walk::SPEED_MPS).abs() < 0.02);
        assert_eq!(clip.name, "walk");
        let (clip, report) =
            build(&gltf_recipe, &target, &mut read_file).expect("the glTF recipe builds");
        assert!((report.speed_mps - 1.2).abs() < 1e-12);
        assert_eq!(report.scheme, "cmu");
        assert!(clip.track("calf_r").is_some());
        serde_json::to_vec(&clip.to_json()).unwrap()
    };
    // A clip file is played as it is.
    files.insert("captured.clip.json".to_string(), clip_text);
    let as_clip = Recipe {
        name: "again".to_string(),
        source: None,
        clip: Some("captured.clip.json".to_string()),
        animation: None,
        unit_m: None,
        fps: None,
        options: Options::default(),
    };
    let mut read_file = |path: &str| {
        files
            .get(path)
            .cloned()
            .ok_or_else(|| format!("{path}: no such file beside the model"))
    };
    let (again, report) = build(&as_clip, &target, &mut read_file).expect("the clip file builds");
    assert_eq!(again.name, "captured");
    assert_eq!(report.scheme, "clip file");
    assert!(report.notes[0].contains("as it is"));
    // Missing files and broken lists are errors in words.
    let err = build(&recipe, &target, &mut |_| {
        Err("walk.bvh: it is not in the pack".to_string())
    })
    .unwrap_err();
    assert!(err.contains("not in the pack"), "{err}");
    assert!(read_list(b"not json").unwrap_err().contains("not JSON"));
    assert!(
        read_list(br#"{"gamecraft_clips": 1, "clips": [{"name": "a"}]}"#)
            .unwrap_err()
            .contains("give `source`")
    );
    assert!(read_list(br#"{"gamecraft_clips": 1, "clips": [{"name": "a", "source": "x.bvh", "scheme": "nope"}]}"#).unwrap_err().contains("canonical, cmu, mixamo, vrm, biped"));
    assert!(
        read_list(
            br#"{"gamecraft_clips": 1, "clips": [{"name": "a", "source": "x.bvh", "speed": 1}]}"#
        )
        .unwrap_err()
        .contains("`speed` is not a key")
    );
    assert!(
        read_list(br#"{"gamecraft_clips": 1, "clip": []}"#)
            .unwrap_err()
            .contains("`clip` is not a key")
    );
}

#[test]
fn the_mannequin_takes_the_walk() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/characters/mannequin.glb"
    ))
    .expect("the mannequin is in the repository");
    let (doc, _) = crate::model::open(&bytes).expect("it opens");
    let target = Target::of_gltf(&doc, None).expect("its skeleton reads");
    assert!(target.joints.len() >= 74, "{}", target.joints.len());
    assert!(
        (target.leg_length_m().unwrap() - walk::TARGET_LEG_M).abs() < 1e-3,
        "{}",
        target.leg_length_m().unwrap()
    );
    let (clip, report) = retarget(&bvh_source(), &target, "walk", &Options::default())
        .expect("it retargets onto the mannequin");
    // The mannequin rests at the canonical rest pose: the scale is the canonical one's.
    assert!(
        (report.scale - Target::canonical().leg_length_m().unwrap() / walk::SOURCE_LEG_M).abs()
            < 1e-6,
        "{}",
        report.scale
    );
    assert!(
        report
            .mapped
            .iter()
            .any(|(a, b)| a == "LeftFoot" && b == "foot_l")
    );
    let verdict = check(&clip, &target, CONTACT_HEIGHT_M).expect("it checks");
    assert!(verdict.problems.is_empty(), "{:?}", verdict.problems);
    assert!(
        verdict.lowest_foot_m.abs() < 0.01,
        "{}",
        verdict.lowest_foot_m
    );
    // A joint map renames the skeleton's joints.
    let mut map = BTreeMap::new();
    map.insert("thigh_l".to_string(), "leg.upper.left".to_string());
    let renamed = Target::of_gltf(&doc, Some(&map)).unwrap();
    assert!(renamed.index("leg.upper.left").is_some() && renamed.index("thigh_l").is_none());
    let err = retarget(&bvh_source(), &renamed, "walk", &Options::default()).unwrap_err();
    assert!(err.contains("`thigh_l`"), "{err}");
}

/// The canonical skeleton as a glTF file drawn at 0.01: a model authored in centimetres,
/// every joint a node of its canonical name with its offset in centimetres, under a `root`
/// node scaled by 0.01.
fn centimetre_body() -> Vec<u8> {
    use serde_json::{Value, json};
    let count = crate::canonical::JOINTS.len();
    let mut nodes: Vec<Value> = vec![json!({"name": "scale", "scale": [0.01, 0.01, 0.01]})];
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); count + 1];
    for (i, (name, parent)) in crate::canonical::JOINTS.iter().enumerate() {
        let at = crate::canonical::REST[i];
        let own = match parent {
            Some(p) => {
                let above = crate::canonical::REST[*p];
                [
                    (at[0] - above[0]) * 100.0,
                    (at[1] - above[1]) * 100.0,
                    (at[2] - above[2]) * 100.0,
                ]
            }
            None => at,
        };
        nodes.push(json!({
            "name": name,
            "translation": own.map(|c| c as f32),
        }));
        children[parent.map(|p| 1 + p).unwrap_or(0)].push(1 + i);
    }
    for (i, kids) in children.iter().enumerate() {
        if !kids.is_empty() {
            nodes[i]["children"] = json!(kids);
        }
    }
    serde_json::to_vec(&json!({
        "asset": {"version": "2.0"},
        "scenes": [{"nodes": [0]}],
        "nodes": nodes,
    }))
    .unwrap()
}

#[test]
fn a_model_drawn_at_a_scale_takes_the_clip_in_its_own_units() {
    let bytes = centimetre_body();
    let (doc, _) = crate::model::open(&bytes).expect("the file opens");
    let scaled = Target::of_gltf(&doc, None).expect("its skeleton reads");
    assert!(
        scaled.joints.iter().any(|j| j.name == "thigh_l"),
        "the joints keep their names"
    );
    let plain = Target::canonical();
    let (clip, report) =
        retarget(&bvh_source(), &scaled, "walk", &Options::default()).expect("it retargets");
    let (reference, plain_report) =
        retarget(&bvh_source(), &plain, "walk", &Options::default()).expect("it retargets");
    assert!(
        (report.scale - plain_report.scale).abs() < 1e-5,
        "{} {}",
        report.scale,
        plain_report.scale
    );
    for joint in ["pelvis", "spine_01", "thigh_l", "calf_l", "foot_l", "head"] {
        let turning = |c: &Clip| {
            c.tracks
                .iter()
                .find(|t| t.joint == joint && !t.rotation.is_empty())
                .and_then(|t| t.rotation.first().copied())
                .unwrap_or_else(|| panic!("{joint} does not turn"))
        };
        let (a, b) = (turning(&clip), turning(&reference));
        assert!(
            apart_deg(a, b) < 0.01,
            "{joint}: {} degrees apart",
            apart_deg(a, b)
        );
    }
    // The root's keys are in its node's units: centimetres here, where the body is in metres.
    let (a, b) = (
        clip.track("pelvis").unwrap(),
        reference.track("pelvis").unwrap(),
    );
    assert_eq!(a.translation.len(), b.translation.len());
    for (x, y) in a.translation.iter().zip(&b.translation) {
        assert!(
            (f64::from(x[1]) - 100.0 * f64::from(y[1])).abs() < 1e-2,
            "{x:?} {y:?}"
        );
        assert!(
            (f64::from(x[2]) - 100.0 * f64::from(y[2])).abs() < 1e-2,
            "{x:?} {y:?}"
        );
    }
    let verdict = check(&clip, &scaled, CONTACT_HEIGHT_M).expect("it checks");
    assert!(verdict.problems.is_empty(), "{:?}", verdict.problems);
    assert!(
        verdict.lowest_foot_m.abs() < 0.01,
        "{}",
        verdict.lowest_foot_m
    );
}
