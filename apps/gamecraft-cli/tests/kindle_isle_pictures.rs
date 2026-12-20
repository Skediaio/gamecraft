//! Kindle Isle's stills, each with the game's own HUD profile over it, from the island's south
//! above: the arena at dusk before the first lantern is taken and after the round (Liese's
//! three braziers and Senne's one lit, the result menu open by itself), and from behind Liese
//! a lantern in her hands with the aim arc and the charge climbing, then let go. They need a
//! GPU. Without an adapter these tests print one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`,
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

/// The icon widgets of the HUD, a brazier of each side.
const ICONS: [&str; 6] = [
    "var.lit_w1",
    "var.lit_w2",
    "var.lit_w3",
    "var.lit_e1",
    "var.lit_e2",
    "var.lit_e3",
];

/// The image a profile's icon widget shows for a binding.
fn image(state: &Value, bind: &str) -> String {
    widget(state, bind)["image"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

/// Where the result card is in a 1280 by 720 still: 0.8 times the picture's height wide,
/// centred, from a fifth of the height down to the foot of the card's buttons.
const CARD: (u32, u32, u32, u32) = (352, 200, 928, 520);

/// Pixels of a rectangle in the winner's colour as the menu's `tint` names it (Liese's blue,
/// `[0.45, 0.78, 1.0]`: 115, 199, 255), each channel within a small distance.
fn tinted(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if (i32::from(a.2[i]) - 115).abs() < 14
                && (i32::from(a.2[i + 1]) - 199).abs() < 14
                && (i32::from(a.2[i + 2]) - 255).abs() < 10
            {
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

/// Pixels of a rectangle in the warm light of a lantern or a lit brazier, or of the time bar:
/// clearly orange, redder than blue.
fn warm(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let (r, g, b) = (
                i32::from(a.2[i]),
                i32::from(a.2[i + 1]),
                i32::from(a.2[i + 2]),
            );
            if r > 170 && g > 120 && b < 170 && r > b + 50 {
                n += 1;
            }
        }
    }
    n
}

/// Pixels of a rectangle that are near white: the glow of a lantern held.
fn bright(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if a.2[i] > 215 && a.2[i + 1] > 215 && a.2[i + 2] > 200 {
                n += 1;
            }
        }
    }
    n
}

/// Pixels of a rectangle in the orange of the aim arc (the pack's own colour, `[1, 0.45,
/// 0.15]`, drawn as it is over a dark sky): greener than the lantern's glow makes nothing,
/// bluer than the ground the arc hangs over. A character's orange capsule lit by a lantern is
/// greener (around `[220, 145, 90]`) and counts for none.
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
            if r > 215 && (90..=126).contains(&g) && (25..=62).contains(&b) {
                n += 1;
            }
        }
    }
    n
}

/// Pixels of a rectangle in the amber of a filled bar of the charge (`[1, 0.72, 0.3]`): the
/// empty bar's backing shows the lantern-lit ground through it, which is redder than this.
fn amber(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let (r, g, b) = (
                i32::from(a.2[i]),
                i32::from(a.2[i + 1]),
                i32::from(a.2[i + 2]),
            );
            if r > 228 && (165..=190).contains(&g) && (55..=90).contains(&b) {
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

fn widget<'a>(state: &'a Value, bind: &str) -> &'a Value {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .unwrap_or_else(|| panic!("no widget bound to {bind}: {state}"))
}

fn drawn(state: &Value, bind: &str) -> bool {
    widget(state, bind)["drawn"].as_bool().unwrap()
}

fn drawn_count(state: &Value) -> usize {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["drawn"] == true)
        .count()
}

/// Starts the game with the pack open and the round running: its server and a still's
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
    copy_tree(&example("kindle-isle"), &dir.path("kindle-isle"));
    s.ok("project.open", json!({"path": "kindle-isle"}));
    s.ok("sim.start", json!({}));
    s
}

/// From the south above the island: both rows of braziers, the stone in the middle.
fn island() -> Value {
    json!({
        "position": [0.0, 22.0, 26.0],
        "target": [0.0, 1.0, 0.0],
        "fov_y_deg": 55
    })
}

/// Where things are in a 1280 by 720 still from the island's south: the west braziers and the
/// stone between them, and the band of the HUD at the top. A brazier's rectangle is its bowl
/// and the air over it: a lit one's flame and its pool are near white there, a dark one shows
/// the dusk through (the west ones north, middle, south; the east ones the same).
const WEST: (u32, u32, u32, u32) = (300, 260, 520, 450);
const EAST: (u32, u32, u32, u32) = (800, 260, 960, 440);
const WEST_BOWLS: [(u32, u32, u32, u32); 3] = [
    (403, 268, 447, 312),
    (383, 318, 427, 362),
    (358, 373, 402, 417),
];
const EAST_BOWLS: [(u32, u32, u32, u32); 3] = [
    (828, 271, 872, 315),
    (851, 318, 895, 362),
    (875, 378, 919, 422),
];
const STONE: (u32, u32, u32, u32) = (560, 300, 720, 420);
const HUD: (u32, u32, u32, u32) = (0, 0, 1280, 60);

/// Pixels near white in each of three rectangles.
fn bright_each(a: &Picture, rects: &[(u32, u32, u32, u32); 3]) -> [usize; 3] {
    let mut out = [0; 3];
    for (i, rect) in rects.iter().enumerate() {
        out[i] = bright(a, *rect);
    }
    out
}

#[test]
fn the_stills_show_the_dark_island_the_lit_braziers_and_the_result() {
    let dir = Temp::new("kindle-isle-stills");
    let mut s = open(&dir);
    let still = |file: &str| json!({"width": 1280, "height": 720, "path": file, "hud": "kindle-isle", "camera": island()});
    // Eight seconds in: the round runs by the world's own clock, the first lantern lies on the
    // stone and the welcome messages are gone.
    s.ok("sim.step", json!({"ticks": 480}));
    let state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    let before = s.reply("view.render", still("before.png"));
    if before["ok"] != true && !has_gpu(before["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(before["result"]["problems"], json!([]), "{before}");
    assert_eq!(widgets(&state, "var.time_text"), json!("2:54"), "{state}");
    assert_eq!(widgets(&state, "var.score_w"), json!(0.0), "{state}");
    assert_eq!(widgets(&state, "var.score_e"), json!(0.0), "{state}");
    // The time bar, the clock, the two scores and the six braziers, dark; nothing of a throw.
    assert_eq!(drawn_count(&state), 10, "{state}");
    assert_eq!(before["result"]["hud"]["drawn"], json!(10), "{before}");
    assert!(
        !drawn(&state, "held.body") && !drawn(&state, "throw.arc"),
        "{state}"
    );
    for bind in ICONS {
        assert!(
            drawn(&state, bind) && image(&state, bind) == "icons/brazier-dark.png",
            "{bind}: {state}"
        );
    }

    // The agents' playthrough, command by command: the round is over, 3 to 1, and the result
    // menu opens by itself.
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("kindle-isle").join("playthrough.json")).unwrap(),
    )
    .unwrap();
    for step in script.as_array().unwrap() {
        s.ok(step[0].as_str().unwrap(), step[1].clone());
    }
    let world = s.ok("world.inspect", json!({"entities": false}));
    assert_eq!(world["vars"]["phase"], json!(3.0), "{world}");
    assert_eq!(world["vars"]["score_w"], json!(3.0), "{world}");
    let result = s.ok(
        "view.render",
        json!({"width": 1280, "height": 720, "path": "result.png", "camera": island(), "ui": "result"}),
    );
    assert_eq!(result["ui"]["screen"], "result", "{result}");
    assert!(result["ui"]["drawn"].as_u64().unwrap() > 0, "{result}");
    // The scores over the arena after the round. The game says it is over, so the HUD's
    // widgets need the round to show.
    s.ok("var.set", json!({"name": "phase", "value": 1}));
    let state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    let after = s.ok("view.render", still("after.png"));
    assert_eq!(after["problems"], json!([]), "{after}");
    assert_eq!(widgets(&state, "var.score_w"), json!(3.0), "{state}");
    assert_eq!(widgets(&state, "var.score_e"), json!(1.0), "{state}");
    assert_eq!(after["hud"]["drawn"], json!(drawn_count(&state)), "{after}");
    // The HUD lights a brazier a point: Liese's three and Senne's middle one.
    for bind in ["var.lit_w1", "var.lit_w2", "var.lit_w3", "var.lit_e2"] {
        assert!(
            image(&state, bind) == "icons/brazier-lit.png",
            "{bind}: {state}"
        );
    }
    for bind in ["var.lit_e1", "var.lit_e3"] {
        assert!(
            image(&state, bind) == "icons/brazier-dark.png",
            "{bind}: {state}"
        );
    }
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (before, after) = (pic("before.png"), pic("after.png"));
    let (stone_before, stone_after) = (warm(&before, STONE), warm(&after, STONE));
    let (west_before, west_after) = (warm(&before, WEST), warm(&after, WEST));
    let (east_before, east_after) = (warm(&before, EAST), warm(&after, EAST));
    let west_lit = bright_each(&after, &WEST_BOWLS);
    let east_lit = bright_each(&after, &EAST_BOWLS);
    let dark_before: usize = WEST_BOWLS
        .iter()
        .chain(&EAST_BOWLS)
        .map(|rect| bright(&before, *rect))
        .sum();
    let hud = differing(&before, &after, HUD);
    println!(
        "stills: warm on the stone before {stone_before}, after {stone_after}; west braziers before {west_before}, after {west_after}; east before {east_before}, after {east_after}; near white at the bowls before {dark_before}, after west {west_lit:?}, east {east_lit:?}; HUD pixels changed {hud}"
    );
    assert!(
        stone_before > 2000,
        "no lantern on the stone: {stone_before}"
    );
    assert!(
        stone_after < 300,
        "a lantern stayed on the stone: {stone_after}"
    );
    assert!(
        west_before < 200,
        "a west brazier lit before the round: {west_before}"
    );
    assert!(
        east_before < 200,
        "an east brazier lit before the round: {east_before}"
    );
    assert!(
        west_after > 8000,
        "the west braziers are not lit: {west_after}"
    );
    assert!(east_after > 4000, "no east brazier is lit: {east_after}");
    assert_eq!(dark_before, 0, "a bowl is not dark before the round");
    // Three west braziers against one east (its middle one): at each lit bowl the flame and
    // its pool are near white, at a dark one nothing is. (Until 2026-12-19 one east pool was
    // counted against the three west ones, three to one; the braziers are bowls on posts now,
    // with the light higher and the pools wider, so each bowl is told apart on its own.)
    assert!(
        west_lit.iter().all(|&n| n > 1000),
        "a west brazier is not lit: {west_lit:?}"
    );
    assert!(
        east_lit[1] > 1000 && east_lit[0] < 300 && east_lit[2] < 300,
        "one east brazier lit against two dark: {east_lit:?}"
    );
    assert!(
        hud > 20000,
        "the scores, the icons and the clock did not change: {hud}"
    );
    // The result is a card: its title band in the winner's colour (Liese's blue, as the menu's
    // `tint` gives it) over the dimmed island, the card no taller than half the picture.
    let result = pic("result.png");
    let band = tinted(&result, CARD);
    println!("result: pixels in the winner's colour over the card {band}");
    assert!(
        band > 8000,
        "the card's title band is not in the winner's colour: {band}"
    );
    for y in [60, 150, 600, 700] {
        assert_eq!(
            tinted(&result, (0, y, 1280, (y + 40).min(720))),
            0,
            "the winner's colour outside the card, at y {y}"
        );
    }
}

/// From the south, beside the stone: Liese, the lantern she dropped and Senne who ran into
/// her, each on their own.
fn beside() -> Value {
    json!({
        "position": [-1.2, 2.8, 5.2],
        "target": [-1.2, 1.6, 0.0],
        "fov_y_deg": 55
    })
}

/// The band at the foot where the HUD says what is held.
const TOLD: (u32, u32, u32, u32) = (200, 648, 1080, 692);

/// Pixels of a rectangle that are the light grey of the HUD's text (`color` of the widget,
/// 0.92, 0.9, 0.84), each channel within the distance a PNG encoder's rounding asks.
fn white(a: &Picture, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if a.2[i] > 190 && a.2[i + 1] > 185 && a.2[i + 2] > 175 {
                n += 1;
            }
        }
    }
    n
}

/// Liese takes the first lantern where it lies on the stone, with the records of her seat up
/// to the press that takes it and its release, and stands holding it.
fn take_the_lantern(s: &mut Server) {
    let plan: Vec<Value> = serde_json::from_str(
        &std::fs::read_to_string(example("kindle-isle").join("plans").join("seat0.json")).unwrap(),
    )
    .unwrap();
    let press = plan
        .iter()
        .position(|r| r["input"]["interact"] == json!(true))
        .unwrap();
    assert_eq!(plan[press + 1]["input"]["interact"], json!(false));
    for record in &plan[..=press + 1] {
        let tick = record["tick"].as_u64().unwrap();
        let step = s.ok("sim.state", json!({}))["tick"].as_u64().unwrap();
        // A peer sends a record two ticks before the tick it is for; a session takes it the
        // tick before.
        if tick + 1 > step {
            s.ok("sim.step", json!({"ticks": tick + 1 - step}));
        }
        s.ok("sim.input", record["input"].clone());
    }
    s.ok("sim.step", json!({"ticks": 2}));
}

/// From behind Liese at the stone, looking east over her shoulder at Senne's side: the lantern
/// in her hands, the arc over it and the air it rises into, the band of the charge at the foot.
fn shoulder() -> Value {
    json!({
        "position": [-5.2, 3.0, 2.6],
        "target": [-0.8, 1.9, 0.0],
        "fov_y_deg": 60
    })
}
const HANDS: (u32, u32, u32, u32) = (600, 220, 780, 420);
const AIR: (u32, u32, u32, u32) = (640, 220, 880, 380);
const CHARGE: (u32, u32, u32, u32) = (470, 626, 810, 654);

/// What a person sees: a lantern in the hands with the aim arc over it and the charge
/// climbing, then the lantern let go and the arc gone.
#[test]
fn a_lantern_in_the_hands_shows_the_arc_and_the_charge_then_flies() {
    let dir = Temp::new("kindle-isle-arc");
    let mut s = open(&dir);
    let still = |file: &str| json!({"width": 1280, "height": 720, "path": file, "hud": "kindle-isle", "camera": shoulder()});
    // Liese runs to the stone and takes the first lantern where it lies (Senne waits: the
    // records of her seat up to her first press).
    take_the_lantern(&mut s);
    let idle_state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    let idle = s.reply("view.render", still("idle.png"));
    if idle["ok"] != true && !has_gpu(idle["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(idle["ok"], true, "{idle}");
    assert_eq!(idle["result"]["problems"], json!([]), "{idle}");
    assert_eq!(
        widgets(&idle_state, "held.body"),
        json!("Lantern 1"),
        "{idle_state}"
    );
    assert_eq!(
        widgets(&idle_state, "throw.charge"),
        json!(0.0),
        "{idle_state}"
    );
    for bind in ["held.body", "throw.charge", "throw.arc"] {
        assert!(drawn(&idle_state, bind), "{bind} not drawn: {idle_state}");
    }
    assert_eq!(
        idle["result"]["hud"]["drawn"],
        json!(drawn_count(&idle_state)),
        "{idle}"
    );
    let short_arc = widget(&idle_state, "throw.arc")["points"]
        .as_array()
        .map(Vec::len)
        .unwrap_or(0);
    assert!(short_arc >= 3, "{idle_state}");

    // The primary action held half a second: the charge is five sixths up and the arc
    // reaches further.
    s.ok("sim.input", json!({"entity": "Liese", "fire": true}));
    s.ok("sim.step", json!({"ticks": 30}));
    let aiming_state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    let aiming = s.ok("view.render", still("aiming.png"));
    assert_eq!(aiming["problems"], json!([]), "{aiming}");
    let charge = widgets(&aiming_state, "throw.charge").as_f64().unwrap();
    assert!(
        (charge - 5.0 / 6.0).abs() < 1e-9,
        "the charge after half a second: {charge}"
    );
    let long_arc = widget(&aiming_state, "throw.arc")["points"]
        .as_array()
        .map(Vec::len)
        .unwrap_or(0);
    assert!(long_arc > short_arc, "{aiming_state}");

    // Let go: two ticks for the release, ten for the lantern to leave the hands.
    s.ok("sim.input", json!({"entity": "Liese", "fire": false}));
    s.ok("sim.step", json!({"ticks": 12}));
    let flown_state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    let flown = s.ok("view.render", still("flown.png"));
    assert_eq!(flown["problems"], json!([]), "{flown}");
    assert!(
        !drawn(&flown_state, "held.body")
            && !drawn(&flown_state, "throw.arc")
            && !drawn(&flown_state, "throw.charge"),
        "still held: {flown_state}"
    );
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (idle, aiming, flown) = (pic("idle.png"), pic("aiming.png"), pic("flown.png"));
    let glow_idle = bright(&idle, HANDS);
    let (arc_idle, arc_aiming, arc_flown) = (
        arc_orange(&idle, AIR),
        arc_orange(&aiming, AIR),
        arc_orange(&flown, AIR),
    );
    let (bar_idle, bar_aiming, bar_flown) = (
        amber(&idle, CHARGE),
        amber(&aiming, CHARGE),
        amber(&flown, CHARGE),
    );
    println!(
        "hands: glow {glow_idle}; arc idle {arc_idle}, aiming {arc_aiming}, flown {arc_flown}; charge bar idle {bar_idle}, aiming {bar_aiming}, flown {bar_flown}"
    );
    assert!(
        glow_idle > 600,
        "no lantern glowing in the hands: {glow_idle}"
    );
    assert!(
        arc_aiming > arc_idle + 100 && arc_aiming > 300,
        "the charged arc is not longer: {arc_idle}, {arc_aiming}"
    );
    assert!(
        arc_flown < 40,
        "the arc stayed after the throw: {arc_flown}"
    );
    assert!(bar_idle < 100, "the charge bar shows uncharged: {bar_idle}");
    assert!(
        bar_aiming > 1000,
        "the charge bar did not fill: {bar_aiming}"
    );
    assert!(bar_flown < 100, "the charge bar stayed: {bar_flown}");
}

/// What a fumble looks like (`design/physics.md`, *A fumble*): Liese turns west with the lantern
/// in her hands, Senne runs into her from behind at a run, and she lets go: the lantern drops
/// from her hands and lies on the ground a step before her, and Senne stops where he bumped
/// her.
#[test]
fn a_bump_at_a_run_makes_the_carrier_drop_the_lantern() {
    let dir = Temp::new("kindle-isle-bump");
    let mut s = open(&dir);
    let still = |file: &str| json!({"width": 1280, "height": 720, "path": file, "hud": "kindle-isle", "camera": beside()});
    take_the_lantern(&mut s);
    let carrying_state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    assert_eq!(
        widgets(&carrying_state, "held.body"),
        json!("Lantern 1"),
        "{carrying_state}"
    );
    // The lantern in her hands, and she turns west with it.
    s.ok("sim.input", json!({"entity": "Liese", "face": [-7.0, 0.0]}));
    s.ok("sim.step", json!({"ticks": 6}));
    let carrying = s.reply("view.render", still("carrying.png"));
    if carrying["ok"] != true && !has_gpu(carrying["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(carrying["ok"], true, "{carrying}");
    assert_eq!(carrying["result"]["problems"], json!([]), "{carrying}");
    let liese = s.ok("entity.get", json!({"id": "Liese"}))["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect::<Vec<_>>();
    let held_at = s.ok("entity.get", json!({"id": "Lantern 1"}))["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect::<Vec<_>>();
    assert!(
        held_at[0] < liese[0] - 0.5,
        "the lantern did not turn with her: {held_at:?} against {liese:?}"
    );

    // Senne, seven metres east, runs straight at her: a metre from the lantern she lets go.
    let start = s.ok("sim.state", json!({}))["tick"].as_u64().unwrap();
    s.ok(
        "sim.input",
        json!({"entity": "Senne", "forward": 1, "run": true, "face": [-1.2, 0.0]}),
    );
    let mut dropped = None;
    for _ in 0..150 {
        s.ok("sim.step", json!({"ticks": 1}));
        let state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
        if widget(&state, "held.body")["value"].is_null() {
            dropped = Some(s.ok("sim.state", json!({}))["tick"].as_u64().unwrap());
            break;
        }
    }
    let dropped = dropped.unwrap_or_else(|| {
        let senne = s.ok("entity.get", json!({"id": "Senne"}));
        let liese = s.ok("entity.get", json!({"id": "Liese"}));
        panic!(
            "Senne ran through Liese and she kept the lantern: Senne {:?}, Liese {:?}",
            senne["position"], liese["position"]
        )
    });
    println!(
        "bump: the lantern was let go {} ticks after Senne started his run",
        dropped - start
    );
    assert!(
        (80..=105).contains(&(dropped - start)),
        "the bump came {} ticks into Senne's run",
        dropped - start
    );
    // Senne stops where he bumped her; the lantern has half a second to come to rest.
    s.ok(
        "sim.input",
        json!({"entity": "Senne", "forward": 0, "run": false, "face": [-1.2, 0.0]}),
    );
    s.ok("sim.step", json!({"ticks": 36}));
    let after_state = s.ok("hud.state", json!({"profile": "kindle-isle"}));
    assert!(
        widget(&after_state, "held.body")["value"].is_null(),
        "the lantern is back in her hands: {after_state}"
    );
    let after = s.ok("view.render", still("dropped.png"));
    assert_eq!(after["problems"], json!([]), "{after}");
    let lantern = s.ok("entity.get", json!({"id": "Lantern 1"}))["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect::<Vec<_>>();
    let senne = s.ok("entity.get", json!({"id": "Senne"}))["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect::<Vec<_>>();
    assert!(s.finish());
    // On the ground (its base a hand's width over the plateau, 1.2 m), a step before her, west.
    assert!(
        (1.15..=1.35).contains(&lantern[1]),
        "the lantern is not on the ground: {lantern:?}"
    );
    let (dx, dz) = (lantern[0] - liese[0], lantern[2] - liese[2]);
    let away = (dx * dx + dz * dz).sqrt();
    assert!(
        (0.5..=1.2).contains(&away) && lantern[0] < liese[0],
        "the lantern did not drop before her: {lantern:?} against {liese:?}"
    );
    assert!(
        (0.4..=1.5).contains(&(senne[0] - liese[0])),
        "Senne is not where he bumped her: {senne:?} against {liese:?}"
    );
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (carrying, after) = (pic("carrying.png"), pic("dropped.png"));
    let (told_carrying, told_after) = (white(&carrying, TOLD), white(&after, TOLD));
    println!("bump: HUD text pixels while carrying {told_carrying}, after the drop {told_after}");
    assert!(
        told_carrying > 1200,
        "the HUD did not say what she holds: {told_carrying}"
    );
    assert!(
        told_after < 300,
        "the HUD still says she holds it: {told_after}"
    );
}

/// Where the words of a screen's title are in a 1280 by 720 still of the start menu: the band
/// at the top of its panel (the title of the Kindle Isle start menu is drawn from 100 px wide
/// and about 60 px down, one line of capitals).
const TITLE_BAND: (u32, u32, u32, u32) = (100, 44, 1180, 96);
/// The whole picture.
const WHOLE: (u32, u32, u32, u32) = (0, 0, 1280, 720);

/// The Host and Join screens of the start menu (2026-12-20), drawn as the window draws them
/// (`view.render` with `ui` and `screen`): the host screen with a name typed into its field
/// and the field focused (its ring and its caret), then with the relay's address typed into its
/// second field and that one focused; and the Host screen and the Join screen in Flemish Dutch,
/// at 100 % and at 150 %. The typed name is on the picture (the screen differs from the same
/// screen with its default below the title, and not in the title), the typed address too, the
/// Dutch words are (the title band changes with the language), the two screens differ, and no
/// word is cut (no problem is reported). They need a GPU, as every picture does.
#[test]
fn the_host_and_join_screens_are_drawn_with_the_typed_name_and_address() {
    let dir = Temp::new("kindle-isle-names");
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
    copy_tree(&example("kindle-isle"), &dir.path("kindle-isle"));
    s.ok("project.open", json!({"path": "kindle-isle"}));
    let still = |file: &str, screen: &str| json!({"width": 1280, "height": 720, "path": file, "ui": "start", "screen": screen});
    // The host screen as its file gives it: the defaults in both fields, nothing focused.
    let first = s.reply("view.render", still("host-default.png", "host"));
    if first["ok"] != true && !has_gpu(first["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["result"]["problems"], json!([]), "{first}");
    assert_eq!(first["result"]["ui"]["menu"], json!("start"), "{first}");
    assert_eq!(first["result"]["ui"]["screen"], json!("host"), "{first}");
    let ui = s.ok("ui.state", json!({}));
    assert_ne!(
        ui["screen"],
        json!("host"),
        "a picture opens no screen: {ui}"
    );
    // Open on the host screen, a name typed and the field focused: its ring and caret are
    // in the picture, and the picture changes nothing of the menu.
    s.ok(
        "ui.act",
        json!({"op": "open", "menu": "start", "screen": "host"}),
    );
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "name", "value": "Raven"}),
    );
    s.ok("ui.act", json!({"op": "focus", "field": "name"}));
    let typed = s.ok("view.render", still("host-typed.png", "host"));
    assert_eq!(typed["problems"], json!([]), "{typed}");
    assert_eq!(typed["ui"]["screen"], json!("host"), "{typed}");
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["screen"], json!("host"), "{ui}");
    assert_eq!(
        ui["focus"],
        json!("name"),
        "the picture left the field: {ui}"
    );
    // The relay's address, typed over the default in the Host screen's second field (it asks
    // for it too since 2026-12-20) and that field focused: what it holds is on the picture,
    // under the title, and the title is as it was.
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "address", "value": "ws://192.168.1.20:7100/"}),
    );
    s.ok("ui.act", json!({"op": "focus", "field": "address"}));
    let address = s.ok("view.render", still("host-address.png", "host"));
    assert_eq!(address["problems"], json!([]), "{address}");
    assert_eq!(address["ui"]["screen"], json!("host"), "{address}");
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(
        ui["focus"],
        json!("address"),
        "the picture left the field: {ui}"
    );
    // The Host screen in Flemish Dutch with both fields, at 100 % and at a text size of
    // 150 %, where its longer words must still fit.
    s.ok("ui.act", json!({"op": "language", "lang": "nl-BE"}));
    let host_nl = s.ok("view.render", still("host-nl-BE.png", "host"));
    assert_eq!(host_nl["problems"], json!([]), "{host_nl}");
    assert_eq!(host_nl["ui"]["screen"], json!("host"), "{host_nl}");
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["title"], "Een spel starten", "{ui}");
    s.ok("ui.act", json!({"op": "text_size", "ui_scale": 1.5}));
    let host_big = s.ok("view.render", still("host-nl-BE-150.png", "host"));
    assert_eq!(host_big["problems"], json!([]), "{host_big}");
    s.ok("ui.act", json!({"op": "text_size", "ui_scale": 1.0}));
    // The join screen in Flemish Dutch, with an address typed over the default; and the same
    // at a text size of 150 %, where the longer words must still fit.
    s.ok(
        "ui.act",
        json!({"op": "open", "menu": "start", "screen": "join"}),
    );
    s.ok(
        "ui.act",
        json!({"op": "type", "field": "address", "value": "ws://192.168.1.20:7100/"}),
    );
    s.ok("ui.act", json!({"op": "language", "lang": "nl-BE"}));
    let join = s.ok("view.render", still("join-nl-BE.png", "join"));
    assert_eq!(join["problems"], json!([]), "{join}");
    assert_eq!(join["ui"]["screen"], json!("join"), "{join}");
    let ui = s.ok("ui.state", json!({}));
    assert_eq!(ui["title"], "Meedoen met een spel", "{ui}");
    s.ok("ui.act", json!({"op": "text_size", "ui_scale": 1.5}));
    let big = s.ok("view.render", still("join-nl-BE-150.png", "join"));
    assert_eq!(big["problems"], json!([]), "{big}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (default, typed, address) = (
        pic("host-default.png"),
        pic("host-typed.png"),
        pic("host-address.png"),
    );
    let (below, title) = (
        differing(&default, &typed, (0, 96, 1280, 720)),
        differing(&default, &typed, TITLE_BAND),
    );
    let (address_below, address_title) = (
        differing(&typed, &address, (0, 96, 1280, 720)),
        differing(&typed, &address, TITLE_BAND),
    );
    let host_nl = pic("host-nl-BE.png");
    let dutch_title = differing(&address, &host_nl, TITLE_BAND);
    let join = pic("join-nl-BE.png");
    let screens = differing(&typed, &join, WHOLE);
    println!(
        "names: the typed name changed {below} pixels under the title and {title} in it; the typed address {address_below} and {address_title}; the Dutch title differs in {dutch_title} pixels; the host and the join screens differ in {screens} pixels"
    );
    assert!(below > 300, "the typed name is not on the picture: {below}");
    assert_eq!(title, 0, "the title changed with the field");
    assert!(
        address_below > 300,
        "the typed address is not on the picture: {address_below}"
    );
    assert_eq!(address_title, 0, "the title changed with the address");
    assert!(
        dutch_title > 100,
        "the Host screen's title is not in Flemish Dutch: {dutch_title}"
    );
    assert!(screens > 20000, "the two screens look alike: {screens}");
    // The stills, for a person to look at: in `GAMECRAFT_OUT_DIR`, else the work's evidence
    // folder next to the checkout (outside git).
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/kindle-isle-evidence"),
        PathBuf::from,
    );
    if std::fs::create_dir_all(&out).is_ok() {
        for name in [
            "host-default",
            "host-typed",
            "host-address",
            "host-nl-BE",
            "host-nl-BE-150",
            "join-nl-BE",
            "join-nl-BE-150",
        ] {
            let _ = std::fs::copy(
                dir.path(&format!("{name}.png")),
                out.join(format!("{name}.png")),
            );
        }
    }
}
