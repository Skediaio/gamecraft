//! The tool commands (`docs/design/soil.md`, *Tools*): `tool.add`, `tool.set` and
//! `tool.remove` edit the document (one undo step each) and the running world; `tool.inspect`
//! and `sim.state` read what the simulation makes of a tool while playing; hostile values are
//! refused, naming the field and the nearest valid value; and the catalog documents the
//! component.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::{Body, Component, EntityId};
use serde_json::{Value, json};

/// The example world's crate.
const CRATE: &str = "Crate";

/// A bucket's edge along the front of the crate's bottom.
fn edge() -> Value {
    json!([[-0.5, 0.0, -0.5], [0.5, 0.0, -0.5]])
}

/// The example world with a body on its crate, where it stands: the document before a
/// session starts.
fn world_with_body() -> gamecraft_world::World {
    let mut world = example().document().clone();
    world
        .entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Body(Body::of_mass(50.0)));
    world.validate().unwrap();
    world
}

/// The crate's tool as `entity.get` shows it, `None` without one.
fn crate_tool(s: &mut Session) -> Option<Value> {
    s.run("entity.get", &json!({"id": CRATE})).unwrap()["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "tool")
        .map(|tool| {
            let mut tool = tool.clone();
            tool.as_object_mut().unwrap().remove("type");
            tool
        })
}

/// Whether two JSON values are the same, a number being a number whether written `0` or
/// `0.0`.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

#[test]
fn tool_add_set_and_remove_are_edits_of_the_document() {
    let mut s = Session::new(world_with_body());
    assert!(crate_tool(&mut s).is_none());
    let answer = s
        .run(
            "tool.add",
            &json!({"entity": CRATE, "edge": edge(), "capacity_m3": 0.5}),
        )
        .unwrap();
    assert_eq!(answer["entity"], 1);
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "bucket", "edge": edge(), "capacity_m3": 0.5, "dump_deg": null}),
        ),
        "{}",
        answer["tool"]
    );
    // The document keeps what was set and the defaults it leaves out.
    assert!(
        same(
            &crate_tool(&mut s).unwrap(),
            &json!({"edge": edge(), "capacity_m3": 0.5})
        ),
        "{}",
        crate_tool(&mut s).unwrap()
    );
    // One undo step, and the same again.
    assert_eq!(undo_depth(&s), 1);
    s.undo().unwrap();
    assert!(crate_tool(&mut s).is_none());
    s.redo().unwrap();
    assert!(crate_tool(&mut s).is_some());

    // Set: a field left out keeps its value; a blade takes the bucket's fields off.
    let answer = s
        .run("tool.set", &json!({"entity": CRATE, "kind": "blade"}))
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "blade", "edge": edge(), "capacity_m3": null, "dump_deg": null}),
        ),
        "{}",
        answer["tool"]
    );
    assert!(
        same(
            &crate_tool(&mut s).unwrap(),
            &json!({"kind": "blade", "edge": edge()})
        ),
        "{}",
        crate_tool(&mut s).unwrap()
    );
    let answer = s
        .run(
            "tool.set",
            &json!({"entity": CRATE, "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]]}),
        )
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "blade", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "capacity_m3": null, "dump_deg": null}),
        ),
        "{}",
        answer["tool"]
    );

    // The walls' height: written where it is set, read back, and gone with a blade.
    s.run("tool.set", &json!({"entity": CRATE, "kind": "body"}))
        .unwrap();
    let answer = s
        .run("tool.set", &json!({"entity": CRATE, "wall_m": 0.3}))
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "body", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "capacity_m3": null, "dump_deg": null, "wall_m": 0.3})
        ),
        "{}",
        answer["tool"]
    );
    let tool = crate_tool(&mut s).unwrap();
    assert_eq!(tool["wall_m"], 0.3, "{tool}");
    let answer = s
        .run("tool.set", &json!({"entity": CRATE, "kind": "blade"}))
        .unwrap();
    assert!(
        answer["tool"].get("wall_m").is_none()
            && crate_tool(&mut s).unwrap().get("wall_m").is_none(),
        "a blade holds nothing: {}",
        answer["tool"]
    );

    // Remove; and removing again changes nothing.
    let answer = s.run("tool.remove", &json!({"entity": CRATE})).unwrap();
    assert_eq!(answer, json!({"entity": 1, "removed": true}));
    assert!(crate_tool(&mut s).is_none());
    let answer = s.run("tool.remove", &json!({"entity": CRATE})).unwrap();
    assert_eq!(answer, json!({"entity": 1, "removed": false}));
}

#[test]
fn bad_parameters_are_refused_by_name() {
    let mut s = Session::new(world_with_body());
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE}),
        &["missing `edge`"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": [[0, 0, 0], [0, 0, 0]]}),
        &["`edge`", "0 m apart", "0.05 to 16 m"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": [[0, 0, 0], [0, 0, 50]]}),
        &["`edge`", "50 m apart"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": [[0, 0, 0], [0.5, 0]]}),
        &["`edge` is not two points of three numbers"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "kind": "shovel"}),
        &["`kind` must be \"bucket\", \"blade\" or \"body\""],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "capacity_m3": 0}),
        &["`capacity_m3` is 0"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "capacity_m3": -1}),
        &["`capacity_m3` is -1"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "dump_deg": 0}),
        &["`dump_deg` is 0"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "kind": "blade", "capacity_m3": 1}),
        &["`capacity_m3` is for a bucket"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "kind": "blade", "dump_deg": 90}),
        &["`dump_deg` is for a bucket"],
    );
    // A tool digs with a body: without one the document refuses it, naming the component.
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": "Scout", "edge": edge()}),
        &["tool", "`body`"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": "Nobody", "edge": edge()}),
        &["entity"],
    );
    // Set on an entity without a tool, and with nothing to change.
    refuse(
        &mut s,
        "tool.set",
        json!({"entity": CRATE, "capacity_m3": 1}),
        &["has no tool"],
    );
    s.run("tool.add", &json!({"entity": CRATE, "edge": edge()}))
        .unwrap();
    refuse(
        &mut s,
        "tool.set",
        json!({"entity": CRATE}),
        &["give `edge`, `kind`, `capacity_m3`, `dump_deg`, `wall_m` or `sound`"],
    );
    // The walls' height: above 0, at most the largest, and none for a blade.
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "wall_m": 0}),
        &["`wall_m` is 0", "nearest is"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "wall_m": 25}),
        &["`wall_m` is 25", "nearest is 20"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "edge": edge(), "kind": "blade", "wall_m": 0.5}),
        &["`wall_m` is for a bucket"],
    );
}

#[test]
fn tool_inspect_and_sim_state_read_what_the_simulation_makes_of_a_tool() {
    let mut world = world_with_body();
    world
        .entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Tool(gamecraft_world::Tool::bucket([
            [-0.5, 0.0, -0.5],
            [0.5, 0.0, -0.5],
        ])));
    let mut s = Session::new(world);
    assert!(
        s.run("sim.state", &json!({}))
            .unwrap()
            .get("tools")
            .is_none()
    );
    s.run("sim.start", &json!({})).unwrap();
    // Before the first step: the edge where the body has it, and nothing done.
    let read = s.run("tool.inspect", &json!({"entity": CRATE})).unwrap();
    for field in [
        "entity",
        "kind",
        "edge",
        "motion_mps",
        "tilt_deg",
        "depth_m",
        "resistance_n",
        "capacity_n",
        "held",
        "stalled",
        "stall_ticks",
        "cut_m3",
        "carried_m3",
        "pushed_m3",
        "dumped_m3",
        "spilled_m3",
        "load_m3",
        "capacity_m3",
        "struck_m3",
        "wall_m",
        "slope_deg",
        "presses_on",
    ] {
        assert!(read.get(field).is_some(), "{field}: {read}");
    }
    assert_eq!(read["spilled_m3"], 0.0);
    assert_eq!(read["slope_deg"], 0.0);
    assert_eq!(read["struck_m3"], 1.0);
    // The walls stand as high as they hold the capacity level: over the crate's footprint.
    let footprint = example()
        .document()
        .entity(EntityId(1))
        .unwrap()
        .shape()
        .unwrap()
        .size;
    assert!(
        (read["wall_m"].as_f64().unwrap() - 1.0 / (footprint[0] * footprint[2])).abs() < 1e-12,
        "{}",
        read["wall_m"]
    );
    assert_eq!(
        read["presses_on"], "",
        "a level tool presses on nothing: {read}"
    );
    assert_eq!(read["entity"], 1);
    assert_eq!(read["kind"], "bucket");
    assert_eq!(read["capacity_m3"], 1.0);
    assert_eq!(read["cut_m3"], 0.0);
    assert_eq!(read["stalled"], false);
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    let read = s.run("tool.inspect", &json!({"entity": CRATE})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    let tools = state["tools"].as_array().expect("sim.state lists tools");
    assert_eq!(tools.len(), 1);
    assert!(
        same(&tools[0], &read),
        "sim.state's tool is the inspection's: {} vs {read}",
        tools[0]
    );
    // Taken off while playing: the simulation forgets it from the next tick.
    s.run("tool.remove", &json!({"entity": CRATE})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    let e = s
        .run("tool.inspect", &json!({"entity": CRATE}))
        .expect_err("no tool");
    assert!(e.to_string().contains("has no tool"), "{e}");
    assert!(
        s.run("sim.state", &json!({}))
            .unwrap()
            .get("tools")
            .is_none()
    );
    // An inspection needs a simulation.
    let mut idle = Session::new(world_with_body());
    idle.run("tool.add", &json!({"entity": CRATE, "edge": edge()}))
        .unwrap();
    let e = idle
        .run("tool.inspect", &json!({"entity": CRATE}))
        .expect_err("idle");
    assert!(e.to_string().contains("no simulation is running"), "{e}");
}

#[test]
fn the_catalog_documents_the_tool() {
    let mut s = example();
    let listed = s.run("component.list", &json!({})).unwrap();
    let tool = listed["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "tool")
        .expect("the catalog lists the tool");
    let fields: Vec<&str> = tool["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        ["kind", "edge", "capacity_m3", "dump_deg", "wall_m", "sound"]
    );
    let examples = tool["examples"].as_array().unwrap();
    assert_eq!(examples.len(), 3);
    assert!(
        same(
            &examples[0],
            &json!({"type": "tool", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "capacity_m3": 0.8, "dump_deg": 95})
        ),
        "{}",
        examples[0]
    );
    assert!(
        same(
            &examples[1],
            &json!({"type": "tool", "kind": "body", "edge": [[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]], "capacity_m3": 4, "wall_m": 1.2})
        ),
        "{}",
        examples[1]
    );
    // A bucket that sounds: its `sound` block (design/sound.md, *Tools and actuators*).
    assert!(
        same(
            &examples[2],
            &json!({"type": "tool", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "sound": {
                "cut": [{"file": "assets/sounds/excavator/cut_sand.wav", "soil": "sand"},
                        {"file": "assets/sounds/excavator/cut.wav"}],
                "dump": {"file": "assets/sounds/excavator/dump.wav"},
                "spill": {"file": "assets/sounds/excavator/spill.ogg"},
                "scrape": {"file": "assets/sounds/excavator/scrape.wav"}}})
        ),
        "{}",
        examples[2]
    );
    assert!(tool["summary"].as_str().unwrap().contains("bucket"));
    assert!(tool["summary"].as_str().unwrap().contains("body"));
}

#[test]
fn a_body_is_a_tool_that_carries_and_tips() {
    let mut s = Session::new(world_with_body());
    let tail = json!([[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]]);
    let answer = s
        .run(
            "tool.add",
            &json!({"entity": CRATE, "kind": "body", "edge": tail, "capacity_m3": 4}),
        )
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "body", "edge": tail, "capacity_m3": 4, "dump_deg": null})
        ),
        "{}",
        answer["tool"]
    );
    // The document writes the kind and the capacity; the body's tip angle is its own default.
    assert!(
        same(
            &crate_tool(&mut s).unwrap(),
            &json!({"kind": "body", "edge": tail, "capacity_m3": 4})
        ),
        "{}",
        crate_tool(&mut s).unwrap()
    );
    let answer = s
        .run("tool.set", &json!({"entity": CRATE, "dump_deg": 40}))
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "body", "edge": tail, "capacity_m3": 4, "dump_deg": 40})
        ),
        "{}",
        answer["tool"]
    );
    // Made a bucket with the angle left out: an explicit angle is kept.
    let answer = s
        .run("tool.set", &json!({"entity": CRATE, "kind": "bucket"}))
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "bucket", "edge": tail, "capacity_m3": 4, "dump_deg": 40})
        ),
        "{}",
        answer["tool"]
    );
    // A body at its own default made a bucket takes the bucket's default, not the body's.
    s.run(
        "tool.set",
        &json!({"entity": CRATE, "kind": "body", "dump_deg": 35}),
    )
    .unwrap();
    assert!(
        same(
            &crate_tool(&mut s).unwrap(),
            &json!({"kind": "body", "edge": tail, "capacity_m3": 4})
        ),
        "{}",
        crate_tool(&mut s).unwrap()
    );
    let answer = s
        .run("tool.set", &json!({"entity": CRATE, "kind": "bucket"}))
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "bucket", "edge": tail, "capacity_m3": 4, "dump_deg": null})
        ),
        "{}",
        answer["tool"]
    );
    // Made a blade, both come off; the refusals name the kinds that take them.
    let answer = s
        .run("tool.set", &json!({"entity": CRATE, "kind": "blade"}))
        .unwrap();
    assert!(
        same(
            &answer["tool"],
            &json!({"kind": "blade", "edge": tail, "capacity_m3": null, "dump_deg": null})
        ),
        "{}",
        answer["tool"]
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "kind": "spade", "edge": tail}),
        &["`kind` must be \"bucket\", \"blade\" or \"body\"", "spade"],
    );
    refuse(
        &mut s,
        "tool.add",
        json!({"entity": CRATE, "kind": "body", "edge": tail, "dump_deg": 181}),
        &["`dump_deg` is 181", "nearest is 180", "35"],
    );
    // Read while playing: a body cuts nothing, and what it took in is listed only while it
    // took any.
    s.run("tool.set", &json!({"entity": CRATE, "kind": "body"}))
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let read = s.run("tool.inspect", &json!({"entity": CRATE})).unwrap();
    assert_eq!(read["kind"], "body");
    assert_eq!(read["capacity_m3"], 1.0);
    assert_eq!(read["load_m3"], 0.0);
    assert_eq!(read["cut_m3"], 0.0);
    assert_eq!(read["depth_m"], 0.0);
    assert_eq!(read["capacity_n"], Value::Null);
    assert!(read.get("received_m3").is_none(), "{read}");
    // A body's walls: 1 m³ over the crate's footprint; a level body presses on nothing.
    assert_eq!(read["struck_m3"], 1.0);
    assert!(
        read["wall_m"].as_f64().is_some_and(|wall| wall > 0.0),
        "{read}"
    );
    assert_eq!(read["spilled_m3"], 0.0);
    assert_eq!(read["slope_deg"], 0.0);
    assert_eq!(read["presses_on"], "");
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    let read = s.run("tool.inspect", &json!({"entity": CRATE})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["tools"][0]["kind"], "body");
    assert!(
        same(&state["tools"][0], &read),
        "{} vs {read}",
        state["tools"][0]
    );
}
