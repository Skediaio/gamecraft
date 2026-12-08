//! The speed of a round at the barrel that fires it (`docs/design/ballistics.md`, *The
//! barrel*), through the commands: the same round from a 0.51 m and a 0.37 m barrel leaves at
//! the card's two speeds, and each shot fired as `query.aim` says passes where it aimed;
//! `sim.state` and `sim.fire` say the speed; a launcher of before answers as it did, to the
//! same hash; bad values name the card and the field.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Ammo, EntityId, World};
use serde_json::{Value, json};

/// A card: 922 m/s given at a 0.51 m barrel, `slope` m/s per metre of barrel from there.
fn card(slope: f64) -> Value {
    json!({
        "id": "m855", "name": "a ball round", "calibre": "5.56",
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "reference_barrel_m": 0.51, "velocity_per_barrel_m": slope
    })
}

/// The card's speed at a barrel, in closed form.
fn at(slope: f64, barrel_m: f64) -> f64 {
    922.0 + slope * (barrel_m - 0.51)
}

/// A card of a round that says nothing of a barrel.
fn flat() -> Value {
    json!({
        "id": "flat", "name": "a round without a barrel", "calibre": "5.56",
        "muzzle_velocity_mps": 800, "mass_kg": 0.004, "ballistic_coefficient": 135
    })
}

/// A blank: the report of a shot, nothing that flies.
fn blank() -> Value {
    json!({"id": "blank", "name": "a blank", "calibre": "5.56", "fires": "blank"})
}

/// 100 m/s at a 1 m barrel, 200 m/s less per metre of barrel: nothing leaves a 1.5 m barrel.
fn slow() -> Value {
    json!({
        "id": "slow", "name": "a slow round", "calibre": "5.56",
        "muzzle_velocity_mps": 100, "mass_kg": 0.02, "ballistic_coefficient": 50,
        "reference_barrel_m": 1.0, "velocity_per_barrel_m": -200.0
    })
}

fn cards(catalog: &[Value]) -> Vec<Ammo> {
    catalog
        .iter()
        .map(|card| serde_json::from_value(card.clone()).unwrap())
        .collect()
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A flat world without wind, two kilometres about the origin (a shot reaches 300 m and
/// what flies on), with the catalog handed over.
fn flat_world(name: &str, seed: u64, catalog: &[Value]) -> Session {
    let mut s = Session::new(World::new(name, seed));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 2048, "cell_m": 8}),
    );
    run(&mut s, "environment.set", json!({"wind_speed_mps": 0}));
    s.set_ammo_catalog(cards(catalog));
    s
}

/// A launcher without spread, firing north from 1.5 m up, with `fields` over its defaults.
fn launcher(fields: Value) -> Value {
    let mut all = json!({
        "type": "launcher", "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30,
        "reload_s": 2.5, "muzzle_height_m": 1.5, "max_flight_s": 60
    });
    for (key, value) in fields.as_object().unwrap() {
        all[key] = value.clone();
    }
    all
}

/// A launcher as a weapon slot holds it: a launcher component's fields without its `type`.
fn untagged(mut component: Value) -> Value {
    if let Some(object) = component.as_object_mut() {
        object.remove("type");
    }
    component
}

/// A thin, solid screen across `x`, standing on the ground with its face `range_m` metres
/// north (a shape stands on its entity's position).
fn screen(s: &mut Session, x: f64, range_m: f64) {
    run(
        s,
        "entity.add",
        json!({
            "name": format!("Screen {x}"),
            "position": [x, 0, -(range_m + 0.005)],
            "components": [{"type": "shape", "kind": "box", "size": [8, 30, 0.01], "solid": true}],
        }),
    );
}

/// A range with three posts at the origin, each on its own lane with a screen 300 m north:
/// `Rifle` (a 0.51 m barrel) and `Carbine` (a 0.37 m one) naming the round, and `Plain`, a
/// launcher of before (the round's numbers as its own, no barrel).
fn range(slope: f64) -> Session {
    let mut s = flat_world("Barrel", 7, &[card(slope)]);
    run(
        &mut s,
        "entity.add",
        json!({"name": "Rifle", "at": [0, 0], "components": [
            launcher(json!({"ammo": "m855", "barrel_m": 0.51}))
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Carbine", "at": [10, 0], "components": [
            launcher(json!({"ammo": "m855", "barrel_m": 0.37}))
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Plain", "at": [20, 0], "components": [
            launcher(json!({
                "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135
            }))
        ]}),
    );
    for x in [0.0, 10.0, 20.0] {
        screen(&mut s, x, 300.0);
    }
    s
}

/// The posts of [`range`]: the name, the lane and the barrel the shot leaves.
const LANES: [(&str, f64, f64); 3] = [
    ("Rifle", 0.0, 0.51),
    ("Carbine", 10.0, 0.37),
    ("Plain", 20.0, 0.51),
];

fn aim(s: &mut Session, name: &str, x: f64) -> Value {
    run(s, "query.aim", json!({"from": name, "to": [x, 1.5, -300]}))
}

/// Fires as `answer` says and returns the point the shot hit, within two seconds.
fn shoot(s: &mut Session, name: &str, answer: &Value) -> Value {
    let fired = run(
        s,
        "sim.fire",
        json!({"entity": name, "yaw_deg": answer["yaw_deg"], "pitch_deg": answer["pitch_deg"]}),
    );
    for _ in 0..120 {
        let stepped = run(s, "sim.step", json!({"ticks": 1, "hash": false}));
        if let Some(hit) = stepped["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["event"] == "hit")
        {
            return hit["point"].clone();
        }
    }
    let state = s.live().map(|sim| (sim.tick(), sim.projectiles().to_vec()));
    panic!("the {name}'s shot hit nothing: {answer:?}, fired {fired:?}, {state:?}");
}

/// The coordinate `at` of a point `[x, y, z]`.
fn axis(point: &Value, at: usize) -> f64 {
    point[at]
        .as_f64()
        .unwrap_or_else(|| panic!("no coordinate {at} in {point}"))
}

/// The `sim.state` entry of the character called `name`.
fn entry<'a>(state: &'a Value, name: &str) -> &'a Value {
    state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == name)
        .unwrap_or_else(|| panic!("sim.state lists no {name}: {state}"))
}

/// The id of the entity called `name` in the document.
fn named(s: &Session, name: &str) -> EntityId {
    s.document()
        .entities()
        .find(|e| e.name == name)
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("no entity named {name}"))
}

/// The number `field` of `answer`.
fn number(answer: &Value, field: &str) -> f64 {
    answer[field]
        .as_f64()
        .unwrap_or_else(|| panic!("no {field} in {answer}"))
}

/// `query.aim` flies the round at the launcher's barrel: the same round from a 0.51 m and a
/// 0.37 m barrel leaves at the card's two speeds, on the document and at tick 0 alike, and a
/// shot fired as it says passes the point aimed at; the slower round takes longer and drops
/// more, as the flight time says.
#[test]
fn query_aim_and_the_shot_follow_the_launchers_barrel() {
    // 500 m/s per metre: 922 m/s from the rifle, 852 m/s from the carbine.
    let slope = 500.0;
    let mut s = range(slope);
    let mut answers = Vec::new();
    for (name, x, barrel_m) in LANES {
        let answer = aim(&mut s, name, x);
        assert_eq!(
            answer["muzzle_velocity_mps"],
            json!(at(slope, barrel_m)),
            "{name}"
        );
        answers.push(answer);
    }
    run(&mut s, "sim.start", json!({}));
    for (at, (name, x, _)) in LANES.iter().enumerate() {
        // At tick 0 the running world answers the same, and the shot fired as it says passes
        // the point aimed at, on the screen.
        let live = aim(&mut s, name, *x);
        assert_eq!(live, answers[at], "{name}");
        let hit = shoot(&mut s, name, &live);
        assert!((axis(&hit, 0) - x).abs() <= 0.03, "{name}: {hit}");
        assert!((axis(&hit, 1) - 1.5).abs() <= 0.03, "{name}: {hit}");
        assert!((-301.0..-299.0).contains(&axis(&hit, 2)), "{name}: {hit}");
    }
    let (rifle, carbine, plain) = (&answers[0], &answers[1], &answers[2]);
    assert!(number(carbine, "time_of_flight_s") > number(rifle, "time_of_flight_s"));
    assert!(number(carbine, "drop_m") > number(rifle, "drop_m"));
    assert_eq!(
        number(plain, "time_of_flight_s"),
        number(rifle, "time_of_flight_s")
    );
    assert_eq!(number(plain, "drop_m"), number(rifle, "drop_m"));
    // As the flight time says: each takes 300 m over about its speed, a tenth at most
    // slower with the air, and the slower round the more so.
    for (answer, speed) in [(rifle, at(slope, 0.51)), (carbine, at(slope, 0.37))] {
        let flown = number(answer, "time_of_flight_s") * speed / 300.0;
        assert!((1.0..=1.3).contains(&flown), "{flown} for {answer}");
    }
    // The oracle bites: the carbine's aim, given to the rifle, passes centimetres off.
    let mut s = range(slope);
    run(&mut s, "sim.start", json!({}));
    let carbine = aim(&mut s, "Carbine", 10.0);
    let hit = shoot(&mut s, "Rifle", &carbine);
    assert!(
        (axis(&hit, 1) - 1.5).abs() > 0.04,
        "the shot passed as aimed: {hit}"
    );
}

/// `sim.state` says the speed of the next shot and `sim.fire` the speed of the shot, for a
/// character whose launcher names its rounds: the card's speed at the barrel for the round
/// that changes with it, the card's own number for one that does not, and nothing for a
/// blank.
#[test]
fn sim_state_and_sim_fire_say_the_speed_of_the_next_shot() {
    let mut s = flat_world("Carried", 7, &[card(300.0), flat(), blank()]);
    run(
        &mut s,
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"},
            launcher(json!({
                "barrel_m": 0.37, "magazine": 4,
                "loadout": [{"ammo": "m855", "n": 3}, {"ammo": "flat", "n": 1}]
            }))
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gunner", "at": [10, 0], "components": [
            {"type": "character"},
            launcher(json!({
                "barrel_m": 0.37, "magazine": 2,
                "loadout": [{"ammo": "blank", "n": 1}, {"ammo": "m855", "n": 1}]
            }))
        ]}),
    );
    run(&mut s, "sim.start", json!({}));
    let speed = |s: &mut Session, name: &str| {
        number(
            entry(&run(s, "sim.state", json!({})), name),
            "muzzle_velocity_mps",
        )
    };
    let fire = |s: &mut Session, name: &str| {
        run(
            s,
            "sim.fire",
            json!({"entity": name, "yaw_deg": 0, "pitch_deg": 0}),
        )
    };
    assert_eq!(speed(&mut s, "Scout"), at(300.0, 0.37));
    let carbine = at(300.0, 0.37);
    for (fired_at, next) in [(carbine, carbine), (carbine, carbine), (carbine, 800.0)] {
        let fired = fire(&mut s, "Scout");
        assert_eq!(fired["round"], json!("m855"), "{fired}");
        assert_eq!(fired["muzzle_velocity_mps"], json!(fired_at), "{fired}");
        assert!(fired["projectile"].is_u64(), "{fired}");
        run(&mut s, "sim.step", json!({"ticks": 7}));
        assert_eq!(speed(&mut s, "Scout"), next);
    }
    let fired = fire(&mut s, "Scout");
    assert_eq!(fired["round"], json!("flat"), "{fired}");
    assert_eq!(fired["muzzle_velocity_mps"], json!(800.0), "{fired}");
    // A blank flies nothing: no speed is said of the shot, and the round after it is the
    // card's at the barrel.
    let fired = fire(&mut s, "Gunner");
    assert_eq!(fired["round"], json!("blank"), "{fired}");
    assert_eq!(fired["projectile"], Value::Null, "{fired}");
    assert_eq!(fired["muzzle_velocity_mps"], Value::Null, "{fired}");
    run(&mut s, "sim.step", json!({"ticks": 7}));
    assert_eq!(speed(&mut s, "Gunner"), at(300.0, 0.37));
    let fired = fire(&mut s, "Gunner");
    assert_eq!(
        fired["muzzle_velocity_mps"],
        json!(at(300.0, 0.37)),
        "{fired}"
    );
}

/// A round that would leave a launcher's barrel at nothing is refused by name: a launcher
/// whose own round would, by `entity.add`; a launcher naming such a round by `query.aim` and
/// `sim.fire`, on the document and on the running world, with nothing fired and the magazine
/// standing.
#[test]
fn a_round_that_would_leave_at_nothing_is_refused_by_name() {
    let mut s = flat_world("Slow", 7, &[slow()]);
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Own", "at": [0, 0], "components": [
            launcher(json!({
                "muzzle_velocity_mps": 100, "barrel_m": 1.5,
                "reference_barrel_m": 1.0, "velocity_per_barrel_m": -200
            }))
        ]}),
        &["launcher.barrel_m", "0 m/s"],
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Short", "at": [0, 0], "components": [
            launcher(json!({"ammo": "slow", "barrel_m": 1.5}))
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Long", "at": [10, 0], "components": [
            launcher(json!({"ammo": "slow", "barrel_m": 0.5}))
        ]}),
    );
    let short = named(&s, "Short");
    // On the document.
    let needles = ["\"slow\"", "barrel_m", "0 m/s"];
    refuse(
        &mut s,
        "query.aim",
        json!({"from": "Short", "to": [0, 1.5, -100]}),
        &needles,
    );
    // The same round from a barrel it leaves: 100 + 200 * 0.5 = 200 m/s.
    let aimed = run(
        &mut s,
        "query.aim",
        json!({"from": "Long", "to": [10, 1.5, -100]}),
    );
    assert_eq!(aimed["muzzle_velocity_mps"], json!(200.0), "{aimed}");
    run(&mut s, "sim.start", json!({}));
    refuse(
        &mut s,
        "query.aim",
        json!({"from": "Short", "to": [0, 1.5, -100]}),
        &needles,
    );
    let before = s.live().unwrap().state_hash();
    refuse(
        &mut s,
        "sim.fire",
        json!({"entity": "Short", "yaw_deg": 0, "pitch_deg": 0}),
        &needles,
    );
    assert_eq!(s.live().unwrap().state_hash(), before);
    assert_eq!(s.live().unwrap().last_shot(short), None);
    let magazine = s.live().unwrap().magazine_of(short).unwrap();
    assert_eq!((magazine.left, magazine.shots), (30, 0));
    // A launcher that names the round can be added to the running world: the catalog is the
    // host's, and the pull is where it is refused.
    run(
        &mut s,
        "entity.add",
        json!({"name": "Again", "at": [20, 0], "components": [
            launcher(json!({"ammo": "slow", "barrel_m": 1.5}))
        ]}),
    );
    refuse(
        &mut s,
        "query.aim",
        json!({"from": "Again", "to": [20, 1.5, -100]}),
        &needles,
    );
    // A card the host hands over with a change and no barrel it counts from is not kept:
    // the launcher that names its round is refused, naming the round.
    s.set_ammo_catalog(cards(&[json!({
        "id": "loose", "name": "a change without a reference", "calibre": "5.56",
        "muzzle_velocity_mps": 900, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "velocity_per_barrel_m": 300
    })]));
    assert!(s.document().ammo("loose").is_none());
    let added = s.run(
        "entity.add",
        &json!({"name": "Loose", "at": [30, 0], "components": [
            launcher(json!({"ammo": "loose", "barrel_m": 0.5}))
        ]}),
    );
    // Either the world refuses the launcher that names it, or the shot does.
    let said = match added {
        Ok(_) => s
            .run(
                "sim.fire",
                &json!({"entity": "Loose", "yaw_deg": 0, "pitch_deg": 0}),
            )
            .err()
            .map(|e| e.to_string()),
        Err(e) => Some(e.to_string()),
    };
    assert!(
        said.as_deref().is_some_and(|e| e.contains("\"loose\"")),
        "{said:?}"
    );
}

/// Bad values name the card and the field: a barrel of nought or less, one of more than
/// twenty metres, a reference of nought, a change without a reference and one beyond the
/// bound, on a launcher and in a weapon slot.
#[test]
fn bad_values_name_the_card_and_the_field() {
    let mut s = range(300.0);
    for (fields, needles) in [
        (json!({"barrel_m": -1.0}), &["launcher.barrel_m"][..]),
        (json!({"barrel_m": 0.0}), &["launcher.barrel_m"][..]),
        (json!({"barrel_m": 21.0}), &["launcher.barrel_m"][..]),
        (
            json!({"reference_barrel_m": 0.0}),
            &["launcher.reference_barrel_m"][..],
        ),
        (
            json!({"velocity_per_barrel_m": 300.0}),
            &[
                "launcher.velocity_per_barrel_m",
                "launcher.reference_barrel_m",
            ][..],
        ),
        (
            json!({"reference_barrel_m": 0.51, "velocity_per_barrel_m": 20000.0}),
            &["launcher.velocity_per_barrel_m"][..],
        ),
    ] {
        refuse(
            &mut s,
            "entity.add",
            json!({"name": "Bad", "at": [40, 0], "components": [launcher(fields.clone())]}),
            needles,
        );
        // The same in a weapon slot, named from there.
        refuse(
            &mut s,
            "entity.add",
            json!({"name": "Bad", "at": [40, 0], "components": [
                {"type": "character"},
                {"type": "weapons", "slots": [
                    {"name": "slot", "launcher": untagged(launcher(fields))}
                ], "active": 0}
            ]}),
            needles,
        );
    }
}

/// A launcher of before answers as it did: its `query.aim` is the card's number with the
/// elevation, time and drop it always gave; the same launcher saying a barrel while its round
/// says nothing of barrels gets the same answer, bit for bit, and so does the round that
/// changes with the barrel, fired from the barrel its card names. (Its state hash is the
/// pinned ones': a world that says no barrel has the text it had.)
#[test]
fn a_launcher_of_before_answers_as_it_did() {
    let own = json!({
        "muzzle_velocity_mps": 922, "mass_kg": 0.004, "ballistic_coefficient": 135,
        "dispersion_mrad": 0.5
    });
    let with = |mut all: Value, fields: Value| {
        for (key, value) in fields.as_object().unwrap() {
            all[key] = value.clone();
        }
        all
    };
    let cases = [
        ("the launcher of before", own.clone()),
        (
            "a barrel alone",
            with(own.clone(), json!({"barrel_m": 0.2})),
        ),
        (
            "the card at its reference barrel",
            with(own.clone(), json!({"ammo": "m855", "barrel_m": 0.51})),
        ),
        (
            "its own card at its reference barrel",
            with(
                own,
                json!({
                    "barrel_m": 0.51, "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300.0
                }),
            ),
        ),
    ];
    let mut answers = Vec::new();
    for (which, launcher_json) in cases {
        let mut s = flat_world("One", 11, &[card(300.0)]);
        run(
            &mut s,
            "entity.add",
            json!({"name": "Gun", "at": [0, 0], "components": [launcher(launcher_json)]}),
        );
        screen(&mut s, 0.0, 300.0);
        let answer = aim(&mut s, "Gun", 0.0);
        assert_eq!(
            answer["muzzle_velocity_mps"],
            json!(922.0),
            "{which}: {answer}"
        );
        answers.push(answer);
        run(&mut s, "sim.start", json!({}));
        for _ in 0..4 {
            run(
                &mut s,
                "sim.fire",
                json!({"entity": "Gun", "yaw_deg": 0.5, "pitch_deg": 0.3}),
            );
            run(&mut s, "sim.step", json!({"ticks": 9}));
        }
        // The last two shots are still in flight after the fourth burst (the first two hit
        // the screen 24 ticks after they left).
        assert_eq!(s.live().unwrap().projectiles().len(), 2);
    }
    for (which, answer) in answers.iter().enumerate().skip(1) {
        assert_eq!(answer, &answers[0], "the answer of {which}");
    }
}

/// `query.flight_table` flies the launcher's own round at its barrel, and refuses one that
/// would leave at nothing.
#[test]
fn query_flight_table_flies_the_launchers_own_round_at_its_barrel() {
    let mut s = Session::new(World::new("Table", 3));
    let mut table = |fields: Value| {
        run(
            &mut s,
            "query.flight_table",
            json!({"launcher": launcher(fields), "max_range_m": 300}),
        )
    };
    let plain = table(json!({"muzzle_velocity_mps": 922, "ballistic_coefficient": 135}));
    let short = table(json!({
        "muzzle_velocity_mps": 922, "ballistic_coefficient": 135, "barrel_m": 0.37,
        "reference_barrel_m": 0.51, "velocity_per_barrel_m": 300
    }));
    assert_eq!(number(&plain, "muzzle_velocity_mps"), 922.0);
    assert!((number(&short, "muzzle_velocity_mps") - at(300.0, 0.37)).abs() < 1e-9);
    assert_eq!(number(&short["rows"][0], "range_m"), 0.0);
    assert_eq!(
        number(&short["rows"][0], "speed_mps"),
        number(&short, "muzzle_velocity_mps")
    );
    // The slower round loses more of what a table shows: at 300 m it is no faster.
    assert!(number(&short["rows"][3], "speed_mps") < number(&plain["rows"][3], "speed_mps"));
    assert!(number(&short["rows"][3], "drop_m") > number(&plain["rows"][3], "drop_m"));
    refuse(
        &mut s,
        "query.flight_table",
        json!({"launcher": launcher(json!({
            "muzzle_velocity_mps": 100, "barrel_m": 1.5, "reference_barrel_m": 1.0,
            "velocity_per_barrel_m": -200
        }))}),
        &["launcher.barrel_m", "0 m/s"],
    );
}

/// `component.list` describes the barrel of a launcher, its three fields without defaults,
/// and its example, which gives the barrel, is a component a world takes.
#[test]
fn component_list_describes_the_barrel() {
    let mut s = flat_world("List", 1, &[]);
    let list = run(&mut s, "component.list", json!({}));
    let launcher = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "launcher")
        .unwrap();
    let field = |name: &str| {
        launcher["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap_or_else(|| panic!("no {name}: {launcher}"))
    };
    for name in ["barrel_m", "reference_barrel_m"] {
        assert_eq!(field(name)["default"], Value::Null, "{name}");
        assert_eq!(field(name)["unit"], json!("m"), "{name}");
        assert!(
            field(name)["doc"].as_str().unwrap().contains("barrel"),
            "{name}"
        );
    }
    assert!(
        field("barrel_m")["doc"]
            .as_str()
            .unwrap()
            .contains("rifled")
    );
    let change = field("velocity_per_barrel_m");
    assert_eq!(change["default"], Value::Null);
    assert!(
        change["doc"].as_str().unwrap().contains("per metre"),
        "{change}"
    );
    let example = launcher["example"].clone();
    assert_eq!(example["barrel_m"], json!(0.508), "{example}");
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0, 0], "components": [example]}),
    );
}
