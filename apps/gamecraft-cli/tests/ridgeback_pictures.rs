//! Ridgeback Run's stills over the control protocol of a `serve` session of its project: the
//! start screen, the race at two points of the playthrough with the game's own HUD profile (the
//! clock, the gate, the speed, the gear), the won screen, the two game-over screens and the
//! pause menu. They need a GPU. Without an adapter these tests print one line and pass, unless
//! `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a failure.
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

/// The share of a picture's pixels that are far from grey: a green under a grey sky, with a
/// red car, has many; a menu over a dimmed world fewer.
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
fn the_stills_show_the_start_screen_the_race_the_win_the_two_game_overs_and_the_pause() {
    let dir = Temp::new("ridgeback-stills");
    let project = std::fs::canonicalize(example("ridgeback-run").join("project")).unwrap();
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
            None => p["hud"] = json!("ridgeback"),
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
    assert!(shown.contains("all 8 gates"), "{shown}");
    assert!(shown.contains("Press R:"), "the reset key: {shown}");

    // Play: the playthrough up to two points, with the HUD's numbers read as the scripts
    // count them. `play_to` sends the script's lines in order and stops at a number of ticks,
    // halfway through a step if need be, and goes on from there when called again.
    s.ok("sim.start", json!({}));
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("ridgeback-run").join("playthrough.json")).unwrap(),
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
    // 480 ticks (eight seconds in): the car is on the pit straight, running up to its speed.
    play_to(&mut s, 480);
    let play = s.ok("view.render", still("play.png", None));
    assert_eq!(play["hud"]["profile"], json!("ridgeback"), "{play}");
    // The gate, the clock and the dashboard are in the picture: since 2026-12-08 a picture's
    // HUD is the one of whoever sits in the vehicle the camera follows (before, it was worked
    // out for the car itself, which sits in nothing, so its `vehicle.*` bindings read null).
    // `hud.state` below stays the oracle for the numbers.
    assert!(
        play["hud"]["drawn"].as_u64().unwrap() >= 2,
        "the HUD's widgets: {play}"
    );
    assert_eq!(play["problems"], json!([]), "{play}");
    let state = s.ok("hud.state", json!({"profile": "ridgeback"}));
    assert_eq!(widgets(&state, "var.next"), json!(1.0), "{state}");
    assert!(
        widgets(&state, "vehicle.speed_kmh").as_f64().unwrap() > 40.0,
        "{state}"
    );
    assert!(
        widgets(&state, "var.clock_text")
            .as_str()
            .is_some_and(|t| t.starts_with("0:0")),
        "{state}"
    );
    assert_eq!(
        s.ok("ui.state", json!({}))["open"],
        json!(false),
        "no screen"
    );
    // 3000 ticks (fifty seconds in): out of the hollow and its mud, gate 3 the next one (37 s
    // until the lap was recorded again, on 2026-12-10).
    play_to(&mut s, 3000);
    let late = s.ok("view.render", still("late.png", None));
    assert_eq!(late["problems"], json!([]), "{late}");
    let state = s.ok("hud.state", json!({"profile": "ridgeback"}));
    assert!(
        widgets(&state, "var.next").as_f64().unwrap() >= 3.0,
        "{state}"
    );
    assert!(
        widgets(&state, "vehicle.speed_kmh").as_f64().unwrap() > 20.0,
        "{state}"
    );

    // The rest of the playthrough wins: the won screen shows itself, with the time.
    play_to(&mut s, u64::MAX);
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("won"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    let shown = words(&state).join(" | ");
    assert!(shown.contains("1:57.5"), "{shown}");
    let won = s.ok("view.render", still("won.png", Some("won")));
    assert_eq!(won["ui"]["menu"], json!("won"), "{won}");
    assert_eq!(won["problems"], json!([]), "{won}");

    // Play again and roll: the car on its roof, and the game-over screen for a rolled car
    // comes up ten seconds later.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    let rolled: Value = serde_json::from_str(
        &std::fs::read_to_string(example("ridgeback-run").join("lose-rolled.json")).unwrap(),
    )
    .unwrap();
    for step in rolled.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("lost-rolled"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    let shown = words(&state).join(" | ");
    assert!(shown.contains("ten seconds"), "{shown}");
    let over = s.ok("view.render", still("lost-rolled.png", Some("lost-rolled")));
    assert_eq!(over["ui"]["menu"], json!("lost-rolled"), "{over}");
    assert_eq!(over["problems"], json!([]), "{over}");

    // And the clock: a car that does not move, and the other game-over screen comes up when
    // the four minutes are over.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    let idle: Value = serde_json::from_str(
        &std::fs::read_to_string(example("ridgeback-run").join("lose-clock.json")).unwrap(),
    )
    .unwrap();
    for step in idle.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("lost-time"), "{state}");
    let shown = words(&state).join(" | ");
    assert!(shown.contains("4 minutes"), "{shown}");
    let timed = s.ok("view.render", still("lost-time.png", Some("lost-time")));
    assert_eq!(timed["ui"]["menu"], json!("lost-time"), "{timed}");
    assert_eq!(timed["problems"], json!([]), "{timed}");

    // The pause menu over a race in play: its bindings and its foot.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    play_to(&mut s, 240);
    s.ok("ui.open", json!({"menu": "pause"}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("pause"), "{state}");
    let pause = s.ok("view.render", still("pause.png", Some("pause")));
    assert_eq!(pause["ui"]["menu"], json!("pause"), "{pause}");
    assert_eq!(pause["problems"], json!([]), "{pause}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (start, play, late, won, over, timed, pause) = (
        pic("start.png"),
        pic("play.png"),
        pic("late.png"),
        pic("won.png"),
        pic("lost-rolled.png"),
        pic("lost-time.png"),
        pic("pause.png"),
    );
    println!(
        "stills: coloured share start {:.3}, play {:.3}, late {:.3}, won {:.3}, lost {:.3}, timed {:.3}, pause {:.3}; the won screen differs from the game in {} pixels, the game-over screens in {} and {}, the pause menu in {}, the race went on in {}",
        coloured_share(&start),
        coloured_share(&play),
        coloured_share(&late),
        coloured_share(&won),
        coloured_share(&over),
        coloured_share(&timed),
        coloured_share(&pause),
        differing(&play, &won),
        differing(&play, &over),
        differing(&play, &timed),
        differing(&late, &pause),
        differing(&play, &late),
    );
    // A race in play is a good share of saturated pixels (the grass, the red car); the start
    // screen and the game-over screens, dimmed, far less.
    assert!(
        coloured_share(&play) > 0.08,
        "no coloured course in play: {:?}",
        play.0
    );
    assert!(
        coloured_share(&start) < 0.05,
        "the start screen dims the world"
    );
    assert!(
        coloured_share(&timed) < 0.05,
        "the game-over screen dims the world"
    );
    assert!(differing(&play, &won) > 100_000, "no won screen");
    assert!(differing(&play, &over) > 100_000, "no game-over screen");
    assert!(
        differing(&play, &timed) > 100_000,
        "no game-over screen for the clock"
    );
    assert!(
        differing(&over, &timed) > 100_000,
        "the two game-over screens say the same"
    );
    assert!(differing(&late, &pause) > 100_000, "no pause menu");
    assert!(differing(&play, &late) > 100_000, "the car did not go on");
}
