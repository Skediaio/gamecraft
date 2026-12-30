//! A tourniquet through a session's commands (`docs/design/ballistics.md`, *Bleeding*): the
//! `treat` of `sim.input` starts an application, `sim.state` lists it under the one treated
//! and the tourniquets of a character, the step's answer says `treating` and `treated`, a
//! trigger on `treated` fires for its `$who` and `$target`, a journal replays it to the same
//! hash, and what is refused names the field and changes nothing. The other treatments, as
//! an item's data, are `healing.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

/// A flat range of 512 m without wind.
fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// A 5.56 with a steel tip that goes `depth` metres through tissue, on a post at `at` that
/// fires from `muzzle_height_m`, without spread.
fn add_gun(s: &mut Session, at: [f64; 3], muzzle_height_m: f64, depth: f64) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": "Gun", "position": at, "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "sound_range_m": 0, "diameter_mm": 5.7, "penetrator": 0.6,
            "tissue_depth_m": depth, "muzzle_height_m": muzzle_height_m}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

/// A soldier with the hit zones `zones` at `at`, facing north, and a `health` of 1000.
fn add_soldier(s: &mut Session, name: &str, at: [f64; 3], zones: Value) -> u64 {
    run(
        s,
        "entity.add",
        json!({"name": name, "position": at, "components": [
            {"type": "character"}, {"type": "health", "max": 1000, "current": 1000, "armor": 0},
            {"type": "hit_zones", "zones": zones}]}),
    )["id"]
        .as_u64()
        .unwrap()
}

fn events<'a>(answer: &'a Value, event: &str) -> Vec<&'a Value> {
    answer["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == event)
        .collect()
}

fn character(answer: &Value, id: u64) -> &Value {
    answer["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .unwrap_or_else(|| panic!("{answer}"))
}

/// The right thigh of a standing body of 1.8 m (`bleed_out.rs`): its axis 0.35 of the body's
/// radius (0.3 m) to the right. A round at 0.4 m, 0.105 m to the right, goes through it.
const THIGH_X_M: f64 = 0.105;
const THIGH_M: f64 = 0.4;
/// Where the medic stands from the one it treats: within its reach of 2 m.
const MEDIC_X_M: f64 = 1.5;

/// The `treat` of `sim.input` for `target`.
fn treat(target: u64, zone: &str, duration_s: f64) -> Value {
    json!({"target": target, "zone": zone, "kind": "tourniquet", "duration_s": duration_s})
}

#[test]
fn a_medic_ties_a_tourniquet_through_sim_input_and_a_journal_replays_it_to_the_same_hash() {
    let mut s = Session::new(range());
    // The thigh bleeds at 200 mL/min: down in tick 31501 without help.
    let gun = add_gun(&mut s, [THIGH_X_M, 0.0, 0.0], THIGH_M, 0.2);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([{"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
                "damage": 0.6, "limb": "leg_right", "bleed_ml_per_min": 200}]),
    );
    let medic = add_soldier(&mut s, "Medic", [MEDIC_X_M, 0.0, -10.0], json!([]));
    // The trigger on `treated` renames whoever applied it.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "dressed", "when": {"event": "treated", "target": "Target"},
               "do": [{"command": "entity.set", "params": {"id": "$who", "name": "MedicDone"}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 601}));
    assert_eq!(answer["tick"], json!(601), "{answer}");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    // By the end of tick 601: 601 * 200,000 / 3600 = 33,388 µL.
    assert_eq!(c["blood_lost_ml"], json!(33.388), "{state}");
    assert_eq!(c["bleed_ml_per_min"], json!(200.0), "{state}");
    assert_eq!(c["down_at_tick"], json!(31501), "{state}");
    assert!(c.get("tourniquets").is_none(), "{state}");
    assert!(c.get("treating").is_none(), "{state}");
    // A medic on the move treats nobody: refused, and the input is not stored either.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1, "treat": treat(target, "leg_right", 30.0)}),
        &["`entity`", "to move"],
    );
    // Standing still within reach, it starts the treatment: one command. The answer is the
    // stored input, which keeps no `treat`.
    let answer = run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": treat(target, "leg_right", 30.0)}),
    );
    assert_eq!(answer["entity"], json!(medic), "{answer}");
    assert!(answer.get("treat").is_none(), "{answer}");
    // The state lists the application under the one treated, to be done at 601 + 1800, and
    // under the treater as what it applies.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(
        c["treating"],
        json!({"treater": medic, "zone": "leg_right", "kind": "tourniquet", "started_tick": 601,
               "out_at_tick": 601, "done_at_tick": 2401, "progress": 0.0, "left_s": 30.0,
               "phase": "application"}),
        "{state}"
    );
    assert_eq!(
        character(&state, medic)["applying"],
        json!({"target": target, "zone": "leg_right", "kind": "tourniquet", "started_tick": 601,
               "out_at_tick": 601, "done_at_tick": 2401, "progress": 0.0, "left_s": 30.0,
               "phase": "application"}),
        "{state}"
    );
    let inputs: Vec<&Value> = state["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["entity"] == json!(medic))
        .collect();
    assert_eq!(inputs.len(), 1, "{state}");
    assert!(inputs[0].get("treat").is_none(), "{state}");
    // Thirty seconds on: `treating` (said when it started, at the tick that had just ended)
    // and `treated` in the answer, the trigger fired for `$who`, the thigh marked, nothing
    // bleeding and no down to wait for.
    // Thirty seconds on: `treating` (said when it started, at the tick that had just ended)
    // is in the first answer; halfway the progress is one half and nothing is applied until
    // it is done.
    let answer = run(&mut s, "sim.step", json!({"ticks": 900}));
    assert_eq!(answer["tick"], json!(1501), "{answer}");
    let [treating] = events(&answer, "treating")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treating).clone(),
        json!({"tick": 601, "event": "treating", "who": medic, "target": target,
               "zone": "leg_right", "kind": "tourniquet", "done_at_tick": 2401}),
        "{answer}"
    );
    assert_eq!(events(&answer, "treated").len(), 0, "{answer}");
    assert_eq!(
        character(&answer, target)["treating"]["progress"],
        json!(0.5),
        "{answer}"
    );
    assert_eq!(
        character(&answer, medic)["applying"]["progress"],
        json!(0.5),
        "{answer}"
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 900}));
    assert_eq!(answer["tick"], json!(2401), "{answer}");
    let [treated] = events(&answer, "treated")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (*treated).clone(),
        json!({"tick": 2401, "event": "treated", "who": medic, "target": target,
               "zone": "leg_right", "kind": "tourniquet", "down_at_tick": null}),
        "{answer}"
    );
    assert!(events(&answer, "down").is_empty(), "{answer}");
    let fired: Vec<&Value> = answer["fired"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["trigger"] == "dressed")
        .collect();
    assert_eq!(fired.len(), 1, "{answer}");
    assert_eq!(fired[0]["ok"], json!(true), "{answer}");
    assert_eq!(
        run(&mut s, "entity.get", json!({"id": medic}))["name"],
        "MedicDone"
    );
    let c = character(&answer, target);
    assert_eq!(c["tourniquets"], json!(["leg_right"]), "{answer}");
    assert_eq!(c["blood_lost_ml"], json!(133.333), "{answer}");
    assert_eq!(c["bleed_ml_per_min"], json!(0.0), "{answer}");
    assert!(c.get("down_at_tick").is_none(), "{answer}");
    assert!(c.get("treating").is_none(), "{answer}");
    assert!(
        character(&answer, medic).get("applying").is_none(),
        "{answer}"
    );
    // A journal replays the shot, the steps and the treatment to the same hash.
    let live = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let journal = s.journal().expect("a journal while playing");
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hash, live.as_str().unwrap());
    assert_eq!(
        replay.session.current_world(),
        s.current_world(),
        "the replayed world is the recorded one"
    );
    // The hash of the state before anything was 0 at tick 600 and is another now: the
    // application and the tourniquet are in it.
    // (By id: the trigger renamed the medic.)
    run(
        &mut s,
        "sim.input",
        json!({"entity": medic, "treat": treat(medic, "arm_left", 1.0)}),
    );
    let treating_hash = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let answer = run(&mut s, "sim.step", json!({"ticks": 60}));
    assert_ne!(answer["hash"], treating_hash);
    assert_eq!(
        events(&answer, "treated")[0]["down_at_tick"],
        json!(null),
        "{answer}"
    );
    assert_eq!(
        character(&answer, medic)["tourniquets"],
        json!(["arm_left"]),
        "{answer}"
    );
}

#[test]
fn what_is_refused_names_the_field_and_changes_nothing() {
    let mut s = Session::new(range());
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([{"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
                "damage": 0.6, "limb": "leg_right", "bleed_ml_per_min": 200},
               {"name": "abdomen", "from": 0.58, "to": 0.70, "radius": 0.57, "damage": 0.9,
                "bleed_ml_per_min": 250}]),
    );
    let medic = add_soldier(&mut s, "Medic", [MEDIC_X_M, 0.0, -10.0], json!([]));
    add_soldier(&mut s, "Second", [4.0, 0.0, -10.0], json!([]));
    let prop = add_gun(&mut s, [6.0, 0.0, -10.0], 1.0, 0.2);
    let bare = run(
        &mut s,
        "entity.add",
        json!({"name": "Dummy", "position": [7.0, 0.0, -10.0],
               "components": [{"type": "character"}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let gun = add_gun(&mut s, [THIGH_X_M, 0.0, 0.0], THIGH_M, 0.2);
    let head_gun = add_gun(&mut s, [0.0, 0.0, 0.0], 1.674, 0.2);
    let medic_head_gun = add_gun(&mut s, [MEDIC_X_M, 0.0, 0.0], 1.674, 0.2);
    run(&mut s, "sim.start", json!({}));
    let input = |treat: Value| json!({"entity": "Medic", "treat": treat});
    let with = |zone: &str| treat(target, zone, 5.0);

    // Truncal zones, a zone there is not, a kind there is not, the seconds.
    refuse(
        &mut s,
        "sim.input",
        input(with("abdomen")),
        &["`treat.zone`", "abdomen", "limb"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(with("thorax")),
        &["`treat.zone`", "thorax", "limb"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(with("foot")),
        &["`treat.zone`", "foot", "leg_right"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "kind": "tourniket",
                     "duration_s": 5}),
        ),
        &["`treat.kind`", "tourniket", "tourniquet"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "kind": "bandage",
                     "duration_s": 5}),
        ),
        &[
            "`treat.kind`",
            "bandage",
            "the kinds are tourniquet, dressing, splint, heal",
        ],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "kind": "tourniquet",
                     "duration_s": 601}),
        ),
        &["`treat.duration_s`", "601", "0 to 600"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "kind": "tourniquet",
                     "duration_s": -1}),
        ),
        &["`treat.duration_s`", "-1"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "kind": "tourniquet",
                     "duration_s": "5"}),
        ),
        &["`treat.duration_s`", "must be a number"],
    );
    // Fields of the object itself.
    refuse(
        &mut s,
        "sim.input",
        input(
            json!({"target": target, "zone": "leg_right", "kind": "tourniquet",
                     "duration_s": 5, "tightness": 1}),
        ),
        &[
            "`treat` takes target, zone, item, kind, duration_s, remove",
            "`tightness`",
        ],
    );
    // A target left out is the treater itself (2026-12-30, `design/ballistics.md`,
    // *Treatment by one key*): self-aid, shown in `treat_cmd.rs`. Here the medic is off the
    // ground after the rows above, so what is refused first is the stillness, as for any
    // treatment; a zone left out is the worst wound the kind goes on, in its own test below,
    // since it starts a treatment.
    refuse(
        &mut s,
        "sim.input",
        input(json!({"zone": "leg_right", "kind": "tourniquet", "duration_s": 5})),
        &["`entity` names", "to treat"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(json!({"target": target, "zone": "leg_right", "duration_s": 5})),
        &["`treat.duration_s` is given without `treat.kind`"],
    );
    // A kind without its seconds is the carried item of that kind (2026-12-30,
    // `design/ballistics.md`, *Treatment by one key*): the medic carries none, and the
    // sentence names the kind and the way out.
    refuse(
        &mut s,
        "sim.input",
        input(json!({"target": target, "zone": "leg_right", "kind": "tourniquet"})),
        &[
            "`treat.kind` is tourniquet",
            "carries no treatment item",
            "`treat.duration_s`",
        ],
    );
    // Out of reach: the medic is 1.5 m from the target, `Second` 4 m.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Second", "treat": treat(target, "arm_right", 5.0)}),
        &["`treat.target`", "4.00 m from the eye", "reaches 2"],
    );
    // Who is treated, and who treats: entities that are no body, or nobody.
    refuse(
        &mut s,
        "sim.input",
        input(treat(999, "leg_right", 5.0)),
        &["`treat.target`", "999"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(treat(prop, "leg_right", 5.0)),
        &["`treat.target`", "`character`"],
    );
    refuse(
        &mut s,
        "sim.input",
        input(treat(bare, "leg_right", 5.0)),
        &["`treat.target`", "`health`"],
    );
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": prop, "treat": with("leg_right")}),
        &["no `character`"],
    );
    // An input refused in its `treat` is not stored either: the medic has no input at all.
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "forward": 1, "treat": with("abdomen")}),
        &["`treat.zone`", "abdomen"],
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        !state["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["entity"] == json!(medic)),
        "{state}"
    );
    // The thigh bleeds; while the medic applies a tourniquet, another character cannot start
    // one on that zone, and after it is done nobody can put a second on it.
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(&mut s, "sim.input", input(with("leg_right")));
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["treating"]["treater"],
        json!(medic),
        "{state}"
    );
    let medic_text = format!("entity {medic}");
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Second", "treat": with("leg_right")}),
        &[
            "`treat.zone`",
            "applying",
            "tourniquet",
            medic_text.as_str(),
        ],
    );
    let answer = run(&mut s, "sim.step", json!({"ticks": 300}));
    assert_eq!(events(&answer, "treated").len(), 1, "{answer}");
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Second", "treat": with("leg_right")}),
        &["`treat.zone`", "tourniquet on already"],
    );
    // Downed: the target is not treated, the treater treats nobody.
    run(&mut s, "sim.fire", json!({"entity": medic_head_gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(events(&answer, "down").len(), 1, "{answer}");
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": target, "zone": "arm_left",
                "kind": "tourniquet", "duration_s": 5}}),
        &["`entity`", "down"],
    );
    run(&mut s, "sim.fire", json!({"entity": head_gun}));
    let answer = run(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(events(&answer, "down").len(), 1, "{answer}");
    refuse(
        &mut s,
        "sim.input",
        json!({"entity": "Second", "treat": with("leg_left")}),
        &["`treat.target`", "down"],
    );
}

#[test]
fn a_zone_left_out_is_the_worst_wound_the_kind_goes_on() {
    // 2026-12-30, `design/ballistics.md`, *Treatment by one key*: the thigh, the one that
    // bleeds; and the tourniquet is the one the kind names.
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, [THIGH_X_M, 0.0, 0.0], THIGH_M, 0.2);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        json!([{"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
                "damage": 0.6, "limb": "leg_right", "bleed_ml_per_min": 200}]),
    );
    add_soldier(&mut s, "Medic", [MEDIC_X_M, 0.0, -10.0], json!([]));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.fire", json!({"entity": gun}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Medic", "treat": {"target": target, "kind": "tourniquet", "duration_s": 5}}),
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let c = character(&state, target);
    assert_eq!(c["treating"]["zone"], json!("leg_right"), "{state}");
    assert_eq!(c["treating"]["kind"], json!("tourniquet"), "{state}");
    run(&mut s, "sim.step", json!({"ticks": 400}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        character(&state, target)["tourniquets"],
        json!(["leg_right"]),
        "{state}"
    );
}
