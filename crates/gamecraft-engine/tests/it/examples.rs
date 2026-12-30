//! Every spec's `example` runs on a fresh session of the example world, and every World
//! command's example is undone and redone exactly.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, example_with_mounts, playing};
use gamecraft_engine::{Scope, Session};
use gamecraft_world::Sheet;

/// Play commands whose example runs without a simulation.
const RUN_WITHOUT_SIMULATION: [&str; 2] = ["sim.start", "sim.state"];

/// Commands whose example needs a model with measured sockets (derived data a bare world
/// lacks): they run on the example world with a mounted model.
const NEEDS_SOCKETS: &str = "attachment.";

/// Commands whose example names the timer `chime`: the example world has no timers (giving
/// it one would change its hash), so they run on the example world with that timer added to
/// the document before the session starts, which is no undo step. `timer.add`'s own example
/// adds a timer called `bell`.
const NEEDS_TIMER: &str = "timer.";

/// For `sim.undo`: the example world played in turns (a view rule the document lacks, so
/// it is set here, which changes no hash of the example), after one move.
fn session_with_a_turn() -> Session {
    let mut world = example().document().clone();
    world.view.turn_based = true;
    let mut s = Session::new(world);
    s.run("sim.start", &serde_json::json!({})).unwrap();
    s.run(
        "sim.input",
        &serde_json::json!({"entity": "Scout", "forward": 1}),
    )
    .unwrap();
    s.run("sim.step", &serde_json::json!({"ticks": 1})).unwrap();
    s
}

/// For `edit.undo` and `edit.redo`: the example world after one change of the document, a
/// command's (so it is one undo step), which `edit.redo`'s example takes back first.
fn session_with_a_step(undone: bool) -> Session {
    let mut s = example();
    s.run(
        "entity.add",
        &serde_json::json!({"name": "Tower", "position": [3.0, 0.0, -2.0]}),
    )
    .unwrap();
    if undone {
        s.run("edit.undo", &serde_json::json!({})).unwrap();
    }
    s
}

fn session_with_timer(playing: bool) -> Session {
    let mut world = example().document().clone();
    world.timers.push(gamecraft_world::Timer {
        id: "chime".into(),
        duration_s: 30.0,
    });
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// World commands whose example needs a running simulation, where a World command changes the
/// running world and is no undo step of the document (so the undo test leaves them out).
const WORLD_EXAMPLE_WHILE_PLAYING: [&str; 1] = ["inventory.throw"];

/// Commands whose example needs a body: the example world's crate has none (giving it one
/// would change its hash), so they run on the example world with a `body` component on the
/// crate added to the document before the session starts, which is no undo step.
const NEEDS_BODY: &str = "body.";

fn session_with_body(playing: bool) -> Session {
    let mut world = example().document().clone();
    world
        .entity_mut(gamecraft_world::EntityId(1))
        .unwrap()
        .set_component(gamecraft_world::Component::Body(
            gamecraft_world::Body::default(),
        ));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs an entity that belongs to another: the example world has
/// none (giving it one would change its hash), so they run on the example world with the
/// crate attached under the oak, added to the document before the session starts, which is no
/// undo step (`entity.detach` detaches it).
const NEEDS_PARENT: &str = "entity.detach";

fn session_with_parent(playing: bool) -> Session {
    let mut world = example().document().clone();
    world
        .attach(
            gamecraft_world::EntityId(1),
            gamecraft_world::EntityId(2),
            true,
        )
        .unwrap();
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a body that is down within Scout's reach and a `drag` block
/// on Scout: the example world has one character (giving it another would change its hash),
/// so they run on the example world with a `Casualty` added, dead from the start, a metre
/// and a fifth in front of Scout, and Scout a `drag` block, added to the document before the
/// session starts, which is no undo step. `body.release` needs the hold already.
const NEEDS_DRAG: [&str; 2] = ["body.take", "body.release"];

/// Commands whose example needs a body that bleeds within Scout's reach and a dressing Scout
/// carries: the example world has one character (giving it another would change its hash), so
/// they run on the example world with a `Patient` added a metre and a half east of Scout, its
/// right thigh bleeding 100 mL/min from a round of a harmless gun in tick 1, and with Scout
/// given a container whose slot holds a dressing, added to the document before the session
/// starts, which is no undo step.
const NEEDS_TREAT: [&str; 1] = ["body.treat"];

fn session_with_casualty(held: bool) -> Session {
    let mut world = example().document().clone();
    let at = world
        .entity_mut(gamecraft_world::EntityId(3))
        .unwrap()
        .position;
    // A medic beside Scout facing north, the body a metre and a fifth before it.
    world
        .add_entity(gamecraft_world::EntityDraft {
            name: "Medic".to_owned(),
            position: [at[0] + 2.0, at[1], at[2]],
            components: vec![gamecraft_world::Component::Character(
                gamecraft_world::Character {
                    drag: Some(gamecraft_world::Drag::default()),
                    ..gamecraft_world::Character::default()
                },
            )],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
    let casualty = gamecraft_world::EntityDraft {
        name: "Casualty".to_owned(),
        position: [at[0] + 2.0, at[1], at[2] - 1.2],
        components: vec![
            gamecraft_world::Component::Character(gamecraft_world::Character::default()),
            gamecraft_world::Component::Health(gamecraft_world::Health {
                current: 0.0,
                ..gamecraft_world::Health::default()
            }),
        ],
        ..gamecraft_world::EntityDraft::default()
    };
    world.add_entity(casualty).unwrap();
    let mut s = Session::new(world);
    s.run("sim.start", &serde_json::json!({})).unwrap();
    s.run("sim.step", &serde_json::json!({"ticks": 5})).unwrap();
    if held {
        s.run(
            "body.take",
            &serde_json::json!({"entity": "Casualty", "by": "Medic"}),
        )
        .unwrap();
    }
    s
}

/// The example world with a patient that bleeds by Scout, for `body.treat`'s example
/// ([`NEEDS_TREAT`]): playing, the wound open and bleeding.
fn session_with_patient() -> Session {
    use gamecraft_world::{
        Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones, Item,
        Launcher, Slot, Treatment, TreatmentKind,
    };
    let mut world = example().document().clone();
    let at = world.entity_mut(EntityId(3)).unwrap().position;
    // The gun 10 m north of the patient, at the height of its right thigh, firing south.
    let patient_at = [at[0] + 1.5, at[1], at[2]];
    world
        .add_entity(EntityDraft {
            name: "Gun".to_owned(),
            position: [patient_at[0] + 0.105, patient_at[1], patient_at[2] + 10.0],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                ballistic_coefficient: 135.0,
                dispersion_mrad: 0.0,
                rate_s: 0.1,
                magazine: 30,
                reload_s: 2.5,
                damage_per_joule: 0.0,
                muzzle_height_m: 0.4,
                max_flight_s: 10.0,
                sound_range_m: 0.0,
                diameter_mm: Some(5.7),
                penetrator: 0.6,
                tissue_depth_m: Some(0.2),
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let thigh = {
        let mut zone = HitZone::defaults()
            .into_iter()
            .find(|z| z.name == "leg_right")
            .unwrap();
        zone.bleed_ml_per_min = Some(100.0);
        zone
    };
    world
        .add_entity(EntityDraft {
            name: "Patient".to_owned(),
            position: patient_at,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health {
                    max: 100.0,
                    current: 100.0,
                    armor: 0.0,
                    blood_volume_ml: Some(5000.0),
                    bleed_down_share: Some(0.35),
                    incapacitation: None,
                }),
                Component::HitZones(HitZones { zones: vec![thigh] }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    // A dressing in a slot of Scout's.
    let dressing = world
        .add_entity(EntityDraft {
            name: "Dressing".to_owned(),
            position: [at[0], at[1] + 1.0, at[2]],
            components: vec![
                Component::Item(Item::default()),
                Component::Treatment(Treatment {
                    kind: TreatmentKind::Dressing,
                    applies_to: Some(vec![
                        gamecraft_world::TreatSite::Limb,
                        gamecraft_world::TreatSite::Junctional,
                        gamecraft_world::TreatSite::Truncal,
                    ]),
                    duration_s: 4.0,
                    stop_share: Some(0.9),
                    function_share: None,
                    health_per_s: None,
                    blood_ml_per_s: None,
                    up_to: None,
                    revive_health: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let scout = world.entity_mut(EntityId(3)).unwrap();
    scout.components.push(Component::Container(Container {
        slots: vec![Slot::named("kit")],
        ..Container::default()
    }));
    world.stow(dressing, EntityId(3), "kit").unwrap();
    let mut s = Session::new(world);
    s.run("sim.start", &serde_json::json!({})).unwrap();
    s.run("sim.fire", &serde_json::json!({"entity": "Gun"}))
        .unwrap();
    s.run("sim.step", &serde_json::json!({"ticks": 60}))
        .unwrap();
    let state = s.run("sim.state", &serde_json::json!({})).unwrap();
    let patient = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Patient")
        .expect("the patient is in the state");
    assert!(patient.get("wounds").is_some(), "{patient}");
    s
}

/// Commands whose example needs a light body within Scout's reach and a `throw` block on it:
/// the example world's crate has no body and stands 7 m away (giving it one would change the
/// hash), so they run on the example world with the crate given a body of 5 kg, a metre in
/// front of Scout, and Scout a `throw` block, added to the document before the session starts,
/// which is no undo step. `body.put_down` and `body.throw` need it in Scout's hands already.
const NEEDS_HANDS: [&str; 3] = ["body.pick_up", "body.put_down", "body.throw"];

fn session_with_hands(held: bool) -> Session {
    let mut world = example().document().clone();
    let ground = world
        .build_ground()
        .unwrap()
        .unwrap()
        .field
        .height_at(0.0, -1.2)
        .unwrap();
    let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_.position = [0.0, ground, -1.2];
    crate_.set_component(gamecraft_world::Component::Body(gamecraft_world::Body {
        mass_kg: Some(5.0),
        ..gamecraft_world::Body::default()
    }));
    let scout = world.entity_mut(gamecraft_world::EntityId(3)).unwrap();
    let mut character = scout.character().unwrap().clone();
    character.throw = Some(gamecraft_world::Throw::default());
    scout.set_component(gamecraft_world::Component::Character(character));
    let mut s = Session::new(world);
    s.run("sim.start", &serde_json::json!({})).unwrap();
    s.run("sim.step", &serde_json::json!({"ticks": 30}))
        .unwrap();
    if held {
        s.run(
            "body.pick_up",
            &serde_json::json!({"entity": "Crate", "by": "Scout"}),
        )
        .unwrap();
    }
    s
}

/// Commands whose example needs a road that flattens the ground: the example world has no
/// road (giving it one would change its hash), so they run on the example world with a road
/// called `Lane` laid over its terrain by `road.add`, flattening the ground with a wall; a
/// query is no undo step.
const NEEDS_LANE: &str = "query.road_";

fn session_with_lane(playing: bool) -> Session {
    let mut s = Session::new(example().document().clone());
    s.run(
        "road.add",
        &serde_json::json!({
            "name": "Lane",
            "points": [[20, 40], [60, 40]],
            "flatten": {"shoulder_m": 8, "wall": {"above_m": 0.5}}
        }),
    )
    .unwrap();
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a joint: as the body commands', and with the crate hinged to
/// the world about Y at the middle of its bottom edge (`joint.add` replaces that joint,
/// `joint.set` changes it, `joint.inspect` reads it).
const NEEDS_JOINT: &str = "joint.";

fn session_with_joint(playing: bool) -> Session {
    let mut world = example().document().clone();
    let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_.set_component(gamecraft_world::Component::Body(
        gamecraft_world::Body::default(),
    ));
    crate_.set_component(gamecraft_world::Component::Joint(gamecraft_world::Joint {
        anchor: [-0.5, 0.0, 0.0],
        ..gamecraft_world::Joint::to_world(gamecraft_world::JointKind::Revolute(
            gamecraft_world::joint::Revolute {
                axis: [0.0, 1.0, 0.0],
                limits_deg: Some([0.0, 90.0]),
                motor: None,
                actuator: None,
            },
        ))
    }));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a breakable: the example world's crate is not one (giving
/// it one would change its hash), so `entity.break` runs on the example world with a
/// `breakable` component on the crate added to the document before the session starts, which
/// is no undo step.
const NEEDS_BREAKABLE: &str = "entity.break";

fn session_with_breakable(playing: bool) -> Session {
    let mut world = example().document().clone();
    world
        .entity_mut(gamecraft_world::EntityId(1))
        .unwrap()
        .set_component(gamecraft_world::Component::Breakable(
            gamecraft_world::Breakable::default(),
        ));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a tool: as the body commands', and with a bucket's edge along
/// the front of the crate's bottom (`tool.add` replaces it, `tool.set` changes it,
/// `tool.remove` takes it off, `tool.inspect` reads it while playing).
const NEEDS_TOOL: &str = "tool.";

fn session_with_tool(playing: bool) -> Session {
    let mut world = example().document().clone();
    let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_.set_component(gamecraft_world::Component::Body(
        gamecraft_world::Body::default(),
    ));
    crate_.set_component(gamecraft_world::Component::Tool(
        gamecraft_world::Tool::bucket([[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5]]),
    ));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a task: the example world has none (giving it one would
/// change its hash), so they run on the example world with a `task` on the crate added to the
/// document before the session starts, which is no undo step (`task.add` replaces it,
/// `task.set` changes it, `task.remove` and `task.inspect` read it).
const NEEDS_TASK: &str = "task.";

fn session_with_task(playing: bool) -> Session {
    let mut world = example().document().clone();
    let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_.set_component(gamecraft_world::Component::Task(gamecraft_world::Task {
        kind: "haul".into(),
        duration_s: 4.0,
        ..gamecraft_world::Task::of("haul")
    }));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a vehicle: as the body commands', and with four wheels under
/// the crate (`vehicle.add` replaces the vehicle, `vehicle.set` changes it, `vehicle.inspect`
/// reads it).
const NEEDS_VEHICLE: &str = "vehicle.";

fn session_with_vehicle(playing: bool) -> Session {
    let mut world = example().document().clone();
    let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_.set_component(gamecraft_world::Component::Body(
        gamecraft_world::Body::default(),
    ));
    let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..gamecraft_world::Wheel::at([x, 0.0, z])
    };
    crate_.set_component(gamecraft_world::Component::Vehicle(
        gamecraft_world::Vehicle {
            // With brakes, and so a parking brake (`vehicle.park`).
            brakes: Some(gamecraft_world::Brakes::default()),
            ..gamecraft_world::Vehicle::on(vec![
                wheel(-0.8, -1.3),
                wheel(0.8, -1.3),
                wheel(-0.8, 1.3),
                wheel(0.8, 1.3),
            ])
        },
    ));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// The commands whose examples need loose soil standing as poured and a soil of the world's
/// own (`soil.settle`, `soil.forget`): the example world has neither, which would change its
/// hash; `common::with_soil` gives it both.
const NEEDS_SOIL: &str = "soil.";

/// The command whose example needs a vehicle with hit zones: `vehicle.repair` mends them.
const NEEDS_ZONES: &str = "vehicle.repair";

fn session_with_zones(playing: bool) -> Session {
    let mut world = example().document().clone();
    let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_.set_component(gamecraft_world::Component::Body(
        gamecraft_world::Body::default(),
    ));
    let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..gamecraft_world::Wheel::at([x, 0.0, z])
    };
    let mut vehicle = gamecraft_world::Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ]);
    vehicle.zones = vec![gamecraft_world::VehicleZone::boxed(
        "engine",
        [0.0, 0.5, -1.6],
        [1.4, 0.8, 1.0],
    )];
    crate_.set_component(gamecraft_world::Component::Vehicle(vehicle));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a vehicle with seats and Scout beside it: `vehicle.enter`
/// seats it, and `vehicle.exit` and `ai.drive` need it seated already.
const NEEDS_SEATS: [&str; 3] = ["vehicle.enter", "vehicle.exit", "ai.drive"];

fn session_with_seats(playing: bool, seated: bool) -> Session {
    let mut world = example().document().clone();
    // The crate beside Scout on the valley's ground, its driver's seat within the reach; the
    // seats' exit points a metre up, so the ground beside it is a step or a drop, never a
    // wall.
    let ground = world
        .build_ground()
        .unwrap()
        .unwrap()
        .field
        .height_at(-2.0, 1.0)
        .unwrap();
    let crate_ = world.entity_mut(gamecraft_world::EntityId(1)).unwrap();
    crate_.position = [-2.0, ground, 1.0];
    crate_.set_component(gamecraft_world::Component::Body(
        gamecraft_world::Body::default(),
    ));
    let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
        drive: z > 0.0,
        steer: z < 0.0,
        ..gamecraft_world::Wheel::at([x, 0.0, z])
    };
    let seat = |id: &str, role: &str, x: f64| gamecraft_world::Seat {
        id: id.into(),
        role: role.into(),
        position: [x, 0.1, -0.5],
        exit: [if x < 0.0 { -1.6 } else { 1.6 }, 1.0, -0.5],
        yaw_deg: 0.0,
        camera: None,
        eye: None,
        door: true,
        weapons: true,
        posture: gamecraft_world::SeatPosture::Sit,
        cushion: None,
        feet: None,
        clip: None,
        hands: None,
        steering_wheel: None,
        mount: None,
        controls: Vec::new(),
    };
    crate_.set_component(gamecraft_world::Component::Vehicle(
        gamecraft_world::Vehicle {
            wheels: vec![
                wheel(-0.8, -1.3),
                wheel(0.8, -1.3),
                wheel(-0.8, 1.3),
                wheel(0.8, 1.3),
            ],
            seats: vec![
                seat("driver", "driver", -0.4),
                seat("passenger", "passenger", 0.4),
            ],
            ..gamecraft_world::Vehicle::default()
        },
    ));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    if seated {
        s.run(
            "vehicle.enter",
            &serde_json::json!({"entity": "Scout", "vehicle": "Crate", "seat": "driver"}),
        )
        .unwrap();
    }
    s
}

/// Commands whose example needs a vehicle with a ring mount and Scout serving it:
/// `vehicle.aim` turns the mount of the seat the gunner sits in.
const NEEDS_MOUNT: [&str; 1] = ["vehicle.aim"];

/// The crate with seats, playing, given a third seat `gunner` with a ring mount through
/// `vehicle.set` while it plays, and Scout in it: the ring over its roof, the muzzle a metre
/// ahead of the trunnion, a launcher without spread.
fn session_with_mount() -> Session {
    let mut s = session_with_seats(true, false);
    let seats = serde_json::json!([
        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5],
         "exit": [-1.6, 1.0, -0.5]},
        {"id": "passenger", "role": "passenger", "position": [0.4, 0.1, -0.5],
         "exit": [1.6, 1.0, -0.5]},
        {"id": "gunner", "role": "gunner", "position": [0.0, 0.6, 0.9], "exit": [1.6, 1.0, 0.9],
         "mount": {
             "ring": "ring", "cradle": "cradle",
             "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
             "launcher": {"muzzle_velocity_mps": 800, "ballistic_coefficient": 199.6,
                          "dispersion_mrad": 0, "magazine": 100}
         }}
    ]);
    s.run(
        "vehicle.set",
        &serde_json::json!({"entity": "Crate", "seats": seats}),
    )
    .unwrap();
    s.run(
        "vehicle.enter",
        &serde_json::json!({"entity": "Scout", "vehicle": "Crate", "seat": "gunner"}),
    )
    .unwrap();
    s
}

/// Commands whose example needs a plate that wears: the example world's Scout wears none
/// (giving it one would change its hash), so they run on the example world with a `ceramic`
/// material that wears in the table and a plate of it over Scout's thorax added to the
/// document before the session starts, which is no undo step.
const NEEDS_PLATE: &str = "plate.";
fn session_with_plate(playing: bool) -> Session {
    use gamecraft_world::{Component, EntityId, Material, Plate, PlateFacing, Plates, Wear};
    let mut world = example().document().clone();
    world.materials.insert(
        "ceramic".into(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 5000.0,
            hard: true,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            wear: Some(Wear {
                radius_m: 0.025,
                loss_m_per_j: 1e-5,
                fails_after_j: Some(6000.0),
            }),
        },
    );
    world
        .entity_mut(EntityId(3))
        .unwrap()
        .set_component(Component::Plates(Plates {
            plates: vec![Plate {
                zone: "thorax".into(),
                facing: PlateFacing::Front.into(),
                material: "ceramic".into(),
                thickness_m: 0.02,
                ..Plate::default()
            }],
        }));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a launcher with held parts: the example world's Scout
/// declares none (giving it some would change its hash), so they run on the example world
/// with the parts declared on Scout's launcher before the session starts, which is no undo
/// step.
const NEEDS_PARTS: &str = "launcher.";

fn session_with_parts(playing: bool) -> Session {
    use gamecraft_world::{Component, EntityId, Part, Parts, SelectorPart};
    let mut world = example().document().clone();
    let states = |list: &[(&str, Option<&str>)]| {
        list.iter()
            .map(|(s, c)| (s.to_string(), c.map(str::to_string)))
            .collect()
    };
    let scout = world.entity_mut(EntityId(3)).unwrap();
    let mut launcher = scout.launcher().unwrap().clone();
    launcher.parts = Some(Box::new(Parts {
        cover: Some(Part {
            node: "port_cover".into(),
            states: states(&[("open", Some("cover_open"))]),
        }),
        bolt: Some(Part {
            node: "bolt_carrier".into(),
            states: states(&[("back", Some("bolt_back"))]),
        }),
        selector: Some(SelectorPart {
            node: "selector".into(),
            at_start: "semi".into(),
            states: states(&[("semi", None), ("auto", Some("selector_auto"))]),
        }),
    }));
    scout.set_component(Component::Launcher(launcher));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a world with its own bus, a duck and a track: the example
/// world has none (giving it them would change its hash), so they run on the example world
/// with the bus `ambience`, the duck of `music` under `voice` and the track `menu` added to
/// the document before the session starts, which is no undo step.
const NEEDS_MIXER: [&str; 5] = [
    "audio.bus.remove",
    "audio.duck.remove",
    "music.remove",
    "music.play",
    "music.stop",
];

fn session_with_mixer(playing: bool) -> Session {
    let mut world = example().document().clone();
    world.audio = Some(gamecraft_world::Audio {
        buses: vec![gamecraft_world::Bus::named(
            "ambience",
            Some("music"),
            -6.0,
            false,
        )],
        music: vec![gamecraft_world::Track {
            id: "menu".into(),
            files: vec!["assets/music/menu.ogg".into()],
            ..gamecraft_world::Track::default()
        }],
        ducks: vec![gamecraft_world::Duck {
            bus: "music".into(),
            under: "voice".into(),
            amount_db: -12.0,
            attack_s: 0.2,
            release_s: 1.0,
        }],
    });
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a team: the example world has none (giving it one would
/// change its hash), so they run on the example world with a team `Section` of Scout added to
/// the document before the session starts, which is no undo step. `team.add`'s own example
/// adds a team called `Squad`.
const NEEDS_TEAM: &str = "team.";

fn session_with_team(playing: bool) -> Session {
    let mut world = example().document().clone();
    let scout = gamecraft_world::EntityId(3);
    if let Some(entity) = world.entity_mut(scout)
        && entity.behaviour().is_none()
    {
        entity.set_component(gamecraft_world::Component::Behaviour(
            gamecraft_world::Behaviour::default(),
        ));
    }
    world
        .add_entity(gamecraft_world::EntityDraft {
            name: "Section".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![gamecraft_world::Component::Team(gamecraft_world::Team::of(
                vec![scout],
            ))],
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs two sides: the example world has none (giving it one would
/// change its hash), so they run on the example world with Scout tagged `team:blue` and a
/// character `Raider` tagged `team:red` beside it added to the document before the session
/// starts, which is no undo step.
const NEEDS_SIDES: &str = "side.";

fn session_with_sides(playing: bool) -> Session {
    use gamecraft_world::{Character, Component, EntityDraft, EntityId, Tags};
    let mut world = example().document().clone();
    let scout = world.entity_mut(EntityId(3)).unwrap();
    scout.set_component(Component::Tags(Tags {
        tags: vec!["team:blue".into()],
    }));
    world
        .add_entity(EntityDraft {
            name: "Raider".into(),
            position: [4.0, 0.0, -3.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Tags(Tags {
                    tags: vec!["team:red".into()],
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a container with an item in it (`common::with_inventory`).
const NEEDS_INVENTORY: &str = "inventory.";

/// Commands of the window's screens: they need a character with an inventory.
const NEEDS_SCREEN: &str = "ui.";

/// A playing world with sound settings: the `sound.emit` example needs them, and the example
/// world has none (giving it some would change its hash).
fn with_sound_playing() -> Session {
    let mut world = example().document().clone();
    world.sound = Some(gamecraft_world::Sound::default());
    let mut s = Session::new(world);
    s.run("sim.start", &serde_json::json!({})).unwrap();
    s
}

/// Commands whose example needs a door: the example world's crate given one, as `door.add`
/// gives it (`door.set` changes it, `door.open`, `door.close`, `door.lock` and `door.unlock`
/// move it or keep it, `door.remove` takes it, `door.inspect` reads it). The door stands
/// open for `door.close` and is locked for `door.unlock`, which do nothing to a door that
/// is already so.
const NEEDS_DOOR: &str = "door.";

fn session_with_door(playing: bool, name: &str) -> Session {
    let mut world = example().document().clone();
    let door = gamecraft_world::Door {
        open: name == "door.close",
        locked: name == "door.unlock",
        ..gamecraft_world::Door::default()
    };
    world
        .entity_mut(gamecraft_world::EntityId(1))
        .unwrap()
        .set_component(gamecraft_world::Component::Door(door));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a sheet: the example world has none (giving it one would
/// change its hash), so they run on the example world with the sheet `town` (4 x 2 frames of
/// `sprites/town.png`) added to the document before the session starts, which is no undo
/// step. `sheet.add`'s own example adds a sheet called `town` with another grid.
const NEEDS_SHEET: &str = "sheet.";

/// Commands whose example needs a tile map: as the sheet's, and with an entity `Ground` at
/// the origin carrying a 16 x 16 map of 1 m cells of `town`, its first row showing tile 3
/// and every other cell empty.
const NEEDS_TILEMAP: [&str; 2] = ["tilemap.", "query.tile"];

fn session_with_tilemap(playing: bool) -> Session {
    use gamecraft_world::{Component, EntityDraft, Sheet, TileMap, TilePlane};
    let mut world = example().document().clone();
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
    let tiles: Vec<i32> = (0..256).map(|i| if i < 16 { 3 } else { -1 }).collect();
    world
        .add_entity(EntityDraft {
            name: "Ground".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::TileMap(TileMap::new(
                "town",
                TilePlane::Ground,
                [16, 16],
                [1.0, 1.0],
                tiles,
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

fn session_with_sheet(playing: bool) -> Session {
    let mut world = example().document().clone();
    world
        .sheets
        .insert("town".into(), Sheet::new("sprites/town.png", [4, 2]));
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

/// Commands whose example needs a material or a surface: the example world's tables are
/// empty (giving them one would change its hash), so they run on the example world with a
/// `drywall` material and the surface of a `clay` added to the document before the session
/// starts, which is no undo step. `material.set`'s own example adds one called `drywall`, and
/// `surface.set`'s own example the surface of the `clay`.
const NEEDS_MATERIAL: &str = "material.";
const NEEDS_SURFACE: &str = "surface.";

fn session_with_material(playing: bool) -> Session {
    use gamecraft_world::Material;
    let mut world = example().document().clone();
    world.materials.insert(
        "drywall".into(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 270.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 300.0,
            density_kg_m3: Some(800.0),
            wear: None,
        },
    );
    world
        .surfaces
        .insert("clay".into(), gamecraft_world::Surface::FULL);
    let mut s = Session::new(world);
    if playing {
        s.run("sim.start", &serde_json::json!({})).unwrap();
    }
    s
}

fn session_for(name: &str, scope: Scope) -> Session {
    let needs_timer = name.starts_with(NEEDS_TIMER) && name != "timer.add";
    if name == "projectile.place" {
        // A round in flight: the Scout's, one step after it left.
        let mut s = playing();
        s.run("sim.fire", &serde_json::json!({"entity": "Scout"}))
            .unwrap();
        s.run("sim.step", &serde_json::json!({"ticks": 1})).unwrap();
        s
    } else if name == "camera.clear" {
        let mut world = example().document().clone();
        world.view.camera = Some(gamecraft_world::WorldCamera::default());
        Session::new(world)
    } else if name == "script.remove" {
        let mut world = example().document().clone();
        world.scripts.push(gamecraft_world::Script {
            id: "count".into(),
            when: gamecraft_world::ScriptWhen::Scenario(gamecraft_world::When::Start),
            source: "emit(\"var.set\", #{name: \"count\", add: 1});".into(),
        });
        Session::new(world)
    } else if name == "sim.undo" {
        session_with_a_turn()
    } else if name == "edit.undo" || name == "edit.redo" {
        session_with_a_step(name == "edit.redo")
    } else if name.starts_with(NEEDS_LANE) {
        session_with_lane(false)
    } else if needs_timer {
        session_with_timer(scope == Scope::Play)
    } else if WORLD_EXAMPLE_WHILE_PLAYING.contains(&name) {
        // A thrown item is a rigid body until it lies still: nothing falls on a document, so
        // the example needs the example world playing.
        common::with_inventory(true)
    } else if name.starts_with(NEEDS_INVENTORY) {
        common::with_inventory(scope == Scope::Play)
    } else if name.starts_with(NEEDS_SCREEN) {
        // The screen's commands act on the inventory of Scout; `ui.act` on its open screen.
        let mut s = common::with_inventory(scope == Scope::Play);
        if name == "ui.act" {
            s.run(
                "ui.open",
                &serde_json::json!({"screen": "inventory", "for": "Scout"}),
            )
            .unwrap();
        }
        s
    } else if name.starts_with(NEEDS_PARTS) {
        session_with_parts(scope == Scope::Play)
    } else if name.starts_with(NEEDS_TEAM) && name != "team.add" {
        session_with_team(scope == Scope::Play)
    } else if name.starts_with(NEEDS_SIDES) {
        session_with_sides(scope == Scope::Play)
    } else if NEEDS_SEATS.contains(&name) {
        session_with_seats(scope == Scope::Play, name != "vehicle.enter")
    } else if NEEDS_MOUNT.contains(&name) {
        session_with_mount()
    } else if name.starts_with(NEEDS_PARENT) {
        session_with_parent(scope == Scope::Play)
    } else if NEEDS_HANDS.contains(&name) {
        session_with_hands(name != "body.pick_up")
    } else if NEEDS_DRAG.contains(&name) {
        session_with_casualty(name == "body.release")
    } else if NEEDS_TREAT.contains(&name) {
        session_with_patient()
    } else if name.starts_with(NEEDS_BODY) || name == "query.contacts" {
        session_with_body(scope == Scope::Play)
    } else if name.starts_with(NEEDS_TASK) {
        session_with_task(scope == Scope::Play)
    } else if name.starts_with(NEEDS_JOINT) {
        session_with_joint(scope == Scope::Play)
    } else if name.starts_with(NEEDS_TOOL) {
        session_with_tool(scope == Scope::Play)
    } else if name.starts_with(NEEDS_SOIL) {
        common::with_soil(scope == Scope::Play)
    } else if name == NEEDS_BREAKABLE {
        session_with_breakable(scope == Scope::Play)
    } else if name.starts_with(NEEDS_ZONES) {
        session_with_zones(scope == Scope::Play)
    } else if name.starts_with(NEEDS_VEHICLE) {
        session_with_vehicle(scope == Scope::Play)
    } else if name.starts_with(NEEDS_DOOR) && name != "door.add" {
        session_with_door(scope == Scope::Play, name)
    } else if name.starts_with(NEEDS_PLATE) {
        session_with_plate(scope == Scope::Play)
    } else if NEEDS_MIXER.contains(&name) {
        session_with_mixer(scope == Scope::Play)
    } else if name == "sound.emit" {
        with_sound_playing()
    } else if NEEDS_TILEMAP.iter().any(|prefix| name.starts_with(prefix)) {
        session_with_tilemap(scope == Scope::Play)
    } else if name.starts_with(NEEDS_SHEET) && name != "sheet.add" {
        session_with_sheet(scope == Scope::Play)
    } else if (name.starts_with(NEEDS_MATERIAL) && name != "material.set")
        || (name.starts_with(NEEDS_SURFACE) && name != "surface.set")
    {
        session_with_material(scope == Scope::Play)
    } else if scope == Scope::Play && !RUN_WITHOUT_SIMULATION.contains(&name) {
        playing()
    } else if name.starts_with(NEEDS_SOCKETS) {
        example_with_mounts()
    } else {
        example()
    }
}

#[test]
fn every_example_runs() {
    let base = example();
    let specs: Vec<_> = base.specs().into_iter().cloned().collect();
    assert!(specs.len() >= 16);
    for spec in specs {
        let mut s = session_for(&spec.name, spec.scope);
        let r = s.run(&spec.name, &spec.example);
        assert!(r.is_ok(), "{} {}: {:?}", spec.name, spec.example, r);
        // The example is valid against its own spec, and the notation names every parameter.
        assert!(spec.check(&spec.example).is_ok(), "{}", spec.name);
        for p in &spec.params {
            assert!(
                spec.notation().contains(&format!("\"{}\"", p.name)),
                "{}",
                spec.name
            );
            assert!(!p.doc.is_empty(), "{}.{} has no doc", spec.name, p.name);
        }
    }
}

#[test]
fn every_world_example_is_one_exact_undo_step() {
    let base = example();
    let specs: Vec<_> = base
        .specs()
        .into_iter()
        .filter(|s| {
            s.scope == Scope::World && !WORLD_EXAMPLE_WHILE_PLAYING.contains(&s.name.as_str())
        })
        .cloned()
        .collect();
    for spec in specs {
        let mut s = session_for(&spec.name, spec.scope);
        let before = s.document().clone();
        let rev = s.revision();
        s.run(&spec.name, &spec.example).unwrap();
        let after = s.document().clone();
        assert_ne!(
            after, before,
            "{}: the example changes the document",
            spec.name
        );
        assert!(s.revision() > rev, "{}", spec.name);
        s.undo().unwrap();
        assert_eq!(*s.document(), before, "{}: undo", spec.name);
        assert!(!s.can_undo(), "{}: one step", spec.name);
        s.redo().unwrap();
        assert_eq!(*s.document(), after, "{}: redo", spec.name);
    }
}

#[test]
fn queries_change_nothing() {
    let base = example();
    for spec in base.specs().into_iter().filter(|s| s.scope == Scope::Query) {
        let sessions = if spec.name.starts_with(NEEDS_INVENTORY) {
            [common::with_inventory(false), common::with_inventory(true)]
        } else if spec.name.starts_with(NEEDS_TEAM) {
            [session_with_team(false), session_with_team(true)]
        } else if spec.name.starts_with(NEEDS_TASK) {
            [session_with_task(false), session_with_task(true)]
        } else if NEEDS_TILEMAP.iter().any(|p| spec.name.starts_with(p)) {
            [session_with_tilemap(false), session_with_tilemap(true)]
        } else if spec.name.starts_with(NEEDS_SHEET) {
            [session_with_sheet(false), session_with_sheet(true)]
        } else if spec.name.starts_with(NEEDS_LANE) {
            [session_with_lane(false), session_with_lane(true)]
        } else if spec.name.starts_with(NEEDS_SOIL) {
            [common::with_soil(false), common::with_soil(true)]
        } else {
            [example(), playing()]
        };
        for mut s in sessions {
            let (doc, cur, rev, view) = (
                s.document().clone(),
                s.current_world().clone(),
                s.revision(),
                s.view_revision(),
            );
            s.run(&spec.name, &spec.example).unwrap();
            assert_eq!(
                (
                    s.document(),
                    s.current_world(),
                    s.revision(),
                    s.view_revision()
                ),
                (&doc, &cur, rev, view),
                "{}",
                spec.name
            );
        }
    }
}
