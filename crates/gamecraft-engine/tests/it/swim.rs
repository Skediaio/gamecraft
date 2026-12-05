//! Swimming through the commands (`design/water.md`, *Swimming*): a character whose `swim`
//! block is on walks into a 3 m deep pond, floats with its eye at the surface, crosses it at
//! its swimming speed to the tick, climbs out on the far shore and never goes under the
//! surface or into the ground; one without the block is refused at the edge as before. A bad
//! block names the field. `sim.state` says `swimming` only while the block is there, and the
//! hash counts the block only then. A path and a patrol cross the water for a swimmer and go
//! round for anyone else; the cost of swimming is data.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 256 m square, 2 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// The `character` component of a character with the `swim` block, as a command gives it.
fn swimmer(swim: Value) -> Value {
    json!({"type": "character", "swim": swim})
}

fn ticks(s: &mut Session, n: u32) {
    s.run("sim.step", &json!({"ticks": n})).unwrap();
}

fn seconds(s: &mut Session, n: u32) {
    s.run("sim.step", &json!({"seconds": n})).unwrap();
}

/// The state of the character `name` in `sim.state`.
fn state_of(s: &mut Session, name: &str) -> Value {
    let id = s.current_world().find(name).unwrap().0;
    let state = s.run("sim.state", &json!({})).unwrap();
    let found = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .cloned()
        .unwrap_or(Value::Null);
    assert!(found.is_object(), "no character {name} in {state}");
    found
}

/// Horizontal distance between two ground points.
fn far(x0: f64, z0: f64, x1: f64, z1: f64) -> f64 {
    ((x0 - x1) * (x0 - x1) + (z0 - z1) * (z0 - z1)).sqrt()
}

fn position(s: &mut Session, name: &str) -> [f64; 3] {
    let p = state_of(s, name)["position"].clone();
    [
        p[0].as_f64().unwrap(),
        p[1].as_f64().unwrap(),
        p[2].as_f64().unwrap(),
    ]
}

#[test]
fn a_character_with_the_block_swims_across_a_deep_pond_and_one_without_is_refused() {
    let mut s = flat();
    // 3 m deep, from x = 2 to x = 12.
    s.run(
        "water.add",
        &json!({"name": "Pond", "level_m": 3, "outline": [[2, -20], [12, -20], [12, 20], [2, 20]]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Frogman", "position": [-3, 0, 0], "components": [swimmer(json!({"enabled": true}))]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Walker", "position": [-3, 0, 3], "components": [{"type": "character"}]}),
    )
    .unwrap();
    // The block is in the document as it was given, and round-trips.
    let e = s.run("entity.get", &json!({"id": "Frogman"})).unwrap();
    assert_eq!(e["components"][0]["swim"], json!({"enabled": true}), "{e}");
    let text = s.document().to_json().unwrap();
    assert_eq!(&World::from_json(&text).unwrap(), s.document());
    s.run("sim.start", &json!({})).unwrap();
    for name in ["Frogman", "Walker"] {
        s.run(
            "sim.input",
            &json!({"entity": name, "forward": 1, "yaw_deg": -90}),
        )
        .unwrap();
    }
    // 5 m of dry land at 1.6 m/s is 187.5 ticks: the 188th ends in the pond, where the water
    // is 3 m deep. The frogman floats at once, 1.5 m under the surface (y = 1.5), its eye
    // (1.65 over its feet) 0.15 m over it; the walker is refused at the edge and stands dry.
    ticks(&mut s, 188);
    let frogman = state_of(&mut s, "Frogman");
    let walker = state_of(&mut s, "Walker");
    assert!(
        (frogman["position"][0].as_f64().unwrap() - 2.013333333333).abs() < 1e-6,
        "{frogman}"
    );
    assert_eq!(frogman["position"][1], 1.5, "{frogman}");
    assert_eq!(frogman["swimming"], true, "{frogman}");
    assert_eq!(frogman["water_depth_m"], 1.5, "{frogman}");
    assert_eq!(frogman["grounded"], true, "the water is ground to it");
    let eye = frogman["eye"].clone();
    assert!(
        (eye[1].as_f64().unwrap() - 3.15).abs() < 1e-9,
        "the eye just over the surface: {eye}"
    );
    assert!(
        walker.get("swimming").is_none(),
        "no block, no word: {walker}"
    );
    assert_eq!(walker["water_depth_m"], Value::Null, "{walker}");
    assert!(
        (walker["position"][0].as_f64().unwrap() - 1.986666666667).abs() < 1e-6,
        "{walker}"
    );
    // 599 ticks at 1 m/s: 0.013 m short of the far edge, to the tick, still at the surface.
    ticks(&mut s, 599);
    let frogman = state_of(&mut s, "Frogman");
    assert!(
        (frogman["position"][0].as_f64().unwrap() - 11.996666666667).abs() < 1e-6,
        "{frogman}"
    );
    assert_eq!(frogman["position"][1], 1.5, "{frogman}");
    assert_eq!(frogman["swimming"], true, "{frogman}");
    assert_eq!(frogman["water_depth_m"], 1.5, "{frogman}");
    // Out: the 788th tick ends past the edge; it comes down the 1.5 m to the ground and walks
    // on at 1.6 m/s (239 ticks: 6.37 m on from the edge) and is swimming no more. The walker
    // never moved.
    seconds(&mut s, 4);
    let p = position(&mut s, "Frogman");
    assert!(
        (p[0] - 18.386).abs() < 0.01 && p[1].abs() < 1e-9 && p[2].abs() < 1e-6,
        "{p:?}"
    );
    let frogman = state_of(&mut s, "Frogman");
    assert_eq!(frogman["swimming"], false, "{frogman}");
    assert_eq!(frogman["water_depth_m"], Value::Null, "{frogman}");
    let walker = state_of(&mut s, "Walker");
    assert!(walker["position"][0].as_f64().unwrap() < 2.0, "{walker}");
    // Over the same crossing again, tick by tick: never under the surface (the eye over it,
    // the feet at the float level), never in the ground.
    let mut again = flat();
    again
        .run(
            "water.add",
            &json!({"name": "Pond", "level_m": 3, "outline": [[2, -20], [12, -20], [12, 20], [2, 20]]}),
        )
        .unwrap();
    again
        .run(
            "entity.add",
            &json!({"name": "Frogman", "position": [-3, 0, 0], "components": [swimmer(json!({"enabled": true}))]}),
        )
        .unwrap();
    again.run("sim.start", &json!({})).unwrap();
    again
        .run(
            "sim.input",
            &json!({"entity": "Frogman", "forward": 1, "yaw_deg": -90}),
        )
        .unwrap();
    let mut wet = 0;
    for _ in 0..788 {
        ticks(&mut again, 1);
        let c = state_of(&mut again, "Frogman");
        let y = c["position"][1].as_f64().unwrap();
        assert!(y >= -1e-9, "never in the ground: {c}");
        if c["swimming"] == true {
            wet += 1;
            assert!((y - 1.5).abs() < 1e-9, "the feet at the float level: {c}");
            assert!(
                c["eye"][1].as_f64().unwrap() >= 3.0 - 1e-9,
                "the eye over it: {c}"
            );
        }
    }
    assert_eq!(
        wet, 600,
        "from the tick it entered to the one before the far edge"
    );
}

#[test]
fn a_block_that_is_not_allowed_is_refused_by_name_and_changes_nothing() {
    let mut s = flat();
    for (swim, needles) in [
        (
            json!({"enabled": true, "speed_mps": 0}),
            &["character.swim.speed_mps", "0.1 to 10"][..],
        ),
        (
            json!({"speed_mps": -1.0}),
            &["character.swim.speed_mps"][..],
        ),
        (
            json!({"enabled": true, "float_depth_m": 1.7}),
            &["character.swim.float_depth_m", "eye_height_m 1.65"][..],
        ),
        (
            json!({"enabled": true, "breath_s": 0}),
            &["character.swim.breath_s"][..],
        ),
        (json!({"diving": true}), &["unknown field `diving`"][..]),
        (json!(true), &["components[0]", "swim"][..]),
    ] {
        refuse(
            &mut s,
            "entity.add",
            json!({"name": "Odd", "position": [0, 0, 0], "components": [swimmer(swim)]}),
            needles,
        );
    }
    // Nothing was added; a good block is.
    assert_eq!(s.document().entity_count(), 0);
    s.run(
        "entity.add",
        &json!({"name": "Odd", "position": [0, 0, 0], "components": [swimmer(json!({"enabled": true, "speed_mps": 0.8, "breath_s": 30}))]}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Odd"})).unwrap();
    assert_eq!(
        e["components"][0]["swim"],
        json!({"enabled": true, "speed_mps": 0.8, "breath_s": 30.0}),
        "{e}"
    );
    // The swim block of a character as `component.list` describes it.
    let list = s.run("component.list", &json!({})).unwrap();
    let said = list.to_string();
    assert!(
        said.contains("swim") && said.contains("float_depth_m"),
        "{said}"
    );
}

#[test]
fn swimming_is_said_and_hashed_only_while_the_block_is_there() {
    // Three dry worlds, the same walk: the hash is the document's too (its static hash), so
    // the block on and the block off are two documents and two hashes, and the old hash is
    // kept only without the block. `swimming` is said only while the block is there.
    let mut hashes = Vec::new();
    for swim in [None, Some(json!({})), Some(json!({"enabled": true}))] {
        let mut s = flat();
        let mut components = vec![json!({"type": "character"})];
        if let Some(swim) = &swim {
            components = vec![swimmer(swim.clone())];
        }
        s.run(
            "entity.add",
            &json!({"name": "One", "position": [-3, 0, 0], "components": components}),
        )
        .unwrap();
        s.run("sim.start", &json!({})).unwrap();
        s.run(
            "sim.input",
            &json!({"entity": "One", "forward": 1, "yaw_deg": -90}),
        )
        .unwrap();
        seconds(&mut s, 2);
        let state = s.run("sim.state", &json!({})).unwrap();
        hashes.push(state["hash"].clone());
        assert!(
            (state["characters"][0]["position"][0].as_f64().unwrap() - 0.2).abs() < 1e-9,
            "{state}"
        );
        match swim {
            None => assert!(state["characters"][0].get("swimming").is_none(), "{state}"),
            Some(_) => assert_eq!(state["characters"][0]["swimming"], false, "{state}"),
        }
    }
    assert_ne!(
        hashes[0], hashes[1],
        "the block is in the document: {hashes:?}"
    );
    assert_ne!(
        hashes[1], hashes[2],
        "on or off is in the document: {hashes:?}"
    );
}

#[test]
fn a_path_and_a_patrol_cross_the_water_for_a_swimmer_and_go_round_for_anyone_else() {
    let mut s = flat();
    // 2 m deep, 16 m by 28 m, between the two shores.
    s.run(
        "water.add",
        &json!({"name": "Pond", "level_m": 2, "outline": [[-8, -14], [8, -14], [8, 14], [-8, 14]]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Frogman", "at": [-12, 0], "components": [swimmer(json!({"enabled": true})), {"type": "behaviour"}]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Walker", "at": [-12, 2], "components": [{"type": "character"}, {"type": "behaviour"}]}),
    )
    .unwrap();
    s.run("nav.build", &json!({})).unwrap();
    let way = |s: &mut Session, agent: Value| {
        let mut params = json!({"from": [-12, 0], "to": [12, 0]});
        if !agent.is_null() {
            params["agent"] = agent;
        }
        s.run("nav.path", &params).unwrap()
    };
    // Anyone: the way is round, 45 m of it, and nothing is swum.
    let round = way(&mut s, Value::Null);
    assert!(round["length_m"].as_f64().unwrap() > 44.0, "{round}");
    assert_eq!(round["swim_m"], 0.0, "{round}");
    assert_eq!(round["agent"]["swim"], Value::Null, "{round}");
    assert_eq!(
        way(&mut s, json!("Walker"))["length_m"],
        round["length_m"],
        "a character without the block"
    );
    // A swimmer: straight across, 16 of the 24 m swum, at the engine's numbers.
    let across = way(&mut s, json!({"swim": true}));
    assert_eq!(across["length_m"], 24.0, "{across}");
    assert!(
        (across["swim_m"].as_f64().unwrap() - 16.0).abs() < 0.3,
        "{across}"
    );
    assert_eq!(
        across["agent"]["swim"],
        json!({"float_depth_m": 1.5, "cost": 1.6}),
        "{across}"
    );
    let mine = way(&mut s, json!("Frogman"));
    assert_eq!(mine["length_m"], 24.0, "{mine}");
    assert!(
        (mine["swim_m"].as_f64().unwrap() - 16.0).abs() < 0.3,
        "{mine}"
    );
    // The cost is data: at 5 it goes round, as anyone does.
    let dear = way(&mut s, json!({"swim": {"cost": 5}}));
    assert!(dear["length_m"].as_f64().unwrap() > 44.0, "{dear}");
    assert_eq!(dear["swim_m"], 0.0, "{dear}");
    // A bad block names the field and the nearest valid value.
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [-12, 0], "to": [12, 0], "agent": {"swim": "yes"}}),
        &["`agent.swim` must be true, false or"][..],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [-12, 0], "to": [12, 0], "agent": {"swim": {"float_depth_m": 0}}}),
        &["`swim.float_depth_m` is 0", "0.1 to 1.8"][..],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [-12, 0], "to": [12, 0], "agent": {"swim": {"depth": 1}}}),
        &["`agent.swim` has no field `depth`"][..],
    );
    // Patrols: the frogman swims across, the walker goes round, and each reaches the far
    // point.
    s.run("sim.start", &json!({})).unwrap();
    let answer = s
        .run(
            "gm.order",
            &json!({"entity": ["Frogman", "Walker"], "order": "patrol", "route": [[-12, 0], [12, 0]], "path": "nav"}),
        )
        .unwrap();
    for (i, name) in ["Frogman", "Walker"].iter().enumerate() {
        assert_eq!(answer["ordered"][i]["walk"]["ok"], true, "{name}: {answer}");
    }
    let (mut swum, mut round) = (false, false);
    let (mut frogman_there, mut walker_there) = (false, false);
    for _ in 0..150 {
        seconds(&mut s, 1);
        let f = state_of(&mut s, "Frogman");
        if f["swimming"] == true {
            swum = true;
            let x = f["position"][0].as_f64().unwrap();
            assert!(x > -8.0 && x < 8.0, "it swims over the pond: {f}");
        }
        let w = state_of(&mut s, "Walker");
        assert!(w.get("swimming").is_none(), "{w}");
        let (fx, fz) = (
            f["position"][0].as_f64().unwrap(),
            f["position"][2].as_f64().unwrap(),
        );
        let (wx, wz) = (
            w["position"][0].as_f64().unwrap(),
            w["position"][2].as_f64().unwrap(),
        );
        if far(fx, fz, 12.0, 0.0) < 1.0 {
            frogman_there = true;
        }
        if far(wx, wz, 12.0, 0.0) < 1.0 {
            walker_there = true;
        }
        if wx > -8.0 && wx < 8.0 && wz.abs() > 13.0 {
            round = true;
            assert!(wx.abs() <= 8.0, "{w}");
        }
        if frogman_there && walker_there {
            break;
        }
    }
    assert!(
        swum && frogman_there,
        "the frogman swam across to the far point"
    );
    assert!(
        round && walker_there,
        "the walker went round the pond to the far point"
    );
}
