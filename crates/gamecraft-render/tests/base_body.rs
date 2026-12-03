//! The mannequin (`examples/characters/mannequin.glb`, made by `tools/characters/mannequin.py`)
//! against the canonical humanoid skeleton (`docs/design/skeleton.md`): the skin is read and
//! accepted, its joints are the canonical ones in the table's order with the table's parents,
//! the stance roles resolve by name with no table, the sockets lie under the joints the spec
//! names, the body regions are there, and the stance pose holds the simulation's ladder at
//! every notch and lean within the warning of `stance_report`. The mannequin stands where the
//! base body it replaces stood, joint for joint; and where `GAMECRAFT_BLENDER` names a Blender,
//! the script makes the committed file byte for byte (never in CI). Pure maths: no GPU.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::model::{open, split_glb};
use gamecraft_project::{MAX_JOINTS, ModelSummary, inspect, lod, skin};
use gamecraft_render::keyframes::Rig;
use gamecraft_render::model::parse;
use gamecraft_render::pose::{
    Joint, Leg, Limits, Motion, POSE_CROUCH, POSE_PRONE, POSE_PRONE_FLAT, POSE_STAND, Roles,
    Skeleton, StanceClips,
};
use gamecraft_sim::stance::{NOTCHES, Posture};
use gamecraft_world::Character;
use glam::{Mat4, Quat, Vec3};
use std::path::PathBuf;
use std::process::Command;

/// The mannequin: the body the engine's tests draw, made by `tools/characters/mannequin.py`.
const MANNEQUIN: &str = "examples/characters/mannequin.glb";
/// The base body it replaces (`tools/characters/base_body.py`), kept to compare joint places.
const BASE_BODY: &str = "examples/characters/base-body.glb";
/// The script that makes the mannequin, run by Blender from the repository's root.
const SCRIPT: &str = "tools/characters/mannequin.py";

/// The repository's root, from this crate's folder.
fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_file(relative: &str) -> Vec<u8> {
    let path = repo().join(relative);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn body() -> Vec<u8> {
    read_file(MANNEQUIN)
}

/// One joint of the canonical table (`tools/characters/canonical-humanoid.json`).
struct Canon {
    name: String,
    parent: Option<String>,
    role: Option<String>,
}

fn table() -> Vec<Canon> {
    let path = repo().join("tools/characters/canonical-humanoid.json");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json["joints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| Canon {
            name: j["name"].as_str().unwrap().to_string(),
            parent: j["parent"].as_str().map(str::to_string),
            role: j["role"].as_str().map(str::to_string),
        })
        .collect()
}

/// The body regions of the spec, *Body regions*.
const REGIONS: [&str; 16] = [
    "body_head",
    "body_neck",
    "body_torso",
    "body_pelvis",
    "body_upperarm_l",
    "body_upperarm_r",
    "body_forearm_l",
    "body_forearm_r",
    "body_hand_l",
    "body_hand_r",
    "body_thigh_l",
    "body_thigh_r",
    "body_shin_l",
    "body_shin_r",
    "body_foot_l",
    "body_foot_r",
];

/// The bone sockets of the spec and the joint each lies under (*Bone sockets*), by the
/// socket's short name as `asset.list` gives it.
const SOCKETS: [(&str, &str); 8] = [
    ("head", "head"),
    ("eyes", "eyes"),
    ("chest", "spine_05"),
    ("back", "spine_05"),
    ("hand_r", "hand_r"),
    ("hand_l", "hand_l"),
    ("hip_l", "pelvis"),
    ("hip_r", "pelvis"),
];

/// The file read as the host reads it (`inspect`), the skin as `skin::read` gives it, the
/// node names, and the rig and clips as the renderer reads them.
struct Read {
    summary: ModelSummary,
    skin: skin::Skin,
    names: Vec<String>,
    meshes: Vec<(String, bool, Option<usize>)>,
    rig: Rig,
    clips: Vec<gamecraft_render::keyframes::Clip>,
}

fn read() -> Read {
    read_model(&body())
}

fn read_model(bytes: &[u8]) -> Read {
    let summary = inspect(bytes, &|_: &str| None).expect("the host reads the body");
    let (doc, blob) = open(bytes).unwrap();
    let buffers: Vec<Option<Vec<u8>>> = vec![blob.clone()];
    let data = |b: gltf::Buffer| buffers.get(b.index()).and_then(|d| d.as_deref());
    let plan = lod::plan(&doc, split_glb(bytes).unwrap().0);
    let visits = lod::walk(&doc, &plan).unwrap();
    let skeleton = skin::read(&doc, &visits, &data);
    assert!(skeleton.refused.is_empty(), "{:?}", skeleton.refused);
    assert_eq!(skeleton.skins.len(), 1, "one skin");
    let names = doc
        .nodes()
        .map(|n| n.name().unwrap_or_default().to_string())
        .collect();
    let meshes = doc
        .nodes()
        .map(|n| {
            (
                n.name().unwrap_or_default().to_string(),
                n.mesh().is_some(),
                n.skin().map(|s| s.index()),
            )
        })
        .collect();
    let model = parse(bytes, &|_: &str| None).expect("the renderer reads the body");
    let animation = model.animation.expect("the body has its stance clips");
    Read {
        summary,
        skin: skeleton.skins[0].clone(),
        names,
        meshes,
        rig: animation.rig,
        clips: animation.clips,
    }
}

/// The stance skeleton of the body, its roles filled by the canonical names alone: what the
/// reader of skins will do for a canonical humanoid (`docs/design/skeleton.md`, *The stance
/// roles*).
fn stance_skeleton(r: &Read) -> Skeleton {
    let joints: Vec<Joint> = r
        .skin
        .joints
        .iter()
        .zip(&r.skin.inverse_bind)
        .map(|(&node, ibm)| Joint {
            node,
            name: r.names[node].clone(),
            inverse_bind: Mat4::from_cols_array(&ibm.map(|x| x as f32)),
        })
        .collect();
    let by_name = |name: &str| {
        joints
            .iter()
            .position(|j| j.name == name)
            .unwrap_or_else(|| panic!("the skin has no joint `{name}`"))
    };
    let canon = table();
    let role = |r: &str| {
        canon
            .iter()
            .find(|j| j.role.as_deref() == Some(r))
            .map(|j| by_name(&j.name))
    };
    let roles = Roles {
        hips: role("hips"),
        chest: role("chest"),
        head: role("head"),
        eye: role("eye"),
        legs: ["l", "r"]
            .iter()
            .map(|s| Leg {
                hip: role(&format!("leg_{s}.hip")).unwrap(),
                knee: role(&format!("leg_{s}.knee")).unwrap(),
                foot: role(&format!("leg_{s}.foot")).unwrap(),
            })
            .collect(),
    };
    // The spec's table of roles, by name.
    assert_eq!(roles.hips, Some(by_name("pelvis")));
    assert_eq!(roles.chest, Some(by_name("neck_01")));
    assert_eq!(roles.head, Some(by_name("head")));
    assert_eq!(roles.eye, Some(by_name("eyes")));
    assert_eq!(roles.legs[0].hip, by_name("thigh_l"));
    assert_eq!(roles.legs[0].knee, by_name("calf_l"));
    assert_eq!(roles.legs[0].foot, by_name("foot_l"));
    assert_eq!(roles.legs[1].hip, by_name("thigh_r"));
    assert_eq!(roles.legs[1].knee, by_name("calf_r"));
    assert_eq!(roles.legs[1].foot, by_name("foot_r"));

    let space = r.rig.rest_space();
    let at = |name: &str| space[joints[by_name(name)].node].transform_point3(Vec3::ZERO);
    let (head, eyes) = (at("head"), at("eyes"));
    let head_centre = Vec3::new(head.x, eyes.y, head.z);
    let head_radius = r.summary.bounds.max[1] as f32 - eyes.y;
    Skeleton {
        rig: r.rig.clone(),
        joints,
        roles,
        head_centre,
        head_radius,
        limits: Limits::default(),
    }
}

/// The motion the host builds for a posture: the simulation's numbers, narrowed (as
/// `tests/stance_pose.rs` does).
fn motion(p: &Posture, c: &Character) -> Motion {
    Motion {
        height_m: c.height_m as f32,
        eye_height_m: c.eye_height_m as f32,
        upright: p.upright as f32,
        lean: p.lean as f32,
        head_yaw_deg: p.head_yaw_deg as f32,
        head_pitch_deg: p.head_pitch_deg as f32,
        reach_m: p.reach(c) as f32,
        ..Motion::default()
    }
}

/// The host accepts the skin: one skin of at most 256 joints, every canonical name present,
/// the bind pose the rest pose, four influences, nothing to warn of; the feet on the ground
/// and the body 1.80 m tall.
#[test]
fn the_skin_is_accepted_with_every_canonical_joint() {
    let r = read();
    let sk = r
        .summary
        .skeleton
        .as_ref()
        .expect("the host sees a skeleton");
    assert_eq!(sk.skins.len(), 1);
    assert_eq!(sk.skins[0].refused, None);
    assert!(sk.joints <= MAX_JOINTS, "{} joints", sk.joints);
    assert_eq!(sk.joints, 74);
    assert!(sk.bind_is_rest, "the bind pose is the rest pose");
    assert!(sk.influences <= 4, "{} influences", sk.influences);
    assert!(sk.warnings.is_empty(), "{:?}", sk.warnings);
    assert_eq!(sk.root.as_deref(), Some("root"));
    assert!(
        r.summary.bounds.min[1].abs() < 1e-4,
        "the soles are on y = 0: {:?}",
        r.summary.bounds
    );
    let top = r.summary.bounds.max[1];
    assert!((top - 1.80).abs() < 0.01, "the body stands {top} m");

    // The joints, in the table's order, each the child of the table's parent, each at rest
    // with the identity rotation and no scale.
    let canon = table();
    let names: Vec<&str> = r.skin.joints.iter().map(|&n| r.names[n].as_str()).collect();
    let wanted: Vec<&str> = canon.iter().map(|j| j.name.as_str()).collect();
    assert_eq!(names, wanted, "the joints are the canonical ones, in order");
    for (j, &node) in canon.iter().zip(&r.skin.joints) {
        let parent = r.rig.parents[node];
        match &j.parent {
            None => assert_eq!(parent, None, "`{}` is the root", j.name),
            Some(p) => {
                let pn = r.skin.joints[wanted.iter().position(|w| w == p).unwrap()];
                assert_eq!(parent, Some(pn), "`{}` is under `{p}`", j.name);
            }
        }
        let rest = &r.rig.rest[node];
        let q = Quat::from_array(rest.rotation);
        assert!(
            q.angle_between(Quat::IDENTITY) < 1e-5,
            "`{}` turns at rest: {:?}",
            j.name,
            rest.rotation
        );
        assert_eq!(rest.scale, [1.0; 3], "`{}` is scaled at rest", j.name);
    }
}

/// The stance roles resolve by name, and the skeleton they make is sound.
#[test]
fn the_stance_roles_resolve_by_name() {
    let r = read();
    let sk = stance_skeleton(&r);
    sk.check().expect("a sound skeleton");
    let stand = sk.stand_height();
    assert!((stand - 1.80).abs() < 0.01, "stand height {stand}");
    assert!(
        (0.09..0.14).contains(&sk.head_radius),
        "head radius {}",
        sk.head_radius
    );
    println!(
        "joints {}, palette {} bytes, stand height {stand:.3} m, head centre {:?}, radius {:.3} m",
        sk.len(),
        sk.palette_bytes(),
        sk.head_centre,
        sk.head_radius
    );
}

/// The sockets of the spec are there, each under the joint the spec names; the grip's bore
/// runs along the hand.
#[test]
fn the_sockets_lie_under_their_joints() {
    let r = read();
    for (socket, joint) in SOCKETS {
        let s = r
            .summary
            .sockets
            .get(socket)
            .unwrap_or_else(|| panic!("no socket `{socket}`: {:?}", r.summary.sockets.keys()));
        assert_eq!(s.joint.as_deref(), Some(joint), "socket `{socket}`");
    }
    // The body's sockets keep the body's axes.
    for socket in ["head", "eyes", "chest", "back", "hip_l", "hip_r"] {
        let q = r.summary.sockets[socket].rotation;
        let q = Quat::from_xyzw(q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32);
        assert!(
            q.angle_between(Quat::IDENTITY) < 1e-4,
            "`{socket}` is turned"
        );
    }
    // A rifle on `socket_hand_r` points along the hand, from the wrist to the middle knuckle.
    let sk = stance_skeleton(&r);
    let space = r.rig.rest_space();
    let at =
        |name: &str| space[sk.joints[sk.joint(name).unwrap()].node].transform_point3(Vec3::ZERO);
    for s in ["r", "l"] {
        let q = r.summary.sockets[format!("hand_{s}").as_str()].rotation;
        let q = Quat::from_xyzw(q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32);
        let bore = q * Vec3::NEG_Z;
        let along = (at(&format!("middle_01_{s}")) - at(&format!("hand_{s}"))).normalize();
        assert!(
            bore.dot(along) > 0.99,
            "hand_{s}: bore {bore} along {along}"
        );
    }
}

/// The body regions are there, each a node with a mesh skinned to the one skin.
#[test]
fn the_body_regions_are_skinned_meshes() {
    let r = read();
    for region in REGIONS {
        let found = r
            .meshes
            .iter()
            .find(|(name, _, _)| name == region)
            .unwrap_or_else(|| panic!("no region `{region}`"));
        assert!(found.1, "`{region}` has a mesh");
        assert_eq!(found.2, Some(0), "`{region}` is skinned to the skin");
    }
}

/// The stance clips are all there, and the stance pose holds the simulation's ladder: at
/// every notch, upright and at a full lean either way, the head ends within the warning of
/// `stance_report` of where the simulation says it is.
#[test]
fn the_stance_pose_holds_at_every_notch() {
    let r = read();
    let sk = stance_skeleton(&r);
    let clips = StanceClips::from_clips(&sk.rig, &r.clips, &[]);
    assert_eq!(
        clips.missing(),
        &[] as &[&str],
        "the body has every stance clip"
    );
    for name in [POSE_STAND, POSE_CROUCH, POSE_PRONE, POSE_PRONE_FLAT] {
        assert!(r.clips.iter().any(|c| c.name == name), "no clip `{name}`");
    }
    let c = Character::default();
    let mut motions = Vec::new();
    for &upright in &NOTCHES {
        for lean in [-1.0, 0.0, 1.0] {
            motions.push(motion(
                &Posture {
                    upright,
                    lean,
                    ..Posture::default()
                },
                &c,
            ));
        }
    }
    for m in &motions {
        let pose = sk.stance(&clips, m);
        println!(
            "upright {:.2} lean {:+.0}: head {:.3} m, eye {:.3} m, feet {:?}",
            m.upright,
            m.lean,
            pose.report.head_miss_m,
            pose.report.eye_miss_m,
            pose.report.foot_miss_m
        );
        assert!(
            pose.palette(&sk).iter().all(|p| p.is_finite()),
            "a finite palette at upright {}",
            m.upright
        );
    }
    let said = sk.stance_report(&clips, &motions);
    assert!(said.is_empty(), "{}", said.join("\n"));
}

/// Where a joint stands at rest in a read body, by name.
fn rest_places(r: &Read) -> Vec<(String, Vec3)> {
    let space = r.rig.rest_space();
    r.skin
        .joints
        .iter()
        .map(|&node| {
            let at = space[node].transform_point3(Vec3::ZERO);
            (r.names[node].clone(), at)
        })
        .collect()
}

/// The mannequin stands where the base body stood: every canonical joint within a centimetre
/// of its place in the body it replaces (they are the table's `rest`, read from that body).
/// The largest deviation is printed.
#[test]
fn the_mannequin_stands_where_the_base_body_stood() {
    let mannequin = read();
    let base = read_model(&read_file(BASE_BODY));
    let theirs = rest_places(&base);
    let mut worst = 0.0f32;
    let mut worst_joint = "";
    for (name, at) in rest_places(&mannequin) {
        let (other, there) = theirs
            .iter()
            .find(|(n, _)| n == &name)
            .unwrap_or_else(|| panic!("the base body has no joint `{name}`"));
        let off = at.distance(*there);
        if off > worst {
            worst = off;
            worst_joint = other;
        }
    }
    assert_eq!(
        rest_places(&mannequin).len(),
        theirs.len(),
        "as many joints"
    );
    println!(
        "the mannequin's joints stand at most {worst:.6} m from the base body's (`{worst_joint}`)"
    );
    assert!(worst < 0.01, "joint `{worst_joint}` moved {worst:.4} m");
}

/// The committed file is what the script makes: where `GAMECRAFT_BLENDER` names a Blender
/// binary (5.2 LTS), the script runs headless into a temporary file and its bytes are the
/// committed file's. Elsewhere, and so in CI, the test says it skips.
#[test]
fn the_committed_file_is_what_the_script_makes() {
    let Some(blender) = std::env::var("GAMECRAFT_BLENDER")
        .ok()
        .filter(|s| !s.is_empty())
    else {
        println!("skipping: GAMECRAFT_BLENDER names no Blender binary to run {SCRIPT} with");
        return;
    };
    let out = std::env::temp_dir().join(format!("gamecraft-mannequin-{}.glb", std::process::id()));
    let status = Command::new(&blender)
        .current_dir(repo())
        .args([
            "-b",
            "--factory-startup",
            "--python-exit-code",
            "1",
            "--python",
            SCRIPT,
            "--",
            "--out",
        ])
        .arg(&out)
        .status()
        .unwrap_or_else(|e| panic!("{blender}: {e}"));
    assert!(status.success(), "{blender} exited with {status}");
    let made = std::fs::read(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    let _ = std::fs::remove_file(&out);
    let committed = body();
    let first = made
        .iter()
        .zip(&committed)
        .position(|(a, b)| a != b)
        .unwrap_or(made.len().min(committed.len()));
    assert!(
        made == committed,
        "the script makes {} bytes, the committed file is {}: they first differ at byte {first}; \
         rerun `{blender} -b --factory-startup --python-exit-code 1 --python {SCRIPT} -- --out {MANNEQUIN}`",
        made.len(),
        committed.len()
    );
    println!(
        "the script makes the committed {MANNEQUIN}: {} bytes, byte for byte",
        committed.len()
    );
}
