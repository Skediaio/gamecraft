//! Fragmentation through a session's commands: a launcher's `fragmentation` block is
//! component data a command sets, a round that breaks up in a soldier gives a `fragment`
//! event a trigger catches, the bad numbers of the block are refused by name, and a journal
//! replays the shot to the same hash (`design/ballistics.md`, *Bodies*).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Material, Terrain, TerrainSource, World};
use serde_json::{Value, json};

fn m(resistance_mpa: f64, hard: bool, ricochet_deg: f64, deflect_mrad_per_m: f64) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard,
        ricochet_deg,
        deflect_mrad_per_m,
        density_kg_m3: None,
        wear: None,
    }
}

/// A flat range of 512 m without wind, with a steel plate in its table.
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
        .insert("sheet_steel".into(), m(5400.0, true, 20.0, 100.0));
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The block of a 5.56 M193, as the document writes it (a whole number for `fragments`).
fn block() -> Value {
    json!({"reliable_above_mps": 823.0, "none_below_mps": 762.0, "after_depth_m": 0.12,
        "fragments": 4, "point_share": 0.6, "spread_m": 0.07, "fragment_depth_m": 0.08})
}

/// The block with one of its numbers replaced.
fn block_with(field: &str, value: Value) -> Value {
    let mut b = block();
    b[field] = value;
    b
}

/// The launcher of an M193 that goes `speed` metres per second, with a `fragmentation` block
/// of its own when `fragmentation` is given (`null`: none).
fn m193(speed: f64, fragmentation: Option<Value>) -> Value {
    let mut launcher = json!({"type": "launcher",
        "muzzle_velocity_mps": speed, "mass_kg": 0.00356, "ballistic_coefficient": 107.0,
        "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
        "sound_range_m": 0, "diameter_mm": 5.7, "tissue_depth_m": 0.25});
    if let Some(block) = fragmentation {
        launcher["fragmentation"] = block;
    }
    launcher
}

/// A post at `at` that fires the launcher from `muzzle_height_m`.
fn add_gun(s: &mut Session, at: [f64; 3], muzzle_height_m: f64, speed: f64) -> u64 {
    let mut launcher = m193(speed, Some(block()));
    launcher["muzzle_height_m"] = json!(muzzle_height_m);
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": at, "components": [launcher]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A soldier with hit zones at `at`, turned `facing` degrees.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], facing: f64) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "rotation_y_deg": facing, "components": [
            {"type": "character"}, {"type": "health"}, {"type": "hit_zones"}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// Starts, fires one round from `gun`, steps `ticks`, and gives the step's answer.
fn shoot(s: &mut Session, gun: u64, ticks: u64) -> Value {
    run(s, "sim.start", json!({}));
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

#[test]
fn a_round_that_breaks_up_gives_a_fragment_event_and_fires_a_trigger() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0], 1.404, 990.0);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -0.5], 0.0);
    run(
        &mut s,
        "trigger.add",
        json!({"id": "broke", "when": {"event": "fragment", "target": "Target"},
               "do": [{"command": "var.set", "params": {"name": "broke", "value": 1}}]}),
    );
    let answer = shoot(&mut s, gun, 60);
    let [fragment] = events(&answer, "fragment")[..] else {
        panic!("{answer}")
    };
    assert_eq!(fragment["projectile"], json!(1));
    assert_eq!(fragment["shooter"].as_u64(), Some(gun), "{fragment}");
    assert_eq!(fragment["target"].as_u64(), Some(target), "{fragment}");
    assert_eq!(fragment["zone"], "thorax");
    assert_eq!(fragment["fragments"], 4);
    assert_eq!(
        fragment["zones"],
        json!([["thorax"], ["thorax"], ["thorax"], ["thorax"]]),
        "{fragment}"
    );
    // Half a metre from the muzzle: it broke 12 cm into the thorax, at 72 % of its speed.
    let entry = fragment["entry_speed_mps"].as_f64().unwrap();
    let at_break = fragment["speed_mps"].as_f64().unwrap();
    assert!(entry > 985.0 && entry < 990.0, "{entry}");
    assert!(
        (at_break / entry - 0.52f64.sqrt()).abs() < 1e-9,
        "{at_break} {entry}"
    );
    let y = fragment["point"][1].as_f64().unwrap();
    assert!(y > 1.39 && y < 1.41, "{fragment}");
    // The point went on and stopped in the thorax: the hit of the round, as ever.
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    assert_eq!(hit["zone"], "thorax");
    assert!(hit.get("plate").is_none(), "{hit}");
    assert!(
        answer["events"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| ["fragment", "hit", "var"].contains(&e["event"].as_str().unwrap())),
        "{answer}"
    );
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "broke")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], true);
    assert_eq!(
        run(&mut s, "scenario.inspect", json!({}))["vars"]["broke"],
        json!(1.0)
    );
    // The block is document data: the launcher lists it as it was given.
    let listed = run(&mut s, "entity.get", json!({"id": gun}));
    assert_eq!(
        listed["components"][0]["fragmentation"],
        block(),
        "{listed}"
    );
    // The document writes it as it was given.
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"fragmentation\": {"), "{text}");
}

#[test]
fn the_bad_numbers_of_the_block_are_refused_by_name() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [0.0, 0.0, 0.0], 1.404, 990.0);
    let with = |field: &str, value: Value| m193(990.0, Some(block_with(field, value)));
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": with("reliable_above_mps", json!(0))}),
        &["launcher.fragmentation.reliable_above_mps"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": with("none_below_mps", json!(900.0))}),
        &[
            "launcher.fragmentation.none_below_mps",
            "reliable_above_mps",
        ],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": with("after_depth_m", json!(0.0))}),
        &["launcher.fragmentation.after_depth_m"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": with("fragments", json!(0))}),
        &["launcher.fragmentation.fragments", "1 to 16"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": with("point_share", json!(1.0))}),
        &["launcher.fragmentation.point_share"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": with("spread_m", json!(0.1))}),
        &["launcher.fragmentation.spread_m", "fragment_depth_m"],
    );
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": with("fragment_depth_m", json!(0.0))}),
        &["launcher.fragmentation.fragment_depth_m"],
    );
    // An empty block is not a block: the reader names the first number it misses.
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": m193(990.0, Some(json!({})))}),
        &[
            "field `fragmentation`",
            "missing field `reliable_above_mps`",
        ],
    );
    // Taken off while the world plays, the round holds together and the document no longer
    // prints the block; put back, it breaks again.
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -0.5], 0.0);
    run(&mut s, "sim.start", json!({}));
    run(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": m193(990.0, None)}),
    );
    // (While the world plays the document is the one the play started from; the running
    // world is the one that changed.)
    let text = s.current_world().to_json().unwrap();
    assert!(!text.contains("fragmentation"), "{text}");
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert!(events(&answer, "fragment").is_empty(), "{answer}");
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(target), "{hit}");
    run(
        &mut s,
        "entity.set_component",
        json!({"id": gun, "component": m193(990.0, Some(block()))}),
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(events(&answer, "fragment").is_empty(), "{answer}");
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert_eq!(events(&answer, "fragment").len(), 1, "{answer}");
    assert_eq!(events(&answer, "hit")[0]["target"].as_u64(), Some(target));
}

#[test]
fn a_journal_replays_a_shot_that_breaks_up_to_the_same_hash() {
    let mut s = Session::new(range());
    // Through the first one's right leg (both face the gun, so it is west of the line): the
    // point flies on after the break and stops a centimetre into the leg of the second.
    let gun = add_gun(&mut s, [-0.105, 0.0, 0.0], 0.4, 990.0);
    let first = add_soldier(&mut s, "First", [0.0, 0.0, -10.0], 180.0);
    let second = add_soldier(&mut s, "Second", [0.0, 0.0, -12.0], 180.0);
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 7}));
    let [fragment] = events(&answer, "fragment")[..] else {
        panic!("{answer}")
    };
    assert_eq!(fragment["target"].as_u64(), Some(first), "{fragment}");
    assert_eq!(fragment["zone"], "leg_right");
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["target"].as_u64(), Some(second), "{hit}");
    assert_eq!(hit["zone"], "leg_right");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let first_state = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(first))
        .unwrap_or_else(|| panic!("{state}"));
    assert!(
        first_state["limbs"]["leg_right"].as_f64() == Some(0.0),
        "{first_state}"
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
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
}
