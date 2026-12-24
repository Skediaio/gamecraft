//! Spoilbank's stills, each with the game's own HUD profile or a menu over it, over the
//! checkout's project: the start screen as the game opens (in English and in Flemish Dutch),
//! the excavator digging with the HUD's job, its bucket's load and its keys, the paid card
//! that opens by itself when the first job is done (gold, the colour of the hauling), the job
//! board with the first job done, and the done card. They need a GPU. Without an adapter these tests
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

/// The playthrough's steps, sent in order until the world's variables after a step pass a
/// test; a later call goes on from there.
struct Play {
    steps: Vec<Value>,
    at: usize,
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
        }
    }

    fn until(&mut self, s: &mut Server, what: &str, test: impl Fn(&Value) -> bool) {
        while self.at < self.steps.len() {
            let step = &self.steps[self.at];
            let (command, params) = (step[0].as_str().unwrap().to_owned(), step[1].clone());
            s.ok(&command, params);
            self.at += 1;
            if command == "sim.step" {
                let vars = s.ok("scenario.inspect", json!({}))["vars"].clone();
                if test(&vars) {
                    return;
                }
            }
        }
        panic!("the playthrough ended before {what}");
    }
}

#[test]
fn the_stills_show_the_start_screen_the_dig_the_paid_card_the_board_and_the_done_card() {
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
        "Left Shift: handbrake",
        "R F: boom, body or blade",
        "Y H: bucket",
        "Z X: swing",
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
        "Linker Shift: handrem",
        "R F: giek, laadbak of schild",
        "Y H: graafbak",
        "Z X: zwenken",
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

    // Work: the excavator's first bucket half full, its teeth in the stockpile.
    s.ok("sim.start", json!({}));
    let mut play = Play::new("playthrough.json");
    play.until(&mut s, "a bucket half full", |v| {
        v["kind"] == json!(1.0) && v["load_m3"].as_f64().unwrap_or(0.0) >= 0.7
    });
    let dig = s.ok("view.render", still("dig.png", None));
    assert_eq!(dig["hud"]["profile"], json!("spoilbank"), "{dig}");
    assert_eq!(dig["problems"], json!([]), "{dig}");
    // The HUD is the one of whoever sits in the vehicle the camera follows (the player, in
    // the excavator): the job, the dashboard, the bucket and the arm's keys.
    assert!(
        dig["hud"]["drawn"].as_u64().unwrap() >= 6,
        "the HUD's widgets: {dig}"
    );
    let state = s.ok("hud.state", json!({"profile": "spoilbank"}));
    assert!(drawn(&state, "sb.hud_job1"), "{state}");
    assert!(drawn(&state, "sb.hud_bucket"), "{state}");
    assert!(drawn(&state, "sb.hint1"), "{state}");
    assert!(!drawn(&state, "sb.hud_load"), "a body's load: {state}");
    assert!(!drawn(&state, "sb.hint5"), "in the excavator: {state}");
    let picture = decode_rgba(&std::fs::read(_dir.path("dig.png")).unwrap());
    // The site without a menu over it: most of the picture is the world's own colours.
    assert!(
        differing(&picture, &english, (0, 0, 1280, 720)) > 600_000,
        "the dig still shows the start screen"
    );

    // The load tipped at the crusher, and the ticks the judge and the card need: paid.
    play.until(&mut s, "the first job paid", |v| v["phase"] == json!(2.0));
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

    // The site done, set by hand (this test plays no further than the first job paid): the
    // board closed, the other two jobs marked done with the count, the fill the job last
    // paid, and the phase of a finished site: the done card opens.
    s.ok("var.set", json!({"name": "screen", "value": 0}));
    for (name, value) in [
        ("job2_done", json!(1)),
        ("job3_done", json!(1)),
        ("jobs_done", json!(3)),
        ("paid_job", json!("fill")),
        ("job", json!(0)),
        ("phase", json!(3)),
    ] {
        s.ok("var.set", json!({"name": name, "value": value}));
    }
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
