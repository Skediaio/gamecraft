//! Gear on the wearer (`docs/design/characters.md`, *Gear on the wearer*): a skinned vest
//! follows the wearer's palette (a second skinned item, nothing said) and the regions it hides
//! are not drawn; a rigid helmet's origin is the body's `socket_head` on the posed body,
//! standing and crouched; `first_person: third_only` gear is not drawn in the viewer's own
//! picture; a model that is not skinned on the rig is drawn as it is and named, and the second
//! of two items in one slot is not worn, and said; a rigid helmet follows the head through a
//! look or an aim, 45 degrees down, level and 45 degrees up. The stills are written to
//! `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and fail
//! with `GAMECRAFT_REQUIRE_GPU=1`. The third person's weapon pose is `tests/weapon_pose.rs` and
//! `tests/weapon_pose_switch.rs`; the viewer's own body is `tests/first_person_body.rs` and
//! `tests/first_person_stills.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::first_person::differing_in;
use common::soldier::*;

use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, WorldRenderer};
use gamecraft_world::gear::Worn;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Model, Weapons, World};
use glam::{DVec3, Mat4, Quat, Vec3};
use std::collections::BTreeMap;

/// A skinned vest follows the wearer's palette (a second skinned item, nothing said), the
/// regions it hides are not drawn, and a rigid helmet's origin is
/// the body's `socket_head` on the posed body, standing and crouched.
#[test]
fn gear_is_worn_on_the_wearer() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let (bare, hf, _) = dressed(vec![]);
    let (world, _, id) = dressed(vec![vest_item(), helmet_item()]);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    let problems = r.sync(&bare, Some(&hf));
    picture(&mut r, camera, 0.0);
    let problems_bare = problems.len();
    let problems = r.sync(&world, Some(&hf));
    println!("dressed: {problems:?}");
    assert_eq!(
        problems.len(),
        problems_bare,
        "gear on the rig says nothing: {problems:?}"
    );
    picture(&mut r, camera, 0.0);
    assert_eq!(r.skinned_items(), 2, "the body's item and the vest's");
    // Hidden regions are not drawn: a worn item that hides every region of the body leaves
    // much less of it in the picture (the vest box and its shadow stay).
    let mut everything = vest_item();
    everything.hides = [
        "foot_l",
        "foot_r",
        "forearm_l",
        "forearm_r",
        "hand_l",
        "hand_r",
        "head",
        "neck",
        "pelvis",
        "shin_l",
        "shin_r",
        "thigh_l",
        "thigh_r",
        "torso",
        "upperarm_l",
        "upperarm_r",
    ]
    .map(|r| format!("body_{r}"))
    .to_vec();
    let (hidden_world, _, _) = dressed(vec![everything]);
    r.sync(&hidden_world, Some(&hf));
    let hidden_view = picture(&mut r, camera, 0.0);
    let (empty_world, _) = flat();
    r.sync(&empty_world, Some(&hf));
    let nothing = picture(&mut r, camera, 0.0);
    r.sync(&bare, Some(&hf));
    let plain_view = picture(&mut r, camera, 0.0);
    let covered = |p: &Picture| differing_pixels(p, &nothing);
    println!(
        "covered: bare {} hidden {}",
        covered(&plain_view),
        covered(&hidden_view)
    );
    assert!(
        covered(&hidden_view) * 10 < covered(&plain_view) * 7,
        "hidden regions are not drawn: {} against {}",
        covered(&hidden_view),
        covered(&plain_view)
    );
    r.sync(&world, Some(&hf));
    // The helmet is on `socket_head`, in the stance of the body.
    let head = world.all_model_sockets()[BODY]["head"]
        .position
        .map(|v| v as f32);
    for (upright, drop) in [(1.0, 0.0), (0.55, 0.3)] {
        r.set_bodies(BTreeMap::from([(id, body(upright, false, 0.0))]));
        let (still, _) = settle(&mut r, camera, 0.0);
        let at = r
            .worn_frame_of(id, 1)
            .expect("the helmet is drawn")
            .w_axis
            .truncate();
        println!("helmet at {at:?} for upright {upright}, head socket {head:?}");
        if upright == 1.0 {
            assert!(
                (at - Vec3::from(head)).length() < 0.04,
                "the helmet's origin {at:?} is not on socket_head {head:?}"
            );
        } else {
            assert!(
                at.y < head[1] - drop * 0.5,
                "the helmet came down with the head: {at:?}"
            );
        }
        assert!(
            r.worn_frame_of(id, 0).is_none(),
            "a skinned item has no socket frame"
        );
        save(&format!("gear-minimal-{upright}.png"), &still);
    }
}

/// `first_person: third_only` gear is not drawn for the character the view is through; what is
/// `both` stays; the helmet is back when the view leaves the character.
#[test]
fn third_only_gear_is_not_drawn_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let (world, hf, id) = dressed(vec![vest_item(), helmet_item()]);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    r.sync(&world, Some(&hf));
    r.advance(camera, 0.0).unwrap();
    assert!(r.worn_frame_of(id, 1).is_some());
    r.set_hidden_character(Some(id));
    r.sync(&world, Some(&hf));
    r.advance(camera, 0.1).unwrap();
    assert!(
        r.worn_frame_of(id, 1).is_none(),
        "the helmet is not in his own view"
    );
    r.set_hidden_character(None);
    r.sync(&world, Some(&hf));
    r.advance(camera, 0.2).unwrap();
    assert!(r.worn_frame_of(id, 1).is_some());
}

/// A model that is not skinned on the rig, worn on the skeleton, is drawn as it is and named.
#[test]
fn gear_that_does_not_fit_the_rig_is_named() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let mut wrong = helmet_item();
    wrong.mount = "skeleton".into();
    let (world, hf, _) = dressed(vec![wrong]);
    let problems = r.sync(&world, Some(&hf));
    println!("{problems:?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains(HELMET) && p.contains("worn on the skeleton")),
        "{problems:?}"
    );
    // Two items in one slot: the second is not worn, and said.
    let mut twin = vest_item();
    twin.id = "twin".into();
    let (world, hf, _) = dressed(vec![vest_item(), twin]);
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems.iter().any(|p| p.contains("`twin` is not worn")),
        "{problems:?}"
    );
}

/// A soldier at the origin with the example weapon in his right hand, wearing `wears`.
fn armed_with(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField, EntityId) {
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
fn wide() -> Camera {
    views(0.9, 0.0, 4.5)[0].1
}

/// Views close on a head whose `socket_head` is at `socket`: from its right side, and from its
/// front right.
fn head_views(socket: Vec3) -> [(&'static str, Camera); 2] {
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
fn pixel(camera: &Camera, p: Vec3) -> (f64, f64, f64) {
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
fn half_px(metres: f64, camera: &Camera, z: f64) -> f64 {
    metres / (z * (camera.fov_y_deg.to_radians() / 2.0).tan()) * 360.0
}

/// When every picture of a synced world starts: the same for the one with the helmet and the
/// one without, so that both play the same steps from their sync (no time passes between two
/// worlds: the clock is put back).
const T0: f64 = 1.2;

/// The world synced and the soldier posed in `motion` by pictures after the clips faded in:
/// when the last of them was drawn. A picture asked for afterwards at that time poses the
/// soldier as it was drawn there (no time passes), from any camera.
fn settled(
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

/// The clock from `t0` until the clips have faded in (as [`settle`] waits), drawing nothing:
/// the time reached. Only the pictures that are looked at are drawn.
fn settle_clock(r: &mut WorldRenderer, t0: f64) -> f64 {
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
type Oracle = (usize, Mat4, Vec3);

fn head_oracle() -> Oracle {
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

/// A rigid helmet follows the head it is worn on through a look or an aim: its origin is the
/// body's `socket_head` carried by the head's joint as the last picture posed it, within 2 cm,
/// and its crown turns with the head, looked 45 degrees down, level and 45 degrees up, with a
/// weapon in the hands at the hip and aimed, standing and crouched, as without one. The oracle
/// is what a vertex of the head bound to the joint gets, the joint's row of the palette (its
/// pose over its bind pose, which is the mannequin's rest pose) over the socket's frame where
/// it rests in the model: a socket is rigidly on the joint's node. And the picture is asked
/// too: what the helmet's box changes in the picture lies round that place, not round another
/// (where the unpitched head has it, a helmet that stayed there or took the head's turn about
/// another pivot would be drawn). A helmet that stayed where the unpitched head has it is
/// further off at 45 degrees, most of all crouched.
#[test]
fn a_rigid_helmet_follows_the_head_through_a_look() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (head, in_model, rest) = head_oracle();
    let mut r = gear_renderer(&adapter);
    let (helmeted, hf, helmeted_id) = dressed(vec![helmet_item()]);
    let (naked, _, naked_id) = dressed(vec![]);
    let (armed, _, armed_id) = armed_with(vec![helmet_item()]);
    let (unhelmeted, _, unhelmeted_id) = armed_with(vec![]);
    for (name, with, id, without, plain_id, upright, aiming) in [
        ("bare", &helmeted, helmeted_id, &naked, naked_id, 1.0, false),
        (
            "hip",
            &armed,
            armed_id,
            &unhelmeted,
            unhelmeted_id,
            1.0,
            false,
        ),
        (
            "aimed",
            &armed,
            armed_id,
            &unhelmeted,
            unhelmeted_id,
            1.0,
            true,
        ),
        (
            "crouched-aimed",
            &armed,
            armed_id,
            &unhelmeted,
            unhelmeted_id,
            0.55,
            true,
        ),
    ] {
        for pitch in [-45.0f32, 0.0, 45.0] {
            let motion = body(upright, aiming, pitch);
            let drawn = settled(&mut r, with, &hf, id, motion);
            // The pose that drew the last picture, read before anything else is drawn.
            let frame = r.worn_frame_of(id, 0).expect("the helmet is drawn");
            let palette = r.character_palette(id).expect("the body is posed");
            let row = palette.get(head).expect("the head's row");
            let expected = row * in_model;
            let views = head_views(expected.w_axis.truncate());
            let stills: Vec<Picture> = views
                .iter()
                .map(|(_, camera)| picture(&mut r, *camera, drawn))
                .collect();
            let bare = settled(&mut r, without, &hf, plain_id, motion);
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
fn squad(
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

/// Each helmet of a squad is on its own soldier's head: one item draws the four, instance by
/// instance, and each takes its own soldier's pose, place and facing (a look, an aim, a
/// crouch, a lean), as the picture shows.
#[test]
fn each_helmet_of_a_squad_is_on_its_own_soldier_s_head() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (head, in_model, _) = head_oracle();
    let mut r = gear_renderer(&adapter);
    let (with, hf, men) = squad(vec![helmet_item()]);
    let (without, _, _) = squad(vec![]);
    let camera = Camera {
        position: [0.0, 1.5, -5.2],
        target: [0.0, 1.3, 0.0],
        fov_y_deg: 38.0,
    };
    let problems = r.sync(&with, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_bodies(men.iter().cloned().collect());
    let still = settle(&mut r, camera, T0).0;
    // What the frame that drew the still says, read before anything else is drawn: the
    // helmet's frame, the soldier's own placement, and the row of its head.
    let read: Vec<(Mat4, Mat4, Mat4)> = men
        .iter()
        .map(|(id, _)| {
            let frame = r.worn_frame_of(*id, 0).expect("the helmet is drawn");
            let row = r.character_palette(*id).expect("the body is posed")[head];
            let e = with.entity(*id).expect("the soldier");
            let own = Mat4::from_translation(Vec3::from(e.position.map(|v| v as f32)))
                * Mat4::from_rotation_y((e.rotation_y_deg as f32).to_radians());
            (frame, own, row)
        })
        .collect();
    let problems = r.sync(&without, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_bodies(men.iter().cloned().collect());
    let plain = settle(&mut r, camera, T0).0;
    save("helmet-squad.png", &still);
    save("helmet-squad-without.png", &plain);
    for (k, ((frame, own, row), _)) in read.into_iter().zip(&men).enumerate() {
        let expected = own * row * in_model;
        let at = frame.w_axis.truncate();
        let want = expected.w_axis.truncate();
        let off = (at - want).length();
        let turn = (frame.y_axis.truncate() - expected.y_axis.truncate()).length();
        let (cx, cy, z) = pixel(&camera, want);
        let half = half_px(0.32, &camera, z);
        let (found, window) = differing_in(&still, &plain, cx as usize, cy as usize, half);
        println!(
            "soldier {k} ({:?}): helmet at {at:?}, the socket of its posed head at {want:?}: \
             {off:.3} m off, {turn:.3} off its turn; the box changes {found} of {window} \
             pixels round the socket",
            men[k].1
        );
        assert!(
            off < 0.02,
            "soldier {k} ({:?}): the helmet's origin {at:?} is {off:.3} m from socket_head on \
             its own posed head {want:?}",
            men[k].1
        );
        assert!(
            turn < 0.05,
            "soldier {k}: the helmet's crown {:?} does not turn with its head's {:?}",
            frame.y_axis.truncate(),
            expected.y_axis.truncate()
        );
        assert!(
            found * 20 > window,
            "soldier {k}: only {found} of {window} pixels round the socket on its own posed \
             head ({cx:.0}, {cy:.0}) changed with the helmet: it is not drawn there"
        );
    }
}

/// The base body (`examples/characters/base-body.glb`): the canonical skeleton under a
/// generated body, with the stance clips and no walk. Worn on the skeleton it is gear like any
/// other, whatever rig its own file carries. The groups are posed in the order of the assets'
/// names, and a wearer is in each group of a model it shows: the body is
/// `characters/mannequin.glb`, so the gear is named once before it and once after it.
const POSED_GEAR: [(&str, &str); 2] = [
    ("before the body", "characters/base-body.glb"),
    ("after the body", "gear/posed-body.glb"),
];

/// A soldier at the origin wearing `wears`, with `extra` as an asset the pack provides and
/// whose sockets the world knows ([`common::soldier::dressed`] with one model more).
fn dressed_with(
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

/// A character has one pose, its body's, and everything it wears follows it, whatever rig the
/// worn model's own file carries and whatever place its row has among the groups. The base
/// body is worn on the skeleton under a rigid helmet, before the body's row and after it. The
/// soldier walks: the helmet's origin is the head's joint row of the body's palette over the
/// socket's frame, within 2 cm, at six phases of the step, and so is the socket the last
/// picture drew (`socket_frame_of`).
#[test]
fn gear_with_a_rig_of_its_own_follows_the_wearer_s_pose() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (head, in_model, rest) = head_oracle();
    let bytes = read("examples/characters/base-body.glb");
    for (order, asset) in POSED_GEAR {
        let mut r = gear_renderer(&adapter);
        r.provide_asset(asset, bytes.clone());
        let mut under = Worn::of(asset);
        under.id = "skin".into();
        under.layer = 10;
        let (world, hf, id) = dressed_with(vec![under, helmet_item()], (asset, &bytes));
        let mut motion = body(1.0, false, 0.0);
        motion.velocity = [0.0, 0.0, -f64::from(common::WALK_SPEED)];
        let problems = r.sync(&world, Some(&hf));
        println!("gear with a rig of its own, its row {order}: {problems:?}");
        assert_eq!(r.skinned_items(), 2, "the body's item and the gear's");
        r.set_bodies(BTreeMap::from([(id, motion)]));
        let mut t = settle_clock(&mut r, T0);
        let mut stills = Vec::new();
        let mut worst = 0.0f32;
        let mut moved = 0.0f32;
        for _ in 0..6 {
            r.advance(wide(), t).unwrap();
            let frame = r.worn_frame_of(id, 1).expect("the helmet is drawn");
            let palette = r.character_palette(id).expect("the body is posed");
            let row = palette.get(head).expect("the head's row");
            let expected = row * in_model;
            let at = frame.w_axis.truncate();
            let want = expected.w_axis.truncate();
            let socket = r
                .socket_frame_of(id, "head")
                .expect("the socket is posed")
                .w_axis
                .truncate();
            let off = (at - want).length();
            let socket_off = (socket - want).length();
            moved = moved.max((want - rest).length());
            worst = worst.max(off).max(socket_off);
            println!(
                "{order}, walking at {t:.2} s: the helmet at {at:?}, the head's socket {want:?} \
                 (rest {rest:?}): {off:.3} m off, the socket as drawn {socket_off:.3} m off"
            );
            stills.push(picture(&mut r, head_views(want)[0].1, t));
            t += 0.15;
        }
        for (k, still) in stills.iter().enumerate() {
            save(
                &format!("helmet-walking-over-rigged-gear-{k}-{order}.png"),
                still,
            );
        }
        assert!(
            moved > 0.03,
            "{order}: the step moves the head from its rest place: at most {moved:.3} m"
        );
        assert!(
            worst < 0.02,
            "{order}: the helmet and its socket are {worst:.3} m from the walking head: they \
             follow another pose than the wearer's"
        );
    }
}
