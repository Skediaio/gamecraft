//! What goes off, by its commands (`docs/design/burst.md`): `burst.set_off` at a point and at an
//! entity, its refusals, a fuze to the tick from a throw and from a drop, in the air, on the
//! ground, picked up and carried off, the trigger that waits for a burst, what `sim.state`,
//! `inventory` and the effects say of it, and a save and a rollback between the throw and the
//! burst. Every number of a burst here is made up.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn step(s: &mut Session, ticks: u64) -> Vec<Value> {
    run(s, "sim.step", json!({"ticks": ticks}))["events"]
        .as_array()
        .unwrap()
        .clone()
}

fn named<'a>(events: &'a [Value], name: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["event"] == name).collect()
}

fn refuse(s: &mut Session, command: &str, params: Value) -> String {
    s.run(command, &params)
        .expect_err(&format!("{command} {params} was accepted"))
        .to_string()
}

fn state(s: &mut Session) -> Value {
    run(s, "sim.state", json!({}))
}

fn point(v: &Value) -> [f64; 3] {
    [0, 1, 2].map(|i| v[i].as_f64().unwrap())
}

/// Flat ground, `Ann` at the origin facing north with a pouch, `Bob` 6 m north of her with
/// health.
fn world() -> Session {
    let mut s = Session::new(World::new("Bursts", 3));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Ann", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "container", "slots": [
                {"name": "pouch", "access_s": 0.2, "max_count": 8, "max_volume_l": 60,
                 "max_mass_kg": 60}]}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Bob", "at": [0, -6], "components": [
            {"type": "character"}, {"type": "health"}]}),
    );
    s
}

#[test]
fn a_command_sets_one_off_at_a_point_and_at_an_entity() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    assert!(state(&mut s).get("bursts").is_none());
    let bob = run(&mut s, "entity.get", json!({"id": "Bob"}))["id"].clone();
    let of = json!({"pressure": {"charge_kg": 0.2, "end_m": 8},
        "fragments": {"count": 60, "mass_kg": 0.0005, "speed_mps": 900,
                      "ballistic_coefficient": 12},
        "effect": "dust"});
    // A metre from Bob: he is hurt, by Ann.
    let r = run(
        &mut s,
        "burst.set_off",
        json!({"at": [1, 0.9, -6], "burst": of, "who": "Ann"}),
    );
    assert_eq!(r["waiting"], 1);
    assert_eq!(r["at"], json!([1.0, 0.9, -6.0]));
    let events = step(&mut s, 1);
    let one = named(&events, "burst")[0].clone();
    assert_eq!(one["by"], "command");
    assert_eq!(one["who"], r["who"]);
    assert_eq!(one["fragments"], 60);
    assert_eq!(one["effect"], "dust");
    assert_eq!(one["hurt"][0]["target"], bob);
    assert_eq!(one["hurt"][0]["exposed"], 1.0);
    let now = state(&mut s);
    assert_eq!(
        now["bursts"],
        json!({"waiting": 0, "dropped": 0, "live_fragments": 60})
    );
    // Its fragments fly as rounds, and their hits name it.
    let events = step(&mut s, 60);
    let hits: Vec<&Value> = named(&events, "hit");
    assert!(hits.len() > 10, "{}", hits.len());
    assert!(hits.iter().all(|h| h["burst"] == one["burst"]));
    assert!(hits.iter().all(|h| h["shooter"] == r["who"]));

    // At an entity, nobody's: its middle.
    let r = run(
        &mut s,
        "burst.set_off",
        json!({"entity": "Bob", "burst": {"pressure": {"charge_kg": 0.01, "end_m": 3}}}),
    );
    assert_eq!(r["who"], Value::Null);
    assert!(point(&r["at"])[1] > 0.5, "{r}");
    let events = step(&mut s, 1);
    let one = named(&events, "burst")[0].clone();
    assert_eq!(one["who"], Value::Null);
    assert_eq!(one["target"], bob);
    assert_eq!(one["fragments"], 0);
}

#[test]
fn what_burst_set_off_refuses_names_the_parameter() {
    let mut s = world();
    let of = json!({"pressure": {"charge_kg": 1, "end_m": 5}});
    let e = refuse(
        &mut s,
        "burst.set_off",
        json!({"at": [0, 1, 0], "burst": of}),
    );
    assert!(e.contains("sim.start"), "{e}");
    run(&mut s, "sim.start", json!({}));
    for (params, says) in [
        (json!({"burst": of}), "`at`"),
        (
            json!({"at": [0, 1, 0], "entity": "Bob", "burst": of}),
            "`entity`",
        ),
        (json!({"at": [0, 1], "burst": of}), "`at`"),
        (json!({"at": [0, 1, 0]}), "`burst`"),
        (json!({"entity": "Bob"}), "`fuze`"),
        (json!({"entity": "Nobody", "burst": of}), "Nobody"),
        (
            json!({"at": [0, 1, 0], "burst": of, "who": "Nobody"}),
            "Nobody",
        ),
        (json!({"at": [0, 1, 0], "burst": 3}), "`burst`"),
        (json!({"at": [0, 1, 0], "burst": {"boom": 1}}), "boom"),
        (
            json!({"at": [0, 1, 0], "burst": {"pressure": {"charge_kg": -1, "end_m": 5}}}),
            "burst.pressure.charge_kg",
        ),
        (
            json!({"at": [0, 1, 0], "burst": {"fragments": {"count": 513, "mass_kg": 0.001,
                "speed_mps": 900, "ballistic_coefficient": 10}}}),
            "burst.fragments.count",
        ),
        (
            json!({"at": [0, 1, 0], "burst": {"effect": "dsut"}}),
            "did you mean `dust`",
        ),
    ] {
        let e = refuse(&mut s, "burst.set_off", params.clone());
        assert!(e.contains(says), "{params}: {e}");
    }
    assert!(state(&mut s).get("bursts").is_none(), "nothing was set off");
    // A full queue.
    for _ in 0..256 {
        run(
            &mut s,
            "burst.set_off",
            json!({"at": [40, 1, 40], "burst": {}}),
        );
    }
    let e = refuse(
        &mut s,
        "burst.set_off",
        json!({"at": [40, 1, 40], "burst": {}}),
    );
    assert!(e.contains("256"), "{e}");
}

/// What raised the effect runs of the running world, in order.
fn sources(s: &mut Session) -> Vec<String> {
    run(s, "query.particles", json!({}))["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["source"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn what_is_shown_of_a_burst_is_its_effect_and_no_marks_but_on_bodies() {
    let mut s = world();
    run(&mut s, "sim.start", json!({}));
    let of = json!({"fragments": {"count": 200, "mass_kg": 0.0005, "speed_mps": 900,
                    "ballistic_coefficient": 12, "damage_per_joule": 0}, "effect": "dust"});
    run(
        &mut s,
        "burst.set_off",
        json!({"at": [30, 1, 30], "burst": of}),
    );
    let hits: usize = (0..10).map(|_| named(&step(&mut s, 1), "hit").len()).sum();
    assert!(hits > 60, "{hits}");
    let shown = sources(&mut s);
    assert_eq!(shown, ["burst"], "one effect, whatever its fragments hit");
    assert!(s.placed_marks().is_empty(), "{:?}", s.placed_marks().len());
    // Beside Bob they mark him.
    run(
        &mut s,
        "burst.set_off",
        json!({"at": [1, 1, -6], "burst": of}),
    );
    step(&mut s, 3);
    assert!(!s.placed_marks().is_empty());
}
