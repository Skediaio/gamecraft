//! Cables: the checks of the component, where its ends are in its entities' frames, and the
//! file format with and without cables.

use crate::limits::{CABLE_RADIUS_MAX_M, CABLE_RADIUS_MIN_M, CABLE_SAG_MAX_M};
use crate::tests::EXAMPLE_COMPACT;
use crate::{Cable, Component, EntityDraft, EntityId, Scale, World};
use serde_json::{Value, json};

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-9)
}

/// The example document with a third entity, `Line`, carrying `cable`.
fn document(cable: &str) -> Value {
    let mut v: Value = serde_json::from_str(EXAMPLE_COMPACT).unwrap();
    v["next_entity_id"] = json!(4);
    v["entities"].as_array_mut().unwrap().push(json!({
        "id": 3,
        "name": "Line",
        "position": [4.0, 0.0, -3.0],
        "components": [serde_json::from_str::<Value>(cable).unwrap()],
    }));
    v
}

fn world_with(cable: &str) -> World {
    World::from_value(document(cable)).unwrap()
}

/// The components of entity 3 (`Line`) as JSON.
fn components_of(w: &World) -> Value {
    serde_json::to_value(&w.entity(EntityId(3)).unwrap().components).unwrap()
}

/// A colour as the file writes it: `f32`, widened to the `f64` of JSON.
fn rgb(c: [f32; 3]) -> Value {
    Value::Array(c.iter().map(|&v| json!(f64::from(v))).collect())
}

#[test]
fn a_cable_is_read_from_a_file_and_written_back_with_its_defaults() {
    let w = world_with(
        r#"{"type": "cable", "from_entity": 1, "to_entity": 2, "from": [0, 7, 0], "to": [0, 7, 0],
            "sag_m": 1.5}"#,
    );
    w.validate().unwrap();
    assert_eq!(
        components_of(&w),
        json!([{
            "type": "cable",
            "from_entity": 1,
            "from": [0.0, 7.0, 0.0],
            "to_entity": 2,
            "to": [0.0, 7.0, 0.0],
            "sag_m": 1.5,
            "radius_m": 0.02,
            "color": rgb([0.05; 3]),
        }])
    );
    // The file reads back as the same world.
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);

    // From its own entity to 10 m east of it (its frame), taut: the rest takes its defaults.
    let w = world_with(r#"{"type": "cable", "to": [10, 0, 0]}"#);
    w.validate().unwrap();
    assert_eq!(
        components_of(&w),
        json!([{
            "type": "cable",
            "from": [0.0, 0.0, 0.0],
            "to": [10.0, 0.0, 0.0],
            "sag_m": 0.0,
            "radius_m": 0.02,
            "color": rgb([0.05; 3]),
        }])
    );
    // The two entities of the example keep their lines: a cable adds nothing to them.
    let text = w.to_json().unwrap();
    let plain = World::from_json(EXAMPLE_COMPACT)
        .unwrap()
        .to_json()
        .unwrap();
    let block = |t: &str, name: &str| -> String {
        let lines: Vec<&str> = t.lines().collect();
        let from = lines
            .iter()
            .position(|l| l.contains(&format!("\"name\": \"{name}\"")))
            .unwrap();
        let to = from
            + lines[from..]
                .iter()
                .take_while(|l| !l.contains("\"components\": ["))
                .count()
            + 1;
        lines[from..to].join("\n")
    };
    for name in ["Crate", "Oak"] {
        assert_eq!(block(&text, name), block(&plain, name), "{name}");
    }
}

#[test]
fn a_bad_cable_is_refused_naming_the_field() {
    for (cable, needle) in [
        // Both ends the entity's own position: nothing to hang.
        (r#"{"type": "cable"}"#, "cable.to"),
        (
            r#"{"type": "cable", "from_entity": 1, "to_entity": 1}"#,
            "cable.to",
        ),
        (
            r#"{"type": "cable", "from_entity": 1, "to_entity": 1, "from": [0, 7, 0],
                "to": [0, 7, 0]}"#,
            "cable.to",
        ),
        (
            r#"{"type": "cable", "to": [10, 0, 0], "sag_m": -1}"#,
            "cable.sag_m",
        ),
        (
            r#"{"type": "cable", "to": [10, 0, 0], "sag_m": 1000.5}"#,
            "cable.sag_m",
        ),
        (
            r#"{"type": "cable", "to": [10, 0, 0], "radius_m": 0}"#,
            "cable.radius_m",
        ),
        (
            r#"{"type": "cable", "to": [10, 0, 0], "radius_m": 10.5}"#,
            "cable.radius_m",
        ),
        (
            r#"{"type": "cable", "to": [10, 0, 0], "color": [0.5, 1.5, 0.5]}"#,
            "cable.color[1]",
        ),
        (r#"{"type": "cable", "to": [1000001, 0, 0]}"#, "cable.to[0]"),
        (
            r#"{"type": "cable", "from": [0, -1000001, 0], "to": [10, 0, 0]}"#,
            "cable.from[1]",
        ),
    ] {
        let e = World::from_value(document(cable))
            .err()
            .unwrap_or_else(|| panic!("{cable} should be refused"))
            .to_string();
        assert!(e.contains(needle), "{cable}: {e}");
        assert!(e.starts_with("entity 3: "), "{cable}: {e}");
    }
    // Unknown fields and values of the wrong shape are refused by the reader.
    for cable in [
        r#"{"type": "cable", "to": [10, 0, 0], "sagg_m": 1}"#,
        r#"{"type": "cable", "to": [10, 0]}"#,
        r#"{"type": "cable", "to_entity": "Oak"}"#,
        r#"{"type": "cable", "to": "east"}"#,
        r#"{"type": "cable", "to": [10, 0, 0], "color": [0.1, 0.2]}"#,
    ] {
        assert!(World::from_value(document(cable)).is_err(), "{cable}");
    }
    // Ends on two different entities at the same offset are fine: whether the two points
    // coincide is for the picture to say, not the document.
    world_with(r#"{"type": "cable", "from_entity": 1, "to_entity": 2}"#)
        .validate()
        .unwrap();
    // The ends' limits are inclusive.
    world_with(
        r#"{"type": "cable", "to": [1000000, -1000000, 0], "sag_m": 1000, "radius_m": 10,
            "color": [0, 1, 0.5]}"#,
    )
    .validate()
    .unwrap();
    world_with(r#"{"type": "cable", "to": [10, 0, 0], "radius_m": 0.001}"#)
        .validate()
        .unwrap();
}

#[test]
fn the_ends_are_placed_in_their_entities_frames() {
    let mut w = World::new("w", 1);
    let a = w
        .add_entity(EntityDraft {
            name: "Pole a".into(),
            position: [10.0, 2.0, 5.0],
            rotation_y_deg: 90.0,
            scale: Scale::per_axis(2.0, 3.0, 4.0),
            ..EntityDraft::default()
        })
        .unwrap();
    let b = w
        .add_entity(EntityDraft {
            name: "Pole b".into(),
            position: [40.0, 1.0, -3.0],
            rotation_y_deg: -30.0,
            ..EntityDraft::default()
        })
        .unwrap();
    let line = w
        .add_entity(EntityDraft {
            name: "Line".into(),
            position: [100.0, 50.0, 100.0],
            rotation_y_deg: 45.0,
            scale: Scale::uniform(2.0),
            components: vec![Component::Cable(Cable {
                from_entity: Some(a),
                from: [1.0, 2.0, 3.0],
                to_entity: Some(b),
                to: [0.0, 8.0, 0.0],
                sag_m: 1.5,
                radius_m: 0.02,
                color: [0.05, 0.05, 0.05],
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    w.validate().unwrap();
    let e = w.entity(line).unwrap();
    let cable = e.cable().unwrap();
    assert_eq!((cable.start_entity(line), cable.end_entity(line)), (a, b));
    let placed = cable.placed(e, &w).unwrap();
    // Pole a's frame: the offset scaled along its own axes (2, 6, 12), then turned 90 degrees
    // (its z turns to +x, its x to -z), then moved to the pole.
    assert!(close(placed.from, [22.0, 8.0, 3.0]), "{:?}", placed.from);
    assert_eq!(placed.to, [40.0, 9.0, -3.0]);
    // The cable's own entity is scaled 2: its sag and its radius take the middle of the three.
    assert_eq!((placed.sag_m, placed.radius_m), (3.0, 0.04));

    // Its own entity as one end and the other an offset of it: a drop from its top.
    let drop = w
        .add_entity(EntityDraft {
            name: "Drop".into(),
            rotation_y_deg: 200.0,
            components: vec![Component::Cable(Cable::between(
                [0.0, 7.0, 0.0],
                [0.0, 4.0, 0.0],
                0.0,
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = w.entity(drop).unwrap();
    let placed = e.cable().unwrap().placed(e, &w).unwrap();
    assert_eq!(
        placed,
        crate::PlacedCable {
            from: [0.0, 7.0, 0.0],
            to: [0.0, 4.0, 0.0],
            sag_m: 0.0,
            radius_m: 0.02,
        }
    );
}

#[test]
fn a_cable_follows_a_moved_end_and_needs_it() {
    let mut w = World::new("w", 1);
    let a = w
        .add_entity(EntityDraft {
            name: "Pole a".into(),
            ..EntityDraft::default()
        })
        .unwrap();
    let b = w
        .add_entity(EntityDraft {
            name: "Pole b".into(),
            position: [30.0, 0.0, 0.0],
            ..EntityDraft::default()
        })
        .unwrap();
    let line = w
        .add_entity(EntityDraft {
            name: "Line".into(),
            position: [15.0, 0.0, 0.0],
            components: vec![Component::Cable(Cable {
                from_entity: Some(a),
                from: [0.0, 8.0, 0.0],
                to_entity: Some(b),
                to: [1.0, 8.0, 0.0],
                sag_m: 1.5,
                ..Cable::between([0.0; 3], [1.0, 0.0, 0.0], 0.0)
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let ends = |w: &World| {
        let e = w.entity(line).unwrap();
        e.cable().unwrap().placed(e, w).unwrap()
    };
    assert!(close(ends(&w).from, [0.0, 8.0, 0.0]));
    assert!(close(ends(&w).to, [31.0, 8.0, 0.0]));
    // Pole b moves and turns a right angle: the cable's end is its offset in the pole's frame
    // where the pole stands now (1 m east of it became 1 m north).
    w.place_entity(b, [20.0, 1.0, 10.0], 90.0).unwrap();
    let placed = ends(&w);
    assert!(close(placed.from, [0.0, 8.0, 0.0]), "{:?}", placed.from);
    assert!(close(placed.to, [20.0, 9.0, 9.0]), "{:?}", placed.to);
    // Pole b grown twice: the offset with it.
    w.set_scale(b, Scale::uniform(2.0)).unwrap();
    assert!(close(ends(&w).to, [20.0, 17.0, 8.0]), "{:?}", ends(&w).to);
    // Pole b gone: no ends to place; the cable itself is untouched.
    w.remove_entity(b);
    let e = w.entity(line).unwrap();
    assert!(e.cable().unwrap().placed(e, &w).is_none());
    assert_eq!(e.cable().unwrap().end_entity(line), b);
    // An end that is not a finite point within 1000000 m of the origin is no end either.
    w.entity_mut(a).unwrap().position = [1_000_000.0, 0.0, 0.0];
    w.entity_mut(line).unwrap().cable_mut().unwrap().from = [1.0, 0.0, 0.0];
    w.entity_mut(line).unwrap().cable_mut().unwrap().to_entity = Some(a);
    let e = w.entity(line).unwrap();
    assert!(e.cable().unwrap().placed(e, &w).is_none());
}

#[test]
fn a_cable_round_trips_as_a_component() {
    let cable = Cable {
        from_entity: Some(EntityId(3)),
        from: [0.0, 7.0, 0.0],
        to_entity: Some(EntityId(5)),
        to: [0.0, 7.0, 0.0],
        sag_m: 1.5,
        radius_m: 0.02,
        color: [0.05, 0.05, 0.05],
    };
    let json = serde_json::to_string(&Component::Cable(cable.clone())).unwrap();
    assert_eq!(
        json,
        r#"{"type":"cable","from_entity":3,"from":[0.0,7.0,0.0],"to_entity":5,"to":[0.0,7.0,0.0],"sag_m":1.5,"radius_m":0.02,"color":[0.05,0.05,0.05]}"#
    );
    let parsed: Component = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, Component::Cable(cable.clone()));
    assert_eq!(parsed.kind(), "cable");
    assert_eq!(Component::KINDS.last(), Some(&"cable"));
    // On an entity: found, changed in place, replaced by one of its type, removed by name.
    let mut e = EntityDraft {
        components: vec![parsed],
        ..EntityDraft::default()
    }
    .into_entity(EntityId(9));
    assert_eq!(e.cable(), Some(&cable));
    e.cable_mut().unwrap().sag_m = 2.0;
    assert_eq!(e.cable().unwrap().sag_m, 2.0);
    e.set_component(Component::Cable(Cable::between(
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0],
        0.0,
    )));
    assert_eq!(e.components.len(), 1);
    assert_eq!(e.cable().unwrap().sag_m, 0.0);
    assert_eq!(e.remove_component("cable").map(|c| c.kind()), Some("cable"));
    assert!(e.cable().is_none());
    // A cable whose ends are one point by their data is refused through the entity too.
    let bad = EntityDraft {
        components: vec![Component::Cable(Cable::between(
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            0.0,
        ))],
        ..EntityDraft::default()
    }
    .into_entity(EntityId(9));
    let err = bad.validate().unwrap_err().to_string();
    assert!(
        err.contains("cable.to") && err.contains("same point"),
        "{err}"
    );
    assert_eq!(
        (CABLE_SAG_MAX_M, CABLE_RADIUS_MIN_M, CABLE_RADIUS_MAX_M),
        (1000.0, 0.001, 10.0)
    );
}
