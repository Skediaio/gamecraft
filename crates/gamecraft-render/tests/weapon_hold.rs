//! The weapon pose on the CPU (`docs/design/characters.md`, *The weapon pose*): a mannequin
//! with the example weapon in its right hand, in every stance, at the hip and aimed. The
//! numbers a machine can check: the right hand's `socket_hand_r` on the weapon's
//! `socket_grip_r`, the left palm on `socket_handguard`, the bore on the aim's pitch, the
//! weapon clear of the torso at the hip, nothing not finite, the same bits twice. The
//! pictures are `tests/weapon_pose.rs` and `tests/weapon_pose_switch.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::held::{self, Held};
use gamecraft_render::hold::{
    Down, Grips, HoldKit, HoldReport, LOWERED_CROUCHED_DEG, LOWERED_PITCH_DEG, LOWERED_YAW_DEG,
    RUN_PITCH_DEG, RUN_YAW_DEG, Reload,
};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, StancePose};
use gamecraft_render::reload::{AT_POUCH, HANDLE_PULL_M, MAGAZINE_HOLD_M, MAGAZINE_OUT_M, PULLED};
use gamecraft_render::rig::{BodyMotion, CharacterRig};
use gamecraft_world::held::{Fingers, Hold};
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
            grips: Grips::default(),
            in_hand: rest.inverse() * rel * grip.inverse(),
            grip,
            handguard,
            left_socket: local(&self.body_sockets["hand_l"]),
            sight,
            eye_relief_m: 0.2,
            well: self.weapon_sockets.get("magazine_well").map(frame),
            handle: self.weapon_sockets.get("charging_handle").map(frame),
            butt: Some(Vec3::new(0.0, 0.5 * sight.y, behind)),
        }
    }

    /// The shoulder pocket of the body in `drawn` aimed in the third person: from the right
    /// shoulder joint, in the posed chest's axes ([`gamecraft_render::hold::POCKET_HIGH_M`]).
    fn pocket(&self, drawn: &StancePose) -> Vec3 {
        let sk = &self.rig().skeleton;
        let g = sk.rig.space(&drawn.pose.locals);
        let rest = sk.rig.rest_space();
        let chest = sk.node(sk.roles.chest).expect("a chest");
        let upper = sk.node(sk.joint("upperarm_r")).expect("upperarm_r");
        let since_rest = turn_of(g[chest]) * turn_of(rest[chest]).inverse();
        let shoulder = g[upper].w_axis.truncate();
        let [right, up, forward] = gamecraft_render::hold::POCKET_HIGH_M;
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
        self.first_person_weapon_as(motion, Held { aim, ..Held::HIP })
    }

    /// The same, held as `held` says: aimed, reloading (the weapon tilted as the view tilts
    /// it), lowered or in the run's pose.
    fn first_person_weapon_as(&self, motion: &Motion, held: Held) -> Mat4 {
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
            held,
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
            // says so (`left_reached` false) within 3.5 cm (3.0 cm measured since the prone
            // stance lies on the ground as high as its chest is thick; the hand reached, 7 mm
            // short, where the stance lay in the ground).
            if report.left_reached {
                assert!(miss < 0.01, "{name} aim {aim}: {miss} m");
            } else {
                assert!(miss < 0.035, "{name} aim {aim}: fallback {miss} m");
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
                .hold(&mut drawn, &motion, &kit, 1.0, None, Down::UP)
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

/// A weapon says where the left palm is on its magazine, place and turning, and how the
/// fingers close at each place ([`Grips`]): the hand is there within a centimetre and its
/// fingers are as said, a finger left out as the engine closes it.
#[test]
fn a_weapon_says_how_each_hand_holds_it() {
    let scene = scene();
    let plain = scene.kit(true);
    let well = plain.well.unwrap().w_axis.truncate();
    let palm = Mat4::from_rotation_translation(
        turn_of(plain.handguard.unwrap()) * Quat::from_rotation_y(0.2),
        well + Vec3::new(-0.02, -0.08, 0.01),
    );
    let index = |deg: [f64; 3]| Fingers {
        deg: [None, Some(deg), None, None, None],
    };
    let kit = HoldKit {
        grips: Grips {
            magazine: Some(palm),
            right_fingers: index([11.0, 12.0, 13.0]),
            handguard_fingers: index([21.0, 22.0, 23.0]),
            magazine_fingers: index([31.0, 32.0, 33.0]),
            ..Grips::default()
        },
        ..plain
    };
    let sk = &scene.rig().skeleton;
    let rest = &sk.rig.rest;
    let played = |kit: &HoldKit, reload: Option<Reload>| {
        let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
        let report = sk
            .hold(&mut drawn, &motion, kit, 0.0, reload, Down::UP)
            .unwrap();
        (drawn, report)
    };
    let curl = |drawn: &StancePose, joint: &str| {
        let node = sk.node(sk.joint(joint)).unwrap();
        Quat::from_array(drawn.pose.locals[node].rotation)
            .angle_between(Quat::from_array(rest[node].rotation))
            .to_degrees()
    };
    let near = |got: f32, wanted: f32| assert!((got - wanted).abs() < 0.1, "{got}, not {wanted}");

    let (drawn, _) = played(&kit, None);
    for (k, (right, left)) in [(11.0, 21.0), (12.0, 22.0), (13.0, 23.0)]
        .iter()
        .enumerate()
    {
        near(curl(&drawn, &format!("index_0{}_r", k + 1)), *right);
        near(curl(&drawn, &format!("index_0{}_l", k + 1)), *left);
    }
    let (engine, _) = played(&plain, None);
    for joint in ["middle_01_l", "thumb_01_r", "pinky_03_r"] {
        near(curl(&drawn, joint), curl(&engine, joint));
    }

    // Halfway through the reload: at the well with the new magazine.
    let half = Some(Reload {
        done: 0.5,
        empty: false,
    });
    let (drawn, report) = played(&kit, half);
    assert!(report.left_reached, "{}", report.left_miss_m);
    near(curl(&drawn, "index_01_l"), 31.0);
    let g = sk.rig.space(&drawn.pose.locals);
    let hand = g[sk.node(sk.joint("hand_l")).unwrap()] * kit.left_socket;
    let wanted = scene.weapon_frame(&drawn, &kit)
        * Mat4::from_translation(Vec3::new(0.0, -MAGAZINE_OUT_M, 0.0))
        * palm;
    let off = (hand.w_axis - wanted.w_axis).truncate().length();
    let turned = turn_of(hand).angle_between(turn_of(wanted)).to_degrees();
    assert!(off < 0.01 && turned < 1.0, "{off} m, {turned} degrees");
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
                None,
                Down::UP,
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
                    None,
                    Down::UP,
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
            .hold_given(&mut plain, &motion, &kit, weapon, aim, None, None, Down::UP)
            .unwrap();
        let (mut drawn, _) = scene.stance(1.0, 0.0, 0.0, 0.0);
        let report = scene
            .rig()
            .skeleton
            .hold_given(
                &mut drawn,
                &motion,
                &kit,
                weapon,
                aim,
                camera,
                None,
                Down::UP,
            )
            .unwrap();
        assert_eq!(drawn.fit, stance.fit, "{what}: the fit moved");
        assert_eq!(drawn.pose, plain.pose, "{what}: the pose changed");
        assert_eq!(report, without, "{what}: the report changed");
    }
}

/// A reload in the first person, at the hip and aimed: the weapon is where its view drew it,
/// tilted as the view tilts it, and the body follows it. Aimed, the right eye stays at the
/// camera within 2 mm all through the reload; the right fist stays on the grip and the support
/// hand is on the weapon, at the handguard or where the reload has it (the magazine in the
/// well, the pouch, the charging handle), as the third person's is
/// (`the_support_hand_plays_the_reload_over_the_phase`). At the hip nothing of the body moves
/// for its eye, as when nothing reloads.
#[test]
fn in_the_first_person_a_reload_keeps_the_eye_at_the_camera_and_the_hands_on_the_reload() {
    use gamecraft_render::reload::{AT_HANDLE, Place, SEATED, TO_MAGAZINE, pose_at};
    // How far the palm may be from the reload's place (measured 0.0000 m at every phase).
    let left_at_place_m = 0.02f32;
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
    let well = kit
        .well
        .expect("the example weapon has a magazine well socket");
    let handle = kit.handle.expect("the handle's socket");
    // Where a place has the support hand's palm, in the weapon's own axes (as the pose does).
    let palm_at = |place: &Place| -> Vec3 {
        match place {
            Place::Handguard => kit.handguard.unwrap().w_axis.truncate(),
            Place::Magazine { .. } | Place::Pouch => {
                well.w_axis.truncate()
                    + place.magazine_offset()
                    + Vec3::new(0.0, -MAGAZINE_HOLD_M, 0.0)
            }
            Place::Handle { pull } => {
                handle.w_axis.truncate() + Vec3::new(0.0, 0.0, HANDLE_PULL_M * pull)
            }
        }
    };
    for aim in [0.0f32, 1.0] {
        for empty in [false, true] {
            for done in [
                0.0,
                TO_MAGAZINE,
                0.5,
                AT_POUCH,
                SEATED,
                AT_HANDLE,
                PULLED,
                1.0,
            ] {
                let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
                let stance_fit = drawn.fit;
                let held = Held {
                    aim: f64::from(aim),
                    ..Held::HIP
                }
                .reloading(Some(f64::from(done)));
                let weapon = scene.first_person_weapon_as(&motion, held);
                // The weapon as the view drew it, over the entity: the fit before the pose.
                let view = stance_fit.as_dmat4();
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
                        Some(Reload { done, empty }),
                        Down::UP,
                    )
                    .expect("the mannequin holds a weapon");
                let at = |rig: Vec3| drawn.fit.transform_point3(rig).as_dvec3();
                // The eye as the body is drawn.
                let eye = at(report.eye);
                let camera = Scene::camera(&motion);
                let off = (eye - camera).length();
                // The fist against the grip.
                let fist = at(scene.socket_at(&drawn, "hand_r", "hand_r"));
                let grip = view.transform_point3((weapon * kit.grip).w_axis.truncate().as_dvec3());
                let right = (fist - grip).length();
                // The palm against the reload's place, between the two it travels.
                let hand = pose_at(done, empty).hand;
                let wanted = palm_at(&hand.from).lerp(palm_at(&hand.to), hand.part);
                let place = view.transform_point3(weapon.transform_point3(wanted).as_dvec3());
                let palm = at(scene.socket_at(&drawn, "hand_l", "hand_l"));
                let left = (palm - place).length();
                println!(
                    "first person aim {aim} empty {empty} reload {done:.2}: the right eye {off:.4} m from the camera (the body moved {:.3} m), the fist {right:.4} m off the grip, the palm {left:.4} m from {:?} to {:?} ({:.2}), reached {} ({:.4} m), relief {:.3} m",
                    report.eye_shift_m,
                    hand.from,
                    hand.to,
                    hand.part,
                    report.left_reached,
                    report.left_miss_m,
                    report.relief_m
                );
                if aim == 1.0 {
                    assert!(
                        off < 0.002,
                        "empty {empty} reload {done}: the right eye is {off:.4} m from the camera"
                    );
                    assert!(
                        report.eye_shift_m > 0.01,
                        "empty {empty} reload {done}: the body did not move for its eye"
                    );
                } else {
                    assert_eq!(
                        drawn.fit, stance_fit,
                        "empty {empty} reload {done}: the fit moved at the hip"
                    );
                    assert_eq!(report.eye_shift_m, 0.0);
                }
                assert!(
                    right < 0.02,
                    "aim {aim} empty {empty} reload {done}: the fist is {right:.3} m off the grip"
                );
                assert!(
                    left < f64::from(left_at_place_m),
                    "aim {aim} empty {empty} reload {done}: the palm is {left:.3} m from {:?} to {:?}",
                    hand.from,
                    hand.to
                );
            }
        }
    }
}

/// A weapon lowered on a toggle, half way down, or in the run's pose, in the first person: the
/// weapon keeps the held view's own pose (`held::DOWN_M`, `held::RUN_M`) and the body follows
/// it as it follows any weapon the view drew: off the sights by how far the weapon is down (all
/// the way down, no weld and nothing moved for the eye), the right fist on the grip and the
/// support hand on the handguard, at the hip and with the aim on, standing and crouched. A body
/// that lies is never drawn lowered (`held::root_frame`, as the third person is not).
#[test]
fn in_the_first_person_a_lowered_or_running_weapon_is_held_with_both_hands() {
    // How far the palm may be from the handguard (measured 0.0000 m in every case).
    let left_at_handguard_m = 0.02f32;
    let scene = scene();
    let kit = scene.kit(true);
    for aim in [0.0f32, 1.0] {
        for (name, down) in [
            (
                "lowered",
                Down {
                    lowered: 1.0,
                    run: 0.0,
                },
            ),
            (
                "half way down",
                Down {
                    lowered: 0.5,
                    run: 0.0,
                },
            ),
            (
                "running",
                Down {
                    lowered: 0.0,
                    run: 1.0,
                },
            ),
        ] {
            for (stance, upright) in &STANCES[..2] {
                let (mut drawn, motion) = scene.stance(*upright, 0.0, 0.0, 0.0);
                let stance_fit = drawn.fit;
                let held = Held {
                    aim: f64::from(aim),
                    ..Held::HIP
                }
                .down(down);
                let weapon = scene.first_person_weapon_as(&motion, held);
                // The weapon as the view drew it, over the entity: the fit before the pose.
                let view = stance_fit.as_dmat4();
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
                        None,
                        down,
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
                let sk = &scene.rig().skeleton;
                let shoulder = at(sk.rig.space(&drawn.pose.locals)
                    [sk.node(sk.joint("upperarm_l")).unwrap()]
                .w_axis
                .truncate());
                println!(
                    "first person {stance} {name}, aim {aim}: aim share {:.2}, the fist {right:.4} m off the grip, the palm {left:.4} m off the handguard ({:.3} m from the support shoulder), reached {} ({:.4} m), the body moved {:.3} m for its eye",
                    report.aim,
                    (guard - shoulder).length(),
                    report.left_reached,
                    report.left_miss_m,
                    report.eye_shift_m
                );
                // Off the sights by how far the weapon is down, as the third person is: all
                // the way down there is no weld and nothing moves for the eye.
                let share = aim * (1.0 - down.lowered.max(down.run));
                assert!((report.aim - share).abs() < 1e-5, "{name}: {}", report.aim);
                assert_eq!(report.down, down);
                if share == 0.0 {
                    assert_eq!(drawn.fit, stance_fit, "{name}: the fit moved");
                    assert_eq!(report.eye_shift_m, 0.0);
                }
                assert!(
                    right < 0.02,
                    "{name} aim {aim}: the fist is {right:.3} m off the grip"
                );
                assert!(
                    left < f64::from(left_at_handguard_m),
                    "{name} aim {aim}: the palm is {left:.3} m off the handguard"
                );
            }
        }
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
                .hold(&mut drawn, &motion, &kit, 1.0, None, Down::UP)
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
    use gamecraft_render::hold::{RELIEF_MIN_M, RELIEF_STOCK_MAX_M, WELD_TOLERANCE_M};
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
    // butt ends ahead of the pocket (7.1 cm 15 degrees up since the third person's shoulder
    // stays down, 2026-12-09; 5.6 cm before); prone, the support arm cannot reach the handguard with
    // the stock that far back (it was short of it before the weld too), 15 degrees up at
    // most: 14.0 cm since the prone stance lies on the ground as high as its chest is thick
    // (11.5 cm where it lay in the ground).
    let allowed = |upright: f32| {
        if upright >= 1.0 {
            WELD_TOLERANCE_M
        } else if upright >= 0.5 {
            0.075
        } else {
            0.15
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
                    .hold(&mut drawn, &motion, kit, 1.0, None, Down::UP)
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
                        && report.relief_m <= RELIEF_STOCK_MAX_M + 1e-6,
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

/// A kit for a stocked weapon whose sight point is `sight_ahead_m` ahead of its butt: the grip
/// 0.27 m ahead of the butt, the handguard 0.14 m ahead of the sight, the heights of the
/// stocks above.
fn stocked(scene: &Scene, sight_ahead_m: f32) -> HoldKit {
    const BUTT_Z: f32 = 0.30;
    let at = |y: f32, z: f32| Mat4::from_translation(Vec3::new(0.0, y, z));
    let sight_z = BUTT_Z - sight_ahead_m;
    scene.weapon_kit(
        at(-0.051, 0.03),
        Some(at(-0.009, sight_z - 0.14)),
        Vec3::new(0.0, 0.083, sight_z),
        BUTT_Z,
    )
}

/// The aimed third person of a standing body holding `kit`, level: the pose, its report, the
/// weapon's frame and how far the butt is from the shoulder pocket, measured from the pose.
fn aimed_standing(scene: &Scene, kit: &HoldKit) -> (StancePose, HoldReport, Mat4, f32) {
    let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
    let report = scene
        .rig()
        .skeleton
        .hold(&mut drawn, &motion, kit, 1.0, None, Down::UP)
        .unwrap();
    let w = scene.weapon_frame(&drawn, kit);
    let miss = (w.transform_point3(kit.butt.unwrap()) - scene.pocket(&drawn)).length();
    (drawn, report, w, miss)
}

/// A long stock is not pulled into the body: a rifle whose rear sight is so far down it that
/// the butt meets the shoulder pocket at an eye relief of about 0.30 m keeps that relief in
/// the aimed third person, both hands on the weapon. The example weapon with its sight point
/// 0.12 m further forward is held where the example weapon is, the butt within 2 cm of the
/// pocket; three stocks with their sights 0.42 to 0.54 m ahead of their butts end as near the
/// pocket as a short one does. Red before green (measured on the commit before): the relief
/// stopped at 0.18 m ([`gamecraft_render::hold::RELIEF_MAX_M`]) and those butts ended 6.6, 11.8
/// and 17.5 cm from the pocket, behind it, inside the body.
#[test]
fn aimed_a_long_stock_keeps_its_butt_in_the_shoulder_pocket() {
    use gamecraft_render::hold::{RELIEF_MAX_M, RELIEF_STOCK_MAX_M};
    let scene = scene();
    // The example weapon, its sight 0.12 m further down the weapon: the same stock in the
    // same pocket, the eye 0.12 m further behind the sight.
    let example = scene.kit(true);
    let (_, short, w_short, miss_short) = aimed_standing(&scene, &example);
    let mut long = scene.kit(true);
    long.sight.z -= 0.12;
    long.eye_relief_m = 0.3;
    let (_, report, w, miss) = aimed_standing(&scene, &long);
    println!(
        "the example, its sight 0.12 m forward: relief {:?} (the example {:?}), butt {miss:?} m from the pocket (the example {miss_short:?}), reached {}",
        report.relief_m, short.relief_m, report.left_reached
    );
    assert!(
        (report.relief_m - short.relief_m - 0.12).abs() < 2e-3 && report.relief_m > 0.28,
        "relief {} for {} with the sight 0.12 m back",
        report.relief_m,
        short.relief_m
    );
    assert!(miss <= 0.02, "the butt is {miss:.4} m from the pocket");
    let moved = (w.w_axis.truncate() - w_short.w_axis.truncate()).length();
    assert!(
        moved < 2e-3,
        "the weapon is {moved:.4} m from the example's"
    );
    assert!(
        report.left_reached && report.left_miss_m < 0.02 && report.right_miss_m < 0.02,
        "hands {:.4}/{:.4}",
        report.right_miss_m,
        report.left_miss_m
    );

    // Stocks of other lengths: the relief grows with the stock and the butt stays where a
    // short stock's is (the weld leaves this shape 4.4 cm beside the pocket at any relief).
    let (_, near, _, miss_near) = aimed_standing(&scene, &stocked(&scene, 0.36));
    assert!(near.relief_m < RELIEF_MAX_M, "{}", near.relief_m);
    for ahead in [0.42f32, 0.48, 0.54] {
        let kit = stocked(&scene, ahead);
        let (_, report, _, miss) = aimed_standing(&scene, &kit);
        println!(
            "sight {ahead} m ahead of the butt: relief {:?}, butt {miss:?} m from the pocket, reached {}",
            report.relief_m, report.left_reached
        );
        // As far as the cap: the longest stock asks for a little more since the third
        // person's head is tucked less over a shoulder that stays down (2026-12-09).
        let wanted = (near.relief_m + (ahead - 0.36)).min(RELIEF_STOCK_MAX_M);
        assert!(
            (report.relief_m - wanted).abs() < 2e-3 && report.relief_m <= RELIEF_STOCK_MAX_M + 1e-6,
            "sight {ahead} m ahead of the butt: relief {}",
            report.relief_m
        );
        assert!(
            (miss - miss_near).abs() < 2e-3 && miss <= gamecraft_render::hold::WELD_TOLERANCE_M,
            "sight {ahead} m ahead of the butt: the butt is {miss:.4} m from the pocket, {miss_near:.4} for a short stock"
        );
        assert!(
            report.left_reached && report.left_miss_m < 0.02 && report.right_miss_m < 0.02,
            "sight {ahead} m ahead of the butt: hands {:.4}/{:.4}",
            report.right_miss_m,
            report.left_miss_m
        );
    }
}

/// The relief a stock asks for has its limits: [`RELIEF_STOCK_MAX_M`], or the weapon's own
/// eye relief when that is larger, never more than a weapon may declare; and it still gives
/// way, down to [`RELIEF_MIN_M`], when the support hand cannot reach its handguard.
#[test]
fn aimed_a_long_stock_s_relief_is_capped_and_gives_way_to_the_support_hand() {
    use gamecraft_render::hold::{
        RELIEF_LIMIT_M, RELIEF_MIN_M, RELIEF_STOCK_MAX_M, stock_relief_max,
    };
    assert_eq!(stock_relief_max(0.2), RELIEF_STOCK_MAX_M);
    assert_eq!(stock_relief_max(0.07), RELIEF_STOCK_MAX_M);
    assert_eq!(stock_relief_max(0.5), 0.5);
    assert_eq!(stock_relief_max(30.0), RELIEF_LIMIT_M);
    assert_eq!(stock_relief_max(f32::NAN), RELIEF_STOCK_MAX_M);
    assert_eq!(stock_relief_max(f32::INFINITY), RELIEF_STOCK_MAX_M);
    assert_eq!(stock_relief_max(-1.0), RELIEF_STOCK_MAX_M);

    let scene = scene();
    // A stock that asks for 0.47 m: the cap, then the weapon's own larger relief. The support
    // hand is left off, so that only the caps speak.
    let mut kit = stocked(&scene, 0.66);
    kit.handguard = None;
    let (_, report, ..) = aimed_standing(&scene, &kit);
    assert!(
        (report.relief_m - RELIEF_STOCK_MAX_M).abs() < 1e-6,
        "relief {}",
        report.relief_m
    );
    kit.eye_relief_m = 0.42;
    let (_, report, ..) = aimed_standing(&scene, &kit);
    assert!(
        (report.relief_m - 0.42).abs() < 1e-6,
        "relief {}",
        report.relief_m
    );
    kit.eye_relief_m = 0.9;
    let (_, report, _, miss) = aimed_standing(&scene, &kit);
    assert!(
        report.relief_m > 0.45 && report.relief_m < 0.5 && miss <= 0.05,
        "relief {}, the butt {miss} m from the pocket",
        report.relief_m
    );

    // The handguard a metre ahead of the sight: no arm reaches it, and the relief gives way
    // all the way, as it did for a short stock.
    let mut far = stocked(&scene, 0.48);
    far.handguard = Some(Mat4::from_translation(Vec3::new(
        0.0,
        -0.009,
        far.sight.z - 1.0,
    )));
    let (drawn, report, ..) = aimed_standing(&scene, &far);
    assert!(!report.left_reached, "an arm a metre long");
    assert_eq!(report.relief_m, RELIEF_MIN_M);
    let sk = &scene.rig().skeleton;
    assert!(
        sk.rig
            .space(&drawn.pose.locals)
            .iter()
            .all(|m| m.is_finite())
    );
}

/// A weapon whose stock asks for the old cap's relief or less (0.18 m,
/// [`gamecraft_render::hold::RELIEF_MAX_M`]) is posed as it was. The numbers are pinned to a
/// micrometre (2026-12-09, re-pinned when the third person's shoulder stopped shrugging; the
/// example weapon now asks for 18.4 cm and has left this test); and the larger cap is not in
/// the pose at all: the same weapon with any eye relief of its own gives the same bits.
#[test]
fn aimed_a_stock_within_the_old_relief_is_posed_as_before() {
    use gamecraft_render::hold::RELIEF_MAX_M;
    let scene = scene();
    let before: [(&str, HoldKit, f32, [f32; 3], f32); 2] = [
        (
            "sight 0.30 m ahead of the butt",
            stocked(&scene, 0.30),
            0.113_054_08,
            [0.136_188_75, 1.512_698_7, -0.262_168_05],
            0.038_899_73,
        ),
        (
            "sight 0.35 m ahead of the butt",
            stocked(&scene, 0.35),
            0.163_054_08,
            [0.136_188_75, 1.512_698_7, -0.262_168_05],
            0.038_899_73,
        ),
    ];
    for (name, kit, relief, at, butt_miss) in before {
        let (drawn, report, w, miss) = aimed_standing(&scene, &kit);
        println!(
            "{name}: relief {:?}, at {:?}, butt {miss:?}",
            report.relief_m,
            w.w_axis.truncate().to_array()
        );
        assert!(
            report.relief_m <= RELIEF_MAX_M,
            "{name}: {}",
            report.relief_m
        );
        assert!(
            (report.relief_m - relief).abs() < 1e-6,
            "{name}: relief {:?}, {relief:?} before",
            report.relief_m
        );
        let off = (w.w_axis.truncate() - Vec3::from(at)).length();
        assert!(
            off < 1e-6,
            "{name}: the weapon at {:?}, {at:?} before",
            w.w_axis.truncate()
        );
        assert!(
            (miss - butt_miss).abs() < 1e-6,
            "{name}: the butt {miss:?} m from the pocket, {butt_miss:?} before"
        );
        for own in [0.07f32, 0.18, 0.3, 0.9] {
            let other = HoldKit {
                eye_relief_m: own,
                ..kit
            };
            let (again, ..) = aimed_standing(&scene, &other);
            assert_eq!(
                again.pose, drawn.pose,
                "{name}: an eye relief of {own} m changed the pose"
            );
        }
    }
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

/// The angle of the right upper arm below the horizontal through the right shoulder, degrees
/// (positive down), and how far the right shoulder joint is above the right clavicle's joint
/// along the chest's up axis, metres, in `drawn`.
fn trigger_arm(scene: &Scene, drawn: &StancePose) -> (f32, f32) {
    let sk = &scene.rig().skeleton;
    let g = sk.rig.space(&drawn.pose.locals);
    let rest = sk.rig.rest_space();
    let at = |joint: &str| g[sk.node(sk.joint(joint)).unwrap()].w_axis.truncate();
    let upper = at("lowerarm_r") - at("upperarm_r");
    let below = (-upper.y / upper.length()).asin().to_degrees();
    let chest = sk.node(sk.roles.chest).unwrap();
    let up = turn_of(g[chest]) * turn_of(rest[chest]).inverse() * Vec3::Y;
    (below, (at("upperarm_r") - at("clavicle_r")).dot(up))
}

/// Aimed in the third person, the trigger arm hangs as a modern stance has it: the elbow
/// [`AIM_ELBOW_BELOW_DEG`] below the horizontal through the shoulder (within 10 degrees), the
/// shoulder not shrugged above where the stance alone has it, the fist on the grip within
/// 1 cm and the butt within 2 cm of the pocket, for the example weapon and for a long stock,
/// level and looking up or aside. Red before green (2026-12-09): the shoulder was 9.1 cm above
/// its rest (the shrug); the elbow's height came from a pole fixed in the model's axes, 53
/// degrees below on the mannequin and out and up on a pack's rig.
#[test]
fn aimed_the_trigger_elbow_hangs_and_the_shoulder_stays_down() {
    use gamecraft_render::hold::AIM_ELBOW_BELOW_DEG;
    let scene = scene();
    let mut long = scene.kit(true);
    long.sight.z -= 0.12;
    long.eye_relief_m = 0.3;
    for (name, kit) in [("example", scene.kit(true)), ("long stock", long)] {
        for (pitch, yaw) in [(0.0f32, 0.0f32), (15.0, 0.0), (0.0, 30.0)] {
            let (mut drawn, motion) = scene.stance(1.0, pitch, yaw, 0.0);
            let (stance, _) = scene.stance(1.0, pitch, yaw, 0.0);
            let report = scene
                .rig()
                .skeleton
                .hold(&mut drawn, &motion, &kit, 1.0, None, Down::UP)
                .unwrap();
            let (below, raised) = trigger_arm(&scene, &drawn);
            let (_, rest) = trigger_arm(&scene, &stance);
            let w = scene.weapon_frame(&drawn, &kit);
            let miss = (w.transform_point3(kit.butt.unwrap()) - scene.pocket(&drawn)).length();
            println!(
                "{name} pitch {pitch} yaw {yaw}: the elbow {below:.1} degrees below, the shoulder {:.4} m above its rest, fist {:.4} m, butt {miss:.4} m ({:?}), tuck {:.1}, relief {:.3}, support {:.4} reached {}",
                raised - rest,
                report.right_miss_m,
                w.transform_point3(kit.butt.unwrap()) - scene.pocket(&drawn),
                report.tuck_deg,
                report.relief_m,
                report.left_miss_m,
                report.left_reached
            );
            // Looking up the grip rises towards the shoulder and the elbow hangs as low as the
            // arm lets it (30 degrees, 15 degrees up).
            let wanted = if pitch > 0.0 {
                25.0
            } else {
                AIM_ELBOW_BELOW_DEG - 10.0
            };
            assert!(
                below >= wanted && below <= AIM_ELBOW_BELOW_DEG + 10.0,
                "{name} pitch {pitch} yaw {yaw}: the elbow is {below:.1} degrees below the horizontal"
            );
            assert!(
                raised <= rest + 1e-3,
                "{name} pitch {pitch} yaw {yaw}: the shoulder is {:.4} m up",
                raised - rest
            );
            assert!(
                report.right_miss_m < 0.01,
                "{name} pitch {pitch} yaw {yaw}: the fist is {} m off the grip",
                report.right_miss_m
            );
            if pitch == 0.0 && yaw == 0.0 {
                assert!(
                    miss <= 0.02,
                    "{name}: the butt is {miss:.4} m from the pocket"
                );
                assert!(report.left_reached && report.left_miss_m < 0.02);
            }
        }
    }
}

/// The first person keeps its pose: the trigger arm's joints aimed through the eyes are where
/// they were before the third person's elbow and shoulder changed (2026-12-09), to a
/// micrometre.
#[test]
fn in_the_first_person_the_trigger_arm_is_as_before() {
    let pinned: [(&str, [f32; 3]); 3] = [
        ("clavicle_r", [0.047_955_737, 1.465_844_8, -0.000_656_731_4]),
        ("upperarm_r", [0.189_384_97, 1.527_799_4, 0.085_762_95]),
        ("lowerarm_r", [0.258_423_72, 1.311_954_6, -0.077_498_555]),
    ];
    let scene = scene();
    let (mut drawn, motion) = scene.stance(1.0, 0.0, 0.0, 0.0);
    let kit = scene.kit(true);
    let weapon = scene.first_person_weapon(&motion, 1.0);
    scene
        .rig()
        .skeleton
        .hold_given(
            &mut drawn,
            &motion,
            &kit,
            weapon,
            1.0,
            Some(Scene::camera(&motion)),
            None,
            Down::UP,
        )
        .unwrap();
    let sk = &scene.rig().skeleton;
    let g = sk.rig.space(&drawn.pose.locals);
    let now = |joint: &str| g[sk.node(sk.joint(joint)).unwrap()].w_axis.truncate();
    for (joint, _) in pinned {
        println!("first person {joint}: {:?}", now(joint).to_array());
    }
    for (joint, was) in pinned {
        let now = now(joint);
        assert!(
            (now - Vec3::from(was)).length() < 1e-6,
            "{joint} at {now:?}, {was:?} before"
        );
    }
}

/// How near a triangle of the own body may come to the eye while the stance changes, metres.
/// The near plane is at 1 cm, so what is nearer than that is cut open; what is worn over the
/// skin stands a few centimetres off it. In a stance reached the skin nearest to the eye is
/// 9.5 cm off (the base of the neck, straight under it, standing).
///
/// Of the body **as its first person draws it** (`Run::own_body`): the head and the neck are
/// drawn as nothing, and lying from `hold::LYING_HIDDEN_FROM` the upper body with them
/// (`Skeleton::lying_hidden`), since 2026-12-27 — a lying eye hangs over the shoulders'
/// breadth, where their skin and what they wear stand 4 cm from it. What is not drawn is no
/// surface the eye can come against; the number stays 7 cm for all that is.
const CLEAR_M: f32 = 0.07;

/// The same with the head turned aside or bowed: the body is then under the chin or behind the
/// shoulder. Still over twice as far as the corners of the near plane are (1.7 cm).
const CLEAR_TURNED_M: f32 = 0.04;

/// The first person of the mannequin over a run of the simulation: what its input asks tick
/// by tick, and what the picture has of its own body then.
struct FirstPerson<'a> {
    scene: &'a Scene,
    sim: gamecraft_sim::Sim,
    id: gamecraft_world::EntityId,
    locomotion: gamecraft_render::locomotion::LocomotionState,
    /// Whether the body follows the eye, as the renderer has it; without, as it was.
    follows: bool,
    /// How much higher over the ground than the clip put it the last tick had an ankle, the
    /// highest of the two; under 0 when both are lower.
    lifted: f32,
}

/// What a tick of [`FirstPerson`] shows.
struct Seen {
    upright: f32,
    /// How far the body moved for its eye.
    moved: f32,
    /// The nearest triangle of the own body to the eye, and the joint that carries it.
    nearest: f32,
    part: String,
    /// The part that is in the middle.
    ahead: String,
    /// How far each hand is from its place on the weapon.
    hands: [f32; 2],
    /// The share of the middle of a level picture the own body covers.
    middle: f32,
    /// How far each ankle is from where the clip put it, over the ground.
    ankles: f32,
}

impl<'a> FirstPerson<'a> {
    fn new(scene: &'a Scene, follows: bool) -> Self {
        let mut world = gamecraft_world::World::new("eye", 7);
        world.terrain = Some(gamecraft_world::Terrain {
            size_m: 256.0,
            cell_m: 4.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        let id = world
            .add_entity(gamecraft_world::EntityDraft {
                name: "hero".into(),
                components: vec![gamecraft_world::Component::Character(Character::default())],
                ..Default::default()
            })
            .unwrap();
        FirstPerson {
            scene,
            sim: gamecraft_sim::Sim::new(world).unwrap(),
            id,
            locomotion: Default::default(),
            follows,
            lifted: 0.0,
        }
    }

    /// One tick of the simulation and of the locomotion, not looked at.
    fn tick(&mut self, input: &gamecraft_sim::Input) -> (StancePose, Motion, f32, f32) {
        self.sim.set_input(self.id, input.clone()).unwrap();
        self.sim.step(1);
        let c = Character::default();
        let posture = *self.sim.posture(self.id).unwrap();
        let body = *self.sim.body(self.id).unwrap();
        let yaw = self.sim.world().entity(self.id).unwrap().rotation_y_deg;
        let motion = BodyMotion {
            upright: posture.upright as f32,
            lean: posture.lean as f32,
            head_yaw_deg: posture.head_yaw_deg as f32,
            head_pitch_deg: posture.head_pitch_deg as f32,
            reach_m: posture.reach(&c) as f32,
            velocity: body.velocity,
            grounded: body.grounded,
            run: input.run,
            ..BodyMotion::default()
        }
        .motion(&c, yaw);
        let rig = self.scene.rig();
        let set = rig.locomotion.as_ref().expect("locomotion clips");
        let pose = self
            .locomotion
            .step(set, &rig.skeleton, &motion, gamecraft_sim::DT);
        let mut drawn = pose.drawn;
        let before = self.ankles(&drawn);
        let reach = gamecraft_sim::stance::Stance::Prone.posture().reach(&c) as f32;
        let moved = if self.follows {
            rig.skeleton
                .follow_eye(&mut drawn, &motion, pose.made_for, reach)
        } else {
            0.0
        };
        if self.follows {
            rig.skeleton
                .under_eye(&mut drawn, &motion, motion.head_pitch_deg);
        }
        let after = self.ankles(&drawn);
        self.lifted = after
            .iter()
            .zip(&before)
            .map(|(a, b)| a.y - b.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let off = after
            .iter()
            .zip(&before)
            .map(|(a, b)| (*a - *b).length())
            .fold(0.0, f32::max);
        (drawn, motion, moved, off)
    }

    fn ankles(&self, drawn: &StancePose) -> Vec<Vec3> {
        let sk = &self.scene.rig().skeleton;
        ["foot_l", "foot_r"]
            .iter()
            .filter_map(|n| drawn.joint_position(sk, sk.joint(n)?))
            .collect()
    }

    /// One tick, and what the picture then has of the own body, a weapon in its hands.
    fn see(&mut self, input: &gamecraft_sim::Input) -> Seen {
        let (mut drawn, motion, moved, ankles) = self.tick(input);
        let rig = self.scene.rig();
        let kit = self.scene.kit(true);
        // The weapon where the view draws it, in the axes of the body as it is drawn.
        let weapon = {
            let over =
                self.scene.stance_fit(&motion) * self.scene.first_person_weapon(&motion, 0.0);
            drawn.fit.inverse() * over
        };
        let report = rig
            .skeleton
            .hold_given(
                &mut drawn,
                &motion,
                &kit,
                weapon,
                0.0,
                Some(Scene::camera(&motion)),
                None,
                Down::UP,
            )
            .expect("the mannequin holds a weapon");
        let eye = motion.eye();
        let tris = self.own_body(&drawn, &self.hidden_of(&report));
        let name = |j: u16| rig.skeleton.joints[usize::from(j)].name.clone();
        let (nearest, part) = tris
            .iter()
            .map(|(t, j)| (distance_to(eye, t), *j))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(d, j)| (d, name(j)))
            .expect("a body");
        let mut ahead = String::new();
        let turn = Quat::from_rotation_y(motion.head_yaw_deg.to_radians())
            * Quat::from_rotation_x(motion.head_pitch_deg.to_radians());
        // Rays through the middle third of the picture, 9 by 5.
        let (mut hit, mut all) = (0, 0);
        for x in -4..=4 {
            for y in -2..=2 {
                let dir = turn * Vec3::new(x as f32 * 0.08, y as f32 * 0.08, -1.0).normalize();
                all += 1;
                if let Some((_, j)) = tris.iter().find(|(t, _)| crosses(eye, dir, t)) {
                    hit += 1;
                    ahead = name(*j);
                }
            }
        }
        Seen {
            upright: motion.upright,
            moved,
            nearest,
            part,
            ahead,
            hands: [report.right_miss_m, report.left_miss_m],
            middle: hit as f32 / all as f32,
            ankles,
        }
    }

    /// The joints the first person leaves out of the viewer's own body for the hold whose
    /// report `report` is, as the renderer does: the head and the neck; lying from
    /// `hold::LYING_HIDDEN_FROM` the upper body with them (`Skeleton::lying_hidden`).
    fn hidden_of(&self, report: &gamecraft_render::hold::HoldReport) -> Vec<usize> {
        let sk = &self.scene.rig().skeleton;
        if report.lying {
            sk.lying_hidden()
        } else {
            sk.head_and_neck()
        }
    }

    /// The skin of the body as its own first person draws it: `hidden_set` shrunk (the head
    /// and the neck; lying from `hold::LYING_HIDDEN_FROM` the upper body with them, as the
    /// renderer does, `Skeleton::lying_hidden`).
    fn own_body(&self, drawn: &StancePose, hidden_set: &[usize]) -> Vec<([Vec3; 3], u16)> {
        let sk = &self.scene.rig().skeleton;
        let mut hidden = vec![false; sk.joints.len()];
        for j in hidden_set {
            if let Some(h) = hidden.get_mut(*j) {
                *h = true;
            }
        }
        let palette = sk.palette_hiding(&sk.globals(&drawn.pose), drawn.fit, &hidden);
        let mut out = Vec::new();
        for prim in &self.scene.body.prims {
            let at: Vec<Vec3> = prim
                .positions
                .iter()
                .enumerate()
                .map(|(v, p)| {
                    prim.joints[v]
                        .iter()
                        .zip(prim.weights[v])
                        .filter(|(_, w)| *w > 0.0)
                        .map(|(&j, w)| w * palette[usize::from(j)].transform_point3((*p).into()))
                        .sum()
                })
                .collect();
            for t in prim.indices.chunks(3) {
                let head = |i: u32| hidden[usize::from(prim.joints[i as usize][0])];
                if !(head(t[0]) && head(t[1]) && head(t[2])) {
                    out.push((
                        [at[t[0] as usize], at[t[1] as usize], at[t[2] as usize]],
                        prim.joints[t[0] as usize][0],
                    ));
                }
            }
        }
        out
    }
}

/// Whether the ray from `from` along `dir` meets the triangle.
fn crosses(from: Vec3, dir: Vec3, [a, b, c]: &[Vec3; 3]) -> bool {
    let (e1, e2) = (*b - *a, *c - *a);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return false;
    }
    let s = from - *a;
    let u = s.dot(h) / det;
    let q = s.cross(e1);
    let v = dir.dot(q) / det;
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && e2.dot(q) / det > 0.0
}

/// How far a point is from a triangle.
fn distance_to(p: Vec3, [a, b, c]: &[Vec3; 3]) -> f32 {
    let n = (*b - *a).cross(*c - *a);
    if n.length_squared() > 1e-16 {
        let n = n.normalize();
        let at = p - n * n.dot(p - *a);
        let side = |u: Vec3, v: Vec3| (v - u).cross(at - u).dot(n) >= 0.0;
        if side(*a, *b) && side(*b, *c) && side(*c, *a) {
            return (p - at).length();
        }
    }
    let edge = |u: Vec3, v: Vec3| {
        let d = v - u;
        let t = ((p - u).dot(d) / d.length_squared().max(1e-16)).clamp(0.0, 1.0);
        (p - (u + d * t)).length()
    };
    edge(*a, *b).min(edge(*b, *c)).min(edge(*c, *a))
}

/// The changes of stance, both ways.
const CHANGES: [(&str, &str); 6] = [
    ("stand", "crouch"),
    ("crouch", "stand"),
    ("crouch", "prone"),
    ("prone", "crouch"),
    ("stand", "prone"),
    ("prone", "stand"),
];

fn asks(stance: &str, more: &gamecraft_sim::Input) -> gamecraft_sim::Input {
    let stance = gamecraft_sim::stance::Stance::parse(stance).unwrap();
    gamecraft_sim::Input {
        stance,
        stance_height: stance.default_height(),
        ..more.clone()
    }
}

/// What a player does while the stance changes.
fn doings() -> Vec<(&'static str, gamecraft_sim::Input)> {
    use gamecraft_sim::Input;
    let still = Input::default;
    vec![
        ("still", still()),
        (
            "walking",
            Input {
                forward: 1.0,
                ..still()
            },
        ),
        (
            "running",
            Input {
                forward: 1.0,
                run: true,
                ..still()
            },
        ),
        (
            "leaning left",
            Input {
                lean: -1.0,
                ..still()
            },
        ),
        (
            "leaning right",
            Input {
                lean: 1.0,
                ..still()
            },
        ),
        (
            "looking left",
            Input {
                head_yaw_deg: 80.0,
                ..still()
            },
        ),
        (
            "looking right",
            Input {
                head_yaw_deg: -80.0,
                ..still()
            },
        ),
        (
            "looking down",
            Input {
                head_pitch_deg: -45.0,
                ..still()
            },
        ),
        (
            "looking at its feet",
            Input {
                head_pitch_deg: -80.0,
                ..still()
            },
        ),
    ]
}

/// The worst of a change of stance.
#[derive(Clone, Copy, Debug)]
struct Worst {
    /// The nearest the own body came to the eye, and at how many ticks it was too near.
    nearest: f32,
    inside: usize,
    /// The most of the middle of the picture the own body covered, and how much of it it
    /// covers in the two stances themselves (a shoulder looked over).
    middle: f32,
    settled: f32,
    /// The furthest the right hand was from the grip.
    grip: f32,
    /// What is too near.
    clear: f32,
}

impl Worst {
    fn new(settled: f32, clear: f32) -> Worst {
        Worst {
            nearest: f32::INFINITY,
            inside: 0,
            middle: 0.0,
            settled,
            grip: 0.0,
            clear,
        }
    }

    fn take(&mut self, seen: &Seen) {
        self.nearest = self.nearest.min(seen.nearest);
        self.inside += usize::from(seen.nearest < self.clear);
        self.middle = self.middle.max(seen.middle);
        self.grip = self.grip.max(seen.hands[0]);
    }

    /// Whether the eye stayed out: a finger of the support hand may be in the middle (one ray
    /// or two of 45), or what is there in the stances themselves.
    fn is_clear(&self, looks_down: bool) -> bool {
        self.inside == 0
            && self.grip < 0.001
            && (looks_down || self.middle <= self.settled.max(0.02) + 0.03)
    }
}

/// A change of stance, looked at every `every` ticks.
fn change(
    scene: &Scene,
    follows: bool,
    (from, to): (&str, &str),
    more: &gamecraft_sim::Input,
    every: usize,
    say: bool,
) -> Worst {
    let mut run = FirstPerson::new(scene, follows);
    for _ in 0..150 {
        run.tick(&asks(from, more));
    }
    let mut worst = Worst::new(
        run.see(&asks(from, more)).middle,
        if more.head_yaw_deg == 0.0 && more.head_pitch_deg == 0.0 {
            CLEAR_M
        } else {
            CLEAR_TURNED_M
        },
    );
    for tick in 1..=80 {
        let input = asks(to, more);
        if tick % every != 0 {
            run.tick(&input);
            continue;
        }
        let seen = run.see(&input);
        if say && tick % 4 == 0 {
            println!(
                "  {tick:3} upright {:.3} moved {:.3} nearest {:.3} {} middle {:.2} {} ankles {:.3} hands {:.3?}",
                seen.upright,
                seen.moved,
                seen.nearest,
                seen.part,
                seen.middle,
                seen.ahead,
                seen.ankles,
                seen.hands
            );
        }
        worst.take(&seen);
        if tick == 80 {
            worst.settled = worst.settled.max(seen.middle);
            assert!(
                seen.moved == 0.0,
                "{from} to {to}: once {to} is reached the body stands where its clip has it, \
                 not {} m off",
                seen.moved
            );
        }
    }
    worst
}

/// While the stance changes, whichever way and whatever else the player does, the eye stays
/// out of the own body: at no tick is a triangle of it nearer than [`CLEAR_M`]
/// ([`CLEAR_TURNED_M`] with the head turned), and unless the
/// look goes down the middle of the picture is as free as in the stances themselves; the
/// weapon stays in the hand. The body as it was, standing where its clip has it until the
/// posture is half way, had the eye in its chest.
#[test]
fn the_eye_stays_out_of_the_own_body_through_every_change_of_stance() {
    let scene = scene();
    let mut wrong = Vec::new();
    for (what, more) in doings() {
        for stances in CHANGES {
            let still = what == "still";
            let every = if still { 1 } else { 2 };
            let (from, to) = stances;
            if still {
                let was = change(&scene, false, stances, &more, every, false);
                println!("{from} to {to}, as it was: {was:.3?}");
                // The fault the test is for: it has to see it.
                if to != "stand" || from == "prone" {
                    assert!(
                        was.inside > 10 && was.middle > 0.9,
                        "{from} to {to}: {was:?}"
                    );
                }
            }
            let now = change(&scene, true, stances, &more, every, still);
            println!("{what}, {from} to {to}: {now:.3?}");
            if !now.is_clear(more.head_pitch_deg < 0.0) {
                wrong.push(format!("{what}, {from} to {to}: {now:.3?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A change of stance broken off at any point, and one straight after another.
#[test]
fn a_change_of_stance_broken_off_keeps_the_eye_out_too() {
    let scene = scene();
    let still = gamecraft_sim::Input::default();
    let mut wrong = Vec::new();
    for (from, to) in CHANGES {
        for after in [6, 12, 20, 34] {
            for then in ["stand", "crouch", "prone"] {
                let mut run = FirstPerson::new(&scene, true);
                for _ in 0..150 {
                    run.tick(&asks(from, &still));
                }
                for _ in 0..after {
                    run.tick(&asks(to, &still));
                }
                let mut worst = Worst::new(0.02, CLEAR_M);
                for _ in 0..20 {
                    run.tick(&asks(then, &still));
                    run.tick(&asks(then, &still));
                    let seen = run.see(&asks(then, &still));
                    worst.take(&seen);
                }
                if !worst.is_clear(false) {
                    wrong.push(format!(
                        "{from} to {to}, after {after} ticks {then}: {worst:.3?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// While the viewer's own body goes up or down with its eye, its feet stay on the ground: no
/// ankle is a centimetre higher than the clip has it, at any tick of any change of stance,
/// whatever else the player does. (From crouching to standing the legs of the crouch do not
/// reach as far down as the body has risen: the feet came 17 cm off the ground.)
#[test]
fn no_foot_leaves_the_ground_through_a_change_of_stance() {
    let scene = scene();
    let mut wrong = Vec::new();
    for (what, more) in doings() {
        for (from, to) in CHANGES {
            let mut run = FirstPerson::new(&scene, true);
            for _ in 0..150 {
                run.tick(&asks(from, &more));
            }
            let (mut worst, mut at) = (0.0f32, 0);
            for tick in 1..=80 {
                run.tick(&asks(to, &more));
                if run.lifted > worst {
                    (worst, at) = (run.lifted, tick);
                }
            }
            println!("{what}, {from} to {to}: {worst:.3} m at tick {at}");
            if worst > 0.01 {
                wrong.push(format!("{what}, {from} to {to}: {worst:.3} m at tick {at}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Where the own eye of the body `drawn` is, seen from the viewer's, metres in the model's axes.
fn own_eye_off(scene: &Scene, drawn: &StancePose, motion: &Motion) -> Vec3 {
    let sk = &scene.rig().skeleton;
    let eye = sk.node(sk.roles.eye).unwrap();
    let own = sk.rig.space(&drawn.pose.locals)[eye].w_axis.truncate();
    drawn.fit.transform_point3(own) - motion.eye()
}

/// The share of a 16 to 9 picture through the eyes the own trunk covers (the spine, the
/// pelvis and the collar bones), a weapon at the hip, and how far each hand is from its place.
fn trunk_in_view(run: &FirstPerson<'_>, mut drawn: StancePose, motion: &Motion) -> (f32, [f32; 2]) {
    let scene = run.scene;
    let sk = &scene.rig().skeleton;
    let weapon =
        drawn.fit.inverse() * scene.stance_fit(motion) * scene.first_person_weapon(motion, 0.0);
    let report = sk
        .hold_given(
            &mut drawn,
            motion,
            &scene.kit(true),
            weapon,
            0.0,
            Some(Scene::camera(motion)),
            None,
            Down::UP,
        )
        .unwrap();
    let tris = run.own_body(&drawn, &run.hidden_of(&report));
    let eye = motion.eye();
    let turn = Quat::from_rotation_y(motion.head_yaw_deg.to_radians())
        * Quat::from_rotation_x(motion.head_pitch_deg.to_radians());
    let (mut trunk, mut all) = (0, 0);
    for x in -8..=8 {
        for y in -5..=5 {
            let dir = turn * Vec3::new(x as f32 * 0.128, y as f32 * 0.115, -1.0).normalize();
            let nearest = tris
                .iter()
                .filter(|(t, _)| crosses(eye, dir, t))
                .map(|(t, j)| {
                    let n = (t[1] - t[0]).cross(t[2] - t[0]);
                    ((t[0] - eye).dot(n) / dir.dot(n), *j)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            all += 1;
            trunk += usize::from(nearest.is_some_and(|(_, j)| {
                let name = &sk.joints[usize::from(j)].name;
                ["spine", "pelvis", "clavicle"]
                    .iter()
                    .any(|part| name.starts_with(part))
            }));
        }
    }
    (
        trunk as f32 / all as f32,
        [report.right_miss_m, report.left_miss_m],
    )
}

fn looks(pitch_deg: f64, lean: f64) -> gamecraft_sim::Input {
    gamecraft_sim::Input {
        head_pitch_deg: pitch_deg,
        lean,
        ..Default::default()
    }
}

/// Looking down, the viewer's own body stands under its own eye, in every stance and lean: a
/// look down sees what a person sees and not into a chest the head of its clip is ahead of.
/// Crouched and 40 degrees down the trunk was a quarter of the picture. Level, nothing moves.
#[test]
fn looking_down_the_own_body_is_under_its_own_eye() {
    let scene = scene();
    for stance in ["stand", "crouch", "prone"] {
        for lean in [0.0, 1.0, -1.0] {
            for pitch in [30.0, 0.0, -20.0, -30.0, -40.0, -60.0, -80.0] {
                let input = asks(stance, &looks(pitch, lean));
                let mut shown = Vec::new();
                for follows in [false, true] {
                    let mut run = FirstPerson::new(&scene, follows);
                    for _ in 0..150 {
                        run.tick(&input);
                    }
                    let (drawn, motion, _, _) = run.tick(&input);
                    let off = own_eye_off(&scene, &drawn, &motion);
                    let (trunk, hands) = trunk_in_view(&run, drawn, &motion);
                    shown.push((Vec3::new(off.x, 0.0, off.z).length(), trunk, hands));
                }
                let [was, now] = [shown[0], shown[1]];
                println!("{stance}, lean {lean}, {pitch}: {was:.3?} before, {now:.3?} now");
                if pitch >= 0.0 {
                    assert_eq!(was, now, "{stance}, lean {lean}, {pitch}: nothing moves");
                    continue;
                }
                assert!(
                    now.0 < if pitch > -40.0 { was.0 } else { 0.001 },
                    "{stance}, lean {lean}, {pitch}: the own eye is {} m off",
                    now.0
                );
                assert!(
                    now.2[0] < 0.001 && now.2[1] <= was.2[1] + 0.02,
                    "{stance}, lean {lean}, {pitch}: the hands {:?}, {:?} before",
                    now.2,
                    was.2
                );
                if stance == "crouch" && pitch >= -40.0 {
                    let trunk = now.1;
                    assert!(
                        trunk < 0.02,
                        "lean {lean}, {pitch}: the trunk is {trunk} of it"
                    );
                }
                if stance == "crouch" && pitch == -40.0 && lean == 0.0 {
                    assert!(was.1 > 0.2, "the fault: {}", was.1);
                }
            }
        }
    }
}

/// Whether the point `at` is in a 16 to 9 picture of 70 degrees through the eyes in `motion`.
fn in_view(motion: &Motion, at: Vec3) -> bool {
    let turn = Quat::from_rotation_y(motion.head_yaw_deg.to_radians())
        * Quat::from_rotation_x(motion.head_pitch_deg.to_radians());
    let seen = turn.inverse() * (at - motion.eye());
    let half = 35f32.to_radians().tan() * -seen.z;
    seen.z < 0.0 && seen.y.abs() <= half && seen.x.abs() <= half * 16.0 / 9.0
}

/// The body goes under its eye smoothly: by a few centimetres a degree as the look goes down,
/// its hands on the weapon and its feet out of the picture for as long as they move, and back up
/// the same way; and through a change of stance or a lean with the look down its eye stays where
/// the view's is, so nothing jumps.
#[test]
fn the_own_body_goes_under_its_eye_without_a_jump() {
    let scene = scene();
    for (stance, lean) in ["stand", "crouch", "prone"]
        .into_iter()
        .flat_map(|stance| [0.0, 1.0, -1.0].map(|lean| (stance, lean)))
    {
        let mut run = FirstPerson::new(&scene, true);
        // The same body left where its clip has it.
        let mut left = FirstPerson::new(&scene, false);
        let mut last: Option<Vec3> = None;
        let (mut most, mut way, mut hand) = (0.0f32, 0.0f32, 0.0f32);
        for tick in 0..250 {
            // 50 degrees down and back up, a degree a tick.
            let down = 50 - (tick - 200i32).abs().min(50);
            let input = asks(stance, &looks(-f64::from(down), lean));
            let (drawn, motion, _, _) = run.tick(&input);
            let (stays, stays_motion, _, _) = left.tick(&input);
            let at = own_eye_off(&scene, &drawn, &motion);
            if tick <= 150 {
                last = Some(at);
                continue;
            }
            if let Some(last) = last.replace(at) {
                most = most.max((at - last).length());
            }
            if down < gamecraft_render::eye_follow::UNDER_EYE_DEG as i32 {
                let sk = &scene.rig().skeleton;
                for part in ["foot_l", "foot_r", "ball_l", "ball_r"] {
                    let foot = drawn.joint_position(sk, sk.joint(part).unwrap()).unwrap();
                    assert!(
                        !in_view(&motion, foot),
                        "{stance}, lean {lean}, {down} degrees down: {part} is seen while it moves"
                    );
                }
            }
            let shift = (drawn.fit.w_axis - stays.fit.w_axis).truncate();
            way = way.max(Vec3::new(shift.x, 0.0, shift.z).length());
            let (_, hands) = trunk_in_view(&run, drawn, &motion);
            let (_, were) = trunk_in_view(&left, stays, &stays_motion);
            hand = hand.max(hands[0] - were[0]).max(hands[1] - were[1]);
        }
        println!(
            "{stance}, lean {lean}: at most {most:.3} m a degree, {way:.3} m in all, the \
             hands {hand:.4} m further off the weapon"
        );
        assert!(most < 0.04, "{stance}, lean {lean}: {most} m in a degree");
        assert!(
            hand < 0.02,
            "{stance}, lean {lean}: a hand comes {hand} m off the weapon"
        );
    }
    for (from, to) in CHANGES {
        for (lean, leans) in [(0.0, 0.0), (0.0, 1.0), (1.0, -1.0)] {
            let mut run = FirstPerson::new(&scene, true);
            for _ in 0..150 {
                run.tick(&asks(from, &looks(-40.0, lean)));
            }
            let mut most = 0.0f32;
            for _ in 0..80 {
                let (drawn, motion, _, _) = run.tick(&asks(to, &looks(-40.0, leans)));
                let off = own_eye_off(&scene, &drawn, &motion);
                most = most.max(Vec3::new(off.x, 0.0, off.z).length());
            }
            println!("{from} to {to}, lean {lean} to {leans}: at most {most:.4} m off");
            assert!(
                most < 0.001,
                "{from} to {to}, lean {lean} to {leans}: {most} m"
            );
        }
    }
}
