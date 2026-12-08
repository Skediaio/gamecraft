//! Gear on a wearer for the picture tests of it: the worlds, the views, the clock, the
//! oracle and the checks that `tests/gear_worn.rs`, `tests/helmet_look.rs` and
//! `tests/gear_poses.rs` share. The three were one file, `tests/gear_worn.rs`, until
//! 2026-12-07: at 4965 s on a hosted runner it was the floor of the gate, and was split by
//! subject into three of about the same cost, since a rigid helmet followed through a look
//! drew two thirds of its pictures. The pictures are 1280x720; a check that needs pixels
//! reads a window of them ([`common::first_person::differing_in`]), and the clock runs
//! without drawing where nothing is looked at.

#![allow(dead_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use super::first_person::differing_in;
use super::soldier::*;

use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, WorldRenderer};
use gamecraft_world::gear::Worn;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Model, Weapons, World};
use glam::{DVec3, Mat4, Quat, Vec3};
use std::collections::BTreeMap;

/// A soldier at the origin with the example weapon in his right hand, wearing `wears`.
pub fn armed_with(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, &read("examples/models/example-weapon.glb")),
        (HELMET, &helmet()),
    ]));
    let mut model = Model::of(BODY);
    model.wears = wears;
    let id = world
        .add_entity(EntityDraft {
            name: "Armed".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
                Component::Weapons(Weapons {
                    slots: vec![slot("hand_r")],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

/// A view of a soldier at the origin whole, from its right side: what the pictures settle in.
pub fn wide() -> Camera {
    views(0.9, 0.0, 4.5)[0].1
}

/// Views close on a head whose `socket_head` is at `socket`: from its right side, and from its
/// front right.
pub fn head_views(socket: Vec3) -> [(&'static str, Camera); 2] {
    let target = socket + Vec3::new(0.0, -0.08, -0.014);
    let cam = |offset: Vec3| Camera {
        position: (target + offset).to_array().map(f64::from),
        target: target.to_array().map(f64::from),
        fov_y_deg: 38.0,
    };
    [
        ("side", cam(Vec3::new(2.2, 0.1, 0.0))),
        ("front34", cam(Vec3::new(1.6, 0.25, -1.6))),
    ]
}

/// Where a world point lands in the 1280 by 720 picture of `camera`: (x, y) in pixels, with the
/// distance to the eye.
pub fn pixel(camera: &Camera, p: Vec3) -> (f64, f64, f64) {
    let at = |v: [f64; 3]| DVec3::from(v);
    let forward = (at(camera.target) - at(camera.position)).normalize();
    let right = forward.cross(DVec3::Y).normalize();
    let up = right.cross(forward);
    let d = p.as_dvec3() - at(camera.position);
    let (x, y, z) = (d.dot(right), d.dot(up), d.dot(forward));
    let f = 360.0 / (camera.fov_y_deg.to_radians() / 2.0).tan();
    (640.0 + f * x / z, 360.0 - f * y / z, z)
}

/// The window's half-width in pixels for `metres` at the distance `z`.
pub fn half_px(metres: f64, camera: &Camera, z: f64) -> f64 {
    metres / (z * (camera.fov_y_deg.to_radians() / 2.0).tan()) * 360.0
}

/// When every picture of a synced world starts: the same for the one with the helmet and the
/// one without, so that both play the same steps from their sync (no time passes between two
/// worlds: the clock is put back).
pub const T0: f64 = 1.2;

/// The world synced and the soldier posed in `motion` by the clock run after the clips faded
/// in: when the last of those steps was taken. A picture asked for afterwards at that time
/// poses the soldier as the steps left it (no time passes), from any camera.
pub fn settled(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    motion: BodyMotion,
) -> f64 {
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_bodies(BTreeMap::from([(id, motion)]));
    settle_clock(r, T0)
}

/// The clock from `t0` until the clips have faded in (as [`settled`] waits), drawing nothing:
/// the time reached. Only the pictures that are looked at are drawn.
pub fn settle_clock(r: &mut WorldRenderer, t0: f64) -> f64 {
    let mut t = t0;
    r.advance(wide(), t).unwrap();
    for _ in 0..6 {
        t += 0.2;
        r.advance(wide(), t).unwrap();
    }
    t
}

/// The oracle of the worn helmet: the index of the head joint among the mannequin's, and the
/// frame of the body's `socket_head` where it rests in the model (its position and its turn):
/// the helmet's origin is carried as a vertex of the head bound to the joint is, the joint's
/// row of the palette over this frame.
pub type Oracle = (usize, Mat4, Vec3);

pub fn head_oracle() -> Oracle {
    let bytes = read("examples/characters/mannequin.glb");
    let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    let skeleton = summary.skeleton.expect("the mannequin has a skeleton");
    assert!(
        skeleton.bind_is_rest,
        "the oracle reads the palette as the joint's posed frame over its rest one"
    );
    let head = skeleton
        .names
        .iter()
        .position(|n| n == "head")
        .expect("a head joint");
    let (mut world, _) = flat();
    world.set_model_sockets(sockets_of(&[(BODY, &bytes)]));
    let socket = world.all_model_sockets()[BODY]["head"].clone();
    assert_eq!(socket.joint.as_deref(), Some("head"), "the socket's joint");
    let rest = Vec3::from(socket.position.map(|v| v as f32));
    let in_model = Mat4::from_rotation_translation(
        Quat::from_xyzw(
            socket.rotation[0] as f32,
            socket.rotation[1] as f32,
            socket.rotation[2] as f32,
            socket.rotation[3] as f32,
        ),
        rest,
    );
    (head, in_model, rest)
}

/// A soldier whose helmet is followed through a look ([`helmet_follows_the_head`]): the same
/// one `with` the helmet on and `without` it, standing or crouched (`upright`), its weapon at
/// the hip or `aiming`, and the `name` its stills have.
pub struct Helmeted {
    pub name: &'static str,
    pub with: (World, gamecraft_world::HeightField, EntityId),
    pub without: (World, gamecraft_world::HeightField, EntityId),
    pub upright: f32,
    pub aiming: bool,
}

impl Helmeted {
    /// A soldier without a weapon.
    pub fn bare() -> Helmeted {
        Helmeted {
            name: "bare",
            with: dressed(vec![helmet_item()]),
            without: dressed(vec![]),
            upright: 1.0,
            aiming: false,
        }
    }

    /// A soldier with the example weapon in his hands: at the hip or `aiming`, standing
    /// (`upright` 1) or crouched.
    pub fn armed(upright: f32, aiming: bool) -> Helmeted {
        let name = if upright == 1.0 {
            if aiming { "aimed" } else { "hip" }
        } else {
            "crouched-aimed"
        };
        Helmeted {
            name,
            with: armed_with(vec![helmet_item()]),
            without: armed_with(vec![]),
            upright,
            aiming,
        }
    }
}

/// A rigid helmet follows the head it is worn on through a look or an aim: its origin is the
/// body's `socket_head` carried by the head's joint as the last picture posed it, within 2 cm,
/// and its crown turns with the head, looked 45 degrees down, level and 45 degrees up, for
/// each soldier in `wearers` (bare, the weapon at the hip and aimed, standing and crouched:
/// `tests/gear_worn.rs`, `tests/helmet_look.rs` and `tests/gear_poses.rs` each pass theirs).
/// The oracle is what a vertex of the head bound to the joint gets, the joint's row of the
/// palette (its pose over its bind pose, which is the mannequin's rest pose) over the socket's
/// frame where it rests in the model: a socket is rigidly on the joint's node. And the picture
/// is asked too: what the helmet's box changes in the picture lies round that place, not round
/// another (where the unpitched head has it, a helmet that stayed there or took the head's turn
/// about another pivot would be drawn). A helmet that stayed where the unpitched head has it is
/// further off at 45 degrees, most of all crouched.
pub fn helmet_follows_the_head(adapter: &Adapter, wearers: &[Helmeted]) {
    let (head, in_model, rest) = head_oracle();
    // One renderer for them all: the clock is put back at each world (nothing passes between
    // two), as it was while the four were one test.
    let mut r = gear_renderer(adapter);
    for wearer in wearers {
        let Helmeted {
            name,
            with,
            without,
            upright,
            aiming,
        } = wearer;
        let (with, hf, id) = with;
        let (without, _, plain_id) = without;
        for pitch in [-45.0f32, 0.0, 45.0] {
            let motion = body(*upright, *aiming, pitch);
            let drawn = settled(&mut r, with, hf, *id, motion);
            // The pose that drew the last picture, read before anything else is drawn.
            let frame = r.worn_frame_of(*id, 0).expect("the helmet is drawn");
            let palette = r.character_palette(*id).expect("the body is posed");
            let row = palette.get(head).expect("the head's row");
            let expected = row * in_model;
            let views = head_views(expected.w_axis.truncate());
            let stills: Vec<Picture> = views
                .iter()
                .map(|(_, camera)| picture(&mut r, *camera, drawn))
                .collect();
            let bare = settled(&mut r, without, hf, *plain_id, motion);
            for ((view, camera), still) in views.iter().zip(stills) {
                let plain = picture(&mut r, *camera, bare);
                save(&format!("helmet-{name}-{pitch}-{view}.png"), &still);
                save(&format!("helmet-{name}-{pitch}-{view}-without.png"), &plain);
                let at = frame.w_axis.truncate();
                let want = expected.w_axis.truncate();
                let off = (at - want).length();
                let turn = (frame.y_axis.truncate() - expected.y_axis.truncate()).length();
                // What the helmet changes in the picture lies round the socket on the posed
                // head: a window of 32 cm round it holds a good part of the box (26 by 25 by
                // 22 cm). Where the socket the unpitched head has is 40 cm or further off, a
                // window of 20 cm round that place (clear of the box on the posed head) holds
                // next to nothing of what the helmet changed.
                let (cx, cy, z) = pixel(camera, want);
                let half = half_px(0.32, camera, z);
                let (found, window) = differing_in(&still, &plain, cx as usize, cy as usize, half);
                let (rx, ry, rz) = pixel(camera, rest);
                let rhalf = half_px(0.2, camera, rz);
                let (stray, rwindow) = if (rest - want).length() > 0.4 {
                    differing_in(&still, &plain, rx as usize, ry as usize, rhalf)
                } else {
                    (0, 1)
                };
                println!(
                    "{name} {pitch} degrees {view}: helmet at {at:?} (rest {rest:?}), the \
                     head's socket at {want:?}: {off:.3} m off, {turn:.3} off its turn; the \
                     box changes {found} of {window} pixels round the socket and {stray} of \
                     {rwindow} round its rest place"
                );
                assert!(
                    off < 0.02,
                    "{name}, {pitch} degrees: the helmet's origin {at:?} is {off:.3} m from \
                     socket_head on the posed head {want:?}"
                );
                assert!(
                    turn < 0.05,
                    "{name}, {pitch} degrees: the helmet's crown {:?} does not turn with the \
                     head's {:?}",
                    frame.y_axis.truncate(),
                    expected.y_axis.truncate()
                );
                assert!(
                    found * 20 > window,
                    "{name}, {pitch} degrees, {view}: the helmet changes only {found} of \
                     {window} pixels round the socket on the posed head ({cx:.0}, {cy:.0}); \
                     it is not drawn there"
                );
                assert!(
                    rwindow == 0 || stray * 50 < rwindow,
                    "{name}, {pitch} degrees, {view}: something of the helmet is drawn round \
                     the unpitched head's socket ({rx:.0}, {ry:.0}): {stray} of {rwindow} \
                     pixels"
                );
            }
        }
    }
}

/// Four soldiers side by side with the example weapon and the helmet, one item for the four
/// helmets: standing at ease, facing the camera; aiming 45 degrees down, the head turned 30
/// degrees; crouched, aiming 45 degrees down, the head turned the other way and leaning;
/// crouched, looking 45 degrees up, its back to the camera. What each one's body is, with
/// where it stands and how it faces.
pub fn squad(
    wears: Vec<Worn>,
) -> (
    World,
    gamecraft_world::HeightField,
    Vec<(EntityId, BodyMotion)>,
) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, &read("examples/models/example-weapon.glb")),
        (HELMET, &helmet()),
    ]));
    let mut men = Vec::new();
    for (k, (x, facing, motion)) in [
        (-1.8, 0.0, body(1.0, false, 0.0)),
        (
            -0.6,
            0.0,
            BodyMotion {
                head_yaw_deg: 30.0,
                ..body(1.0, true, -45.0)
            },
        ),
        (
            0.6,
            0.0,
            BodyMotion {
                head_yaw_deg: -30.0,
                lean: 0.5,
                ..body(0.55, true, -45.0)
            },
        ),
        (1.8, 180.0, body(0.55, false, 45.0)),
    ]
    .into_iter()
    .enumerate()
    {
        let mut model = Model::of(BODY);
        model.wears = wears.clone();
        let id = world
            .add_entity(EntityDraft {
                name: format!("Soldier {k}"),
                position: [x, 0.0, 0.0],
                rotation_y_deg: facing,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Model(model),
                    Component::Weapons(Weapons {
                        slots: vec![slot("hand_r")],
                        active: 0,
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        men.push((id, motion));
    }
    (world, hf, men)
}

/// The base body (`examples/characters/base-body.glb`): the canonical skeleton under a
/// generated body, with the stance clips and no walk. Worn on the skeleton it is gear like any
/// other, whatever rig its own file carries. The groups are posed in the order of the assets'
/// names, and a wearer is in each group of a model it shows: the body is
/// `characters/mannequin.glb`, so the gear is named once before it and once after it.
pub const POSED_GEAR: [(&str, &str); 2] = [
    ("before the body", "characters/base-body.glb"),
    ("after the body", "gear/posed-body.glb"),
];

/// A soldier at the origin wearing `wears`, with `extra` as an asset the pack provides and
/// whose sockets the world knows ([`dressed`] with one model more).
pub fn dressed_with(
    wears: Vec<Worn>,
    extra: (&str, &[u8]),
) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (HELMET, &helmet()),
        extra,
    ]));
    let mut model = Model::of(BODY);
    model.wears = wears;
    let id = world
        .add_entity(EntityDraft {
            name: "Dressed".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}
