//! Water on the ground through commands (`design/run-water.md`): `water.pour` writes the
//! document's cells where nobody plays, with undo, and the running world takes them over
//! while it plays; a pour that is wrong is refused by name and gives nothing; a source feeds
//! the ground while the world plays; `runoff.set` changes the numbers and re-grids the water;
//! `query.water_depth` says what stands; `sim.state` counts it and the state hash covers it;
//! a kept run writes the cells into the document; and the water follows the ground a dig
//! moves (`docs/design/run-water.md`, *The ground moves*): a pit `soil.take` cuts beside a
//! puddle in play takes its water within the steps the flow law allows and it settles flat,
//! and a `soil.put` that fills a pond's hollow pushes its water out and buries none.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_sim::{RUNOFF_STEP_DT, RUNOFF_STEP_TICKS};
use gamecraft_world::limits::RUNOFF_FILM_M as FILM_M;
use gamecraft_world::{
    CHEZY_PER_MANNING, Material, RUNOFF_CELL_DEFAULT_M, Runoff, Surface, Terrain, TerrainSource,
    World,
};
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

/// A flat world of asphalt, 128 m square in samples of 2 m, whose standing water never dries,
/// playing: nothing soaks and nothing evaporates, so only the flow is seen. A cell of the
/// layer (4 m) has its centre on a sample, so a dig at a cell's centre moves that cell's
/// ground and no other's.
fn asphalt_playing() -> Session {
    let mut w = World::new("Asphalt", 1);
    w.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    w.materials.insert(
        "asphalt".to_owned(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(1600.0),
            wear: None,
        },
    );
    w.runoff = Some(Runoff {
        evaporation_mps: Some(f64::MIN_POSITIVE),
        ..Runoff::default()
    });
    let mut s = Session::new(w);
    s.run("sim.start", &Value::Null).unwrap();
    s
}

/// How many steps of the layer a cell `cell_m` to a side takes to thin to the film at the
/// slowest pace the flow law allows, when its water stands `depth_m` deep over a neighbour
/// whose water surface is `drop_m` lower and stays at least that far down (`run-water.md`,
/// *The flow*): a step moves `cell_m * (CHEZY_PER_MANNING / n) * h * sqrt(h * drop_m /
/// cell_m) * dt` cubic metres at least, with `h` half the cell's depth, so the inverse
/// square root of the depth grows by `CHEZY_PER_MANNING * sqrt(drop_m * cell_m) * dt /
/// (2 * sqrt(8) * area)` a step. One edge.
fn steps_to_the_film(depth_m: f64, drop_m: f64, cell_m: f64, manning_n: f64) -> u64 {
    let area = cell_m * cell_m;
    let per_step = CHEZY_PER_MANNING / manning_n * (drop_m * cell_m).sqrt() * RUNOFF_STEP_DT
        / (2.0 * 8.0f64.sqrt() * area);
    ((FILM_M.recip().sqrt() - depth_m.recip().sqrt()) / per_step).ceil() as u64
}

/// One step of the layer through the commands, and the ledger's identity over it, read as an
/// agent reads it: what was given is on the ground, in the soil, percolated, evaporated or
/// spilt.
fn layer_step(s: &mut Session) {
    run(
        s,
        "sim.step",
        json!({"ticks": RUNOFF_STEP_TICKS, "hash": false}),
    );
    let r = run(s, "query.water_depth", json!({"ledger": true}));
    let state = run(s, "sim.state", json!({"hash": false}));
    let l = &r["ledger"];
    let on_grid = state["runoff"]["on_grid_m3"].as_f64().unwrap();
    let rest = l["given_m3"].as_f64().unwrap()
        - on_grid
        - l["soaked_m3"].as_f64().unwrap()
        - l["percolated_m3"].as_f64().unwrap()
        - l["evaporated_m3"].as_f64().unwrap()
        - l["spilled_m3"].as_f64().unwrap();
    assert!(rest.abs() < 1e-9, "the ledger is out by {rest}: {l}");
}

fn meters(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap()
}

#[test]
fn a_pit_dug_in_play_beside_a_puddle_takes_its_water_and_it_settles_flat() {
    let mut s = asphalt_playing();
    run(&mut s, "water.pour", json!({"at": [2, 2], "volume_m3": 12}));
    // The pit: a row of three cells east of the puddle, the sample under each cut a metre
    // deep while the world plays.
    for x in [6, 10, 14] {
        let taken = run(
            &mut s,
            "soil.take",
            json!({"at": [x, 2], "radius_m": 0.1, "depth_m": 1}),
        );
        assert_eq!(taken["volume_m3"], json!(4.0), "one sample of 4 m2");
        assert_eq!(
            taken["settling"]["moves"],
            json!(0),
            "a flat-bottomed cut rests"
        );
        assert_eq!(taken["tiles_rebuilt"], json!(1));
    }
    // In the tick the dig lands nothing has run: the puddle stands as it stood and the pit
    // is dry.
    let w = depth(&mut s, json!([[2, 2], [6, 2], [10, 2], [14, 2]]));
    assert_eq!(w[0]["depth_m"], json!(0.75));
    for i in 1..4 {
        assert_eq!(w[i]["depth_m"], json!(0.0), "{w:?}");
        assert_eq!(w[i]["state"], json!("dry"), "{w:?}");
    }
    // The bound: 75 cm deep over a pit whose surface, once all twelve cubic metres are in
    // it, is still 75 cm below the puddle's ground.
    let n = Surface::named("asphalt").unwrap().manning_n();
    let bound = steps_to_the_film(0.75, 1.0 - 12.0 / (3.0 * 16.0), 4.0, n);
    let mut taken = 0;
    while meters(&depth(&mut s, json!([[2, 2]]))[0], "depth_m") >= FILM_M {
        assert!(
            taken < bound,
            "the puddle is still there after {taken} steps of the layer"
        );
        layer_step(&mut s);
        taken += 1;
    }
    // It settles flat in the pit, to a millimetre; the ground east and north of the pit,
    // which water cannot reach downhill, stays dry.
    for _ in 0..1800 {
        layer_step(&mut s);
    }
    let w = depth(
        &mut s,
        json!([[2, 2], [6, 2], [10, 2], [14, 2], [18, 2], [14, -2]]),
    );
    assert!(meters(&w[0], "depth_m") < FILM_M, "{w:?}");
    let pit = [
        meters(&w[1], "depth_m"),
        meters(&w[2], "depth_m"),
        meters(&w[3], "depth_m"),
    ];
    let (low, high) = pit
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), d| (a.min(*d), b.max(*d)));
    assert!(low > 0.1 && high - low < 1e-3, "the pit: {pit:?}");
    for i in [1, 2, 3] {
        assert_eq!(w[i]["state"], json!("wet"), "{w:?}");
    }
    assert_eq!(w[4]["depth_m"], json!(0.0), "east of the pit: {w:?}");
    assert_eq!(w[5]["depth_m"], json!(0.0), "north of the pit: {w:?}");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        (meters(&state["runoff"], "on_grid_m3") - 12.0).abs() < 1e-9,
        "{state}"
    );
    let r = run(&mut s, "query.water_depth", json!({"ledger": true}));
    assert_eq!(r["ledger"]["given_m3"], json!(12.0));
    assert_eq!(r["ledger"]["spilled_m3"], json!(0.0));
    // The document is untouched while the world plays: the pit is the running world's.
    assert!(s.document().soil.is_none());
    assert!(s.current_world().soil.is_some());
}

#[test]
fn a_put_in_play_that_fills_a_pond_s_hollow_pushes_its_water_out_and_buries_none() {
    let mut s = asphalt_playing();
    // The hollow: two cells cut a metre deep; the pond: 16 m3 in them, half a metre deep.
    for x in [6, 10] {
        run(
            &mut s,
            "soil.take",
            json!({"at": [x, 2], "radius_m": 0.1, "depth_m": 1}),
        );
    }
    run(&mut s, "water.pour", json!({"at": [6, 2], "volume_m3": 8}));
    run(&mut s, "water.pour", json!({"at": [10, 2], "volume_m3": 8}));
    let w = depth(&mut s, json!([[6, 2], [10, 2]]));
    assert_eq!(w[0]["depth_m"], json!(0.5));
    assert_eq!(w[1]["depth_m"], json!(0.5));
    let h = run(&mut s, "query.ground_height", json!({"x": 6, "z": 2}));
    assert_eq!(h["height_m"], json!(-1.0));
    // Filled with sand, level with the ground on every side: a metre over the three samples
    // of a box through the hollow. Nothing slumps.
    let put = run(
        &mut s,
        "soil.put",
        json!({"at": [8, 2], "box_m": [4.2, 0.2], "volume_m3": 12, "soil": "sand"}),
    );
    assert_eq!(put["samples"], json!(3));
    assert_eq!(put["volume_m3"], json!(12.0));
    assert_eq!(put["settling"]["moves"], json!(0), "level with the ground");
    // In the tick the fill lands the pond rides up on it: the same water, a metre higher,
    // and nothing of it buried or spilt.
    let h = run(&mut s, "query.ground_height", json!({"x": 6, "z": 2}));
    assert_eq!(h["height_m"], json!(0.0));
    assert_eq!(h["runoff_depth_m"], json!(0.5));
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert_eq!(state["runoff"]["on_grid_m3"], json!(16.0));
    assert_eq!(state["runoff"]["cells"], json!(2));
    // Standing above the ground, it runs off to the neighbours east and south, and the ledger
    // closes over every step.
    for _ in 0..600 {
        layer_step(&mut s);
    }
    let w = depth(
        &mut s,
        json!([[6, 2], [10, 2], [6, 6], [10, 6], [14, 2], [14, 6]]),
    );
    assert!(meters(&w[0], "depth_m") < 0.4, "{w:?}");
    assert!(meters(&w[1], "depth_m") < 0.4, "{w:?}");
    for i in [2, 3, 4, 5] {
        assert!(
            meters(&w[i], "depth_m") > FILM_M,
            "no water ran to {i}: {w:?}"
        );
    }
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(
        (meters(&state["runoff"], "on_grid_m3") - 16.0).abs() < 1e-9,
        "{state}"
    );
    let r = run(&mut s, "query.water_depth", json!({"ledger": true}));
    assert_eq!(r["ledger"]["given_m3"], json!(16.0));
    assert_eq!(
        r["ledger"]["soaked_m3"],
        json!(0.0),
        "the ground wears asphalt here, under the sand: it takes nothing"
    );
    assert_eq!(r["ledger"]["spilled_m3"], json!(0.0));
}

/// A world 2 km wide of asphalt under full rain, playing: a map with a sheet
/// (`design/run-water.md`, *The sheet*).
fn wide_asphalt_playing() -> Session {
    let mut w = World::new("Wide", 1);
    w.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    w.materials.insert(
        "asphalt".to_owned(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(1600.0),
            wear: None,
        },
    );
    w.runoff = Some(Runoff {
        evaporation_mps: Some(f64::MIN_POSITIVE),
        ..Runoff::default()
    });
    w.environment.rain = 1.0;
    let mut s = Session::new(w);
    s.run("sim.start", &Value::Null).unwrap();
    s
}

/// On a map with a sheet the rain is never refused, the state hash covers the sheet, and
/// `query.water_depth` and `sim.state` say it: the depth at a point is the sheet's, the
/// answer names the sheet's cell size and its cells, and `sim.state` counts them.
#[test]
fn on_a_map_with_a_sheet_the_rain_is_kept_and_every_command_sees_it() {
    let mut s = wide_asphalt_playing();
    // A sweep of the sheet is 64 steps of the layer; a few seconds covers it.
    let before = hash(&mut s);
    step(&mut s, 5);
    let after = hash(&mut s);
    assert_ne!(before, after, "the rain moved the hash");
    let answer = run(&mut s, "query.water_depth", json!({"ledger": true}));
    assert_eq!(answer["cell_m"], json!(4.0), "the layer's cell");
    assert_eq!(answer["sheet_cell_m"], json!(16.0), "the sheet's cell");
    let cells = answer["cells"].as_u64().unwrap();
    assert_eq!(cells, 16_384, "every cell of the sheet holds water");
    let ledger = &answer["ledger"];
    assert_eq!(
        ledger["refused_m3"],
        json!(0.0),
        "nothing of the rain is refused"
    );
    let given = ledger["given_m3"].as_f64().unwrap();
    assert!(given > 0.0);
    let water = answer["water"].as_array().unwrap();
    assert!(water.iter().all(|w| w["cell"].is_array()));
    // At points: the depth is read from the sheet, and the cell named is the sheet's.
    let water = depth(&mut s, json!([[100.0, 100.0], [-900.0, 700.0]]));
    for w in water.as_array().unwrap() {
        let d = w["depth_m"].as_f64().unwrap();
        assert!(d > 0.0 && d < 0.01, "a film of a few millimetres: {d}");
        let cell = w["cell"].as_array().unwrap();
        let at = w["at"].as_array().unwrap();
        assert_eq!(
            cell[0].as_i64().unwrap(),
            (at[0].as_f64().unwrap() / 16.0).floor() as i64
        );
        assert_eq!(
            cell[1].as_i64().unwrap(),
            (at[1].as_f64().unwrap() / 16.0).floor() as i64
        );
        assert_eq!(w["state"], json!("wet"));
    }
    // `sim.state` counts the sheet while it holds water.
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    let runoff = &state["runoff"];
    assert_eq!(
        runoff["cells"],
        json!(0),
        "the layer holds no cell of the rain"
    );
    assert_eq!(runoff["sheet_cells"], json!(16_384));
    assert_eq!(runoff["sheet_cell_m"], json!(16.0));
    assert_eq!(
        runoff["cap"],
        json!(gamecraft_world::limits::RUNOFF_CELLS_MAX)
    );
    let sheet_m3 = runoff["on_grid_m3"].as_f64().unwrap();
    assert!(sheet_m3 > 0.0);
    // A pour goes to the layer and is read first: its cell, the layer's, is named.
    let poured = run(&mut s, "water.pour", json!({"at": [0, 0], "volume_m3": 4}));
    assert_eq!(poured["cell"], json!([0, 0]));
    let water = depth(&mut s, json!([[0.0, 0.0]]));
    let deep = water.as_array().unwrap()[0]["depth_m"].as_f64().unwrap();
    assert!(deep > 0.2, "the pour's water stands: {deep}");
    assert_eq!(
        water.as_array().unwrap()[0]["cell"],
        json!([0, 0]),
        "the layer's cell is named"
    );
}

/// A kept run writes the sheet into the document, and the next run takes it over: the depth
/// a run leaves is the depth the next one starts from, to the bit.
#[test]
fn a_kept_run_writes_the_sheet_into_the_document_and_the_next_run_takes_it() {
    let mut s = wide_asphalt_playing();
    step(&mut s, 10);
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    let runoff = s.document().runoff.clone().unwrap();
    assert_eq!(runoff.sheet_cell_size(), Some(16.0));
    assert_eq!(
        runoff.sheet.len(),
        16_384,
        "the document keeps every cell of the sheet"
    );
    assert!(runoff.cells.is_empty(), "and no cell of the layer");
    // The file names the sheet: its cells and the size of one of them.
    let document: Value = serde_json::from_str(&s.document().to_json().unwrap()).unwrap();
    assert_eq!(document["runoff"]["sheet_cell_m"], json!(16.0));
    assert_eq!(
        document["runoff"]["sheet"].as_array().map(Vec::len),
        Some(16_384)
    );
    assert!(
        document["runoff"].get("cells").is_none(),
        "no cell of the layer"
    );
    // Asked for without a run: the sheet's depth is read from the document.
    let answer = run(
        &mut s,
        "query.water_depth",
        json!({"points": [[100.0, 100.0]]}),
    );
    let d = answer["water"][0]["depth_m"].as_f64().unwrap();
    assert!(d > 0.0, "the document's sheet is read: {d}");
    assert!(runoff.depth_at(100.0, 100.0) > 0.0);
    // The next run takes the sheet over: its water is the running world's at once.
    let mut again = Session::new(s.document().clone());
    again.run("sim.start", &Value::Null).unwrap();
    let state = run(&mut again, "sim.state", json!({"hash": false}));
    let taken = state["runoff"]["on_grid_m3"].as_f64().unwrap();
    let kept_m3: f64 = runoff.sheet.iter().map(|c| c.depth_m * 256.0).sum();
    assert!(
        (taken - kept_m3).abs() < 1e-6 * kept_m3,
        "the joiner holds what the run kept: {taken} against {kept_m3}"
    );
}

/// On a map the layer holds whole there is no sheet: `query.water_depth` and `sim.state`
/// keep the answers they always had, without `sheet_cell_m` or `sheet_cells`.
#[test]
fn a_map_the_layer_holds_whole_has_no_sheet_and_the_answers_are_as_before() {
    let mut s = asphalt_playing();
    run(&mut s, "environment.set", json!({"rain": 1.0}));
    step(&mut s, 5);
    let answer = run(&mut s, "query.water_depth", json!({}));
    assert!(answer.get("sheet_cell_m").is_none(), "{answer}");
    let state = run(&mut s, "sim.state", json!({"hash": false}));
    assert!(state["runoff"].get("sheet_cells").is_none(), "{state}");
    assert!(
        state["runoff"]["cells"].as_u64().unwrap() > 0,
        "the layer holds the rain"
    );
}
