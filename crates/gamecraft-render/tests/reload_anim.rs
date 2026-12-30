//! A reload the body plays by a clip of its own, and the hands where the weapon says
//! (`docs/design/held-weapon.md`, *Hands on a weapon* and *A reload the body plays*): the
//! mannequin with the test clips of `tools/characters/reload_clip.py` beside it reloads a weapon
//! of boxes, whose magazine goes with the hand, and the example weapon, whose own clip moves it.
//! Where the left palm is comes from the palette the renderer drew the body with, and is held
//! against its place on the weapon at five phases, standing, walking and crouched, in the third
//! person and through the eyes. The stills are `out/reload-anim-evidence/*.png`. The tests skip
//! without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

mod common;

use common::boxes::{HANDLE_GRIP, MAGAZINE_GRIP, box_weapon, held_as};
use common::soldier::{self, Adapter, BODY, WEAPON, flat, gpu, read, repo};
use gamecraft_engine::{GaitReload, GaitRun, GaitTick, GaitTrack};
use gamecraft_project::skin::HandOn;
use gamecraft_render::held::Held;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::reload::ReloadPose;
use gamecraft_render::reload_clip::FADE_S;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, PictureRequest, WorldRenderer, encode_png};
use gamecraft_sim::DT;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, HeightField, Model, Weapons, World,
};
use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const BOXES: &str = "models/box-weapon.glb";
/// The reload's whole time: longer than the clips, which are fitted to it.
const TOTAL_S: f64 = 2.4;
/// Five phases of the partial clip: on the handguard still, the magazine taken in its well, at
/// the pouch, seating the new one, and back on the handguard.
const PHASES: [(f64, HandOn); 5] = [
    (0.06, HandOn::Handguard),
    (0.27, HandOn::Magazine),
    (0.47, HandOn::Magazine),
    (0.66, HandOn::Magazine),
    (0.92, HandOn::Handguard),
];
/// The palm is on its place: within a centimetre.
const NEAR_M: f32 = 0.01;

/// The list beside the mannequin: the two clips, and when the left hand holds what.
fn list(names: [&str; 2]) -> Vec<u8> {
    let span = |on: &str, from_s: f64, to_s: f64| json!({"on": on, "from_s": from_s, "to_s": to_s});
    let list = json!({"gamecraft_clips": 1, "clips": [
        {"name": names[0], "clip": "reload.clip.json", "left_hand": [
            span("handguard", 0.0, 0.15), span("magazine", 0.4, 1.1),
            span("handguard", 1.35, 1.6)]},
        {"name": names[1], "clip": "reload-empty.clip.json", "left_hand": [
            span("handguard", 0.0, 0.15), span("magazine", 0.4, 1.1),
            span("charging_handle", 1.35, 1.6), span("handguard", 1.85, 2.1)]},
    ]});
    serde_json::to_vec(&list).unwrap()
}

/// What a pack writes on a weapon: the clips of the body, and the fingers on two places.
fn weapon(bytes: &[u8]) -> Vec<u8> {
    held_as(
        bytes,
        &[MAGAZINE_GRIP, HANDLE_GRIP],
        &json!({"reload_clip": "reload_rifle", "reload_empty_clip": "reload_rifle_empty"}),
        &[
            ("socket_handguard", json!({"index": [20, 30, 10]})),
            (
                "socket_magazine_grip",
                json!({"index": [35, 45, 20], "middle": [35, 45, 20], "thumb": [5, 10, 5]}),
            ),
        ],
    )
}

struct Scene {
    r: WorldRenderer,
    world: World,
    hf: HeightField,
    id: EntityId,
    body: ModelData,
    asset: &'static str,
    weapon: ModelData,
}

fn scene(gpu: &Adapter, asset: &'static str, bytes: Vec<u8>) -> Scene {
    let mut r = gpu.renderer();
    r.resize(640, 360);
    r.provide_asset(
        &format!("{BODY}.clips.json"),
        list(["reload_rifle", "reload_rifle_empty"]),
    );
    for file in ["reload.clip.json", "reload-empty.clip.json"] {
        r.provide_asset(
            &format!("characters/{file}"),
            read(&format!("crates/gamecraft-render/tests/fixtures/{file}")),
        );
    }
    r.provide_asset(asset, bytes.clone());
    let body_bytes = read("examples/characters/mannequin.glb");
    let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
    let (mut world, hf) = flat();
    let mut sockets = soldier::sockets_of(&[(BODY, &body_bytes)]);
    sockets.insert(asset.into(), summary.sockets.clone());
    world.set_model_sockets(sockets);
    world.set_model_holds(BTreeMap::from([(asset.to_string(), summary.held.clone())]));
    let id = world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of(BODY)),
                Component::Weapons(Weapons {
                    slots: vec![gamecraft_world::WeaponSlot {
                        model: Some(asset.into()),
                        ..soldier::slot("hand_r")
                    }],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    Scene {
        r,
        world,
        hf,
        id,
        body: model::parse(&body_bytes, &|_: &str| None).unwrap(),
        weapon: model::parse(&bytes, &|_: &str| None).unwrap(),
        asset,
    }
}

fn camera() -> Camera {
    Camera {
        position: [-1.1, 1.55, -1.5],
        target: [0.0, 1.15, -0.2],
        fov_y_deg: 45.0,
    }
}

fn reloading(done: f64, empty: bool) -> ReloadPose {
    ReloadPose {
        done,
        empty,
        total_s: TOTAL_S,
    }
}

impl Scene {
    /// The body does as `body` says and reloads as `reload` does, seen from outside or through
    /// its eyes.
    fn set(&mut self, body: BodyMotion, reload: Option<ReloadPose>, first: bool) {
        let id = self.id;
        self.r.set_bodies(BTreeMap::from([(id, body)]));
        self.r
            .set_reloads(reload.map(|r| (id, r)).into_iter().collect());
        self.r.set_followed_character(first.then_some(id));
        self.r.set_hidden_character(first.then_some(id));
        self.r
            .set_held(first.then(|| Held::settled(false).reloading(reload.map(|r| r.done))));
        let problems: Vec<String> = self.r.sync(&self.world, Some(&self.hf));
        let problems: Vec<&String> = problems
            .iter()
            .filter(|p| !p.contains("the file has no clip `prone_idle`"))
            .filter(|p| !p.contains("the file has no clip `crawl`"))
            // What a clip file of the list is, said and no problem.
            .filter(|p| !p.contains("is a clip file: it is played as it is"))
            .collect();
        assert!(problems.is_empty(), "{problems:?}");
    }

    fn view(&self, body: BodyMotion, first: bool) -> Camera {
        if !first {
            let mut camera = camera();
            if body.upright < 1.0 {
                camera.position[1] -= 0.45;
                camera.target[1] -= 0.45;
            }
            return camera;
        }
        let eye = body.motion(&Character::default(), 0.0).eye();
        let eye = eye.to_array().map(f64::from);
        Camera {
            position: eye,
            target: [eye[0], eye[1], eye[2] - 10.0],
            fov_y_deg: 90.0,
        }
    }

    /// The frame of the joint `name` in the world, from the palette the body was drawn with.
    fn joint(&self, name: &str) -> Mat4 {
        let sk = &self.body.rig.as_ref().unwrap().skeleton;
        let at = sk.joint(name).unwrap();
        self.r.character_palette(self.id).unwrap()[at] * sk.joints[at].inverse_bind.inverse()
    }

    /// The left palm in the weapon's own axes, where both were drawn.
    fn palm(&self) -> Mat4 {
        let local = self.world.model_sockets(BODY).unwrap()["hand_l"].local;
        let socket = mat(local.position, local.rotation);
        let weapon = self.r.hold_of(self.id).expect("it holds its weapon").weapon;
        weapon.inverse() * self.joint("hand_l") * socket
    }

    /// The place of the palm on the weapon that `on` names, at rest.
    fn rest(&self, on: HandOn) -> Mat4 {
        let name = match on {
            HandOn::Handguard => "handguard",
            HandOn::Magazine => "magazine_grip",
            HandOn::ChargingHandle => "handle_grip",
        };
        let s = &self.world.model_sockets(self.asset).unwrap()[name];
        mat(s.position, s.rotation)
    }

    /// How far the example weapon's own clip has `node` from its rest at `done`.
    fn clip_offset(&self, clip: &str, node: &str, done: f64) -> Vec3 {
        let a = self.weapon.animation.as_ref().unwrap();
        let clip = a.clips.iter().find(|c| c.name == clip).unwrap();
        let node = a.names.iter().position(|n| n.starts_with(node)).unwrap();
        let t = done * f64::from(clip.duration);
        let now = gamecraft_render::keyframes::sample(&a.rig, clip, t, false);
        a.rig.space(&now)[node].w_axis.truncate() - a.rig.rest_space()[node].w_axis.truncate()
    }

    fn offset(&self, node: &str) -> Vec3 {
        self.r
            .reload_offsets()
            .get(&(self.id, node.to_string()))
            .copied()
            .unwrap_or(Vec3::ZERO)
    }

    fn still(&mut self, camera: Camera, time_s: f64, name: &str) {
        let p = self
            .r
            .render(&PictureRequest {
                width: 960,
                height: 540,
                camera,
                time_s,
                shadow_filter: None,
                exposure: None,
            })
            .unwrap();
        let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
            .map_or_else(|| repo().join("out"), Into::into)
            .join("reload-anim-evidence");
        std::fs::create_dir_all(&dir).unwrap();
        let png = encode_png(&p.rgba, p.width, p.height).unwrap();
        std::fs::write(dir.join(name), png).unwrap();
    }
}

fn mat(position: [f64; 3], rotation: [f64; 4]) -> Mat4 {
    let q = rotation.map(|v| v as f32);
    Mat4::from_rotation_translation(
        Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize(),
        Vec3::from(position.map(|v| v as f32)),
    )
}

fn apart(a: Mat4, b: Mat4) -> (f32, f32) {
    let turn = |m: Mat4| m.to_scale_rotation_translation().1;
    (
        (a.w_axis - b.w_axis).truncate().length(),
        turn(a).angle_between(turn(b)).to_degrees(),
    )
}

fn stances() -> [(&'static str, BodyMotion); 3] {
    let standing = BodyMotion::default();
    [
        ("standing", standing),
        (
            "walking",
            BodyMotion {
                velocity: [0.0, 0.0, -1.4],
                ..standing
            },
        ),
        (
            "crouched",
            BodyMotion {
                upright: 0.67,
                ..standing
            },
        ),
    ]
}

/// At five phases of the reload, whatever the legs do, the left palm is within a centimetre of
/// its place on the weapon and turned as that is, in the third person and through the eyes,
/// which have it on the same place; and the magazine is in the hand: where the hand of the clip
/// takes it (the weapon of boxes), or the hand where the weapon's own clip has it.
#[test]
fn the_palm_is_on_the_weapon_through_the_reload_in_both_persons() {
    let Some((_guard, gpu)) = gpu() else { return };
    let example = read("examples/models/example-weapon.glb");
    for (asset, bytes) in [(BOXES, weapon(&box_weapon())), (WEAPON, weapon(&example))] {
        let mut s = scene(&gpu, asset, bytes);
        let mut t = 0.0;
        for (stance, body) in stances() {
            // Into the stance, without a reload.
            for _ in 0..5 {
                s.set(body, None, false);
                s.r.advance(camera(), t).unwrap();
                t += 0.2;
            }
            for (n, (done, on)) in PHASES.into_iter().enumerate() {
                let what = format!("{asset}, {stance}, at {done}");
                let mut palms = Vec::new();
                for first in [false, true] {
                    s.set(body, Some(reloading(done, false)), first);
                    let view = s.view(body, first);
                    s.r.advance(view, t).unwrap();
                    if asset == BOXES {
                        let person = if first { "first" } else { "third" };
                        s.still(view, t, &format!("{person}-{stance}-{n}.png"));
                    }
                    let report = s.r.hold_of(s.id).unwrap().report;
                    let did = report.reloaded.expect("the body's clip plays");
                    assert_eq!(did.on, Some(on), "{what}");
                    assert!(did.miss_m < NEAR_M, "{what}: {did:?}");
                    let moved = match (on, asset) {
                        (HandOn::Magazine, BOXES) => did.parts.unwrap().magazine,
                        (HandOn::Magazine, _) => {
                            Mat4::from_translation(s.clip_offset("reload", "magazine", done))
                        }
                        _ => Mat4::IDENTITY,
                    };
                    let (far, turned) = apart(s.palm(), moved * s.rest(on));
                    assert!(
                        far < NEAR_M && turned < 2.0,
                        "{what}, first person {first}: the palm is {far} m and {turned} \
                         degrees off its place"
                    );
                    palms.push(s.palm());
                    if asset == BOXES {
                        // Drawn where the hand has it, from the well to the pouch and back.
                        let drawn = s.offset("magazine");
                        assert!(
                            (drawn - moved.w_axis.truncate()).length() < 1e-4,
                            "{what}: drawn {drawn}"
                        );
                        let by_clip = match n {
                            1 => Vec3::new(0.0, -0.01, 0.0),
                            2 => Vec3::new(-0.12, -0.34, 0.16),
                            3 => Vec3::new(0.0, -0.02, 0.0),
                            _ => Vec3::ZERO,
                        };
                        assert!(
                            (drawn - by_clip).length() < 0.04,
                            "{what}: {drawn}, where the clip has it at {by_clip}"
                        );
                    }
                }
                let (far, turned) = apart(palms[0], palms[1]);
                assert!(far < NEAR_M && turned < 2.0, "{what}: {far} m between them");
            }
            t += 0.2;
        }
    }
}

/// A weapon that ran empty plays its other clip: the hand is on the charging handle and pulls
/// it back.
#[test]
fn an_empty_weapon_is_charged_by_its_own_clip() {
    let Some((_guard, gpu)) = gpu() else { return };
    let mut s = scene(&gpu, BOXES, weapon(&box_weapon()));
    let body = BodyMotion::default();
    // The clip of 2.1 s has the handle back at 1.5 s.
    s.set(body, Some(reloading(1.5 / 2.1, true)), false);
    s.r.advance(camera(), 0.0).unwrap();
    s.still(camera(), 0.0, "third-empty-handle.png");
    let did = s.r.hold_of(s.id).unwrap().report.reloaded.unwrap();
    assert_eq!(did.on, Some(HandOn::ChargingHandle));
    let pulled = s.offset("charging_handle");
    assert!(
        (pulled - Vec3::new(0.0, 0.0, 0.08)).length() < 0.02,
        "{pulled}"
    );
    let place = Mat4::from_translation(pulled) * s.rest(HandOn::ChargingHandle);
    let (far, _) = apart(s.palm(), place);
    assert!(far < NEAR_M, "{far}");
    assert_eq!(s.offset("magazine"), Vec3::ZERO, "seated");
}

/// A reload broken off blends out from where it was over [`FADE_S`], and is then the plain
/// hold; a still, which has the ticks and no frames, has the same pose at the same time.
#[test]
fn a_reload_broken_off_blends_out_in_frames_and_in_stills_alike() {
    let Some((_guard, gpu)) = gpu() else { return };
    let mut s = scene(&gpu, BOXES, weapon(&box_weapon()));
    let body = BodyMotion::default();
    let frame = |s: &mut Scene, reload: Option<ReloadPose>, t: f64| {
        s.set(body, reload, false);
        s.r.advance(camera(), t).unwrap();
        s.palm()
    };
    let plain = frame(&mut s, None, 0.0);
    let last = reloading(0.47, false);
    let at_pouch = frame(&mut s, Some(last), 1.0);
    assert!(apart(at_pouch, plain).0 > 0.2);
    let after = |ticks: u32| 1.0 + f64::from(ticks) * DT;
    let first = frame(&mut s, None, after(1));
    assert!(apart(first, at_pouch).0 < 0.03, "it does not jump");
    let half = (FADE_S / DT / 2.0) as u32;
    let mut between = Mat4::IDENTITY;
    for tick in 2..=half {
        between = frame(&mut s, None, after(tick));
    }
    assert!(apart(between, plain).0 > 0.03 && apart(between, at_pouch).0 > 0.03);
    let over = frame(&mut s, None, after(2 * half + 1));
    assert!(apart(over, plain).0 < 1e-4, "the plain hold again");

    // The same, half way out, of a host that takes a still there and drew nothing before.
    let mut still = scene(&gpu, BOXES, weapon(&box_weapon()));
    let tick = GaitTick {
        velocity: [0.0; 3],
        yaw_deg: 0.0,
        upright: 1.0,
        lean: 0.0,
        grounded: true,
        run: false,
        aiming: false,
        seated: false,
        swimming: false,
        under_water: false,
        carrying: false,
        dragging: false,
        down: false,
        dead: false,
    };
    let mut track = GaitTrack::default();
    track.runs.push_back(GaitRun { tick, ticks: 100 });
    track.reloads.push_back(GaitReload {
        tick: 100 - u64::from(half),
        reload: gamecraft_sim::Reload {
            done: last.done,
            total_s: last.total_s,
            left_s: (1.0 - last.done) * last.total_s,
            empty: last.empty,
        },
        slot: Some(0),
    });
    let at = 100.0 * DT;
    still
        .r
        .set_gaits(Some((at, BTreeMap::from([(still.id, track)]))));
    still.set(body, None, false);
    still.r.advance(camera(), at).unwrap();
    let (far, turned) = apart(still.palm(), between);
    assert!(far < 2e-3 && turned < 0.5, "{far} m, {turned} degrees");
}

/// A body whose model has no clip of that name reloads as it always did, and it is said once;
/// a lying one does too.
#[test]
fn a_body_without_the_clip_reloads_the_engine_s_own_way() {
    let Some((_guard, gpu)) = gpu() else { return };
    let mut palettes = Vec::new();
    for named in [true, false] {
        let hold = if named {
            json!({"reload_clip": "nothing_of_the_kind"})
        } else {
            Value::Null
        };
        let mut s = scene(&gpu, BOXES, held_as(&box_weapon(), &[], &hold, &[]));
        s.set(BodyMotion::default(), Some(reloading(0.36, false)), false);
        s.r.advance(camera(), 0.0).unwrap();
        assert!(s.r.hold_of(s.id).unwrap().report.reloaded.is_none());
        assert!(s.offset("magazine").length() > 0.1);
        palettes.push(s.r.character_palette(s.id).unwrap().to_vec());
        let problems = s.r.sync(&s.world, Some(&s.hf));
        let said: Vec<&String> = problems
            .iter()
            .filter(|p| p.contains("nothing_of_the_kind"))
            .collect();
        assert_eq!(said.len(), usize::from(named), "{problems:?}");
        if let Some(said) = said.first() {
            assert!(
                said.contains(
                    "`Soldier` reloads `models/box-weapon.glb`, whose file names the clip \
                     \"nothing_of_the_kind\" for its body; it is not in its model \
                     `characters/mannequin.glb`, whose clips are: "
                ) && said.contains("reload_rifle"),
                "{said}"
            );
        }
    }
    assert!(palettes[0] == palettes[1], "the same to the bit");

    let mut s = scene(&gpu, BOXES, weapon(&box_weapon()));
    let lying = BodyMotion {
        upright: 0.15,
        ..BodyMotion::default()
    };
    s.set(lying, Some(reloading(0.36, false)), false);
    s.r.advance(camera(), 0.0).unwrap();
    assert!(s.r.hold_of(s.id).unwrap().report.reloaded.is_none());
}

/// The fingers close as the weapon says at each place, and one it says nothing of as the engine
/// closes it.
#[test]
fn the_fingers_close_as_the_weapon_says() {
    let Some((_guard, gpu)) = gpu() else { return };
    let mut s = scene(&gpu, BOXES, weapon(&box_weapon()));
    let turn = |s: &Scene, under: &str, joint: &str| {
        let q = |m: Mat4| m.to_scale_rotation_translation().1;
        (q(s.joint(under)).inverse() * q(s.joint(joint)))
            .angle_between(Quat::IDENTITY)
            .to_degrees()
    };
    let near = |got: f32, wanted: f32, what: &str| {
        assert!((got - wanted).abs() < 0.5, "{what}: {got}, not {wanted}");
    };
    s.set(BodyMotion::default(), None, false);
    s.r.advance(camera(), 0.0).unwrap();
    near(turn(&s, "index_metacarpal_l", "index_01_l"), 20.0, "said");
    near(turn(&s, "index_01_l", "index_02_l"), 30.0, "said");
    near(
        turn(&s, "middle_metacarpal_l", "middle_01_l"),
        55.0,
        "the engine's",
    );
    near(
        turn(&s, "index_metacarpal_r", "index_01_r"),
        55.0,
        "the other hand",
    );
    s.set(BodyMotion::default(), Some(reloading(0.47, false)), false);
    s.r.advance(camera(), 1.0).unwrap();
    near(
        turn(&s, "index_metacarpal_l", "index_01_l"),
        35.0,
        "on the magazine",
    );
    near(turn(&s, "hand_l", "thumb_01_l"), 5.0, "on the magazine");
}
