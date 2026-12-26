//! The tools and the actuators of a machine as commands hear them (`docs/design/sound.md`,
//! *Tools and actuators*): `tool.add`, `tool.set`, `joint.add` and `joint.set` take a
//! `sound` block and refuse what is wrong in it, naming the field all the way down; a joint
//! without an actuator cannot sound, and the sound goes with the actuator; `audio.tool.state`
//! says which loop of a digging bucket sounds for a listener (the one for the soil its edge
//! meets, by the volume it cuts a second) and when it dumps; `audio.actuator.state` says
//! which loops of a drive sound (its flow by its speed, its strain by its load) and when it
//! comes to a limit; and none of it moves any state hash.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse};
use gamecraft_engine::Session;
use gamecraft_math::Portable;
use gamecraft_world::joint::{Revolute, RotaryActuator};
use gamecraft_world::sculpt::TerrainLayer;
use gamecraft_world::{
    Body, Collision, Component, DEFAULT_LAYER, EntityDraft, EntityId, Joint, JointKind, Layers,
    Shape, ShapeKind, SoilEntry, Terrain, TerrainSource, Tool, World,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The example world's crate.
const CRATE: &str = "Crate";

/// The collision layer of the parts of a machine: they meet `default` (the ground) and not
/// each other.
const MACHINE_LAYER: &str = "machine";

/// The loose sand of the dig, megapascals: an excavator's bucket goes through it within its
/// actuators' limits.
const LOOSE_SAND_MPA: f64 = 0.3;

/// What the bucket holds, cubic metres.
const CAPACITY_M3: f64 = 0.6;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn ticks(s: &mut Session, count: u32) {
    run(s, "sim.step", json!({"ticks": count}));
}

/// The example world with a body on its crate, where it stands.
fn world_with_body() -> World {
    let mut world = example().document().clone();
    world
        .entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Body(Body::of_mass(50.0)));
    world.validate().unwrap();
    world
}

/// A bucket's edge along the front of the crate's bottom.
fn edge() -> Value {
    json!([[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5]])
}

/// The crate's components of `kind` as `entity.get` shows them.
fn components(s: &mut Session, kind: &str) -> Vec<Value> {
    s.run("entity.get", &json!({"id": CRATE})).unwrap()["components"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == kind)
        .cloned()
        .collect()
}

/// A number of an answer, with the answer in the message when it is not one.
fn number(of: &Value, field: &str) -> f64 {
    of.get(field)
        .and_then(Value::as_f64)
        .unwrap_or_else(|| panic!("no number `{field}` in {of}"))
}

// A part of a machine: a box body of `size` and `mass_kg`, its base at `at`, with a joint.
fn machine_part(
    world: &mut World,
    name: &str,
    size: [f64; 3],
    at: [f64; 3],
    mass_kg: f64,
    joint: Option<Joint>,
) -> EntityId {
    let mut components = vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(mass_kg)),
        Component::Collision(Collision {
            layer: Some(MACHINE_LAYER.to_owned()),
            collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
        }),
    ];
    components.extend(joint.map(Component::Joint));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("{name} is not a valid entity: {e}"))
}

/// A hinge about `axis` of the part to `other`: `anchor` in the part's own frame meets
/// `other_anchor` in `other`'s; an actuator of `speed_dps` and `max_torque_nm` within
/// `limits_deg`.
fn hydraulic_hinge(
    other: EntityId,
    axis: [f64; 3],
    anchor: [f64; 3],
    other_anchor: [f64; 3],
    limits_deg: [f64; 2],
    speed_dps: f64,
    max_torque_nm: f64,
) -> Joint {
    Joint {
        anchor,
        other_anchor: Some(other_anchor),
        ..Joint::to_entity(
            JointKind::Revolute(Revolute {
                axis,
                limits_deg: Some(limits_deg),
                motor: None,
                actuator: Some(RotaryActuator {
                    speed_dps,
                    max_torque_nm,
                    accel_dps2: None,
                }),
            }),
            other,
        )
    }
}

/// A flat world of loose sand at cells of 25 cm with an excavator: an undercarriage, an
/// upper on a slewing ring, a boom, a stick and a bucket of 1 m whose cutting edge runs
/// along its front bottom, every pin meeting. `[slew, upper, boom, stick, bucket]`.
fn digger_world() -> (World, [EntityId; 5]) {
    let mut world = World::new("tool-sound", 7);
    world.physics = Some(Layers {
        layers: vec![MACHINE_LAYER.to_owned()],
        ..Layers::default()
    });
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: 0.25,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.76, 0.68, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    world.soils.insert(
        "sand".into(),
        SoilEntry {
            density_kg_m3: Some(1600.0),
            repose_deg: Some(32.0),
            cut_resistance_mpa: Some(LOOSE_SAND_MPA),
            layer: Some("sand".into()),
            soft: Default::default(),
            packed_volume_share: None,
            falls: None,
            dust: None,
        },
    );
    let slew = machine_part(
        &mut world,
        "Undercarriage",
        [2.6, 0.8, 2.0],
        [0.0, 0.0, 0.0],
        4000.0,
        None,
    );
    let upper = machine_part(
        &mut world,
        "Upper",
        [1.8, 1.0, 1.6],
        [0.0, 0.8, 0.0],
        1200.0,
        Some(hydraulic_hinge(
            slew,
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, 0.8, 0.0],
            [-180.0, 180.0],
            15.0,
            20_000.0,
        )),
    );
    let boom = machine_part(
        &mut world,
        "Boom",
        [3.0, 0.3, 0.3],
        [1.9, 1.8, 0.0],
        300.0,
        Some(hydraulic_hinge(
            upper,
            [0.0, 0.0, 1.0],
            [-1.5, 0.15, 0.0],
            [0.4, 1.15, 0.0],
            [-80.0, 60.0],
            30.0,
            300_000.0,
        )),
    );
    let stick = machine_part(
        &mut world,
        "Stick",
        [1.5, 0.3, 0.3],
        [4.1, 1.8, 0.0],
        150.0,
        Some(hydraulic_hinge(
            boom,
            [0.0, 0.0, 1.0],
            [-0.75, 0.15, 0.0],
            [1.45, 0.15, 0.0],
            [-150.0, 120.0],
            30.0,
            150_000.0,
        )),
    );
    let mut tool = Tool::bucket([[0.5, 0.0, -0.5], [0.5, 0.0, 0.5]]);
    tool.capacity_m3 = Some(CAPACITY_M3);
    let bucket = world
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: [5.3, 0.95, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(150.0)),
                Component::Collision(Collision {
                    layer: Some(MACHINE_LAYER.to_owned()),
                    collides_with: Some(vec![DEFAULT_LAYER.to_owned()]),
                }),
                Component::Joint(hydraulic_hinge(
                    stick,
                    [0.0, 0.0, 1.0],
                    [-0.5, 1.0, 0.0],
                    [0.7, 0.15, 0.0],
                    [-150.0, 90.0],
                    30.0,
                    120_000.0,
                )),
                Component::Tool(tool),
            ],
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("the bucket is not a valid entity: {e}"));
    world.validate().unwrap();
    (world, [slew, upper, boom, stick, bucket])
}

/// The sound of the digging bucket: a cut loop for sand and one for every other soil, and
/// the three one-shots.
fn bucket_sound() -> Value {
    json!({
        "cut": [
            {"file": "assets/s/dig/cut_sand.wav", "soil": "sand"},
            {"file": "assets/s/dig/cut.wav"}
        ],
        "dump": {"file": "assets/s/dig/dump.wav"},
        "spill": {"file": "assets/s/dig/spill.ogg"},
        "scrape": {"file": "assets/s/dig/scrape.wav"}
    })
}

/// The sound of the stick: a flow loop, a strain layer heard from a thirtieth of the limit
/// (a laden bucket is a few percent of it), no end stop.
fn stick_sound() -> Value {
    json!({
        "loop": {"file": "assets/s/dig/hydraulics.wav"},
        "strain": {"file": "assets/s/dig/relief.wav", "from": 0.03}
    })
}

/// The sound of the ring: only its end stop.
fn ring_sound() -> Value {
    json!({"end_stop": {"file": "assets/s/dig/clunk.wav"}})
}

/// The excavator's world in a session, its sound blocks set by the commands (`None` for a
/// machine that does not sound). Not started.
fn dig_scene(sound: bool) -> (Session, [EntityId; 5]) {
    let (world, ids) = digger_world();
    let mut s = Session::new(world);
    if sound {
        run(
            &mut s,
            "tool.set",
            json!({"entity": ids[4].to_string(), "sound": bucket_sound()}),
        );
        run(
            &mut s,
            "joint.set",
            json!({"entity": ids[3].to_string(), "sound": stick_sound()}),
        );
        run(
            &mut s,
            "joint.set",
            json!({"entity": ids[1].to_string(), "sound": ring_sound()}),
        );
    }
    (s, ids)
}

/// Orders the actuators of the machine: `targets` by actuator.
fn order(s: &mut Session, ids: &[EntityId; 5], targets: Value) {
    run(
        s,
        "sim.input",
        json!({"entity": ids[0].to_string(), "targets": targets}),
    );
}

/// `audio.tool.state` for one tool as a listener 11 m from it hears it.
fn tool_state(s: &mut Session, tool: EntityId) -> Value {
    let state = run(
        s,
        "audio.tool.state",
        json!({"entity": tool.to_string(), "at": [8.0, 1.65, 8.0], "facing_deg": 0}),
    );
    assert!(state.get("why").is_none(), "{state}");
    state["tools"][0].clone()
}

/// `audio.actuator.state` for one actuator as the same listener hears it.
fn actuator_state(s: &mut Session, actuator: EntityId) -> Value {
    let state = run(
        s,
        "audio.actuator.state",
        json!({"entity": actuator.to_string(), "at": [8.0, 1.65, 8.0], "facing_deg": 0}),
    );
    assert!(state.get("why").is_none(), "{state}");
    state["actuators"][0].clone()
}

/// The loop of `kind` among `loops`, if any.
fn loop_of<'a>(loops: &'a Value, kind: &str) -> Option<&'a Value> {
    loops.as_array().unwrap().iter().find(|l| l["kind"] == kind)
}

/// The cues of `kind` among `cues`.
fn cues_of<'a>(cues: &'a Value, kind: &str) -> Vec<&'a Value> {
    cues.as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == kind)
        .collect()
}

#[test]
fn tool_add_and_set_take_the_sound_block_and_refuse_what_is_wrong_in_it_by_name() {
    let mut s = Session::new(world_with_body());
    // Add with a sound: the answer shows the block, and the document keeps it.
    let answer = run(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "sound": {
            "cut": [{"file": "assets/s/dig/cut_sand.wav", "soil": "sand"}],
            "dump": {"file": "assets/s/dig/dump.wav"}
        }}),
    );
    assert_eq!(
        answer["tool"]["sound"],
        json!({
            "cut": [{"file": "assets/s/dig/cut_sand.wav", "soil": "sand"}],
            "dump": {"file": "assets/s/dig/dump.wav"}
        }),
        "{answer}"
    );
    let tool = components(&mut s, "tool");
    assert_eq!(tool[0]["sound"]["dump"]["file"], "assets/s/dig/dump.wav");
    // Without a sound the answer has no key for it: the answer every world gave before.
    let mut quiet = Session::new(world_with_body());
    let answer = run(
        &mut quiet,
        "tool.add",
        json!({"entity": CRATE, "edge": edge()}),
    );
    assert!(answer["tool"].get("sound").is_none(), "{answer}");
    // Set replaces the block; null takes it away.
    let answer = run(
        &mut s,
        "tool.set",
        json!({"entity": CRATE, "sound": {"scrape": {"file": "assets/s/dig/scrape.wav", "bus": "vehicle"}}}),
    );
    assert_eq!(
        answer["tool"]["sound"],
        json!({"scrape": {"file": "assets/s/dig/scrape.wav", "bus": "vehicle"}})
    );
    assert_eq!(
        components(&mut s, "tool")[0]["sound"]["scrape"]["bus"],
        "vehicle"
    );
    let answer = run(&mut s, "tool.set", json!({"entity": CRATE, "sound": null}));
    assert!(answer["tool"].get("sound").is_none(), "{answer}");
    assert!(components(&mut s, "tool")[0].get("sound").is_none());
    // An empty block is a tool that does not sound, and is kept as given.
    run(&mut s, "tool.set", json!({"entity": CRATE, "sound": {}}));
    assert_eq!(components(&mut s, "tool")[0]["sound"], json!({}));
    // Everything wrong in it is refused, naming the field all the way down, and changes
    // nothing.
    let sound = |block: Value| json!({"entity": CRATE, "edge": edge(), "sound": block});
    refuse(
        &mut s,
        "tool.set",
        json!({"entity": CRATE, "sound": {"cut": [{"file": "assets/s/dig/cut.mp3"}]}}),
        &["`sound`", "tool.sound.cut[0].file"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"cut": [{"file": "assets/s/a.wav", "soil": "wet sand!"}]})),
        &["tool.sound.cut[0].soil"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"cut": [
            {"file": "assets/s/a.wav", "soil": "sand"},
            {"file": "assets/s/b.wav", "soil": "sand"}
        ]})),
        &["tool.sound.cut[1].soil"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"cut": [{"file": "assets/s/a.wav", "full_m3s": 0}]})),
        &["tool.sound.cut[0].full_m3s"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"cut": [{"file": "assets/s/a.wav", "level_db": 1.0e9}]})),
        &["tool.sound.cut[0].level_db"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"dump": {"file": "assets/s/a.wav", "level_db": -1}})),
        &["tool.sound.dump.level_db"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"spill": {"file": "assets/s/a.wav", "bus": "no bus"}})),
        &["tool.sound.spill.bus"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"scrape": {"file": "a.wav"}})),
        &["tool.sound.scrape.file"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"cutting": true})),
        &["`sound`", "cutting"],
    );
    refuse(
        &mut s,
        "tool.add",
        sound(json!({"dump": {"file": "assets/s/a.wav", "volume": 1}})),
        &["sound.dump.volume", "file, level_db, bus"],
    );
    // The tool is as it was.
    assert_eq!(components(&mut s, "tool")[0]["sound"], json!({}));
}

#[test]
fn joint_add_and_set_give_the_actuator_its_sound_which_goes_with_the_actuator() {
    let mut s = Session::new(world_with_body());
    // Add a driven hinge with its sound: the answer shows it, and it is a component beside
    // the joint.
    let answer = run(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0],
            "actuator": {"speed_dps": 30, "max_torque_nm": 6000},
            "sound": {"loop": {"file": "assets/s/dig/hydraulics.wav"}}}),
    );
    assert_eq!(
        answer["sound"],
        json!({"loop": {"file": "assets/s/dig/hydraulics.wav"}}),
        "{answer}"
    );
    assert_eq!(
        components(&mut s, "actuator_sound")[0]["loop"]["file"],
        "assets/s/dig/hydraulics.wav"
    );
    // Without a sound the answer has no key for it.
    let mut quiet = Session::new(world_with_body());
    let answer = run(
        &mut quiet,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0],
            "actuator": {"speed_dps": 30, "max_torque_nm": 6000}}),
    );
    assert!(answer.get("sound").is_none(), "{answer}");
    // Set replaces it; null takes it away.
    let answer = run(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "sound": {
            "strain": {"file": "assets/s/dig/relief.wav", "from": 0.6},
            "end_stop": {"file": "assets/s/dig/clunk.wav"},
            "fade_s": 0.5}}),
    );
    assert_eq!(answer["sound"]["strain"]["from"], 0.6, "{answer}");
    assert_eq!(answer["sound"]["fade_s"], 0.5);
    run(&mut s, "joint.set", json!({"entity": CRATE, "sound": null}));
    assert!(components(&mut s, "actuator_sound").is_empty());
    // The actuator goes: a sound given to the joint is refused, naming both; nothing changes.
    run(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "actuator": null}),
    );
    assert!(
        components(&mut s, "joint")[0]["actuator"].is_null(),
        "no actuator"
    );
    refuse(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "sound": {"loop": {"file": "assets/s/dig/hydraulics.wav"}}}),
        &["`sound`", "`actuator`"],
    );
    refuse(
        &mut s,
        "joint.add",
        json!({"entity": CRATE, "kind": "revolute", "axis": [0, 1, 0],
            "sound": {"loop": {"file": "assets/s/dig/hydraulics.wav"}}}),
        &["`sound`", "`actuator`"],
    );
    // Everything wrong in the block is refused by name.
    let driven = json!({"entity": CRATE, "actuator": {"speed_dps": 30, "max_torque_nm": 6000}});
    let mut driven = driven;
    refuse(
        &mut s,
        "joint.set",
        {
            driven["sound"] = json!({"strain": {"file": "assets/s/dig/relief.wav", "from": 2}});
            driven.clone()
        },
        &["`sound`", "actuator_sound.strain.from"],
    );
    refuse(
        &mut s,
        "joint.set",
        {
            driven["sound"] =
                json!({"loop": {"file": "assets/s/dig/hydraulics.wav"}, "fade_s": 61});
            driven.clone()
        },
        &["`sound`", "actuator_sound.fade_s"],
    );
    refuse(
        &mut s,
        "joint.set",
        {
            driven["sound"] = json!({});
            driven.clone()
        },
        &["`sound`", "actuator_sound", "`loop`"],
    );
    refuse(
        &mut s,
        "joint.set",
        {
            driven["sound"] = json!({"flow": {"file": "assets/s/dig/hydraulics.wav"}});
            driven.clone()
        },
        &["`sound`", "flow"],
    );
    refuse(
        &mut s,
        "joint.set",
        {
            driven["sound"] = json!({"end_stop": {"file": "a.wav"}});
            driven.clone()
        },
        &["`sound`", "actuator_sound.end_stop.file"],
    );
    // Given again, it goes with its actuator: taken off, and with the joint.
    run(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "actuator": {"speed_dps": 30, "max_torque_nm": 6000},
            "sound": {"loop": {"file": "assets/s/dig/hydraulics.wav"}}}),
    );
    assert_eq!(components(&mut s, "actuator_sound").len(), 1);
    run(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "actuator": null}),
    );
    assert!(
        components(&mut s, "actuator_sound").is_empty(),
        "the sound goes with the actuator"
    );
    run(
        &mut s,
        "joint.set",
        json!({"entity": CRATE, "actuator": {"speed_dps": 30, "max_torque_nm": 6000},
            "sound": {"loop": {"file": "assets/s/dig/hydraulics.wav"}}}),
    );
    assert_eq!(components(&mut s, "actuator_sound").len(), 1);
    run(&mut s, "joint.remove", json!({"entity": CRATE}));
    assert!(components(&mut s, "actuator_sound").is_empty());
    assert!(components(&mut s, "joint").is_empty());
    s.document().validate().unwrap();
}

#[test]
fn without_a_simulation_nothing_sounds_and_the_states_say_why() {
    let (mut s, ids) = dig_scene(true);
    let state = run(&mut s, "audio.tool.state", json!({}));
    assert_eq!(state["tools"], json!([]));
    assert!(
        state["why"]
            .as_str()
            .unwrap()
            .contains("no simulation is running"),
        "{state}"
    );
    let state = run(&mut s, "audio.actuator.state", json!({}));
    assert_eq!(state["actuators"], json!([]));
    assert!(state["why"].as_str().unwrap().contains("no simulation"));
    // Playing: a tool without a sound block, and one that is no tool, are named in `why`.
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 1);
    let state = run(
        &mut s,
        "audio.tool.state",
        json!({"entity": ids[0].to_string(), "at": [8.0, 1.65, 8.0]}),
    );
    assert!(state["tools"].as_array().unwrap().is_empty());
    assert!(
        state["why"]
            .as_str()
            .unwrap()
            .contains("no `sound` block on its `tool` component"),
        "{state}"
    );
    let state = run(
        &mut s,
        "audio.actuator.state",
        json!({"entity": ids[2].to_string(), "at": [8.0, 1.65, 8.0]}),
    );
    assert!(
        state["why"]
            .as_str()
            .unwrap()
            .contains("no `actuator_sound` component"),
        "{state}"
    );
    // Every tool and actuator that sounds is listed when none is named.
    let state = run(&mut s, "audio.tool.state", json!({"at": [8.0, 1.65, 8.0]}));
    assert_eq!(state["tools"].as_array().unwrap().len(), 1);
    let state = run(
        &mut s,
        "audio.actuator.state",
        json!({"at": [8.0, 1.65, 8.0]}),
    );
    assert_eq!(state["actuators"].as_array().unwrap().len(), 2);
    // An empty block names no sound, and the state says so.
    run(
        &mut s,
        "tool.set",
        json!({"entity": ids[4].to_string(), "sound": {}}),
    );
    let tool = tool_state(&mut s, ids[4]);
    assert!(tool["loops"].as_array().unwrap().is_empty());
    assert!(
        tool["why"].as_str().unwrap().contains("names no sound"),
        "{tool}"
    );
}

#[test]
fn a_digging_bucket_sounds_the_loop_of_the_soil_it_cuts_and_its_dump() {
    let (mut s, ids) = dig_scene(true);
    let bucket = ids[4];
    run(&mut s, "sim.start", json!({}));
    // At rest nothing sounds; the tool is where its edge is.
    let tool = tool_state(&mut s, bucket);
    assert!(tool["loops"].as_array().unwrap().is_empty(), "{tool}");
    assert_eq!(tool["kind"], "bucket");
    assert_eq!(tool["cut_m3s"], 0.0);
    assert_eq!(tool["soil"], Value::Null);
    assert!(number(&tool, "distance_m") > 5.0, "{tool}");
    assert!(number(&tool, "delay_s") > 0.01);
    assert!(tool["cues"].as_array().unwrap().is_empty());
    // The arm comes down over the ground: nothing is cut, nothing sounds.
    order(&mut s, &ids, json!({ids[3].to_string(): 60}));
    ticks(&mut s, 240);
    order(&mut s, &ids, json!({ids[2].to_string(): -30}));
    ticks(&mut s, 180);
    let tool = tool_state(&mut s, bucket);
    assert!(tool["loops"].as_array().unwrap().is_empty(), "{tool}");
    assert_eq!(tool["cut_m3s"], 0.0);
    // The dig: the bucket curls. While it cuts, its loop for sand sounds, by the volume a
    // second, pitched by the sand's resistance, and nothing else.
    order(&mut s, &ids, json!({bucket.to_string(): -90}));
    let mut cut_ticks: u32 = 0;
    let mut loudest: f64 = 0.0;
    // An ask every twelfth of a second hears the cut while it lasts, however fast the arm
    // fills its bucket.
    for _ in 0..72 {
        ticks(&mut s, 5);
        let tool = tool_state(&mut s, bucket);
        let loops = tool["loops"].as_array().unwrap();
        if number(&tool, "cut_m3s") > 0.0 {
            cut_ticks += 1;
            assert_eq!(tool["soil"], json!("sand"), "{tool}");
            assert_eq!(tool["resistance_mpa"], LOOSE_SAND_MPA, "{tool}");
            assert_eq!(loops.len(), 1, "{tool}");
            let cut = &loops[0];
            assert_eq!(cut["kind"], "cut");
            assert_eq!(cut["file"], "assets/s/dig/cut_sand.wav");
            let gain = number(cut, "gain");
            assert!(gain > 0.0 && gain <= 1.0, "{cut}");
            loudest = loudest.max(gain);
            // The sand's resistance over the one the loop was recorded at, square-rooted.
            assert!(
                (number(cut, "pitch") - LOOSE_SAND_MPA.sqrt()).abs() < 1e-3,
                "{cut}"
            );
            // 85 dB at 1 m: no more than the distance alone takes (20 dB less per tenfold
            // metre, 9 m off), and not that much less (an edge in the ground is behind it),
            // from its side.
            let at_ear = number(cut, "level_db");
            let in_air = 85.0 - 20.0 * number(&tool, "distance_m").plog10();
            assert!(at_ear <= in_air + 0.05 && at_ear >= in_air - 15.0, "{cut}");
            assert!(cut["pan"].is_number() && cut["bus"] == "effects", "{cut}");
        } else {
            assert!(loops.is_empty(), "{tool}");
        }
    }
    assert!(cut_ticks >= 8, "the bucket cut on {cut_ticks} of 72 asks");
    assert!(loudest > 0.1, "the loop's loudest gain was {loudest}");
    let full = run(
        &mut s,
        "tool.inspect",
        json!({"entity": bucket.to_string()}),
    );
    assert!(number(&full, "load_m3") >= CAPACITY_M3 - 1e-9, "{full}");
    // The boom lifts the arm, the ring swings and the bucket opens: the dump is a one-shot
    // on its way, by the volume that leaves.
    order(&mut s, &ids, json!({ids[2].to_string(): 30}));
    ticks(&mut s, 210);
    order(&mut s, &ids, json!({ids[1].to_string(): 90}));
    ticks(&mut s, 480);
    assert!(
        cues_of(&tool_state(&mut s, bucket)["cues"], "dump").is_empty(),
        "no dump before the bucket opens"
    );
    order(&mut s, &ids, json!({bucket.to_string(): 80}));
    let mut dump: Option<Value> = None;
    for _ in 0..20 {
        ticks(&mut s, 30);
        let tool = tool_state(&mut s, bucket);
        if let Some(cue) = cues_of(&tool["cues"], "dump").first() {
            dump = Some((*cue).clone());
            break;
        }
    }
    let dump = dump.unwrap_or_else(|| {
        let read = run(
            &mut s,
            "tool.inspect",
            json!({"entity": bucket.to_string()}),
        );
        panic!("no dump cue: {read}")
    });
    assert_eq!(dump["file"], "assets/s/dig/dump.wav");
    assert!(
        dump["id"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{}:dump:", bucket.0)),
        "{dump}"
    );
    assert!(
        dump["at_s"].is_number() && dump["pan"].is_number(),
        "{dump}"
    );
    // One cubic metre leaves at 95 dB at 1 m, a tenth of that at 85: the bucket's 0.6 m³
    // leaves at 92.2, and at the ear under that.
    let at_ear = number(&dump, "level_db");
    assert!(at_ear < 92.3 && at_ear > 30.0, "{dump}");
    // The load lets go in half a second: emptied.
    ticks(&mut s, 45);
    let emptied = run(
        &mut s,
        "tool.inspect",
        json!({"entity": bucket.to_string()}),
    );
    assert!(number(&emptied, "load_m3") < 1e-6, "{emptied}");
    // Once a dump: a second ask lists the same cue, not another.
    let again = tool_state(&mut s, bucket);
    assert_eq!(cues_of(&again["cues"], "dump").len(), 1, "{again}");
}

#[test]
fn an_actuator_sounds_its_flow_while_it_moves_its_strain_under_its_load_and_its_end_stop() {
    let (mut s, ids) = dig_scene(true);
    let [_, ring, boom, stick, bucket] = ids;
    // The ring has a loop of its own too: it sounds while the ring swings, and not once the
    // ring leans on its stop.
    run(
        &mut s,
        "joint.set",
        json!({"entity": ring.to_string(), "sound": {
            "loop": {"file": "assets/s/dig/hydraulics.wav"},
            "end_stop": {"file": "assets/s/dig/clunk.wav"}}}),
    );
    run(&mut s, "sim.start", json!({}));
    // At rest: no loop, no cue; the drive is where its joint is.
    let arm = actuator_state(&mut s, stick);
    assert!(arm["loops"].as_array().unwrap().is_empty(), "{arm}");
    assert_eq!(arm["flow"], 0.0);
    assert_eq!(arm["strain"], 0.0);
    assert_eq!(arm["stalled"], false);
    assert!(number(&arm, "distance_m") > 3.0, "{arm}");
    assert!(arm["position"].is_number() && arm["target"].is_number());
    // The stick curls in: while it moves at its rated speed its flow is whole, and so the
    // gain and the pitch of its loop.
    order(&mut s, &ids, json!({stick.to_string(): 60}));
    let mut flowed = false;
    for _ in 0..8 {
        ticks(&mut s, 30);
        let arm = actuator_state(&mut s, stick);
        let flow = number(&arm, "flow");
        if flow > 0.5 {
            flowed = true;
            let loop_ = loop_of(&arm["loops"], "loop").unwrap_or_else(|| panic!("{arm}"));
            assert_eq!(loop_["file"], "assets/s/dig/hydraulics.wav");
            assert!((number(loop_, "gain") - flow).abs() < 2.0e-4, "{arm}");
            assert!(
                (number(loop_, "pitch") - flow.min(1.0)).abs() < 2.0e-4,
                "{arm}"
            );
            assert!(
                (number(loop_, "level_db") - (85.0 - 20.0 * number(&arm, "distance_m").plog10()))
                    .abs()
                    < 2.0
            );
        }
    }
    assert!(flowed, "the stick's flow never rose");
    // At its target, still: the flow is gone.
    ticks(&mut s, 60);
    let arm = actuator_state(&mut s, stick);
    assert_eq!(arm["flow"], 0.0, "{arm}");
    assert!(loop_of(&arm["loops"], "loop").is_none(), "{arm}");
    // An empty arm strains nothing its layer hears.
    assert!(loop_of(&arm["loops"], "strain").is_none(), "{arm}");
    // The dig fills the bucket.
    order(&mut s, &ids, json!({boom.to_string(): -30}));
    ticks(&mut s, 180);
    order(&mut s, &ids, json!({bucket.to_string(): -90}));
    ticks(&mut s, 360);
    let full = run(
        &mut s,
        "tool.inspect",
        json!({"entity": bucket.to_string()}),
    );
    assert!(number(&full, "load_m3") >= CAPACITY_M3 - 1e-9, "{full}");
    // The boom lifts the laden arm: the stick carries its share of the limit, and its strain
    // layer is heard from `from`, whole at the stall.
    order(&mut s, &ids, json!({boom.to_string(): 30}));
    ticks(&mut s, 210);
    let mut strained = false;
    for _ in 0..6 {
        ticks(&mut s, 30);
        let arm = actuator_state(&mut s, stick);
        let strain = number(&arm, "strain");
        if strain > 0.03 {
            strained = true;
            let layer = loop_of(&arm["loops"], "strain").unwrap_or_else(|| panic!("{arm}"));
            assert_eq!(layer["file"], "assets/s/dig/relief.wav");
            assert!(
                (number(layer, "gain") - (strain - 0.03) / 0.97).abs() < 3.0e-4,
                "{arm}"
            );
            assert_eq!(layer["pitch"], 1.0);
        }
    }
    assert!(strained, "the laden stick's strain was never heard");
    // The ring swings on to its limit: it comes upon the end stop, and the clunk is a
    // one-shot, once.
    order(&mut s, &ids, json!({ring.to_string(): 90}));
    ticks(&mut s, 480);
    let swung = actuator_state(&mut s, ring);
    assert!(cues_of(&swung["cues"], "end_stop").is_empty(), "{swung}");
    order(&mut s, &ids, json!({ring.to_string(): 180}));
    let mut clunk: Option<Value> = None;
    let mut clunks = 0usize;
    let mut arrivals = BTreeSet::new();
    let mut leaning = Value::Null;
    for _ in 0..30 {
        ticks(&mut s, 30);
        let drive = actuator_state(&mut s, ring);
        let fired = cues_of(&drive["cues"], "end_stop");
        leaning = drive.clone();
        clunks = clunks.max(fired.len());
        for cue in fired {
            arrivals.insert(cue["id"].as_str().unwrap().to_owned());
            clunk = Some(cue.clone());
        }
    }
    let clunk = clunk.unwrap_or_else(|| {
        let read = run(&mut s, "joint.inspect", json!({"entity": ring.to_string()}));
        panic!("no end stop: {read}")
    });
    assert_eq!(clunk["file"], "assets/s/dig/clunk.wav");
    assert_eq!(clunk["kind"], "end_stop");
    assert!(clunk["at_s"].is_number());
    // One clunk for one arrival: one listed at a time, and one over the fifteen seconds the
    // ring leans on its stop (which throws it back and forth: no second arrival).
    assert_eq!(clunks, 1, "one clunk for one arrival");
    assert_eq!(arrivals.len(), 1, "{arrivals:?}");
    // Still at 90, mid-range: no loop. Leaning on its stop with the order standing, the
    // stroke is over: no loop either, whatever the stop's spring does to it; the cue sounded.
    assert!(
        loop_of(&swung["loops"], "loop").is_none(),
        "still at 90: {swung}"
    );
    assert_eq!(leaning["flow"], 0.0, "{leaning}");
    assert_eq!(leaning["loops"], json!([]), "{leaning}");
}

/// `sim.state` without what is not the simulation's doing: the hash (it is taken of the
/// running world's whole text, so two documents differ in it by a `sound` block), the tick,
/// the time and the work counts.
fn stepped(s: &mut Session) -> Value {
    let mut read = run(s, "sim.state", json!({}));
    for key in ["hash", "tick", "time_s", "work"] {
        read.as_object_mut().unwrap().remove(key);
    }
    read
}

#[test]
fn nothing_of_the_tools_and_the_actuators_is_in_any_state_hash() {
    // The same dig with and without the sound blocks: everything the simulation steps is the
    // same. (The state hash itself is taken of the running world's whole text, the static
    // hash of `sim/src/still.rs`, so two documents differ in it by any field, a `sound` block
    // like an `enter_prompt`: what must not differ is everything the simulation steps, which
    // `sim.state` lists.)
    let (mut quiet, quiet_ids) = dig_scene(false);
    let (mut loud, loud_ids) = dig_scene(true);
    run(&mut quiet, "sim.start", json!({}));
    run(&mut loud, "sim.start", json!({}));
    assert_ne!(
        quiet.live().unwrap().state_hash(),
        loud.live().unwrap().state_hash(),
        "the document's text is in the hash: the blocks differ"
    );
    assert_eq!(stepped(&mut quiet), stepped(&mut loud), "at the start");
    let stage = |quiet: &mut Session,
                 loud: &mut Session,
                 ids: [&[EntityId; 5]; 2],
                 targets: Value,
                 what: &str| {
        order(quiet, ids[0], targets.clone());
        order(loud, ids[1], targets);
        ticks(quiet, 60);
        ticks(loud, 60);
        assert_eq!(stepped(quiet), stepped(loud), "{what}");
    };
    stage(
        &mut quiet,
        &mut loud,
        [&quiet_ids, &loud_ids],
        json!({quiet_ids[3].to_string(): 60}),
        "the stick in",
    );
    stage(
        &mut quiet,
        &mut loud,
        [&quiet_ids, &loud_ids],
        json!({quiet_ids[2].to_string(): -30}),
        "the boom down",
    );
    stage(
        &mut quiet,
        &mut loud,
        [&quiet_ids, &loud_ids],
        json!({quiet_ids[4].to_string(): -90}),
        "the dig",
    );
    ticks(&mut quiet, 300);
    ticks(&mut loud, 300);
    assert_eq!(stepped(&mut quiet), stepped(&mut loud), "the bucket full");
    stage(
        &mut quiet,
        &mut loud,
        [&quiet_ids, &loud_ids],
        json!({quiet_ids[2].to_string(): 30}),
        "the lift",
    );
    // Two runs with the same blocks play to the same hash, and asking, as a window does
    // every tick, moves no hash: the same commands and ticks, asks in one only.
    let (mut asked, asked_ids) = dig_scene(true);
    let (mut same, _) = dig_scene(true);
    run(&mut asked, "sim.start", json!({}));
    run(&mut same, "sim.start", json!({}));
    let before = asked.live().unwrap().state_hash();
    assert_eq!(same.live().unwrap().state_hash(), before);
    for _ in 0..6 {
        ticks(&mut asked, 30);
        ticks(&mut same, 30);
        let tool = tool_state(&mut asked, asked_ids[4]);
        let arm = actuator_state(&mut asked, asked_ids[3]);
        assert!(tool["loops"].is_array() && arm["loops"].is_array());
        assert_eq!(
            asked.live().unwrap().state_hash(),
            same.live().unwrap().state_hash(),
            "a query moves no hash"
        );
    }
}

/// `audio.tool.state` and `audio.actuator.state` of the whole machine for the listener, as
/// they are answered with the ways that are kept, which must be what they are answered with
/// every way measured anew.
fn kept_and_anew(s: &mut Session, what: &str) -> (Value, Value) {
    let listener = json!({"at": [8.0, 1.65, 8.0], "facing_deg": 0});
    let ask = |s: &mut Session| {
        (
            run(s, "audio.tool.state", listener.clone()),
            run(s, "audio.actuator.state", listener.clone()),
        )
    };
    let kept = ask(s);
    s.forget_sound_ways();
    let anew = ask(s);
    assert_eq!(kept, anew, "what is kept is what is measured: {what}");
    kept
}

#[test]
fn the_ways_kept_of_tools_and_actuators_answer_as_ways_measured_anew_through_a_dig() {
    let (mut s, ids) = dig_scene(true);
    let bucket = ids[4];
    kept_and_anew(&mut s, "nothing plays");
    run(&mut s, "sim.start", json!({}));
    kept_and_anew(&mut s, "at the start");
    // Asked again of a world that did not change, no way is measured.
    let before = gamecraft_sim::sound::ways_measured();
    let listener = json!({"at": [8.0, 1.65, 8.0], "facing_deg": 0});
    for _ in 0..5 {
        run(&mut s, "audio.tool.state", listener.clone());
        run(&mut s, "audio.actuator.state", listener.clone());
    }
    assert_eq!(gamecraft_sim::sound::ways_measured(), before);
    // The arm comes down, the machine's parts move every tick: the actuators start and stop.
    order(&mut s, &ids, json!({ids[3].to_string(): 60}));
    for step in 0..24 {
        ticks(&mut s, 10);
        kept_and_anew(&mut s, &format!("the stick, step {step}"));
    }
    order(&mut s, &ids, json!({ids[2].to_string(): -30}));
    for step in 0..18 {
        ticks(&mut s, 10);
        kept_and_anew(&mut s, &format!("the boom, step {step}"));
    }
    // The dig: the ground under the edge moves while the bucket cuts, and the cut sounds.
    order(&mut s, &ids, json!({bucket.to_string(): -90}));
    let mut cut = false;
    for step in 0..72 {
        ticks(&mut s, 5);
        let (tools, _) = kept_and_anew(&mut s, &format!("the dig, step {step}"));
        cut |= tools["tools"][0]["loops"]
            .as_array()
            .is_some_and(|loops| !loops.is_empty());
    }
    assert!(cut, "the bucket cut and its loop sounded");
    // A save, more of the dig, the load; the run ends, a new one starts; the tool is removed.
    let save = run(&mut s, "sim.save", json!({}));
    let at_save = kept_and_anew(&mut s, "at the save");
    order(&mut s, &ids, json!({ids[2].to_string(): 20}));
    ticks(&mut s, 60);
    kept_and_anew(&mut s, "after the save");
    run(&mut s, "sim.load", json!({"save": save}));
    let loaded = kept_and_anew(&mut s, "the load");
    assert_eq!(
        loaded.0["tools"][0]["solids"],
        at_save.0["tools"][0]["solids"]
    );
    assert_eq!(
        loaded.0["tools"][0]["point"],
        at_save.0["tools"][0]["point"]
    );
    run(&mut s, "sim.stop", json!({}));
    kept_and_anew(&mut s, "stopped");
    run(&mut s, "sim.start", json!({}));
    ticks(&mut s, 10);
    kept_and_anew(&mut s, "a new start");
    run(&mut s, "entity.remove", json!({"id": bucket.to_string()}));
    kept_and_anew(&mut s, "the tool removed");
    ticks(&mut s, 5);
    kept_and_anew(&mut s, "a tick after");
}

/// A column across the way from `point` to the listener of these tests, `share` of the way
/// along, tall enough for any way between them.
fn column(s: &mut Session, name: &str, point: &Value, share: f64) {
    let ear = [8.0, 8.0];
    let from = [point[0].as_f64().unwrap(), point[2].as_f64().unwrap()];
    let x = from[0] + (ear[0] - from[0]) * share;
    let z = from[1] + (ear[1] - from[1]) * share;
    run(
        s,
        "entity.add",
        json!({"name": name, "position": [x, -2.0, z], "components": [
            {"type": "shape", "kind": "box", "size": [0.8, 12.0, 0.8]}]}),
    );
}

/// The solids of `ask`'s way with no column, one and two in it: each column is one more, and
/// asked again of a world at rest the count costs no line.
fn counts_columns(s: &mut Session, ask: &dyn Fn(&mut Session) -> Value) {
    let open = ask(s);
    let base = open["solids"].as_u64().unwrap_or_else(|| panic!("{open}"));
    assert!(number(&open, "distance_m") > 3.0, "{open}");
    column(s, "Column", &open["point"], 0.5);
    let one = ask(s);
    assert_eq!(one["solids"], base + 1, "{one}");
    column(s, "Second column", &open["point"], 0.75);
    let two = ask(s);
    assert_eq!(two["solids"], base + 2, "{two}");
    let before = gamecraft_sim::sound::ways_measured();
    for _ in 0..10 {
        assert_eq!(ask(s)["solids"], base + 2);
    }
    assert_eq!(gamecraft_sim::sound::ways_measured(), before);
}

#[test]
fn the_solids_of_a_tool_s_way_are_counted_column_by_column() {
    let (mut s, ids) = dig_scene(true);
    run(&mut s, "sim.start", json!({}));
    counts_columns(&mut s, &|s| tool_state(s, ids[4]));
}

#[test]
fn the_solids_of_an_actuator_s_way_are_counted_column_by_column() {
    let (mut s, ids) = dig_scene(true);
    run(&mut s, "sim.start", json!({}));
    counts_columns(&mut s, &|s| actuator_state(s, ids[3]));
}
