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

use gamecraft_render::held::{self, Held};
use gamecraft_render::hold::{HoldKit, HoldReport};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, StancePose};
use gamecraft_render::rig::{BodyMotion, CharacterRig};
use gamecraft_world::held::Hold;
use gamecraft_world::{Character, Socket};
use glam::{DVec3, Mat4, Quat, Vec3};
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

/// The rotation of a pose's matrix.
fn turn_of(m: Mat4) -> Quat {
    m.to_scale_rotation_translation().1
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
        self.weapon_kit(
            frame(&self.weapon_sockets["grip_r"]),
            handguard.then(|| frame(&self.weapon_sockets["handguard"])),
            Vec3::from(self.weapon_sockets["sight"].position.map(|v| v as f32)),
            // The stock's rear face: the rearmost vertex of the model, as the renderer reads
            // its box.
            self.weapon
                .prims
                .iter()
                .flat_map(|p| p.positions.iter().map(|v| v[2]))
                .fold(f32::NEG_INFINITY, f32::max),
        )
    }

    /// A kit for a weapon with its grip, handguard and sight frames in its own axes and its
    /// stock `behind` its origin: the renderer builds it the same way from a model's sockets
    /// and its box.
    fn weapon_kit(&self, grip: Mat4, handguard: Option<Mat4>, sight: Vec3, behind: f32) -> HoldKit {
        let rig = self.rig();
        let hand = rig
            .skeleton
            .node(rig.skeleton.joint("hand_r"))
            .expect("hand_r");
        let rest = rig.skeleton.rig.rest_space()[hand];
        let rel = frame(&self.body_sockets["hand_r"]);
        HoldKit {
            in_hand: rest.inverse() * rel * grip.inverse(),
            grip,
            handguard,
            left_socket: local(&self.body_sockets["hand_l"]),
            sight,
            eye_relief_m: 0.2,
            butt: Some(Vec3::new(0.0, 0.5 * sight.y, behind)),
        }
    }

    /// The shoulder pocket of the body in `drawn`: from the right shoulder joint, in the posed
    /// chest's axes ([`gamecraft_render::hold::POCKET_M`]).
    fn pocket(&self, drawn: &StancePose) -> Vec3 {
        let sk = &self.rig().skeleton;
        let g = sk.rig.space(&drawn.pose.locals);
        let rest = sk.rig.rest_space();
        let chest = sk.node(sk.roles.chest).expect("a chest");
        let upper = sk.node(sk.joint("upperarm_r")).expect("upperarm_r");
        let since_rest = turn_of(g[chest]) * turn_of(rest[chest]).inverse();
        let shoulder = g[upper].w_axis.truncate();
        let [right, up, forward] = gamecraft_render::hold::POCKET_M;
        shoulder + since_rest * Vec3::new(right, up, -forward)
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

    /// Where the first person's hold places the weapon for a body looking as `motion` says
    /// ([`held::root_frame`], at the simulation's eye, where the window's camera is), in the
    /// rig's axes, as the renderer hands it to `Skeleton::hold_given` (the world's frame
    /// undone by the fit).
    fn first_person_weapon(&self, motion: &Motion, aim: f64) -> Mat4 {
        let turn = Quat::from_rotation_y(motion.head_yaw_deg.to_radians())
            * Quat::from_rotation_x(motion.head_pitch_deg.to_radians());
        let forward = turn * Vec3::NEG_Z;
        let eye = motion.eye().as_dvec3();
        let frame = held::root_frame(
            eye,
            DVec3::new(
                f64::from(forward.x),
                f64::from(forward.y),
                f64::from(forward.z),
            ),
            Held { aim, ..Held::HIP },
            // Aimed on the weapon's own sight socket, as the renderer aims it (`sight_of`).
            &Hold {
                sight_m: self.weapon_sockets["sight"].position,
                ..Hold::default()
            },
        )
        .expect("finite numbers place the weapon");
        (self.stance_fit(motion).as_dmat4().inverse() * frame).as_mat4()
    }

    /// The fit of the stance pose of `motion` (before any weapon pose): what the rig's axes
    /// map by.
    fn stance_fit(&self, motion: &Motion) -> Mat4 {
        let rig = self.rig();
        rig.skeleton.stance(&rig.stance, motion).fit
    }

    /// The simulation's eye ([`Motion::eye`]): where the first person's camera is, in the
    /// model's frame after the fit.
    fn camera(motion: &Motion) -> DVec3 {
        motion.eye().as_dvec3()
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
        .hold(&mut drawn, &motion, &kit, aim)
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
/// line of the eye when aimed (the arm reached the sight): over the right eye, which is
/// [`WELD_EYE_ASIDE_M`] beside the `eyes` joint since the cheek weld (2026-12-04; before, the
/// sight was on the joint's own line).
#[test]
fn the_sight_is_at_the_eye_when_aimed() {
    let scene = scene();
    for (name, upright) in STANCES {
        for (pitch, yaw) in [(0.0f32, 0.0f32), (15.0, 0.0), (0.0, 30.0)] {
            let (mut drawn, motion) = scene.stance(upright, pitch, yaw, 0.0);
            let kit = scene.kit(true);
            let report = scene
                .rig()
                .skeleton
                .hold(&mut drawn, &motion, &kit, 1.0)
                .unwrap();
            let w = scene.weapon_frame(&drawn, &kit);
            let sight = w.transform_point3(kit.sight);
            let bore = w.transform_vector3(Vec3::NEG_Z).normalize();
            let sk = &scene.rig().skeleton;
            let eye_node = sk.node(sk.roles.eye).unwrap();
            let joint = sk.rig.space(&drawn.pose.locals)[eye_node].w_axis.truncate();
            // The right eye: the report's, a stated distance beside the joint along the head's
            // own right.
            let head = sk.node(sk.roles.head).unwrap();
            let head_right = sk.rig.space(&drawn.pose.locals)[head].x_axis.truncate();
            let aside = joint + head_right * gamecraft_render::hold::WELD_EYE_ASIDE_M;
            assert!(
                (report.eye - aside).length() < 1e-4,
                "{name}: the eye is not the right eye: {:?} vs {aside:?}",
                report.eye
            );
            let eye = report.eye;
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
        let _ = sk.hold(&mut drawn, &motion, &kit, aim);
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
    let _ = scene.rig().skeleton.hold(&mut drawn, &motion, &kit, 1.0);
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

/// The first person: the viewer's own body takes the pose of the weapon its hold places at
/// the simulation's eye (`Skeleton::hold_given`), at the hip, aimed and on the way up,
/// standing, its right eye on the camera (0.0000 m off, and the hands too, at every share).
/// Both hands are on it: the right `socket_hand_r` within 2 cm of the weapon's
/// `socket_grip_r`, the left within 2 cm of `socket_handguard`; the relief is the hold's own
/// (0.2 m aimed). The weapon is where the view placed it, in metres over the entity, whoever
/// moved.
#[test]
fn in_the_first_person_both_hands_are_on_the_weapon() {
    let scene = scene();
    for raised in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
        let kit = scene.kit(true);
        let aim = raised;
        let weapon = scene.first_person_weapon(&motion, f64::from(aim));
        // The weapon as the view drew it, over the entity: the fit before the pose.
        let view = drawn.fit.as_dmat4();
        let report = scene
            .rig()
            .skeleton
            .hold_given(
                &mut drawn,
                &motion,
                &kit,
                weapon,
                aim,
                Some(Scene::camera(&motion)),
            )
            .expect("the mannequin holds a weapon");
        let at = |rig: Vec3| drawn.fit.transform_point3(rig).as_dvec3();
        let fist = at(scene.socket_at(&drawn, "hand_r", "hand_r"));
        let grip = view.transform_point3((weapon * kit.grip).w_axis.truncate().as_dvec3());
        let right = (fist - grip).length();
        let palm = at(scene.socket_at(&drawn, "hand_l", "hand_l"));
        let guard = view.transform_point3(
            (weapon * kit.handguard.expect("a handguard"))
                .w_axis
                .truncate()
                .as_dvec3(),
        );
        let left = (palm - guard).length();
        println!(
            "first person raised {raised}: right {right:.4} m, left {left:.4} m, relief {:.3} m, reached {}, the body moved {:.3} m for its eye",
            report.relief_m, report.left_reached, report.eye_shift_m
        );
        assert!(
            right < 0.02,
            "raised {raised}: the fist is {right:.3} m off the grip"
        );
        assert!(
            left < 0.02,
            "raised {raised}: the palm is {left:.3} m off the handguard"
        );
        assert!(report.left_reached, "raised {raised}");
    }
}

/// Aimed in the first person the viewer's right eye is the camera (the simulation's eye): the
/// body is moved by what the two were apart, in every stance and whatever the look, and its
/// sight is the hold's relief ahead of that eye along the bore. At the hip nothing moves: the
/// pose is the one without a camera, and so it is for a camera further from the body's eye
/// than [`VIEW_EYE_MAX_M`] (not a view through its eyes).
#[test]
fn in_the_first_person_the_right_eye_is_the_camera() {
    use gamecraft_render::hold::VIEW_EYE_MAX_M;
    let scene = scene();
    for (name, upright) in STANCES {
        for (pitch, yaw) in [(0.0f32, 0.0f32), (15.0, 0.0), (0.0, 30.0), (-30.0, -45.0)] {
            let (mut drawn, motion) = scene.stance(upright, pitch, yaw, 0.0);
            let kit = scene.kit(true);
            let weapon = scene.first_person_weapon(&motion, 1.0);
            let view = drawn.fit.as_dmat4();
            let report = scene
                .rig()
                .skeleton
                .hold_given(
                    &mut drawn,
                    &motion,
                    &kit,
                    weapon,
                    1.0,
                    Some(Scene::camera(&motion)),
                )
                .expect("the mannequin holds a weapon");
            // The eye as the body is drawn, and the sight as the view drew it: over the entity.
            let eye = drawn.fit.transform_point3(report.eye).as_dvec3();
            let camera = Scene::camera(&motion);
            let off = (eye - camera).length();
            let sight = view.transform_point3(weapon.transform_point3(kit.sight).as_dvec3());
            let bore = weapon.transform_vector3(Vec3::NEG_Z).normalize().as_dvec3();
            let (across, ahead) = (
                (sight - camera).cross(bore).length(),
                (sight - camera).dot(bore),
            );
            println!(
                "{name} pitch {pitch} yaw {yaw}: the right eye is {off:.4} m from the camera; the sight {ahead:.3} m ahead of it, {across:.3} m across; the body moved {:.3} m",
                report.eye_shift_m
            );
            assert!(
                off < 0.001,
                "{name} pitch {pitch} yaw {yaw}: the right eye is {off:.3} m from the camera"
            );
            assert!(
                report.eye_shift_m > 0.01,
                "{name}: the body did not move for its eye"
            );
            assert!(
                (ahead - 0.2).abs() < 0.005,
                "{name}: the sight is {ahead} m ahead"
            );
            assert!(across < 0.005, "{name}: the sight is {across} m across");
        }
    }
    // At the hip nothing moves, and neither for a camera that is not at the body's eye.
    let kit = scene.kit(true);
    for (aim, camera, what) in [
        (
            0.0,
            Some(Scene::camera(&scene.stance(1.0, 0.0, 0.0, 0.0).1)),
            "the hip",
        ),
        (
            1.0,
            Some(DVec3::new(2.0 * VIEW_EYE_MAX_M, 1.65, 0.0)),
            "a camera twice the furthest aside",
        ),
        (1.0, None, "no camera"),
    ] {
        let (mut plain, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
        let stance = plain.clone();
        let weapon = scene.first_person_weapon(&motion, f64::from(aim));
        let without = scene
            .rig()
            .skeleton
            .hold_given(&mut plain, &motion, &kit, weapon, aim, None)
            .unwrap();
        let (mut drawn, _) = scene.stance(1.0, 0.0, 0.0, 0.0);
        let report = scene
            .rig()
            .skeleton
            .hold_given(&mut drawn, &motion, &kit, weapon, aim, camera)
            .unwrap();
        assert_eq!(drawn.fit, stance.fit, "{what}: the fit moved");
        assert_eq!(drawn.pose, plain.pose, "{what}: the pose changed");
        assert_eq!(report, without, "{what}: the report changed");
    }
}

/// Aimed, the head rolls towards the stock: its up axis leans from the chest's by
/// [`WELD_HEAD_ROLL_DEG`], towards the chest's right, in every stance and whatever the look;
/// at the hip it does not.
#[test]
fn aimed_the_head_rolls_towards_the_stock() {
    use gamecraft_render::hold::WELD_HEAD_ROLL_DEG;
    let scene = scene();
    for (name, upright) in STANCES {
        for (pitch, yaw) in [(0.0f32, 0.0f32), (15.0, 0.0), (0.0, 30.0)] {
            let (mut drawn, motion) = scene.stance(upright, pitch, yaw, 0.0);
            let kit = scene.kit(true);
            let report = scene
                .rig()
                .skeleton
                .hold(&mut drawn, &motion, &kit, 1.0)
                .unwrap();
            let sk = &scene.rig().skeleton;
            let g = sk.rig.space(&drawn.pose.locals);
            let rest = sk.rig.rest_space();
            let chest = sk.node(sk.roles.chest).unwrap();
            let head = sk.node(sk.roles.head).unwrap();
            let chest_up = turn_of(g[chest]) * turn_of(rest[chest]).inverse() * Vec3::Y;
            let head_up = turn_of(g[head]) * turn_of(rest[head]).inverse() * Vec3::Y;
            let chest_right = turn_of(g[chest]) * turn_of(rest[chest]).inverse() * Vec3::X;
            // The lean about the bore: the up axes as the bore sees them (a pitch of the head
            // is no roll).
            let bore = scene
                .weapon_frame(&drawn, &kit)
                .transform_vector3(Vec3::NEG_Z)
                .normalize();
            let across = |v: Vec3| (v - bore * v.dot(bore)).normalize_or_zero();
            let lean = across(chest_up).angle_between(across(head_up)).to_degrees();
            println!("{name} pitch {pitch} yaw {yaw}: the head leans {lean:.1} degrees");
            // A head that also pitches over the chest mixes a few degrees into the lean,
            // and a chest that leans far forward (crouched, prone) mixes more: standing, the
            // lean is the roll itself.
            if upright == 1.0 {
                let wanted = if pitch == 0.0 { 2.0 } else { 8.0 };
                assert!(
                    (lean - WELD_HEAD_ROLL_DEG).abs() <= wanted,
                    "{name} pitch {pitch} yaw {yaw}: the head leans {lean} degrees"
                );
            }
            assert!(
                head_up.dot(chest_right) > 0.0,
                "{name}: the head leans to the left"
            );
            assert!((report.roll_deg - WELD_HEAD_ROLL_DEG).abs() < 1e-3);
            assert!(
                (0.0..=gamecraft_render::hold::WELD_TUCK_MAX_DEG + 1e-3).contains(&report.tuck_deg),
                "{name}: the tuck is {}",
                report.tuck_deg
            );
            if upright == 1.0 {
                assert!(report.tuck_deg > 0.0, "{name}: the chin does not tuck");
            }
        }
        let (drawn, _motion, _kit, report) = hold(&scene, upright, 0.0, 0.0, true);
        // A lying body is always at the shoulder (`report.aim`), so there the weld is on.
        if report.aim > 0.0 {
            continue;
        }
        assert_eq!(report.roll_deg, 0.0, "{name}: rolled at the hip");
        assert_eq!(report.tuck_deg, 0.0, "{name}: tucked at the hip");
        // The neck, the head and the clavicles are where the stance alone puts them.
        let sk = &scene.rig().skeleton;
        let g = sk.rig.space(&drawn.pose.locals);
        let (stance, _) = scene.stance(upright, 0.0, 0.0, 0.0);
        let alone = sk.rig.space(&stance.pose.locals);
        for joint in ["neck_01", "head", "clavicle_l", "clavicle_r"] {
            let node = sk.node(sk.joint(joint)).unwrap();
            let moved = g[node]
                .to_cols_array()
                .iter()
                .zip(alone[node].to_cols_array())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(moved < 1e-5, "{name}: {joint} moved at the hip by {moved}");
        }
    }
}

/// Aimed, the stock's butt is in the shoulder pocket: within [`WELD_TOLERANCE_M`] of the
/// point 6 cm inboard of the right shoulder joint, for the example weapon and for stocks
/// like the sandbox game's M16A4 and M249 (their sockets, read from their kits), with both
/// hands on the weapon. The number is measured again here from the pose, not read from the
/// report.
#[test]
fn aimed_the_butt_is_in_the_shoulder_pocket() {
    use gamecraft_render::hold::{RELIEF_MAX_M, RELIEF_MIN_M, WELD_TOLERANCE_M};
    let scene = scene();
    let at = |p: [f64; 3]| Mat4::from_translation(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32));
    let kits: [(&str, HoldKit); 3] = [
        ("example", scene.kit(true)),
        (
            "m16a4-like",
            scene.weapon_kit(
                at([0.0, -0.051, 0.0309]),
                Some(at([0.0, -0.009, -0.3095])),
                Vec3::new(0.0, 0.083, 0.038),
                0.325,
            ),
        ),
        (
            "m249-like",
            scene.weapon_kit(
                at([0.0, -0.0628, 0.024]),
                Some(at([0.0, -0.0075, -0.3257])),
                Vec3::new(0.0, 0.124, 0.036),
                0.336,
            ),
        ),
    ];
    // The most each stance leaves (measured, `WELD_TOLERANCE_M` standing): crouched, the
    // stance leans the chest so far forward that the head is 24 cm ahead of the pocket and
    // the sight would be behind the eye for a stock in it, so the relief bottoms out and the
    // butt ends ahead of the pocket; prone, the support arm cannot reach the handguard with
    // the stock that far back (it was short of it before the weld too).
    let allowed = |upright: f32| {
        if upright >= 1.0 {
            WELD_TOLERANCE_M
        } else if upright >= 0.5 {
            0.065
        } else {
            0.12
        }
    };
    let mut worst = 0.0f32;
    for (name, kit) in &kits {
        for (stance, upright) in STANCES {
            for (pitch, yaw) in [(0.0f32, 0.0f32), (15.0, 0.0), (0.0, 30.0)] {
                let (mut drawn, motion) = scene.stance(upright, pitch, yaw, 0.0);
                let report = scene
                    .rig()
                    .skeleton
                    .hold(&mut drawn, &motion, kit, 1.0)
                    .unwrap();
                let w = scene.weapon_frame(&drawn, kit);
                let butt = w.transform_point3(kit.butt.unwrap());
                let pocket = scene.pocket(&drawn);
                let miss = (butt - pocket).length();
                if upright >= 1.0 {
                    worst = worst.max(miss);
                }
                assert!(
                    miss <= allowed(upright),
                    "{name} {stance} pitch {pitch} yaw {yaw}: the butt is {miss:.3} m from the pocket"
                );
                println!(
                    "{name} {stance} pitch {pitch} yaw {yaw}: butt {miss:.3} m from the pocket (reported {:?}), relief {:.3}, tuck {:.1}, hands {:.4}/{:.4} reached {}",
                    report.butt_miss_m,
                    report.relief_m,
                    report.tuck_deg,
                    report.right_miss_m,
                    report.left_miss_m,
                    report.left_reached
                );
                let sk = &scene.rig().skeleton;
                let g = sk.rig.space(&drawn.pose.locals);
                let at = |joint: &str| g[sk.node(sk.joint(joint)).unwrap()].w_axis.truncate();
                let (shoulder, elbow, wrist) = (at("upperarm_l"), at("lowerarm_l"), at("hand_l"));
                let palm = w.transform_point3(kit.handguard.unwrap().w_axis.truncate());
                println!(
                    "   support: shoulder {shoulder:?} to the handguard {:.3} m, the arm {:.3}; eye {:?}, pocket {pocket:?}",
                    (palm - shoulder).length(),
                    (elbow - shoulder).length() + (wrist - elbow).length(),
                    report.eye
                );
                let reported = report.butt_miss_m.expect("a butt");
                assert!((reported - miss).abs() < 1e-4);
                assert!(report.right_miss_m < 0.02, "{name}: the right hand");
                assert!(
                    report.relief_m >= RELIEF_MIN_M - 1e-6
                        && report.relief_m <= RELIEF_MAX_M + 1e-6,
                    "{name}: relief {}",
                    report.relief_m
                );
                if report.left_reached {
                    assert!(report.left_miss_m < 0.02, "{name}: the support hand");
                }
            }
        }
    }
    assert!(
        worst <= WELD_TOLERANCE_M,
        "the worst butt is {worst:.3} m from the pocket"
    );
}
