//! Scenario data: the components `zone`, `interactable`, `light` and `tags`, and the world's
//! `vars`, `objectives`, `timers` and `triggers`.

use super::{EXAMPLE_PRETTY, full_world};
use crate::limits::MAX_TIMERS;
use crate::{
    CompareOp, Component, Condition, EntityDraft, EntityId, EntityRef, Interactable, Light,
    Objective, ObjectiveStatus, Step, Tags, Timer, Trigger, VarValue, When, World, Zone, ZoneShape,
};
use std::collections::BTreeMap;

/// A small scenario: a beacon with every new component, a variable, an objective and a
/// trigger with a condition.
fn scenario_world() -> World {
    let mut w = World::new("Beacons", 3);
    w.add_entity(EntityDraft {
        name: "Beacon".into(),
        position: [1.0, 0.0, -2.0],
        components: vec![
            Component::Zone(Zone {
                shape: ZoneShape::Circle,
                radius_m: 3.0,
                size: [4.0, 4.0],
                height_m: 3.0,
            }),
            Component::Interactable(Interactable {
                reach_m: 2.0,
                prompt: "Light the beacon".into(),
            }),
            Component::Light(Light {
                color: [1.0, 0.7, 0.4],
                intensity_cd: 200.0,
                range_m: 12.0,
                on: false,

                ..Light::default()
            }),
            Component::Tags(Tags {
                tags: vec!["beacon".into()],
            }),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w.vars.insert("lit".into(), VarValue::Number(0.0));
    w.vars.insert("alarm".into(), VarValue::Bool(false));
    w.objectives.push(Objective {
        id: "light-all".into(),
        title: "Light every beacon".into(),
        status: ObjectiveStatus::Open,
        hidden: false,
    });
    w.triggers.push(Trigger {
        id: "light".into(),
        when: When::Interact {
            target: Some(EntityRef("Beacon".into())),
            who: Some(EntityRef("tag:player".into())),
        },
        condition: Some(Condition::Compare {
            var: "lit".into(),
            op: CompareOp::Lt,
            value: VarValue::Number(3.0),
        }),
        actions: vec![Step {
            command: "var.set".into(),
            params: serde_json::json!({"name": "lit", "add": 1}),
        }],
        once: true,
        enabled: true,
    });
    w
}

const SCENARIO_PRETTY_TAIL: &str = r#"  "vars": {
    "alarm": false,
    "lit": 0.0
  },
  "objectives": [
    {
      "id": "light-all",
      "title": "Light every beacon",
      "status": "open",
      "hidden": false
    }
  ],
  "triggers": [
    {
      "id": "light",
      "when": {
        "event": "interact",
        "target": "Beacon",
        "who": "tag:player"
      },
      "if": {
        "var": "lit",
        "op": "<",
        "value": 3.0
      },
      "do": [
        {
          "command": "var.set",
          "params": {
            "add": 1,
            "name": "lit"
          }
        }
      ],
      "once": true,
      "enabled": true
    }
  ]
}"#;

#[test]
fn a_scenario_round_trips_and_prints_in_a_stable_order() {
    let w = scenario_world();
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert!(text.ends_with(SCENARIO_PRETTY_TAIL), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.to_json().unwrap(), text);
}

#[test]
fn a_document_without_scenario_data_is_still_version_1_and_prints_unchanged() {
    let w = World::from_json(EXAMPLE_PRETTY).unwrap();
    assert!(w.vars.is_empty() && w.objectives.is_empty() && w.triggers.is_empty());
    let text = w.to_json().unwrap();
    assert_eq!(text, EXAMPLE_PRETTY);
    for key in ["vars", "objectives", "triggers"] {
        assert!(!text.contains(key), "{key}");
    }
}

#[test]
fn the_new_components_take_their_defaults() {
    let w = World::from_json(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [
            {"type": "zone"}, {"type": "interactable"}, {"type": "light"}, {"type": "tags"}]}]}"#,
    )
    .unwrap();
    let e = w.entity(EntityId(1)).unwrap();
    assert_eq!(
        e.zone(),
        Some(&Zone {
            shape: ZoneShape::Circle,
            radius_m: 2.0,
            size: [4.0, 4.0],
            height_m: 3.0
        })
    );
    assert_eq!(
        e.interactable(),
        Some(&Interactable {
            reach_m: 2.0,
            prompt: String::new()
        })
    );
    let light = e.light().unwrap();
    assert!(light.on);
    assert_eq!((light.intensity_cd, light.range_m), (100.0, 10.0));
    assert!(e.tags().is_empty());
    assert!(!e.has_tag("x"));
    assert_eq!(
        Component::KINDS[..7],
        [
            "shape",
            "plant",
            "character",
            "zone",
            "interactable",
            "light",
            "tags"
        ]
    );
}

/// The light of a document of one entity with one light `component`.
fn light_of(component: &str) -> (World, Light) {
    let text = format!(
        r#"{{"gamecraft": 1, "entities": [{{"id": 1, "name": "Lamp", "position": [0, 0, 0], "components": [{{"type": "light", {component}}}]}}]}}"#
    );
    let w = World::from_json(&text).unwrap();
    let light = match w.entities().next().and_then(|e| e.light()) {
        Some(l) => l.clone(),
        None => panic!("no light in {text}"),
    };
    (w, light)
}

#[test]
fn a_light_gives_its_strength_in_candela_or_in_lumens_never_both() {
    // Candela, as before: read as given, written in the same place, no `lumens`.
    let (w, light) = light_of("\"intensity_cd\": 60, \"range_m\": 8");
    assert_eq!((light.intensity_cd, light.lumens), (60.0, None));
    assert_eq!(
        (light.candela(), light.flux_lm()),
        (60.0, 60.0 * 4.0 * std::f64::consts::PI)
    );
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"intensity_cd\": 60.0") && !text.contains("lumens"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), w, "round trip");
    // Neither given: the default's 100 cd.
    let (_, light) = light_of("\"range_m\": 8");
    assert_eq!(
        (light.intensity_cd, light.lumens, light.candela()),
        (100.0, None, 100.0)
    );
    // A spot in lumens: its candela are the flux over the cone's solid angle, and it is written
    // in lumens, without `intensity_cd`; read back, it is the same light.
    let (w, light) = light_of("\"lumens\": 65, \"cone_deg\": 10, \"range_m\": 60");
    assert_eq!(light.lumens, Some(65.0));
    let cone = crate::cone_solid_angle(10.0);
    assert!((cone - 0.0119566).abs() < 1e-6, "{cone}");
    assert!(
        (light.candela() - 5436.3).abs() < 0.5,
        "{}",
        light.candela()
    );
    assert!((light.flux_lm() - 65.0).abs() < 1e-12);
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"lumens\": 65.0")
            && text.contains("\"cone_deg\": 10.0")
            && !text.contains("intensity_cd"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), w, "round trip in lumens");
    // The same spot in candela: the flux handed on is the candela times the cone's solid angle.
    let (_, light) = light_of("\"intensity_cd\": 1000, \"cone_deg\": 10");
    assert!((light.flux_lm() - 1000.0 * cone).abs() < 1e-9);
    // A point light in lumens: over the whole sphere.
    let (_, light) = light_of("\"lumens\": 753.9822368615503");
    assert!((light.candela() - 60.0).abs() < 1e-9, "{}", light.candela());
    // Both at once: refused, naming both fields.
    let e = err(
        r#"{"gamecraft": 1, "entities": [{"id": 1, "name": "Lamp", "position": [0, 0, 0], "components": [{"type": "light", "intensity_cd": 60, "lumens": 65}]}]}"#,
    );
    for needle in [
        "light.lumens",
        "65",
        "light.intensity_cd",
        "60",
        "one of them",
    ] {
        assert!(e.contains(needle), "{needle:?} not in {e}");
    }
}

#[test]
fn a_light_in_lumens_is_checked_in_candela_naming_its_lumens() {
    let cases = [
        ("negative flux", "\"lumens\": -1", "light.lumens"),
        ("flux over the largest", "\"lumens\": 1e9", "light.lumens"),
        (
            "too strong for its cone",
            "\"lumens\": 1e8, \"cone_deg\": 1",
            "light.lumens",
        ),
    ];
    for (what, component, needle) in cases {
        let text = format!(
            r#"{{"gamecraft": 1, "entities": [{{"id": 1, "name": "Lamp", "position": [0, 0, 0], "components": [{{"type": "light", {component}}}]}}]}}"#
        );
        let e = err(&text);
        assert!(e.contains(needle), "{what}: {needle:?} not in {e}");
    }
    // A point light of the largest flux is 8 million cd, under the 10 million: allowed.
    light_of("\"lumens\": 1e8").0.validate().unwrap();
}

#[test]
fn tags_are_matched_exactly() {
    let w = scenario_world();
    let e = w.entity(EntityId(1)).unwrap();
    assert!(e.has_tag("beacon"));
    assert!(!e.has_tag("Beacon") && !e.has_tag("beac"));
    assert_eq!(e.tags(), ["beacon".to_string()]);
}

#[test]
fn entity_references_accept_an_id_or_a_name() {
    let w = World::from_json(
        r#"{"gamecraft": 1, "triggers": [
            {"id": "a", "when": {"event": "enter", "zone": 4}, "do": []},
            {"id": "b", "when": {"event": "leave", "zone": "Gate", "who": 7}, "do": []}]}"#,
    )
    .unwrap();
    assert_eq!(
        w.triggers[0].when,
        When::Enter {
            zone: EntityRef("4".into()),
            who: None
        }
    );
    assert_eq!(
        w.triggers[1].when,
        When::Leave {
            zone: EntityRef("Gate".into()),
            who: Some(EntityRef("7".into()))
        }
    );
    // Defaults: once and enabled.
    assert!(w.triggers[0].once && w.triggers[0].enabled);
    let e = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "enter", "zone": [1]}, "do": []}]}"#,
    );
    assert!(e.contains("id or name"), "{e}");
}

/// A `report` trigger waits for a member saying what it sees (`docs/design/ai.md`, *Teams*,
/// *Reporting what was seen*): `who` is the member, `target` the enemy.
#[test]
fn a_report_when_reads_the_member_and_the_enemy() {
    let w = World::from_json(
        r#"{"gamecraft": 1, "triggers": [
            {"id": "radio", "when": {"event": "report", "who": "Scout", "target": "tag:enemy"}, "do": []},
            {"id": "any", "when": {"event": "report"}, "do": []}]}"#,
    )
    .unwrap();
    assert_eq!(
        w.triggers[0].when,
        When::Report {
            who: Some(EntityRef("Scout".into())),
            target: Some(EntityRef("tag:enemy".into()))
        }
    );
    assert_eq!(
        w.triggers[1].when,
        When::Report {
            who: None,
            target: None
        }
    );
    for when in [&w.triggers[0].when, &w.triggers[1].when] {
        assert!(when.has_who() && when.has_target());
        assert_eq!(when.event(), "report");
    }
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"event\": \"report\"")
            && text.contains("\"who\": \"Scout\"")
            && text.contains("\"target\": \"tag:enemy\""),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.to_json().unwrap(), text);
    // A reference that is neither is refused.
    let e = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "report", "who": [1]}, "do": []}]}"#,
    );
    assert!(e.contains("id or name"), "{e}");
    let e = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "report", "why": 1}, "do": []}]}"#,
    );
    assert!(e.contains("why"), "{e}");
}

#[test]
fn every_event_and_condition_form_reads_and_writes() {
    let text = r#"{"gamecraft": 1, "vars": {"n": 2, "s": "x", "b": true}, "triggers": [
        {"id": "t1", "when": {"event": "time", "at_s": 120}, "do": [{"command": "environment.set", "params": {"mist": 0.8}}]},
        {"id": "t2", "when": {"event": "var", "name": "n"}, "if": {"all": [{"var": "n", "op": ">=", "value": 3}, {"any": [{"var": "s", "op": "==", "value": "x"}, {"var": "b", "op": "!=", "value": false}]}]}, "do": [{"command": "message.show"}], "once": false},
        {"id": "t3", "when": {"event": "start"}, "do": [], "enabled": false},
        {"id": "t4", "when": {"event": "interact"}, "do": []},
        {"id": "t5", "when": {"event": "plate_failed", "who": 7, "target": "tag:armoured"}, "do": []},
        {"id": "t6", "when": {"event": "spall"}, "do": []}
    ]}"#;
    let w = World::from_json(text).unwrap();
    assert_eq!(w.triggers.len(), 6);
    assert_eq!(w.triggers[0].when, When::Time { at_s: 120.0 });
    assert_eq!(w.triggers[2].when, When::Start);
    assert_eq!(
        w.triggers[3].when,
        When::Interact {
            target: None,
            who: None
        }
    );
    assert!(matches!(&w.triggers[1].condition, Some(Condition::All(items)) if items.len() == 2));
    assert_eq!(w.vars.get("s"), Some(&VarValue::Text("x".into())));
    // A plate that failed and a plate that spalled are events a trigger waits for: `who` is
    // the shooter and `target` the character whose plate it is, as for a hit.
    assert_eq!(
        w.triggers[4].when,
        When::PlateFailed {
            who: Some(EntityRef("7".into())),
            target: Some(EntityRef("tag:armoured".into()))
        }
    );
    assert_eq!(
        w.triggers[5].when,
        When::Spall {
            who: None,
            target: None
        }
    );
    assert!(w.triggers[4].when.has_who() && w.triggers[4].when.has_target());
    assert!(w.triggers[5].when.has_who() && w.triggers[5].when.has_target());
    assert_eq!(w.triggers[4].when.event(), "plate_failed");
    assert_eq!(w.triggers[5].when.event(), "spall");
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"event\": \"plate_failed\",") && text.contains("\"event\": \"spall\""),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(back.to_json().unwrap(), text);
}

#[test]
fn a_vehicle_tyre_flat_trigger_is_about_a_vehicle_with_nobody_acting() {
    // The other event about an entity with no `$who`: a puncture and time act, and `$target`
    // is the vehicle whose tyre ran out of air (`design/physics.md`, *Vehicle damage*).
    let text = r#"{"gamecraft": 1, "triggers": [{"id": "flat", "when": {"event": "vehicle_tyre_flat",
        "target": "tag:car"}, "do": []}]}"#;
    let w = World::from_json(text).unwrap();
    let when = w.triggers[0].when.clone();
    assert_eq!(when.event(), "vehicle_tyre_flat");
    assert!(!when.has_who(), "nobody lets a tyre run out of air");
    assert!(when.has_target());
    assert_eq!(
        serde_json::to_value(&when).unwrap(),
        serde_json::json!({"event": "vehicle_tyre_flat", "target": "tag:car"})
    );
    // Without a vehicle: every tyre that runs out.
    let bare: When =
        serde_json::from_value(serde_json::json!({"event": "vehicle_tyre_flat"})).unwrap();
    assert!(matches!(bare, When::VehicleTyreFlat { target: None }));
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        serde_json::json!({"event": "vehicle_tyre_flat"})
    );
    // The event has no `who`, a reference that is empty is refused, naming the field.
    let said = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "flat", "when": {"event": "vehicle_tyre_flat",
            "who": "Gun"}, "do": []}]}"#,
    );
    assert!(
        said.contains("unknown field `who`") && said.contains("`target`"),
        "{said}"
    );
    let said = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "flat", "when": {"event": "vehicle_tyre_flat",
            "target": ""}, "do": []}]}"#,
    );
    assert!(
        said.contains("when.target") && said.contains("empty"),
        "{said}"
    );
}

#[test]
fn a_weapon_when_reads_its_character_and_the_slots_it_switches_between() {
    let text = r#"{"gamecraft": 1, "triggers": [
        {"id": "a", "when": {"event": "weapon", "who": "tag:player", "from": "rifle", "to": "sidearm"}, "do": []},
        {"id": "b", "when": {"event": "weapon"}, "do": []},
        {"id": "c", "when": {"event": "weapon", "who": 3}, "do": []}]}"#;
    let w = World::from_json(text).unwrap();
    assert_eq!(
        w.triggers[0].when,
        When::Weapon {
            who: Some(EntityRef("tag:player".into())),
            from: Some("rifle".into()),
            to: Some("sidearm".into()),
        }
    );
    assert_eq!(w.triggers[0].when.event(), "weapon");
    assert!(w.triggers[0].when.has_who() && !w.triggers[0].when.has_target());
    assert_eq!(
        w.triggers[1].when,
        When::Weapon {
            who: None,
            from: None,
            to: None
        }
    );
    // The names left out are written left out.
    let back = w.to_json().unwrap();
    assert!(back.contains(r#""event": "weapon""#));
    assert_eq!(back.matches("\"from\"").count(), 1, "{back}");
    assert_eq!(back.matches("\"to\"").count(), 1, "{back}");
    assert_eq!(World::from_json(&back).unwrap(), w);
    // A slot's name is 1 to 32 characters; the field is named.
    let long = "x".repeat(33);
    for (text, field) in [
        (format!(r#"{{"gamecraft": 1, "triggers": [{{"id": "a", "when": {{"event": "weapon", "from": "{long}"}}, "do": []}}]}}"#), "when.from"),
        (r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "weapon", "to": ""}, "do": []}]}"#.to_owned(), "when.to"),
        (r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "weapon", "who": ""}, "do": []}]}"#.to_owned(), "when.who"),
    ] {
        let said = err(&text);
        assert!(said.contains(field) && !said.is_empty(), "{said}");
    }
}

fn err(text: &str) -> String {
    match World::from_json(text) {
        Ok(_) => panic!("accepted: {text}"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn unknown_fields_and_bad_shapes_in_scenario_data_are_refused() {
    let cases = [
        (
            r#"{"gamecraft": 1, "objectives": [{"id": "a", "title": "A", "colour": 1}]}"#,
            "colour",
        ),
        (
            r#"{"gamecraft": 1, "objectives": [{"id": "a", "title": "A", "status": "won"}]}"#,
            "won",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "start"}, "do": [], "then": 1}]}"#,
            "then",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "explode"}, "do": []}]}"#,
            "explode",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "time", "at_s": 1, "zone": "x"}, "do": []}]}"#,
            "zone",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "start"}, "do": [{"command": "x", "args": {}}]}]}"#,
            "args",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "start"}, "if": {"var": "x", "op": "=", "value": 1}, "do": []}]}"#,
            "op",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "start"}, "if": {"var": "x", "op": "==", "value": 1, "extra": 2}, "do": []}]}"#,
            "extra",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "start"}, "if": {"none": []}, "do": []}]}"#,
            "all",
        ),
        (
            r#"{"gamecraft": 1, "triggers": [{"id": "a", "when": {"event": "start"}, "if": {"var": "x", "op": "==", "value": [1]}, "do": []}]}"#,
            "value",
        ),
        (r#"{"gamecraft": 1, "vars": {"x": [1]}}"#, "x"),
        (r#"{"gamecraft": 1, "vars": {"x": null}}"#, "x"),
        (
            r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [{"type": "zone", "shape": "ring"}]}]}"#,
            "ring",
        ),
        (
            r#"{"gamecraft": 1, "entities": [{"id": 1, "components": [{"type": "tags", "tags": "a"}]}]}"#,
            "sequence",
        ),
    ];
    for (text, needle) in cases {
        let e = err(text);
        assert!(e.contains(needle), "{text}\n -> {e}");
    }
}

type Mutation = fn(&mut World);

fn beacon(w: &mut World) -> &mut crate::Entity {
    w.entity_mut(EntityId(1)).unwrap()
}

fn zone(w: &mut World) -> &mut Zone {
    match beacon(w).components.get_mut(0) {
        Some(Component::Zone(z)) => z,
        _ => panic!("no zone"),
    }
}

fn interactable(w: &mut World) -> &mut Interactable {
    match beacon(w).components.get_mut(1) {
        Some(Component::Interactable(i)) => i,
        _ => panic!("no interactable"),
    }
}

fn light(w: &mut World) -> &mut Light {
    match beacon(w).components.get_mut(2) {
        Some(Component::Light(l)) => l,
        _ => panic!("no light"),
    }
}

fn tags(w: &mut World) -> &mut Vec<String> {
    match beacon(w).components.get_mut(3) {
        Some(Component::Tags(t)) => &mut t.tags,
        _ => panic!("no tags"),
    }
}

fn nested(depth: usize) -> Condition {
    let mut c = Condition::Compare {
        var: "lit".into(),
        op: CompareOp::Eq,
        value: VarValue::Number(1.0),
    };
    for _ in 0..depth {
        c = Condition::All(vec![c]);
    }
    c
}

/// (description, mutation, texts the error must contain)
fn cases() -> Vec<(&'static str, Mutation, &'static [&'static str])> {
    vec![
        (
            "zone radius",
            |w| zone(w).radius_m = 0.0,
            &["entity 1", "zone.radius_m"],
        ),
        (
            "zone size",
            |w| zone(w).size[1] = f64::NAN,
            &["entity 1", "zone.size[1]"],
        ),
        (
            "zone height",
            |w| zone(w).height_m = -1.0,
            &["entity 1", "zone.height_m"],
        ),
        (
            "reach",
            |w| interactable(w).reach_m = 0.0,
            &["entity 1", "interactable.reach_m"],
        ),
        (
            "reach large",
            |w| interactable(w).reach_m = 1000.0,
            &["entity 1", "interactable.reach_m", "100"],
        ),
        (
            "prompt",
            |w| interactable(w).prompt = "p".repeat(3000),
            &["entity 1", "interactable.prompt", "3000 characters"],
        ),
        (
            "light colour",
            |w| light(w).color[0] = 2.0,
            &["entity 1", "light.color[0]"],
        ),
        (
            "light intensity",
            |w| light(w).intensity_cd = -1.0,
            &["entity 1", "light.intensity_cd"],
        ),
        (
            "light range",
            |w| light(w).range_m = 0.0,
            &["entity 1", "light.range_m"],
        ),
        (
            "empty tag",
            |w| tags(w).push(" ".into()),
            &["entity 1", "tags.tags[1]", "empty"],
        ),
        (
            "duplicate tag",
            |w| tags(w).push("beacon".into()),
            &["entity 1", "tags.tags[1]", "beacon", "more than once"],
        ),
        (
            "too many tags",
            |w| *tags(w) = (0..100).map(|i| format!("t{i}")).collect(),
            &["entity 1", "tags.tags", "64"],
        ),
        (
            "empty var name",
            |w| {
                w.vars.insert(String::new(), VarValue::Bool(true));
            },
            &["vars", "empty"],
        ),
        (
            "var not finite",
            |w| {
                w.vars.insert("lit".into(), VarValue::Number(f64::INFINITY));
            },
            &["vars.lit", "finite"],
        ),
        (
            "var text long",
            |w| {
                w.vars.insert("s".into(), VarValue::Text("x".repeat(3000)));
            },
            &["vars.s", "3000 characters"],
        ),
        (
            "objective id empty",
            |w| w.objectives[0].id = String::new(),
            &["objectives[0].id", "empty"],
        ),
        (
            "objective id twice",
            |w| {
                let again = w.objectives[0].clone();
                w.objectives.push(again);
            },
            &["objectives[1].id", "light-all", "more than once"],
        ),
        (
            "objective title long",
            |w| w.objectives[0].title = "t".repeat(3000),
            &["objectives[0].title"],
        ),
        (
            "trigger id twice",
            |w| {
                let again = w.triggers[0].clone();
                w.triggers.push(again);
            },
            &["triggers[1].id", "light", "more than once"],
        ),
        (
            "trigger time negative",
            |w| w.triggers[0].when = When::Time { at_s: -1.0 },
            &["triggers[0] (\"light\")", "when.at_s", "-1"],
        ),
        (
            "trigger zone empty",
            |w| {
                w.triggers[0].when = When::Enter {
                    zone: EntityRef(String::new()),
                    who: None,
                }
            },
            &["when.zone", "empty"],
        ),
        (
            "trigger tag empty",
            |w| {
                w.triggers[0].when = When::Enter {
                    zone: EntityRef("Beacon".into()),
                    who: Some(EntityRef("tag:".into())),
                }
            },
            &["when.who", "tag:"],
        ),
        (
            "trigger plate_failed target empty",
            |w| {
                w.triggers[0].when = When::PlateFailed {
                    who: None,
                    target: Some(EntityRef(String::new())),
                }
            },
            &["when.target", "empty"],
        ),
        (
            "trigger spall who empty",
            |w| {
                w.triggers[0].when = When::Spall {
                    who: Some(EntityRef(String::new())),
                    target: None,
                }
            },
            &["when.who", "empty"],
        ),
        (
            "trigger var name empty",
            |w| {
                w.triggers[0].when = When::Var {
                    name: String::new(),
                }
            },
            &["when.name", "empty"],
        ),
        (
            "condition too deep",
            |w| w.triggers[0].condition = Some(nested(20)),
            &["triggers[0]", "if", "deep", "8"],
        ),
        (
            "condition value not finite",
            |w| {
                w.triggers[0].condition = Some(Condition::Compare {
                    var: "lit".into(),
                    op: CompareOp::Gt,
                    value: VarValue::Number(f64::NAN),
                })
            },
            &["triggers[0]", "if", "value", "finite"],
        ),
        (
            "step command empty",
            |w| w.triggers[0].actions[0].command = String::new(),
            &["triggers[0]", "do[0].command", "empty"],
        ),
        (
            "step params not an object",
            |w| w.triggers[0].actions[0].params = serde_json::json!([1]),
            &["do[0].params", "object"],
        ),
        (
            "too many steps",
            |w| {
                let step = w.triggers[0].actions[0].clone();
                w.triggers[0].actions = vec![step; 100];
            },
            &["triggers[0]", "do", "64"],
        ),
    ]
}

#[test]
fn every_scenario_rule_names_its_field() {
    for (what, mutate, needles) in cases() {
        let mut w = scenario_world();
        mutate(&mut w);
        let e = match w.validate() {
            Ok(()) => panic!("{what}: accepted"),
            Err(e) => e.to_string(),
        };
        for n in needles {
            assert!(e.contains(n), "{what}: {e:?} does not contain {n:?}");
        }
    }
}

#[test]
fn too_many_objectives_and_triggers_are_refused() {
    let mut w = World::new("many", 0);
    for i in 0..=crate::limits::MAX_OBJECTIVES {
        w.objectives.push(Objective {
            id: format!("o{i}"),
            title: String::new(),
            status: ObjectiveStatus::Open,
            hidden: false,
        });
    }
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("objectives") && e.contains("1000"), "{e}");
    let mut w = World::new("many", 0);
    for i in 0..=crate::limits::MAX_TRIGGERS {
        w.triggers.push(Trigger {
            id: format!("t{i}"),
            when: When::Start,
            condition: None,
            actions: vec![],
            once: true,
            enabled: true,
        });
    }
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("triggers") && e.contains("1000"), "{e}");
}

fn vars(pairs: &[(&str, VarValue)]) -> BTreeMap<String, VarValue> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn cmp(var: &str, op: CompareOp, value: VarValue) -> Condition {
    Condition::Compare {
        var: var.into(),
        op,
        value,
    }
}

#[test]
fn conditions_compare_numbers_strings_and_booleans() {
    use CompareOp::*;
    use VarValue::{Bool, Number as N, Text};
    let v = vars(&[("n", N(3.0)), ("s", Text("red".into())), ("b", Bool(true))]);
    let holds = |c: Condition| c.holds(&v, &[]);
    assert!(holds(cmp("n", Eq, N(3.0))));
    assert!(holds(cmp("n", Ge, N(3.0))) && holds(cmp("n", Le, N(3.0))));
    assert!(holds(cmp("n", Gt, N(2.5))) && !holds(cmp("n", Gt, N(3.0))));
    assert!(holds(cmp("n", Lt, N(4.0))) && !holds(cmp("n", Lt, N(3.0))));
    assert!(holds(cmp("n", Ne, N(1.0))) && !holds(cmp("n", Ne, N(3.0))));
    assert!(holds(cmp("s", Eq, Text("red".into()))));
    assert!(holds(cmp("s", Ne, Text("blue".into()))));
    assert!(holds(cmp("b", Eq, Bool(true))) && holds(cmp("b", Ne, Bool(false))));
    // Orderings need two numbers; another type is not equal.
    assert!(!holds(cmp("s", Lt, Text("z".into()))));
    assert!(!holds(cmp("n", Eq, Text("3".into()))) && holds(cmp("n", Ne, Text("3".into()))));
    // A missing variable equals nothing.
    assert!(!holds(cmp("gone", Eq, N(0.0))) && holds(cmp("gone", Ne, N(0.0))));
    assert!(!holds(cmp("gone", Ge, N(0.0))));
    // all / any, and their empty forms.
    assert!(holds(Condition::All(vec![])));
    assert!(!holds(Condition::Any(vec![])));
    assert!(holds(Condition::All(vec![
        cmp("n", Eq, N(3.0)),
        Condition::Any(vec![cmp("n", Eq, N(0.0)), cmp("b", Eq, Bool(true))]),
    ])));
    assert!(!holds(Condition::All(vec![
        cmp("n", Eq, N(3.0)),
        cmp("b", Eq, Bool(false))
    ])));
    // A condition deeper than the limit never holds (and never overflows the stack).
    let lit = vars(&[("lit", N(1.0))]);
    assert!(nested(crate::limits::MAX_CONDITION_DEPTH - 1).holds(&lit, &[]));
    assert!(!nested(1000).holds(&lit, &[]));
}

#[test]
fn conditions_read_objectives_alone_and_inside_all_and_any() {
    let objectives = vec![
        Objective {
            id: "clear".into(),
            title: "Clear the village".into(),
            status: ObjectiveStatus::Done,
            hidden: false,
        },
        Objective {
            id: "alive".into(),
            title: "Stay alive".into(),
            status: ObjectiveStatus::Open,
            hidden: false,
        },
    ];
    let v = vars(&[("n", VarValue::Number(0.0))]);
    let parse = |text: &str| {
        Condition::try_from(serde_json::from_str::<serde_json::Value>(text).unwrap()).unwrap()
    };
    let holds = |text: &str| parse(text).holds(&v, &objectives);
    assert!(holds(r#"{"objective": "clear", "status": "done"}"#));
    assert!(!holds(r#"{"objective": "clear", "status": "open"}"#));
    assert!(holds(r#"{"objective": "alive", "status": "open"}"#));
    // A missing objective has no status.
    assert!(!holds(r#"{"objective": "gone", "status": "open"}"#));
    assert!(holds(
        r#"{"all": [{"objective": "alive", "status": "open"}, {"var": "n", "op": "==", "value": 0}]}"#
    ));
    assert!(holds(
        r#"{"any": [{"objective": "alive", "status": "failed"}, {"objective": "clear", "status": "done"}]}"#
    ));
    // It round-trips through JSON, in a trigger of a valid world.
    let c = parse(r#"{"objective": "clear", "status": "failed"}"#);
    assert_eq!(
        serde_json::to_value(&c).unwrap(),
        serde_json::json!({"objective": "clear", "status": "failed"})
    );
    let mut w = scenario_world();
    w.triggers[0].condition = Some(Condition::All(vec![c.clone()]));
    w.validate().unwrap();
    assert_eq!(World::from_json(&w.to_json().unwrap()).unwrap(), w);
    // A wrong status or an extra field is refused with the allowed forms.
    for (text, needle) in [
        (
            r#"{"objective": "clear", "status": "won"}"#,
            "open, done, failed",
        ),
        (r#"{"objective": "clear"}"#, "status"),
        (r#"{"objective": 3, "status": "done"}"#, "objective"),
        (
            r#"{"objective": "clear", "status": "done", "op": "=="}"#,
            "op",
        ),
    ] {
        let e = Condition::try_from(serde_json::from_str::<serde_json::Value>(text).unwrap())
            .unwrap_err();
        assert!(e.contains(needle), "{text}: {e}");
    }
}

#[test]
fn full_world_with_a_scenario_stays_valid() {
    let mut w = full_world();
    let s = scenario_world();
    w.vars = s.vars.clone();
    w.objectives = s.objectives.clone();
    w.triggers = s.triggers.clone();
    w.validate().unwrap();
    assert_eq!(World::from_json(&w.to_json().unwrap()).unwrap(), w);
}

#[test]
fn timers_are_validated_and_written_after_the_triggers() {
    let mut w = World::new("Timers", 1);
    assert!(
        !w.to_json().unwrap().contains("timers"),
        "a world without timers writes none, so its text is as before"
    );
    assert_eq!(w.timer("bell"), None);
    w.timers.push(Timer {
        id: "bell".into(),
        duration_s: 30.0,
    });
    assert_eq!(w.timer("bell").unwrap().duration_s, 30.0);
    w.timers.push(Timer {
        id: "bell".into(),
        duration_s: 1.0,
    });
    let e = w.validate().unwrap_err().to_string();
    assert!(
        e.contains("timers[1].id") && e.contains("more than once"),
        "{e}"
    );
    w.timers.pop();
    for (wrong, needle) in [
        (0.0, "above 0"),
        (-5.0, "above 0"),
        (f64::NAN, "finite"),
        (86_401.0, "at most 86400"),
    ] {
        w.timers[0].duration_s = wrong;
        let e = w.validate().unwrap_err().to_string();
        assert!(
            e.contains("timers[0].duration_s") && e.contains(needle),
            "{wrong}: {e}"
        );
    }
    w.timers[0].duration_s = 86_400.0;
    w.validate().unwrap();
    w.timers[0].id = " ".into();
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("timers[0].id") && e.contains("empty"), "{e}");
    w.timers[0].id = "bell".into();
    for i in 1..=MAX_TIMERS {
        w.timers.push(Timer {
            id: format!("t{i}"),
            duration_s: 1.0,
        });
    }
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains(&format!("at most {MAX_TIMERS} timers")), "{e}");
    w.timers.truncate(1);
    w.validate().unwrap();

    // The file: timers come after the triggers and read back the same; a trigger may wait
    // for one.
    w.triggers.push(Trigger {
        id: "ring".into(),
        when: When::Timer {
            timer: "bell".into(),
        },
        condition: None,
        actions: Vec::new(),
        once: true,
        enabled: true,
    });
    let text = w.to_json().unwrap();
    let at = |key: &str| text.find(key).unwrap();
    assert!(
        at("\"triggers\"") < at("\"timers\""),
        "timers are written after the triggers"
    );
    assert_eq!(World::from_json(&text).unwrap(), w);
    let bad = text.replace("\"duration_s\": 86400.0", "\"duration_s\": 0");
    assert_ne!(bad, text);
    let e = World::from_json(&bad).unwrap_err().to_string();
    assert!(
        e.contains("timers[0].duration_s") && e.contains("above 0"),
        "{e}"
    );
    let bad = text.replace("\"duration_s\": 86400.0", "\"seconds\": 86400.0");
    let e = World::from_json(&bad).unwrap_err().to_string();
    assert!(e.contains("unknown field `seconds`"), "{e}");

    // The `timer` event of a trigger.
    let when: When =
        serde_json::from_value(serde_json::json!({"event": "timer", "timer": "bell"})).unwrap();
    assert_eq!(
        when,
        When::Timer {
            timer: "bell".into()
        }
    );
    assert_eq!(when.event(), "timer");
    assert!(!when.has_who() && !when.has_target());
    assert_eq!(serde_json::to_value(&when).unwrap()["event"], "timer");
    w.triggers[0].when = When::Timer {
        timer: String::new(),
    };
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("when.timer") && e.contains("empty"), "{e}");
}

#[test]
fn an_expression_condition_reads_and_writes_as_one_expr_field() {
    let text = r#"{"gamecraft": 1, "triggers": [
        {"id": "t1", "when": {"event": "start"}, "if": {"expr": "variable(\"n\") > 1 && $who != $target"}, "do": []},
        {"id": "t2", "when": {"event": "start"}, "if": {"any": [{"var": "n", "op": ">", "value": 1}, {"expr": "1 == 1"}]}, "do": []}
    ]}"#;
    let w = World::from_json(text).unwrap();
    assert_eq!(
        w.triggers[0].condition,
        Some(Condition::Expr(
            "variable(\"n\") > 1 && $who != $target".into()
        ))
    );
    assert!(
        matches!(&w.triggers[1].condition, Some(Condition::Any(items)) if matches!(&items[1], Condition::Expr(s) if s == "1 == 1")),
        "{:?}",
        w.triggers[1].condition
    );
    // Written as it was read, and read back the same.
    let json = w.to_json().unwrap();
    assert!(
        json.contains(r#""expr": "variable(\"n\") > 1 && $who != $target""#)
            && json.contains("1 == 1"),
        "{json}"
    );
    assert_eq!(World::from_json(&json).unwrap(), w);
    // On its own the world cannot evaluate one: the engine does (it needs the running
    // world), so here it never holds.
    assert!(!Condition::Expr("true".into()).holds(&BTreeMap::new(), &[]));
}

#[test]
fn an_expression_condition_is_refused_in_a_bad_shape_or_too_long() {
    let trigger = |condition: &str| {
        format!(
            r#"{{"gamecraft": 1, "triggers": [{{"id": "a", "when": {{"event": "start"}}, "if": {condition}, "do": []}}]}}"#
        )
    };
    let long = format!(
        r#"{{"expr": "{}"}}"#,
        "1 + ".repeat(crate::limits::MAX_EXPR_CHARS / 2)
    );
    let cases = [
        (
            trigger(r#"{"expr": 5}"#),
            "`expr` must be the text of an expression (a string)",
        ),
        (
            trigger(r#"{"expr": "1 == 1", "var": "n"}"#),
            "unknown field `var`",
        ),
        (
            trigger(r#"{"expr": ""}"#),
            "triggers[0] (\"a\").if.expr is empty",
        ),
        (
            trigger(r#"{"expr": "   "}"#),
            "triggers[0] (\"a\").if.expr is empty",
        ),
        (trigger(&long), "it must be at most 2000 characters long"),
    ];
    for (text, needle) in cases {
        let e = err(&text);
        assert!(e.contains(needle), "{text}\n -> {e}");
    }
}

#[test]
fn a_reperfused_trigger_is_about_the_treater_and_the_character() {
    // The taking off is somebody's act, so the event has a `$who` (the treater) beside its
    // `$target` (`design/ballistics.md`, *Reperfusion*).
    let text = r#"{"gamecraft": 1, "triggers": [{"id": "back", "when": {"event": "reperfused",
        "who": "Medic", "target": "Target"}, "do": []}]}"#;
    let w = World::from_json(text).unwrap();
    let when = w.triggers[0].when.clone();
    assert_eq!(when.event(), "reperfused");
    assert!(when.has_who());
    assert!(when.has_target());
    assert_eq!(
        serde_json::to_value(&when).unwrap(),
        serde_json::json!({"event": "reperfused", "who": "Medic", "target": "Target"})
    );
    let bare: When = serde_json::from_value(serde_json::json!({"event": "reperfused"})).unwrap();
    assert!(matches!(
        bare,
        When::Reperfused {
            who: None,
            target: None
        }
    ));
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        serde_json::json!({"event": "reperfused"})
    );
    // A reference that is empty is refused, naming the field.
    let said = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "back", "when": {"event": "reperfused",
            "who": ""}, "do": []}]}"#,
    );
    assert!(
        said.contains("when.who") && said.contains("empty"),
        "{said}"
    );
}

#[test]
fn a_limb_lost_trigger_is_about_a_character_with_nobody_acting() {
    // The one event of a trigger about a character with no `$who`: a tourniquet and time act,
    // and `$target` is the character whose limb was lost (`design/ballistics.md`, *Ischaemia*).
    let text = r#"{"gamecraft": 1, "triggers": [{"id": "lost", "when": {"event": "limb_lost",
        "target": "Target"}, "do": []}]}"#;
    let w = World::from_json(text).unwrap();
    let when = w.triggers[0].when.clone();
    assert_eq!(when.event(), "limb_lost");
    assert!(!when.has_who(), "nobody acts in a limb lost");
    assert!(when.has_target());
    assert_eq!(
        serde_json::to_value(&when).unwrap(),
        serde_json::json!({"event": "limb_lost", "target": "Target"})
    );
    // Without a character: every limb lost.
    let bare: When = serde_json::from_value(serde_json::json!({"event": "limb_lost"})).unwrap();
    assert!(matches!(bare, When::LimbLost { target: None }));
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        serde_json::json!({"event": "limb_lost"})
    );
    // A reference that is empty is refused, naming the field; an unknown one too.
    for (target, needle) in [("", "empty"), ("tag:", "tag:")] {
        let said = err(&format!(
            r#"{{"gamecraft": 1, "triggers": [{{"id": "lost", "when": {{"event": "limb_lost",
                "target": {target:?}}}, "do": []}}]}}"#
        ));
        assert!(
            said.contains("when.target") && said.contains(needle),
            "{said}"
        );
    }
}

#[test]
fn felling_and_breaking_triggers_are_about_the_plant_or_what_broke_and_who_did_it() {
    // A cut and a breaking are somebody's act when a character did them: the event has a
    // `$who` beside its `$target`, the plant and what broke. A trunk that comes to rest is
    // nobody's doing: a `$target` and no `$who`, as a limb lost
    // (`design/physics.md`, *Felling and breaking*).
    for (event, when) in [
        (
            "plant_felled",
            r#"{"event": "plant_felled", "who": "Scout", "target": "Oak"}"#,
        ),
        (
            "entity_broken",
            r#"{"event": "entity_broken", "who": "Scout", "target": "Crate"}"#,
        ),
    ] {
        let text =
            format!(r#"{{"gamecraft": 1, "triggers": [{{"id": "t", "when": {when}, "do": []}}]}}"#);
        let w = World::from_json(&text).unwrap();
        let read = w.triggers[0].when.clone();
        assert_eq!(read.event(), event);
        assert!(read.has_who(), "{event}");
        assert!(read.has_target(), "{event}");
        assert_eq!(
            serde_json::to_value(&read).unwrap(),
            serde_json::from_str::<serde_json::Value>(when).unwrap()
        );
        // Without a filter: every plant cut, everything broken.
        let bare: When = serde_json::from_value(serde_json::json!({ "event": event })).unwrap();
        assert!(matches!(
            bare,
            When::PlantFelled {
                who: None,
                target: None
            } | When::EntityBroken {
                who: None,
                target: None
            }
        ));
        assert_eq!(
            serde_json::to_value(&bare).unwrap(),
            serde_json::json!({ "event": event })
        );
    }
    let text = r#"{"gamecraft": 1, "triggers": [{"id": "lying", "when": {"event": "trunk_landed",
        "target": "Oak"}, "do": []}]}"#;
    let w = World::from_json(text).unwrap();
    let when = w.triggers[0].when.clone();
    assert_eq!(when.event(), "trunk_landed");
    assert!(!when.has_who(), "nobody acts in a trunk landed");
    assert!(when.has_target());
    assert_eq!(
        serde_json::to_value(&when).unwrap(),
        serde_json::json!({"event": "trunk_landed", "target": "Oak"})
    );
    let bare: When = serde_json::from_value(serde_json::json!({"event": "trunk_landed"})).unwrap();
    assert!(matches!(bare, When::TrunkLanded { target: None }));
    assert_eq!(
        serde_json::to_value(&bare).unwrap(),
        serde_json::json!({"event": "trunk_landed"})
    );
    // A reference that is empty, or a tag where none can match, is refused, naming the field.
    for (when, needle) in [
        (r#"{"event": "plant_felled", "target": ""}"#, "when.target"),
        (r#"{"event": "plant_felled", "who": "tag:"}"#, "when.who"),
        (
            r#"{"event": "trunk_landed", "target": "  "}"#,
            "when.target",
        ),
        (r#"{"event": "entity_broken", "who": ""}"#, "when.who"),
        (
            r#"{"event": "entity_broken", "target": "tag:crate"}"#,
            "when.target",
        ),
    ] {
        let said = err(&format!(
            r#"{{"gamecraft": 1, "triggers": [{{"id": "t", "when": {when}, "do": []}}]}}"#
        ));
        assert!(said.contains(needle), "{said}");
    }
    let said = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "t", "when": {"event": "entity_broken",
            "target": "tag:crate"}, "do": []}]}"#,
    );
    assert!(
        said.contains("a tag cannot name it") && said.contains("id or the name"),
        "{said}"
    );
    // A `trunk_landed` trigger has no `who` to filter.
    let said = err(
        r#"{"gamecraft": 1, "triggers": [{"id": "t", "when": {"event": "trunk_landed",
            "who": "Scout"}, "do": []}]}"#,
    );
    assert!(said.contains("unknown field `who`"), "{said}");
}

#[test]
fn a_spawned_trigger_filters_by_a_bare_tag_a_bare_prefab_and_who() {
    let world = |when: &str| {
        format!(r#"{{"gamecraft": 1, "triggers": [{{"id": "t", "when": {when}, "do": []}}]}}"#)
    };
    for when in [
        r#"{"event": "spawned"}"#,
        r#"{"event": "spawned", "tag": "arsenal", "prefab": "crate_a", "who": "tag:player"}"#,
    ] {
        let read = World::from_json(&world(when)).unwrap().triggers[0]
            .when
            .clone();
        assert_eq!(read.event(), "spawned");
        assert!(read.has_who() && read.has_target());
        assert_eq!(
            serde_json::to_value(&read).unwrap(),
            serde_json::from_str::<serde_json::Value>(when).unwrap()
        );
    }
    for (when, needles) in [
        (r#"{"event": "spawned", "tag": " "}"#, ["when.tag", "empty"]),
        (
            r#"{"event": "spawned", "tag": "tag:arsenal"}"#,
            ["when.tag", "without `tag:`"],
        ),
        (
            r#"{"event": "spawned", "prefab": "prefab:crate_a"}"#,
            ["when.prefab", "without `prefab:`"],
        ),
        (r#"{"event": "spawned", "who": ""}"#, ["when.who", "empty"]),
    ] {
        let said = err(&world(when));
        for needle in needles {
            assert!(said.contains(needle), "{said}");
        }
    }
}
