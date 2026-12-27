//! Lying in the first person, the forearm that supports the weapon
//! (`docs/design/held-weapon.md`, *Prone in the first person*): a body lying behind a rifle
//! rests its elbows on the ground, about a shoulder's width apart, the support elbow under and
//! to the outside of the weapon, and its forearm rises to the handguard from below, so that it
//! is seen, if at all, at the lower edge of the picture. Here, without a picture, as
//! `tests/weapon_hold.rs` poses the viewer's own body: the simulation's posture, the
//! locomotion's clip, the body under its eye, and the weapon where the first person's view
//! draws it. A grid of rays through the picture says what share of it the support arm's
//! silhouette covers and whether the arm stands between the eye and the sight or the muzzle;
//! the joints say where the elbow is over the ground and how far the arm bends; the report
//! says how far the hands are from the weapon; the bones are measured. For every moment: at
//! the hip and through the sights, looking level, 15 up, 10, 20 and 40 down; flat and up on
//! the elbows; leaning left and right; crawling; on flat ground and up and down a slope of 20
//! degrees; a long and a short weapon; a reload. The pictures are
//! `tests/prone_forearm_picture.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]
mod common;

use gamecraft_render::foot_ik::{ElbowGround, GroundUnderFoot};
use gamecraft_render::held::{self, Held};
use gamecraft_render::hold::{Down, Grips, HoldKit, Reload};
use gamecraft_render::locomotion::LocomotionState;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, StancePose};
use gamecraft_render::rig::{BodyMotion, CharacterRig};
use gamecraft_sim::Input;
use gamecraft_sim::stance::Posture;
use gamecraft_world::held::Hold;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Socket, Terrain, TerrainSource, World,
};
use glam::{DVec3, Mat4, Quat, Vec3};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The field of view of a view through a character's eyes, degrees, vertical.
const FOV_DEG: f32 = 70.0;
/// The rays of a picture: 96 across, 54 down (16 to 9), each through the middle of its cell:
/// a ray is a 0.02 % share of the picture, so that an arm's edge over the middle of the view
/// is told from nothing.
const GRID: [usize; 2] = [96, 54];
/// Half the width of the window round the aim point, as a share of the half-picture
/// (`tests/common/first_person.rs`'s `SIGHT_WINDOW_PX`, 32 of 1280).
const SIGHT_WINDOW: f32 = 0.05;
/// A look this far down or steeper, degrees, is a look at the ground beside the shooter: the
/// middle of the picture is the ground there, and the arm at the eye's height is over it.
const STEEP_LOOK_DEG: f64 = 40.0;
/// How near the own body's skin may come to the eye, metres (`weapon_hold.rs` keeps 4 cm
/// with the head turned aside, 7 cm otherwise).
const NEAR_SKIN_M: f64 = 0.04;
/// The columns at each side of the picture where an arm coming in from a lower corner is
/// allowed to cross the middle line.
const EDGE_COLS: usize = 4;
/// The slope of the slope moments, degrees.
const SLOPE_DEG: f64 = 20.0;
/// How far a hand may be from its place on the weapon, metres (`check_hands`).
const HAND_MISS_M: f32 = 0.02;
/// How far the end of the support forearm's skin may stand from the start of the hand's,
/// metres: never an arm without a hand.
const WRIST_GAP_M: f32 = 0.01;

/// A matrix of a list, the identity beyond it.
fn matrix_at(mats: &[Mat4], i: usize) -> Mat4 {
    mats.get(i).copied().unwrap_or(Mat4::IDENTITY)
}

/// The rig's node of the joint `name`.
fn node_of(sk: &gamecraft_render::pose::Skeleton, name: &str) -> usize {
    let joint = sk.joint(name).unwrap_or_else(|| panic!("a joint `{name}`"));
    sk.node(Some(joint))
        .unwrap_or_else(|| panic!("the joint `{name}` is of the rig"))
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = repo().join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

// ---------------------------------------------------------------------------------------------
// The models and what the renderer would know of their sockets.

struct Scene {
    body: ModelData,
    /// The example weapon, read like the body.
    body_weapon: ModelData,
    /// What the viewer wears in the pictures, as the host hands it over: the armour's carrier
    /// and the gloves, skinned on the body's skeleton.
    worn: Vec<ModelData>,
    body_sockets: BTreeMap<String, Socket>,
    weapon_sockets: BTreeMap<String, Socket>,
    /// The stock's rear face in the weapon's own axes.
    stock_behind: f32,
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
    let weapon = model::parse(&weapon_bytes, &|_: &str| None).unwrap();
    // What the viewer wears in the pictures, as the host hands it over: the armour's carrier
    // (an olive box over the chest and the back, bound to `spine_03`) and the gloves.
    let worn = vec![
        model::parse(&common::first_person::vest(&[]), &|_: &str| None).unwrap(),
        model::parse(&common::first_person::gloves(), &|_: &str| None).unwrap(),
    ];
    Scene {
        worn,
        body_weapon: weapon.clone(),
        body: model::parse(&body_bytes, &|_: &str| None).unwrap(),
        body_sockets: sockets(&body_bytes),
        weapon_sockets: sockets(&weapon_bytes),
        stock_behind: weapon
            .prims
            .iter()
            .flat_map(|p| p.positions.iter().map(|v| v[2]))
            .fold(f32::NEG_INFINITY, f32::max),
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

/// A weapon's socket with its place along the weapon's axis (z) stretched by `length`: the
/// socket of a longer or a shorter weapon, as a model scaled along z would have it.
fn along(s: &Socket, length: f64) -> Mat4 {
    let m = frame(s);
    let z = m.w_axis.z * (length as f32 - 1.0);
    Mat4::from_translation(Vec3::new(0.0, 0.0, z)) * m
}

impl Scene {
    fn rig(&self) -> &CharacterRig {
        self.body.rig.as_ref().expect("the mannequin has a rig")
    }

    /// The kit the renderer builds for the example weapon at `length` times its own along
    /// its axis: mounted on `socket_hand_r` as a slot's model is, aimed on its `socket_sight`
    /// (the example weapon's first person declares that sight).
    fn kit(&self, length: f64) -> HoldKit {
        let rig = self.rig();
        let hand = rig
            .skeleton
            .node(rig.skeleton.joint("hand_r"))
            .expect("hand_r");
        let rest = rig.skeleton.rig.rest_space()[hand];
        let rel = frame(&self.body_sockets["hand_r"]);
        let grip = along(&self.weapon_sockets["grip_r"], length);
        let sight = along(&self.weapon_sockets["sight"], length)
            .w_axis
            .truncate();
        HoldKit {
            grips: Grips::default(),
            in_hand: rest.inverse() * rel * grip.inverse(),
            grip,
            handguard: Some(along(&self.weapon_sockets["handguard"], length)),
            left_socket: local(&self.body_sockets["hand_l"]),
            sight,
            eye_relief_m: 0.2,
            well: self
                .weapon_sockets
                .get("magazine_well")
                .map(|s| along(s, length)),
            handle: self
                .weapon_sockets
                .get("charging_handle")
                .map(|s| along(s, length)),
            butt: Some(Vec3::new(
                0.0,
                0.5 * sight.y,
                self.stock_behind * length as f32,
            )),
        }
    }

    /// The weapon's triangles in its own axes, `length` times its own along its axis.
    fn weapon(&self, length: f64) -> Vec<[Vec3; 3]> {
        let mut model = self.body_weapon.clone();
        for prim in &mut model.prims {
            for p in prim.positions.iter_mut() {
                p[2] *= length as f32;
            }
        }
        model
            .prims
            .iter()
            .flat_map(|prim| {
                prim.indices
                    .chunks(3)
                    .map(|t| {
                        [
                            Vec3::from(prim.positions[t[0] as usize]),
                            Vec3::from(prim.positions[t[1] as usize]),
                            Vec3::from(prim.positions[t[2] as usize]),
                        ]
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The muzzle, in the weapon's own axes.
    fn muzzle(&self, length: f64) -> Vec3 {
        along(&self.weapon_sockets["muzzle"], length)
            .w_axis
            .truncate()
    }

    /// Where the first person's hold places the weapon for a body looking as `motion` says
    /// ([`held::root_frame`], at the simulation's eye, where the window's camera is): over the
    /// entity, as the renderer draws it. The renderer hands it to `Skeleton::hold_given` with
    /// the world undone by the entity's frame and by the fit of the body as drawn.
    fn first_person_weapon(&self, motion: &Motion, held: Held, kit: &HoldKit) -> Mat4 {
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
            &Hold {
                sight_m: kit.sight.to_array().map(f64::from),
                ..Hold::default()
            },
        )
        .expect("finite numbers place the weapon");
        frame.as_mat4()
    }
}

// ---------------------------------------------------------------------------------------------
// The moments.

/// One moment of the lying first person.
#[derive(Clone)]
struct Moment {
    name: String,
    /// The view's weapon is at the sights.
    aiming: bool,
    input: Input,
    /// The ground rises ahead of the body by this many degrees (negative: it falls).
    slope_deg: f64,
    /// The weapon's length along its axis, as a multiple of the example's.
    length: f64,
    /// A reload under way, 0 to 1.
    reload: Option<f64>,
}

impl Moment {
    fn new(name: &str, aiming: bool, input: Input) -> Moment {
        Moment {
            name: name.into(),
            aiming,
            input,
            slope_deg: 0.0,
            length: 1.0,
            reload: None,
        }
    }
}

fn prone(height: f64, more: &Input) -> Input {
    Input {
        stance: gamecraft_sim::stance::Stance::Prone,
        stance_height: height,
        ..more.clone()
    }
}

/// Every moment of the brief: each for the weapon at the hip and at the sights.
fn moments() -> Vec<Moment> {
    let still = Input::default;
    let mut out = Vec::new();
    for aiming in [false, true] {
        let how = if aiming { "aimed" } else { "hip" };
        let hold = Input { aiming, ..still() };
        for pitch in [15.0, 0.0, -10.0, -20.0, -25.0, -30.0, -35.0, -40.0] {
            out.push(Moment::new(
                &format!("{how}, looking {pitch}, up on the elbows"),
                aiming,
                prone(
                    1.0,
                    &Input {
                        head_pitch_deg: pitch,
                        ..hold.clone()
                    },
                ),
            ));
        }
        for (height, notch) in [(0.0, "flat"), (0.5, "half up"), (1.0, "up on the elbows")] {
            out.push(Moment::new(
                &format!("{how}, looking level, {notch}"),
                aiming,
                prone(height, &hold),
            ));
        }
        for (lean, side) in [(-1.0, "left"), (1.0, "right")] {
            out.push(Moment::new(
                &format!("{how}, looking level, leaning {side}"),
                aiming,
                prone(
                    1.0,
                    &Input {
                        lean,
                        ..hold.clone()
                    },
                ),
            ));
        }
        out.push(Moment::new(
            &format!("{how}, looking level, crawling"),
            aiming,
            prone(
                1.0,
                &Input {
                    forward: 1.0,
                    ..hold.clone()
                },
            ),
        ));
        for (slope, way) in [(SLOPE_DEG, "up"), (-SLOPE_DEG, "down")] {
            let mut m = Moment::new(
                &format!("{how}, looking level, a slope of 20 degrees {way} ahead"),
                aiming,
                prone(1.0, &hold),
            );
            m.slope_deg = slope;
            out.push(m);
        }
        for (length, kind) in [(1.3, "long"), (0.7, "short")] {
            let mut m = Moment::new(
                &format!("{how}, looking level, a {kind} weapon"),
                aiming,
                prone(1.0, &hold.clone()),
            );
            m.length = length;
            out.push(m);
        }
    }
    let mut m = Moment::new(
        "aimed, looking level, reloading",
        true,
        prone(
            1.0,
            &Input {
                aiming: true,
                ..still()
            },
        ),
    );
    m.reload = Some(0.5);
    out.push(m);
    out
}

/// A world of a plane through the origin that rises towards -z (ahead of a body at the
/// origin facing -z) by `slope_deg`.
fn world(slope_deg: f64) -> World {
    let mut world = World::new("prone", 1);
    let half = 32.0;
    let rise = half * slope_deg.to_radians().tan();
    world.terrain = Some(Terrain {
        size_m: 2.0 * half,
        cell_m: 1.0,
        source: TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![rise, rise, -rise, -rise].into(),
        },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "hero".into(),
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

// ---------------------------------------------------------------------------------------------
// The viewer's own body over a run of the simulation, as the renderer poses it.

struct Viewer<'a> {
    scene: &'a Scene,
    sim: gamecraft_sim::Sim,
    id: EntityId,
    locomotion: LocomotionState,
}

impl<'a> Viewer<'a> {
    fn new(scene: &'a Scene, slope_deg: f64) -> Viewer<'a> {
        let w = world(slope_deg);
        let id = w.entities().next().unwrap().id;
        Viewer {
            scene,
            sim: gamecraft_sim::Sim::new(w).unwrap(),
            id,
            locomotion: LocomotionState::default(),
        }
    }

    fn tick(&mut self, input: &Input) -> (StancePose, Motion, Posture) {
        self.sim.set_input(self.id, input.clone()).unwrap();
        self.sim.step(1);
        self.pose(input)
    }

    /// The body as the first person draws it: the locomotion's clip under the simulation's
    /// posture, then under the eye ([`gamecraft_render::eye_follow`]).
    fn pose(&mut self, input: &Input) -> (StancePose, Motion, Posture) {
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
            aiming: input.aiming,
            ..BodyMotion::default()
        }
        .motion(&c, yaw);
        let rig = self.scene.rig();
        let set = rig.locomotion.as_ref().expect("locomotion clips");
        let pose = self
            .locomotion
            .step(set, &rig.skeleton, &motion, gamecraft_sim::DT);
        let mut drawn = pose.drawn;
        let reach = gamecraft_sim::stance::Stance::Prone.posture().reach(&c) as f32;
        rig.skeleton
            .follow_eye(&mut drawn, &motion, pose.made_for, reach);
        rig.skeleton
            .under_eye(&mut drawn, &motion, motion.head_pitch_deg);
        (drawn, motion, posture)
    }

    /// The entity's position and facing in the world.
    fn place(&self) -> ([f64; 3], f64) {
        let e = self.sim.world().entity(self.id).unwrap();
        (e.position, e.rotation_y_deg)
    }
}

// ---------------------------------------------------------------------------------------------
// The skin as the first person draws it, and rays through the picture.

type Tri = ([Vec3; 3], u16);

/// The triangles of the viewer's own body, the head and the neck hidden, each with the joint
/// that carries its first vertex.
/// A worn triangle that is not the torso: a glove, a box over a hand. It counts as the hand.
const GLOVE: u16 = u16::MAX - 1;

/// What the viewer wears, as the first person draws it: each skinned item with the body's
/// palette (the item's joints follow the wearer's, by name), in the world. A triangle carries
/// `u16::MAX`: not the body, not an arm; one bound to a hand [`GLOVE`].
/// Where the first person draws a hidden joint's skin: the point at the joint.
fn origin_in(sk: &gamecraft_render::pose::Skeleton, drawn: &StancePose, joint: usize) -> Vec3 {
    let globals = sk.rig.space(&drawn.pose.locals);
    let node = sk.node(Some(joint)).unwrap_or(0);
    drawn
        .fit
        .transform_point3(matrix_at(&globals, node).transform_point3(Vec3::ZERO))
}

fn worn_of(
    scene: &Scene,
    sk: &gamecraft_render::pose::Skeleton,
    drawn: &StancePose,
    hidden_set: &[usize],
) -> Vec<Tri> {
    // A worn item is skinned with the wearer's palette: a joint the first person hides
    // takes the item's skin on it into the point at the joint, as it does the body's.
    let shrunk: Vec<Option<Vec3>> = (0..sk.joints.len())
        .map(|j| hidden_set.contains(&j).then(|| origin_in(sk, drawn, j)))
        .collect();
    let globals = sk.rig.space(&drawn.pose.locals);
    let mut out = Vec::new();
    for item in &scene.worn {
        for prim in &item.prims {
            let Some(skin) = prim.skin else {
                continue;
            };
            let skin = item.skins.get(skin).expect("the prim's skin");
            // A glove: every joint the item's skin really weighs (a weight over zero) is a
            // hand's; the other slots of a vertex name the root with no weight.
            let on_a_hand = prim.joints.iter().zip(&prim.weights).all(|(js, ws)| {
                js.iter().zip(ws).filter(|(_, w)| **w > 0.0).all(|(j, _)| {
                    skin.follows
                        .get(usize::from(*j))
                        .is_some_and(|name| name.starts_with("hand_"))
                })
            });
            let mark = if on_a_hand { GLOVE } else { u16::MAX };
            // The item's joint `j` follows the wearer's joint of that name.
            let row_of = |j: u16| -> Option<Mat4> {
                let name = skin.follows.get(usize::from(j))?;
                let joint = sk.joint(name)?;
                let node = sk.node(Some(joint))?;
                Some(
                    drawn.fit
                        * matrix_at(&globals, node)
                        * matrix_at(&skin.inverse_bind, usize::from(j)),
                )
            };
            let at: Vec<Vec3> = prim
                .positions
                .iter()
                .enumerate()
                .map(|(v, p)| {
                    prim.joints[v]
                        .iter()
                        .zip(prim.weights[v])
                        .filter(|(_, w)| *w > 0.0)
                        .filter_map(|(&j, w)| {
                            let joint = sk.joint(skin.follows.get(usize::from(j))?)?;
                            match shrunk.get(joint).copied().flatten() {
                                Some(at) => Some(w * at),
                                None => row_of(j).map(|row| w * row.transform_point3((*p).into())),
                            }
                        })
                        .fold(Vec3::ZERO, |acc, p| acc + p)
                })
                .collect();
            for t in prim.indices.chunks(3) {
                let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
                out.push(([at[a], at[b], at[c]], mark));
            }
        }
    }
    out
}

fn own_body(scene: &Scene, drawn: &StancePose, hidden_set: &[usize]) -> Vec<Tri> {
    let sk = &scene.rig().skeleton;
    let globals = sk.rig.space(&drawn.pose.locals);
    let mut hidden = vec![false; sk.joints.len()];
    for j in hidden_set {
        if let Some(h) = hidden.get_mut(*j) {
            *h = true;
        }
    }
    let palette = sk.palette_hiding(&globals, drawn.fit, &hidden);
    let mut out = Vec::new();
    for prim in &scene.body.prims {
        if prim.joints.is_empty() {
            continue;
        }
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
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            let head = |i: usize| hidden.get(usize::from(prim.joints[i][0])) == Some(&true);
            if !(head(a) && head(b) && head(c)) {
                out.push(([at[a], at[b], at[c]], prim.joints[a][0]));
            }
        }
    }
    out
}

/// Whether a joint belongs to the arm of `side` (`l` or `r`): the upper arm, the forearm and
/// the hand with its fingers.
fn is_arm(sk: &CharacterRig, joint: u16, side: &str) -> bool {
    let name = sk
        .skeleton
        .joints
        .get(usize::from(joint))
        .map_or("", |j| j.name.as_str());
    let limb = ["upperarm", "lowerarm", "hand"]
        .iter()
        .any(|part| name.starts_with(part));
    let finger = ["thumb", "index", "middle", "ring", "pinky"]
        .iter()
        .any(|f| name.starts_with(f));
    (limb || finger) && name.ends_with(side)
}

/// How far along the unit `dir` the ray from `from` meets the triangle, if it does.
fn hit(from: Vec3, dir: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (*b - *a, *c - *a);
    let h = dir.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = from - *a;
    let u = s.dot(h) / det;
    let q = s.cross(e1);
    let v = dir.dot(q) / det;
    let t = e2.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 1e-5).then_some(t)
}

/// What a moment shows.
#[derive(Clone, Debug)]
struct Seen {
    name: String,
    /// The share of the picture the support arm's silhouette covers; of that, the share of
    /// the whole picture in the upper half; and the rays of it in the window round the sight.
    arm: f32,
    /// The share of the picture the arm takes above the middle of the view.
    arm_upper: f32,
    /// How many rows above the middle of the view the arm reaches away from the sides of
    /// the picture ([`EDGE_COLS`]): 0 none.
    arm_rows_over: usize,
    arm_window: usize,
    /// The whole own body's share of the picture.
    body: f32,
    /// The support arm stands between the eye and the sight / the muzzle.
    arm_before: [bool; 2],
    /// How far the right and the left hand are from the weapon, metres, and whether the
    /// support hand reached.
    hands: [f32; 2],
    /// How far the end of the support forearm's skin stands from the start of the hand's,
    /// metres ([`WRIST_GAP_M`] at most): the arm, the wrist and the hand are one, always.
    wrist_gap_m: f32,
    reached: bool,
    /// The support elbow over the ground under it, metres.
    elbow_over_ground: f32,
    /// How far the weapon came towards the eye along its bore, metres.
    pull_m: f32,
    /// The share of the picture of everything of the own body that is not an arm, a hand or
    /// a glove: the torso's skin and what it wears. Wanted: at most 1 %.
    torso: f32,
    /// The share of the picture where the torso or what it wears stands in front of the
    /// weapon. Wanted: none, ever.
    torso_before_weapon: f32,
    /// How near the nearest drawn surface of the own body comes to the eye, what it wears
    /// included, metres.
    nearest_surface_m: f32,
    /// How near the own body's skin comes to the eye, metres, and how many of its triangles
    /// are within [`NEAR_SKIN_M`] of it: the camera must not be in the chest.
    nearest_skin_m: f32,
    near_skin: usize,
    /// How far the support shoulder dropped, degrees.
    shoulder_sag_deg: f32,
    /// The support elbow's height below the line from its shoulder to its wrist, metres
    /// (negative: above it).
    bend: f32,
    /// The upper arm's and the forearm's lengths as posed, as shares of their own.
    bones: [f32; 2],
}

fn see(viewer: &mut Viewer, m: &Moment, settle: usize) -> Seen {
    for _ in 0..settle {
        viewer.tick(&m.input);
    }
    let (mut drawn, motion, posture) = viewer.tick(&m.input);
    let (at, yaw) = viewer.place();
    let scene = viewer.scene;
    let rig = scene.rig();
    let sk = &rig.skeleton;
    let kit = scene.kit(m.length);
    let held = Held::settled(m.aiming).lying(posture.lying());
    let weapon = drawn.fit.inverse() * scene.first_person_weapon(&motion, held, &kit);
    let reload = m.reload.map(|done| Reload {
        done: done as f32,
        empty: false,
    });
    // The ground under the support elbow, as the host hands it over from the picture before
    // ([`WorldRenderer::support_elbow`]): under where the elbow stood in the picture before,
    // on the plane the moment lies on. Two pictures, as the window draws them: the first pose
    // says where the elbow is, the second rests on it, and the ground under the rested elbow
    // is the one the third rests on (the plane under a point that moved is another plane).
    let facing = Quat::from_rotation_y((viewer.place().1 as f32).to_radians());
    let ground_under = |posed: &StancePose| -> Option<ElbowGround> {
        let globals = sk.rig.space(&posed.pose.locals);
        // The joint of the left forearm: the support elbow, over the entity and in its axes,
        // as the renderer hands it over.
        let in_fit = matrix_at(&globals, node_of(sk, "lowerarm_l")).transform_point3(Vec3::ZERO);
        let world = facing * posed.fit.transform_point3(in_fit)
            + Vec3::new(
                viewer.place().0[0] as f32,
                viewer.place().0[1] as f32,
                viewer.place().0[2] as f32,
            );
        let over = world
            - Vec3::new(
                viewer.place().0[0] as f32,
                viewer.place().0[1] as f32,
                viewer.place().0[2] as f32,
            );
        let at = facing.inverse() * over;
        let under = GroundUnderFoot {
            height_m: (-f64::from(world.z) * m.slope_deg.to_radians().tan() - viewer.place().0[1])
                as f32,
            normal: {
                let (sn, cs) = m.slope_deg.to_radians().sin_cos();
                [0.0, cs as f32, sn as f32]
            },
        }
        .in_axes_of(viewer.place().1);
        Some(ElbowGround {
            at,
            under,
            inwards: None,
        })
    };
    let mut ground = {
        let mut before = drawn.clone();
        sk.hold_given(
            &mut before,
            &motion,
            &kit,
            weapon,
            held.aim as f32,
            Some(motion.eye().as_dvec3()),
            reload,
            Down::UP,
        )
        .expect("the mannequin holds a weapon");
        ground_under(&before)
    };
    for _ in 0..2 {
        let mut once = drawn.clone();
        let _ = sk.hold_given_on(
            &mut once,
            &motion,
            &kit,
            weapon,
            held.aim as f32,
            Some(motion.eye().as_dvec3()),
            reload,
            Down::UP,
            ground,
        );
        ground = ground_under(&once);
    }
    let report = sk
        .hold_given_on(
            &mut drawn,
            &motion,
            &kit,
            weapon,
            held.aim as f32,
            Some(motion.eye().as_dvec3()),
            reload,
            Down::UP,
            ground,
        )
        .expect("the mannequin holds a weapon");

    // The world over the entity: the model's axes turned by the facing, moved to its place.
    let facing = Quat::from_rotation_y((yaw as f32).to_radians());
    let at = Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32);
    let to_world = |p: Vec3| facing * p + at;
    let ground_at = |p: Vec3| -f64::from(p.z) * m.slope_deg.to_radians().tan();

    // The joints of the support arm, in the world.
    let globals = sk.rig.space(&drawn.pose.locals);
    let joint = |name: &str| {
        let in_fit = matrix_at(&globals, node_of(sk, name)).transform_point3(Vec3::ZERO);
        to_world(drawn.fit.transform_point3(in_fit))
    };
    let (shoulder, elbow, wrist) = (joint("upperarm_l"), joint("lowerarm_l"), joint("hand_l"));
    let rest = sk.rig.rest_space();
    let rest_at = |name: &str| matrix_at(&rest, node_of(sk, name)).transform_point3(Vec3::ZERO);
    let scale = drawn.fit.x_axis.truncate().length();
    let own = |a: &str, b: &str| (rest_at(a) - rest_at(b)).length() * scale;
    let bones = [
        (elbow - shoulder).length() / own("lowerarm_l", "upperarm_l"),
        (wrist - elbow).length() / own("hand_l", "lowerarm_l"),
    ];
    let elbow_over_ground = elbow.y - ground_at(elbow) as f32;
    let span = wrist - shoulder;
    let foot =
        shoulder + span * ((elbow - shoulder).dot(span) / span.length_squared()).clamp(0.0, 1.0);
    let bend = foot.y - elbow.y;

    // The skin, and the rays.
    // What the first person draws of the own body, as the renderer does: the head and the
    // neck as nothing, lying from `LYING_HIDDEN_FROM` the upper body with them.
    let hidden_set: Vec<usize> = if report.lying {
        sk.lying_hidden()
    } else {
        sk.head_and_neck()
    };
    let tris: Vec<Tri> = own_body(scene, &drawn, &hidden_set)
        .into_iter()
        .map(|(t, j)| ([to_world(t[0]), to_world(t[1]), to_world(t[2])], j))
        .collect();
    let eye = to_world(motion.eye());
    // The skin the eye can meet: not what the first person draws as nothing (a point a
    // tenth of a millimetre at each hidden joint, behind the eye).
    let hidden: Vec<u16> = hidden_set.iter().map(|j| *j as u16).collect();
    // The hidden joints' skin is a point a tenth of a millimetre at each joint: no surface,
    // not in the picture (within the near plane or subpixel), so neither the rays nor the
    // eye's clearance meet it.
    let skin: Vec<Tri> = tris
        .iter()
        .filter(|(_, j)| !hidden.contains(j))
        .cloned()
        .collect();
    let all_tris: Vec<&Tri> = skin.iter().collect();

    // The end of the forearm's skin and the start of the hand's: the forearm's skin nearest
    // the wrist among its triangles that are not at the wrist joint, and the hand's skin
    // nearest to it. One, always: never more than [`WRIST_GAP_M`] apart.
    let hand_tris: Vec<&Tri> = skin
        .iter()
        .filter(|(_, j)| {
            is_arm(rig, *j, "l")
                && rig.skeleton.joints[usize::from(*j)]
                    .name
                    .starts_with("hand")
        })
        .collect();
    let forearm_tris: Vec<&Tri> = skin
        .iter()
        .filter(|(_, j)| {
            is_arm(rig, *j, "l")
                && !rig.skeleton.joints[usize::from(*j)]
                    .name
                    .starts_with("hand")
        })
        .collect();
    let nearest_between = |a: &[&Tri], b: &[&Tri]| -> f32 {
        let pa: Vec<Vec3> = a.iter().flat_map(|(t, _)| t.iter().copied()).collect();
        let pb: Vec<Vec3> = b.iter().flat_map(|(t, _)| t.iter().copied()).collect();
        pa.iter()
            .flat_map(|p| pb.iter().map(move |q| (p - q).length()))
            .fold(f32::INFINITY, f32::min)
    };
    let wrist_gap_m = nearest_between(&forearm_tris, &hand_tris);
    // What the body wears, and the weapon, in the world: the torso may not stand before the
    // weapon, and the eye's clearance is to the nearest surface, worn items included.
    let worn = worn_of(scene, sk, &drawn, &hidden_set)
        .into_iter()
        .map(|(t, j)| ([to_world(t[0]), to_world(t[1]), to_world(t[2])], j))
        .collect::<Vec<Tri>>();
    let worn_tris: Vec<&Tri> = worn.iter().collect();
    let in_world = drawn.fit * weapon;
    let weapon_tris: Vec<Tri> = scene
        .weapon(m.length)
        .iter()
        .map(|t| {
            (
                [
                    to_world(in_world.transform_point3(t[0])),
                    to_world(in_world.transform_point3(t[1])),
                    to_world(in_world.transform_point3(t[2])),
                ],
                0u16,
            )
        })
        .collect();
    let weapon_of: Vec<&Tri> = weapon_tris.iter().collect();
    let (arm, rest): (Vec<&Tri>, Vec<&Tri>) = all_tris
        .clone()
        .into_iter()
        .partition(|(_, j)| is_arm(rig, *j, "l"));
    let half = (FOV_DEG / 2.0).to_radians().tan();
    let nearest = |dir: Vec3, within: f32, of: &[&Tri]| -> Option<(f32, u16)> {
        of.iter()
            .filter_map(|(t, j)| hit(eye, dir, t).map(|d| (d, *j)))
            .filter(|(d, _)| *d < within)
            .min_by(|a, b| a.0.total_cmp(&b.0))
    };
    let view = facing * Quat::from_rotation_x(motion.head_pitch_deg.to_radians());
    let (mut n_arm, mut n_arm_upper, mut n_arm_window, mut n_body, mut all) = (0, 0, 0, 0, 0);
    let mut rows_over = 0usize;
    // The torso (its skin and what it wears) in the picture, and where it stands before the
    // weapon: along a ray, the torso is nearer than the weapon is.
    let (mut n_torso, mut n_torso_before_weapon) = (0usize, 0usize);
    for iy in 0..GRID[1] {
        for ix in 0..GRID[0] {
            let x = ((ix as f32 + 0.5) / GRID[0] as f32) * 2.0 - 1.0;
            let y = ((iy as f32 + 0.5) / GRID[1] as f32) * 2.0 - 1.0;
            let dir = view * Vec3::new(x * half * 16.0 / 9.0, y * half, -1.0).normalize();
            all += 1;
            // The nearest of the body along the ray: the arm's, unless the rest is nearer.
            let seen = match nearest(dir, f32::INFINITY, &arm) {
                Some((d, j)) => nearest(dir, d, &rest).map_or(j, |(_, k)| k),
                None => match nearest(dir, f32::INFINITY, &rest) {
                    Some((_, j)) => j,
                    None => continue,
                },
            };
            // The torso and what it wears along the ray (neither arm nor hand nor glove: the
            // trigger arm counts as an arm too), and the weapon behind it.
            let not_an_arm = |j: u16| !is_arm(rig, j, "l") && !is_arm(rig, j, "r");
            let torso_hit = nearest(dir, f32::INFINITY, &rest)
                .filter(|(_, j)| not_an_arm(*j))
                .or_else(|| nearest(dir, f32::INFINITY, &worn_tris).filter(|(_, j)| *j != GLOVE));
            if let Some((d_torso, _)) = torso_hit {
                n_torso += 1;
                if nearest(dir, f32::INFINITY, &weapon_of).is_some_and(|(d_w, _)| d_w > d_torso) {
                    n_torso_before_weapon += 1;
                }
            }
            n_body += 1;
            if is_arm(rig, seen, "l") {
                n_arm += 1;
                n_arm_upper += usize::from(y > 0.0);
                // The arm's rays over the middle, but for the edge it comes in at the
                // side of the view with (within [`EDGE_COLS`] of the picture's side): an arm
                // from the lower corner crosses the middle line at that side and nowhere else.
                if y > 0.0 && ix >= EDGE_COLS && ix < GRID[0] - EDGE_COLS {
                    rows_over = rows_over.max(iy - GRID[1] / 2 + 1);
                }
                n_arm_window +=
                    usize::from(x.abs() < SIGHT_WINDOW && y.abs() * 9.0 / 16.0 < SIGHT_WINDOW);
            }
        }
    }
    // Between the eye and the sight, and the eye and the muzzle: the nearest of the body
    // along the way is the arm's.
    let in_world = drawn.fit * weapon;
    let (sight, muzzle) = (
        to_world(in_world.transform_point3(kit.sight)),
        to_world(in_world.transform_point3(scene.muzzle(m.length))),
    );
    let before = |target: Vec3| -> bool {
        let to = target - eye;
        let d = to.length();
        matches!(nearest(to / d, d - 1e-4, &all_tris), Some((_, j)) if is_arm(rig, j, "l"))
    };
    Seen {
        name: m.name.clone(),
        arm: n_arm as f32 / all as f32,
        arm_upper: n_arm_upper as f32 / all as f32,
        arm_rows_over: rows_over,
        arm_window: n_arm_window,
        body: n_body as f32 / all as f32,
        arm_before: [before(sight), before(muzzle)],
        hands: [report.right_miss_m, report.left_miss_m],
        wrist_gap_m,
        reached: report.left_reached,
        elbow_over_ground,
        pull_m: report.pull_m,
        shoulder_sag_deg: report.shoulder_sag_deg,
        torso: n_torso as f32 / all as f32,
        torso_before_weapon: n_torso_before_weapon as f32 / all as f32,
        nearest_surface_m: skin
            .iter()
            .chain(worn.iter())
            .filter(|(_, j)| !is_arm(rig, *j, "l") && !is_arm(rig, *j, "r") && *j != GLOVE)
            .map(|(t, _)| distance_to(eye, t))
            .fold(f32::INFINITY, f32::min),
        nearest_skin_m: skin
            .iter()
            .map(|(t, _)| distance_to(eye, t))
            .fold(f32::INFINITY, f32::min),
        near_skin: skin
            .iter()
            .filter(|(t, _)| distance_to(eye, t) < NEAR_SKIN_M as f32)
            .count(),
        bend,
        bones,
    }
}

/// The distance from `p` to a triangle, to its inside and to its edges.
fn distance_to(p: Vec3, &[a, b, c]: &[Vec3; 3]) -> f32 {
    let n = (b - a).cross(c - a);
    if n.length_squared() > 1e-16 {
        let n = n.normalize();
        let at = p - n * n.dot(p - a);
        let side = |u: Vec3, v: Vec3| (v - u).cross(at - u).dot(n) >= 0.0;
        if side(a, b) && side(b, c) && side(c, a) {
            return (p - at).length();
        }
    }
    let edge = |u: Vec3, v: Vec3| {
        let d = v - u;
        let t = ((p - u).dot(d) / d.length_squared().max(1e-16)).clamp(0.0, 1.0);
        (p - (u + d * t)).length()
    };
    edge(a, b).min(edge(b, c)).min(edge(c, a))
}

/// One line of the table.
fn line(s: &Seen) -> String {
    let says = |b: bool| if b { "arm" } else { "-" };
    format!(
        "{:<44} arm {:>4.1} % (upper {:>4.1}, window {:>2}) body {:>4.1} % | before sight {:>3} \
         muzzle {:>3} | hands {:.3} {:.3} {:>7} | elbow {:+.3} m over the ground, {:.3} m \
         below the line | weapon {:.3} m, shoulder sag {:.1} deg | torso {:>4.1} % ({:>4.1} % before the \
         weapon), surface near {:.3} m, skin near {:.3} m, {} within 4 cm | wrist gap {:.3} | bones {:.4} {:.4}",
        s.name,
        s.arm * 100.0,
        s.arm_upper * 100.0,
        s.arm_window,
        s.body * 100.0,
        says(s.arm_before[0]),
        says(s.arm_before[1]),
        s.hands[0],
        s.hands[1],
        if s.reached { "reached" } else { "short" },
        s.elbow_over_ground,
        s.bend,
        s.pull_m,
        s.shoulder_sag_deg,
        s.torso * 100.0,
        s.torso_before_weapon * 100.0,
        s.nearest_surface_m,
        s.nearest_skin_m,
        s.near_skin,
        s.wrist_gap_m,
        s.bones[0],
        s.bones[1],
    )
}

/// Every moment of the brief, measured: both hands on the weapon, the support arm out of the
/// way of the sight and the muzzle and of the sight's window, nothing of it in the upper half
/// of the picture, the elbow never through the ground, and every bone its own length.
#[test]
fn lying_in_the_first_person_the_support_arm_rises_from_below() {
    let scene = scene();
    let mut wrong = Vec::new();
    for m in moments() {
        let mut viewer = Viewer::new(&scene, m.slope_deg);
        let seen = see(&mut viewer, &m, 150);
        println!("{}", line(&seen));
        let mut check = |bad: bool, what: &str| {
            if bad {
                wrong.push(format!("{}: {what}", seen.name));
            }
        };
        check(
            seen.hands[0] >= HAND_MISS_M || seen.hands[1] >= HAND_MISS_M || !seen.reached,
            "a hand is off the weapon",
        );
        check(
            !(seen.wrist_gap_m.is_finite()) || seen.wrist_gap_m > WRIST_GAP_M,
            "the forearm ends without a hand on it",
        );
        let slope_ahead = m.slope_deg > 0.0;
        if !slope_ahead {
            check(
                seen.arm_before[0],
                "the support arm stands between the eye and the sight",
            );
            check(
                seen.arm_before[1],
                "the support arm stands between the eye and the muzzle",
            );
        }
        // A slope that rises ahead of the body: the simulation lays a lying body level, and
        // does not turn it with the ground under it (`foot_ik` does nothing for a prone body),
        // so the elbow rests, 30 cm ahead, on ground that stands higher than the line from the
        // shoulder to the hand. The forearm rises with the slope, over the middle of the view,
        // at the hip over the sight; the plane the host hands over is the one under where the
        // elbow stood, and on a 20-degree slope the ground under the elbow's own place may
        // stand a centimetre over it (within the forearm's radius, `ELBOW_CLEARANCE_M`). The
        // picture of such a moment is drawn (`prone_forearm_picture`), and
        // `design/held-weapon.md` says so.
        // The arm stays under the middle of the picture while the view is level enough for
        // that middle to be the horizon (`STEEP_LOOK_DEG`): from 40 degrees down the view is
        // turned to the ground at the shooter's own side, and a shoulder at the eye's height
        // is over it, as a person's is who looks at their feet; the sight and the window
        // round it stay free. (`prone_forearm_picture` draws it.)
        let steep = m.input.head_pitch_deg <= -STEEP_LOOK_DEG;
        // The body's skin stays clear of the eye (`NEAR_SKIN_M`) except where the view is
        // turned into the body's own side: from 40 degrees down, and leaning on the support
        // arm's side, which rolls the chest up under the eye. Both are looks at the ground
        // beside the shooter, where the chest is what a person sees of themselves; the sight
        // and the window round it stay free.
        let into_the_body = steep || m.input.lean < 0.0;
        if !slope_ahead && !steep {
            check(
                seen.arm_rows_over > 0,
                "the support arm is in the upper half",
            );
        }
        if !slope_ahead {
            check(
                m.aiming && seen.arm_window > 0,
                "the support arm is in the window round the sight",
            );
            if !into_the_body {
                check(
                    seen.nearest_skin_m < NEAR_SKIN_M as f32,
                    "the own body's skin is at the eye",
                );
            }
        }
        // Never through the ground; on a slope that rises ahead (an exception above) the
        // plane the host hands over stands a picture behind the elbow the sag lowered, and
        // the joint may come that far under the ground of its own place: a forearm's radius.
        let through = if slope_ahead { 0.05 } else { 0.005 };
        check(
            seen.elbow_over_ground < -through,
            "the elbow is through the ground",
        );
        check(
            seen.bones.iter().any(|b| (b - 1.0).abs() > 1e-3),
            "a bone changed length",
        );
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// Two ways with nothing to leap on. **A look going down** from level to 45 degrees in steps of
/// half a degree, aimed and at the hip: the support elbow rests inwards at every look (a
/// shooter who lies puts it under the weapon), so it moves with the weapon alone, and a step
/// moves the elbow and the wrist at most a bound. **The way of lying down** (`lie` 0 to 1 in
/// steps of a twentieth): the rest comes in with that share, as the rest itself does, so a
/// step moves the elbow at most a twentieth of the way between the elbow without a rest and
/// the rested one, and a centimetre for the solve's own noise. The bounds are derived, not
/// tuned: the rest's share is a lerp, whose slope is 1.
#[test]
fn a_look_going_down_and_the_way_of_lying_down_move_the_support_elbow_by_a_bound_a_step() {
    let scene = scene();
    // The support elbow and the wrist after the hold, the body lying `lie` (0 to 1, by the
    // upright it comes from), looking `pitch_deg`, the ground under the elbow taken from the
    // pose before, as the window hands it over ([`WorldRenderer::support_elbow`]).
    // The same, for a viewer as it is (a change of stance tick by tick).
    let arm_at = |viewer: &mut Viewer, input: &Input, inwards: Option<bool>| -> (Vec3, Vec3) {
        let (mut drawn, motion, posture) = viewer.pose(input);
        let aiming = input.aiming;
        let sk = &scene.rig().skeleton;
        let kit = scene.kit(1.0);
        let held = Held::settled(aiming).lying(posture.lying());
        let weapon = drawn.fit.inverse() * scene.first_person_weapon(&motion, held, &kit);
        // A joint with its pose's own fit (every pose of one body has the same).
        let joint = |posed: &StancePose, name: &str| {
            let globals = sk.rig.space(&posed.pose.locals);
            let fit = posed.fit;
            fit.transform_point3(
                matrix_at(&globals, node_of(sk, name)).transform_point3(Vec3::ZERO),
            )
        };
        let ground_under = |posed: &StancePose| {
            Some(ElbowGround {
                at: joint(posed, "lowerarm_l"),
                under: GroundUnderFoot {
                    height_m: 0.0,
                    normal: [0.0, 1.0, 0.0],
                },
                inwards,
            })
        };
        let mut ground = ground_under(&drawn);
        for _ in 0..2 {
            let mut once = drawn.clone();
            let _ = sk.hold_given_on(
                &mut once,
                &motion,
                &kit,
                weapon,
                held.aim as f32,
                Some(motion.eye().as_dvec3()),
                None,
                Down::UP,
                ground,
            );
            ground = ground_under(&once);
        }
        let report = sk.hold_given_on(
            &mut drawn,
            &motion,
            &kit,
            weapon,
            held.aim as f32,
            Some(motion.eye().as_dvec3()),
            None,
            Down::UP,
            ground,
        );
        if std::env::var_os("GAMECRAFT_PRONE_DEBUG").is_some()
            && let Some(report) = report
        {
            eprintln!(
                "  hold: left miss {:.3}, reached {}, pull {:.3}, lying {}",
                report.left_miss_m, report.left_reached, report.pull_m, report.lying
            );
        }
        (joint(&drawn, "lowerarm_l"), joint(&drawn, "hand_l"))
    };
    // The support elbow and the wrist after the hold of a body settled on `input` from a fresh
    // viewer, the ground under the elbow taken from the pose before, as the window hands it
    // over ([`WorldRenderer::support_elbow`]).
    let arm_settled = |input: &Input| -> (Vec3, Vec3) {
        let mut viewer = Viewer::new(&scene, 0.0);
        for _ in 0..150 {
            viewer.tick(input);
        }
        arm_at(&mut viewer, input, None)
    };
    // The most one step moves the elbow or the wrist along `looks`, against a bound.
    let worst_along = |how: &str, looks: Vec<(f64, f64)>| -> (f32, f64, f64) {
        let (mut worst, mut at_worst) = (0.0f32, 0.0f64);
        let mut before: Option<(Vec3, Vec3)> = None;
        for &(lie, pitch) in &looks {
            let input = Input {
                aiming: how == "aimed",
                head_pitch_deg: pitch,
                ..prone(lie, &Input::default())
            };
            let now = arm_settled(&input);
            if let Some(before) = before
                && (now.0 - before.0).length().max((now.1 - before.1).length()) > worst
            {
                worst = (now.0 - before.0).length().max((now.1 - before.1).length());
                at_worst = pitch;
            }
            before = Some(now);
        }
        (worst, at_worst, 0.0)
    };
    for aiming in [true, false] {
        let how = if aiming { "aimed" } else { "hip" };
        // A look going down: nothing of the rest changes with it, so a step moves the arm by
        // what the weapon moves, a bound of a centimetre a half degree (the weapon's own
        // swing with the look, 0.5 m ahead of the eye, is 4 mm a half degree).
        let looks: Vec<(f64, f64)> = {
            let mut v = Vec::new();
            let mut pitch = 0.0;
            while pitch >= -45.0 {
                v.push((1.0, pitch));
                pitch -= 0.5;
            }
            v
        };
        let (worst, at_worst, _) = worst_along(how, looks);
        let bound_m = 0.012;
        println!(
            "{how}, a look going down: the most a step moved {:.3} m at {:.1} deg; the bound {bound_m:.3} m",
            worst, at_worst
        );
        assert!(
            worst <= bound_m,
            "{how}, a look going down: the support elbow or the wrist moved {worst:.3} m in one step of half a degree at {at_worst} degrees down; the bound is {bound_m:.3} m"
        );
        // The way of lying down: a change of stance from the crouch to prone, tick by tick, as
        // the simulation makes it, the elbow measured from the wrist (the wrist is where the
        // weapon puts it, and the weapon sinks with the body and comes towards the eye as the
        // hand grows short: that is the weapon's move, not the rest's). The rest inwards is
        // measured against the rest outwards, as it was before: it may not move the elbow more
        // than that did, and a centimetre for the solve's own noise.
        let lying_down = |rest: Option<bool>| -> (f32, f32, usize) {
            let mut viewer = Viewer::new(&scene, 0.0);
            let crouch = Input {
                aiming,
                stance: gamecraft_sim::stance::Stance::Crouch,
                stance_height: gamecraft_sim::stance::Stance::Crouch.default_height(),
                ..Input::default()
            };
            for _ in 0..150 {
                viewer.tick(&crouch);
            }
            let from_wrist = |arm: (Vec3, Vec3)| arm.0 - arm.1;
            let start = from_wrist(arm_at(&mut viewer, &crouch, rest));
            let down = Input {
                stance: gamecraft_sim::stance::Stance::Prone,
                stance_height: gamecraft_sim::stance::Stance::Prone.default_height(),
                ..crouch.clone()
            };
            let (mut before, mut ticks, mut worst) = (start, 0usize, 0.0f32);
            let mut still = 0;
            while ticks < 300 && still < 20 {
                let now = from_wrist(arm_at(&mut viewer, &down, rest));
                viewer.tick(&down);
                ticks += 1;
                let moved = (now - before).length();
                worst = worst.max(moved);
                still = if moved < 1e-4 { still + 1 } else { 0 };
                before = now;
            }
            ((before - start).length(), worst, ticks)
        };
        let (out_way, out_worst, out_ticks) = lying_down(Some(false));
        let (in_way, in_worst, in_ticks) = lying_down(Some(true));
        let bound_m = out_worst + 0.012;
        println!(
            "{how}, the way of lying down: the elbow's way from the wrist {in_way:.3} m over {in_ticks} ticks, the most a tick moved {in_worst:.3} m; outwards, as before: {out_way:.3} m over {out_ticks} ticks, the most a tick {out_worst:.3} m; the bound {bound_m:.3} m"
        );
        assert!(
            in_worst <= bound_m,
            "{how}, the way of lying down: with the elbow resting inwards the elbow moved {in_worst:.3} m from the wrist in one tick, and {out_worst:.3} m with it resting outwards; the bound is {bound_m:.3} m"
        );
    }
}
