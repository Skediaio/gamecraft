//! Stackfall's stills over the control protocol of a `serve` session of its project: the start
//! screen, a game in play after the first lines, the won screen and the game-over screen, with
//! the game's own HUD profile and menus. They need a GPU. Without an adapter these tests print
//! one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter into a
//! failure.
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

/// Pixels of a rectangle in a saturated colour: a block of a piece (seven colours, each far
/// from grey), lit or in shadow.
fn coloured(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let [r, g, b] = [a.2[i], a.2[i + 1], a.2[i + 2]].map(i32::from);
            let (high, low) = (r.max(g).max(b), r.min(g).min(b));
            if high > 110 && high - low > 60 {
                n += 1;
            }
        }
    }
    n
}

/// Pixels of a rectangle that differ between two pictures.
fn differing(a: &Picture, b: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if a.2[i..i + 4] != b.2[i..i + 4] {
                n += 1;
            }
        }
    }
    n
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
fn the_stills_show_the_start_screen_the_game_the_win_and_the_game_over() {
    let dir = Temp::new("stackfall-stills");
    let project = std::fs::canonicalize(example("stackfall").join("project")).unwrap();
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
            None => p["hud"] = json!("stackfall"),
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

    // Play: the first 100 ticks of the playthrough, a piece in play and the first line cleared.
    s.ok("sim.start", json!({}));
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("stackfall").join("playthrough.json")).unwrap(),
    )
    .unwrap();
    let mut ticks = 0_u64;
    let mut rest: Vec<Value> = Vec::new();
    for step in script.as_array().unwrap() {
        let (command, params) = (step[0].as_str().unwrap(), step[1].clone());
        if ticks >= 100 {
            rest.push(step.clone());
            continue;
        }
        if command == "sim.step" {
            let n = params["ticks"].as_u64().unwrap();
            if ticks + n > 100 {
                let now = 100 - ticks;
                s.ok(command, json!({"ticks": now}));
                rest.push(json!(["sim.step", {"ticks": n - now}]));
                ticks = 100;
                continue;
            }
            ticks += n;
        }
        s.ok(command, params);
    }
    let play = s.ok("view.render", still("play.png", None));
    // The profile and how many widgets it drew; `for`, the entity the HUD was worked out for,
    // is an id of the example's world and not pinned here.
    assert_eq!(play["hud"]["profile"], json!("stackfall"), "{play}");
    assert_eq!(play["hud"]["drawn"], json!(9), "{play}");
    assert_eq!(play["problems"], json!([]), "{play}");
    let state = s.ok("hud.state", json!({"profile": "stackfall"}));
    assert_eq!(widgets(&state, "var.lines"), json!(1.0), "{state}");
    assert_eq!(widgets(&state, "var.phase"), json!(1.0), "{state}");
    assert_eq!(
        s.ok("ui.state", json!({}))["open"],
        json!(false),
        "no screen"
    );

    // The rest of the playthrough wins: the won screen shows itself, with the score.
    for step in &rest {
        let step = step.as_array().unwrap();
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("won"), "{state}");
    assert_eq!(
        state["pause"],
        json!(false),
        "the last shift goes on: {state}"
    );
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("You win with") && shown.contains("points"),
        "{shown}"
    );
    let won = s.ok("view.render", still("won.png", Some("won")));
    assert_eq!(won["ui"]["menu"], json!("won"), "{won}");
    assert_eq!(
        s.ok("hud.state", json!({"profile": "stackfall"}))["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bind"] == "var.lines")
            .unwrap()["value"],
        json!(5.0)
    );

    // Play again, and touch nothing: the stack reaches the top and the game-over screen comes
    // up with the score and Play again.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.step", json!({"ticks": 7200}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("gameover"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    assert_eq!(
        state["title"],
        json!("The stack reached the top"),
        "{state}"
    );
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("Score ") && shown.contains("level "),
        "{shown}"
    );
    let over = s.ok("view.render", still("gameover.png", Some("gameover")));
    assert_eq!(over["ui"]["menu"], json!("gameover"), "{over}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (start, play, won, over) = (
        pic("start.png"),
        pic("play.png"),
        pic("won.png"),
        pic("gameover.png"),
    );
    // The well is the strip in the middle of the picture: ten columns of 0.92 m from x = -5 to
    // 5, twenty rows from the floor at y = 0 to y = 20, seen square on with an orthographic
    // span of 23 m centred on (0, 10.5): 720 / 23 = 31.3 pixels a metre.
    let well = (480_u32, 60_u32, 800_u32, 690_u32);
    let bottom = (480_u32, 596_u32, 800_u32, 688_u32);
    let (start_blocks, play_blocks) = (coloured(&start, bottom), coloured(&play, bottom));
    println!(
        "stills: coloured pixels at the bottom of the well: start {start_blocks}, in play {play_blocks}; the won screen differs from the game in {differing_won} pixels of the well, the game-over screen in {differing_over}",
        differing_won = differing(&play, &won, well),
        differing_over = differing(&play, &over, well),
    );
    assert_eq!(start_blocks, 0, "blocks before the first piece");
    assert!(play_blocks > 1500, "no stack at the bottom: {play_blocks}");
    assert!(differing(&play, &won, well) > 10_000, "no won screen");
    assert!(
        differing(&play, &over, well) > 10_000,
        "no game-over screen"
    );
}
