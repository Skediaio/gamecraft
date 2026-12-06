//! Skyllop's stills over the control protocol of a `serve` session of its project: the start
//! screen, games in play at three points of the playthrough, the won screen and the two
//! game-over screens, with the game's own HUD profile and menus. They need a GPU. Without an
//! adapter these tests print one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`, which turns
//! a missing adapter into a failure.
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

/// The share of a picture's pixels that are far from grey: a world of coloured slabs has
/// many, a menu over a dimmed world has fewer, an empty sky none.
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
fn the_stills_show_the_start_screen_the_game_the_win_and_the_game_over() {
    let dir = Temp::new("skyllop-stills");
    let project = std::fs::canonicalize(example("skyllop").join("project")).unwrap();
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
            None => p["hud"] = json!("skyllop"),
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
        shown.contains("beacon") && shown.contains("Space: jump"),
        "{shown}"
    );

    // Play: the playthrough up to three points, with the HUD's numbers read as the rules
    // count them. `play_to` sends the script's lines in order and stops at a number of ticks,
    // halfway through a step if need be, and goes on from there when called again.
    s.ok("sim.start", json!({}));
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("skyllop").join("playthrough.json")).unwrap(),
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
    // 560 ticks: waiting for the first bar, four tokens in hand.
    play_to(&mut s, 560);
    let play = s.ok("view.render", still("play.png", None));
    assert_eq!(play["hud"]["profile"], json!("skyllop"), "{play}");
    assert!(
        play["hud"]["drawn"].as_u64().unwrap() >= 5,
        "the HUD's widgets: {play}"
    );
    assert_eq!(play["problems"], json!([]), "{play}");
    let state = s.ok("hud.state", json!({"profile": "skyllop"}));
    assert_eq!(widgets(&state, "var.tokens"), json!(4.0), "{state}");
    assert_eq!(widgets(&state, "var.lives"), json!(3.0), "{state}");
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
    // 1380 ticks: on the ferry over the long gap, the beacon lit.
    play_to(&mut s, 1380);
    let ferry = s.ok("view.render", still("ferry.png", None));
    assert_eq!(ferry["problems"], json!([]), "{ferry}");
    let state = s.ok("hud.state", json!({"profile": "skyllop"}));
    assert_eq!(widgets(&state, "var.tokens"), json!(8.0), "{state}");
    assert_eq!(widgets(&state, "var.lives"), json!(3.0), "{state}");
    // 1650 ticks: at the west end of the second bar's slab, waiting for it.
    play_to(&mut s, 1650);
    let late = s.ok("view.render", still("late.png", None));
    assert_eq!(late["problems"], json!([]), "{late}");

    // The rest of the playthrough wins: the won screen shows itself, with the score.
    play_to(&mut s, u64::MAX);
    s.ok("sim.step", json!({"ticks": 120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("won"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("Score 2360") && shown.contains("12 tokens"),
        "{shown}"
    );
    let won = s.ok("view.render", still("won.png", Some("won")));
    assert_eq!(won["ui"]["menu"], json!("won"), "{won}");
    assert_eq!(
        s.ok("hud.state", json!({"profile": "skyllop"}))["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bind"] == "var.tokens")
            .unwrap()["value"],
        json!(12.0)
    );

    // Play again and run east without jumping: three falls, and the game-over screen for the
    // lives comes up with the score and Play again.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok(
        "sim.input",
        json!({"entity": "Player", "yaw_deg": -90.0, "forward": 1.0}),
    );
    s.ok("sim.step", json!({"ticks": 360}));
    s.ok("sim.input", json!({"entity": "Player", "forward": 0.0}));
    s.ok("sim.step", json!({"ticks": 90}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("gameover"), "{state}");
    assert_eq!(state["pause"], json!(true), "{state}");
    let shown = words(&state).join(" | ");
    assert!(
        shown.contains("Three lives lost") && shown.contains("Score 1642"),
        "{shown}"
    );
    assert_eq!(
        s.ok("hud.state", json!({"profile": "skyllop"}))["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["bind"] == "var.lives")
            .unwrap()["value"],
        json!(0.0)
    );
    let over = s.ok("view.render", still("gameover.png", Some("gameover")));
    assert_eq!(over["ui"]["menu"], json!("gameover"), "{over}");

    // And the clock: standing still, the other game-over screen comes up.
    s.ok("sim.stop", json!({}));
    s.ok("sim.start", json!({}));
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.step", json!({"ticks": 9120}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("gameover-time"), "{state}");
    let shown = words(&state).join(" | ");
    assert!(shown.contains("clock ran out"), "{shown}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (start, play, ferry, late, won, over) = (
        pic("start.png"),
        pic("play.png"),
        pic("ferry.png"),
        pic("late.png"),
        pic("won.png"),
        pic("gameover.png"),
    );
    println!(
        "stills: coloured share start {:.3}, play {:.3}, ferry {:.3}, late {:.3}, won {:.3}, game over {:.3}; the won screen differs from the game in {} pixels, the game-over screen in {}; the course moved on between the three games in {} and {} pixels",
        coloured_share(&start),
        coloured_share(&play),
        coloured_share(&ferry),
        coloured_share(&late),
        coloured_share(&won),
        coloured_share(&over),
        differing(&play, &won),
        differing(&play, &over),
        differing(&play, &ferry),
        differing(&ferry, &late),
    );
    // A game in play is a good tenth of saturated pixels (the slabs' bands, the bar, the
    // hopper, the token); the start screen and the won screen, dimmed, far less.
    assert!(
        coloured_share(&play) > 0.08,
        "no coloured slabs in play: {:?}",
        play.0
    );
    assert!(
        coloured_share(&start) < 0.05,
        "the start screen dims the world"
    );
    assert!(differing(&play, &won) > 100_000, "no won screen");
    assert!(differing(&play, &over) > 100_000, "no game-over screen");
    assert!(
        differing(&play, &ferry) > 100_000,
        "the ferry is not elsewhere"
    );
    assert!(
        differing(&ferry, &late) > 100_000,
        "the course did not go on"
    );
}

/// Copies the folder `from` to `to`.
fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_folder(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Skyllop's screens are written in the fonts its pack names (`design/ui.md`, *Fonts*): its
/// start screen and its HUD differ from the same pictures without the fonts, a character its
/// font lacks is told of in the picture's problems, and nothing is wrong otherwise.
#[test]
fn the_screens_are_written_in_the_pack_s_fonts() {
    let dir = Temp::new("skyllop-fonts");
    let project = std::fs::canonicalize(example("skyllop").join("project")).unwrap();
    let serve = |dir: &Temp, project: &std::path::Path| {
        Server::start(
            "serve",
            &[
                "--file",
                project.to_str().unwrap(),
                "--automation-write-root",
                dir.0.to_str().unwrap(),
            ],
            &dir.0,
        )
    };
    let start = |file: &str| json!({"width": 1280, "height": 720, "path": file, "ui": "start"});
    let play = |file: &str| json!({"width": 1280, "height": 720, "path": file, "hud": "skyllop"});
    // The game as it is: Aileron for the body and Aileron Bold for the titles.
    let mut s = serve(&dir, &project);
    let with = s.reply("view.render", start("with.png"));
    if with["ok"] != true && !has_gpu(with["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(with["ok"], true, "{with}");
    assert_eq!(with["result"]["problems"], json!([]), "{with}");
    let fonts = s.ok("asset.list", json!({}));
    assert!(
        fonts["assets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["kind"] == "font")
            .count()
            == 2,
        "{fonts}"
    );
    // In play (the playthrough's first move: `phase` 1, which the HUD's widgets wait for),
    // 560 ticks in: waiting for the first bar, four tokens in hand, the HUD's texts shown.
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 560}));
    let with_play = s.ok("view.render", play("with-play.png"));
    assert_eq!(with_play["problems"], json!([]), "{with_play}");
    let with_hud = with_play["hud"].clone();
    assert!(with_hud["drawn"].as_u64().unwrap() >= 5, "{with_hud}");
    assert!(s.finish());

    // The same game without its fonts: the engine's.
    std::fs::create_dir_all(dir.path("plain")).unwrap();
    copy_folder(&project, &dir.path("plain/skyllop"));
    let manifest = dir.path("plain/skyllop/pack.json");
    let mut m: Value = serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    m.as_object_mut().unwrap().remove("fonts");
    std::fs::write(&manifest, m.to_string()).unwrap();
    let mut s = serve(&dir, &dir.path("plain/skyllop"));
    let without = s.ok("view.render", start("without.png"));
    assert_eq!(without["problems"], json!([]), "{without}");
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 560}));
    let without_play = s.ok("view.render", play("without-play.png"));
    assert_eq!(without_play["problems"], json!([]), "{without_play}");
    let without_hud = without_play["hud"].clone();
    assert!(without_hud["drawn"].as_u64().unwrap() >= 5, "{without_hud}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (with, without, with_play, without_play) = (
        pic("with.png"),
        pic("without.png"),
        pic("with-play.png"),
        pic("without-play.png"),
    );
    let (start_differs, play_differs) = (
        differing(&with, &without),
        differing(&with_play, &without_play),
    );
    println!(
        "fonts: the start screen differs from the one in the engine's font in {start_differs} \
         pixels, the HUD in {play_differs}"
    );
    // The words of the start screen in another font: thousands of pixels. The HUD's few
    // numbers too: hundreds.
    assert!(
        start_differs > 5000,
        "the start screen is in the engine's font"
    );
    assert!(play_differs > 200, "the HUD is in the engine's font");

    // A title with characters Aileron lacks: the engine's font draws the one it has, the
    // other is a box, and the picture says so, naming the font and the characters.
    copy_folder(&project, &dir.path("gap/skyllop"));
    for lang in ["en.json", "nl-BE.json"] {
        let path = dir.path("gap/skyllop/lang").join(lang);
        let text = std::fs::read_to_string(&path).unwrap().replace(
            "\"skyllop.title\": \"Skyllop\"",
            "\"skyllop.title\": \"Skyllop Ж中\"",
        );
        std::fs::write(&path, text).unwrap();
    }
    let mut s = serve(&dir, &dir.path("gap/skyllop"));
    let gap = s.ok("view.render", start("gap.png"));
    let problems = gap["problems"].as_array().unwrap();
    let said: Vec<&str> = problems.iter().filter_map(Value::as_str).collect();
    assert!(
        said.iter().any(|p| p.contains(
            "The font `aileron-bold` has no glyph for 'Ж' (U+0416): the engine's font is used for it"
        )),
        "{said:?}"
    );
    assert!(
        said.iter().any(|p| p.contains(
            "The font `aileron-bold` has no glyph for '中' (U+4E2D): neither has the engine's \
             font, so it is drawn as a box"
        )),
        "{said:?}"
    );
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(s.finish());
}
