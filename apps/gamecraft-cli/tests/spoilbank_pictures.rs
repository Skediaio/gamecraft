//! Spoilbank's stills, each with the game's own HUD profile or a menu over it, over the
//! checkout's project: the start screen as the game opens (in English and in Flemish Dutch),
//! the loader on the haul road with the HUD's job, speed and gear, the paid card that opens
//! by itself when the first job is done (gold, the colour of the hauling), the job board with
//! the first job done, and the done card. They need a GPU. Without an adapter these tests
//! print one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing adapter
//! into a failure.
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

/// The card of a paid or done screen in a 1280 by 720 still: 0.8 times the picture's height
/// wide, centred, from a fifth of the height down to the foot of the card's buttons.
const CARD: (u32, u32, u32, u32) = (352, 200, 928, 520);
/// The band a screen's title and texts are drawn in: the upper half of the card.
const TEXTS: (u32, u32, u32, u32) = (372, 210, 908, 360);

/// Pixels of a rectangle in a colour as the menu's `tint` names it, each channel within a
/// small distance.
fn tinted(a: &Picture, rgb: [u8; 3], (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if (0..3).all(|c| (i32::from(a.2[i + c]) - i32::from(rgb[c])).abs() < 16) {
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
            if a.2[i..i + 3] != b.2[i..i + 3] {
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

/// Whether a profile draws a widget: one bound straight to a binding (`vehicle.gear`), or
/// a formatted text by its key (`sb.hud_job1`).
fn drawn(state: &Value, bind: &str) -> bool {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind || w["text_key"] == bind)
        .map(|w| w["drawn"] == true)
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))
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

/// Starts the server over the example's project, where a still writes its file.
fn open(tag: &str) -> (Temp, Server) {
    let dir = Temp::new(tag);
    let project = std::fs::canonicalize(example("spoilbank")).unwrap();
    let s = Server::start(
        "serve",
        &[
            "--file",
            project.to_str().unwrap(),
            "--automation-write-root",
            dir.0.to_str().unwrap(),
        ],
        &dir.0,
    );
    (dir, s)
}

/// A picture draws the HUD or a menu over the world, one of them; from the yard's side over
/// the pit when no camera is given.
fn still(file: &str, ui: Option<&str>) -> Value {
    let mut p = json!({"width": 1280, "height": 720, "path": file});
    match ui {
        Some(ui) => p["ui"] = json!(ui),
        None => p["hud"] = json!("spoilbank"),
    }
    p
}

/// The playthrough's steps, sent in order up to a number of ticks, halfway through a step if
/// need be; a later call goes on from there.
struct Play {
    steps: Vec<Value>,
    at: usize,
    ticks: u64,
    pending: u64,
}

impl Play {
    fn new(file: &str) -> Self {
        let script: Value = serde_json::from_str(
            &std::fs::read_to_string(example("spoilbank").join(file)).unwrap(),
        )
        .unwrap();
        Play {
            steps: script.as_array().unwrap().clone(),
            at: 0,
            ticks: 0,
            pending: 0,
        }
    }

    /// The ticks the steps add up to, from the start.
    fn total(&self) -> u64 {
        self.steps
            .iter()
            .filter(|s| s[0] == "sim.step")
            .map(|s| s[1]["ticks"].as_u64().unwrap())
            .sum()
    }

    fn to(&mut self, s: &mut Server, up_to: u64) {
        while self.ticks < up_to && self.at < self.steps.len() {
            let step = &self.steps[self.at];
            let (command, params) = (step[0].as_str().unwrap(), step[1].clone());
            if command != "sim.step" {
                s.ok(command, params);
                self.at += 1;
                continue;
            }
            let n = if self.pending > 0 {
                self.pending
            } else {
                params["ticks"].as_u64().unwrap()
            };
            let now = n.min(up_to - self.ticks);
            s.ok(command, json!({"ticks": now}));
            self.ticks += now;
            if now < n {
                self.pending = n - now;
            } else {
                self.pending = 0;
                self.at += 1;
            }
        }
    }
}

#[test]
fn the_stills_show_the_start_screen_the_haul_the_paid_card_the_board_and_the_done_card() {
    let (_dir, mut s) = open("spoilbank-stills");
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
    assert!(shown.contains("Take jobs from the board"), "{shown}");
    // Who plays for the first time can start from this screen alone.
    for key in [
        "W A S D: drive and steer",
        "Space: brake",
        "H: handbrake",
        "F: bucket",
        "E: get in or out",
    ] {
        assert!(shown.contains(key), "{key}: {shown}");
    }
    let english = decode_rgba(&std::fs::read(_dir.path("start.png")).unwrap());

    // In Flemish Dutch the same screen says it in Flemish Dutch.
    s.ok("ui.setting", json!({"lang": "nl-BE"}));
    let state = s.ok("ui.state", json!({}));
    let shown = words(&state).join(" | ");
    assert!(shown.contains("Neem klussen van het bord"), "{shown}");
    for key in [
        "W A S D: rijden en sturen",
        "Spatie: rem",
        "H: handrem",
        "F: bak",
        "E: in of uit",
    ] {
        assert!(shown.contains(key), "{key}: {shown}");
    }
    let flemish = s.reply("view.render", still("start-nl-BE.png", Some("start")));
    assert_eq!(flemish["result"]["problems"], json!([]), "{flemish}");
    let flemish = decode_rgba(&std::fs::read(_dir.path("start-nl-BE.png")).unwrap());
    // The screen's texts are other words: thousands of pixels of its upper half differ.
    assert!(
        differing(&english, &flemish, TEXTS) > 3_000,
        "the Flemish start screen draws the same as the English one"
    );
    // Every line of it is on the screen at 150 % too, in both languages.
    for lang in ["nl-BE", "en"] {
        s.ok("ui.setting", json!({"lang": lang, "ui_scale": 1.5}));
        let large = s.reply("view.render", still("start-150.png", Some("start")));
        assert_eq!(large["result"]["problems"], json!([]), "{lang}: {large}");
    }
    s.ok("ui.setting", json!({"lang": "en", "ui_scale": 1.0}));

    // Work: the first leg of the playthrough, the loader leaving the yard on its order.
    s.ok("sim.start", json!({}));
    let mut play = Play::new("playthrough.json");
    play.to(&mut s, 900);
    let haul = s.ok("view.render", still("haul.png", None));
    assert_eq!(haul["hud"]["profile"], json!("spoilbank"), "{haul}");
    assert_eq!(haul["problems"], json!([]), "{haul}");
    // The HUD is the one of whoever sits in the vehicle the camera follows (the player, in
    // the loader): the job, the dashboard, the load.
    assert!(
        haul["hud"]["drawn"].as_u64().unwrap() >= 6,
        "the HUD's widgets: {haul}"
    );
    let state = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert!(drawn(&state, "sb.hud_job1"), "{state}");
    assert!(drawn(&state, "sb.hud_load"), "{state}");
    assert!(!drawn(&state, "sb.hud_nojob"), "{state}");
    assert!(drawn(&state, "vehicle.gear"), "{state}");
    assert!(!drawn(&state, "sb.hint5"), "in the loader: {state}");
    let picture = decode_rgba(&std::fs::read(_dir.path("haul.png")).unwrap());
    // The site without a menu over it: most of the picture is the world's own colours.
    assert!(
        differing(&picture, &english, (0, 0, 1280, 720)) > 600_000,
        "the haul still shows the start screen"
    );

    // The second load dumped at the crusher, and the six ticks the judge needs: paid. Of the
    // playthrough's last 86 ticks, 78 are the shop's and the board's visit; the 8 before
    // them settle the loader, press and release the bucket key.
    let end = play.total();
    play.to(&mut s, end - 78);
    s.ok("sim.step", json!({"ticks": 6}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(
        state["menu"],
        json!("paid"),
        "the paid card opened: {state}"
    );
    let back_to_work = state["foot"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "work")
        .unwrap_or_else(|| panic!("no back-to-work button: {state}"))["act"]
        .clone();
    let shown = words(&state).join(" | ");
    assert!(shown.contains("Paid: €1200"), "{shown}");
    assert!(shown.contains("1 of 3"), "{shown}");
    let paid = s.ok("view.render", still("paid.png", Some("paid")));
    assert_eq!(paid["ui"]["menu"], json!("paid"), "{paid}");
    assert_eq!(paid["problems"], json!([]), "{paid}");
    let picture = decode_rgba(&std::fs::read(_dir.path("paid.png")).unwrap());
    // The card is gold, the tint of the job last paid (hauling).
    assert!(
        tinted(&picture, [242, 191, 64], CARD) > 20_000,
        "the paid card is not gold"
    );

    // Back to work by the card's own button: no menu, the judge works again (phase 1).
    s.ok("ui.act", back_to_work);
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["open"], json!(false), "{state}");
    // The job board by its key's variable: the first job done, the two others to take.
    s.ok("var.set", json!({"name": "open_jobs", "value": 1}));
    s.ok("sim.step", json!({"ticks": 6}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("jobs"), "{state}");
    let shown = words(&state).join(" | ");
    assert!(shown.contains("Done."), "{shown}");
    assert!(shown.contains("Fill the hollow"), "{shown}");
    let board = s.ok("view.render", still("jobs.png", Some("jobs")));
    assert_eq!(board["ui"]["menu"], json!("jobs"), "{board}");
    assert_eq!(board["problems"], json!([]), "{board}");

    // The site done: the board closed, the levelling job marked done with the count, job 3
    // on hand and the hollow filled by hand; the judge pays the third job, and with three
    // jobs done the done card opens.
    s.ok("var.set", json!({"name": "screen", "value": 0}));
    s.ok("var.set", json!({"name": "pick", "value": 3}));
    s.ok("var.set", json!({"name": "job2_done", "value": 1}));
    s.ok("var.set", json!({"name": "jobs_done", "value": 2}));
    s.ok("var.set", json!({"name": "filled_m3", "value": 20}));
    s.ok("sim.step", json!({"ticks": 6}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("done"), "{state}");
    let shown = words(&state).join(" | ");
    assert!(shown.contains("All three jobs are done"), "{shown}");
    let done = s.ok("view.render", still("done.png", Some("done")));
    assert_eq!(done["ui"]["menu"], json!("done"), "{done}");
    assert_eq!(done["problems"], json!([]), "{done}");
    let picture = decode_rgba(&std::fs::read(_dir.path("done.png")).unwrap());
    assert!(
        tinted(&picture, [217, 128, 77], CARD) > 20_000,
        "the done card is not in the colour of the job last paid (fill)"
    );
    assert!(s.finish(), "serve did not end well");
}
