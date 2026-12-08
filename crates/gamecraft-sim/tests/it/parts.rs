//! The separable parts of a launcher in a running world (`gamecraft_sim::parts`): the held
//! parts move with the shots and with `Sim::set_part` and `Sim::charge`, a spent case comes
//! out of the ejection port on every shot and the empty magazine drops on an empty reload,
//! the loose parts fall, land and go after their life, and all of it is in the state hash
//! while a launcher declares it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::flat_world;
use gamecraft_math::Portable;
use gamecraft_sim::{Input, Sim};
use gamecraft_world::{
    Ammo, Component, DROPS_ON, Drops, Ejects, EntityDraft, EntityId, FireMode, Launcher,
    LocalFrame, Model, ModelBounds, NodeBounds, NodePart, NodeParts, Part, PartRole, PartStates,
    Parts, SelectorPart, Socket, Sockets, World,
};
use serde_json::json;

const ASSET: &str = "models/rifle.glb";
/// Where the rifle's model stands its port and its well, in the model's axes: the model is a
/// rifle on a stand, its origin on the ground.
const PORT: [f64; 3] = [0.02, 1.155, -0.10];
const WELL: [f64; 3] = [0.0, 1.10, -0.08];

/// A rifle with every part: a cover, a bolt, a selector, a case it ejects and a magazine it
/// drops.
fn rifle(magazine: u32) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine,
        reload_s: 1.0,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        parts: Some(Box::new(Parts {
            cover: Some(Part {
                node: "port_cover".into(),
                states: [("open".to_string(), Some("cover_open".into()))].into(),
            }),
            bolt: Some(Part {
                node: "bolt_carrier".into(),
                states: [("back".to_string(), Some("bolt_back".into()))].into(),
            }),
            selector: Some(SelectorPart {
                node: "selector".into(),
                at_start: "semi".into(),
                states: [
                    ("semi".to_string(), None),
                    ("auto".to_string(), Some("selector_auto".into())),
                ]
                .into(),
            }),
        })),
        ejects: Some(Box::new(Ejects {
            node: "case".into(),
            socket: "eject_port".into(),
            speed_mps: 3.0,
            spread_deg: 0.0,
            spin_rps: 6.0,
            mass_kg: 0.01,
            life_s: 2.0,
        })),
        drops: Some(Box::new(Drops {
            node: "magazine".into(),
            on: DROPS_ON.into(),
            socket: "magazine_well".into(),
            mass_kg: 0.2,
            life_s: 3.0,
        })),
        ..plain()
    }
}

/// The same launcher without any part: what every launcher was before.
fn plain() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 3,
        reload_s: 1.0,
        muzzle_height_m: 1.5,
        max_flight_s: 60.0,
        ..Launcher::default()
    }
}

/// What the host measured of the rifle: its nodes (the case and the magazine with their
/// boxes, the port and the well as frames) and its sockets, in the model's axes (forward
/// -Z, +X right).
fn measured(world: &mut World) {
    let bounds = |min: [f64; 3], max: [f64; 3]| NodeBounds { min, max };
    let nodes: NodeParts = [
        (
            "case".to_string(),
            NodePart {
                position: PORT,
                rotation: [0.0, 0.0, 0.0, 1.0],
                bounds: Some(bounds([0.015, 1.135, -0.12], [0.025, 1.175, -0.08])),
            },
        ),
        (
            "magazine".to_string(),
            NodePart {
                position: WELL,
                rotation: [0.0, 0.0, 0.0, 1.0],
                bounds: Some(bounds([-0.015, 0.90, -0.11], [0.015, 1.10, -0.05])),
            },
        ),
    ]
    .into();
    let sockets: Sockets = [(
        ASSET.to_string(),
        [
            ("muzzle".to_string(), socket([0.0, 1.13, -0.75])),
            ("eject_port".to_string(), socket(PORT)),
            ("magazine_well".to_string(), socket(WELL)),
        ]
        .into(),
    )]
    .into();
    world.set_model_bounds(
        [(
            ASSET.to_string(),
            ModelBounds {
                min: [-0.05, 0.9, -0.8],
                max: [0.05, 1.2, 0.05],
            },
        )]
        .into(),
    );
    world.set_model_nodes([(ASSET.to_string(), nodes)].into());
    world.set_model_sockets(sockets);
}

/// A socket at `position`, unturned.
fn socket(position: [f64; 3]) -> Socket {
    Socket {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        joint: None,
        local: LocalFrame::IDENTITY,
        hides: Vec::new(),
        covers: Vec::new(),
    }
}

/// A model of the asset, as a document writes it at its defaults.
fn model() -> Model {
    // The model as the engine writes one: its collider spelled out (`box`). One written
    // without it says `auto` since 2026-12-07, which is other text and so another hash.
    serde_json::from_value(json!({"asset": ASSET, "collider": "box"})).unwrap()
}

/// A flat world with a character carrying the rifle and its model, and a simulation of it.
/// The character stands at the origin, facing north.
fn armed(launcher: Launcher) -> (Sim, EntityId) {
    let mut world = flat_world(0.0);
    let id = world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Launcher(launcher),
                Component::Model(model()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    measured(&mut world);
    let sim = Sim::new(world).unwrap();
    (sim, id)
}

/// An input holding `fire` at the look given.
fn firing(yaw_deg: f64, pitch_deg: f64) -> Input {
    Input {
        fire: true,
        yaw_deg,
        pitch_deg,
        ..Input::default()
    }
}

fn states(sim: &Sim, id: EntityId) -> PartStates {
    sim.part_states(id)
        .cloned()
        .expect("the launcher has parts")
}

fn hash(sim: &Sim) -> u64 {
    sim.state_hash()
}

/// One shot opens the cover, throws a case out of the port along its +X and spins it; the
/// shots that empty the magazine hold the bolt back and drop the magazine; the bolt stays
/// back until it is charged. The parts fall, land on the ground and go after their life.
#[test]
fn the_parts_move_with_the_shots_and_the_loose_ones_fall() {
    let (mut sim, id) = armed(rifle(2));
    assert_eq!(
        states(&sim, id),
        [
            (PartRole::Cover, "closed".to_string()),
            (PartRole::Bolt, "home".to_string()),
            (PartRole::Selector, "semi".to_string()),
        ]
        .into(),
        "where the document says they start"
    );
    assert!(sim.loose_parts().is_empty());
    // A first shot, facing north: the case leaves the port to the right (east), 3 m/s.
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    assert_eq!(sim.take_fired().len(), 1, "a shot");
    let now = states(&sim, id);
    assert_eq!(now.get(&PartRole::Cover).map(String::as_str), Some("open"));
    assert_eq!(now.get(&PartRole::Bolt).map(String::as_str), Some("home"));
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 1, "one case: {:?}", sim.problems());
    let case = &parts[0];
    assert_eq!(
        (&*case.asset, &*case.node, case.entity),
        (ASSET, "case", id)
    );
    // The model stands on the entity's frame, where a picture draws it: the case leaves the
    // port, out of its +X. The step it was thrown in flew it one tick already (5 cm at
    // 3 m/s, a little down), and its velocity took the tick's gravity.
    let dt = 1.0 / 60.0;
    let thrown_from = [PORT[0] + 3.0 * dt, PORT[1] - 0.5 * 9.81 * dt * dt, PORT[2]];
    assert!(
        (case.pose.position[0] - thrown_from[0]).abs() < 1e-6
            && (case.pose.position[1] - thrown_from[1]).abs() < 1e-3
            && (case.pose.position[2] - thrown_from[2]).abs() < 1e-9,
        "{:?} against {thrown_from:?}",
        case.pose
    );
    let v = case.velocity.linear;
    assert!(
        (v[0] - 3.0).abs() < 1e-6 && (v[1] + 9.81 * dt).abs() < 1e-3 && v[2].abs() < 1e-9,
        "{v:?}"
    );
    let spin = case
        .velocity
        .angular
        .iter()
        .map(|a| a * a)
        .sum::<f64>()
        .sqrt();
    assert!(
        (spin - 6.0 * std::f64::consts::TAU).abs() < 0.6,
        "{spin} against {}: {:?}",
        6.0 * std::f64::consts::TAU,
        case.velocity
    );
    assert!(!case.sleeping);
    let thrown_at = case.pose.position;
    // It falls: after a third of a second it is lower, and it spun.
    sim.set_input(id, Input::default()).unwrap();
    sim.step(20);
    let case = &sim.loose_parts()[0];
    assert!(case.pose.position[1] < thrown_at[1], "{:?}", case.pose);
    assert!(
        case.pose.rotation[3].abs() < 0.9999,
        "it tumbles: {:?}",
        case.pose.rotation
    );
    // Two more shots empty the magazine: the bolt is held back, the magazine drops, and
    // three parts are loose (two cases and the magazine).
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    sim.step(7);
    let fired = sim.take_fired();
    assert_eq!(fired.len(), 1);
    assert!(
        fired[0].fired.reloads(),
        "the magazine ran empty: {:?}",
        fired[0]
    );
    let now = states(&sim, id);
    assert_eq!(now.get(&PartRole::Bolt).map(String::as_str), Some("back"));
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 3, "{parts:?}");
    let magazine = parts
        .iter()
        .find(|p| p.node == "magazine")
        .expect("the magazine dropped");
    assert_eq!(
        magazine.born_tick, fired[0].tick,
        "thrown in the tick of the emptying shot"
    );
    // Down at half a metre a second, straight down, with the gravity of the ticks since.
    // It fell from the step of the tick it was thrown in, and one step a tick since.
    let falling_s = (sim.tick() + 1 - magazine.born_tick) as f64 * dt;
    assert!(
        (magazine.velocity.linear[1] + 0.5 + 9.81 * falling_s).abs() < 1e-3,
        "it falls out of the well: {:?} after {falling_s} s",
        magazine.velocity
    );
    assert!(
        magazine.velocity.linear[0].abs() < 1e-6 && magazine.velocity.linear[2].abs() < 1e-6,
        "{:?}",
        magazine.velocity
    );
    // The reload takes a second: from its end the magazine is full and the bolt is still
    // held back. Only a charge sends it home.
    sim.set_input(id, Input::default()).unwrap();
    sim.step(60);
    assert_eq!(sim.magazine(id).map(|m| m.left), Some(2), "full again");
    assert_eq!(
        states(&sim, id).get(&PartRole::Bolt).map(String::as_str),
        Some("back"),
        "held back after the reload"
    );
    sim.charge(id).unwrap();
    assert_eq!(
        states(&sim, id).get(&PartRole::Bolt).map(String::as_str),
        Some("home")
    );
    assert_eq!(
        states(&sim, id).get(&PartRole::Cover).map(String::as_str),
        Some("open")
    );
    // The cases lived two seconds and the magazine three: at two seconds the cases are gone.
    sim.step(60);
    assert_eq!(sim.take_fired().len(), 0);
    let nodes: Vec<&str> = sim.loose_parts().iter().map(|p| &*p.node).collect();
    assert_eq!(nodes, ["magazine"], "the cases lived their life");
    // The magazine landed on the ground and came to rest: its node's origin (the top of
    // its 20 cm box, 10 cm above the box's centre) lies wherever its tumble left it, no
    // higher than the box stands on its end and never under the ground, within a metre
    // and a half of the well it fell out of.
    let magazine = &sim.loose_parts()[0];
    assert!(
        magazine.pose.position[1] >= -1e-3 && magazine.pose.position[1] <= 0.21,
        "{:?}",
        magazine.pose
    );
    assert!(
        (magazine.pose.position[0] - WELL[0]).phypot(magazine.pose.position[2] - WELL[2]) <= 1.5,
        "{:?}",
        magazine.pose
    );
    assert!(magazine.sleeping, "at rest: {:?}", magazine.pose);
    // Its life over: nothing is loose, and the world of the parts is gone.
    sim.step(130);
    assert!(sim.loose_parts().is_empty());
    assert_eq!(
        states(&sim, id).get(&PartRole::Cover).map(String::as_str),
        Some("open")
    );
}

/// `Sim::set_part` sets a declared state, and names the nearest valid value for one that is
/// not; `Sim::charge` sends the bolt home; a launcher without the part is told so.
#[test]
fn a_part_is_set_by_name_and_the_bolt_is_charged() {
    let (mut sim, id) = armed(rifle(3));
    let before = hash(&sim);
    sim.set_part(id, PartRole::Selector, "auto").unwrap();
    assert_eq!(
        states(&sim, id)
            .get(&PartRole::Selector)
            .map(String::as_str),
        Some("auto")
    );
    assert_ne!(hash(&sim), before, "the selector is in the state hash");
    sim.set_part(id, PartRole::Cover, "closed").unwrap();
    assert_eq!(
        states(&sim, id).get(&PartRole::Cover).map(String::as_str),
        Some("closed")
    );
    // The rest pose's states are always the part's, with or without a clip.
    sim.set_part(id, PartRole::Bolt, "home").unwrap();
    let why = sim
        .set_part(id, PartRole::Bolt, "sideways")
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("launcher") && why.contains("`sideways`") && why.contains("back, home"),
        "{why}"
    );
    let why = sim
        .set_part(id, PartRole::Selector, "burst")
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("`selector`") && why.contains("auto, semi"),
        "{why}"
    );
    // The bolt is held back by an empty magazine; a charge sends it home before the reload
    // ends, and the end of the reload leaves it there.
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    sim.step(13);
    assert_eq!(
        states(&sim, id).get(&PartRole::Bolt).map(String::as_str),
        Some("back")
    );
    let held = hash(&sim);
    sim.charge(id).unwrap();
    assert_eq!(
        states(&sim, id).get(&PartRole::Bolt).map(String::as_str),
        Some("home")
    );
    assert_ne!(hash(&sim), held);
    sim.step(60);
    assert_eq!(
        states(&sim, id).get(&PartRole::Bolt).map(String::as_str),
        Some("home")
    );
    // A launcher without parts has none to set, and an entity without a launcher neither.
    let (mut plain, other) = armed(plain());
    let why = plain
        .set_part(other, PartRole::Cover, "open")
        .unwrap_err()
        .to_string();
    assert!(why.contains("no cover part"), "{why}");
    let why = plain.charge(other).unwrap_err().to_string();
    assert!(why.contains("no bolt part"), "{why}");
    let nobody = EntityId(99);
    let why = plain
        .set_part(nobody, PartRole::Cover, "open")
        .unwrap_err()
        .to_string();
    assert!(why.contains("no launcher"), "{why}");
    assert!(plain.held_parts().next().is_none());
    assert!(plain.loose_parts().is_empty());
    // What the document no longer declares is no longer kept: the parts are re-read at a
    // take-over, and the states start where the launcher says.
    let mut world = sim.world().clone();
    let entity = world.entity_mut(id).unwrap();
    let mut launcher = rifle(3);
    launcher.parts.as_mut().unwrap().selector = None;
    entity.set_component(Component::Launcher(launcher));
    sim.replace_world(world).unwrap();
    let now = states(&sim, id);
    assert!(!now.contains_key(&PartRole::Selector), "{now:?}");
    assert_eq!(now.get(&PartRole::Bolt).map(String::as_str), Some("home"));
}

/// The same shots give the same parts at the same places, bit for bit, and the state hash
/// follows them: two runs agree, and a run where a part is set apart from the other does not.
#[test]
fn the_same_shots_give_the_same_parts_and_the_same_hash() {
    let run = |set: bool| {
        let (mut sim, id) = armed(rifle(3));
        sim.set_input(id, firing(30.0, 10.0)).unwrap();
        for _ in 0..5 {
            sim.step(1);
        }
        if set {
            sim.set_part(id, PartRole::Selector, "auto").unwrap();
        }
        sim.step(40);
        let poses: Vec<([f64; 3], [f64; 4], bool)> = sim
            .loose_parts()
            .iter()
            .map(|p| (p.pose.position, p.pose.rotation, p.sleeping))
            .collect();
        (hash(&sim), poses, states(&sim, id))
    };
    let (a, pa, sa) = run(false);
    let (b, pb, sb) = run(false);
    assert_eq!(a, b);
    assert_eq!(pa, pb);
    assert_eq!(sa, sb);
    assert_eq!(pa.len(), 4, "three cases and the magazine");
    let (c, _, _) = run(true);
    assert_ne!(c, a, "the selector's state is hashed");
    // The parts are hashed: the same shots with another life for the parts give another
    // state, since the parts are the same but... they are the same, so it is the same
    // hash until one goes: the life of the parts is a number of the document, so the hash
    // follows it only through the parts it keeps.
    let (mut shorter, id) = armed(rifle(3));
    let mut world = shorter.world().clone();
    let shorter_launcher = Launcher {
        ejects: Some(Box::new(Ejects {
            life_s: 0.5,
            ..*rifle(3).ejects.unwrap()
        })),
        ..rifle(3)
    };
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Launcher(shorter_launcher));
    shorter.replace_world(world).unwrap();
    shorter.set_input(id, firing(30.0, 10.0)).unwrap();
    for _ in 0..5 {
        shorter.step(1);
    }
    shorter.step(40);
    let nodes: Vec<&str> = shorter.loose_parts().iter().map(|p| &*p.node).collect();
    assert!(nodes.iter().all(|n| *n == "magazine"), "{nodes:?}");
}

/// A launcher whose entity has no model throws nothing, and one whose model the host did
/// not measure the nodes of neither: there is nothing to draw then. The states of the held
/// parts move all the same.
#[test]
fn a_launcher_without_a_measured_model_throws_nothing() {
    let mut world = flat_world(0.0);
    let id = world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Launcher(rifle(3)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    sim.step(7);
    assert!(sim.loose_parts().is_empty(), "no model: no asset to draw");
    assert_eq!(
        states(&sim, id).get(&PartRole::Cover).map(String::as_str),
        Some("open")
    );
    // With a model but nothing measured: the same.
    let mut world = sim.into_world();
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Model(model()));
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    sim.step(7);
    assert!(
        sim.loose_parts().is_empty(),
        "nothing measured: nothing to throw"
    );
    // Measured, but the port is not among the sockets: nothing comes out of it, and the
    // magazine still drops when the third shot empties it.
    let mut world = sim.into_world();
    measured(&mut world);
    let mut sockets = world.all_model_sockets().clone();
    sockets.get_mut(ASSET).unwrap().remove("eject_port");
    world.set_model_sockets(sockets);
    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    sim.step(7);
    assert!(sim.loose_parts().is_empty(), "no port: no case");
    sim.step(7);
    assert!(
        sim.take_fired()[0].fired.reloads(),
        "three shots emptied it"
    );
    let nodes: Vec<&str> = sim.loose_parts().iter().map(|p| &*p.node).collect();
    assert_eq!(
        nodes,
        ["magazine"],
        "the magazine's socket is there, the port's is not"
    );
}

/// The part is of the weapon that has the socket, where a picture draws it: a character whose
/// rifle is an attachment in its hand throws the case out of that rifle's port, turned as the
/// hand turns it, not out of a weapon standing on the bore.
#[test]
fn a_part_leaves_the_rifle_where_the_hand_holds_it() {
    let mut world = flat_world(0.0);
    let body = "models/body.glb";
    let id = world
        .add_entity(EntityDraft {
            name: "hero".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Launcher(rifle(4)),
                Component::Model(
                    serde_json::from_value(json!({
                        "asset": body,
                        "attachments": [{"socket": "hand_r", "asset": ASSET}],
                    }))
                    .unwrap(),
                ),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    measured(&mut world);
    // The hand, 1.2 m up and 20 cm ahead, turned a quarter to the west (counter-clockwise
    // from above): the rifle's +X, the way it ejects, then points north.
    let (sin, cos) = (2.0_f64.sqrt() / 2.0, 2.0_f64.sqrt() / 2.0);
    let mut hand = socket([0.3, 1.2, -0.2]);
    hand.rotation = [0.0, sin, 0.0, cos];
    let mut sockets = world.all_model_sockets().clone();
    sockets.insert(body.to_string(), [("hand_r".to_string(), hand)].into());
    world.set_model_sockets(sockets);

    let mut sim = Sim::new(world).unwrap();
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 1, "{:?}", sim.problems());
    let case = &parts[0];
    assert_eq!((&*case.asset, &*case.node), (ASSET, "case"));
    let dt = 1.0 / 60.0;
    // The port: 2 cm to the rifle's right and 10 cm behind it in the hand, which the hand's
    // turn puts 10 cm west and 2 cm north of the hand, 15.5 cm above it; one tick out of
    // it at 3 m/s, north, a little down.
    let expected = [
        0.3 + PORT[2],
        1.2 + PORT[1] - 0.5 * 9.81 * dt * dt,
        -0.2 - PORT[0] - 3.0 * dt,
    ];
    let at = case.pose.position;
    assert!(
        (at[0] - expected[0]).abs() < 1e-6
            && (at[1] - expected[1]).abs() < 1e-3
            && (at[2] - expected[2]).abs() < 1e-6,
        "{at:?} against {expected:?}"
    );
    let v = case.velocity.linear;
    assert!(
        v[0].abs() < 1e-6 && (v[1] + 9.81 * dt).abs() < 1e-3 && (v[2] + 3.0).abs() < 1e-6,
        "{v:?}"
    );
}

/// A part starts with the speed of the weapon that throws it: a shooter walking north at
/// walking speed throws a case north with it.
#[test]
fn a_part_starts_with_the_weapon_s_speed() {
    let (mut sim, id) = armed(rifle(4));
    let walk = sim
        .world()
        .entity(id)
        .and_then(|e| e.character())
        .map_or(1.6, |c| c.walk_speed_mps);
    sim.set_input(
        id,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(60);
    let walking = sim.body(id).map(|b| b.velocity).unwrap_or([0.0; 3]);
    assert!((-walking[2] - walk).abs() < 1e-6, "{walking:?} at {walk}");
    sim.set_input(
        id,
        Input {
            forward: 1.0,
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    sim.step(1);
    assert_eq!(sim.loose_parts().len(), 1);
    let case = &sim.loose_parts()[0];
    assert!(
        (case.velocity.linear[2] - walking[2]).abs() < 1e-6,
        "{:?} against {walking:?}",
        case.velocity
    );
    assert!(
        (case.velocity.linear[0] - 3.0).abs() < 1e-6,
        "{:?}",
        case.velocity
    );
}

/// The example weapon's selector, as the parts tests of the renderer declare it: the lever
/// with a state per fire mode, `safe` at rest (no clip), `semi` and `auto` where their clips
/// end.
fn with_the_selector(launcher: &mut Launcher, modes: Vec<FireMode>, states: &[&str]) {
    launcher.fire_modes = Some(modes);
    let parts = launcher.parts.as_mut().expect("the rifle declares parts");
    parts.selector = Some(SelectorPart {
        node: "selector".into(),
        at_start: "safe".into(),
        states: states
            .iter()
            .map(|mode| {
                (
                    mode.to_string(),
                    (*mode != "safe").then(|| format!("selector_{mode}")),
                )
            })
            .collect(),
    });
}

/// An input that presses `fire_mode`.
fn pressing() -> Input {
    Input {
        fire_mode: true,
        ..Input::default()
    }
}

/// The state hash of a world without parts whose only launcher has three fire modes and is
/// told `fire_mode` three times (safe to semi, to auto, to safe), three ticks per press: what
/// the merged tree hashed before the selector followed anything (the red run of
/// `integration/s45` at `5c6fe48`), so the lever changed nothing for a launcher without parts.
const HASH_WITHOUT_PARTS: u64 = 7_213_647_085_206_671_610;

/// The selector follows the fire mode (`feat/parts` met `feat/actions`): each press of
/// `fire_mode` puts the lever at the state of the mode the launcher stepped to, where the
/// launcher declares the lever with a state of that name; and a launcher without parts hashes
/// as it did before the lever followed anything.
#[test]
fn the_selector_follows_the_fire_mode_and_a_world_without_parts_hashes_as_before() {
    let modes = vec![FireMode::Safe, FireMode::Semi, FireMode::Auto];
    let mut levered = rifle(3);
    with_the_selector(&mut levered, modes.clone(), &["safe", "semi", "auto"]);
    let (mut sim, id) = armed(levered);
    assert_eq!(
        states(&sim, id)[&PartRole::Selector],
        "safe",
        "where it starts"
    );
    for mode in [FireMode::Semi, FireMode::Auto, FireMode::Safe] {
        sim.set_input(id, pressing()).unwrap();
        sim.step(1);
        assert_eq!(sim.fire_mode(id), Some(mode));
        assert_eq!(
            states(&sim, id)[&PartRole::Selector],
            mode.name(),
            "the lever follows the mode"
        );
        // The press is spent: holding it on changes nothing more.
        sim.step(2);
        assert_eq!(states(&sim, id)[&PartRole::Selector], mode.name());
    }
    // A mode the lever has no state for (burst, here) leaves it where it is; and the lever
    // starts on the first mode where it has a state for it, not on `at_start` (here `safe`,
    // a mode the list does not have).
    let mut two_modes = rifle(3);
    with_the_selector(
        &mut two_modes,
        vec![FireMode::Semi, FireMode::Burst],
        &["safe", "semi"],
    );
    let (mut sim, other) = armed(two_modes);
    assert_eq!(sim.fire_mode(other), Some(FireMode::Semi));
    assert_eq!(
        states(&sim, other)[&PartRole::Selector],
        "semi",
        "where it starts"
    );
    sim.set_input(other, pressing()).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(other), Some(FireMode::Burst));
    assert_eq!(
        states(&sim, other)[&PartRole::Selector],
        "semi",
        "no state for burst: the lever stays"
    );
    // A launcher without parts keeps none of this: no held state, and the hash of the same
    // presses is what it was before the selector followed the fire mode.
    let mut plain = plain();
    plain.fire_modes = Some(modes);
    let (mut sim, id) = armed(plain);
    for mode in [FireMode::Semi, FireMode::Auto, FireMode::Safe] {
        sim.set_input(id, pressing()).unwrap();
        sim.step(3);
        assert_eq!(sim.fire_mode(id), Some(mode));
    }
    assert!(sim.held_parts().next().is_none());
    assert_eq!(hash(&sim), HASH_WITHOUT_PARTS, "unchanged without parts");
}

/// The picture is told of the change: `take_fired` hands out one `selector` shot with the mode
/// it moved to, at the muzzle, and only when the lever moved (not when it was there already,
/// nor for a mode it has no state for); the change is in the state hash as held state, and
/// two runs of the same presses hash the same.
#[test]
fn the_selector_change_is_told_to_the_picture_with_its_mode() {
    let mut levered = rifle(3);
    with_the_selector(
        &mut levered,
        vec![FireMode::Safe, FireMode::Semi, FireMode::Auto],
        &["safe", "semi", "auto"],
    );
    let (mut sim, id) = armed(levered);
    let before = hash(&sim);
    sim.set_input(id, pressing()).unwrap();
    sim.step(1);
    let told = sim.take_fired();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].fired.selects() && !told[0].fired.fires(),
        "{:?}",
        told[0].fired
    );
    assert_eq!(told[0].selector, Some(FireMode::Semi));
    assert_eq!((told[0].entity, told[0].tick), (id, 1));
    assert!(
        told[0].point.iter().all(|v| v.is_finite()) && told[0].point[1] > 1.4,
        "told where the muzzle is: {:?}",
        told[0].point
    );
    assert!(sim.take_fired().is_empty(), "told once");
    let after = hash(&sim);
    assert_ne!(after, before, "the lever is held state, in the hash");
    sim.set_input(id, pressing()).unwrap();
    sim.step(1);
    let told = sim.take_fired();
    assert_eq!(
        (told.len(), told[0].selector),
        (1, Some(FireMode::Auto)),
        "{told:?}"
    );
    // Already there: `launcher.part` put the lever on `safe`, and the next press steps the
    // mode to it: the state stands and nothing is told.
    sim.set_part(id, PartRole::Selector, "safe").unwrap();
    assert!(
        sim.take_fired().is_empty(),
        "`launcher.part` tells the picture nothing"
    );
    sim.set_input(id, pressing()).unwrap();
    sim.step(1);
    assert_eq!(sim.fire_mode(id), Some(FireMode::Safe));
    assert!(sim.take_fired().is_empty(), "the lever did not move");
    assert_eq!(states(&sim, id)[&PartRole::Selector], "safe");
    // A second run of the same presses is told the same, at the same place.
    let mut same = rifle(3);
    with_the_selector(
        &mut same,
        vec![FireMode::Safe, FireMode::Semi, FireMode::Auto],
        &["safe", "semi", "auto"],
    );
    let (mut again, other) = armed(same);
    again.set_input(other, pressing()).unwrap();
    again.step(1);
    let first = again.take_fired()[0].clone();
    assert_eq!(
        (first.fired, first.selector),
        (told[0].fired, Some(FireMode::Semi))
    );
    assert_eq!(first.point, [0.0, 1.65, 0.0], "at the muzzle, the same");
}

/// The asset of a round's own case, with one node.
const CASES: &str = "models/cases/round.glb";

/// A catalog of a ball round whose case is the launcher's own node, a blank whose case is an
/// asset of its own, an inert round with that asset too, and a round whose case asset the
/// host did not measure.
fn catalog() -> Vec<Ammo> {
    [
        r#"{"id":"ball","name":"a ball round","calibre":"standard","muzzle_velocity_mps":800,"mass_kg":0.01,"ballistic_coefficient":200}"#,
        r#"{"id":"blank","name":"a blank","calibre":"standard","fires":"blank","case":{"asset":"models/cases/round.glb","node":"spent"}}"#,
        r#"{"id":"dummy","name":"an inert round","calibre":"standard","fires":"none","case":{"asset":"models/cases/round.glb"}}"#,
        r#"{"id":"unmeasured","name":"a round of an unknown asset","calibre":"standard","muzzle_velocity_mps":800,"mass_kg":0.01,"ballistic_coefficient":200,"case":{"asset":"models/cases/other.glb","node":"spent"}}"#,
    ]
    .iter()
    .map(|text| serde_json::from_str(text).unwrap())
    .collect()
}

/// What the host measured of the case asset: its node `spent`, a small box at the origin.
fn measured_cases(world: &mut World) {
    let mut nodes = world.all_model_nodes().clone();
    nodes.insert(
        CASES.to_string(),
        [(
            "spent".to_string(),
            NodePart {
                position: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                bounds: Some(NodeBounds {
                    min: [-0.005, -0.02, -0.005],
                    max: [0.005, 0.02, 0.005],
                }),
            },
        )]
        .into(),
    );
    world.set_model_nodes(nodes);
}

/// The spent case is the fired round's when the round has one, else the launcher's own node:
/// a blank throws its case as a shot does, an inert round is cycled out whole (the case
/// asset stands for the round), and a case asset the host did not measure falls back to the
/// launcher's own. Whatever asset draws it, it stands for the launcher's `ejects.node`, which
/// draws nothing while it is loose.
#[test]
fn the_case_is_the_rounds() {
    // The rifle with a catalog handed over: a dummy whose case names its node, so the whole
    // round is thrown when it is cycled out.
    let armed_with = |ammo: &str, catalog: Vec<Ammo>| {
        let mut world = flat_world(0.0);
        let launcher = Launcher {
            ammo: Some(ammo.into()),
            ..rifle(3)
        };
        let id = world
            .add_entity(EntityDraft {
                name: "hero".into(),
                position: [0.0, 0.0, 0.0],
                components: vec![
                    Component::Character(Default::default()),
                    Component::Launcher(launcher),
                    Component::Model(model()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        measured(&mut world);
        measured_cases(&mut world);
        world.set_ammo_catalog(catalog);
        (Sim::new(world).unwrap(), id)
    };
    let shoot = |sim: &mut Sim, id: EntityId| {
        sim.set_input(id, firing(0.0, 0.0)).unwrap();
        sim.step(1);
        sim.set_input(id, Input::default()).unwrap();
        let told = sim.take_fired();
        assert_eq!(told.len(), 1, "one shot told: {told:?}");
        told[0].clone()
    };
    let dt = 1.0 / 60.0;
    let from_the_port = |case: &gamecraft_sim::Loose| {
        assert!(
            (case.pose.position[0] - (PORT[0] + 3.0 * dt)).abs() < 1e-6
                && (case.pose.position[1] - (PORT[1] - 0.5 * 9.81 * dt * dt)).abs() < 1e-3
                && case.pose.position[2] == PORT[2],
            "thrown from the port: {:?}",
            case.pose
        );
    };
    // A ball round without a case of its own: the launcher's own case, as before.
    let (mut sim, id) = armed_with("ball", catalog());
    assert!(shoot(&mut sim, id).fired.fires());
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 1);
    assert_eq!((&*parts[0].asset, &*parts[0].node), (ASSET, "case"));
    assert_eq!(parts[0].stands_for.as_deref(), Some("case"));
    assert_eq!(
        sim.out_nodes()[&id],
        ["case"],
        "the model's own case is out"
    );
    // A blank: its case is its own asset's node, thrown from the port as the launcher says.
    let (mut sim, id) = armed_with("blank", catalog());
    let told = shoot(&mut sim, id);
    assert!(told.fired.fires() && !told.fired.is_dry(), "{told:?}");
    assert_eq!(told.round.as_deref(), Some("blank"));
    assert!(sim.projectiles().is_empty(), "a blank flies nothing");
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 1, "but throws its case: {:?}", sim.problems());
    assert_eq!((&*parts[0].asset, &*parts[0].node), (CASES, "spent"));
    assert_eq!(parts[0].stands_for.as_deref(), Some("case"));
    from_the_port(&parts[0]);
    assert_eq!(
        sim.out_nodes()[&id],
        ["case"],
        "the model's case is out all the same"
    );
    // An inert round whose case asset has no node of the launcher's `ejects.node`: the round
    // is cycled out (a dry pull) and thrown as the launcher's own case stands for it, as a
    // round without a case is.
    let (mut sim, id) = armed_with("dummy", catalog());
    let told = shoot(&mut sim, id);
    assert!(told.fired.is_dry() && !told.fired.fires(), "{told:?}");
    assert_eq!(told.round.as_deref(), Some("dummy"));
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 1, "{:?}", sim.problems());
    assert_eq!((&*parts[0].asset, &*parts[0].node), (ASSET, "case"));
    // One that names the node: the whole round is thrown, out of the port like a case.
    let mut named = catalog();
    named
        .iter_mut()
        .find(|a| a.id == "dummy")
        .unwrap()
        .case
        .as_mut()
        .unwrap()
        .node = Some("spent".into());
    let (mut sim, _id) = armed_with("dummy", named);
    let told = shoot(&mut sim, _id);
    assert!(told.fired.is_dry(), "{told:?}");
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 1, "{:?}", sim.problems());
    assert_eq!((&*parts[0].asset, &*parts[0].node), (CASES, "spent"));
    from_the_port(&parts[0]);
    // A case asset the host did not measure: the launcher's own case is thrown instead.
    let (mut sim, _id) = armed_with("unmeasured", catalog());
    shoot(&mut sim, _id);
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 1);
    assert_eq!((&*parts[0].asset, &*parts[0].node), (ASSET, "case"));
}

/// The state hash of a run with loose parts, pinned at three moments: the tick after the
/// first case was thrown, the tick the magazine dropped with the shot that emptied it, and
/// a second and a half later with the parts at rest. The first person hands the picture of
/// the viewer's own parts over from the drawn weapon's port (`gamecraft-render`,
/// `docs/design/clips.md`, *Loose parts*): that is drawn only, and none of these may move
/// for it. What the run hashed on `integration/s50` (`ff08a56`): the first before that work
/// touched anything, the other two after `Loose` learnt where a part came out of (a field
/// the hash never reads), with the first the same.
const HASH_AFTER_THE_FIRST_CASE: u64 = 9_662_523_392_240_157_606;
const HASH_WHEN_THE_MAGAZINE_DROPPED: u64 = 13_922_224_407_169_623_020;
const HASH_AT_REST: u64 = 3_358_828_712_167_665_031;

#[test]
fn the_hashes_of_a_run_with_loose_parts_are_pinned() {
    let (mut sim, id) = armed(rifle(2));
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    assert_eq!(sim.loose_parts().len(), 1, "a case in flight");
    let first = hash(&sim);
    sim.set_input(id, Input::default()).unwrap();
    sim.step(19);
    sim.set_input(id, firing(0.0, 0.0)).unwrap();
    sim.step(1);
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 3, "two cases and the magazine: {parts:?}");
    assert_eq!(parts[2].node, "magazine");
    let dropped = hash(&sim);
    sim.set_input(id, Input::default()).unwrap();
    sim.step(79);
    let parts = sim.loose_parts();
    assert_eq!(parts.len(), 3, "the cases live two seconds");
    assert!(
        parts.iter().all(|p| p.sleeping),
        "at rest: {:?}",
        parts.iter().map(|p| p.sleeping).collect::<Vec<_>>()
    );
    let rest = hash(&sim);
    println!("after the first case: {first}");
    println!("when the magazine dropped: {dropped}");
    println!("at rest: {rest}");
    assert_eq!(
        first, HASH_AFTER_THE_FIRST_CASE,
        "the tick after the first case was thrown"
    );
    assert_eq!(
        dropped, HASH_WHEN_THE_MAGAZINE_DROPPED,
        "the tick the magazine dropped"
    );
    assert_eq!(
        rest, HASH_AT_REST,
        "a second and a half after the first shot"
    );
}

/// How far the body that fires has bent, and where its case leaves from
/// (`decisions.md`, 2026-12-08, *A carried weapon's frame follows the stance*): the weapon
/// keeps the place it has relative to a standing body's eyes, as the body crouches, stands on
/// a lower notch or leans, and a body that lies brings the port level with the bore its shot
/// leaves from, by the share it lies. The numbers are the simulation's own (`sim.eye`, the
/// stance ladder) and the document's (`sight_height_m`): none is written here twice.
mod carried {
    use super::*;
    use gamecraft_sim::stance::{LEAN_SHIFT_M, NOTCHES};
    use gamecraft_sim::{DT, stance::Stance};

    /// The standing eye height of the tests' character.
    const EYE_M: f64 = 1.65;

    fn near(a: [f64; 3], b: [f64; 3], tol: f64) -> bool {
        (a[0] - b[0]).abs() <= tol && (a[1] - b[1]).abs() <= tol && (a[2] - b[2]).abs() <= tol
    }

    fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
        ((a[0] - b[0]) * (a[0] - b[0])
            + (a[1] - b[1]) * (a[1] - b[1])
            + (a[2] - b[2]) * (a[2] - b[2]))
            .sqrt()
    }

    /// One shot of a body in the posture `input` asks for, once the body has it: the case it
    /// threw and where the simulation had the port at the shot.
    fn shot_in(
        launcher: Launcher,
        input: &Input,
        ticks: u32,
    ) -> (Sim, EntityId, gamecraft_sim::Loose) {
        let (mut sim, id) = armed(launcher);
        sim.set_input(id, input.clone()).unwrap();
        sim.step(ticks);
        sim.set_input(
            id,
            Input {
                fire: true,
                ..input.clone()
            },
        )
        .unwrap();
        sim.step(1);
        let parts = sim.loose_parts();
        assert_eq!(parts.len(), 1, "a case: {:?}", sim.problems());
        let case = parts[0].clone();
        (sim, id, case)
    }

    /// A body lying throws its case from where it carries the weapon: the port level with
    /// the bore its shot leaves from (its eyes: the rifle declares no sight), as far ahead
    /// of its feet as its eyes are and beside them as it stood. Until the frame followed the
    /// stance the case left from where a body standing tall carried the port, 1.3 m above.
    #[test]
    fn a_lying_body_throws_its_case_from_level_with_its_bore_where_its_eyes_are() {
        let (sim, id, case) = shot_in(
            rifle(4),
            &Input {
                stance: Stance::Prone,
                ..Input::default()
            },
            80,
        );
        let upright = sim.posture(id).unwrap().upright;
        assert!((upright - NOTCHES[1]).abs() < 1e-12, "prone, up: {upright}");
        let eye = sim.eye(id).unwrap();
        assert!((eye[1] - NOTCHES[1] * EYE_M).abs() < 1e-9, "{eye:?}");
        // The port: 2 cm right of the eyes and 10 cm ahead of them, as it was of the
        // standing eyes, and level with them: no sight is declared, so the bore is there.
        let outlet = case.outlet.pose.position;
        let want = [eye[0] + PORT[0], eye[1], eye[2] + PORT[2]];
        assert!(
            near(outlet, want, 1e-9),
            "{outlet:?} against {want:?}; it stood at {PORT:?}"
        );
        assert!(
            outlet[1] < 0.5,
            "a lying body's port is near the ground: {outlet:?}"
        );
        // One tick out of the port to the right (east: the body faces north), a little down:
        // the step it was thrown in flew it already, as a standing body's case does.
        let thrown_from = [
            outlet[0] + 3.0 * DT,
            outlet[1] - 0.5 * 9.81 * DT * DT,
            outlet[2],
        ];
        let at = case.pose.position;
        assert!(
            (at[0] - thrown_from[0]).abs() < 1e-6
                && (at[1] - thrown_from[1]).abs() < 1e-3
                && (at[2] - thrown_from[2]).abs() < 1e-9,
            "{at:?} against {thrown_from:?}"
        );
    }

    /// With a sight the bore is `sight_height_m` under the eyes, and so is a lying body's
    /// port: the launcher's own number, read as the shot's origin reads it.
    #[test]
    fn a_lying_body_s_port_is_sight_height_under_its_eyes() {
        let mut launcher = rifle(4);
        launcher.sight_height_m = Some(0.1);
        let (sim, id, case) = shot_in(
            launcher,
            &Input {
                stance: Stance::Prone,
                ..Input::default()
            },
            80,
        );
        let outlet = case.outlet.pose.position;
        let eye = sim.eye(id).unwrap();
        assert!(
            (outlet[1] - (eye[1] - 0.1)).abs() < 1e-9,
            "{outlet:?} against the bore {:?}",
            eye[1] - 0.1
        );
    }

    /// A crouched body carries the port where a standing one does, under its eyes: the
    /// middle crouch has its eyes 0.74 m lower, and the port with them.
    #[test]
    fn a_crouched_body_throws_its_case_from_under_its_eyes_as_it_stands() {
        let (sim, id, case) = shot_in(
            rifle(4),
            &Input {
                stance: Stance::Crouch,
                stance_height: 0.5,
                ..Input::default()
            },
            40,
        );
        let upright = sim.posture(id).unwrap().upright;
        assert!(
            (upright - NOTCHES[3]).abs() < 1e-12,
            "the middle crouch: {upright}"
        );
        let eye = sim.eye(id).unwrap();
        let outlet = case.outlet.pose.position;
        let want = [eye[0] + PORT[0], eye[1] + PORT[1] - EYE_M, eye[2] + PORT[2]];
        assert!(
            near(outlet, want, 1e-9),
            "{outlet:?} against {want:?}; it stood at {PORT:?}"
        );
        assert!(
            (outlet[1] - (PORT[1] - 0.7425)).abs() < 1e-6,
            "0.7425 m under where the standing body had it: {outlet:?}"
        );
    }

    /// A body standing on a lower notch is lower, and so is its port: the stand's lowest
    /// notch keeps 0.8 of the standing height.
    #[test]
    fn a_body_on_a_lower_standing_notch_carries_its_port_as_low_as_its_eyes() {
        let (sim, id, case) = shot_in(
            rifle(4),
            &Input {
                stance: Stance::Stand,
                stance_height: 0.0,
                ..Input::default()
            },
            20,
        );
        let upright = sim.posture(id).unwrap().upright;
        assert!(
            (upright - NOTCHES[5]).abs() < 1e-12,
            "stand, low: {upright}"
        );
        let eye = sim.eye(id).unwrap();
        let outlet = case.outlet.pose.position;
        let want = [eye[0] + PORT[0], eye[1] + PORT[1] - EYE_M, eye[2] + PORT[2]];
        assert!(near(outlet, want, 1e-9), "{outlet:?} against {want:?}");
        assert_eq!(outlet[2], PORT[2], "as far ahead as it stood");
    }

    /// A lean carries the weapon sideways with the eyes and the shoulders; a head that turns
    /// moves neither, and leaves the frame of a body standing tall as it was, bit for bit.
    #[test]
    fn a_lean_carries_the_port_sideways_and_a_turned_head_moves_nothing() {
        let (.., case) = shot_in(
            rifle(4),
            &Input {
                head_yaw_deg: 30.0,
                ..Input::default()
            },
            1,
        );
        assert_eq!(
            case.outlet.pose.position, PORT,
            "the head turned: the standing frame, untouched"
        );
        let (sim, id, case) = shot_in(
            rifle(4),
            &Input {
                lean: 1.0,
                ..Input::default()
            },
            10,
        );
        assert!((sim.posture(id).unwrap().lean - 1.0).abs() < 1e-12);
        let eye = sim.eye(id).unwrap();
        assert!(
            (eye[0] - LEAN_SHIFT_M).abs() < 1e-9,
            "the eye leans: {eye:?}"
        );
        let outlet = case.outlet.pose.position;
        let want = [PORT[0] + LEAN_SHIFT_M, PORT[1], PORT[2]];
        assert!(near(outlet, want, 1e-9), "{outlet:?} against {want:?}");
    }

    /// The frame moves with the body as it goes down, never in a jump: a shot every few
    /// ticks from standing tall to prone, each case leaves less than half a metre from where
    /// the one before did, the first from the standing port and the last from a lying body's.
    #[test]
    fn the_carried_frame_follows_the_body_down_without_a_jump() {
        let (mut sim, id) = armed(rifle(20));
        sim.set_input(
            id,
            Input {
                fire: true,
                stance: Stance::Prone,
                ..Input::default()
            },
        )
        .unwrap();
        for _ in 0..80 {
            sim.step(1);
        }
        let parts = sim.loose_parts();
        assert!(
            parts.len() >= 10,
            "{} shots on the way down: {:?}",
            parts.len(),
            sim.problems()
        );
        let outlets: Vec<[f64; 3]> = parts.iter().map(|p| p.outlet.pose.position).collect();
        assert!(
            apart(outlets[0], PORT) < 0.4,
            "the first from the standing port: {:?}",
            outlets[0]
        );
        for pair in outlets.windows(2) {
            let step = apart(pair[0], pair[1]);
            assert!(
                step < 0.5,
                "never a jump: {step} m from {:?} to {:?}",
                pair[0],
                pair[1]
            );
        }
        let eye = sim.eye(id).unwrap();
        let last = outlets[outlets.len() - 1];
        let want = [eye[0] + PORT[0], eye[1], eye[2] + PORT[2]];
        assert!(
            near(last, want, 1e-9),
            "the last from a lying body's port: {last:?} against {want:?}"
        );
    }
}
