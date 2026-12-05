//! The door commands (`docs/design/navigation.md`, *Doors*): `door.add`, `door.set` and
//! `door.remove` edit the document as one undo step; `door.open`, `door.close`, `door.lock`
//! and `door.unlock` work on the document and on a running world, where the panel follows
//! from the next tick and raises its events; a locked door is refused naming the key and a
//! character's try raises `door_locked_refused`; a closing door is refused on a character in
//! its way; `door.inspect` and `sim.state` read a door while playing; triggers hear the
//! events with `$who` and `$target`; hostile values are refused by name. A door with
//! `close_after_s` closes by itself once it stood open that long; a behaviour with
//! `close_behind` closes the door it opened on its way behind itself; a character that holds
//! the key of a locked door unlocks it as it opens it, on its way too.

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
use gamecraft_world::World;
use serde_json::{Value, json};

/// The example world's crate, which has a solid box for a shape.
const CRATE: &str = "Crate";

/// A flat world with a doorway: a door 0.9 m wide across x at the origin (`open_s` 0.5 s),
/// a wall on each side of it, a character (Scout) 1.5 m before it and an item (Brass key) 5 m
/// away. Built with commands, as an agent would.
fn doorway(door: Value) -> Session {
    let mut s = Session::new(World::new("Doors", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    );
    let mut component = json!({"type": "door", "open_s": 0.5});
    component
        .as_object_mut()
        .unwrap()
        .extend(door.as_object().unwrap().clone());
    // The key, when the door has one, is named once the item exists (below).
    let key = component.as_object_mut().unwrap().remove("key");
    run(
        "entity.add",
        json!({"name": "Door", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]}, component]}),
    );
    for (name, x) in [("WallL", -3.45), ("WallR", 3.45)] {
        run(
            "entity.add",
            json!({"name": name, "at": [x, 0], "components": [
                {"type": "shape", "kind": "box", "size": [6.0, 3.0, 0.3]}]}),
        );
    }
    run(
        "entity.add",
        json!({"name": "Scout", "at": [0, -1.5], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Brass key", "at": [5, 5], "components": [{"type": "item"}]}),
    );
    if let Some(key) = key {
        run("door.set", json!({"entity": "Door", "key": key}));
    }
    s
}

/// The `door` component of the entity as the session's current world has it.
fn door_of(s: &Session, name: &str) -> Value {
    let world = s.current_world();
    let id = world.find(name).unwrap();
    let entity = world.entity(id).unwrap();
    let component = entity.door().unwrap();
    json!({
        "open": component.open,
        "locked": component.locked,
        "open_s": component.open_s,
        "swing_deg": component.swing_deg,
        "hinge": component.hinge.name(),
        "key": component.key.map(|id| id.0),
    })
}

/// The names of the events of a `sim.step`'s answer.
fn events(step: &Value) -> Vec<&str> {
    step["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect()
}

#[test]
fn door_add_set_and_remove_edit_the_document_as_undo_steps() {
    let mut s = example();
    let r = s
        .run("door.add", &json!({"entity": CRATE, "open_s": 0.6}))
        .unwrap();
    assert_eq!(
        r,
        json!({"entity": 1, "door": {"open": false, "locked": false, "open_s": 0.6,
            "swing_deg": 90.0, "hinge": "left", "key": null, "close_after_s": null}})
    );
    let got = s.run("entity.get", &json!({"id": CRATE})).unwrap();
    assert!(
        got["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["type"] == "door"),
        "{got}"
    );
    assert_eq!(undo_depth(&s), 1);
    let r = s
        .run(
            "door.set",
            &json!({"entity": CRATE, "swing_deg": -90, "hinge": "right"}),
        )
        .unwrap();
    assert_eq!(r["door"]["swing_deg"], json!(-90.0));
    assert_eq!(r["door"]["hinge"], json!("right"));
    // A field left out keeps its value.
    assert_eq!(r["door"]["open_s"], json!(0.6));
    assert_eq!(undo_depth(&s), 2);
    // One undo step takes the whole set off.
    s.undo().unwrap();
    assert_eq!(door_of(&s, CRATE)["swing_deg"], json!(90.0));
    let r = s.run("door.remove", &json!({"entity": CRATE})).unwrap();
    assert_eq!(r, json!({"entity": 1, "removed": true}));
    assert!(
        s.current_world()
            .entity(gamecraft_world::EntityId(1))
            .unwrap()
            .door()
            .is_none()
    );
    s.undo().unwrap();
    assert!(
        s.current_world()
            .entity(gamecraft_world::EntityId(1))
            .unwrap()
            .door()
            .is_some()
    );
}

#[test]
fn door_add_is_refused_naming_the_entity_and_why() {
    let mut s = example();
    // An entity without a solid box shape cannot be a door.
    refuse(
        &mut s,
        "door.add",
        json!({"entity": "Scout"}),
        &["`entity`", "Scout", "`shape`"],
    );
    // Not an entity of the world.
    refuse(
        &mut s,
        "door.add",
        json!({"entity": "Nobody"}),
        &["`entity`", "Nobody"],
    );
    // Not given.
    refuse(&mut s, "door.add", json!({}), &["`entity`"]);
    // Hostile numbers name the field and the nearest valid value.
    refuse(
        &mut s,
        "door.add",
        json!({"entity": CRATE, "open_s": 0.0}),
        &["open_s"],
    );
    refuse(
        &mut s,
        "door.add",
        json!({"entity": CRATE, "swing_deg": 0}),
        &["swing_deg"],
    );
    refuse(
        &mut s,
        "door.add",
        json!({"entity": CRATE, "key": "Scout"}),
        &["key"],
    );
    // Setting a door the entity has not.
    refuse(
        &mut s,
        "door.set",
        json!({"entity": CRATE}),
        &["`entity`", "door.add"],
    );
}

#[test]
fn door_open_close_lock_and_unlock_edit_the_document() {
    let mut s = example();
    s.run("door.add", &json!({"entity": CRATE})).unwrap();
    let r = s.run("door.open", &json!({"entity": CRATE})).unwrap();
    assert_eq!(r, json!({"entity": 1, "open": true, "locked": false}));
    assert_eq!(door_of(&s, CRATE)["open"], json!(true));
    // Open again: nothing, and no undo step.
    let depth = undo_depth(&s);
    s.run("door.open", &json!({"entity": CRATE})).unwrap();
    assert_eq!(undo_depth(&s), depth);
    let r = s.run("door.close", &json!({"entity": CRATE})).unwrap();
    assert_eq!(r, json!({"entity": 1, "open": false, "locked": false}));
    assert_eq!(door_of(&s, CRATE)["open"], json!(false));
    let r = s.run("door.lock", &json!({"entity": CRATE})).unwrap();
    assert_eq!(r, json!({"entity": 1, "open": false, "locked": true}));
    // A locked door does not open, even for the game master, until it is unlocked.
    refuse(
        &mut s,
        "door.open",
        json!({"entity": CRATE}),
        &["`entity`", "locked", "door.unlock"],
    );
    let r = s.run("door.unlock", &json!({"entity": CRATE})).unwrap();
    assert_eq!(r, json!({"entity": 1, "open": false, "locked": false}));
    s.run("door.open", &json!({"entity": CRATE})).unwrap();
    assert_eq!(door_of(&s, CRATE)["open"], json!(true));
    // No door by that name.
    refuse(
        &mut s,
        "door.open",
        json!({"entity": "Scout"}),
        &["`entity`", "Scout", "door.add"],
    );
    refuse(
        &mut s,
        "door.inspect",
        json!({"entity": CRATE}),
        &["sim.start"],
    );
}

#[test]
fn door_open_and_close_swing_the_panel_and_raise_their_events_while_playing() {
    let mut s = doorway(json!({}));
    s.run("sim.start", &json!({})).unwrap();
    let r = s.run("door.open", &json!({"entity": "Door"})).unwrap();
    assert_eq!(r, json!({"entity": 1, "open": true, "locked": false}));
    // The document is untouched while the world plays.
    assert!(
        !s.document()
            .entity(gamecraft_world::EntityId(1))
            .unwrap()
            .door()
            .unwrap()
            .open
    );
    let state = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(state["on_the_way"], json!(true));
    assert_eq!(state["angle_deg"], json!(0.0));
    let step = s.run("sim.step", &json!({"seconds": 0.25})).unwrap();
    assert!(events(&step).is_empty(), "{step}");
    let state = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(state["on_the_way"], json!(true));
    let halfway = state["angle_deg"].as_f64().unwrap();
    assert!(halfway > 40.0 && halfway < 50.0, "{state}");
    let step = s.run("sim.step", &json!({"seconds": 0.5})).unwrap();
    assert_eq!(events(&step), vec!["door_opened"]);
    assert_eq!(step["events"][0]["who"], Value::Null);
    assert_eq!(step["events"][0]["target"], json!(1));
    let state = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(state["open"], json!(true));
    assert_eq!(state["on_the_way"], json!(false));
    assert_eq!(state["angle_deg"], json!(90.0));
    assert_eq!(state["held_by"], Value::Null);
    // The panel's entity has turned with it in the running world, not in the document.
    let turned = s
        .current_world()
        .entity(gamecraft_world::EntityId(1))
        .unwrap()
        .rotation_y_deg;
    assert_eq!(turned, 90.0);
    assert_eq!(
        s.document()
            .entity(gamecraft_world::EntityId(1))
            .unwrap()
            .rotation_y_deg,
        0.0
    );
    // `sim.state` lists it.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["doors"][0]["entity"], json!(1));
    assert_eq!(state["doors"][0]["angle_deg"], json!(90.0));
    // And back.
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    let step = s.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    assert_eq!(events(&step), vec!["door_closed"]);
    let state = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(state["open"], json!(false));
    assert_eq!(state["angle_deg"], json!(0.0));
}

#[test]
fn a_locked_door_is_refused_without_the_key_and_a_try_is_heard() {
    let mut s = doorway(json!({"locked": true, "key": 5}));
    s.run("sim.start", &json!({})).unwrap();
    // The character tries: refused, and the triggers hear of it.
    refuse(
        &mut s,
        "door.open",
        json!({"entity": "Door", "who": "Scout"}),
        &[
            "`entity`",
            "Door",
            "locked",
            "`who`",
            "Scout",
            "item 5",
            "door.unlock",
        ],
    );
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    assert_eq!(events(&step), vec!["door_locked_refused"]);
    assert_eq!(step["events"][0]["who"], json!(4));
    assert_eq!(step["events"][0]["target"], json!(1));
    // The game master neither.
    refuse(
        &mut s,
        "door.open",
        json!({"entity": "Door"}),
        &["`entity`", "Door", "locked", "item 5"],
    );
    // Unlocked, the character opens it and the event names it.
    s.run("door.unlock", &json!({"entity": "Door"})).unwrap();
    s.run("door.open", &json!({"entity": "Door", "who": "Scout"}))
        .unwrap();
    let step = s.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    assert_eq!(events(&step), vec!["door_opened"]);
    assert_eq!(step["events"][0]["who"], json!(4));
}

#[test]
fn door_open_names_who_when_out_of_reach_or_no_character() {
    let mut s = doorway(json!({}));
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "door.open",
        json!({"entity": "Door", "who": "Brass key"}),
        &["`who`", "Brass key", "not a character"],
    );
    refuse(
        &mut s,
        "door.open",
        json!({"entity": "Door", "who": "Nobody"}),
        &["`who`", "Nobody"],
    );
    s.run("entity.set", &json!({"id": "Scout", "at": [0, -4.5]}))
        .unwrap();
    refuse(
        &mut s,
        "door.open",
        json!({"entity": "Door", "who": "Scout"}),
        &["`who`", "Scout", "reach"],
    );
    // The game master needs nobody near.
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
}

#[test]
fn a_door_never_closes_on_a_character() {
    // Scout stands in the doorway of a door that stands open from the start.
    let mut s = doorway(json!({"open": true}));
    s.run("entity.set", &json!({"id": "Scout", "at": [0, 0]}))
        .unwrap();
    refuse(
        &mut s,
        "door.close",
        json!({"entity": "Door"}),
        &["`entity`", "Door", "Scout", "never closes"],
    );
    // Also while the world plays.
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "door.close",
        json!({"entity": "Door"}),
        &["`entity`", "Door", "Scout", "never closes"],
    );
    // Out of the doorway: it closes.
    s.run("entity.set", &json!({"id": "Scout", "at": [0, -3]}))
        .unwrap();
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    let step = s.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    assert_eq!(events(&step), vec!["door_closed"]);
}

#[test]
fn triggers_hear_the_door_events_with_who_and_target() {
    let mut s = doorway(json!({}));
    s.run("var.set", &json!({"name": "tries", "value": 0}))
        .unwrap();
    for (id, when) in [
        ("opened", json!({"event": "door_opened", "target": "Door"})),
        ("closed", json!({"event": "door_closed"})),
        ("refused", json!({"event": "door_locked_refused"})),
    ] {
        s.run(
            "trigger.add",
            &json!({"id": id, "when": when, "do": [
                {"command": "message.show", "params": {"text": id}}]}),
        )
        .unwrap();
    }
    // A door with a key, locked: the character's try is heard and the trigger acts on `$who`.
    s.run(
        "trigger.add",
        &json!({"id": "nag", "when": {"event": "door_locked_refused", "target": 1}, "do": [
            {"command": "message.show", "params": {"text": "locked", "to": "$who"}}]}),
    )
    .unwrap();
    s.run("door.set", &json!({"entity": "Door", "key": "Brass key"}))
        .unwrap();
    s.run("door.lock", &json!({"entity": "Door"})).unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let e = s
        .run("door.open", &json!({"entity": "Door", "who": "Scout"}))
        .unwrap_err();
    assert!(e.to_string().contains("locked"), "{e}");
    let step = s.run("sim.step", &json!({"ticks": 1})).unwrap();
    assert_eq!(events(&step), vec!["door_locked_refused"]);
    let fired: Vec<&str> = step["fired"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    let mut sorted = fired.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, vec!["nag", "refused"]);
    let state = s.run("sim.state", &json!({})).unwrap();
    let mut texts: Vec<&str> = state["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    texts.sort_unstable();
    assert_eq!(texts, vec!["locked", "refused"]);
    // The second message is Scout's alone.
    let nag = state["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["text"] == "locked")
        .unwrap();
    assert_eq!(nag["recipients"], json!([4]));
    // Unlocked and opened by the character: `door_opened`, with `who`.
    s.run("door.unlock", &json!({"entity": "Door"})).unwrap();
    s.run("door.open", &json!({"entity": "Door", "who": "Scout"}))
        .unwrap();
    let step = s.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    assert_eq!(events(&step), vec!["door_opened"]);
    assert_eq!(step["fired"][0]["trigger"], json!("opened"));
    // `door.open` and `door.close` are commands a trigger can run: the door is closed first.
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    s.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "shut", "when": {"event": "door_opened"}, "do": [
            {"command": "door.close", "params": {"entity": "$target"}}]}),
    )
    .unwrap();
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    let step = s.run("sim.step", &json!({"seconds": 2.0})).unwrap();
    assert_eq!(events(&step), vec!["door_opened", "door_closed"]);
    let state = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(state["open"], json!(false));
}

#[test]
fn a_path_goes_through_an_unlocked_door_and_round_a_locked_one() {
    let mut s = doorway(json!({}));
    // Through the door, 3 m; round the 6 m walls of the doorway would be 14. Both places are
    // asked for east of the doorway: the tile border lies at x = 0, and a way over a border is
    // costed to the middle of what the search may cross there, 30 m off on a 32 m tile.
    let (from, to) = (json!([0.5, 1.5]), json!([0.5, -1.5]));
    let path = s.run("nav.path", &json!({"from": from, "to": to})).unwrap();
    assert_eq!(path["ok"], json!(true), "{path}");
    let kinds: Vec<&str> = path["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, vec!["door"], "{path}");
    assert_eq!(path["links"][0]["entity"], json!(1));
    assert!(path["length_m"].as_f64().unwrap() < 4.0, "{path}");
    // Locked: the door is no way, and the path goes round.
    s.run("door.lock", &json!({"entity": "Door"})).unwrap();
    let path = s.run("nav.path", &json!({"from": from, "to": to})).unwrap();
    assert_eq!(path["ok"], json!(true), "{path}");
    assert!(
        path["links"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["kind"] != "door"),
        "{path}"
    );
    assert!(path["length_m"].as_f64().unwrap() > 10.0, "{path}");
    // Unlocked again.
    s.run("door.unlock", &json!({"entity": "Door"})).unwrap();
    let path = s.run("nav.path", &json!({"from": from, "to": to})).unwrap();
    assert_eq!(path["links"][0]["kind"], json!("door"));
    // And the way back, from behind the door.
    let back = s.run("nav.path", &json!({"from": to, "to": from})).unwrap();
    assert_eq!(back["links"][0]["kind"], json!("door"), "{back}");
    assert!(back["length_m"].as_f64().unwrap() < 4.0, "{back}");
    // The mesh counts the door's two links, and a world without doors counts as before.
    let info = s.run("nav.info", &json!({})).unwrap();
    assert_eq!(info["links"]["door"], json!(2), "{info}");
    let info = example().run("nav.info", &json!({})).unwrap();
    assert!(info["links"].get("door").is_none(), "{info}");
    // A patrol is planned the same way.
    s.run(
        "entity.add",
        &json!({"name": "Walker", "at": [0.5, 1.5], "components": [
            {"type": "character"}, {"type": "behaviour", "path": "nav"}]}),
    )
    .unwrap();
    s.run("door.lock", &json!({"entity": "Door"})).unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let order = s
        .run(
            "gm.order",
            &json!({"entity": "Walker", "order": "move", "point": [0.5, -1.5], "path": "nav"}),
        )
        .unwrap();
    assert!(
        order["ordered"][0]["walk"]["length_m"].as_f64().unwrap() > 10.0,
        "{order}"
    );
    s.run("door.unlock", &json!({"entity": "Door"})).unwrap();
    let order = s
        .run(
            "gm.order",
            &json!({"entity": "Walker", "order": "move", "point": [0.5, -1.5], "path": "nav"}),
        )
        .unwrap();
    assert!(
        order["ordered"][0]["walk"]["length_m"].as_f64().unwrap() < 4.0,
        "{order}"
    );
}

#[test]
fn component_list_documents_the_door() {
    let mut s = example();
    let r = s.run("component.list", &json!({})).unwrap();
    let door = r["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "door")
        .unwrap();
    let names: Vec<&str> = door["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "open",
            "locked",
            "open_s",
            "close_after_s",
            "swing_deg",
            "hinge",
            "key"
        ]
    );
}

/// The character `name` gets the Brass key (item 5 of `doorway`) in a pocket it holds.
fn give_key(s: &mut Session, name: &str) {
    s.run(
        "entity.set_component",
        &json!({"id": name, "component": {"type": "container", "slots": [
            {"name": "hands", "items": [5]}]}}),
    )
    .unwrap();
}

/// Steps `seconds` at a time, at most `rounds` rounds, and hands out every event of the
/// door (`[tick, event, who]`) in order, with the last step's answer.
fn step_until(
    s: &mut Session,
    seconds: f64,
    rounds: usize,
    stop: impl Fn(&Value) -> bool,
) -> (Vec<(u64, String, Value)>, Value) {
    let mut seen = Vec::new();
    let mut last = json!({});
    for _ in 0..rounds {
        last = s.run("sim.step", &json!({"seconds": seconds})).unwrap();
        for e in last["events"].as_array().unwrap() {
            let event = e["event"].as_str().unwrap();
            if event.starts_with("door_") {
                seen.push((
                    e["tick"].as_u64().unwrap(),
                    event.to_owned(),
                    e["who"].clone(),
                ));
            }
        }
        if stop(&last) {
            break;
        }
    }
    (seen, last)
}

/// The events of one kind, as ticks.
fn ticks_of(seen: &[(u64, String, Value)], event: &str) -> Vec<u64> {
    seen.iter()
        .filter(|(_, e, _)| e == event)
        .map(|(t, _, _)| *t)
        .collect()
}

#[test]
fn a_key_holder_unlocks_a_locked_door_as_it_opens_it() {
    let mut s = doorway(json!({"locked": true, "key": 5}));
    give_key(&mut s, "Scout");
    s.run("sim.start", &json!({})).unwrap();
    // `door.open` with the key holder: the door is unlocked from now on, and both events
    // name it, the unlock first.
    let r = s
        .run("door.open", &json!({"entity": "Door", "who": "Scout"}))
        .unwrap();
    assert_eq!(r, json!({"entity": 1, "open": true, "locked": false}));
    let (seen, _) = step_until(&mut s, 0.25, 6, |step| {
        events(step).contains(&"door_opened")
    });
    let names: Vec<&str> = seen.iter().map(|(_, e, _)| e.as_str()).collect();
    assert_eq!(names, vec!["door_unlocked", "door_opened"], "{seen:?}");
    assert!(seen.iter().all(|(_, _, who)| who == &json!(4)), "{seen:?}");
    let state = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(state["locked"], json!(false));
    // Unlocked for everybody from now on: the game master opens and closes it.
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    let r = s.run("door.open", &json!({"entity": "Door"})).unwrap();
    assert_eq!(r, json!({"entity": 1, "open": true, "locked": false}));
}

#[test]
fn a_key_holder_on_its_way_unlocks_the_door_and_a_trigger_hears_it() {
    let mut s = doorway(json!({"locked": true, "key": 5}));
    give_key(&mut s, "Scout");
    s.run(
        "entity.set_component",
        &json!({"id": "Scout", "component": {"type": "behaviour", "path": "nav"}}),
    )
    .unwrap();
    s.run(
        "trigger.add",
        &json!({"id": "unlocked", "when": {"event": "door_unlocked", "target": 1}, "do": [
            {"command": "message.show", "params": {"text": "unlocked", "to": "$who"}}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    // The way is planned through the locked door, as if it were open: Scout holds the key.
    let order = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [0.5, 1.5], "path": "nav"}),
        )
        .unwrap();
    let walk = &order["ordered"][0]["walk"];
    assert!(
        walk["length_m"].as_f64().unwrap() < 4.0,
        "not planned through the locked door: {order}"
    );
    // At the door it unlocks it and opens it; the trigger heard the unlock.
    let (seen, _) = step_until(&mut s, 0.5, 12, |step| {
        events(step).contains(&"door_opened")
    });
    let unlocked = ticks_of(&seen, "door_unlocked");
    let opened = ticks_of(&seen, "door_opened");
    assert_eq!(unlocked.len(), 1, "{seen:?}");
    assert_eq!(opened, vec![unlocked[0] + 29], "{seen:?}");
    assert!(
        ticks_of(&seen, "door_locked_refused").is_empty(),
        "{seen:?}"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    let message = state["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["text"] == "unlocked")
        .expect("the trigger's message");
    assert_eq!(message["recipients"], json!([4]));
    // Through, and the door is unlocked for everybody from now on.
    step_until(&mut s, 1.0, 6, |step| {
        step["characters"][0]["position"][2].as_f64().unwrap() > 1.0
    });
    let state = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(state["locked"], json!(false), "{state}");
    assert_eq!(state["open"], json!(true), "{state}");
    // Without the key the same order goes round the door.
    s.run(
        "entity.set_component",
        &json!({"id": "Scout", "component": {"type": "container", "slots": [
            {"name": "hands"}]}}),
    )
    .unwrap();
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    s.run("door.lock", &json!({"entity": "Door"})).unwrap();
    step_until(&mut s, 0.5, 4, |step| events(step).contains(&"door_closed"));
    let order = s
        .run(
            "gm.order",
            &json!({"entity": "Scout", "order": "move", "point": [0.5, -1.5], "path": "nav"}),
        )
        .unwrap();
    assert!(
        order["ordered"][0]["walk"]["length_m"].as_f64().unwrap() > 10.0,
        "{order}"
    );
}

#[test]
fn a_door_with_close_after_s_closes_by_itself_and_shows_its_countdown() {
    let mut s = doorway(json!({"close_after_s": 2}));
    // The answers of the door commands show the time, and `null` takes it off again.
    let r = s
        .run("door.set", &json!({"entity": "Door", "close_after_s": 3}))
        .unwrap();
    assert_eq!(r["door"]["close_after_s"], json!(3.0));
    s.run("door.set", &json!({"entity": "Door", "close_after_s": 2}))
        .unwrap();
    refuse(
        &mut s,
        "door.set",
        json!({"entity": "Door", "close_after_s": 0}),
        &["door.close_after_s", "0.05", "3600"],
    );
    s.run("sim.start", &json!({})).unwrap();
    let r = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(r["close_after_s"], json!(2.0));
    assert_eq!(r["closes_in_s"], json!(null));
    assert_eq!(r["closes_by"], json!(null));
    s.run("door.open", &json!({"entity": "Door", "who": "Scout"}))
        .unwrap();
    // Open after the swing: the countdown runs from there, and shows in the state.
    let (_, step) = step_until(&mut s, 0.5, 3, |step| events(step).contains(&"door_opened"));
    let tick = step["tick"].as_u64().unwrap();
    let r = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    let left = r["closes_in_s"].as_f64().unwrap();
    assert!((1.9..=2.0).contains(&left), "{r}");
    assert_eq!(r["open"], json!(true));
    let state = s.run("sim.state", &json!({"hash": false})).unwrap();
    assert_eq!(state["doors"][0], r, "{state}");
    // Two seconds on, to the tick: closed by itself (nobody asked). Open at `tick`, due
    // 120 ticks later, the swing back takes the 30 ticks of `open_s` after the tick it was
    // due: `door_closed` 150 ticks after `door_opened`.
    let (seen, _) = step_until(&mut s, 0.5, 6, |step| events(step).contains(&"door_closed"));
    assert_eq!(ticks_of(&seen, "door_closed"), vec![tick + 150], "{seen:?}");
    assert_eq!(seen[0].2, json!(null), "{seen:?}");
    let r = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(r["open"], json!(false));
    assert_eq!(r["closes_in_s"], json!(null));
    assert_eq!(r["closes_by"], json!(null));
    assert_eq!(r["angle_deg"], json!(0.0));
    // `null` takes the time off: the door stays open for good.
    let r = s
        .run(
            "door.set",
            &json!({"entity": "Door", "close_after_s": null}),
        )
        .unwrap();
    assert_eq!(r["door"]["close_after_s"], json!(null));
    s.run("door.open", &json!({"entity": "Door", "who": "Scout"}))
        .unwrap();
    let (seen, _) = step_until(&mut s, 1.0, 8, |_| false);
    assert_eq!(ticks_of(&seen, "door_opened").len(), 1, "{seen:?}");
    assert!(ticks_of(&seen, "door_closed").is_empty(), "{seen:?}");
}

#[test]
fn a_behaviour_with_close_behind_closes_the_door_behind_it() {
    let mut s = doorway(json!({}));
    s.run(
        "entity.add",
        &json!({"name": "Walker", "at": [0.5, 1.5], "components": [
            {"type": "character"},
            {"type": "behaviour", "mode": "patrol", "route": [[3.0, -1.5]], "path": "nav", "close_behind": true}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let walker = s.current_world().find("Walker").unwrap().0;
    // Once it asked for the door, the door says who will close it; closed behind it.
    let mut said = false;
    let mut seen: Vec<(u64, String, Value)> = Vec::new();
    for _ in 0..14 {
        let step = s.run("sim.step", &json!({"seconds": 0.5})).unwrap();
        for e in step["events"].as_array().unwrap() {
            seen.push((
                e["tick"].as_u64().unwrap(),
                e["event"].as_str().unwrap().to_owned(),
                e["who"].clone(),
            ));
        }
        let r = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
        said |= r["closes_by"] == json!(walker);
        if events(&step).contains(&"door_closed") {
            break;
        }
    }
    assert!(said, "the door never said who would close it");
    let opened = ticks_of(&seen, "door_opened");
    let closed = ticks_of(&seen, "door_closed");
    assert_eq!(opened.len(), 1, "{seen:?}");
    assert_eq!(closed.len(), 1, "{seen:?}");
    // Never before the door stood open, and 29 ticks of closing at the soonest after the
    // walker was through and clear.
    assert!(closed[0] >= opened[0] + 29, "{seen:?}");
    assert_eq!(seen[1].2, json!(walker), "{seen:?}");
    let r = s.run("door.inspect", &json!({"entity": "Door"})).unwrap();
    assert_eq!(r["open"], json!(false));
    assert_eq!(r["closes_by"], json!(null));
    assert_eq!(r["closes_in_s"], json!(null));
    // Walker stands well beyond the doorway, on its way to its point.
    let state = s.run("sim.state", &json!({"hash": false})).unwrap();
    let z: f64 = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(walker))
        .and_then(|c| c["position"][2].as_f64())
        .unwrap();
    assert!(z < -1.0, "{state}");
    // The component list documents the habit, and `entity.get` shows it when set only.
    let r = s.run("component.list", &json!({})).unwrap();
    let behaviour = r["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "behaviour")
        .unwrap();
    assert!(
        behaviour["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "close_behind"),
        "{behaviour}"
    );
}
