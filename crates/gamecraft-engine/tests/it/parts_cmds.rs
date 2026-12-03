//! The commands of a launcher's separable parts (`docs/design/clips.md`): `launcher.part` sets
//! a held part's state while the world plays and the selector's start in a document,
//! `launcher.charge` sends the bolt home, the states and the loose parts show in `sim.state`,
//! `entity.get` and `sim.fire`, a bad value names its parameter, and a journal replays it all
//! to the same hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{NodeBounds, NodePart, Socket, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const ASSET: &str = "models/rifle.glb";

/// A flat range with a rifleman whose launcher declares every part, on a model the host
/// measured (a case, a magazine, and the sockets the parts come out of).
fn range() -> Session {
    let mut s = Session::new(World::new("Range", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "model", "asset": ASSET},
            {"type": "launcher", "rate_s": 0.1, "magazine": 2, "reload_s": 1, "dispersion_mrad": 0,
             "parts": {
                "cover": {"node": "port_cover", "states": {"open": "cover_open"}},
                "bolt": {"node": "bolt_carrier", "states": {"back": "bolt_back"}},
                "selector": {"node": "selector", "at_start": "semi",
                             "states": {"semi": null, "auto": "selector_auto"}}},
             "ejects": {"node": "case", "socket": "eject_port", "speed_mps": 3, "spin_rps": 4,
                        "mass_kg": 0.01, "life_s": 2},
             "drops": {"node": "magazine", "mass_kg": 0.2, "life_s": 3}}]}),
    );
    s.set_model_bounds(
        [(
            ASSET.to_string(),
            gamecraft_world::ModelBounds {
                min: [-0.05, -0.1, -0.8],
                max: [0.05, 0.2, 0.05],
            },
        )]
        .into(),
    );
    s.set_model_nodes(
        [(
            ASSET.to_string(),
            [
                (
                    "case".to_string(),
                    NodePart {
                        position: [0.02, 0.155, -0.10],
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        bounds: Some(NodeBounds {
                            min: [0.015, 0.135, -0.12],
                            max: [0.025, 0.175, -0.08],
                        }),
                    },
                ),
                (
                    "magazine".to_string(),
                    NodePart {
                        position: [0.0, 0.1, -0.08],
                        rotation: [0.0, 0.0, 0.0, 1.0],
                        bounds: Some(NodeBounds {
                            min: [-0.015, 0.0, -0.11],
                            max: [0.015, 0.2, -0.05],
                        }),
                    },
                ),
            ]
            .into(),
        )]
        .into(),
    );
    let socket = |position: [f64; 3]| Socket {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        joint: None,
        local: gamecraft_world::LocalFrame::IDENTITY,
        hides: Vec::new(),
        covers: Vec::new(),
    };
    s.set_model_sockets(
        [(
            ASSET.to_string(),
            BTreeMap::from([
                ("muzzle".to_string(), socket([0.0, 0.13, -0.75])),
                ("eject_port".to_string(), socket([0.02, 0.155, -0.10])),
                ("magazine_well".to_string(), socket([0.0, 0.1, -0.08])),
            ]),
        )]
        .into(),
    );
    s
}

fn states(r: &Value) -> &Value {
    &r["parts"]
}

/// While the world plays, `launcher.part` sets a state the part declares, the shots move the
/// cover and the bolt, `launcher.charge` sends the bolt home, and everything shows in
/// `sim.state` and `entity.get`.
#[test]
fn a_part_is_set_and_shown_while_playing() {
    let mut s = range();
    // Without a simulation the cover and the bolt are the shots' to move.
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Rifleman", "part": "cover", "state": "open"}),
        &[
            "no simulation is running",
            "cover follows the shots",
            "sim.start",
        ],
    );
    s.run("sim.start", &json!({})).unwrap();
    let r = s
        .run(
            "launcher.part",
            &json!({"entity": "Rifleman", "part": "selector", "state": "auto"}),
        )
        .unwrap();
    assert_eq!(states(&r)["selector"], "auto", "{r}");
    assert_eq!(states(&r)["cover"], "closed");
    assert_eq!(states(&r)["bolt"], "home");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(
        state["characters"][0]["parts"]["selector"], "auto",
        "{state}"
    );
    assert!(state["loose"].as_array().unwrap().is_empty());
    let got = s.run("entity.get", &json!({"id": "Rifleman"})).unwrap();
    assert_eq!(got["parts"]["selector"], "auto");
    // The rest pose's states are always the part's.
    let r = s
        .run(
            "launcher.part",
            &json!({"entity": "Rifleman", "part": "cover", "state": "open"}),
        )
        .unwrap();
    assert_eq!(states(&r)["cover"], "open");
    let r = s
        .run(
            "launcher.part",
            &json!({"entity": "Rifleman", "part": "cover", "state": "closed"}),
        )
        .unwrap();
    assert_eq!(states(&r)["cover"], "closed");
    // Two shots empty the magazine: the cover opened at the first, the bolt is held back by
    // the second, a case came out of each and the magazine dropped; `launcher.charge` sends
    // the bolt home before the reload ends.
    let r = s.run("sim.fire", &json!({"entity": "Rifleman"})).unwrap();
    assert_eq!(states(&r)["cover"], "open", "{r}");
    assert_eq!(r["loose"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["loose"][0]["node"], "case");
    assert_eq!(r["loose"][0]["entity"], 1);
    s.run("sim.step", &json!({"ticks": 7})).unwrap();
    let r = s.run("sim.fire", &json!({"entity": "Rifleman"})).unwrap();
    assert_eq!(states(&r)["bolt"], "back", "{r}");
    let loose: Vec<&str> = r["loose"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["node"].as_str().unwrap())
        .collect();
    assert_eq!(loose, ["case", "case", "magazine"], "{r}");
    let r = s
        .run("launcher.charge", &json!({"entity": "Rifleman"}))
        .unwrap();
    assert_eq!(states(&r)["bolt"], "home", "{r}");
    assert_eq!(
        states(&r)["cover"],
        "open",
        "the charge moves the bolt only"
    );
    // The end of the reload leaves it home; the cases lived two seconds and went.
    let r = s.run("sim.step", &json!({"ticks": 60})).unwrap();
    assert_eq!(r["characters"][0]["parts"]["bolt"], "home", "{r}");
    s.run("sim.step", &json!({"ticks": 100})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    let loose: Vec<&str> = state["loose"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["node"].as_str().unwrap())
        .collect();
    assert_eq!(loose, ["magazine"], "{state}");
    assert!(state["loose"][0]["sleeping"].as_bool().unwrap(), "{state}");
    // Its three seconds over: nothing is loose.
    s.run("sim.step", &json!({"ticks": 90})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(state["loose"].as_array().unwrap().is_empty(), "{state}");
}

/// A bad value names its parameter and the nearest valid one; the session is as it was.
#[test]
fn a_bad_part_or_state_names_what_it_should_be() {
    let mut s = range();
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Rifleman", "part": "trigger", "state": "open"}),
        &["`part`", "trigger", "cover", "bolt", "selector"],
    );
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Rifleman", "part": "bolt", "state": "sideways"}),
        &["`sideways`", "bolt part", "back, home"],
    );
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Rifleman", "part": "selector", "state": "burst"}),
        &["`burst`", "selector", "auto, semi"],
    );
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Target", "part": "cover", "state": "open"}),
        &["Target", "no entity has"],
    );
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Rifleman", "part": "cover"}),
        &["`state`"],
    );
    refuse(
        &mut s,
        "launcher.charge",
        json!({"entity": "Nobody"}),
        &["Nobody", "no entity has"],
    );
    // Without a simulation there is nothing to charge.
    s.run("sim.stop", &json!({})).unwrap();
    refuse(
        &mut s,
        "launcher.charge",
        json!({"entity": "Rifleman"}),
        &["no simulation is running", "sim.start"],
    );
}

/// Without a simulation `launcher.part` sets where the selector starts in the document, as
/// one undo step; the cover and the bolt refuse, saying why.
#[test]
fn a_selector_start_is_set_in_the_document_and_undone() {
    let mut s = range();
    let r = s
        .run(
            "launcher.part",
            &json!({"entity": "Rifleman", "part": "selector", "state": "auto"}),
        )
        .unwrap();
    assert_eq!(r["at_start"], "auto");
    let got = s.run("entity.get", &json!({"id": "Rifleman"})).unwrap();
    let launcher = &got["components"][2];
    assert_eq!(launcher["parts"]["selector"]["at_start"], "auto", "{got}");
    assert!(s.can_undo());
    s.undo().unwrap();
    let got = s.run("entity.get", &json!({"id": "Rifleman"})).unwrap();
    assert_eq!(
        got["components"][2]["parts"]["selector"]["at_start"],
        "semi"
    );
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Rifleman", "part": "selector", "state": "burst"}),
        &["`burst`", "auto, semi"],
    );
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Rifleman", "part": "bolt", "state": "back"}),
        &["no simulation is running", "bolt follows the shots"],
    );
}

/// A journal replays `launcher.part` and `launcher.charge` to the same hash.
#[test]
fn the_journal_replays_the_parts_to_the_same_hash() {
    let mut s = range();
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "launcher.part",
        &json!({"entity": "Rifleman", "part": "selector", "state": "auto"}),
    )
    .unwrap();
    s.run("sim.fire", &json!({"entity": "Rifleman"})).unwrap();
    s.run("sim.step", &json!({"ticks": 7})).unwrap();
    s.run("sim.fire", &json!({"entity": "Rifleman"})).unwrap();
    s.run("launcher.charge", &json!({"entity": "Rifleman"}))
        .unwrap();
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let hash = r["hash"].as_str().unwrap();
    let journal = s.journal().unwrap();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert!(commands.contains(&"launcher.part"), "{commands:?}");
    assert!(commands.contains(&"launcher.charge"), "{commands:?}");
    let mut replay = journal.replay(Some(37)).unwrap();
    assert_eq!(replay.tick, 37);
    let replayed = replay
        .session
        .run("sim.state", &json!({"hash": true}))
        .unwrap();
    assert_eq!(replayed["hash"].as_str().unwrap(), hash, "{replayed}");
}

/// A launcher without parts has nothing to set, and a world without loose parts lists none.
#[test]
fn a_launcher_without_parts_refuses() {
    let mut s = Session::new(World::new("Bare", 1));
    s.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Post", "at": [0, 0], "components": [
            {"type": "launcher", "rate_s": 0.5, "damage_per_joule": 0.03}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    refuse(
        &mut s,
        "launcher.part",
        json!({"entity": "Post", "part": "cover", "state": "open"}),
        &["launcher 1", "no cover part", "launcher.parts.cover"],
    );
    refuse(
        &mut s,
        "launcher.charge",
        json!({"entity": "Post"}),
        &["launcher 1", "no bolt part", "launcher.parts.bolt"],
    );
    let got = s.run("entity.get", &json!({"id": "Post"})).unwrap();
    assert!(got.get("parts").is_none(), "{got}");
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(state["loose"].as_array().unwrap().is_empty());
}

/// Where the parts branch met the actions branch (`docs/design/clips.md`, *The selector and
/// the fire mode*): the lever follows the fire mode, `sim.step` tells the picture of it in
/// `shots` with the mode and only when the lever moved, `launcher.part` still moves it by
/// hand, and a mode the lever has no state for leaves it.
#[test]
fn the_selector_follows_the_fire_mode_and_the_step_tells_it() {
    let mut s = range();
    s.run(
        "entity.set_component",
        &json!({"id": "Rifleman", "component": {"type": "launcher", "rate_s": 0.1,
            "magazine": 2, "reload_s": 1, "dispersion_mrad": 0,
            "fire_modes": ["safe", "semi", "auto", "burst"],
            "parts": {"selector": {"node": "selector", "at_start": "safe", "states": {
                "safe": null, "semi": "selector_semi", "auto": "selector_auto"}}}}}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let step = |s: &mut Session, ticks: u64| s.run("sim.step", &json!({"ticks": ticks})).unwrap();
    step(&mut s, 1);
    assert!(step(&mut s, 1)["shots"].as_array().unwrap().is_empty());
    let press = |s: &mut Session| {
        s.run(
            "sim.input",
            &json!({"entity": "Rifleman", "fire_mode": true}),
        )
        .unwrap();
    };
    // Safe to semi: told once, with the mode, at the muzzle; the lever is where the state
    // holds it, for `sim.state` and `entity.get` alike.
    press(&mut s);
    let told = step(&mut s, 1);
    let shots = told["shots"].as_array().unwrap();
    assert_eq!(shots.len(), 1, "{told}");
    assert_eq!(shots[0]["tick"], 3, "{told}");
    assert_eq!(
        shots[0]["at_s"].as_f64(),
        Some(shots[0]["tick"].as_u64().unwrap() as f64 * gamecraft_sim::DT),
        "{told}"
    );
    assert_eq!(shots[0]["shot"], json!(["selector"]), "{told}");
    assert_eq!(shots[0]["mode"], "semi", "{told}");
    assert_eq!(shots[0]["point"].as_array().unwrap().len(), 3, "{told}");
    let state = s.run("sim.state", &json!({})).unwrap();
    let c = &state["characters"][0];
    assert_eq!(shots[0]["entity"], c["id"], "{told} {c}");
    assert_eq!(
        (c["fire_mode"].clone(), c["parts"]["selector"].clone()),
        (json!("semi"), json!("semi")),
        "{c}"
    );
    let got = s.run("entity.get", &json!({"id": "Rifleman"})).unwrap();
    assert_eq!(got["parts"]["selector"], "semi", "{got}");
    // Told once: the next step without a press says nothing.
    assert!(step(&mut s, 1)["shots"].as_array().unwrap().is_empty());
    // Semi to auto: told.
    press(&mut s);
    let told = step(&mut s, 1);
    assert_eq!(
        (
            told["shots"][0]["shot"].clone(),
            told["shots"][0]["mode"].clone()
        ),
        (json!(["selector"]), json!("auto")),
        "{told}"
    );
    // Auto to burst: the lever has no state for burst, so it stays and nothing is told.
    press(&mut s);
    let told = step(&mut s, 1);
    assert!(told["shots"].as_array().unwrap().is_empty(), "{told}");
    let state = s.run("sim.state", &json!({})).unwrap();
    let c = &state["characters"][0];
    assert_eq!(
        (c["fire_mode"].clone(), c["parts"]["selector"].clone()),
        (json!("burst"), json!("auto")),
        "{c}"
    );
    // By hand to where the next press puts the mode (safe): the lever is there already, so
    // the press moves nothing and says nothing, and the state is where it was put.
    s.run(
        "launcher.part",
        &json!({"entity": "Rifleman", "part": "selector", "state": "safe"}),
    )
    .unwrap();
    assert!(step(&mut s, 1)["shots"].as_array().unwrap().is_empty());
    press(&mut s);
    let told = step(&mut s, 1);
    assert!(told["shots"].as_array().unwrap().is_empty(), "{told}");
    let state = s.run("sim.state", &json!({})).unwrap();
    let c = &state["characters"][0];
    assert_eq!(
        (c["fire_mode"].clone(), c["parts"]["selector"].clone()),
        (json!("safe"), json!("safe")),
        "{c}"
    );
}
