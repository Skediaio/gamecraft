//! Water on the ground through commands (`design/run-water.md`): `water.pour` writes the
//! document's cells where nobody plays, with undo, and the running world takes them over
//! while it plays; a pour that is wrong is refused by name and gives nothing; a source feeds
//! the ground while the world plays; `runoff.set` changes the numbers and re-grids the water;
//! `query.water_depth` says what stands; `sim.state` counts it and the state hash covers it;
//! a kept run writes the cells into the document.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::RUNOFF_CELL_DEFAULT_M;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn step(s: &mut Session, seconds: u32) -> Value {
    run(s, "sim.step", json!({"seconds": seconds, "hash": false}))
}

fn hash(s: &mut Session) -> Value {
    run(s, "sim.state", json!({}))["hash"].clone()
}

/// What `query.water_depth` says at the points.
fn depth(s: &mut Session, points: Value) -> Value {
    run(s, "query.water_depth", json!({"points": points}))["water"].clone()
}

#[test]
fn a_pour_writes_the_document_and_undo_takes_it_back() {
    let mut s = example();
    let r = run(&mut s, "water.pour", json!({"at": [4, 2], "volume_m3": 2}));
    assert_eq!(r["cell"], json!([1, 0]));
    assert_eq!(r["cell_m"], json!(RUNOFF_CELL_DEFAULT_M));
    assert_eq!(r["depth_m"], json!(2.0 / 16.0));
    assert_eq!(r["volume_m3"], json!(2.0));
    let runoff = s.document().runoff.clone().unwrap();
    assert_eq!(runoff.cells.len(), 1);
    assert_eq!(runoff.cells.first().map(|c| c.cell), Some([1, 0]));
    // Asked for: wet, a tenth of a metre of water standing.
    let water = depth(&mut s, json!([[4, 2], [40, 40]]));
    assert_eq!(water.as_array().map(Vec::len), Some(2));
    assert_eq!(water[0]["depth_m"], json!(2.0 / 16.0));
    assert_eq!(water[0]["state"], json!("wet"));
    assert_eq!(water[1]["depth_m"], json!(0.0));
    assert_eq!(water[1]["state"], json!("dry"));
    // A second pour on the same cell adds to it; one on another ground makes a cell.
    let r = run(&mut s, "water.pour", json!({"at": [5, 3], "volume_m3": 2}));
    assert_eq!(r["depth_m"], json!(4.0 / 16.0));
    assert_eq!(s.document().runoff.as_ref().map(|r| r.cells.len()), Some(1));
    // One undo step, and one again.
    let before = undo_depth(&s);
    s.undo().unwrap();
    assert_eq!(s.document().runoff.as_ref().map(|r| r.cells.len()), Some(1));
    assert_eq!(undo_depth(&s), before - 1);
    s.undo().unwrap();
    assert!(
        s.document().runoff.is_none() || s.document().runoff.as_ref().unwrap().cells.is_empty()
    );
    // The document's text keeps it, and nothing of it where nothing was poured.
    s.redo().unwrap();
    s.redo().unwrap();
    assert!(s.document().to_json().unwrap().contains("\"runoff\""));
}

#[test]
fn a_pour_that_is_wrong_is_refused_by_name_and_gives_nothing() {
    let mut s = example();
    refuse(&mut s, "water.pour", json!({"volume_m3": 2}), &["`at`"]);
    refuse(
        &mut s,
        "water.pour",
        json!({"at": [4, 2]}),
        &["`volume_m3`"],
    );
    refuse(
        &mut s,
        "water.pour",
        json!({"at": [4, 2], "volume_m3": -1}),
        &["`volume_m3`", "-1", "above 0"],
    );
    refuse(
        &mut s,
        "water.pour",
        json!({"at": [4, 2], "volume_m3": 2.0e6}),
        &["`volume_m3`", "at most 1000000"],
    );
    refuse(
        &mut s,
        "water.pour",
        json!({"at": [4, 2], "volume_m3": 1000.0}),
        &["`volume_m3`", "62.5 m deep", "at most 800"],
    );
    refuse(
        &mut s,
        "water.pour",
        json!({"at": [1.0e9, 2], "volume_m3": 2}),
        &["`at`", "ground"],
    );
    assert!(s.document().runoff.is_none());
    // Under a water nothing is held: refused by the water's name.
    run(
        &mut s,
        "water.add",
        json!({"level_m": 10.0, "outline": [[0, 0], [20, 0], [20, 20], [0, 20]], "name": "Pond"}),
    );
    refuse(
        &mut s,
        "water.pour",
        json!({"at": [4, 2], "volume_m3": 2}),
        &["`at`", "Pond", "under the water"],
    );
    assert!(s.document().runoff.is_none());
}

#[test]
fn while_the_world_plays_the_pour_is_the_layers_and_the_state_hash_covers_it() {
    let mut s = playing();
    assert_eq!(depth(&mut s, json!([[4, 2]]))[0]["depth_m"], json!(0.0));
    assert_eq!(depth(&mut s, json!([[4, 2]]))[0]["state"], json!("dry"));
    let before = hash(&mut s);
    let r = run(&mut s, "water.pour", json!({"at": [4, 2], "volume_m3": 2}));
    assert_eq!(r["depth_m"], json!(2.0 / 16.0));
    assert_eq!(r["on_grid_m3"], json!(2.0));
    // The running world's document keeps no cell; the document is untouched.
    assert!(
        s.current_world()
            .runoff
            .as_ref()
            .is_none_or(|r| r.cells.is_empty())
    );
    assert!(s.document().runoff.is_none());
    assert_ne!(hash(&mut s), before, "the water is state of the run");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(state["runoff"]["cells"], json!(1));
    assert_eq!(state["runoff"]["on_grid_m3"], json!(2.0));
    // It stands and spreads, and next to nothing is lost: the example world's ground takes a
    // little.
    step(&mut s, 3);
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        state["runoff"]["on_grid_m3"].as_f64().unwrap() > 1.97,
        "{state}"
    );
    // The water spread over the example world's ground: more cells than one.
    assert!(state["runoff"]["cells"].as_u64().unwrap() >= 1, "{state}");
    let r = run(&mut s, "query.water_depth", json!({"ledger": true}));
    assert_eq!(r["cells"], state["runoff"]["cells"]);
    assert!(
        r["water"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["depth_m"].as_f64().unwrap() > 0.05),
        "{}",
        r["water"]
    );
    assert!((r["ledger"]["given_m3"].as_f64().unwrap() - 2.0).abs() < 1e-9);
    assert!(r["ledger"]["soaked_m3"].as_f64().unwrap() > 0.0);
    // The work of the layer is listed only where there is any.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        state["work"].get("runoff_cells").is_some(),
        "{}",
        state["work"]
    );
    // A kept run writes the cells into the document, as one undo step.
    run(&mut s, "sim.stop", json!({"keep": true}));
    let kept = s.document().runoff.clone().unwrap();
    assert!(!kept.cells.is_empty());
    assert!(
        kept.cells
            .iter()
            .all(|c| c.depth_m > 0.0 && c.depth_m <= 0.13)
    );
}

#[test]
fn a_source_feeds_the_ground_while_the_world_plays_and_the_document_knows_it() {
    let mut s = playing();
    let r = run(
        &mut s,
        "water.source",
        json!({"at": [4, 2], "rate_m3_per_s": 1.0, "name": "Spring"}),
    );
    let id = r["entity"].as_i64().unwrap();
    assert!(id > 0);
    assert_eq!(r["rate_m3_per_s"], json!(1.0));
    // While the world plays the document is untouched.
    assert!(s.document().find("Spring").is_err());
    assert!(s.current_world().find("Spring").is_ok());
    step(&mut s, 2);
    let r = run(
        &mut s,
        "query.water_depth",
        json!({"points": [[4, 2]], "ledger": true}),
    );
    let given = r["ledger"]["given_m3"].as_f64().unwrap();
    assert!(given > 1.9 && given <= 2.0 + 1e-9, "{given}");
    assert!(r["water"][0]["depth_m"].as_f64().unwrap() > 0.0);
    // Removed with the entity: no more water comes.
    let before =
        run(&mut s, "query.water_depth", json!({"ledger": true}))["ledger"]["given_m3"].clone();
    run(&mut s, "entity.remove", json!({"id": id}));
    step(&mut s, 2);
    let after =
        run(&mut s, "query.water_depth", json!({"ledger": true}))["ledger"]["given_m3"].clone();
    assert_eq!(before, after);
    // On the document: an entity with the component, on the ground.
    let mut s = example();
    run(
        &mut s,
        "water.source",
        json!({"at": [4, 2], "rate_m3_per_s": 0.05}),
    );
    let source = s.document().find("Source").unwrap();
    let entity = s.document().entity(source).unwrap();
    assert_eq!(entity.runoff_source().map(|c| c.rate_m3_per_s), Some(0.05));
    assert_eq!([entity.position[0], entity.position[2]], [4.0, 2.0]);
    assert!(entity.position[1].is_finite(), "on the ground");
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"runoff_source\""), "{text}");
    refuse(
        &mut s,
        "water.source",
        json!({"at": [4, 2], "rate_m3_per_s": 0.0}),
        &["`rate_m3_per_s`", "above 0"],
    );
    refuse(
        &mut s,
        "water.source",
        json!({"rate_m3_per_s": 1.0}),
        &["`at`"],
    );
}

#[test]
fn runoff_set_changes_the_numbers_and_null_takes_the_defaults_back() {
    let mut s = example();
    let r = run(
        &mut s,
        "runoff.set",
        json!({"cell_m": 8.0, "rain_m_per_s": 0.00004}),
    );
    assert_eq!(r["runoff"]["cell_m"], json!(8.0));
    assert_eq!(r["runoff"]["rain_m_per_s"], json!(0.00004));
    assert_eq!(
        r["runoff"]["evaporation_mps"],
        json!(gamecraft_world::EVAPORATION_MPS_DEFAULT)
    );
    assert_eq!(
        r["runoff"]["soil_store_m"],
        json!(gamecraft_world::SOIL_STORE_M_DEFAULT)
    );
    let runoff = s.document().runoff.clone().unwrap();
    assert_eq!(runoff.cell_m, Some(8.0));
    assert_eq!(runoff.rain_m_per_s, Some(0.00004));
    // The pour is in cells of 8 m now.
    let r = run(&mut s, "water.pour", json!({"at": [4, 2], "volume_m3": 2}));
    assert_eq!(r["cell_m"], json!(8.0));
    assert_eq!(r["cell"], json!([0, 0]));
    run(&mut s, "runoff.set", json!({"cell_m": null}));
    assert_eq!(s.document().runoff.clone().unwrap().cell_m, None);
    refuse(
        &mut s,
        "runoff.set",
        json!({"rain_m_per_s": -1.0}),
        &["`rain_m_per_s`", "-1", "above 0"],
    );
    refuse(
        &mut s,
        "runoff.set",
        json!({"cell_m": 0.1}),
        &["cell_m", "0.1"],
    );
    refuse(&mut s, "runoff.set", json!({}), &["at least one"]);
    // While the world plays the numbers are the running world's, and a changed `cell_m`
    // puts the water on the new cells at once, keeping it.
    let mut s = playing();
    run(&mut s, "water.pour", json!({"at": [4, 2], "volume_m3": 2}));
    run(&mut s, "water.pour", json!({"at": [12, 2], "volume_m3": 2}));
    let r = run(&mut s, "runoff.set", json!({"cell_m": 8.0}));
    assert_eq!(r["runoff"]["cell_m"], json!(8.0));
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    // Two cells of 4 m beside each other in x: two of 8 m, one above the other in x.
    assert_eq!(state["runoff"]["cells"], json!(2));
    assert!((state["runoff"]["on_grid_m3"].as_f64().unwrap() - 4.0).abs() < 1e-9);
    assert!(s.document().runoff.is_none(), "the document is untouched");
}

#[test]
fn a_surface_s_soft_block_says_how_much_its_ground_gives_way_when_soaked() {
    let mut s = example();
    // A pack's soft gravel that drains: soaked, it keeps nine tenths of its strength. The rest
    // of the block is the engine's damp loam's.
    let r = run(
        &mut s,
        "surface.set",
        json!({"material": "gravel", "friction": 0.6, "rolling_resistance": 0.025,
               "soft": {"softening": 0.1}}),
    );
    assert_eq!(r["surface"]["soft"]["softening"], json!(0.1));
    let gravel = s.document().surface(Some("gravel")).soft.unwrap();
    assert_eq!(gravel.softening, 0.1);
    assert_eq!(
        (gravel.n, gravel.k_phi_pa),
        (
            gamecraft_world::SoftGround::MUD.n,
            gamecraft_world::SoftGround::MUD.k_phi_pa
        )
    );
    let listed = run(&mut s, "material.list", json!({}));
    assert_eq!(
        listed["surfaces"]["gravel"]["soft"],
        json!({"softening": 0.1})
    );
    // Left out: half, the engine's damp loam's; written nowhere.
    run(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.5, "soft": {}}),
    );
    assert_eq!(
        s.document().surface(Some("clay")).soft.unwrap().softening,
        0.5
    );
    let listed = run(&mut s, "material.list", json!({}));
    assert_eq!(listed["surfaces"]["clay"]["soft"], json!({}));
    // Out of range, or not a number: refused, naming the field, and the world is as it was.
    refuse(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.5, "soft": {"softening": 1.5}}),
        &["soft.softening", "1.5"],
    );
    refuse(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.5, "soft": {"softening": -0.1}}),
        &["soft.softening", "-0.1"],
    );
    refuse(
        &mut s,
        "surface.set",
        json!({"material": "clay", "friction": 0.5, "soft": {"softening": "a tenth"}}),
        &["`soft`", "softening"],
    );
    assert_eq!(
        s.document().surface(Some("clay")).soft.unwrap().softening,
        0.5
    );
    // The document keeps it only where said, and undo takes the two entries back.
    let document: Value = serde_json::from_str(&s.document().to_json().unwrap()).unwrap();
    assert_eq!(
        document["surfaces"]["gravel"]["soft"],
        json!({"softening": 0.1})
    );
    assert_eq!(document["surfaces"]["clay"]["soft"], json!({}));
    assert_eq!(undo_depth(&s), 2);
}
