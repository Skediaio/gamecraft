//! One fall in six moments, with a weapon and gear on the body (`docs/design/death.md`, *The
//! picture*): a soldier of the mannequin, the example weapon in its right hand, a vest and a
//! helmet worn, and a `collapse` block, downed by a round through a real simulation. Six
//! pictures along the fall, from its side: as it stood and was hit, as its knees give, as it is
//! on its way, as it lands, as it settles and at rest. The weapon and the gear follow the body
//! (the card: a look, not a design), and since 2026-12-31 it is measured: what it wears, holds
//! and has on its back is drawn where the joints of its own palette are, within a millimetre,
//! while it falls, at rest, dragged, in a seat, getting up and as the viewer's own body. The
//! stills are `fall-moment-*.png` and `fall-gear-*.png`, under
//! `GAMECRAFT_OUT_DIR/fall-picture/` when a folder is named. A GPU; the test skips without an
//! adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::soldier::{self, BODY};
use gamecraft_render::collapse_pose::{Fall, OUTSIDE_OK_M};
use gamecraft_render::downpose::Life;
use gamecraft_render::pose::Skeleton;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::seated::Seat;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{Component, EntityDraft, EntityId, Health, Launcher, Model, World};
use glam::{Mat4, Quat, Vec3};

/// How far a joint may be out of the record's box at rest, metres: the card's oracle.
const OK_M: f32 = OUTSIDE_OK_M;
const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

fn health(current: f64) -> Component {
    Component::Health(Health {
        max: 100.0,
        current,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    })
}

/// A soldier with the weapon in its right hand, a vest and a helmet on, and a `collapse` block:
/// it falls when it goes down.
fn falling_soldier() -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf, id) = soldier::soldier("hand_r");
    let e = world.entity(id).expect("the soldier");
    let mut model = e.model().cloned().unwrap_or_else(|| Model::of(BODY));
    model.wears = vec![soldier::vest_item(), soldier::helmet_item()];
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Model(model));
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Character(gamecraft_world::Character::falling()));
    world.entity_mut(id).unwrap().set_component(health(100.0));
    world.environment.wind_speed_mps = 0.0;
    let (world, hf) = (world, hf);
    (world, hf, id)
}

/// A gun right by `who`, on the side `from_deg` of it, that downs with one round.
fn gun(world: &mut World, who: EntityId, from_deg: f64) -> EntityId {
    let at = world.entity(who).map_or([0.0; 3], |e| e.position);
    let f = gamecraft_math::yaw_forward(from_deg);
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: [at[0] + 0.36 * f.x, at[1], at[2] + 0.36 * f.z],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                dispersion_mrad: 0.0,
                damage_per_joule: 1.0,
                muzzle_height_m: 1.1,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// What a host hands the renderer for the soldier.
fn motion(sim: &Sim, who: EntityId) -> BodyMotion {
    let e = sim.world().entity(who).expect("the soldier");
    let fallen = sim.fallen(who);
    BodyMotion {
        upright: if fallen.is_some() { 0.0 } else { 1.0 },
        reach_m: 1.5,
        life: Life::of(
            sim.downed(who).is_some_and(|d| !d.is_dead()),
            e.is_down(),
            sim.up_since_tick(who),
        ),
        fall: fallen.map(|f| Fall::of(f, e.rotation_y_deg)),
        ..soldier::body(1.0, false, 0.0)
    }
}

fn clock(sim: &Sim) -> f64 {
    f64::from(u32::try_from(sim.tick()).unwrap_or(u32::MAX)) * DT
}

fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64, name: &str) -> Picture {
    let p = r
        .render(&PictureRequest {
            width: WIDTH,
            height: HEIGHT,
            camera,
            time_s,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let dir = PathBuf::from(dir).join("fall-picture");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(
            &path,
            gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
        println!("wrote {}", path.display());
    }
    p
}

/// From the soldier's right side, low: the fall seen sideways.
fn side() -> Camera {
    Camera {
        position: [-3.6, 1.5, 0.2],
        target: [0.0, 0.7, 0.0],
        fov_y_deg: 50.0,
    }
}

/// The mannequin's skeleton, as the renderer reads it.
fn mannequin() -> Skeleton {
    gamecraft_render::model::parse(
        &soldier::read("examples/characters/mannequin.glb"),
        &|_: &str| None,
    )
    .expect("the mannequin reads")
    .rig
    .expect("a rig")
    .skeleton
}

/// How far the worst canonical joint of the soldier is out of its box, read from the palette.
fn worst_out(r: &WorldRenderer, who: EntityId) -> (f32, String) {
    let palette = r.character_palette(who).expect("the body is posed");
    let fall = r.character_fall(who).expect("it has fallen");
    let sk = mannequin();
    let rest = sk.rig.rest_space();
    let half = fall.size * 0.5;
    let mut worst = (-1.0f32, String::new());
    for (name, _) in gamecraft_project::canonical::JOINTS {
        if name == gamecraft_project::canonical::ROOT {
            continue;
        }
        let Some(joint) = sk.joint(name) else {
            continue;
        };
        let bind = rest[sk.joints[joint].node].transform_point3(Vec3::ZERO);
        let at = palette[joint].transform_point3(bind);
        let out = (at.abs() - half).max(Vec3::ZERO).max_element();
        if out > worst.0 {
            worst = (out, format!("{name} at {at:?}"));
        }
    }
    worst
}

/// One fall in six moments, the weapon and the gear on the body; at rest every joint inside the
/// box the simulation laid and 0.05 m of it.
#[test]
fn one_fall_in_six_moments_with_a_weapon_and_gear() {
    let Some((_guard, adapter)) = soldier::gpu() else {
        return;
    };
    // The body, the weapon, the vest and the helmet provided.
    let mut r = soldier::gear_renderer(&adapter);

    let (mut world, hf, who) = falling_soldier();
    let gun = gun(&mut world, who, 30.0);
    let mut sim = Sim::new(world).unwrap();
    let camera = side();

    // The moments: the tick before the round, the tick it is down, a third of the swing, two
    // thirds, when it has landed, and at rest.
    let mut taken = 0;
    sim.step(1);
    let before = sim.world().clone();
    r.sync(&before, Some(&hf));
    r.set_bodies(BTreeMap::from([(who, motion(&sim, who))]));
    still(&mut r, camera, clock(&sim), "fall-moment-0-hit.png");
    taken += 1;
    sim.fire(gun, Some(210.0), Some(0.0)).unwrap();
    sim.step(1);
    let since = sim.fallen(who).expect("it fell").since_tick;
    let down_s = sim.fallen(who).expect("it fell").down_s();
    let moments: [(f64, &str); 5] = [
        (0.0, "fall-moment-1-down.png"),
        (down_s / 3.0, "fall-moment-2-gives.png"),
        (2.0 * down_s / 3.0, "fall-moment-3-way.png"),
        (down_s, "fall-moment-4-landed.png"),
        (down_s + 0.6, "fall-moment-5-settles.png"),
    ];
    for (after_s, name) in moments {
        let at_tick = since + (after_s / DT).round() as u64;
        while sim.tick() < at_tick {
            sim.step(1);
        }
        let world = sim.world().clone();
        r.sync(&world, Some(&hf));
        r.set_bodies(BTreeMap::from([(who, motion(&sim, who))]));
        still(&mut r, camera, clock(&sim), name);
        taken += 1;
    }
    // At rest.
    for _ in 0..900 {
        if sim
            .fallen(who)
            .is_some_and(|f| f.stage == FallStage::Resting)
        {
            break;
        }
        sim.step(1);
    }
    let world = sim.world().clone();
    r.sync(&world, Some(&hf));
    r.set_bodies(BTreeMap::from([(who, motion(&sim, who))]));
    still(&mut r, camera, clock(&sim), "fall-moment-6-rest.png");
    taken += 1;
    // Close, at the head and the hand: for the eye.
    let fall = r.character_fall(who).expect("fallen");
    let head_end = fall.instance().transform_point3(Vec3::new(0.0, 0.0, 0.8));
    still(
        &mut r,
        Camera {
            position: [
                f64::from(head_end.x) + 1.2,
                0.9,
                f64::from(head_end.z) + 0.2,
            ],
            target: [f64::from(head_end.x), 0.15, f64::from(head_end.z)],
            fov_y_deg: 45.0,
        },
        clock(&sim),
        "fall-moment-7-head.png",
    );
    let hand_end = fall.instance().transform_point3(Vec3::new(0.0, 0.0, -0.3));
    still(
        &mut r,
        Camera {
            position: [
                f64::from(hand_end.x) + 1.4,
                1.0,
                f64::from(hand_end.z) + 0.1,
            ],
            target: [f64::from(hand_end.x), 0.15, f64::from(hand_end.z)],
            fov_y_deg: 45.0,
        },
        clock(&sim),
        "fall-moment-8-hand.png",
    );
    assert_eq!(taken, 7, "six moments of the fall, and the one before it");
    assert_eq!(
        sim.fallen(who).map(|f| f.stage),
        Some(FallStage::Resting),
        "it rests"
    );
    let (out, worst) = worst_out(&r, who);
    assert!(out <= OK_M, "at rest {worst} is {out} m out of its box");
}

/// The rifle on the soldier's back: the example weapon under a name of its own.
const SLUNG: &str = "models/slung-weapon.glb";
/// How far a thing on the body may be drawn from the joint it is on, metres.
const ON_JOINT_M: f32 = 0.001;

/// The soldier of [`falling_soldier`] with a second rifle on its back, and a renderer that has
/// it.
fn laden(
    adapter: &soldier::Adapter,
) -> (WorldRenderer, World, gamecraft_world::HeightField, EntityId) {
    let mut r = soldier::gear_renderer(adapter);
    let weapon = soldier::read("examples/models/example-weapon.glb");
    r.provide_asset(SLUNG, weapon.clone());
    let (mut world, hf, who) = falling_soldier();
    let mut sockets = world.all_model_sockets().clone();
    sockets.extend(soldier::sockets_of(&[(SLUNG, &weapon)]));
    world.set_model_sockets(sockets);
    let mut slung = soldier::slot("hand_r");
    slung.name = "slung".into();
    slung.model = Some(SLUNG.into());
    world
        .entity_mut(who)
        .unwrap()
        .set_component(Component::Weapons(gamecraft_world::Weapons {
            slots: vec![soldier::slot("hand_r"), slung],
            active: 0,
        }));
    (r, world, hf, who)
}

/// A socket's own frame at rest, in the model of `asset`.
fn socket_at_rest(world: &World, asset: &str, name: &str) -> (Mat4, Option<String>) {
    let socket = &world.model_sockets(asset).expect("the model is measured")[name];
    (
        Mat4::from_rotation_translation(
            Quat::from_array(socket.rotation.map(|v| v as f32)),
            Vec3::from(socket.position.map(|v| v as f32)),
        ),
        socket.joint.clone(),
    )
}

/// The instance the list draws the body of `who` with: its first skinned item's.
fn body_instance(r: &WorldRenderer, who: EntityId) -> Mat4 {
    r.character_item_instances(who)
        .expect("the soldier is drawn")
        .into_iter()
        .find(|(skinned, _)| *skinned)
        .expect("its body is skinned")
        .1
}

/// Where the socket `name` of the body is as the body is **drawn**: the instance the list has
/// it at, the palette it was given, and the socket's place at rest. Nothing of the renderer's
/// own answer to where a socket is.
fn socket_as_drawn(
    r: &WorldRenderer,
    world: &World,
    sk: &Skeleton,
    who: EntityId,
    name: &str,
) -> Mat4 {
    let (rest, joint) = socket_at_rest(world, BODY, name);
    let joint = sk
        .joint(&joint.expect("the socket is on a joint"))
        .expect("the mannequin has the joint");
    let palette = r
        .character_palette_of(who, BODY)
        .expect("the body is posed");
    body_instance(r, who) * palette[joint] * rest
}

/// How far two frames are apart, metres: the furthest of the origin and of a point half a
/// metre along each axis, so a turn counts too.
fn apart(a: Mat4, b: Mat4) -> f32 {
    [Vec3::ZERO, 0.5 * Vec3::X, 0.5 * Vec3::Y, 0.5 * Vec3::Z]
        .into_iter()
        .map(|p| (a.transform_point3(p) - b.transform_point3(p)).length())
        .fold(0.0, f32::max)
}

/// Everything on the soldier against its drawn body, what is off by more than a millimetre
/// added to `off`: the helmet, the rifle in its right hand by its grip and the one on its
/// back, each as it was drawn; the sockets as `attachment.posed` answers them
/// ([`WorldRenderer::socket_frame_of`]); the joints as they are read back. The viewer's own
/// body has no head and no chest in its palette and wears no helmet: its hand and its hip.
fn check_gear(
    r: &WorldRenderer,
    world: &World,
    who: EntityId,
    viewer: bool,
    what: &str,
    off: &mut Vec<String>,
) {
    let sk = mannequin();
    let drawn_at = |name: &str| socket_as_drawn(r, world, &sk, who, name);
    let mut say = |thing: &str, by: f32| {
        println!("{what}: {thing} is {by:.6} m off the drawn body");
        if by.is_nan() || by > ON_JOINT_M {
            off.push(format!("{what}: {thing} is {by} m off the drawn body"));
        }
    };
    let rigid: Vec<Mat4> = r
        .character_item_instances(who)
        .expect("the soldier is drawn")
        .into_iter()
        .filter(|(skinned, _)| !skinned)
        .map(|(_, at)| at)
        .collect();
    // The nearest rigid item to a place: which item is which is not said.
    let nearest = |wanted: Mat4| {
        rigid
            .iter()
            .map(|at| apart(*at, wanted))
            .fold(f32::INFINITY, f32::min)
    };
    let (grip, _) = socket_at_rest(world, soldier::WEAPON, "grip_r");
    say(
        "the rifle in its hand",
        nearest(drawn_at("hand_r") * grip.inverse()),
    );
    let sockets: &[&str] = if viewer {
        &["hand_r", "hip_l"]
    } else {
        say(
            "the helmet",
            r.worn_frame_of(who, 1)
                .map_or(f32::NAN, |at| apart(at, drawn_at("head"))),
        );
        say("the rifle on its back", nearest(drawn_at("back")));
        &["hand_r", "hip_l", "head", "back"]
    };
    for name in sockets {
        say(
            &format!("the socket `{name}`"),
            r.socket_frame_of(who, name)
                .map_or(f32::NAN, |at| apart(at, drawn_at(name))),
        );
    }
    let joints = r.character_joints_in_world(who).expect("the body is posed");
    let pelvis = sk.joint("pelvis").expect("a pelvis");
    let rest = sk.rig.rest_space()[sk.joints[pelvis].node];
    let palette = r
        .character_palette_of(who, BODY)
        .expect("the body is posed");
    say(
        "the pelvis read back",
        apart(
            joints[pelvis],
            body_instance(r, who) * palette[pelvis] * rest,
        ),
    );
}

/// The soldier downed by a round, `after` ticks on.
fn downed_for(world: World, who: EntityId, after: u64) -> Sim {
    let mut world = world;
    let gun = gun(&mut world, who, 30.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    sim.fire(gun, Some(210.0), Some(0.0)).unwrap();
    sim.step(1);
    let since = sim.fallen(who).expect("it fell").since_tick;
    while sim.tick() < since + after {
        sim.step(1);
    }
    sim
}

/// Between the release that let a body in a seat slump and 2026-12-31 the helmet of a body
/// that fell was drawn at its hips and its rifle at its feet, from the first tick of the fall:
/// the body in the box of its fall, what is on its joints in the frame of a model without a
/// skeleton, half its length further on.
#[test]
fn what_a_falling_body_wears_holds_and_carries_stays_on_it() {
    let Some((_guard, adapter)) = soldier::gpu() else {
        return;
    };
    let (mut r, world, hf, who) = laden(&adapter);
    let mut sim = downed_for(world, who, 1);
    let since = sim.fallen(who).expect("it fell").since_tick;
    let mut off = Vec::new();
    for after in [1, 30, 150] {
        while sim.tick() < since + after {
            sim.step(1);
        }
        let world = sim.world().clone();
        r.sync(&world, Some(&hf));
        r.set_bodies(BTreeMap::from([(who, motion(&sim, who))]));
        still(
            &mut r,
            side(),
            clock(&sim),
            &format!("fall-gear-tick-{after:03}.png"),
        );
        check_gear(&r, &world, who, false, &format!("tick {after}"), &mut off);
    }
    assert!(off.is_empty(), "{off:#?}");
}

/// The same on a body that fell and is dragged, on one that slumps in a seat, on the viewer's
/// own, and on one that gets up again: its helmet leaves the place it lay in, not another.
#[test]
fn gear_stays_on_a_fallen_body_dragged_seated_seen_through_and_getting_up() {
    let Some((_guard, adapter)) = soldier::gpu() else {
        return;
    };
    let (mut r, world, hf, who) = laden(&adapter);
    let sim = downed_for(world, who, 150);
    let world = sim.world().clone();
    let fell = motion(&sim, who);
    let t = clock(&sim);
    let mut off = Vec::new();
    r.sync(&world, Some(&hf));
    let pose = |r: &mut WorldRenderer, body: BodyMotion, time_s: f64| {
        r.set_bodies(BTreeMap::from([(who, body)]));
        r.advance(side(), time_s).unwrap();
    };

    // Dragged: the simulation moves the box and turns it.
    let fall = fell.fall.expect("it fell");
    let moved = Fall {
        centre: fall.centre + Vec3::new(0.4, 0.0, 0.3),
        turn: Quat::from_rotation_y(0.35) * fall.turn,
        ..fall
    };
    let dragged = BodyMotion {
        dragged: true,
        fall: Some(moved),
        ..fell
    };
    pose(&mut r, dragged, t);
    check_gear(&r, &world, who, false, "dragged", &mut off);
    // Dragged without a record of a fall: on its back, as before.
    let no_record = BodyMotion {
        fall: None,
        dragged: true,
        ..fell
    };
    pose(&mut r, no_record, t);
    check_gear(&r, &world, who, false, "dragged, no record", &mut off);

    // In a seat, whatever record it carries: upright at the seat, slumped.
    let seated = BodyMotion {
        seat: Seat::Lap,
        ..fell
    };
    pose(&mut r, seated, t);
    check_gear(&r, &world, who, false, "in a seat", &mut off);
    let up = body_instance(&r, who).y_axis.truncate();
    assert!((up - Vec3::Y).length() < 1e-6, "upright in its seat: {up}");

    // The viewer's own body, fallen.
    r.set_hidden_character(Some(who));
    r.sync(&world, Some(&hf));
    pose(&mut r, fell, t);
    check_gear(&r, &world, who, true, "the viewer's own", &mut off);
    r.set_hidden_character(None);
    r.sync(&world, Some(&hf));

    // Down and alive, then up again: over the get-up everything stays on the body, and the
    // helmet starts from where it lay.
    let alive = BodyMotion {
        life: Life::DownAlive,
        ..fell
    };
    pose(&mut r, alive, t);
    check_gear(&r, &world, who, false, "down and alive", &mut off);
    let lay = r.worn_frame_of(who, 1).expect("the helmet is drawn");
    let mut risen = world.clone();
    risen.entity_mut(who).unwrap().set_component(health(100.0));
    r.sync(&risen, Some(&hf));
    let rises = BodyMotion {
        life: Life::GettingUp { since_s: t },
        ..soldier::body(1.0, false, 0.0)
    };
    for after_s in [0.0, 0.4, 0.8, 2.0] {
        pose(&mut r, rises, t + after_s);
        let what = format!("getting up for {after_s} s");
        check_gear(&r, &risen, who, false, &what, &mut off);
        if after_s == 0.0 {
            let now = r.worn_frame_of(who, 1).expect("the helmet is drawn");
            let jump = (now.w_axis - lay.w_axis).truncate().length();
            println!("the helmet jumps {jump:.4} m as the body gets up");
            if jump > 0.05 {
                off.push(format!("the helmet jumps {jump} m as the body gets up"));
            }
        }
    }
    assert!(off.is_empty(), "{off:#?}");
}
