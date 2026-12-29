//! The picture of a body that slumps in its seat (`gamecraft_render::seated::Skeleton::slumps`;
//! `docs/design/animation.md`, *Sitting*; since 2026-12-28): who goes down in a seat stays in
//! it, drawn over the seated pose, and nothing of the body is outside the cab.
//!
//! Through a real simulation: the dumper of the examples, with its cab of walls and a roof,
//! its driver seated and then up, dead or down and alive; the simulation's body handed over
//! with its motion as the window hands it; the stills of the card are `slump-*.png`, under
//! `GAMECRAFT_OUT_DIR/slump-picture/` when a folder is named (a GPU; the test skips without
//! an adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`). The oracle, drawn: every joint of the
//! seated body, up or down, is inside the cab's box, and the crown of a slumped body is lower
//! than that of one that sits up; and the first picture of a still with the people down in
//! their seats, seen by a viewer on foot with a weapon at the hip, keeps the weapon in the
//! viewer's hands (`slump-viewer-weapon-*.png`). The pose alone, without a GPU, is
//! `tests/seated.rs`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;

use common::skinned::{BODY, body, gpu};
use gamecraft_project::canonical::JOINTS;
use gamecraft_render::downpose::Life;
use gamecraft_render::model;
use gamecraft_render::pose::Skeleton;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::seated::Seat;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::{DT, Sim};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Health, Incapacitation, Shape, ShapeKind,
    Terrain, TerrainSource, Vehicle, Wheel, World,
};
use glam::{DQuat, DVec3, Vec3};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
/// The dumper of the examples (`examples/spoilbank`), in the chassis's own frame: its
/// chassis (a box centred on the dumper's origin, its top 0.65 m over it), its cab (a box
/// over the seat with its floor on the chassis's top and 1.75 m to the roof), and where the
/// seat and its eye are. The example puts its seat's base 0.65 m over the chassis's top, its
/// feet in the air; here the seat stands on the chassis, and the eye is as far over the
/// seat as the example's (1.4 m).
const CHASSIS: [f64; 3] = [2.6, 1.3, 6.4];
const CHASSIS_TOP: f64 = 0.65;
const CAB: [f64; 3] = [2.3, 1.75, 1.9];
const CAB_AT: [f64; 3] = [0.0, CHASSIS_TOP + 0.875, -2.1];
const SEAT: [f64; 3] = [-0.65, CHASSIS_TOP, -2.1];
const EYE: [f64; 3] = [-0.65, CHASSIS_TOP + 1.4, -2.1 - 1.07];
/// The passenger's seat, beside the driver's on the far side of the cab; and its eye.
const PASSENGER: [f64; 3] = [0.65, CHASSIS_TOP, -2.1];
const PASSENGER_EYE: [f64; 3] = [0.65, CHASSIS_TOP + 1.4, -2.1 - 1.07];
/// A seat in the open bed behind the cab (the dumper's load, left off): on the chassis's
/// top, on the middle line, with no cushion and no side, so the one in it folds forward.
const BED: [f64; 3] = [0.0, CHASSIS_TOP, 1.2];
const BED_EYE: [f64; 3] = [0.0, CHASSIS_TOP + 1.4, 1.2 - 1.07];
/// How high the open cab's walls come over its floor: to a seated body's shoulders.
const SHOULDER_WALL_M: f64 = 1.1;
/// The three seats of the board, with their eyes and a short name.
const SEATS: [(&str, [f64; 3], [f64; 3]); 3] = [
    ("driver", SEAT, EYE),
    ("passenger", PASSENGER, PASSENGER_EYE),
    ("bed", BED, BED_EYE),
];
/// Where the dumper starts: its wheels on the ground; it settles a little on its springs.
const BASE_Y: f64 = 1.7;
/// How far a joint may be out of the cab's box: the box is drawn with its skin, and a hand
/// on a knee or a shoulder at a wall touches it.
const OK_M: f32 = 0.03;

/// The ground: flat, so the dumper rests and nothing tilts.
fn plain() -> World {
    let mut world = World::new("the dumper's cab", 2026_1228);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world
}

fn component() -> Component {
    common::skinned::component(BODY)
}

fn health(alive: bool) -> Component {
    Component::Health(Health {
        max: 100.0,
        current: 100.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: alive.then_some(Incapacitation {
            enabled: true,
            bleed_out_s: 60.0,
            revive_health: 0.5,
            die_above_damage: None,
        }),
    })
}

/// The dumper, its cab and its driver, seated from the start (a kept seat); with the roof
/// over the cab when `roof` is set (the stills from the door and from the side have it, the
/// one from above has none, to see in). The world, the dumper and the driver.
fn dumper(alive: bool, roof: bool) -> (World, EntityId, [EntityId; 3]) {
    dumper_dressed(alive, roof, false)
}

/// [`dumper`] with its driver dressed when `dressed`: a vest skinned on its skeleton and a
/// rigid helmet on its head's socket, as `skinned_gear.rs` dresses one.
fn dumper_dressed(alive: bool, roof: bool, dressed: bool) -> (World, EntityId, [EntityId; 3]) {
    let mut world = plain();
    let wheel = |at: [f64; 3], radius: f64, width: f64, sidewall: f64| Wheel {
        drive: true,
        steer: true,
        wheel_mass_kg: Some(270.0),
        tyre_pressure_kpa: Some(250.0),
        tyre_width_m: Some(width),
        tyre_sidewall_m: Some(sidewall),
        peak_friction: Some(1.4),
        reference_load_n: Some(29430.0),
        cornering_stiffness_n_per_rad: Some(382590.0),
        suspension_m: 0.5,
        stiffness: 60.0,
        damping: 6.999,
        radius_m: radius,
        ..Wheel::at(at)
    };
    // The height of a cushion is over the dumper's floor, as the seat's own place is. The
    // driver's and the passenger's seats have one; the seat in the bed has none.
    let mut seat = gamecraft_world::Seat::at("driver", SEAT, [1.6, 0.0, 4.75]);
    seat.cushion = Some([SEAT[0], CHASSIS_TOP + 0.45, SEAT[2]]);
    seat.role = "driver".into();
    seat.eye = Some(EYE);
    let mut passenger = gamecraft_world::Seat::at("passenger", PASSENGER, [1.6, 0.0, 4.75]);
    passenger.cushion = Some([PASSENGER[0], CHASSIS_TOP + 0.45, PASSENGER[2]]);
    passenger.role = "passenger".into();
    passenger.eye = Some(PASSENGER_EYE);
    let mut bed = gamecraft_world::Seat::at("bed", BED, [1.6, 0.0, 4.75]);
    bed.role = "passenger".into();
    bed.eye = Some(BED_EYE);
    let chassis = world
        .add_entity(EntityDraft {
            name: "Dumper".into(),
            position: [0.0, BASE_Y, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CHASSIS,
                    solid: true,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(10500.0)),
                Component::Vehicle(Vehicle {
                    wheels: vec![
                        wheel([-1.3, 0.603, -2.1], 0.7, 0.56, 0.315),
                        wheel([1.3, 0.603, -2.1], 0.7, 0.56, 0.315),
                        wheel([-1.3, 0.761, 1.9], 0.85, 0.68, 0.383),
                        wheel([1.3, 0.761, 1.9], 0.85, 0.68, 0.383),
                    ],
                    seats: vec![seat, passenger, bed],
                    max_steer_deg: 30.0,
                    rolling_resistance: 0.03,
                    drag: 1.5,
                    wheel_substeps: 16,
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    // The cab is the dumper's: walls, a back and a roof of slabs in its frame, over the seat,
    // with the floor on the chassis's top and the front and the door's side open, so the
    // cameras look in (a closed box would hide the body). Not solid: below a rigid body a
    // child holds no collider, and the chassis's box is what a round meets.
    let wall = [0.14, 0.36, 0.24];
    let slab = |world: &mut World, name: &str, at: [f64; 3], size: [f64; 3]| {
        world
            .add_entity_under(
                EntityDraft {
                    name: name.into(),
                    position: at,
                    components: vec![Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size,
                        color: wall,
                        solid: false,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                },
                chassis,
            )
            .unwrap()
    };
    let (half_w, height, half_d) = (0.5 * CAB[0], CAB[1], 0.5 * CAB[2]);
    let floor = CHASSIS_TOP;
    let (x, z) = (CAB_AT[0], CAB_AT[2]);
    // An open cab: its back, and a side wall that comes up to the seat's shoulders on the
    // far side (+X), so the passenger tips away from the door towards it; the roof only when
    // `roof` is set, the door's side (-X) and the front never: the cameras look in there,
    // down onto the hips and the legs.
    slab(
        &mut world,
        "Dumper cab side",
        [x + half_w, floor + 0.5 * SHOULDER_WALL_M, z],
        [0.06, SHOULDER_WALL_M, CAB[2]],
    );
    slab(
        &mut world,
        "Dumper cab back",
        [x, floor + 0.5 * SHOULDER_WALL_M, z + half_d],
        [CAB[0], SHOULDER_WALL_M, 0.06],
    );
    if roof {
        slab(
            &mut world,
            "Dumper cab roof",
            [x, floor + height, z],
            [CAB[0], 0.06, CAB[2]],
        );
    }
    let one = |world: &mut World, name: &str, seat: &str, at: [f64; 3]| {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [at[0], BASE_Y + at[1], at[2]],
                components: vec![
                    if dressed {
                        let mut model = gamecraft_world::Model::of(BODY);
                        model.attachments = vec![
                            gamecraft_world::attachments::Attachment::new(
                                "chest",
                                "characters/vest.glb",
                            ),
                            gamecraft_world::attachments::Attachment::new(
                                "head",
                                "models/helmet.glb",
                            ),
                        ];
                        Component::Model(model)
                    } else {
                        component()
                    },
                    Component::Character(Character {
                        seated: Some(gamecraft_world::SeatTaken {
                            vehicle: chassis,
                            seat: seat.into(),
                        }),
                        ..Character::default()
                    }),
                    health(alive),
                ],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let driver = one(&mut world, "Driver", "driver", SEAT);
    let passenger = one(&mut world, "Passenger", "passenger", PASSENGER);
    let bed = one(&mut world, "In the bed", "bed", BED);
    world.validate().expect("the world is valid");
    (world, chassis, [driver, passenger, bed])
}

/// The dumper settled, its driver seated, and down where `down` says so (dead, or down and
/// alive as its block has it), then stepped on a little so the picture has a clock.
fn settled(alive: bool, down: bool, roof: bool) -> Sim {
    let (world, _, people) = dumper(alive, roof);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    if down {
        let mut world = sim.world().clone();
        for id in people {
            world.entity_mut(id).unwrap().health_mut().unwrap().current = 0.0;
        }
        sim.replace_world(world).unwrap();
        sim.step(5);
    }
    sim
}

/// The three people of the dumper in `sim`: the driver, the passenger, the one in the bed.
fn people(sim: &Sim) -> [EntityId; 3] {
    ["Driver", "Passenger", "In the bed"].map(|name| {
        sim.world()
            .entities()
            .find(|e| e.name == name)
            .expect("the person")
            .id
    })
}

/// What the window hands the renderer for the driver (`Game::bodies`), standing tall and
/// still for a body the display has no pose of.
fn motions(sim: &Sim, who: [EntityId; 3]) -> BTreeMap<EntityId, BodyMotion> {
    who.iter()
        .map(|&id| {
            let e = sim.world().entity(id).expect("the person");
            let character = e.character().expect("a character");
            let posture = sim.posture(id).copied().unwrap_or_default();
            let life = Life::of(
                sim.downed(id).is_some_and(|d| !d.is_dead()),
                e.is_down(),
                sim.up_since_tick(id),
            );
            let seat = Seat::leaning(
                sim.seat_pose(id)
                    .map(|p| (p.driver, p.stands, p.fit, p.lean as f32)),
            );
            (
                id,
                BodyMotion {
                    upright: posture.upright as f32,
                    lean: posture.lean as f32,
                    head_yaw_deg: posture.head_yaw_deg as f32,
                    head_pitch_deg: posture.head_pitch_deg as f32,
                    reach_m: posture.reach(character) as f32,
                    seat,
                    life,
                    place: sim.seat_place(id),
                    ..BodyMotion::default()
                },
            )
        })
        .collect()
}

fn clock(sim: &Sim) -> f64 {
    f64::from(u32::try_from(sim.tick()).unwrap_or(u32::MAX)) * DT
}

/// A still; `name`d under `GAMECRAFT_OUT_DIR/slump-picture/` when a folder is named.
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
    if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR").filter(|_| !name.is_empty()) {
        let dir = PathBuf::from(dir).join("slump-picture");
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

fn camera(position: [f64; 3], target: [f64; 3]) -> Camera {
    Camera {
        position,
        target,
        fov_y_deg: 50.0,
    }
}

/// The mannequin's skeleton, as the renderer reads it.
fn mannequin() -> (Skeleton, gamecraft_render::pose::StanceClips) {
    let rig = model::parse(&body(), &|_: &str| None)
        .expect("the mannequin reads")
        .rig
        .expect("the mannequin is a rig");
    (rig.skeleton, rig.stance)
}

/// Where every canonical joint of the driver stood in the world, by name, as the renderer
/// drew it ([`WorldRenderer::character_joints_in_world`]): what the picture shows, not what
/// the test reconstructs.
fn joints(r: &WorldRenderer, sk: &Skeleton, driver: EntityId) -> Vec<(String, Vec3)> {
    let world = r
        .character_joints_in_world(driver)
        .expect("the body is posed");
    JOINTS
        .iter()
        .filter_map(|(name, _)| {
            // The root is left out, as the host leaves it out when it measures a body
            // (`gamecraft_project::clip_falls::last_key`; `collapse_picture.rs`): the file's
            // node between the feet, with no body under it, which the fit of a seated pose
            // carries under the seat's base while the legs are solved back up to the feet.
            if *name == gamecraft_project::canonical::ROOT {
                return None;
            }
            let joint = sk.joint(name)?;
            let at = world
                .get(sk.joints[joint].node)?
                .transform_point3(Vec3::ZERO);
            Some(((*name).to_owned(), at))
        })
        .collect()
}

/// The box each seat must hold its body in, as the dumper rests: the centre of its interior,
/// its turn (world from the box's own frame) and its half size. The driver's and the
/// passenger's are the two halves of the cab, each one seat wide, from the floor to the roof
/// and the cab's depth; the bed's is the same over its own place on the chassis (there are no
/// walls there: the box says where the body is, not what holds it in).
fn seat_boxes(sim: &Sim) -> [(String, [f64; 3], DQuat, [f64; 3]); 3] {
    let dumper = sim
        .world()
        .entities()
        .find(|e| e.name == "Dumper")
        .expect("the dumper");
    let turn = dumper.orientation().quaternion();
    let depths = [0.5 * CAB[2], 0.5 * CAB[2], 1.0];
    std::array::from_fn(|i| {
        let (name, at) = (SEATS[i].0, SEATS[i].1);
        let half = [0.5 * CAB[0] / 2.0, 0.5 * CAB[1], depths[i]];
        let centre = [
            dumper.position[0] + at[0],
            dumper.position[1] + CHASSIS_TOP + half[1],
            dumper.position[2] + at[2],
        ];
        (name.to_string(), centre, turn, half)
    })
}

/// How far a point of the world is out of the box `(centre, turn, half)`, metres, in the box's
/// own frame: 0 inside.
fn out_of_box(at: Vec3, (centre, turn, half): &([f64; 3], DQuat, [f64; 3])) -> f32 {
    let local = turn.inverse()
        * DVec3::new(
            f64::from(at.x) - centre[0],
            f64::from(at.y) - centre[1],
            f64::from(at.z) - centre[2],
        );
    let half = DVec3::from_array(*half);
    (local.abs() - half).max(DVec3::ZERO).max_element() as f32
}

/// Without a GPU nothing is drawn (the test returns at once); with `GAMECRAFT_REQUIRE_GPU=1`
/// the absence of an adapter fails it.
#[test]
fn nothing_of_a_body_that_slumps_in_the_dumper_s_cab_is_outside_the_cab() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let (sk, _) = mannequin();
    let states = [
        ("up", false, false),
        ("dead", false, true),
        ("down-alive", true, true),
    ];
    let mut tops = Vec::new();
    for (name, alive, down) in states {
        let mut top_of = |roof: bool, views: &[(&str, [f64; 3])]| -> [f32; 3] {
            let sim = settled(alive, down, roof);
            let who = people(&sim);
            let world = sim.world().clone();
            assert_eq!(
                r.sync(&world, None),
                Vec::<String>::new(),
                "{name}: nothing is said"
            );
            r.set_bodies(motions(&sim, who));
            // One camera for the three states, each looking at the middle of the three
            // seats, so up and down can be compared still by still.
            let target = [
                sim.world()
                    .entities()
                    .find(|e| e.name == "Dumper")
                    .map_or(0.0, |e| e.position[0]),
                sim.world()
                    .entities()
                    .find(|e| e.name == "Dumper")
                    .map_or(0.0, |e| e.position[1])
                    + CHASSIS_TOP
                    + 0.6,
                sim.world()
                    .entities()
                    .find(|e| e.name == "Dumper")
                    .map_or(0.0, |e| e.position[2])
                    - 0.4,
            ];
            let time = clock(&sim);
            for (view, from) in views {
                let from = [
                    target[0] + from[0],
                    target[1] + from[1],
                    target[2] + from[2],
                ];
                still(
                    &mut r,
                    camera(from, target),
                    time,
                    &format!("slump-{name}-{view}.png"),
                );
            }
            // The oracle: every joint of each body inside its seat's box, in the box's own
            // axes, as the renderer drew it; and where each crown is.
            let boxes = seat_boxes(&sim);
            let mut tops = [f32::MIN; 3];
            for (i, ((seat, centre, turn, half), id)) in boxes.iter().zip(who).enumerate() {
                let cab = (*centre, *turn, *half);
                let mut worst = (-f32::MAX, String::new());
                let mut top = f32::MIN;
                for (joint, at) in joints(&r, &sk, id) {
                    let out = out_of_box(at, &cab);
                    if out > worst.0 {
                        worst = (out, format!("{joint} at {at:?}"));
                    }
                    top = top.max(at.y);
                }
                assert!(
                    worst.0 <= OK_M,
                    "{name}, {seat}: {} is {} m out of its box {:?}; the body at {:?}, seated \
                     {:?}; the dumper at {:?}",
                    worst.1,
                    worst.0,
                    cab,
                    sim.world().entity(id).map(|e| e.position),
                    sim.seated(id).map(|s| (s.vehicle, s.index)),
                    sim.world()
                        .entities()
                        .find(|e| e.name == "Dumper")
                        .map(|e| e.position),
                );
                tops[i] = top;
            }
            tops
        };
        // From the door's side, over the chassis's side (1.3 m tall, its top the floor),
        // looking down onto the hips and the legs of each seat; and from the open front
        // corner, a little higher: both with the roof on, the same place for the three
        // states. From above, with the roof off. And the man in the bed from his own side,
        // as the cab hides him from the door: the same place for the three states.
        top_of(
            true,
            &[
                ("door", [-3.6, 1.7, 0.2]),
                ("three-quarter", [-3.8, 1.6, 2.6]),
            ],
        );
        tops.push(top_of(false, &[("above", [0.3, 5.5, 0.6])]));
        // The bed, close: the camera over the chassis's side at the bed's own place.
        {
            let sim = settled(alive, down, true);
            let who = people(&sim);
            assert_eq!(r.sync(sim.world(), None), Vec::<String>::new());
            r.set_bodies(motions(&sim, who));
            let bed = sim.world().entity(who[2]).map_or([0.0; 3], |e| e.position);
            let target = [bed[0], bed[1] + 0.6, bed[2]];
            still(
                &mut r,
                camera([target[0] - 2.4, target[1] + 1.2, target[2] + 0.2], target),
                clock(&sim),
                &format!("slump-{name}-bed.png"),
            );
        }
    }
    // A body that slumps is lower than one that sits up, by about the simulation's number,
    // in each of the three seats.
    for seat in 0..3 {
        let (up, dead, alive) = (tops[0][seat], tops[1][seat], tops[2][seat]);
        assert!(
            dead < up - 0.25 && alive < up - 0.25,
            "seat {seat}: the crowns, up {up} dead {dead} down and alive {alive}"
        );
    }
}

/// What a slumped body wears stays on it (review 2 of the slump, point 3): one rigid item on a
/// bone's socket (a helmet on the head) is within 5 cm of its bone, and one item skinned on the
/// skeleton (a vest) is posed by the wearer's own palette, bone for bone. Drawn, on the GPU
/// (the test skips without an adapter and fails with `GAMECRAFT_REQUIRE_GPU=1`).
#[test]
fn a_helmet_and_a_vest_stay_on_a_body_that_slumps_in_its_seat() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let vest = common::skinned::vest();
    let helmet = common::skinned::helmet();
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/vest.glb", vest.clone());
    r.provide_asset("models/helmet.glb", helmet.clone());
    let (world, _, [driver, passenger, bed]) = dumper_dressed(false, true, true);
    let mut sockets = common::skinned::measured(BODY, &bytes);
    for (asset, own) in common::skinned::measured("characters/vest.glb", &vest) {
        sockets.insert(asset, own);
    }
    for (asset, own) in common::skinned::measured("models/helmet.glb", &helmet) {
        sockets.insert(asset, own);
    }
    let mut world = world;
    world.set_model_sockets(sockets);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let dead = driver;
    let mut w = sim.world().clone();
    w.entity_mut(dead).unwrap().health_mut().unwrap().current = 0.0;
    sim.replace_world(w).unwrap();
    sim.step(5);
    let hf = sim.world().terrain.as_ref().and_then(|t| t.build().ok());
    assert_eq!(
        r.sync(sim.world(), hf.as_ref()),
        Vec::<String>::new(),
        "nothing is said of the dressed driver"
    );
    let who = [dead, passenger, bed];
    r.set_bodies(motions(&sim, who));
    // The board's door camera, so the dressed driver is seen as the undressed ones are.
    let dumper = sim
        .world()
        .entities()
        .find(|e| e.name == "Dumper")
        .map_or([0.0; 3], |e| e.position);
    let target = [dumper[0], dumper[1] + CHASSIS_TOP + 0.6, dumper[2] - 0.4];
    let from = [target[0] - 3.6, target[1] + 1.7, target[2] + 0.2];
    still(
        &mut r,
        camera(from, target),
        clock(&sim),
        "slump-dead-dressed-door.png",
    );
    let (sk, _) = mannequin();
    // The helmet's frame (its socket on the head) and the head's bone, in the world.
    let joints = r
        .character_joints_in_world(dead)
        .expect("the body is posed");
    let head_node = sk.joints[sk.joint("head").unwrap_or(0)].node;
    let head = joints
        .get(head_node)
        .map(|m| m.transform_point3(Vec3::ZERO));
    let helmet_at = r
        .socket_frame_of(dead, "head")
        .map(|m| m.transform_point3(Vec3::ZERO));
    let (Some(head), Some(helmet_at)) = (head, helmet_at) else {
        panic!("the head and its socket are posed");
    };
    // The socket is on the crown, a crown's length up the head's own axis from the neck's
    // joint; a head that hangs forward carries it ahead of the joint. So the helmet's place
    // is within a crown of the joint, along the head's axis as it is turned now.
    let head_up = joints
        .get(head_node)
        .map(|m| m.transform_vector3(Vec3::Y).normalize());
    let (Some(up), true) = (head_up, (head - helmet_at).length() < 0.2) else {
        panic!(
            "the helmet at {helmet_at:?} is {} from the head {head:?}",
            (head - helmet_at).length()
        );
    };
    let along = (helmet_at - head).normalize().dot(up);
    assert!(
        along > 0.95,
        "the helmet at {helmet_at:?} is off the head's axis ({along}); the head {head:?}, its \
         up {up:?}"
    );
    // Each item's drawn instance is its wearer's: the body's own and the vest's (both
    // skinned on the skeleton) stand in the wearer's frame, which for a body in a seat is
    // upright at the seat, down or not; the helmet's (rigid, on its socket) stands on the
    // head's socket. Review 3 of the slump found the dressed body placed by the lying frame
    // while its hat was right: this is the test of the drawn instances, not of the reader.
    let items = r
        .character_item_instances(dead)
        .expect("the dressed body draws items");
    let (sk, _) = mannequin();
    let pelvis_node = sk.joints[sk.joint("pelvis").unwrap_or(0)].node;
    let up = joints
        .get(pelvis_node)
        .map(|m| m.transform_vector3(Vec3::Y).normalize())
        .expect("the pelvis is posed");
    for (skinned, instance) in &items {
        let at = instance.transform_point3(Vec3::ZERO);
        let axis = instance.transform_vector3(Vec3::Y).normalize();
        if *skinned {
            // The wearer's frame: upright, its up within 10 degrees of the seated body's,
            // and the body's origin at the seat (the instance's origin is the entity's).
            let seat = sim.world().entity(dead).map_or(Vec3::ZERO, |e| {
                Vec3::new(
                    e.position[0] as f32,
                    e.position[1] as f32,
                    e.position[2] as f32,
                )
            });
            assert!(
                axis.dot(up) > 0.98 && (at - seat).length() < 0.05,
                "a skinned item is drawn at {at:?} with its up {axis:?}: the wearer stands at \
                 {seat:?} with its up {up:?}"
            );
        } else {
            // The helmet: within 5 cm of the head's socket.
            let socket = r
                .socket_frame_of(dead, "head")
                .map(|m| m.transform_point3(Vec3::ZERO))
                .expect("the head's socket is posed");
            assert!(
                (at - socket).length() < 0.05,
                "the helmet is drawn at {at:?}, the head's socket is at {socket:?}"
            );
        }
    }
    // The vest is skinned on the wearer's skeleton, and a worn skin is given the wearer's
    // palette by joint name (`Self::skin`, `remapped_from`): it has no palette of its own, it
    // is the body's, bone for bone. So the vest is posed by the slump as the body is: what
    // `slump-dead-dressed-door.png` shows, looked at by hand.
    assert_eq!(
        r.skinned_items(),
        2,
        "the body's skin and the vest's, both posed by the one palette"
    );
    assert!(
        r.character_palette(dead)
            .is_some_and(|p| p.iter().all(|m| m.is_finite())),
        "the wearer's palette is finite"
    );
}

/// The repository's own Excavator (`examples/spoilbank/world.gamecraft`: a low open machine, a
/// box 0.63 m tall, a driver's seat on it with no cushion) with a dressed driver, up and dead
/// in its seat, from one camera at the height of its hips, so the legs are seen (review 3 of
/// the slump). The oracle: the slumped body's joints stay over the machine's box and its crown
/// is lower than the seated one's. Drawn, on the GPU (skips without an adapter; fails with
/// `GAMECRAFT_REQUIRE_GPU=1`).
#[test]
fn the_repository_s_excavator_keeps_its_dressed_driver_up_and_down() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let vest = common::skinned::vest();
    let helmet = common::skinned::helmet();
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/vest.glb", vest.clone());
    r.provide_asset("models/helmet.glb", helmet.clone());
    let mut sockets = common::skinned::measured(BODY, &bytes);
    for (asset, own) in common::skinned::measured("characters/vest.glb", &vest) {
        sockets.insert(asset, own);
    }
    for (asset, own) in common::skinned::measured("models/helmet.glb", &helmet) {
        sockets.insert(asset, own);
    }
    // The Excavator as the example writes it.
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/spoilbank/world.gamecraft");
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("the example")).expect("json");
    let excavator = doc["entities"]
        .as_array()
        .expect("entities")
        .iter()
        .find(|e| e["name"] == "Excavator")
        .expect("the Excavator")
        .clone();
    let at = excavator["position"]
        .as_array()
        .map(|a| {
            [
                a[0].as_f64().unwrap_or(0.0),
                a[1].as_f64().unwrap_or(0.0),
                a[2].as_f64().unwrap_or(0.0),
            ]
        })
        .unwrap_or([0.0; 3]);
    // The machine without its arm's controls: the seat's `controls` name the actuators of
    // the arm, entities of the example that are not here. The seat itself is as written.
    let mut components: Vec<Component> = excavator["components"]
        .as_array()
        .expect("components")
        .iter()
        .map(|c| serde_json::from_value(c.clone()).expect("a component"))
        .collect();
    for c in &mut components {
        if let Component::Vehicle(v) = c {
            for seat in &mut v.seats {
                seat.controls.clear();
            }
        }
    }
    let vehicle = components
        .iter()
        .find_map(|c| match c {
            Component::Vehicle(v) => Some(v.clone()),
            _ => None,
        })
        .expect("the vehicle");
    let seat = vehicle.seats.first().cloned().expect("the driver's seat");
    let seat_at = [
        at[0] + seat.position[0],
        at[1] + seat.position[1],
        at[2] + seat.position[2],
    ];
    let (sk, _) = mannequin();
    let mut crowns = Vec::new();
    for (name, alive, down) in [("up", false, false), ("dead", false, true)] {
        let mut world = plain();
        // The example's collision layers, as it names them: the machine is on `machine`.
        world.physics = Some(gamecraft_world::Layers {
            layers: doc["physics"]["layers"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            ..gamecraft_world::Layers::default()
        });
        let machine = world
            .add_entity(EntityDraft {
                name: "Excavator".into(),
                position: at,
                components: components.clone(),
                ..EntityDraft::default()
            })
            .unwrap();
        let mut model = gamecraft_world::Model::of(BODY);
        model.attachments = vec![
            gamecraft_world::attachments::Attachment::new("chest", "characters/vest.glb"),
            gamecraft_world::attachments::Attachment::new("head", "models/helmet.glb"),
        ];
        let driver = world
            .add_entity(EntityDraft {
                name: "Driver".into(),
                position: seat_at,
                components: vec![
                    Component::Model(model),
                    Component::Character(Character {
                        seated: Some(gamecraft_world::SeatTaken {
                            vehicle: machine,
                            seat: seat.id.clone(),
                        }),
                        ..Character::default()
                    }),
                    health(alive),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world.set_model_sockets(sockets.clone());
        world.validate().expect("the world is valid");
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        if down {
            let mut w = sim.world().clone();
            w.entity_mut(driver).unwrap().health_mut().unwrap().current = 0.0;
            sim.replace_world(w).unwrap();
            sim.step(5);
        }
        assert_eq!(r.sync(sim.world(), None), Vec::<String>::new(), "{name}");
        r.set_bodies(motions(&sim, [driver, driver, driver]));
        let settled = sim.world().entity(driver).map_or(seat_at, |e| e.position);
        // One camera for both: at the height of the hips, from the machine's side, close.
        let target = [settled[0], settled[1] + 0.5, settled[2] - 0.2];
        still(
            &mut r,
            camera([target[0] - 3.0, target[1] + 0.5, target[2] + 0.3], target),
            clock(&sim),
            &format!("slump-excavator-{name}-side.png"),
        );
        // Every joint of the body over the machine's box, its crown lower when down.
        let machine_at = sim.world().entity(machine).map_or(at, |e| e.position);
        let box_ = (
            [machine_at[0], machine_at[1] + 0.315, machine_at[2]],
            sim.world()
                .entity(machine)
                .map_or(DQuat::IDENTITY, |e| e.orientation().quaternion()),
            [2.88 / 2.0 + 0.6, 2.6, 4.45 / 2.0 + 0.3],
        );
        let mut top = f32::MIN;
        for (joint, p) in joints(&r, &sk, driver) {
            assert!(
                out_of_box(p, &box_) <= OK_M,
                "{name}: {joint} at {p:?} is out of the machine's box"
            );
            top = top.max(p.y);
        }
        crowns.push(top);
    }
    assert!(
        crowns[1] < crowns[0] - 0.25,
        "the crowns, up {} dead {}",
        crowns[0],
        crowns[1]
    );
}

/// A stool on the ground (a vehicle with a seat and nothing round it: the legs are seen, as no
/// machine of the examples has a side low enough for that), a dressed body seated on it, up
/// and dead in the seat, from one camera at the height of its knees (review 3 of the slump).
/// The slump's whole shape is seen here: the hips stay, the torso folds, the head hangs, the
/// hands fall beside the thighs, and the legs never move.
#[test]
fn on_a_stool_the_whole_slump_is_seen_legs_and_all() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let vest = common::skinned::vest();
    let helmet = common::skinned::helmet();
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/vest.glb", vest.clone());
    r.provide_asset("models/helmet.glb", helmet.clone());
    let mut sockets = common::skinned::measured(BODY, &bytes);
    for (asset, own) in common::skinned::measured("characters/vest.glb", &vest) {
        sockets.insert(asset, own);
    }
    for (asset, own) in common::skinned::measured("models/helmet.glb", &helmet) {
        sockets.insert(asset, own);
    }
    let (sk, _) = mannequin();
    let mut crowns = Vec::new();
    for (name, down) in [("up", false), ("dead", true)] {
        let mut world = plain();
        // The stool: a box 0.45 m tall on four castors (a vehicle is a body on wheels, and
        // a vehicle is what seats a body), with one seat on it: the body is seated as in a
        // vehicle (a kept seat), nothing stands round it, and the ground is its floor.
        let castor = |at: [f64; 3]| Wheel {
            radius_m: 0.05,
            steer: true,
            drive: false,
            stiffness: 60.0,
            damping: 7.0,
            suspension_m: 0.05,
            bump_stop_m: Some(0.02),
            ..Wheel::at(at)
        };
        // The seat's place is where the feet stand: on the ground before the stool, and its
        // cushion on the stool's top, so the hips rest there and the soles stay on the
        // ground. A cushion's height is over the vehicle's own place, as every seat's is.
        let mut seat = gamecraft_world::Seat::at("seat", [0.0, 0.0, -0.3], [1.0, 0.0, 0.0]);
        seat.cushion = Some([0.0, 0.45, 0.0]);
        let vehicle = world
            .add_entity(EntityDraft {
                name: "Stool".into(),
                position: [0.0, 0.05, 0.0],
                components: vec![
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: [0.5, 0.4, 0.5],
                        color: [0.4, 0.3, 0.2],
                        ..Shape::default()
                    }),
                    Component::Body(Body::of_mass(20.0)),
                    Component::Vehicle(Vehicle {
                        wheels: vec![
                            castor([-0.2, 0.0, -0.2]),
                            castor([0.2, 0.0, -0.2]),
                            castor([-0.2, 0.0, 0.2]),
                            castor([0.2, 0.0, 0.2]),
                        ],
                        seats: vec![seat],
                        ..Vehicle::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut model = gamecraft_world::Model::of(BODY);
        model.attachments = vec![
            gamecraft_world::attachments::Attachment::new("chest", "characters/vest.glb"),
            gamecraft_world::attachments::Attachment::new("head", "models/helmet.glb"),
        ];
        let seated = world
            .add_entity(EntityDraft {
                name: "Seated".into(),
                position: [0.0, 0.0, -0.3],
                components: vec![
                    Component::Model(model),
                    Component::Character(Character {
                        seated: Some(gamecraft_world::SeatTaken {
                            vehicle,
                            seat: "seat".into(),
                        }),
                        ..Character::default()
                    }),
                    health(!down),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world.set_model_sockets(sockets.clone());
        world.validate().expect("the world is valid");
        let mut sim = Sim::new(world).unwrap();
        sim.step(10);
        if down {
            let mut w = sim.world().clone();
            w.entity_mut(seated).unwrap().health_mut().unwrap().current = 0.0;
            sim.replace_world(w).unwrap();
            sim.step(5);
        }
        assert_eq!(r.sync(sim.world(), None), Vec::<String>::new(), "{name}");
        assert!(
            sim.seated(seated).is_some(),
            "{name}: seated on the stool, pose {:?}; the simulation said {:?}",
            sim.seat_pose(seated),
            sim.problems()
        );
        let m = motions(&sim, [seated, seated, seated]);
        assert_ne!(
            m.get(&seated).map(|m| m.seat),
            Some(Seat::None),
            "{name}: the host hands the seat over"
        );
        r.set_bodies(m);
        let at = sim.world().entity(seated).map_or([0.0; 3], |e| e.position);
        // One camera for both: at the knees' height, from the front quarter, far enough for
        // the whole body.
        let target = [at[0], at[1] + 0.4, at[2] - 0.2];
        still(
            &mut r,
            camera([target[0] - 2.6, target[1] + 0.1, target[2] - 2.6], target),
            clock(&sim),
            &format!("slump-stool-{name}-quarter.png"),
        );
        let mut top = f32::MIN;
        let mut lowest = f32::MAX;
        for (joint, p) in joints(&r, &sk, seated) {
            top = top.max(p.y);
            lowest = lowest.min(p.y);
            assert!(p.y > -0.05, "{name}: {joint} at {p:?} is under the ground");
        }
        // The legs: the feet stay where they sat, on the ground, a little ahead.
        crowns.push((top, lowest));
    }
    assert!(
        crowns[1].0 < crowns[0].0 - 0.25,
        "the crowns, up {} dead {}",
        crowns[0].0,
        crowns[1].0
    );
}

/// The renderer with the mannequin, the example weapon and the carrier in id colours, as
/// `tests/first_person_body.rs` knows them: the body magenta, the gear green, the weapon orange.
fn in_id_colours(r: &mut WorldRenderer) {
    use common::first_person as fp;
    r.provide_asset(BODY, fp::id_colours(&body(), [1.0, 0.0, 1.0]));
    r.provide_asset(fp::WEAPON, fp::id_colours(&fp::weapon(), [1.0, 0.25, 0.0]));
    r.provide_asset(fp::VEST, fp::id_colours(&fp::vest(&[]), [0.0, 1.0, 0.0]));
}

/// A still whose very first picture has bodies down in their seats (2026-12-29): the list is
/// made again for them in that picture (they stand upright in their seats from the bodies,
/// after the sync, where the document alone would lay them on their sides), and what that made
/// again put wrong until that day was the viewer's own weapon: the list made again stood it
/// back on the body's socket, out of the view, with the hands closed round nothing, whichever
/// order the host handed the bodies over in. A viewer on foot by the dumper's open door, the
/// example weapon at the hip, the three people of the dumper dead in their seats: the weapon is
/// on the frame the viewer holds it on, the driver upright in its seat, in the order of the
/// command line (the bodies, then the sync) and in that of the window (the sync, then the
/// bodies), and the two pictures are the same.
#[test]
fn a_still_s_first_picture_with_bodies_down_in_their_seats_keeps_the_viewer_s_weapon_in_its_hands()
{
    use common::first_person as fp;
    let Some((_guard, mut fresh, mut window)) = common::skinned::gpu_pair() else {
        return;
    };
    in_id_colours(&mut fresh);
    in_id_colours(&mut window);
    let sim = settled(false, true, true);
    let who = people(&sim);
    let [driver, ..] = who;
    let mut world = sim.world().clone();
    // The viewer: a soldier of the mannequin with the example weapon and a carrier, as
    // `tests/first_person_body.rs` has one, standing by the dumper's open door.
    let (sockets, held) = fp::measured(&[
        (fp::BODY, &body()),
        (fp::WEAPON, &fp::weapon()),
        (fp::VEST, &fp::vest(&[])),
    ]);
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    let viewer = world
        .add_entity(EntityDraft {
            name: "Viewer".into(),
            position: [-3.4, 0.0, -2.1],
            components: vec![
                Component::Character(Character {
                    eye_height_m: 1.65,
                    ..Character::default()
                }),
                Component::Model(gamecraft_world::Model {
                    wears: vec![fp::worn(
                        fp::VEST,
                        "vest",
                        "armour",
                        40,
                        gamecraft_world::gear::FirstPerson::Both,
                    )],
                    ..gamecraft_world::Model::of(fp::BODY)
                }),
                Component::Weapons(gamecraft_world::Weapons {
                    slots: vec![fp::slot()],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut bodies = motions(&sim, who);
    bodies.insert(
        viewer,
        BodyMotion {
            upright: 1.0,
            ..BodyMotion::default()
        },
    );
    for id in who {
        assert!(
            world.entity(id).is_some_and(|e| e.is_down()),
            "{id:?} is down in its seat"
        );
    }
    // Through the viewer's eyes, at the driver's chest.
    let driver_at = world.entity(driver).map_or([0.0; 3], |e| e.position);
    let camera = Camera {
        position: [-3.4, 1.65, -2.1],
        target: [driver_at[0], driver_at[1] + 0.5, driver_at[2]],
        fov_y_deg: 70.0,
    };
    let time = clock(&sim);
    let first = |r: &mut WorldRenderer, bodies_after_the_sync: bool, name: &str| {
        r.set_followed_character(Some(viewer));
        r.set_hidden_character(Some(viewer));
        r.set_held(Some(gamecraft_render::held::Held::HIP));
        if !bodies_after_the_sync {
            r.set_bodies(bodies.clone());
        }
        assert_eq!(r.sync(&world, None), Vec::<String>::new(), "{name}");
        if bodies_after_the_sync {
            r.set_bodies(bodies.clone());
        }
        still(r, camera, time, name)
    };
    let of_the_command_line = first(&mut fresh, false, "slump-viewer-weapon-bodies-first.png");
    let of_the_window = first(&mut window, true, "slump-viewer-weapon-sync-first.png");

    let whole = |p: &Picture| fp::ids_in(p, p.width as usize / 2, p.height as usize / 2, 480.0)[2];
    for (what, p) in [
        ("the command line's order", &of_the_command_line),
        ("the window's", &of_the_window),
    ] {
        let drawn = whole(p);
        println!("{what}: {drawn} pixels of the weapon");
        assert!(
            drawn > 5_000,
            "{what}: {drawn} pixels of the weapon in the picture"
        );
    }
    // The weapon on the frame the viewer holds it on, and the driver upright in its seat: the
    // instance of each of their items.
    for (what, r) in [
        ("the command line's order", &fresh),
        ("the window's", &window),
    ] {
        let frame = r
            .held_frame()
            .expect("the weapon was drawn on the held frame");
        let rigid: Vec<glam::Mat4> = r
            .character_item_instances(viewer)
            .expect("the viewer's items were drawn")
            .into_iter()
            .filter(|(skinned, _)| !skinned)
            .map(|(_, drawn)| drawn)
            .collect();
        assert!(!rigid.is_empty(), "{what}: the weapon is a rigid item");
        for drawn in rigid {
            let apart = (drawn.as_dmat4() - frame)
                .abs()
                .to_cols_array()
                .into_iter()
                .fold(0.0, f64::max);
            println!("{what}: the weapon drawn at {drawn:?} against the held frame {frame:?}");
            assert!(
                apart < 1e-4,
                "{what}: the viewer's weapon is drawn {apart} off the held frame"
            );
        }
        let items = r
            .character_item_instances(driver)
            .expect("the driver's items were drawn");
        assert!(!items.is_empty(), "{what}: the driver draws items");
        for (skinned, drawn) in items {
            let up = drawn.y_axis.truncate();
            println!("{what}: the driver drawn at {drawn:?} (skinned: {skinned})");
            assert!(
                (up - Vec3::Y).length() < 1e-3,
                "{what}: the driver is drawn with its up {up:?}, not upright in its seat"
            );
        }
    }
    let differing = fp::differing_pixels(&of_the_command_line, &of_the_window);
    println!("the two orders: {differing} pixels differ");
    assert_eq!(differing, 0, "the two orders draw the same picture");
}
