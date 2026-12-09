//! Spall through a session's commands (`docs/design/ballistics.md`, *Spall*): a material's
//! `spall` block is data a command sets, a plate of that material throws fragments into the
//! zone behind it and a trigger catches it, a trigger on `plate_failed` fires once at the
//! limit, the bad numbers of the block are refused by name, and a journal replays a shot that
//! spalls to the same hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Material, Terrain, TerrainSource, Wear, World};
use serde_json::{Value, json};

fn m(resistance_mpa: f64, wear: Option<Wear>) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard: true,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 0.0,
        density_kg_m3: None,
        wear,
    }
}

/// A ceramic tile that wears: it loses a hundredth of a millimetre of effective thickness
/// per joule within 25 mm of the impact, and fails after 2500 J in all.
fn ceramic_wear() -> Wear {
    Wear {
        radius_m: 0.025,
        loss_m_per_j: 1e-5,
        fails_after_j: Some(2500.0),
    }
}

/// A flat range of 512 m without wind: sheet steel and a ceramic that wears, none of which
/// spalls.
fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.materials
        .insert("ceramic".into(), m(5000.0, Some(ceramic_wear())));
    w.materials.insert("sheet_steel".into(), m(5400.0, None));
    w
}

/// The block of a steel plate that spalls, as a command takes it and the document writes it:
/// eight fragments of half a gram at 150 m/s, in a cone of 20 degrees, each going 5 cm through
/// tissue (a whole number for `fragments`, a float for the rest, as the file has them).
fn block() -> Value {
    json!({"fragments": 8, "mass_kg": 0.0005, "speed_mps": 150.0, "cone_deg": 20.0,
           "depth_m": 0.05})
}

/// The block with one of its numbers replaced.
fn block_with(field: &str, value: Value) -> Value {
    let mut b = block();
    b[field] = value;
    b
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// Sets `name` up as a plate of `resistance_mpa` that spalls as `spall` says (`null`: it
/// throws nothing), and gives the command's answer.
fn set_material(s: &mut Session, name: &str, resistance_mpa: f64, spall: Option<Value>) -> Value {
    let mut params = json!({"name": name, "resistance_mpa": resistance_mpa, "hard": true});
    match spall {
        Some(block) => params["spall"] = block,
        None => params["spall"] = Value::Null,
    }
    run(s, "material.set", params)
}

/// A 5.56 with a steel tip that goes 25 cm through tissue, on a post at `at` that fires
/// from 1.4 m.
fn add_gun(s: &mut Session, name: &str, at: [f64; 3]) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": 0.25, "muzzle_height_m": 1.4}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A soldier with hit zones at `at`, turned `facing` degrees, wearing `plates` over the
/// front of the thorax.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], facing: f64, plates: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "rotation_y_deg": facing, "components": [
            {"type": "character"}, {"type": "health"}, {"type": "hit_zones"}, plates]}),
    )["id"]
        .as_u64()
        .unwrap()
}

fn a_vest(material: &str, thickness_m: f64) -> Value {
    json!({"type": "plates", "plates": [
        {"zone": "thorax", "facing": "front", "material": material, "thickness_m": thickness_m}]})
}

/// Adds a trigger `id` that waits for `when` and sets the variable of the same name to 1.
fn add_trigger(s: &mut Session, id: &str, when: Value) {
    run(
        s,
        "trigger.add",
        json!({"id": id, "when": when,
               "do": [{"command": "var.set", "params": {"name": id, "value": 1}}]}),
    );
}

/// Fires one round from `gun`, steps `ticks`, and gives the step's answer.
fn shoot(s: &mut Session, gun: u64, ticks: u64) -> Value {
    run(s, "sim.fire", json!({"entity": gun}));
    run(s, "sim.step", json!({"ticks": ticks}))
}

fn events<'a>(answer: &'a Value, event: &str) -> Vec<&'a Value> {
    answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == event)
        .collect()
}

fn names(answer: &Value) -> Vec<&str> {
    answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"].as_str().unwrap())
        .collect()
}

fn fired<'a>(answer: &'a Value, trigger: &str) -> Vec<&'a Value> {
    answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == trigger)
        .collect()
}

fn var(s: &mut Session, name: &str) -> Value {
    run(s, "scenario.inspect", json!({}))["vars"][name].clone()
}

fn health(s: &mut Session, id: u64) -> f64 {
    run(s, "entity.get", json!({"id": id}))["health"]["current"]
        .as_f64()
        .unwrap()
}

#[test]
fn a_plate_that_spalls_wounds_the_zone_behind_it_and_fires_a_trigger() {
    let mut s = Session::new(range());
    // The block is component data: a command gives a material one.
    let answer = set_material(&mut s, "spalling_steel", 5400.0, Some(block()));
    assert_eq!(answer["spall"], block(), "{answer}");
    assert_eq!(answer["created"], true);
    let gun = add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("spalling_steel", 0.02),
    );
    add_trigger(
        &mut s,
        "spat",
        json!({"event": "spall", "target": "Target"}),
    );
    add_trigger(&mut s, "any_spall", json!({"event": "spall"}));
    add_trigger(
        &mut s,
        "someone_else",
        json!({"event": "spall", "target": "Gun"}),
    );

    run(&mut s, "sim.start", json!({}));
    let answer = shoot(&mut s, gun, 10);
    // A trigger runs as its event comes, so what it does follows that event at once, before
    // the round's own `hit` of the same tick.
    assert_eq!(names(&answer), ["spall", "var", "var", "hit"], "{answer}");
    let [spall] = events(&answer, "spall")[..] else {
        panic!("{answer}")
    };
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    // The round stopped in the plate, as it does in steel that does not spall, and what the
    // plate threw came off its back first.
    assert_eq!(hit["plate"], "spalling_steel");
    assert_eq!(hit["zone"], "thorax");
    assert_eq!(spall["target"].as_u64(), Some(target), "{spall}");
    assert_eq!(spall["shooter"].as_u64(), Some(gun), "{spall}");
    assert_eq!(spall["projectile"], hit["projectile"]);
    assert_eq!(spall["zone"], "thorax");
    assert_eq!(spall["plate"], "spalling_steel");
    assert_eq!(spall["stopped"], true);
    assert_eq!(spall["fragments"], 8);
    assert_eq!(
        (spall["mass_kg"].as_f64(), spall["speed_mps"].as_f64()),
        (Some(0.0005), Some(150.0))
    );
    let each = 0.5 * 0.0005 * 150.0 * 150.0;
    assert_eq!(spall["energy_j"].as_f64(), Some(each), "{spall}");
    assert_eq!(
        spall["zones"],
        json!([
            ["thorax"],
            ["thorax"],
            ["thorax"],
            ["thorax"],
            ["thorax"],
            ["thorax"],
            ["thorax"],
            ["thorax"]
        ]),
        "{spall}"
    );
    assert_eq!(
        spall["exit_j"],
        json!([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        "{spall}"
    );
    // The body took the blow of the stopped round and the eight fragments.
    let energy_j = hit["energy_j"].as_f64().unwrap();
    let h = health(&mut s, target);
    assert!(
        (h - (100.0 - energy_j * 0.1 * 0.05 - 8.0 * each * 0.05)).abs() < 1e-9,
        "{h}"
    );
    assert!(
        h < 100.0 - energy_j * 0.1 * 0.05 - 2.0,
        "the spall cost: {h}"
    );
    // The triggers that wait for it fired, once; the one that waits for another's plate did
    // not.
    for id in ["spat", "any_spall"] {
        let runs = fired(&answer, id);
        assert_eq!(runs.len(), 1, "{id}: {answer}");
        assert_eq!(runs[0]["ok"], true);
        assert_eq!(var(&mut s, id), json!(1.0));
    }
    assert!(fired(&answer, "someone_else").is_empty(), "{answer}");
    assert!(events(&answer, "plate_failed").is_empty(), "{answer}");

    // The world lists the block, and the document writes it as it was given.
    let listed = run(&mut s, "material.list", json!({}));
    assert_eq!(
        listed["materials"]["spalling_steel"]["spall"],
        block(),
        "{listed}"
    );
    assert!(
        listed["materials"]["sheet_steel"].get("spall").is_none(),
        "{listed}"
    );
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"spall\": {"), "{text}");
}

#[test]
fn a_trigger_on_plate_failed_fires_once_at_the_limit() {
    let mut s = Session::new(range());
    let centre = add_gun(&mut s, "Centre", [0.0, 0.0, 0.0]);
    let beside = add_gun(&mut s, "Beside", [0.04, 0.0, 0.0]);
    let further = add_gun(&mut s, "Further", [0.08, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("ceramic", 0.02),
    );
    add_trigger(
        &mut s,
        "failed",
        json!({"event": "plate_failed", "target": "Target"}),
    );
    add_trigger(
        &mut s,
        "by_beside",
        json!({"event": "plate_failed", "who": "Beside"}),
    );
    add_trigger(
        &mut s,
        "by_centre",
        json!({"event": "plate_failed", "who": "Centre"}),
    );
    add_trigger(
        &mut s,
        "elsewhere",
        json!({"event": "plate_failed", "target": "Centre"}),
    );

    run(&mut s, "sim.start", json!({}));
    // 1670 J: under the 2500 J it takes to fail.
    let first = shoot(&mut s, centre, 10);
    assert_eq!(names(&first), ["hit"], "{first}");
    assert_eq!(events(&first, "hit")[0]["plate_failed"], false, "{first}");

    // A second hit beside the first: the plate has taken 3340 J and fails by it, once, said
    // before the round's own hit, and each trigger runs as the event comes.
    let second = shoot(&mut s, beside, 10);
    assert_eq!(
        names(&second),
        ["plate_failed", "var", "var", "hit"],
        "{second}"
    );
    let [failed] = events(&second, "plate_failed")[..] else {
        panic!("{second}")
    };
    assert_eq!(failed["target"].as_u64(), Some(target), "{failed}");
    assert_eq!(failed["shooter"].as_u64(), Some(beside), "{failed}");
    assert_eq!(failed["plate"], "ceramic");
    assert_eq!(events(&second, "hit")[0]["plate_failed"], true, "{second}");
    // The triggers that wait for it, by the character or by the round's own shooter, fired
    // once; the one that waits for another's plate, or for another's round, did not.
    for id in ["failed", "by_beside"] {
        let runs = fired(&second, id);
        assert_eq!(runs.len(), 1, "{id}: {second}");
        assert_eq!(runs[0]["ok"], true);
        assert_eq!(var(&mut s, id), json!(1.0));
    }
    assert!(fired(&second, "by_centre").is_empty(), "{second}");
    assert!(fired(&second, "elsewhere").is_empty(), "{second}");

    // The third round meets the thorax as if the soldier wore nothing there (it takes the
    // whole round and goes down by it): a plate that failed is said once.
    let third = shoot(&mut s, further, 10);
    assert_eq!(names(&third), ["hit", "down"], "{third}");
    assert!(events(&third, "hit")[0].get("plate").is_none(), "{third}");
    assert!(fired(&third, "failed").is_empty(), "{third}");
    let inspect = run(&mut s, "scenario.inspect", json!({}));
    assert_eq!(inspect["vars"]["failed"], json!(1.0));
    assert_eq!(inspect["vars"]["by_beside"], json!(1.0));
    assert!(inspect["vars"].get("by_centre").is_none(), "{inspect}");
    assert!(inspect["vars"].get("elsewhere").is_none(), "{inspect}");
}

#[test]
fn a_plate_whose_material_says_nothing_throws_no_spall() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("sheet_steel", 0.02),
    );
    add_trigger(&mut s, "spat", json!({"event": "spall"}));
    run(&mut s, "sim.start", json!({}));
    let answer = shoot(&mut s, gun, 10);
    assert_eq!(names(&answer), ["hit"], "{answer}");
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["plate"], "sheet_steel");
    let h = health(&mut s, target);
    assert!(
        (h - (100.0 - hit["energy_j"].as_f64().unwrap() * 0.1 * 0.05)).abs() < 1e-9,
        "{h}"
    );

    // The same plate made to spall between two shots throws from the next round on; taken
    // off again, it stops there. While the world plays the document is the one the play
    // started from: the running world is the one that changed.
    let answer = set_material(&mut s, "sheet_steel", 5400.0, Some(block()));
    assert_eq!(answer["created"], false);
    let answer = shoot(&mut s, gun, 10);
    assert_eq!(events(&answer, "spall").len(), 1, "{answer}");
    let given: gamecraft_world::Spall = serde_json::from_value(block()).unwrap();
    assert_eq!(
        s.current_world().material("sheet_steel").unwrap().spall,
        Some(given)
    );
    assert_eq!(s.document().material("sheet_steel").unwrap().spall, None);
    let answer = set_material(&mut s, "sheet_steel", 5400.0, None);
    assert!(answer.get("spall").is_none(), "{answer}");
    let answer = shoot(&mut s, gun, 10);
    assert!(events(&answer, "spall").is_empty(), "{answer}");
    assert_eq!(
        s.current_world().material("sheet_steel").unwrap().spall,
        None
    );
}

#[test]
fn the_bad_numbers_of_the_block_are_refused_by_name() {
    let mut s = Session::new(range());
    set_material(&mut s, "spalling_steel", 5400.0, Some(block()));
    for (field, value, needles) in [
        ("fragments", json!(0), vec!["spall.fragments", "1 to 16"]),
        ("mass_kg", json!(0.0), vec!["spall.mass_kg"]),
        ("speed_mps", json!(-1.0), vec!["spall.speed_mps"]),
        ("cone_deg", json!(0.0), vec!["spall.cone_deg"]),
        ("depth_m", json!(0.0), vec!["spall.depth_m"]),
        ("depth_m", json!(6.0), vec!["spall.depth_m"]),
        ("cone_deg", json!(95.0), vec!["spall.cone_deg"]),
        ("fragments", json!(1.5), vec!["spall"]),
    ] {
        refuse(
            &mut s,
            "material.set",
            json!({"name": "spalling_steel", "spall": block_with(field, value)}),
            &needles,
        );
    }
    // An empty block is not a block, and a field the block does not have is refused.
    refuse(
        &mut s,
        "material.set",
        json!({"name": "spalling_steel", "spall": {}}),
        &["`spall`", "missing field `fragments`"],
    );
    refuse(
        &mut s,
        "material.set",
        json!({"name": "spalling_steel", "spall": block_with("spread", json!(1.0))}),
        &["`spall`", "unknown field `spread`"],
    );
    // A trigger waits for an event by its name: a name that is none is refused, and the
    // events it may wait for list both new ones.
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "spat", "when": {"event": "spalled"},
               "do": [{"command": "var.set", "params": {"name": "spat", "value": 1}}]}),
        &["`when`", "unknown variant", "`spall`", "`plate_failed`"],
    );
}

#[test]
fn a_journal_replays_a_shot_that_spalls_to_the_same_hash() {
    // The same commands from the same document: two sessions give the same hash for the shot.
    let play = || {
        let mut s = Session::new(range());
        set_material(&mut s, "spalling_steel", 5400.0, Some(block()));
        let gun = add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
        let target = add_soldier(
            &mut s,
            "Target",
            [0.0, 0.0, -10.0],
            180.0,
            a_vest("spalling_steel", 0.02),
        );
        add_trigger(
            &mut s,
            "spat",
            json!({"event": "spall", "target": "Target"}),
        );
        run(&mut s, "sim.start", json!({}));
        run(&mut s, "sim.fire", json!({"entity": gun}));
        let answer = run(&mut s, "sim.step", json!({"ticks": 7}));
        (s, answer, target)
    };
    let (mut s, answer, target) = play();
    let (mut again, answer_again, _) = play();
    assert_eq!(events(&answer, "spall").len(), 1, "{answer}");
    assert_eq!(events(&answer, "hit")[0]["target"].as_u64(), Some(target));
    assert_eq!(names(&answer), ["spall", "var", "hit"], "{answer}");
    assert_eq!(answer_again["hash"], answer["hash"], "{answer_again}");
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["hash"], answer["hash"], "{state}");
    assert_eq!(
        again.run("sim.state", &json!({})).unwrap()["hash"],
        answer["hash"]
    );

    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(
        replay.session.current_world(),
        s.current_world(),
        "the replayed world is the recorded one"
    );
}
