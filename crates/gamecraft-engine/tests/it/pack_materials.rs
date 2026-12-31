//! The materials a pack gives (`docs/design/ballistics.md`, *Materials of a pack*): a world that
//! does not know a pack's canvas lets a round through it as the canvas's own figures say, a
//! replay, a save and a peer that joins late too; the world's own entry stands over it; and a
//! part made of what nothing gives stops the round and is said.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::refuse;
use gamecraft_engine::Session;
use gamecraft_engine::journal::Journal;
use gamecraft_engine::rollback::RollbackSettings;
use gamecraft_sim::penetrate::front_mm2;
use gamecraft_world::{Material, ModelBounds, ModelBox, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const TENT: &str = "models/tent.glb";

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn canvas(resistance_mpa: f64) -> BTreeMap<String, Material> {
    let canvas = json!({"resistance_mpa": resistance_mpa, "density_kg_m3": 500});
    BTreeMap::from([("canvas".to_owned(), serde_json::from_value(canvas).unwrap())])
}

/// Hands `s` the measured tent, whose one wall of 0.2 m the asset says is made of canvas.
fn measured(s: &mut Session) {
    let bounds = ModelBounds {
        min: [-2.0, 0.0, -0.1],
        max: [2.0, 3.0, 0.1],
    };
    let wall = ModelBox {
        center: [0.0, 1.5, 0.0],
        half: [2.0, 1.5, 0.1],
        yaw_deg: 0.0,
        pitch_deg: 0.0,
        roll_deg: 0.0,
    };
    s.set_model_bounds(BTreeMap::from([(TENT.to_owned(), bounds)]));
    s.set_model_parts(
        BTreeMap::from([(TENT.to_owned(), vec![wall])]),
        BTreeMap::from([(TENT.to_owned(), vec![Some("canvas".to_owned())])]),
    );
}

/// A gun on flat ground and a pack's tent ([`measured`]). The world has a material of its own, and
/// not the tent's.
fn camp(given: BTreeMap<String, Material>) -> Session {
    let mut s = Session::new(World::new("Camp", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        &mut s,
        "material.set",
        json!({"name": "canvass", "resistance_mpa": 900}),
    );
    measured(&mut s);
    s.set_material_catalog(given);
    run(
        &mut s,
        "prefab.add",
        json!({"id": "tent", "components": [
            {"type": "model", "asset": TENT, "solid": true, "collider": "mesh"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "diameter_mm": 5.7,
            "muzzle_height_m": 1.4}]}),
    );
    s
}

/// Places the tent; the answer of the command.
fn pitch(s: &mut Session) -> Value {
    run(
        s,
        "prefab.spawn",
        json!({"prefab": "tent", "name": "Tent", "position": [0, 0, -10]}),
    )
}

/// One round north and what became of it: its `penetrate` event, `None` when it was stopped.
fn shoot(s: &mut Session) -> Option<Value> {
    run(s, "sim.fire", json!({"entity": "Gun"}));
    let answer = run(s, "sim.step", json!({"ticks": 30}));
    let events = answer["events"].as_array().unwrap();
    events.iter().find(|e| e["event"] == "penetrate").cloned()
}

/// What the closed form leaves of the round behind a wall of `resistance_mpa`: what it loses is
/// the resistance times its path times its front.
fn assert_through(through: &Value, resistance_mpa: f64) {
    let of = |key: &str| through[key].as_f64().unwrap();
    let left = of("entry_energy_j") - resistance_mpa * of("thickness_m") * front_mm2(5.7);
    assert!((of("thickness_m") - 0.2).abs() < 1e-3, "{through}");
    assert!(
        (of("energy_j") - left).abs() < 2.5e-3 * of("entry_energy_j"),
        "{through}"
    );
    let speed = (2.0 * left / 0.00402).sqrt();
    assert!(
        (of("speed_mps") - speed).abs() < 2.0,
        "{through}: not {speed}"
    );
}

#[test]
fn a_round_goes_through_a_pack_s_canvas_in_a_world_that_does_not_know_it() {
    let mut s = camp(canvas(5.0));
    let before = s.document().to_json().unwrap();
    // Placed while the world plays, as a game master does.
    run(&mut s, "sim.start", json!({}));
    let placed = pitch(&mut s);
    assert!(placed.get("warnings").is_none(), "{placed}");
    let through = shoot(&mut s).expect("the round goes through the canvas");
    assert_eq!(through["material"], "canvas");
    assert_through(&through, 5.0);
    assert_eq!(s.document().to_json().unwrap(), before);
    assert!(!before.contains("\"canvas\""), "{before}");
}

#[test]
fn a_name_nothing_gives_stops_the_round_and_is_said() {
    let mut s = camp(BTreeMap::new());
    let placed = pitch(&mut s);
    let said = placed["warnings"][0].as_str().unwrap();
    for part in ["\"Tent\"", "\"canvas\"", "every round", "\"canvass\""] {
        assert!(said.contains(part), "{said}");
    }
    let unknown = &run(&mut s, "material.list", json!({}))["unknown"];
    assert_eq!(
        *unknown,
        json!([{"material": "canvas", "asset": TENT, "entity": placed["id"], "name": "Tent",
                "entities": 1, "nearest": "canvass"}])
    );
    run(&mut s, "sim.start", json!({}));
    assert!(shoot(&mut s).is_none());
}

#[test]
fn the_world_s_own_entry_stands_over_the_pack_s_until_it_is_removed() {
    let mut s = camp(canvas(5.0));
    pitch(&mut s);
    let listed = run(&mut s, "material.list", json!({}));
    assert_eq!(listed["from_packs"]["canvas"]["resistance_mpa"], json!(5.0));
    assert!(listed["materials"].get("canvas").is_none(), "{listed}");
    let world = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(world["pack_materials"], json!(["canvas"]));
    refuse(
        &mut s,
        "material.remove",
        json!({"name": "canvas"}),
        &["canvas", "a pack's", "material.set"],
    );
    // The fields that are not given are the pack's.
    let set = run(
        &mut s,
        "material.set",
        json!({"name": "canvas", "resistance_mpa": 12}),
    );
    assert_eq!(set["created"], json!(true), "{set}");
    assert_eq!(set["density_kg_m3"], json!(500.0), "{set}");
    let listed = run(&mut s, "material.list", json!({}));
    assert!(listed["from_packs"].get("canvas").is_none(), "{listed}");
    run(&mut s, "sim.start", json!({}));
    assert_through(&shoot(&mut s).unwrap(), 12.0);
    // The tent names it still; the pack's is there for it.
    run(&mut s, "material.remove", json!({"name": "canvas"}));
    assert_through(&shoot(&mut s).unwrap(), 5.0);
}

#[test]
fn a_replay_and_a_save_let_the_same_round_through() {
    let mut s = camp(canvas(5.0));
    run(&mut s, "sim.start", json!({}));
    pitch(&mut s);
    let save = run(&mut s, "sim.save", json!({}));
    let through = shoot(&mut s).unwrap();
    let hash = s.live().unwrap().state_hash();
    // The journal holds the canvas; a replay is handed the models as every replay is.
    let text = s.journal().unwrap().to_json().unwrap();
    let journal = Journal::from_json(&text).unwrap();
    assert_eq!(journal.materials, canvas(5.0));
    let mut fresh = Session::new(journal.world.clone());
    measured(&mut fresh);
    fresh.set_material_catalog(journal.materials.clone());
    let replay = journal.replay_in(fresh, None).unwrap();
    assert_eq!(replay.divergence, None);

    // A save goes on with the canvas of its day, though the pack's is another now.
    let mut back = camp(canvas(4000.0));
    run(&mut back, "sim.load", json!({"save": save}));
    assert_eq!(shoot(&mut back).as_ref(), Some(&through));
    assert_eq!(back.live().unwrap().state_hash(), hash);
}

#[test]
fn a_peer_that_joins_late_lets_the_same_round_through() {
    let settings = RollbackSettings::default();
    let playing = || {
        let mut s = camp(canvas(5.0));
        pitch(&mut s);
        // Ann shoots the round of the gun; a peer plays with its inputs only.
        let gun = run(&mut s, "entity.get", json!({"id": "Gun"}));
        let launcher = &gun["components"][0];
        for (name, x, components) in [
            ("Ann", 0, json!([{"type": "character"}, launcher])),
            ("Bob", 24, json!([{"type": "character"}])),
        ] {
            run(
                &mut s,
                "entity.add",
                json!({"name": name, "position": [x, 0, -4], "components": components}),
            );
        }
        run(&mut s, "sim.start", json!({}));
        s
    };
    let mut host = playing();
    host.open_rollback(settings, None).unwrap();
    host.rollback_peer_left(1).unwrap();
    let mut seen = Vec::new();
    for tick in 0..40 {
        if tick == 5 {
            let input = json!({"entity": "Ann", "fire": true, "yaw_deg": 0});
            run(&mut host, "sim.input", input);
        }
        let answer = run(&mut host, "sim.step", json!({"ticks": 1}));
        seen.extend(answer["events"].as_array().unwrap().iter().cloned());
        host.rollback_take_outbox();
    }
    let through = seen.iter().find(|e| e["event"] == "penetrate");
    assert_through(through.expect("the round goes through"), 5.0);
    let head = host.rollback().unwrap().confirmed().unwrap();
    assert!(head.tick > 10, "{}", head.tick);
    let mut late = playing();
    late.join_rollback(settings, 1, None).unwrap();
    late.rollback_catch_up(host.rollback().unwrap().log_since(0), head)
        .expect("the replay ends on the hash it was told");
    assert_eq!(late.live().unwrap().state_hash(), head.hash);
}

#[test]
fn a_host_without_pack_materials_writes_the_journal_it_always_wrote() {
    let mut s = camp(BTreeMap::new());
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 3}));
    let text = s.journal().unwrap().to_json().unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    assert!(file.get("materials").is_none());
    assert!(Journal::from_json(&text).unwrap().materials.is_empty());
}
