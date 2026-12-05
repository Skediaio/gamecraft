//! Courier's pictures over the control protocol, from its project (so the pack's HUD and
//! menus are drawn): the start menu over the town, the courier hidden in an alley while the
//! watch passes with the HUD on the parcel's timer, and the won shift with its score. They
//! need a GPU. Without an adapter these tests print one line and pass, unless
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

/// The example's folder, as an absolute path without `..`.
fn courier(name: &str) -> String {
    std::fs::canonicalize(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/courier")
            .join(name),
    )
    .unwrap()
    .to_string_lossy()
    .into_owned()
}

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

/// Decodes a PNG into (width, height, RGBA).
fn decode_rgba(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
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

/// Pixels of a rectangle where two pictures differ.
fn differing(
    a: &(u32, u32, Vec<u8>),
    b: &(u32, u32, Vec<u8>),
    (x0, y0, x1, y1): (usize, usize, usize, usize),
) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * a.0 as usize + x) * 4;
            if a.2[i..i + 4] != b.2[i..i + 4] {
                n += 1;
            }
        }
    }
    n
}

/// Pixels of a rectangle that are brighter than `floor` in every channel (paper of a panel,
/// text): the count.
fn bright(
    picture: &(u32, u32, Vec<u8>),
    (x0, y0, x1, y1): (usize, usize, usize, usize),
    floor: u8,
) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * picture.0 as usize + x) * 4;
            if picture.2[i] > floor && picture.2[i + 1] > floor && picture.2[i + 2] > floor {
                n += 1;
            }
        }
    }
    n
}

type Picture = (u32, u32, Vec<u8>);

/// A server on Courier's project; `Ok` once a picture could be drawn (a GPU), else the
/// tests return.
fn server(dir: &Temp) -> Option<Server> {
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--file",
            &courier("project"),
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    let reply = s.reply(
        "view.render",
        json!({"path": "probe.png", "width": 320, "height": 180}),
    );
    if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
        s.finish();
        return None;
    }
    assert_eq!(reply["ok"], true, "{reply}");
    Some(s)
}

fn render(s: &mut Server, dir: &Temp, file: &str, mut params: Value) -> Picture {
    params["path"] = json!(file);
    params["width"] = json!(960);
    params["height"] = json!(540);
    let reply = s.reply("view.render", params);
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(
        reply["result"]["problems"].as_array().unwrap().is_empty(),
        "{reply}"
    );
    decode_rgba(&std::fs::read(dir.path(file)).unwrap())
}

/// Plays the committed playthrough up to `seconds`.
fn play_until(s: &mut Server, seconds: f64) {
    let script: Vec<(String, Value)> =
        serde_json::from_str(&std::fs::read_to_string(courier("playthrough.json")).unwrap())
            .unwrap();
    s.ok("sim.start", json!({}));
    let mut t = 0.0;
    for (command, params) in script {
        if command == "sim.step" {
            let ticks = params["ticks"].as_u64().unwrap();
            if t + ticks as f64 / 60.0 > seconds {
                break;
            }
            t += ticks as f64 / 60.0;
        }
        s.ok(&command, params);
    }
}

#[test]
fn the_start_menu_is_drawn_over_the_town() {
    let dir = Temp::new("courier-start");
    let Some(mut s) = server(&dir) else {
        return;
    };
    let plain = render(&mut s, &dir, "plain.png", json!({}));
    // The menu the window opens on, over the starting view.
    s.ok("ui.open", json!({"menu": "start"}));
    let menu = render(&mut s, &dir, "start.png", json!({"ui": "start"}));
    let (w, h) = (plain.0 as usize, plain.1 as usize);
    // The panel covers most of the picture and the world around it is dimmed: nearly every
    // pixel differs from the plain picture; the title and the lines are light words on it.
    let changed = differing(&menu, &plain, (0, 0, w, h));
    assert!(changed > w * h / 2, "{changed} of {} pixels differ", w * h);
    let words = bright(&menu, (w / 12, h / 16, w / 2, h / 6), 200);
    assert!(
        words > 100,
        "{words} light pixels of the title and the lines"
    );
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("start"), "{state}");
    assert_eq!(state["open"], json!(true), "{state}");
    assert!(s.finish());
}

#[test]
fn the_hud_shows_the_parcel_timer_while_the_courier_hides_from_the_watch() {
    let dir = Temp::new("courier-hiding");
    let Some(mut s) = server(&dir) else {
        return;
    };
    // 31 s into the playthrough: the courier crouches in the south-west alley with the first
    // parcel, and the watch walks the west street.
    play_until(&mut s, 31.0);
    let state = s.ok("sim.state", json!({}));
    let tick = state["tick"].as_u64().unwrap();
    assert!(
        (1_600..=1_900).contains(&tick),
        "the playthrough is played to about 31 s: {state}"
    );
    let bare = render(&mut s, &dir, "bare.png", json!({}));
    let with = render(&mut s, &dir, "hiding.png", json!({"hud": "courier"}));
    let (w, h) = (bare.0 as usize, bare.1 as usize);
    // The score at the top left and the parcel's timer at the top: text the bare picture
    // has not.
    let score = differing(&with, &bare, (0, 0, w * 3 / 10, h / 8));
    let timer = differing(&with, &bare, (w * 3 / 10, 0, w * 7 / 10, h / 4));
    assert!(score > 50, "{score} pixels of the score and the lives");
    assert!(timer > 50, "{timer} pixels of the timers");
    let hud = s.ok("hud.state", json!({}));
    let widgets = hud.to_string();
    assert!(widgets.contains("var.parcel_left_s"), "{hud}");
    assert!(
        s.ok("scenario.inspect", json!({}))["vars"]["stage"] == json!(2.0),
        "the courier carries the first parcel"
    );
    assert!(s.finish());
}

/// The words of a menu's state: every text element's text.
fn words(state: &Value) -> Vec<String> {
    state["columns"]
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
fn the_won_shift_is_a_menu_with_the_score() {
    let dir = Temp::new("courier-won");
    let Some(mut s) = server(&dir) else {
        return;
    };
    // The playthrough delivers the six parcels: the won menu comes up by itself, holds the
    // game and names the score with the time left.
    play_until(&mut s, 290.0);
    let state = s.ok("sim.state", json!({}));
    assert!(
        state["tick"].as_u64().unwrap() >= 16_600,
        "the playthrough is played to its end: {state}"
    );
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("won"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    assert_eq!(state["title"], json!("Every parcel delivered"), "{state}");
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("Score ") && shown.contains("the six parcels") && shown.contains("s left"),
        "{shown}"
    );
    assert!(
        state.to_string().contains("Play again"),
        "Play again is a button: {state}"
    );
    let won = render(&mut s, &dir, "won.png", json!({"ui": "won"}));
    let bare = render(&mut s, &dir, "won-bare.png", json!({}));
    let (w, h) = (won.0 as usize, won.1 as usize);
    // The panel with the title and the lines: light words where the bare town has none.
    let words = bright(&won, (w / 12, h / 16, w * 11 / 12, h / 2), 200);
    assert!(words > 100, "{words} light pixels of the won screen");
    let changed = differing(&won, &bare, (0, 0, w, h));
    assert!(changed > w * h / 2, "{changed} of {} pixels differ", w * h);
    assert!(varied(&won), "a town, not a blank picture");
    assert!(s.finish());
}

#[test]
fn the_lost_shifts_are_menus_too_with_the_score_and_play_again() {
    let dir = Temp::new("courier-lost");
    let Some(mut s) = server(&dir) else {
        return;
    };
    // A shift that ends another way: the variables the rules set at its end are set by hand
    // (the playthrough only wins), and the menu for it comes up by itself.
    play_until(&mut s, 290.0);
    s.ok("var.set", json!({"name": "result", "value": 2}));
    let mut last = None;
    for (id, title, vars) in [
        ("caught", "Caught three times", vec![]),
        ("lost", "The last parcel is lost", vec![("result", 3)]),
        ("time-up", "The shift is over", vec![("run_left_s", 0)]),
    ] {
        for (name, value) in vars {
            s.ok("var.set", json!({"name": name, "value": value}));
        }
        let state = s.ok("ui.state", json!({}));
        assert_eq!(state["menu"], json!(id), "{id}: {state}");
        assert_eq!(state["pause"], json!(true), "{id}: {state}");
        assert_eq!(state["title"], json!(title), "{id}: {state}");
        let shown = words(&state).join(" | ");
        assert!(
            shown.contains("Score ") && shown.contains("of 6 parcels delivered"),
            "{id}: {shown}"
        );
        assert!(
            state.to_string().contains("Play again"),
            "{id}: Play again is a button: {state}"
        );
        let still = render(&mut s, &dir, &format!("{id}.png"), json!({"ui": id}));
        let (w, h) = (still.0 as usize, still.1 as usize);
        let words = bright(&still, (w / 12, h / 16, w * 11 / 12, h / 2), 200);
        assert!(words > 100, "{id}: {words} light pixels of the screen");
        if let Some(previous) = &last {
            // One screen is not the next: the title and the lines differ.
            let changed = differing(&still, previous, (w / 12, h / 16, w * 11 / 12, h / 2));
            assert!(
                changed > 200,
                "{id}: {changed} pixels differ from the screen before"
            );
        }
        last = Some(still);
    }
    assert!(s.finish());
}

fn varied(picture: &Picture) -> bool {
    let step = 4;
    let first = &picture.2[..step];
    picture.2.chunks_exact(step).any(|p| p != first)
}
