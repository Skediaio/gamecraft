//! Lamplighter Drift's stills over the control protocol of a `serve` session of its project:
//! the start screen, the game in play at two points of the playthrough with the game's own HUD
//! profile (the lamps lit, the oil, the night's clock, the wind), the won screen and the two
//! game-over screens. They need a GPU. Without an adapter these tests print one line and pass,
//! unless `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::PathBuf;

/// Whether this machine can draw; prints why not, or fails when a GPU is required.
fn has_gpu(error: &str) -> bool {
    if error.contains("no GPU was found") {
        assert!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
            "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {error}"
        );
        println!("skipped: no GPU adapter on this machine");
        return false;
    }
    true
}

type Picture = (u32, u32, Vec<u8>);

/// Decodes a PNG into (width, height, RGBA pixels).
fn decode_rgba(bytes: &[u8]) -> Picture {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let data = &buf[..info.buffer_size()];
    let step = info.color_type.samples();
    let rgba: Vec<u8> = data
        .chunks_exact(step)
        .flat_map(|p| {
            let mut px = vec![p[0], p[1], p[2], 255];
            if step == 4 {
                px[3] = p[3];
            }
            px
        })
        .collect();
    (info.width, info.height, rgba)
}

/// Pixels of a rectangle that differ between two pictures.
fn differing(a: &Picture, b: &Picture) -> usize {
    assert_eq!(a.0, b.0);
    assert_eq!(a.1, b.1);
    a.2.as_chunks::<4>()
        .0
        .iter()
        .zip(b.2.as_chunks::<4>().0.iter())
        .filter(|(p, q)| p != q)
        .count()
}

/// The share of a picture's pixels that are far from grey: a town of bricks and roofs has
/// many, a menu over a dimmed world fewer, an empty sky none.
fn coloured_share(a: &Picture) -> f64 {
    let n =
        a.2.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| {
                let [r, g, b] = [p[0], p[1], p[2]].map(i32::from);
                r.max(g).max(b) - r.min(g).min(b) > 60
            })
            .count();
    n as f64 / (a.0 * a.1) as f64
}

fn example(name: &str) -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().and_then(|p| p.parent()).unwrap();
    root.join("examples").join(name)
}

fn widgets(state: &Value, bind: &str) -> Value {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))["value"]
        .clone()
}

/// The words of a menu's screen: every text element's text.
fn words(view: &Value) -> Vec<String> {
    view["columns"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|column| column.as_array())
        .flatten()
        .filter(|e| e["kind"] == "text")
        .filter_map(|e| e["text"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn the_stills_show_the_start_screen_the_game_the_win_and_the_two_game_overs() {
    let dir = Temp::new("lamplighter-stills");
    let project = std::fs::canonicalize(example("lamplighter-drift").join("project")).unwrap();
    let mut s = Server::start(
        "serve",
        &[
            "--file",
            project.to_str().unwrap(),
            "--automation-write-root",
            dir.0.to_str().unwrap(),
        ],
        &dir.0,
    );
    // A picture draws the HUD or a menu over the world, one of them.
    let still = |file: &str, ui: Option<&str>| {
        let mut p = json!({"width": 1280, "height": 720, "path": file});
        match ui {
            Some(ui) => p["ui"] = json!(ui),
            None => p["hud"] = json!("lamplighter"),
        }
        p
    };
    // The start screen, as the game opens: the document's `phase` is 0.
    let start = s.reply("view.render", still("start.png", Some("start")));
    if start["ok"] != true && !has_gpu(start["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(start["ok"], true, "{start}");
    assert_eq!(start["result"]["ui"]["menu"], json!("start"), "{start}");
    assert_eq!(start["result"]["problems"], json!([]), "{start}");
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("start"), "the start screen is open");
    assert_eq!(state["pause"], json!(true), "{state}");
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("Drift over the town") && shown.contains("18 rooftop lamps"),
        "{shown}"
    );
    assert!(shown.contains("pitch"), "{shown}");

    // Play: the playthrough up to two points, with the HUD's numbers read as the scripts
    // count them. `play_to` sends the script's lines in order and stops at a number of ticks,
    // halfway through a step if need be, and goes on from there when called again.
    s.ok("sim.start", json!({}));
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("lamplighter-drift").join("playthrough.json")).unwrap(),
    )
    .unwrap();
    let steps = script.as_array().unwrap();
    let (mut at, mut ticks, mut pending) = (0_usize, 0_u64, 0_u64);
    let mut play_to = |s: &mut Server, up_to: u64| {
        while ticks < up_to && at < steps.len() {
            let step = &steps[at];
            let (command, params) = (step[0].as_str().unwrap(), step[1].clone());
            if command != "sim.step" {
                s.ok(command, params);
                at += 1;
                continue;
            }
            let n = if pending > 0 {
                pending
            } else {
                params["ticks"].as_u64().unwrap()
            };
            let now = n.min(up_to - ticks);
            s.ok(command, json!({"ticks": now}));
            ticks += now;
            if now < n {
                pending = n - now;
            } else {
                pending = 0;
                at += 1;
            }
        }
    };
    // 400 ticks: five lamps lit, the wind in the east at its full speed, all the oil left.
    play_to(&mut s, 400);
    let play = s.ok("view.render", still("play.png", None));
    assert_eq!(play["hud"]["profile"], json!("lamplighter"), "{play}");
    assert!(
        play["hud"]["drawn"].as_u64().unwrap() >= 6,
        "the HUD's widgets: {play}"
    );
    assert_eq!(play["problems"], json!([]), "{play}");
    let state = s.ok("hud.state", json!({"profile": "lamplighter"}));
    assert_eq!(widgets(&state, "var.lit"), json!(5.0), "{state}");
    assert_eq!(widgets(&state, "var.lives"), json!(3.0), "{state}");
    assert_eq!(widgets(&state, "var.wind"), json!("east"), "{state}");
    assert_eq!(widgets(&state, "var.wind_speed"), json!(3.5), "{state}");
    assert!(
        widgets(&state, "var.clock_text")
            .as_str()
            .is_some_and(|t| t.contains(':')),
        "{state}"
    );
    assert_eq!(
        s.ok("ui.state", json!({}))["open"],
        json!(false),
        "no screen"
    );
    // 1000 ticks: thirteen lamps lit, the wind has turned to the west.
    play_to(&mut s, 1000);
    let late = s.ok("view.render", still("late.png", None));
    assert_eq!(late["problems"], json!([]), "{late}");
    let state = s.ok("hud.state", json!({"profile": "lamplighter"}));
    assert_eq!(widgets(&state, "var.lit"), json!(13.0), "{state}");
    assert_eq!(widgets(&state, "var.wind"), json!("west"), "{state}");

    // The rest of the playthrough wins: the won screen shows itself, with the score.
    play_to(&mut s, u64::MAX);
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("won"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    let shown = words(&state).join(" | ");
    assert!(shown.contains("Score 1924"), "{shown}");
    let won = s.ok("view.render", still("won.png", Some("won")));
    assert_eq!(won["ui"]["menu"], json!("won"), "{won}");
    assert_eq!(won["problems"], json!([]), "{won}");
    assert_eq!(
        s.ok("hud.state", json!({"profile": "lamplighter"}))["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bind"] == "var.lit")
            .unwrap()["value"],
        json!(18.0)
    );

    // Play again and dive into the roofs: three crashes, and the game-over screen for the
    // oil comes up with the reason and the lamps that were lit.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    let crash: Value = serde_json::from_str(
        &std::fs::read_to_string(example("lamplighter-drift").join("lose-crash.json")).unwrap(),
    )
    .unwrap();
    for step in crash.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("lost"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("Three crashes") && shown.contains("of 18 lamps lit"),
        "{shown}"
    );
    let over = s.ok("view.render", still("lost.png", Some("lost")));
    assert_eq!(over["ui"]["menu"], json!("lost"), "{over}");
    assert_eq!(over["problems"], json!([]), "{over}");
    assert_eq!(
        s.ok("hud.state", json!({"profile": "lamplighter"}))["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bind"] == "var.lives")
            .unwrap()["value"],
        json!(0.0)
    );

    // And the clock: flying level, high lamps stay dark, and the other game-over screen comes
    // up when the night falls.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    let night: Value = serde_json::from_str(
        &std::fs::read_to_string(example("lamplighter-drift").join("lose-night.json")).unwrap(),
    )
    .unwrap();
    for step in night.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("lost-night"), "{state}");
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("went dark") && shown.contains("0 of 18 lamps lit"),
        "{shown}"
    );
    let night = s.ok("view.render", still("night.png", Some("lost-night")));
    assert_eq!(night["ui"]["menu"], json!("lost-night"), "{night}");
    assert_eq!(night["problems"], json!([]), "{night}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (start, play, late, won, over, night) = (
        pic("start.png"),
        pic("play.png"),
        pic("late.png"),
        pic("won.png"),
        pic("lost.png"),
        pic("night.png"),
    );
    println!(
        "stills: coloured share start {:.3}, play {:.3}, late {:.3}, won {:.3}, lost {:.3}, night {:.3}; the won screen differs from the game in {} pixels, the game-over screens in {} and {}; the town went on in {} pixels",
        coloured_share(&start),
        coloured_share(&play),
        coloured_share(&late),
        coloured_share(&won),
        coloured_share(&over),
        coloured_share(&night),
        differing(&play, &won),
        differing(&play, &over),
        differing(&play, &night),
        differing(&play, &late),
    );
    // A game in play is a good tenth of saturated pixels (the bricks, the roofs, the pavers,
    // the glider); the start screen and the game-over screens, dimmed, far less.
    assert!(
        coloured_share(&play) > 0.08,
        "no coloured town in play: {:?}",
        play.0
    );
    assert!(
        coloured_share(&start) < 0.05,
        "the start screen dims the world"
    );
    assert!(
        coloured_share(&night) < 0.05,
        "the game-over screen dims the world"
    );
    assert!(differing(&play, &won) > 100_000, "no won screen");
    assert!(differing(&play, &over) > 100_000, "no game-over screen");
    assert!(
        differing(&play, &night) > 100_000,
        "no game-over screen for the night"
    );
    assert!(
        differing(&over, &night) > 100_000,
        "the two game-over screens say the same"
    );
    assert!(differing(&play, &late) > 100_000, "the town did not go on");
}
