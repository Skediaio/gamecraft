//! Glows through the commands: `entity.add`, `entity.set_component` and `entity.get` keep a
//! glow and its defaults; the file carries it; every hostile field is refused, naming it; and
//! a glow takes no part in the simulation: a ray and a line of sight pass through it, and a
//! character walks the same over it (the state hash is the hash of the world's text, so a
//! glow moves it as a decal does; a world without glows keeps every pinned hash).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::refuse;
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{Component, Glow, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 256 m square, 2 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// A lit window 1.2 m by 0.8 m, warm orange, seen from both sides: every field set, but no
/// room behind it (that is `room()`).
fn window() -> Value {
    json!({
        "type": "glow",
        "size_m": [1.2, 0.8],
        "color": [1.0, 0.5, 0.25],
        "strength": 4.0,
        "two_sided": true,
    })
}

/// The same window with a room 3 m deep behind it, varied by seed 2.
fn room() -> Value {
    let mut c = window();
    c["interior"] = json!({"depth_m": 3.0, "seed": 2});
    c
}

/// A grey wall 4 m wide, 3 m tall and 1 m thick at (10, 0, 5), solid: its south face is
/// z = 5.5.
fn wall() -> Value {
    json!({"name": "Wall", "position": [10.0, 0.0, 5.0], "components": [{"type": "shape", "kind": "box", "size": [4.0, 3.0, 1.0], "color": [0.5, 0.5, 0.5], "solid": true}]})
}

fn components_of(text: &str, name: &str) -> Value {
    let doc: Value = serde_json::from_str(text).unwrap();
    let e = doc["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == json!(name))
        .unwrap_or_else(|| panic!("{name} in {text}"));
    e["components"].clone()
}

#[test]
fn a_glow_is_added_read_back_changed_and_kept_by_the_file() {
    let mut s = flat();
    s.run("entity.add", &wall()).unwrap();
    // On the wall's south face, 1.5 m up, turned to face south (+Z): a yaw of 180.
    let added = s
        .run(
            "entity.add",
            &json!({"name": "Window", "position": [10.0, 1.5, 5.51], "rotation_y_deg": 180.0, "components": [window()]}),
        )
        .unwrap();
    let id = added["id"].as_u64().unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"][0], window(), "{e}");
    assert_eq!(e["position"], json!([10.0, 1.5, 5.51]));
    assert_eq!(e["rotation_y_deg"], json!(180.0));
    // The file keeps every field that is not a default; the wall's component is as before.
    let text = s.document().to_json().unwrap();
    assert_eq!(components_of(&text, "Window"), json!([window()]));
    assert_eq!(components_of(&text, "Wall")[0], wall()["components"][0]);
    // Save and reload: the same world, glow included.
    let reloaded = World::from_json(&text).unwrap();
    assert_eq!(&reloaded, s.document());
    let mut again = Session::new(reloaded);
    assert_eq!(
        again.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        window()
    );
    // Changed in place: the new component as a whole, with its defaults, one glow on the
    // entity.
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "glow", "strength": 12.0}}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(
        e["components"][0],
        json!({"type": "glow", "strength": 12.0}),
        "{e}"
    );
    assert_eq!(e["components"].as_array().unwrap().len(), 1);
    assert_eq!(
        s.document()
            .entity(gamecraft_world::EntityId(id))
            .unwrap()
            .glow(),
        Some(&Glow::new([1.0, 1.0], [1.0, 0.85, 0.6], 12.0))
    );
    // Found by its component type; removed by it, with undo.
    let found = s.run("entity.find", &json!({"component": "glow"})).unwrap();
    assert_eq!(found["total"], 1, "{found}");
    assert_eq!(found["entities"][0]["id"], id);
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "glow"}),
    )
    .unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"],
        json!([])
    );
    s.undo().unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        json!({"type": "glow", "strength": 12.0})
    );
    // Taking it off again, when there is none, is refused naming the type.
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "glow"}),
    )
    .unwrap();
    let e = s
        .run(
            "entity.remove_component",
            &json!({"id": id, "type": "glow"}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("entity.remove_component: ") && e.contains("`glow`"),
        "{e}"
    );
}

#[test]
fn component_list_describes_the_glow_and_its_example_is_accepted() {
    let mut s = flat();
    let list = s.run("component.list", &json!({})).unwrap();
    let kind = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == json!("glow"))
        .unwrap();
    // The example as the engine writes it back.
    let written: Component = serde_json::from_value(kind["example"].clone()).unwrap();
    assert_eq!(serde_json::to_value(written).unwrap(), window());
    let fields = kind["fields"].as_array().unwrap();
    let names: Vec<&str> = fields.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        ["size_m", "color", "strength", "two_sided", "interior"]
    );
    // Every field is left out at its default, so there is no default to show; the doc of each
    // says what it is.
    for f in fields {
        let name = f["name"].as_str().unwrap();
        let doc = f["doc"].as_str().unwrap();
        assert!(doc.contains("Default "), "{name}: {doc}");
        assert_eq!(f["default"], Value::Null, "{name}");
    }
    // The room behind the pane has its own example, so that the first stays a plain pane: it
    // is accepted as it is, and read back as the engine writes it.
    let room = json!({
        "type": "glow",
        "size_m": [1.2, 1.5],
        "strength": 4.0,
        "interior": {"depth_m": 5.0, "seed": 7},
    });
    assert_eq!(
        kind["examples"],
        json!([{"type": "glow", "size_m": [1.2, 1.5], "strength": 4, "interior": {"depth_m": 5, "seed": 7}}]),
        "{}",
        kind["examples"]
    );
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Room", "position": [0.0, 0.0, 0.0], "components": [kind["examples"][0].clone()]}),
        )
        .unwrap()["id"]
        .clone();
    let r = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(r["components"][0], room, "{r}");
    // The minimal component and the example are accepted by entity.add, as they are.
    let minimal = s
        .run(
            "entity.add",
            &json!({"name": "Pane", "position": [0.0, 0.0, 0.0], "components": [{"type": "glow"}]}),
        )
        .unwrap()["id"]
        .clone();
    let r = s.run("entity.get", &json!({"id": minimal})).unwrap();
    assert_eq!(r["components"][0], json!({"type": "glow"}), "{r}");
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Window", "position": [0.0, 0.0, 0.0], "components": [kind["example"].clone()]}),
        )
        .unwrap()["id"]
        .clone();
    let r = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(r["components"][0], window(), "{r}");
    // The glow is one of the component types a command names.
    assert!(
        kind["summary"]
            .as_str()
            .unwrap()
            .contains("collides with nothing")
    );
}

#[test]
fn every_hostile_glow_is_refused_by_its_field_and_changes_nothing() {
    let mut s = flat();
    let pane = |extra: Value| {
        let mut c = json!({"type": "glow"});
        for (k, v) in extra.as_object().unwrap() {
            c[k] = v.clone();
        }
        json!({"name": "Bad", "position": [0.0, 0.0, 0.0], "components": [c]})
    };
    for (extra, needles) in [
        (json!({"size_m": [0.0, 1.0]}), &["glow.size_m[0]"][..]),
        (
            json!({"size_m": [1.0, 1001.0]}),
            &["glow.size_m[1]", "to 1000"][..],
        ),
        (
            json!({"size_m": [1.0, -0.5]}),
            &["glow.size_m[1]", "from 0.01"][..],
        ),
        (json!({"color": [0.0, 2.0, 0.0]}), &["glow.color[1]"][..]),
        (json!({"color": [0.0, 0.0, -0.1]}), &["glow.color[2]"][..]),
        (
            json!({"strength": 1001.0}),
            &["glow.strength", "to 1000"][..],
        ),
        (
            json!({"strength": -1.0}),
            &["glow.strength", "from 0 to 1000"][..],
        ),
        (
            json!({"strength": "bright"}),
            &["components[0]", "(glow)", "`strength`", "invalid type"][..],
        ),
        (
            json!({"two_sided": "yes"}),
            &["components[0]", "(glow)", "`two_sided`", "invalid type"][..],
        ),
        (
            json!({"image": "decals/poster.png"}),
            &["components[0]", "(glow)", "unknown field"][..],
        ),
        (
            json!({"normal": [0.0, 0.0, 1.0]}),
            &["components[0]", "(glow)", "unknown field"][..],
        ),
        (json!({"size_m": [1.0]}), &["components[0]", "(glow)"][..]),
        (
            json!({"interior": {"depth_m": 0.0, "seed": 1}}),
            &["glow.interior.depth_m", "from 0.1 to 100"][..],
        ),
        (
            json!({"interior": {"depth_m": 100.5}}),
            &["glow.interior.depth_m", "to 100"][..],
        ),
        (
            json!({"interior": {"depth_m": "deep"}}),
            &["components[0]", "(glow)", "`interior`", "invalid type"][..],
        ),
        (
            json!({"interior": {"seed": -1}}),
            &["components[0]", "(glow)", "`interior`", "invalid value"][..],
        ),
        (
            json!({"interior": {"lamp": true}}),
            &[
                "components[0]",
                "(glow)",
                "unknown field",
                "`depth_m`",
                "`seed`",
            ][..],
        ),
        (
            json!({"interior": 4.0}),
            &["components[0]", "(glow)", "`interior`", "invalid type"][..],
        ),
    ] {
        refuse(&mut s, "entity.add", pane(extra), needles);
    }
    // The same checks on a component set later, and nothing changes.
    s.run("entity.add", &wall()).unwrap();
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": "Wall", "component": {"type": "glow", "size_m": [2.0, 1.0], "strength": -3.0}}),
        &["glow.strength", "from 0 to 1000"][..],
    );
    // An unknown component type near `glow` is refused with the nearest type.
    let e = s
        .run(
            "entity.set_component",
            &json!({"id": "Wall", "component": {"type": "glows"}}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("did you mean `glow`?"), "{e}");
}

#[test]
fn a_room_behind_a_glow_is_kept_by_the_commands_and_the_file_and_changes_no_ray() {
    let mut s = flat();
    s.run("entity.add", &wall()).unwrap();
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Room", "position": [10.0, 1.5, 5.51], "rotation_y_deg": 180.0, "components": [room()]}),
        )
        .unwrap()["id"]
        .clone();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"][0], room(), "{e}");
    // The file keeps what is not a default, the room's own defaults left out: a room of the
    // default depth says only its seed, and the same world comes back from its text.
    assert_eq!(
        components_of(&s.document().to_json().unwrap(), "Room"),
        json!([room()])
    );
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "glow", "interior": {"seed": 3}}}),
    )
    .unwrap();
    let text = s.document().to_json().unwrap();
    assert_eq!(
        components_of(&text, "Room"),
        json!([{"type": "glow", "interior": {"seed": 3}}]),
        "{text}"
    );
    let reloaded = World::from_json(&text).unwrap();
    assert_eq!(
        reloaded
            .entity(gamecraft_world::EntityId(id.as_u64().unwrap()))
            .unwrap()
            .glow(),
        Some(&Glow::default().interior(4.0, 3))
    );
    // Replaced as a whole, as every component is, with undo.
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": window()}),
    )
    .unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        window()
    );
    s.undo().unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        json!({"type": "glow", "interior": {"seed": 3}})
    );
    // A ray from the south at the window reaches the wall behind it, as with a plain pane: the
    // room is not there for the simulation.
    let ray = json!({"origin": [10.0, 1.5, 10.5], "direction": [0.0, 0.0, -1.0]});
    let hit = s.run("query.raycast", &ray).unwrap();
    assert_eq!(hit["hit"], json!(true), "{hit}");
    assert_eq!(
        hit["entity"],
        s.run("entity.get", &json!({"id": "Wall"})).unwrap()["id"],
        "{hit}"
    );
}

#[test]
fn rays_and_sight_pass_through_a_glow_and_a_character_walks_over_it_as_if_it_were_not_there() {
    // The same wall with and without a lit window on its south face.
    let mut bare = flat();
    bare.run("entity.add", &wall()).unwrap();
    let mut with = flat();
    with.run("entity.add", &wall()).unwrap();
    with.run(
        "entity.add",
        &json!({"name": "Window", "position": [10.0, 1.5, 5.51], "rotation_y_deg": 180.0, "components": [window()]}),
    )
    .unwrap();
    let wall_id = bare.run("entity.get", &json!({"id": "Wall"})).unwrap()["id"].clone();
    // A ray from the south at the window reaches the wall behind it, at the wall's own face
    // (z = 5.5), in both worlds.
    let ray = json!({"origin": [10.0, 1.5, 10.5], "direction": [0.0, 0.0, -1.0]});
    let a = bare.run("query.raycast", &ray).unwrap();
    let b = with.run("query.raycast", &ray).unwrap();
    assert_eq!(a, b, "a glow changes no ray");
    assert_eq!(b["hit"], json!(true), "{b}");
    assert_eq!(b["entity"], wall_id, "{b}");
    assert!(
        (b["distance_m"].as_f64().unwrap() - 5.0).abs() < 1e-9,
        "{b}"
    );
    let sight = json!({"from": [10.0, 1.5, 8.0], "to": [10.0, 1.5, 0.0]});
    assert_eq!(
        bare.run("query.line_of_sight", &sight).unwrap(),
        with.run("query.line_of_sight", &sight).unwrap(),
        "a glow changes no line of sight"
    );
    // The simulation: the example world with a glow on the ground the Scout walks over and
    // one on the Scout itself (it follows the character), against the example world as it
    // is. The Scout walks the same, sees the same and meets the same events; the state hash
    // is the hash of the world's text too, so it differs by the glow, as it does by a decal.
    // A world without glows hashes as it did (the pinned hashes of `wasm-hash`).
    let mut plain = Session::new(example_world());
    let mut lit = Session::new(example_world());
    let scout = lit.run("entity.get", &json!({"id": "Scout"})).unwrap()["id"].clone();
    lit.run(
        "entity.add",
        &json!({"name": "Lamp", "position": [8.0, 0.0, 8.0], "components": [{"type": "glow", "size_m": [3.0, 3.0], "strength": 30.0}]}),
    )
    .unwrap();
    lit.run(
        "entity.set_component",
        &json!({"id": scout, "component": {"type": "glow", "size_m": [0.2, 0.2], "color": [1.0, 0.0, 0.0], "strength": 50.0, "two_sided": true}}),
    )
    .unwrap();
    let (a, b) = (&mut plain, &mut lit);
    a.run("sim.start", &Value::Null).unwrap();
    b.run("sim.start", &Value::Null).unwrap();
    let input = json!({"entity": "Scout", "forward": 1, "yaw_deg": 90});
    a.run("sim.input", &input).unwrap();
    b.run("sim.input", &input).unwrap();
    for _ in 0..4 {
        let sa = a.run("sim.step", &json!({"seconds": 1})).unwrap();
        let sb = b.run("sim.step", &json!({"seconds": 1})).unwrap();
        assert_ne!(sa["hash"], sb["hash"], "the glow is in the world's text");
        for (ca, cb) in sa["characters"]
            .as_array()
            .unwrap()
            .iter()
            .zip(sb["characters"].as_array().unwrap())
        {
            for what in ["id", "position", "velocity", "grounded", "health", "sees"] {
                assert_eq!(ca[what], cb[what], "{what}: {ca} against {cb}");
            }
        }
        assert_eq!(sa["events"], sb["events"]);
    }
}
