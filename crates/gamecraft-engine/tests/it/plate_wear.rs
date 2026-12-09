//! Plates that wear through a session's commands (`docs/design/ballistics.md`, *Plates wear*):
//! a round that a plate stops wears it, the next one at the same spot goes through, a plate
//! that took the energy its material names fails and says so, `entity.get` and `sim.state`
//! list the wear, a game master sets it and replaces a plate while playing, what is refused
//! names the parameter, and a journal replays it to the same hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Material, Wear, World};
use serde_json::{Value, json};

fn m(
    resistance_mpa: f64,
    ricochet_deg: f64,
    deflect_mrad_per_m: f64,
    wear: Option<Wear>,
) -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa,
        hard: true,
        ricochet_deg,
        deflect_mrad_per_m,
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

/// A flat range of 512 m without wind: ceramic that wears, and steel that does not.
fn range() -> World {
    let mut w = World::new("Range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w.materials
        .insert("ceramic".into(), m(5000.0, 0.0, 0.0, Some(ceramic_wear())));
    w.materials
        .insert("sheet_steel".into(), m(5400.0, 0.0, 0.0, None));
    w
}

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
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

fn a_vest(material: &str) -> Value {
    json!({"type": "plates", "plates": [
        {"zone": "thorax", "facing": "front", "material": material, "thickness_m": 0.02}]})
}

/// A second vest over the abdomen, for the ordinal: two plates the component lists.
fn two_plates() -> Value {
    json!({"type": "plates", "plates": [
        {"zone": "thorax", "facing": "front", "material": "ceramic", "thickness_m": 0.02},
        {"zone": "thorax", "facing": "front", "material": "sheet_steel", "thickness_m": 0.00635},
        {"zone": "abdomen", "facing": "front", "material": "ceramic", "thickness_m": 0.02}]})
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

fn character(answer: &Value, id: u64) -> &Value {
    answer["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .unwrap_or_else(|| panic!("{answer}"))
}

/// Fires one round from `gun` and steps until it landed and the gun is ready again.
fn shoot(s: &mut Session, gun: u64) -> Value {
    run(s, "sim.fire", json!({"entity": gun, "yaw_deg": 0}));
    run(s, "sim.step", json!({"ticks": 10}))
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

#[test]
fn a_plate_wears_where_a_round_stopped_in_it_and_the_next_round_at_that_spot_goes_through() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("ceramic"),
    );
    run(&mut s, "sim.start", json!({}));

    // A fresh plate lists nothing: the answer is what it was.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(character(&state, target).get("plates").is_none(), "{state}");
    assert!(
        run(&mut s, "entity.get", json!({"id": target}))
            .get("plates")
            .is_none()
    );

    // The first round: stopped, and the hit says how worn the plate is.
    let answer = shoot(&mut s, gun);
    assert_eq!(names(&answer), ["hit"], "{answer}");
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["plate"], "ceramic");
    assert_eq!(hit["plate_failed"], false);
    let energy_j = hit["energy_j"].as_f64().unwrap();
    let wear = hit["plate_wear"].as_f64().unwrap();
    assert!(
        close(wear, energy_j * 1e-5 / 0.02, 1e-12),
        "{wear} {energy_j}"
    );
    assert!(wear > 0.8 && wear < 0.9, "{wear}");

    // Both listings say the same of it.
    for listed in [
        character(&run(&mut s, "sim.state", json!({"hash": false})), target)["plates"].clone(),
        run(&mut s, "entity.get", json!({"id": target}))["plates"].clone(),
    ] {
        let [plate] = listed.as_array().unwrap().as_slice() else {
            panic!("{listed}")
        };
        assert_eq!(
            (
                plate["index"].as_u64(),
                plate["zone"].as_str(),
                plate["material"].as_str()
            ),
            (Some(0), Some("thorax"), Some("ceramic"))
        );
        assert_eq!(plate["thickness_m"], 0.02);
        assert_eq!(plate["hits"], 1);
        assert_eq!(plate["absorbed_j"].as_f64(), Some(energy_j));
        assert_eq!(plate["wear"].as_f64(), Some(wear));
        assert_eq!(
            (plate["uniform"].as_f64(), plate["failed"].clone()),
            (Some(0.0), json!(false))
        );
        let [spot] = plate["spots"].as_array().unwrap().as_slice() else {
            panic!("{listed}")
        };
        assert_eq!(spot["lost_m"].as_f64(), Some(energy_j * 1e-5));
        assert!(
            close(spot["along"].as_f64().unwrap(), 1.4 / 1.8, 0.01)
                && spot["front"].as_f64().unwrap() > 0.18,
            "{spot}"
        );
    }

    // The second round, the same spot: 16.7 mm of 20 are gone, and it goes through into the
    // thorax.
    let answer = shoot(&mut s, gun);
    assert_eq!(names(&answer), ["penetrate", "hit"], "{answer}");
    let [through] = events(&answer, "penetrate")[..] else {
        panic!("{answer}")
    };
    assert_eq!(
        (through["material"].as_str(), through["zone"].as_str()),
        (Some("ceramic"), Some("thorax"))
    );
    let cost = 5000.0 * (0.02 - energy_j * 1e-5);
    let e = through["entry_energy_j"].as_f64().unwrap() * 0.6
        / gamecraft_sim::penetrate::front_mm2(5.7);
    let expected = through["entry_energy_j"].as_f64().unwrap() * (1.0 - cost / e);
    let out_j = through["energy_j"].as_f64().unwrap();
    assert!(
        (out_j - expected).abs() <= 2.5e-3 * expected,
        "{out_j} against {expected}"
    );
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert!(
        hit.get("plate").is_none() && hit.get("plate_wear").is_none(),
        "{hit}"
    );
    assert_eq!(hit["zone"], "thorax");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let plate = &character(&state, target)["plates"][0];
    assert_eq!(
        (plate["hits"].as_u64(), plate["wear"].as_f64()),
        (Some(2), Some(1.0))
    );
    assert_eq!(plate["spots"].as_array().unwrap().len(), 2);
    // What the plate took of the second round is what that round lost in it.
    let entry = through["entry_energy_j"].as_f64().unwrap();
    assert_eq!(
        plate["absorbed_j"].as_f64(),
        Some(energy_j + (entry - out_j))
    );
}

#[test]
fn a_game_master_sets_the_wear_and_replaces_the_plate_while_playing() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("ceramic"),
    );
    run(&mut s, "sim.start", json!({}));
    shoot(&mut s, gun);

    // Three quarters gone everywhere, what the hit left forgotten: the answer and the state
    // agree.
    let answer = run(
        &mut s,
        "plate.set_wear",
        json!({"entity": "Target", "zone": "thorax", "wear": 0.75}),
    );
    let plate = &answer["plate"];
    assert_eq!(answer["entity"], target);
    assert_eq!(
        (
            plate["wear"].as_f64(),
            plate["uniform"].as_f64(),
            plate["hits"].as_u64(),
            plate["failed"].clone()
        ),
        (Some(0.75), Some(0.75), Some(0), json!(false))
    );
    assert!(plate["spots"].as_array().unwrap().is_empty(), "{answer}");
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(character(&state, target)["plates"][0]["wear"].clone(), 0.75);
    let hash_set = state["hash"].as_str().unwrap().to_owned();

    // The next round meets the 5 mm that are left, and goes through.
    let answer = shoot(&mut s, gun);
    assert_eq!(names(&answer), ["penetrate", "hit"], "{answer}");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let plate = &character(&state, target)["plates"][0];
    assert_eq!(plate["hits"], 1);
    assert!(plate["wear"].as_f64().unwrap() > 0.75);

    // A fresh plate: nothing is kept of the old one, the state lists nothing, and the next
    // round is stopped by the whole thickness again.
    let answer = run(
        &mut s,
        "plate.replace",
        json!({"entity": target, "zone": "thorax"}),
    );
    assert_eq!(
        (
            answer["plate"]["wear"].as_f64(),
            answer["plate"]["hits"].as_u64()
        ),
        (Some(0.0), Some(0))
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(character(&state, target).get("plates").is_none(), "{state}");
    let answer = shoot(&mut s, gun);
    assert_eq!(names(&answer), ["hit"], "{answer}");
    let wear = events(&answer, "hit")[0]["plate_wear"].as_f64().unwrap();
    assert!(wear > 0.8 && wear < 0.9, "{wear}");
    // The wear a game master set is in the state hash: setting it changed the hash, and the
    // same set again does not.
    let before = run(&mut s, "sim.state", json!({}))["hash"]
        .as_str()
        .unwrap()
        .to_owned();
    run(
        &mut s,
        "plate.set_wear",
        json!({"entity": target, "zone": "thorax", "wear": 0.2}),
    );
    let after = run(&mut s, "sim.state", json!({}))["hash"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(before, after);
    run(
        &mut s,
        "plate.set_wear",
        json!({"entity": target, "zone": "thorax", "wear": 0.2}),
    );
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["hash"]
            .as_str()
            .unwrap(),
        after
    );
    assert_ne!(
        hash_set, before,
        "the wear set before is not the hit's wear"
    );
}

#[test]
fn a_plate_fails_after_the_energy_its_material_names_and_says_so() {
    let mut s = Session::new(range());
    let centre = add_gun(&mut s, "Centre", [0.0, 0.0, 0.0]);
    let beside = add_gun(&mut s, "Beside", [0.04, 0.0, 0.0]);
    let further = add_gun(&mut s, "Further", [0.08, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("ceramic"),
    );
    run(&mut s, "sim.start", json!({}));

    // 1670 J: under the 2500 J it takes to fail.
    let answer = shoot(&mut s, centre);
    assert_eq!(events(&answer, "hit")[0]["plate_failed"], false, "{answer}");
    let first = events(&answer, "hit")[0]["energy_j"].as_f64().unwrap();

    // A second hit beside the first: the plate has taken 3340 J and fails by it.
    let answer = shoot(&mut s, beside);
    assert_eq!(names(&answer), ["plate_failed", "hit"], "{answer}");
    let [failed] = events(&answer, "plate_failed")[..] else {
        panic!("{answer}")
    };
    assert_eq!(failed["target"], target);
    // The round that made it fail is the one from beside, and it says whose it is.
    assert_eq!(failed["shooter"], beside);
    assert_eq!(
        (failed["zone"].as_str(), failed["plate"].as_str()),
        (Some("thorax"), Some("ceramic"))
    );
    assert_eq!(failed["fails_after_j"], 2500.0);
    let second = events(&answer, "hit")[0]["energy_j"].as_f64().unwrap();
    assert_eq!(failed["absorbed_j"].as_f64(), Some(first + second));
    assert_eq!(events(&answer, "hit")[0]["plate_failed"], true);
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["plates"][0]["failed"].clone(),
        true
    );

    // The third round meets the thorax as if the soldier wore nothing there.
    let answer = shoot(&mut s, further);
    let [hit] = events(&answer, "hit")[..] else {
        panic!("{answer}")
    };
    assert_eq!(hit["zone"], "thorax");
    assert!(hit.get("plate").is_none(), "{hit}");
    assert_eq!(events(&answer, "penetrate").len(), 0);
    assert_eq!(events(&answer, "plate_failed").len(), 0, "once");

    // The game master cannot talk a failed plate sound again by half: the share is set, the
    // failure stays until the plate is replaced.
    let answer = run(
        &mut s,
        "plate.set_wear",
        json!({"entity": "Target", "zone": "thorax", "wear": 0.0}),
    );
    assert_eq!(answer["plate"]["failed"], false, "{answer}");
}

#[test]
fn the_ordinal_names_the_nth_plate_over_the_zone() {
    let mut s = Session::new(range());
    add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
    let target = add_soldier(&mut s, "Target", [0.0, 0.0, -10.0], 180.0, two_plates());
    run(&mut s, "sim.start", json!({}));
    let answer = run(
        &mut s,
        "plate.set_wear",
        json!({"entity": "Target", "zone": "thorax", "plate": 0, "wear": 0.5}),
    );
    assert_eq!(answer["plate"]["index"], 0);
    assert_eq!(answer["plate"]["material"], "ceramic");
    let answer = run(
        &mut s,
        "plate.set_wear",
        json!({"entity": "Target", "zone": "abdomen", "wear": 0.25}),
    );
    assert_eq!(
        (
            answer["plate"]["index"].as_u64(),
            answer["plate"]["zone"].as_str()
        ),
        (Some(2), Some("abdomen"))
    );
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let plates = character(&state, target)["plates"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(plates.len(), 2, "{plates:?}");
    assert_eq!(
        (plates[0]["index"].as_u64(), plates[0]["wear"].as_f64()),
        (Some(0), Some(0.5))
    );
    assert_eq!(
        (plates[1]["index"].as_u64(), plates[1]["wear"].as_f64()),
        (Some(2), Some(0.25))
    );
    // The second plate over the thorax is of steel, which does not wear: it is refused by
    // the material it is made of, and beyond the two over the zone the ordinal is.
    for command in ["plate.set_wear", "plate.replace"] {
        let mut of_steel = json!({"entity": "Target", "zone": "thorax", "plate": 1});
        let mut beyond = json!({"entity": "Target", "zone": "thorax", "plate": 2});
        if command == "plate.set_wear" {
            of_steel["wear"] = json!(0.5);
            beyond["wear"] = json!(0.5);
        }
        refuse(&mut s, command, of_steel, &["sheet_steel", "wear"]);
        refuse(
            &mut s,
            command,
            beyond,
            &[
                "`plate` is 2",
                "2 plates over `thorax`",
                "`plate` is 0 to 1",
            ],
        );
    }
}

#[test]
fn what_is_refused_names_the_parameter_and_changes_nothing() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("ceramic"),
    );
    add_soldier(
        &mut s,
        "Steel",
        [5.0, 0.0, -10.0],
        180.0,
        a_vest("sheet_steel"),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "position": [3, 0, 0]}),
    );

    // Nothing runs yet.
    refuse(
        &mut s,
        "plate.set_wear",
        json!({"entity": "Target", "zone": "thorax", "wear": 0.5}),
        &["no simulation is running", "sim.start"],
    );
    run(&mut s, "sim.start", json!({}));
    shoot(&mut s, gun);

    for (command, params, needles) in [
        // The share.
        (
            "plate.set_wear",
            json!({"entity": "Target", "zone": "thorax", "wear": 1.5}),
            vec!["`wear` is 1.5", "0 to 1"],
        ),
        (
            "plate.set_wear",
            json!({"entity": "Target", "zone": "thorax", "wear": -0.1}),
            vec!["`wear` is -0.1"],
        ),
        (
            "plate.set_wear",
            json!({"entity": "Target", "zone": "thorax"}),
            vec!["`wear`"],
        ),
        // The zone.
        (
            "plate.set_wear",
            json!({"entity": "Target", "zone": "head", "wear": 0.5}),
            vec!["`zone` is `head`", "thorax"],
        ),
        (
            "plate.set_wear",
            json!({"entity": "Target", "wear": 0.5}),
            vec!["`zone`"],
        ),
        (
            "plate.replace",
            json!({"entity": "Target", "zone": "head"}),
            vec!["`zone` is `head`", "thorax"],
        ),
        // The ordinal.
        (
            "plate.set_wear",
            json!({"entity": "Target", "zone": "thorax", "plate": 1, "wear": 0.5}),
            vec!["`plate` is 1", "0 to 0"],
        ),
        (
            "plate.replace",
            json!({"entity": "Target", "zone": "thorax", "plate": 1}),
            vec!["`plate` is 1", "0 to 0"],
        ),
        (
            "plate.set_wear",
            json!({"entity": "Target", "zone": "thorax", "plate": 1.5, "wear": 0.5}),
            vec!["`plate`"],
        ),
        // The entity.
        (
            "plate.set_wear",
            json!({"entity": "Crate", "zone": "thorax", "wear": 0.5}),
            vec!["Crate", "plates"],
        ),
        (
            "plate.replace",
            json!({"entity": "Crate", "zone": "thorax"}),
            vec!["Crate", "plates"],
        ),
        (
            "plate.set_wear",
            json!({"entity": 999, "zone": "thorax", "wear": 0.5}),
            vec!["999"],
        ),
        (
            "plate.set_wear",
            json!({"zone": "thorax", "wear": 0.5}),
            vec!["`entity`"],
        ),
        // A plate whose material does not wear.
        (
            "plate.set_wear",
            json!({"entity": "Steel", "zone": "thorax", "wear": 0.5}),
            vec!["sheet_steel", "wear"],
        ),
        (
            "plate.replace",
            json!({"entity": "Steel", "zone": "thorax"}),
            vec!["sheet_steel", "wear"],
        ),
    ] {
        refuse(&mut s, command, params, &needles);
    }
    // What the refusals could have touched is as it was.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(
        character(&state, target)["plates"][0]["hits"].clone(),
        1,
        "{state}"
    );
}

#[test]
fn a_journal_replays_the_wear_to_the_same_hash() {
    let mut s = Session::new(range());
    let gun = add_gun(&mut s, "Gun", [0.0, 0.0, 0.0]);
    let target = add_soldier(
        &mut s,
        "Target",
        [0.0, 0.0, -10.0],
        180.0,
        a_vest("ceramic"),
    );
    run(&mut s, "sim.start", json!({}));
    shoot(&mut s, gun);
    run(&mut s, "sim.step", json!({"ticks": 30}));
    run(
        &mut s,
        "plate.set_wear",
        json!({"entity": "Target", "zone": "thorax", "wear": 0.1}),
    );
    run(&mut s, "sim.step", json!({"ticks": 30}));
    shoot(&mut s, gun);
    run(&mut s, "sim.step", json!({"ticks": 60}));
    run(
        &mut s,
        "plate.replace",
        json!({"entity": "Target", "zone": "thorax"}),
    );
    shoot(&mut s, gun);
    run(&mut s, "sim.step", json!({"ticks": 60}));

    let journal = s.journal().unwrap();
    let recorded: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        recorded.iter().filter(|c| **c == "plate.set_wear").count(),
        1,
        "{recorded:?}"
    );
    assert_eq!(
        recorded.iter().filter(|c| **c == "plate.replace").count(),
        1,
        "{recorded:?}"
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None, "{}", replay.tick);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
    // The replayed wear is the recorded one.
    let mut replayed = replay.session;
    let state = run(&mut replayed, "sim.state", json!({"hash": false}));
    let plate = &character(&state, target)["plates"][0];
    assert_eq!(plate["hits"], 1, "{plate}");
    assert!(plate["wear"].as_f64().unwrap() > 0.8, "{plate}");
}
