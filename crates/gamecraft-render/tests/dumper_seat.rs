//! The dumper of the Spoilbank example (`examples/spoilbank/world.gamecraft`), with a driver
//! in its seat, drawn from the side and through the eye (`docs/design/seats.md`). A GPU: the
//! test skips without an adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`. It writes the
//! stills `dumper-seat-side.png` and `dumper-seat-eye.png` under `GAMECRAFT_OUT_DIR/dumper/`
//! when a folder is named. The cab is a closed box that hides the driver from the side, so a
//! third still, `dumper-seat-side-open.png`, leaves the cab and its glass out: the driver on
//! the seat, its feet on the chassis's top, which is the cab's floor, with the numbers.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::skinned::{BODY, body, gpu};
use gamecraft_engine::Session;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::Skeleton;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_world::{Component, EntityId, ShapeKind, World};
use glam::Vec3;
use serde_json::{Value, json};

/// The Spoilbank example, as committed.
const WORLD: &str = include_str!("../../../examples/spoilbank/world.gamecraft");
const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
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
        let dir = std::path::PathBuf::from(dir).join("dumper");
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

fn named(world: &World, name: &str) -> EntityId {
    world
        .entities()
        .find(|e| e.name == name)
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("no {name}"))
}

/// The size of the dumper's chassis box, from its entity: the box stands on the entity's
/// base, so its top is `size[1]` over the entity's position.
fn chassis_size(e: &gamecraft_world::Entity) -> [f64; 3] {
    e.components
        .iter()
        .find_map(|c| match c {
            Component::Shape(s) if s.kind == ShapeKind::Box && s.solid => Some(s.size),
            _ => None,
        })
        .expect("the chassis box")
}

fn motion(s: &Session, id: EntityId) -> BodyMotion {
    let sim = s.live().expect("playing");
    let world = s.picture_world();
    let e = world.entity(id).unwrap();
    let character = e.character().unwrap();
    let body = sim.body(id).unwrap();
    let input = sim.input(id);
    BodyMotion {
        upright: body.posture.upright as f32,
        lean: body.posture.lean as f32,
        head_yaw_deg: body.posture.head_yaw_deg as f32,
        head_pitch_deg: body.posture.head_pitch_deg as f32,
        reach_m: body.posture.reach(character) as f32,
        velocity: body.velocity,
        grounded: body.grounded,
        run: input.is_some_and(|i| i.run),
        aiming: input.is_some_and(|i| i.aiming),
        seat: gamecraft_render::seated::Seat::leaning(
            sim.seat_pose(id)
                .map(|p| (p.driver, p.stands, p.fit, p.lean as f32)),
        ),
        place: sim.seat_place(id),
        ..BodyMotion::default()
    }
}

/// The mannequin's skeleton, to name its joints in the picture.
fn mannequin() -> Skeleton {
    let bytes = body();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    data.rig
        .as_ref()
        .expect("the mannequin is a rig")
        .skeleton
        .clone()
}

/// The example with the player in the `Dumper HD`'s driver's seat, thirty ticks after it sat
/// down: the session, the player and the dumper. The example's script puts the player out of
/// the big dumper until it is bought, so it is bought first.
fn seated() -> (Session, EntityId, EntityId) {
    let world = World::from_json(WORLD).expect("the example loads");
    let mut s = Session::new(world);
    run(&mut s, "sim.start", json!({}));
    let player = named(&s.picture_world(), "Player");
    let dumper = named(&s.picture_world(), "Dumper HD");
    let at = s.picture_world().entity(dumper).unwrap().position;
    // Beside the dumper's door, then in the seat.
    run(
        &mut s,
        "entity.set",
        json!({"id": player, "position": [at[0] + 2.0, at[1], at[2]]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    // The example's script puts the player out of the big dumper until it is bought.
    run(&mut s, "var.set", json!({"name": "owned_hd", "value": 1}));
    let entered = run(
        &mut s,
        "vehicle.enter",
        json!({"entity": player, "vehicle": dumper, "seat": "driver"}),
    );
    println!("vehicle.enter: {entered}");
    run(&mut s, "sim.step", json!({"ticks": 30}));
    (s, player, dumper)
}

/// Draws what the session shows: the example's own models are not offered here (only the
/// mannequin is), so what the sync says of them is printed, not asserted; the driver and the
/// dumper's boxes draw. The world it drew.
fn sync(r: &mut WorldRenderer, s: &Session) -> World {
    let world = s.picture_world().into_owned();
    let hf = s.current_heights().cloned();
    let problems = r.sync(&world, hf.as_ref());
    println!("{} problems of the sync: {problems:?}", problems.len());
    world
}

#[test]
fn the_dumpers_driver_is_drawn_in_its_cab() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let (s, player, dumper) = seated();
    let world = sync(&mut r, &s);
    r.set_bodies([(player, motion(&s, player))].into_iter().collect());
    let at = world.entity(dumper).unwrap().position;
    let player_at = world.entity(player).unwrap().position;
    // The cab is at the dumper's front (-z of its frame), the seat 2.3 m ahead of its middle:
    // the seated player is where the seat is.
    let cab = [player_at[0], player_at[1], player_at[2]];
    println!(
        "the player in its seat at {cab:?}; the chassis box {:?} at {at:?}",
        chassis_size(world.entity(dumper).unwrap())
    );
    let seat = world
        .entity(dumper)
        .unwrap()
        .vehicle()
        .unwrap()
        .seats
        .first()
        .cloned()
        .expect("a driver's seat");
    println!(
        "the dumper at {at:?}, the driver at {player_at:?}; the seat {:?}, the eye {:?}",
        seat.position, seat.eye
    );
    let time_s = s.live().map(|sim| sim.time_s()).unwrap_or(0.0);
    let side = still(
        &mut r,
        Camera {
            position: [cab[0] + 7.0, cab[1] + 0.8, cab[2] + 0.6],
            target: [cab[0], cab[1] + 0.2, cab[2]],
            fov_y_deg: 45.0,
        },
        time_s,
        "dumper-seat-side.png",
    );
    assert!(side.problems.is_empty(), "{:?}", side.problems);
    // Through the eye the seat names: in the dumper's frame, so 0.12 m before its cab's glass.
    // The dumper stands unturned in the example.
    let eye_at = seat
        .eye
        .map(|e| [at[0] + e[0], at[1] + e[1], at[2] + e[2]])
        .expect("the seat's eye");
    let eye = still(
        &mut r,
        Camera {
            position: eye_at,
            target: [eye_at[0], eye_at[1] - 0.2, eye_at[2] - 8.0],
            fov_y_deg: 60.0,
        },
        time_s,
        "dumper-seat-eye.png",
    );
    assert!(eye.problems.is_empty(), "{:?}", eye.problems);
}

/// The cab is a closed box: from the side it hides the driver, so the still above proves
/// nothing of where the driver sits. With the cab and
/// its glass, the two boxes that ride on the dumper and do not collide, left out of the world
/// (`entity.remove_many`), the driver is seen on the seat with its feet on the chassis's top,
/// which is the cab's floor: the numbers are printed, and the feet are held to it (an ankle
/// stands 0.08 m and a toe 0.03 m over what it rests on; a foot that hangs is higher). Still
/// `dumper-seat-side-open.png`.
#[test]
fn the_dumpers_driver_sits_on_the_cab_floor_with_the_cab_left_out() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let sk = mannequin();
    let (mut s, player, dumper) = seated();
    let world = s.picture_world().into_owned();
    let hf = s.current_heights().cloned();
    let at = world.entity(dumper).unwrap().position;
    let ground = |x: f64, z: f64| hf.as_ref().and_then(|hf| hf.height_at(x, z)).unwrap_or(0.0);
    let chassis = chassis_size(world.entity(dumper).unwrap());
    // The dumper's frame: the chassis box stands on the entity's base, so its top is the
    // plane `chassis[1]` over it, wherever the springs have the machine pitched.
    let dumper_e = world.entity(dumper).unwrap();
    let orientation = dumper_e.orientation();
    let in_frame = |p: [f64; 3]| orientation.unturn([p[0] - at[0], p[1] - at[1], p[2] - at[2]]);
    let in_world = |p: [f64; 3]| -> [f64; 3] {
        let t = orientation.turn(p);
        [at[0] + t[0], at[1] + t[1], at[2] + t[2]]
    };
    let top = chassis[1];
    let top_at_middle = at[1] + top;
    let seat = dumper_e
        .vehicle()
        .unwrap()
        .seats
        .first()
        .cloned()
        .expect("a driver's seat");
    let seat_at = in_world(seat.position);
    let seat_over_ground = seat_at[1] - ground(seat_at[0], seat_at[2]);
    let eye = seat.eye.expect("the seat's eye");
    let eye_at = in_world(eye);
    let eye_over_ground = eye_at[1] - ground(eye_at[0], eye_at[2]);
    // The boxes that ride on the dumper and do not collide: its cab and the glass before it.
    let look: Vec<EntityId> = world
        .entities()
        .filter(|e| e.parent == Some(dumper))
        .filter(|e| {
            e.components
                .iter()
                .any(|c| matches!(c, Component::Shape(s) if s.kind == ShapeKind::Box && !s.solid))
        })
        .map(|e| e.id)
        .collect();
    assert_eq!(look.len(), 2, "the cab and its glass: {look:?}");
    let cab = look
        .iter()
        .map(|id| world.entity(*id).unwrap())
        .find(|e| e.name.ends_with("cab"))
        .expect("the cab");
    let cab_size = cab
        .components
        .iter()
        .find_map(|c| match c {
            Component::Shape(s) => Some(s.size),
            _ => None,
        })
        .expect("the cab's box");
    // The cab's floor is its box's base, a world position; in the dumper's frame too.
    let cab_local = in_frame(cab.position);
    let floor = cab.position[1];
    let floor_over_ground = floor - ground(cab.position[0], cab.position[2]);
    println!(
        "the dumper's base at {at:?}, {ground_under:?} over the ground under it, its pitch \
         {pitch:?} degrees; the chassis box {chassis:?}: its top {top:?} over its base, at \
         {top_at_middle:?} at its middle ({top_over_ground:?} over the ground); the cab \
         {cab_size:?} at {cab_at:?}: its floor {floor_local:?} over the base in the dumper's \
         frame, at {floor:?} in the world ({floor_over_ground:?} over the ground, {floor_over_top:?} \
         over the top at its middle); the seat {seat:?} in its frame, at {seat_at:?} \
         ({seat_over_ground:?} over the ground, {seat_over_top:?} over the top); the eye \
         {eye:?} in its frame, at {eye_at:?} ({eye_over_ground:?} over the ground, \
         {eye_over_seat:?} over the seat)",
        ground_under = at[1] - ground(at[0], at[2]),
        pitch = orientation.pitch_deg,
        top_over_ground = top_at_middle - ground(at[0], at[2]),
        cab_at = cab.position,
        floor_local = cab_local[1],
        floor_over_top = floor - top_at_middle,
        seat_over_top = seat_at[1] - top_at_middle,
        eye_over_seat = eye_at[1] - seat_at[1],
    );
    // The script puts the cab's base on the chassis's top (`top` in `machines.py`), so in
    // the dumper's frame the cab's floor is that top, and the seat's base too: the driver
    // sits on the floor, 1.4 m under its eye, with the cab's roof `cab_size[1]` over it. In
    // the world the machine rests a little pitched on its springs, so the floor, ahead of
    // its middle, is a centimetre over the top at the middle: the same plane.
    assert!(
        (cab_local[1] - top).abs() < 1e-3,
        "in the dumper's frame the cab's floor {cab_local:?} is the chassis's top {top:?}"
    );
    assert!(
        (seat.position[1] - top).abs() < 1e-3,
        "the seat's base {:?} is on the chassis's top {top:?}",
        seat.position
    );
    assert!(
        (eye[1] - seat.position[1] - 1.4).abs() < 1e-3,
        "the eye {eye:?} is 1.4 m over the seat {:?}",
        seat.position
    );
    run(&mut s, "entity.remove_many", json!({"ids": look}));
    let world = sync(&mut r, &s);
    assert!(
        world.entity(cab.id).is_none(),
        "the cab is gone from the picture's world"
    );
    r.set_bodies([(player, motion(&s, player))].into_iter().collect());
    let time_s = s.live().map(|sim| sim.time_s()).unwrap_or(0.0);
    let player_at = world.entity(player).unwrap().position;
    // From the dumper's left (+x of it), a little behind the seat, at the height of the
    // driver's hips.
    let open = still(
        &mut r,
        Camera {
            position: [player_at[0] + 4.2, player_at[1] + 0.9, player_at[2] + 0.8],
            target: [player_at[0] - 0.4, player_at[1] + 0.4, player_at[2] - 0.1],
            fov_y_deg: 45.0,
        },
        time_s,
        "dumper-seat-side-open.png",
    );
    assert!(open.problems.is_empty(), "{:?}", open.problems);
    // The driver's feet against the chassis's top: each ankle and each toe between 0 and
    // 0.12 m over it, in the dumper's frame, as a foot that rests on it; nothing hangs.
    let joints = r
        .character_joints_in_world(player)
        .expect("the driver is posed");
    let mut feet = Vec::new();
    for name in ["foot_l", "ball_l", "foot_r", "ball_r"] {
        let joint = sk.joint(name).expect("the mannequin has the joint");
        let p = joints[joint].transform_point3(Vec3::ZERO);
        feet.push((
            name,
            p,
            in_frame([f64::from(p.x), f64::from(p.y), f64::from(p.z)])[1] - top,
        ));
    }
    let said: Vec<String> = feet
        .iter()
        .map(|(name, p, over_top)| {
            format!(
                "{name} at {p:?}: {over_top:?} over the top, {over_ground:?} over the ground \
                 under it",
                over_ground = f64::from(p.y) - ground(f64::from(p.x), f64::from(p.z)),
            )
        })
        .collect();
    println!(
        "the driver's base at {player_at:?}, {driver_over_top:?} over the chassis's top in the \
         dumper's frame; its feet: {said}",
        driver_over_top = in_frame(player_at)[1] - top,
        said = said.join("; ")
    );
    for (name, _, over) in &feet {
        assert!(
            (0.0..=0.12).contains(over),
            "{name}: {over:?} over the chassis's top {top:?} in the dumper's frame, not between \
             0 and 0.12"
        );
    }
}
