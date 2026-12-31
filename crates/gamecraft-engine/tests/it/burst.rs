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

/// Steps one tick at a time until an event called `name`: it, and the ticks it took.
fn until(s: &mut Session, name: &str, most: u64) -> Value {
    for _ in 0..most {
        if let Some(found) = named(&step(s, 1), name).first() {
            return (*found).clone();
        }
    }
    panic!("no `{name}` in {most} ticks")
}

/// Flat ground, `Ann` at the origin facing north with a pouch, `Bob` 6 m north of her with
/// health, and a prefab `charge`: an item with a fuze of `after_s` seconds.
fn world(after_s: Value, on_drop: bool) -> Session {
    let mut s = Session::new(World::new("Bursts", 3));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    );
    run(
        &mut s,
        "prefab.add",
        json!({"id": "charge", "name": "Charge", "components": [
        {"type": "item", "mass_kg": 0.4, "volume_l": 0.4, "fuze": {
            "after_s": after_s, "on_drop": on_drop, "burst": {
                "pressure": {"charge_kg": 0.2, "end_m": 8},
                "fragments": {"count": 30, "mass_kg": 0.0005, "speed_mps": 900,
                              "ballistic_coefficient": 12},
                "effect": "dust",
                "sound": {"level_db": 160}
            }}}]}),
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

fn charge(s: &mut Session) -> Value {
    run(
        s,
        "inventory.spawn",
        json!({"prefab": "charge", "into": {"container": "Ann", "slot": "pouch"}}),
    )["id"]
        .clone()
}

fn throw(s: &mut Session, item: &Value) {
    run(
        s,
        "inventory.throw",
        json!({"who": "Ann", "item": item, "speed_mps": 12,
               "toward": [0, 9, -10]}),
    );
}

#[test]
fn a_command_sets_one_off_at_a_point_and_at_an_entity() {
    let mut s = world(json!([1, 1]), false);
    let shell = json!({"id": "shell", "name": "a shell", "calibre": "wide", "mass_kg": 0.2,
        "muzzle_velocity_mps": 120, "ballistic_coefficient": 5000, "burst": {
        "pressure": {"charge_kg": 0.01, "end_m": 3}}});
    s.set_ammo_catalog(vec![serde_json::from_value(shell).unwrap()]);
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
        json!({"fuzes": [], "waiting": 0, "dropped": 0, "live_fragments": 60})
    );
    // Its fragments fly as rounds, and their hits name it.
    let events = step(&mut s, 60);
    let hits: Vec<&Value> = named(&events, "hit");
    assert!(hits.len() > 10, "{}", hits.len());
    assert!(hits.iter().all(|h| h["burst"] == one["burst"]));
    assert!(hits.iter().all(|h| h["shooter"] == r["who"]));

    // At an entity, nobody's: its middle, and the round's burst by its id.
    let r = run(
        &mut s,
        "burst.set_off",
        json!({"entity": "Bob", "round": "shell"}),
    );
    assert_eq!(r["who"], Value::Null);
    assert!(point(&r["at"])[1] > 0.5, "{r}");
    let events = step(&mut s, 1);
    let one = named(&events, "burst")[0].clone();
    assert_eq!(one["who"], Value::Null);
    assert_eq!(one["round"], "shell");
    assert_eq!(one["target"], bob);
    assert_eq!(one["fragments"], 0);
}

#[test]
fn what_burst_set_off_refuses_names_the_parameter() {
    let mut s = world(json!([1, 1]), false);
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
        (
            json!({"at": [0, 1, 0], "burst": of, "round": "x"}),
            "`round`",
        ),
        (json!({"at": [0, 1, 0], "round": "x"}), "`round`"),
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

#[test]
fn a_fuze_ends_in_its_tick_from_the_throw() {
    // One second from the release, in the air (a throw of 12 m/s at 35 degrees flies 1.5 s).
    let mut s = world(json!([1, 1]), false);
    let item = charge(&mut s);
    run(&mut s, "sim.start", json!({}));
    throw(&mut s, &item);
    let gone = until(&mut s, "item_thrown", 60);
    let released = gone["tick"].as_u64().unwrap();
    let lit = state(&mut s)["bursts"]["fuzes"][0].clone();
    assert_eq!(lit["item"], item);
    assert!(
        (lit["left_s"].as_f64().unwrap() - 1.0).abs() < 1e-9,
        "{lit}"
    );
    assert!(named(&step(&mut s, 58), "burst").is_empty());
    let before = point(&run(&mut s, "entity.get", json!({"id": item}))["position"]);
    assert!(before[1] > 1.0, "still in the air: {before:?}");
    let one = until(&mut s, "burst", 3);
    assert_eq!(one["tick"], released + 60);
    assert_eq!(one["by"], "fuze");
    assert_eq!(one["item"], item);
    assert_eq!(one["item_name"], "Charge");
    assert_eq!(one["item_prefab"], "charge");
    assert_eq!(one["who"], gone["who"]);
    let at = point(&one["point"]);
    let far = (0..3)
        .map(|i| (at[i] - before[i]) * (at[i] - before[i]))
        .sum::<f64>();
    assert!(far < 0.4 * 0.4, "{at:?} {before:?}");
    // The item is gone from the world, and nothing is said of its landing.
    refuse(&mut s, "entity.get", json!({"id": item}));
    assert!(named(&step(&mut s, 120), "item_landed").is_empty());
    assert_eq!(state(&mut s)["bursts"]["fuzes"], json!([]));
    assert_eq!(state(&mut s)["problems"], json!([]));
}

#[test]
fn a_fuze_runs_on_the_ground_and_in_a_pouch_and_a_drop_lights_only_what_says_so() {
    // Dropped: nothing runs.
    let mut s = world(json!([4, 4]), false);
    let item = charge(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "inventory.drop",
        json!({"who": "Ann", "item": item}),
    );
    until(&mut s, "item_dropped", 60);
    assert!(named(&step(&mut s, 300), "burst").is_empty());
    assert!(state(&mut s).get("bursts").is_none());

    // The same with a fuze that a drop lights: it lies, Ann picks it up, and it goes off in her
    // pouch, a hand before her.
    let mut s = world(json!([4, 4]), true);
    let item = charge(&mut s);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "inventory.drop",
        json!({"who": "Ann", "item": item}),
    );
    let released = until(&mut s, "item_dropped", 60)["tick"].as_u64().unwrap();
    until(&mut s, "item_landed", 180);
    run(
        &mut s,
        "inventory.pickup",
        json!({"who": "Ann", "item": item}),
    );
    step(&mut s, 30);
    let held = run(&mut s, "entity.get", json!({"id": item}));
    assert_ne!(held["inside"], Value::Null, "{held}");
    let one = until(&mut s, "burst", 200);
    assert_eq!(one["tick"], released + 240);
    let at = point(&one["point"]);
    assert!(at[1] > 0.6 && at[2] < 0.0 && at[2] > -1.0, "{at:?}");
    refuse(&mut s, "entity.get", json!({"id": item}));
    assert_eq!(state(&mut s)["problems"], json!([]));
}

#[test]
fn a_fuze_is_drawn_between_its_ends_for_each_item() {
    let mut s = world(json!([1, 3]), false);
    let items: Vec<Value> = (0..6).map(|_| charge(&mut s)).collect();
    run(&mut s, "sim.start", json!({}));
    let mut left = Vec::new();
    for item in &items {
        throw(&mut s, item);
        let released = until(&mut s, "item_thrown", 60)["tick"].as_u64().unwrap();
        let fuzes = state(&mut s)["bursts"]["fuzes"].clone();
        let lit = fuzes
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["item"] == *item)
            .unwrap()
            .clone();
        let now = state(&mut s)["tick"].as_u64().unwrap();
        left.push(lit["left_s"].as_f64().unwrap() + (now - released) as f64 / 60.0);
    }
    assert!(left.iter().all(|s| (1.0..=3.0).contains(s)), "{left:?}");
    let least = left.iter().copied().fold(f64::MAX, f64::min);
    let most = left.iter().copied().fold(0.0, f64::max);
    assert!(most - least > 0.3, "{left:?}");
}

#[test]
fn an_item_with_a_fuze_goes_off_as_itself_by_command() {
    let mut s = world(json!([5, 5]), false);
    let item = charge(&mut s);
    run(&mut s, "sim.start", json!({}));
    // In a pouch, never thrown.
    let r = run(
        &mut s,
        "burst.set_off",
        json!({"entity": item, "who": "Bob"}),
    );
    assert_eq!(r["waiting"], 1);
    assert_eq!(r["entity"], item);
    let events = step(&mut s, 1);
    let one = named(&events, "burst")[0];
    assert_eq!(one["by"], "fuze");
    assert_eq!(one["item"], item);
    assert_eq!(one["who"], r["who"]);
}

#[test]
fn a_trigger_waits_for_a_burst_and_one_sets_one_off() {
    let mut s = world(json!([0.5, 0.5]), false);
    let item = charge(&mut s);
    for (id, when) in [
        ("any", json!({"event": "burst"})),
        ("ann", json!({"event": "burst", "who": "Ann"})),
        ("bob", json!({"event": "burst", "who": "Bob"})),
        ("charge", json!({"event": "burst", "item": "prefab:charge"})),
        ("other", json!({"event": "burst", "item": "prefab:crate"})),
    ] {
        run(
            &mut s,
            "trigger.add",
            json!({"id": id, "when": when, "do": [
                {"command": "var.set", "params": {"name": id, "value": true}}]}),
        );
    }
    // A chain a game made: the first burst sets off one more, at Bob.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "chain", "when": {"event": "burst", "item": "prefab:charge"}, "do": [
            {"command": "burst.set_off", "params": {"entity": "Bob", "burst": {}}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    throw(&mut s, &item);
    let mut events = Vec::new();
    for _ in 0..120 {
        events.extend(step(&mut s, 1));
    }
    let by: Vec<&Value> = named(&events, "burst").iter().map(|e| &e["by"]).collect();
    assert_eq!(by, ["fuze", "command"]);
    let vars: Vec<&str> = s.current_world().vars.keys().map(String::as_str).collect();
    assert_eq!(vars, ["ann", "any", "charge"]);
}

#[test]
fn a_save_between_the_throw_and_the_burst_goes_on_alike() {
    // A drawn fuze: what the save must bring back is the draw.
    let mut s = world(json!([1, 2]), false);
    let item = charge(&mut s);
    run(&mut s, "sim.start", json!({}));
    throw(&mut s, &item);
    until(&mut s, "item_thrown", 60);
    step(&mut s, 20);
    let lit = state(&mut s)["bursts"].clone();
    assert_eq!(lit["fuzes"].as_array().unwrap().len(), 1);
    let save = run(&mut s, "sim.save", json!({}));
    let text = serde_json::to_string(&save).unwrap();
    let mut other = Session::new(World::new("another", 0));
    run(
        &mut other,
        "sim.load",
        json!({"save": serde_json::from_str::<Value>(&text).unwrap()}),
    );
    assert_eq!(state(&mut other)["bursts"], lit);
    let mut went_off = 0;
    for _ in 0..150 {
        let (a, b) = (step(&mut s, 1), step(&mut other, 1));
        assert_eq!(a, b);
        went_off += named(&a, "burst").len();
        assert_eq!(state(&mut s)["hash"], state(&mut other)["hash"]);
    }
    assert_eq!(went_off, 1);
    // The journal of the whole play ends on the same state, a burst by command in it.
    run(
        &mut s,
        "burst.set_off",
        json!({"at": [0, 1, -4], "burst": {"pressure": {"charge_kg": 0.1, "end_m": 5}}}),
    );
    step(&mut s, 30);
    let replay = s.journal().unwrap().clone().replay(None).unwrap();
    assert_eq!(replay.divergence, None);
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
    let mut s = world(json!([1, 1]), false);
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

#[test]
fn a_card_says_what_its_round_raises_on_a_surface() {
    // Two worlds alike but for the card: on the ground, of no material, and on steel.
    let shown = |impact: Value| {
        let mut s = world(json!([1, 1]), false);
        let mut card = json!({"id": "ball", "name": "a ball", "calibre": "wide",
            "mass_kg": 0.01, "muzzle_velocity_mps": 800, "ballistic_coefficient": 200});
        if !impact.is_null() {
            card["impact"] = impact;
        }
        s.set_ammo_catalog(vec![serde_json::from_value(card).unwrap()]);
        run(
            &mut s,
            "entity.add",
            json!({"name": "Gun", "position": [20, 0, 0], "components": [
                {"type": "launcher", "ammo": "ball", "dispersion_mrad": 0,
                 "muzzle_height_m": 1.5}]}),
        );
        run(&mut s, "sim.start", json!({}));
        run(
            &mut s,
            "sim.fire",
            json!({"entity": "Gun", "yaw_deg": 0, "pitch_deg": -20}),
        );
        step(&mut s, 5);
        (sources(&mut s), state(&mut s)["problems"].clone())
    };
    assert_eq!(shown(Value::Null).0.len(), 1);
    assert_eq!(shown(json!({"effect": "none"})), (vec![], json!([])));
    let sparks = shown(json!({"effect": "sparks"}));
    assert_eq!(sparks, (vec!["impact".to_owned()], json!([])));
    // One the world does not have shows nothing, and that is said.
    let (nothing, said) = shown(json!({"effect": "no_such"}));
    assert!(nothing.is_empty());
    let said = said.to_string();
    assert!(
        said.contains("`ball`") && said.contains("`no_such`"),
        "{said}"
    );
    // A surface it does not meet changes nothing.
    assert_eq!(
        shown(json!({"by_surface": {"steel": {"effect": "none"}}}))
            .0
            .len(),
        1
    );
}
