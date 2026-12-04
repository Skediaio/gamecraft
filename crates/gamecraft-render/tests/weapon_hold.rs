//! The weapon pose on the CPU (`docs/design/characters.md`, *The weapon pose*): a mannequin
//! with the example weapon in its right hand, in every stance, at the hip and aimed. The
//! numbers a machine can check: the right hand's `socket_hand_r` on the weapon's
//! `socket_grip_r`, the left palm on `socket_handguard`, the bore on the aim's pitch, the
//! weapon clear of the torso at the hip, nothing not finite, the same bits twice. The
//! pictures are `tests/pose_gear.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::hold::{
    Down, HoldKit, HoldReport, LOWERED_CROUCHED_DEG, LOWERED_PITCH_DEG, LOWERED_YAW_DEG,
    RUN_PITCH_DEG, RUN_YAW_DEG, Reload,
};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, StancePose};
use gamecraft_render::reload::{AT_POUCH, HANDLE_PULL_M, MAGAZINE_HOLD_M, MAGAZINE_OUT_M, PULLED};
use gamecraft_render::rig::{BodyMotion, CharacterRig};
use gamecraft_world::{Character, Socket};
use glam::{Mat4, Quat, Vec3};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = repo().join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The two models and what the renderer would know of their sockets.
struct Scene {
    body: ModelData,
    weapon: ModelData,
    body_sockets: BTreeMap<String, Socket>,
    weapon_sockets: BTreeMap<String, Socket>,
}

fn scene() -> Scene {
    let body_bytes = read("examples/characters/mannequin.glb");
    let weapon_bytes = read("examples/models/example-weapon.glb");
    let sockets = |bytes: &[u8]| {
        gamecraft_project::inspect(bytes, &|_: &str| None)
            .unwrap()
            .sockets
            .clone()
    };
    Scene {
        body: model::parse(&body_bytes, &|_: &str| None).unwrap(),
        weapon: model::parse(&weapon_bytes, &|_: &str| None).unwrap(),
        body_sockets: sockets(&body_bytes),
        weapon_sockets: sockets(&weapon_bytes),
    }
}

fn frame(s: &Socket) -> Mat4 {
    let q = s.rotation.map(|v| v as f32);
    let p = s.position.map(|v| v as f32);
    Mat4::from_rotation_translation(
        Quat::from_xyzw(q[0], q[1], q[2], q[3]),
        Vec3::new(p[0], p[1], p[2]),
    )
}

fn local(s: &Socket) -> Mat4 {
    let q = s.local.rotation.map(|v| v as f32);
    let p = s.local.position.map(|v| v as f32);
    Mat4::from_rotation_translation(
        Quat::from_xyzw(q[0], q[1], q[2], q[3]),
        Vec3::new(p[0], p[1], p[2]),
    )
}

impl Scene {
    fn rig(&self) -> &CharacterRig {
        self.body.rig.as_ref().expect("the mannequin has a rig")
    }

    /// The kit the renderer builds: the weapon mounted on `socket_hand_r` as a slot's model is.
    fn kit(&self, handguard: bool) -> HoldKit {
        let rig = self.rig();
        let hand = rig
            .skeleton
            .node(rig.skeleton.joint("hand_r"))
            .expect("hand_r");
        let rest = rig.skeleton.rig.rest_space()[hand];
        let grip = frame(&self.weapon_sockets["grip_r"]);
        let rel = frame(&self.body_sockets["hand_r"]);
        let sight = self.weapon_sockets["sight"].position.map(|v| v as f32);
        HoldKit {
            in_hand: rest.inverse() * rel * grip.inverse(),
            grip,
            handguard: handguard.then(|| frame(&self.weapon_sockets["handguard"])),
            left_socket: local(&self.body_sockets["hand_l"]),
            sight: Vec3::from(sight),
            eye_relief_m: 0.2,
            well: self.weapon_sockets.get("magazine_well").map(frame),
            handle: self.weapon_sockets.get("charging_handle").map(frame),
        }
    }

    /// The stance pose of a body in `upright` looking `pitch_deg` up and `yaw_deg` to the left.
    fn stance(
        &self,
        upright: f32,
        pitch_deg: f32,
        yaw_deg: f32,
        lean: f32,
    ) -> (StancePose, Motion) {
        let body = BodyMotion {
            upright,
            lean,
            head_pitch_deg: pitch_deg,
            head_yaw_deg: yaw_deg,
            ..BodyMotion::default()
        };
        let motion = body.motion(&Character::default(), 0.0);
        let rig = self.rig();
        (rig.skeleton.stance(&rig.stance, &motion), motion)
    }

    /// Where the weapon is, in the rig's axes, after the pose.
    fn weapon_frame(&self, drawn: &StancePose, kit: &HoldKit) -> Mat4 {
        let sk = &self.rig().skeleton;
        let hand = sk.node(sk.joint("hand_r")).unwrap();
        sk.rig.space(&drawn.pose.locals)[hand] * kit.in_hand
    }

    /// Where a joint's socket is, in the rig's axes.
    fn socket_at(&self, drawn: &StancePose, joint: &str, socket: &str) -> Vec3 {
        let sk = &self.rig().skeleton;
        let node = sk.node(sk.joint(joint)).unwrap();
        (sk.rig.space(&drawn.pose.locals)[node] * local(&self.body_sockets[socket]))
            .w_axis
            .truncate()
    }
}

/// Every stance of the mannequin, as its upright share.
const STANCES: [(&str, f32); 3] = [("standing", 1.0), ("crouched", 0.55), ("prone", 0.2)];

fn hold(
    scene: &Scene,
    upright: f32,
    pitch: f32,
    aim: f32,
    handguard: bool,
) -> (StancePose, Motion, HoldKit, HoldReport) {
    let (mut drawn, motion) = scene.stance(upright, pitch, 0.0, 0.0);
    let kit = scene.kit(handguard);
    let report = scene
        .rig()
        .skeleton
        .hold(&mut drawn, &motion, &kit, aim, None, Down::UP)
        .expect("the mannequin holds a weapon");
    (drawn, motion, kit, report)
}

/// The right hand holds the weapon by its grip, at the hip and aimed, in every stance: the
/// hand's `socket_hand_r` is on the weapon's `socket_grip_r` to a few millimetres.
#[test]
fn the_right_fist_is_on_the_grip() {
    let scene = scene();
    for (name, upright) in STANCES {
        for aim in [0.0, 1.0] {
            let (drawn, _, kit, report) = hold(&scene, upright, 0.0, aim, true);
            let fist = scene.socket_at(&drawn, "hand_r", "hand_r");
            let grip = (scene.weapon_frame(&drawn, &kit) * kit.grip)
                .w_axis
                .truncate();
            let miss = (fist - grip).length();
            println!(
                "{name} aim {aim}: fist {fist:?} grip {grip:?} miss {miss:.5} m, reach miss {:.5} m",
                report.right_miss_m
            );
            assert!(miss < 0.003, "{name} aim {aim}: {miss} m");
            assert!(
                report.right_miss_m < 0.003,
                "{name} aim {aim}: the right arm reaches the grip: {} m",
                report.right_miss_m
            );
        }
    }
}

/// The left palm is on the handguard within a centimetre whenever the arm reaches it, and
/// the arm reaches it in every stance, aimed and at the hip.
#[test]
fn the_left_palm_cups_the_handguard() {
    let scene = scene();
    for (name, upright) in STANCES {
        for aim in [0.0, 1.0] {
            let (drawn, _, kit, report) = hold(&scene, upright, 0.0, aim, true);
            let palm = scene.socket_at(&drawn, "hand_l", "hand_l");
            let target = (scene.weapon_frame(&drawn, &kit) * kit.handguard.unwrap())
                .w_axis
                .truncate();
            let miss = (palm - target).length();
            println!(
                "{name} aim {aim}: palm miss {miss:.4} m, reached {}, relief {:.2} m",
                report.left_reached, report.relief_m
            );
            assert!(report.supported);
            // Within a centimetre where the arm reaches; prone the arm is short of the
            // handguard at the nearest eye relief that keeps the weapon off the head, and
            // says so (`left_reached` false) within 3 cm.
            if report.left_reached {
                assert!(miss < 0.01, "{name} aim {aim}: {miss} m");
            } else {
                assert!(miss < 0.03, "{name} aim {aim}: fallback {miss} m");
            }
        }
    }
}

/// The weapon's bore follows the simulation's aim pitch to within a degree when aimed, in
/// every stance.
#[test]
fn the_bore_follows_the_aim_pitch() {
    let scene = scene();
    for (name, upright) in STANCES {
        for pitch in [-30.0f32, 0.0, 20.0, 45.0] {
            let (drawn, _, kit, _) = hold(&scene, upright, pitch, 1.0, true);
            let bore = scene
                .weapon_frame(&drawn, &kit)
                .transform_vector3(Vec3::NEG_Z)
                .normalize();
            let found = bore.y.asin().to_degrees();
            println!("{name} pitch {pitch}: bore at {found:.2} degrees, {bore:?}");
            assert!(
                (found - pitch).abs() < 1.0,
                "{name} pitch {pitch}: the bore is at {found}"
            );
        }
    }
}

/// The bore follows the aim's yaw within the body's turn, and the weapon's sight is on the
/// line of the eye: the eye is behind the sight along the bore, within a centimetre of its
/// line, when aimed (the arm reached the sight).
#[test]
fn the_sight_is_at_the_eye_when_aimed() {
    let scene = scene();
    for (name, upright) in STANCES {
        for (pitch, yaw) in [(0.0f32, 0.0f32), (15.0, 0.0), (0.0, 30.0)] {
            let (mut drawn, motion) = scene.stance(upright, pitch, yaw, 0.0);
            let kit = scene.kit(true);
            scene
                .rig()
                .skeleton
                .hold(&mut drawn, &motion, &kit, 1.0, None, Down::UP)
                .unwrap();
            let w = scene.weapon_frame(&drawn, &kit);
            let sight = w.transform_point3(kit.sight);
            let bore = w.transform_vector3(Vec3::NEG_Z).normalize();
            let sk = &scene.rig().skeleton;
            let eye_node = sk.node(sk.roles.eye).unwrap();
            let eye = sk.rig.space(&drawn.pose.locals)[eye_node].w_axis.truncate();
            let off = sight - eye;
            let across = (off - bore * off.dot(bore)).length();
            println!(
                "{name} pitch {pitch} yaw {yaw}: sight {:.3} m ahead of the eye, {across:.4} m off its line",
                off.dot(bore)
            );
            assert!(off.dot(bore) > 0.0, "{name}: the sight is ahead of the eye");
            assert!(across < 0.02, "{name} pitch {pitch} yaw {yaw}: {across} m");
        }
    }
}

/// Whether `p` is inside a closed mesh, by the parity of the crossings of a ray from it.
fn inside(tris: &[[Vec3; 3]], p: Vec3) -> bool {
    let dir = Vec3::new(0.31, 0.83, 0.47).normalize();
    let mut crossings = 0;
    for [a, b, c] in tris {
        let (e1, e2) = (*b - *a, *c - *a);
        let h = dir.cross(e2);
        let det = e1.dot(h);
        if det.abs() < 1e-9 {
            continue;
        }
        let f = 1.0 / det;
        let s = p - *a;
        let u = f * s.dot(h);
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = s.cross(e1);
        let v = f * dir.dot(q);
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        if f * e2.dot(q) > 1e-6 {
            crossings += 1;
        }
    }
    crossings % 2 == 1
}

/// The posed triangles of the mannequin whose three corners are weighted most to the joints
/// of the torso region (`body_torso`: `spine_01` to `spine_05`, the clavicles).
fn torso(scene: &Scene, drawn: &StancePose) -> Vec<[Vec3; 3]> {
    let sk = &scene.rig().skeleton;
    let prim = &scene.body.prims[0];
    let is_torso = |j: u16| {
        let n = &sk.joints[usize::from(j)].name;
        n.starts_with("spine_") || n.starts_with("clavicle_")
    };
    let heaviest = |v: usize| prim.joints[v][0];
    let globals = sk.globals(&drawn.pose);
    let at = |v: usize| {
        let influences: Vec<(usize, f32)> = prim.joints[v]
            .iter()
            .zip(prim.weights[v])
            .map(|(&j, w)| (usize::from(j), w))
            .collect();
        sk.skin_point(
            &globals,
            Mat4::IDENTITY,
            &influences,
            Vec3::from(prim.positions[v]),
        )
    };
    prim.indices
        .chunks(3)
        .filter_map(|t| {
            let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
            (is_torso(heaviest(a)) && is_torso(heaviest(b)) && is_torso(heaviest(c)))
                .then(|| [at(a), at(b), at(c)])
        })
        .collect()
}

/// The posed triangles of the mannequin except its arms and hands (which wrap the weapon's
/// grip): a closed enough mesh that the parity of [`inside`] is right for a point under the
/// chest's open bottom too (the torso region alone is open there).
fn body_mesh(scene: &Scene, drawn: &StancePose) -> Vec<[Vec3; 3]> {
    let sk = &scene.rig().skeleton;
    let globals = sk.globals(&drawn.pose);
    let is_arm = |j: u16| {
        let n = &sk.joints[usize::from(j)].name;
        n.starts_with("upperarm_")
            || n.starts_with("lowerarm_")
            || n.starts_with("hand_")
            || ["thumb", "index", "middle", "ring", "pinky"]
                .iter()
                .any(|f| n.starts_with(f))
    };
    scene
        .body
        .prims
        .iter()
        .flat_map(|prim| {
            let heaviest = |v: usize| prim.joints[v][0];
            let at = |v: usize| {
                let influences: Vec<(usize, f32)> = prim.joints[v]
                    .iter()
                    .zip(prim.weights[v])
                    .map(|(&j, w)| (usize::from(j), w))
                    .collect();
                sk.skin_point(
                    &globals,
                    Mat4::IDENTITY,
                    &influences,
                    Vec3::from(prim.positions[v]),
                )
            };
            prim.indices
                .chunks(3)
                .filter(|t| {
                    !is_arm(heaviest(t[0] as usize))
                        && !is_arm(heaviest(t[1] as usize))
                        && !is_arm(heaviest(t[2] as usize))
                })
                .map(move |t| [at(t[0] as usize), at(t[1] as usize), at(t[2] as usize)])
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The points of the weapon's boxes: every vertex and the middle of every edge, in the rig's
/// axes.
fn weapon_points(scene: &Scene, w: Mat4) -> Vec<Vec3> {
    let mut out = Vec::new();
    for prim in &scene.weapon.prims {
        let v = |i: u32| Vec3::from(prim.positions[i as usize]);
        for t in prim.indices.chunks(3) {
            let (a, b, c) = (v(t[0]), v(t[1]), v(t[2]));
            for p in [a, b, c, (a + b) * 0.5, (b + c) * 0.5, (c + a) * 0.5] {
                out.push(w.transform_point3(p));
            }
        }
    }
    out
}

/// At the hip no vertex of the weapon is inside the torso, standing and crouched.
#[test]
fn the_weapon_at_the_hip_is_clear_of_the_torso() {
    let scene = scene();
    for (name, upright) in &STANCES[..2] {
        let (drawn, _, kit, _) = hold(&scene, *upright, 0.0, 0.0, true);
        let tris = torso(&scene, &drawn);
        assert!(tris.len() > 500, "{} torso triangles", tris.len());
        let points = weapon_points(&scene, scene.weapon_frame(&drawn, &kit));
        let bad: Vec<&Vec3> = points.iter().filter(|p| inside(&tris, **p)).collect();
        println!(
            "{name}: {} of {} points inside the torso",
            bad.len(),
            points.len()
        );
        assert!(
            bad.is_empty(),
            "{name}: inside the torso: {:?}",
            &bad[..bad.len().min(5)]
        );
    }
}

/// A weapon with no handguard is held in the right hand only: the left arm stays as it was.
#[test]
fn without_a_handguard_the_weapon_is_held_in_the_right_hand_only() {
    let scene = scene();
    let (before, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
    let (drawn, _, _, report) = hold(&scene, 1.0, 0.0, 0.0, false);
    assert!(!report.supported);
    let sk = &scene.rig().skeleton;
    let left = sk.node(sk.joint("lowerarm_l")).unwrap();
    // The spine turns and moves the shoulder, but the elbow keeps its own local pose.
    assert_eq!(
        drawn.pose.locals[left].rotation, before.pose.locals[left].rotation,
        "the left forearm is as the clip had it"
    );
    let _ = motion;
}

/// The fingers close on the grip: the right hand's finger joints turn from their rest, the
/// left hand's too when it holds the handguard.
#[test]
fn the_fingers_close() {
    let scene = scene();
    let (drawn, _, _, _) = hold(&scene, 1.0, 0.0, 1.0, true);
    let sk = &scene.rig().skeleton;
    for name in [
        "index_02_r",
        "middle_01_r",
        "pinky_03_r",
        "thumb_02_r",
        "middle_02_l",
    ] {
        let node = sk.node(sk.joint(name)).unwrap();
        let q = Quat::from_array(drawn.pose.locals[node].rotation);
        let angle = q.angle_between(Quat::IDENTITY).to_degrees();
        println!("{name}: curled {angle:.1} degrees");
        assert!(angle > 10.0, "{name}: {angle}");
    }
}

/// The same inputs give the same bits, and hostile numbers give no non-finite matrix.
#[test]
fn the_pose_is_deterministic_and_safe() {
    let scene = scene();
    let (a, ..) = hold(&scene, 0.55, 12.0, 1.0, true);
    let (b, ..) = hold(&scene, 0.55, 12.0, 1.0, true);
    assert_eq!(a.pose, b.pose);
    for (pitch, yaw, aim) in [
        (f32::NAN, 0.0, 1.0),
        (0.0, f32::INFINITY, 1.0),
        (1e30, -1e30, f32::NAN),
        (0.0, 0.0, -5.0),
    ] {
        let (mut drawn, motion) = scene.stance(1.0, pitch, yaw, 0.0);
        let kit = scene.kit(true);
        let sk = &scene.rig().skeleton;
        let _ = sk.hold(&mut drawn, &motion, &kit, aim, None, Down::UP);
        assert!(
            sk.rig
                .space(&drawn.pose.locals)
                .iter()
                .all(|m| m.is_finite()),
            "{pitch} {yaw} {aim}"
        );
    }
    // A kit with a degenerate frame is refused or finite, never a panic.
    let mut kit = scene.kit(true);
    kit.in_hand = Mat4::ZERO;
    let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
    let _ = scene
        .rig()
        .skeleton
        .hold(&mut drawn, &motion, &kit, 1.0, None, Down::UP);
}

/// The pose of a body holding `kit` while its weapon reloads at `done` (empty or not): what
/// the pose did, where the weapon is, and the support hand's palm in the weapon's own axes.
fn reloading(scene: &Scene, kit: &HoldKit, done: f32, empty: bool) -> (HoldReport, Mat4, Vec3) {
    let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
    let report = scene
        .rig()
        .skeleton
        .hold(
            &mut drawn,
            &motion,
            kit,
            0.0,
            Some(Reload { done, empty }),
            Down::UP,
        )
        .expect("the mannequin holds a weapon");
    let weapon = scene.weapon_frame(&drawn, kit);
    let palm = scene.socket_at(&drawn, "hand_l", "hand_l");
    (report, weapon, weapon.inverse().transform_point3(palm))
}

/// A reload under way (`docs/design/held-weapon.md`, *A visible reload*): the weapon is
/// tilted and brought in while the reload is, the support hand is at the magazine well
/// halfway through (it reaches), and away with the magazine at the pouch during the swap; the
/// right fist keeps the grip throughout.
#[test]
fn the_support_hand_plays_the_reload_over_the_phase() {
    let scene = scene();
    let kit = scene.kit(true);
    let well = kit
        .well
        .expect("the example weapon has a magazine well socket");
    let played = |done: f32, empty: bool| {
        let (report, weapon, palm_in_weapon) = reloading(&scene, &kit, done, empty);
        let palm = weapon.transform_point3(palm_in_weapon);
        (report, weapon, palm)
    };
    let (level, palm_guard) = {
        let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
        scene
            .rig()
            .skeleton
            .hold(&mut drawn, &motion, &kit, 0.0, None, Down::UP)
            .unwrap();
        (
            scene.weapon_frame(&drawn, &kit),
            scene.socket_at(&drawn, "hand_l", "hand_l"),
        )
    };
    // The start and the end are the hold as it was.
    for done in [0.0, 1.0] {
        let (report, weapon, palm) = played(done, false);
        assert!(report.right_miss_m < 1e-6, "{done}");
        assert!((palm - palm_guard).length() < 1e-4, "{done}: {palm}");
        assert!((weapon.w_axis.truncate() - level.w_axis.truncate()).length() < 1e-4);
    }
    // Halfway: the hand is back at the well with the new magazine, as far out as it was drawn.
    let (report, weapon, palm) = played(0.5, false);
    assert!(report.right_miss_m < 1e-6, "the right fist keeps the grip");
    assert!(
        report.left_reached,
        "the support hand reaches the magazine: {}",
        report.left_miss_m
    );
    let wanted = weapon.transform_point3(
        well.w_axis.truncate() + Vec3::new(0.0, -(MAGAZINE_OUT_M + MAGAZINE_HOLD_M), 0.0),
    );
    assert!(
        (palm - wanted).length() < 0.01,
        "the palm is at the magazine: {palm} against {wanted}"
    );
    assert!(
        (weapon.w_axis.truncate() - level.w_axis.truncate()).length() > 0.05,
        "brought in"
    );
    // The weapon is tilted: its bore is off the level hold's by the tilt's angle.
    let bore = |w: Mat4| w.transform_vector3(Vec3::NEG_Z).normalize();
    let angle = bore(weapon)
        .dot(bore(level))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees();
    assert!((25.0..60.0).contains(&angle), "tilted by {angle} degrees");
    // At the pouch: the hand and the magazine are away from the well.
    let (report, weapon, palm) = played(AT_POUCH, false);
    assert!(report.left_reached, "{}", report.left_miss_m);
    let at_well = weapon.transform_point3(well.w_axis.truncate());
    assert!(
        (palm - at_well).length() > MAGAZINE_OUT_M + 0.05,
        "away: {}",
        (palm - at_well).length()
    );
}

/// A weapon that ran empty is charged: with a socket for its charging handle, the support
/// hand is on it, as far back as it is pulled, towards the end of the reload; a weapon
/// without the socket keeps the hand on the handguard there.
#[test]
fn an_empty_weapon_has_its_charging_handle_pulled_by_hand() {
    let mut scene = scene();
    let handle = Socket {
        position: [-0.02, 0.155, -0.045],
        rotation: [0.0, 0.0, 0.0, 1.0],
        joint: None,
        local: gamecraft_world::attachments::LocalFrame {
            position: [-0.02, 0.155, -0.045],
            rotation: [0.0, 0.0, 0.0, 1.0],
        },
        hides: Vec::new(),
        covers: Vec::new(),
    };
    scene
        .weapon_sockets
        .insert("charging_handle".into(), handle);
    let kit = scene.kit(true);
    let handle = kit.handle.expect("the handle's socket");
    let (report, _, palm) = reloading(&scene, &kit, PULLED, true);
    assert!(report.left_reached, "{}", report.left_miss_m);
    let wanted = handle.w_axis.truncate() + Vec3::new(0.0, 0.0, HANDLE_PULL_M);
    assert!(
        (palm - wanted).length() < 0.05,
        "the hand is on the handle: {palm} against {wanted}"
    );
    // Not empty: the hand is back on the handguard there.
    let on_guard = kit.handguard.unwrap().w_axis.truncate();
    let (_, _, palm) = reloading(&scene, &kit, PULLED, false);
    assert!(
        (palm - on_guard).length() < 0.02,
        "not empty: on the handguard: {palm} against {on_guard}"
    );
    // Without the socket: the handguard, empty or not.
    scene.weapon_sockets.remove("charging_handle");
    let kit = scene.kit(true);
    assert!(kit.handle.is_none());
    for empty in [true, false] {
        let (report, _, palm) = reloading(&scene, &kit, PULLED, empty);
        assert!(
            report.supported && report.left_reached,
            "{empty}: {}",
            report.left_miss_m
        );
        assert!(
            (palm - on_guard).length() < 0.02,
            "{empty}: {palm} against {on_guard}"
        );
    }
}

/// The weapon pose changes nothing the simulation has: a pose is a function of the posture
/// alone, and the pose before it is not touched (`drawn` of a character that holds nothing
/// is the stance pose as it always was).
#[test]
fn the_pose_before_is_untouched_without_a_hold() {
    let scene = scene();
    let (a, _) = scene.stance(1.0, 5.0, 3.0, 0.2);
    let (b, _) = scene.stance(1.0, 5.0, 3.0, 0.2);
    assert_eq!(a.pose, b.pose);
}

/// The pose of a body holding `kit` with its weapon `down`, aimed `aim`: what the pose did
/// and where the weapon is.
fn held_down(
    scene: &Scene,
    kit: &HoldKit,
    upright: f32,
    aim: f32,
    down: Down,
) -> (HoldReport, StancePose) {
    let (mut drawn, motion) = scene.stance(upright, 0.0, 0.0, 0.0);
    let report = scene
        .rig()
        .skeleton
        .hold(&mut drawn, &motion, kit, aim, None, down)
        .expect("the mannequin holds a weapon");
    (report, drawn)
}

/// Where the bore points, degrees: its pitch (negative below level) and its yaw to the left
/// (positive left).
fn bore_of(w: Mat4) -> (f32, f32) {
    let b = w.transform_vector3(Vec3::NEG_Z).normalize();
    (b.y.asin().to_degrees(), (-b.x).atan2(-b.z).to_degrees())
}

/// Lowered on a toggle: the weapon is low against the chest with its muzzle down, further
/// down and nearer the middle than the low ready, off the sights whatever the aim says, by
/// halves over the way, clear of the torso, and never when the body lies
/// (`docs/design/held-weapon.md`, *Lowered on a toggle*).
#[test]
fn a_lowered_weapon_is_low_against_the_chest_and_its_muzzle_down() {
    let scene = scene();
    let kit = scene.kit(true);
    let (low, low_drawn) = held_down(&scene, &kit, 1.0, 0.0, Down::UP);
    assert_eq!(low.aim, 0.0);
    let low_at = scene.weapon_frame(&low_drawn, &kit).w_axis.truncate();
    let (low_pitch, low_yaw) = bore_of(scene.weapon_frame(&low_drawn, &kit));
    let (report, drawn) = held_down(
        &scene,
        &kit,
        1.0,
        1.0,
        Down {
            lowered: 1.0,
            run: 0.0,
        },
    );
    assert_eq!(report.aim, 0.0, "off the sights though the aim is on");
    assert_eq!(report.down.lowered, 1.0);
    assert!(report.supported && report.left_reached, "{report:?}");
    let w = scene.weapon_frame(&drawn, &kit);
    let at = w.w_axis.truncate();
    let (pitch, yaw) = bore_of(w);
    assert!(
        (pitch - LOWERED_PITCH_DEG).abs() < 2.0 && (yaw - LOWERED_YAW_DEG).abs() < 2.0,
        "the muzzle is {pitch} degrees from level and {yaw} across"
    );
    println!(
        "lowered: grip {at}, muzzle {pitch} down, {yaw} across; low ready {low_at}, {low_pitch}, {low_yaw}"
    );
    assert!(
        pitch < low_pitch - 20.0,
        "lower than the low ready ({low_pitch}): {pitch}"
    );
    assert!(
        yaw > low_yaw + 5.0,
        "more across than the low ready ({low_yaw}): {yaw}"
    );
    assert!(
        at.z < low_at.z - 0.02 && at.x < low_at.x,
        "in front of the chest, in from the low ready ({low_at}): {at}"
    );
    // The right fist stays on the grip and the left on the handguard.
    assert!(
        report.right_miss_m < 1e-3 && report.left_miss_m < 0.05,
        "{report:?}"
    );
    // Half way is half of each.
    let (_, half) = held_down(
        &scene,
        &kit,
        1.0,
        0.0,
        Down {
            lowered: 0.5,
            run: 0.0,
        },
    );
    let half_w = scene.weapon_frame(&half, &kit);
    let (half_pitch, _) = bore_of(half_w);
    let mid = low_at.lerp(at, 0.5);
    assert!(
        (half_w.w_axis.truncate() - mid).length() < 0.02,
        "half way: {} against {mid}",
        half_w.w_axis.truncate()
    );
    assert!(
        (half_pitch - (low_pitch + pitch) * 0.5).abs() < 3.0,
        "{half_pitch}"
    );
    // Clear of the torso, standing and crouched; crouched, the muzzle is less steep.
    for (name, upright) in &STANCES[..2] {
        let (report, drawn) = held_down(
            &scene,
            &kit,
            *upright,
            0.0,
            Down {
                lowered: 1.0,
                run: 0.0,
            },
        );
        let (c_pitch, c_yaw) = bore_of(scene.weapon_frame(&drawn, &kit));
        let standing = ((upright - 0.55) / 0.45).clamp(0.0, 1.0);
        let expected =
            LOWERED_CROUCHED_DEG[0] + (LOWERED_PITCH_DEG - LOWERED_CROUCHED_DEG[0]) * standing;
        assert!(
            (c_pitch - expected).abs() < 2.0,
            "{name}: {c_pitch} against {expected}"
        );
        let expected_yaw =
            LOWERED_CROUCHED_DEG[1] + (LOWERED_YAW_DEG - LOWERED_CROUCHED_DEG[1]) * standing;
        assert!(
            (c_yaw - expected_yaw).abs() < 2.0,
            "{name}: {c_yaw} against {expected_yaw}"
        );
        println!("{name} lowered: {report:?}");
        assert!(
            report.left_reached || report.left_miss_m < 0.08,
            "{name}: the support hand near the handguard: {report:?}"
        );
        let tris = body_mesh(&scene, &drawn);
        let points = weapon_points(&scene, scene.weapon_frame(&drawn, &kit));
        let bad: Vec<&Vec3> = points.iter().filter(|p| inside(&tris, **p)).collect();
        println!(
            "{name} lowered: {} of {} points inside the torso",
            bad.len(),
            points.len()
        );
        assert!(
            bad.is_empty(),
            "{name}: lowered, inside the torso: {:?}",
            &bad[..bad.len().min(5)]
        );
    }
    // A body that lies is never down: prone, the weapon is aimed as it always is.
    let (prone, _) = held_down(
        &scene,
        &kit,
        0.2,
        0.0,
        Down {
            lowered: 1.0,
            run: 1.0,
        },
    );
    assert!(
        (prone.aim - 1.0).abs() < 1e-5,
        "prone, the weapon is aimed, lowered or not"
    );
    assert_eq!(prone.down.lowered, 1.0, "what was handed over is said back");
}

/// The run's pose: low and across the chest, the muzzle down, the support hand on the
/// handguard (`docs/design/held-weapon.md`, *The run pose*).
#[test]
fn a_running_character_carries_its_weapon_low_and_across() {
    let scene = scene();
    let kit = scene.kit(true);
    let (low, low_drawn) = held_down(&scene, &kit, 1.0, 0.0, Down::UP);
    let _ = low;
    let low_at = scene.weapon_frame(&low_drawn, &kit).w_axis.truncate();
    let (report, drawn) = held_down(
        &scene,
        &kit,
        1.0,
        1.0,
        Down {
            lowered: 0.0,
            run: 1.0,
        },
    );
    assert_eq!(report.aim, 0.0, "off the sights though the aim is on");
    assert_eq!(report.down.run, 1.0);
    assert!(report.supported && report.left_reached, "{report:?}");
    let w = scene.weapon_frame(&drawn, &kit);
    let at = w.w_axis.truncate();
    let (pitch, yaw) = bore_of(w);
    assert!(
        (pitch - RUN_PITCH_DEG).abs() < 2.5 && (yaw - RUN_YAW_DEG).abs() < 2.5,
        "the muzzle is {pitch} degrees from level and {yaw} across"
    );
    assert!(
        at.x < low_at.x - 0.08 && at.y < low_at.y - 0.06,
        "across, in front of the chest, lower than the low ready ({low_at}): {at}"
    );
    println!("running: grip {at}, muzzle {pitch} down, {yaw} across");
    assert!(
        report.right_miss_m < 1e-3 && report.left_miss_m < 0.05,
        "{report:?}"
    );
    // Both on: the run's pose is drawn.
    let (both, _) = held_down(
        &scene,
        &kit,
        1.0,
        0.0,
        Down {
            lowered: 1.0,
            run: 1.0,
        },
    );
    assert_eq!(
        both.down,
        Down {
            lowered: 1.0,
            run: 1.0
        }
    );
    // Clear of the torso, standing: only a standing body runs.
    for (name, upright) in &STANCES[..1] {
        let (_, drawn) = held_down(
            &scene,
            &kit,
            *upright,
            0.0,
            Down {
                lowered: 0.0,
                run: 1.0,
            },
        );
        let tris = body_mesh(&scene, &drawn);
        let points = weapon_points(&scene, scene.weapon_frame(&drawn, &kit));
        let bad: Vec<&Vec3> = points.iter().filter(|p| inside(&tris, **p)).collect();
        println!(
            "{name} running: {} of {} points inside the torso",
            bad.len(),
            points.len()
        );
        assert!(
            bad.is_empty(),
            "{name}: running, inside the torso: {:?}",
            &bad[..bad.len().min(5)]
        );
    }
    // Amounts that are not finite draw the weapon up.
    let (nan, _) = held_down(
        &scene,
        &kit,
        1.0,
        0.0,
        Down {
            lowered: f32::NAN,
            run: f32::NAN,
        },
    );
    assert!(nan.down.is_up());
}
