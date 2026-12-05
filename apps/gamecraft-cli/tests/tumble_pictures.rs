//! Tumble's stills, each with the game's own HUD profile over it: the yard before the first
//! throw and after the last (the agent's three `body.impulse`), and a ball in the thrower's
//! hands with the aim arc and the charge half way up, then in flight. They need a GPU.
//! Without an adapter these tests print one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`,
//! which turns a missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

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

/// Pixels of a rectangle in the blue of the balls (lit or in shadow).
fn blue(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let (r, g, b) = (
                i32::from(a.2[i]),
                i32::from(a.2[i + 1]),
                i32::from(a.2[i + 2]),
            );
            if b > r + 40 && b > g + 20 {
                n += 1;
            }
        }
    }
    n
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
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

/// The camera is the game's own, behind the thrower at its start: the rectangles below are
/// where the stack, the throwing spot and the air between them are in a 1280 by 720 picture.
const STACK: (u32, u32, u32, u32) = (620, 165, 715, 255);
const SPOT: (u32, u32, u32, u32) = (585, 400, 710, 445);
const AIR: (u32, u32, u32, u32) = (560, 230, 720, 346);

/// Pixels of a rectangle in the orange of the aim arc (the pack's own colour, `[1, 0.45,
/// 0.15]`): redder than the thrower and the crates, bluer than neither's shadows.
fn arc_orange(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let (r, g, b) = (
                i32::from(a.2[i]),
                i32::from(a.2[i + 1]),
                i32::from(a.2[i + 2]),
            );
            if r > 220 && (90..150).contains(&g) && b < 90 {
                n += 1;
            }
        }
    }
    n
}

fn area((x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    ((x1 - x0) * (y1 - y0)) as usize
}

/// Starts the game with the pack open: its server, the HUD profile's state, and a still's
/// parameters.
fn open(dir: &Temp) -> Server {
    let root = dir.0.display().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    copy_tree(&example("tumble"), &dir.path("tumble"));
    s.ok("project.open", json!({"path": "tumble"}));
    s.ok("sim.start", json!({}));
    // The start menu is open until `phase` says the game runs; the HUD shows from then.
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    s
}

fn drawn(state: &Value, bind: &str) -> bool {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))["drawn"]
        .as_bool()
        .unwrap()
}

fn drawn_count(state: &Value) -> usize {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["drawn"] == true)
        .count()
}

#[test]
fn the_stills_show_the_stack_the_balls_and_the_counters() {
    let dir = Temp::new("tumble-stills");
    let mut s = open(&dir);
    let still = |file: &str| json!({"width": 1280, "height": 720, "path": file, "hud": "tumble"});
    // Past the welcome message, so the notices do not count among the widgets.
    s.ok("sim.step", json!({"ticks": 360}));
    let state = s.ok("hud.state", json!({"profile": "tumble"}));
    let before = s.reply("view.render", still("before.png"));
    if before["ok"] != true && !has_gpu(before["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(before["result"]["problems"], json!([]), "{before}");
    assert_eq!(widgets(&state, "var.balls_left"), json!(3.0), "{state}");
    assert_eq!(widgets(&state, "var.crates_on"), json!(11.0), "{state}");
    // The three counters and the bar of bodies off the plinth; nothing of a throw.
    for bind in ["var.balls_left", "var.crates_on", "var.off"] {
        assert!(drawn(&state, bind), "{bind} not drawn: {state}");
    }
    assert_eq!(drawn_count(&state), 4, "{state}");
    assert_eq!(before["result"]["hud"]["drawn"], json!(4), "{before}");
    assert!(
        !drawn(&state, "held.body") && !drawn(&state, "throw.arc"),
        "nothing is held: {state}"
    );

    // The agent's playthrough, command by command, then four seconds for everything to come
    // to rest. The game is won: its menu opens by itself.
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("tumble").join("playthrough.json")).unwrap(),
    )
    .unwrap();
    for step in script.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    s.ok("sim.step", json!({"ticks": 240}));
    assert_eq!(
        s.ok("world.inspect", json!({"entities": false}))["vars"]["phase"],
        json!(3.0)
    );
    let won = s.ok(
        "view.render",
        json!({"width": 1280, "height": 720, "path": "won.png", "ui": "won"}),
    );
    assert_eq!(won["ui"]["screen"], "won", "{won}");
    // How many of its items the picture drew.
    assert!(won["ui"]["drawn"].as_u64().unwrap() > 0, "{won}");
    // The counters over the yard after the last throw: the game says it runs, to draw them.
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    let state = s.ok("hud.state", json!({"profile": "tumble"}));
    let after = s.ok("view.render", still("after.png"));
    assert_eq!(after["problems"], json!([]), "{after}");
    assert_eq!(widgets(&state, "var.balls_left"), json!(0.0), "{state}");
    assert_eq!(widgets(&state, "var.crates_on"), json!(0.0), "{state}");
    assert_eq!(widgets(&state, "var.off"), json!(13.0), "{state}");
    // With the won message still up (the `won` trigger shows it for 12 s).
    assert_eq!(state["notices"][0]["key"], "tumble.msg_won", "{state}");
    assert_eq!(after["hud"]["drawn"], json!(drawn_count(&state)), "{after}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (before, after) = (pic("before.png"), pic("after.png"));
    // The counters at the top left: every count changed.
    let hud = differing(&before, &after, (0, 0, 400, 140));
    // The stack on the plinth: the crates are gone.
    let stack = differing(&before, &after, STACK);
    // The throwing spot: the blue balls lay here.
    let (balls_before, balls_after) = (blue(&before, SPOT), blue(&after, SPOT));
    println!(
        "stills: hud pixels changed {hud}, stack pixels changed {stack} of {}, blue on the spot before {balls_before}, after {balls_after}",
        area(STACK)
    );
    assert!(hud > 2000, "the counters did not change: {hud}");
    assert!(
        stack > area(STACK) * 6 / 10,
        "the stack still stands: {stack}"
    );
    assert!(
        balls_before > 600,
        "no balls on the spot before: {balls_before}"
    );
    assert!(balls_after < 50, "balls left on the spot: {balls_after}");
}

/// What a person sees: a ball in the thrower's hands with the aim arc over it and the charge
/// half way up, then the ball in flight and the arc gone.
#[test]
fn a_ball_in_the_hands_shows_the_arc_then_flies() {
    let dir = Temp::new("tumble-arc");
    let mut s = open(&dir);
    let still = |file: &str| json!({"width": 1280, "height": 720, "path": file, "hud": "tumble"});
    s.ok("sim.step", json!({"ticks": 60}));
    s.ok(
        "sim.input",
        json!({"entity": "Thrower", "face": [0.0, 6.0]}),
    );
    s.ok("sim.step", json!({"ticks": 6}));
    s.ok("sim.input", json!({"entity": "Thrower", "interact": true}));
    s.ok("sim.step", json!({"ticks": 1}));
    s.ok("sim.input", json!({"entity": "Thrower", "interact": false}));
    s.ok("sim.step", json!({"ticks": 1}));
    s.ok(
        "sim.input",
        json!({"entity": "Thrower", "face": [-0.6, 0.2], "pitch_deg": 10, "fire": true}),
    );
    s.ok("sim.step", json!({"ticks": 30}));
    let held = s.ok("hud.state", json!({"profile": "tumble"}));
    let aiming = s.reply("view.render", still("aiming.png"));
    if aiming["ok"] != true && !has_gpu(aiming["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(aiming["ok"], true, "{aiming}");
    assert_eq!(aiming["result"]["problems"], json!([]), "{aiming}");
    let aiming = aiming["result"].clone();
    assert_eq!(widgets(&held, "held.body"), "Ball 2", "{held}");
    assert_eq!(widgets(&held, "throw.charge"), json!(0.5), "{held}");
    for bind in ["held.body", "throw.charge", "throw.arc"] {
        assert!(drawn(&held, bind), "{bind} not drawn: {held}");
    }
    assert_eq!(
        aiming["hud"]["drawn"],
        json!(drawn_count(&held)),
        "{aiming}"
    );
    // Let go: two ticks for the release, ten for the ball to leave the hands.
    s.ok("sim.input", json!({"entity": "Thrower", "fire": false}));
    s.ok("sim.step", json!({"ticks": 12}));
    let flown = s.ok("hud.state", json!({"profile": "tumble"}));
    let in_flight = s.ok("view.render", still("in-flight.png"));
    assert_eq!(in_flight["problems"], json!([]), "{in_flight}");
    assert!(
        !drawn(&flown, "held.body") && !drawn(&flown, "throw.arc"),
        "still held: {flown}"
    );
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (aiming, in_flight) = (pic("aiming.png"), pic("in-flight.png"));
    // The arc rises from the hands towards the stack; nothing of it once the ball has left.
    let (arc_aiming, arc_flown) = (arc_orange(&aiming, AIR), arc_orange(&in_flight, AIR));
    let ball = blue(&in_flight, AIR);
    println!(
        "arc: orange over the thrower while aiming {arc_aiming}, after the throw {arc_flown}; blue in the air {ball}"
    );
    assert!(arc_aiming > 60, "no aim arc over the thrower: {arc_aiming}");
    assert_eq!(arc_flown, 0, "the arc stayed: {arc_flown}");
    assert!(ball > 150, "no ball in the air: {ball}");
}
