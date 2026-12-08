//! Mirror Garden's stills over the control protocol of a `serve` session of its project: the
//! start screen in English and in Flemish Dutch, a level in play with the game's own HUD, the
//! won screen, and the next level after its button. They need a GPU. Without an adapter these
//! tests print one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`, which turns a missing
//! adapter into a failure.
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

/// The board in a still of 1280 by 720: the hexagons and what stands on them.
const BOARD: (u32, u32, u32, u32) = (280, 50, 1000, 660);

/// Pixels of the board in the light red, green or blue of a bar, an emitter or a lit crystal
/// (lit by the sun, so lighter than their colours): the lawn is olive, the soil dark, the
/// mirrors white and the cursor gold, none of them counted.
fn coloured_pixels(a: &Picture) -> usize {
    let (x0, y0, x1, y1) = BOARD;
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            let [r, g, b] = [a.2[i], a.2[i + 1], a.2[i + 2]].map(i32::from);
            let red = r > 190 && r - g > 60 && r - b > 70;
            let green = g > 170 && g - r > 40 && g - b > 50;
            let blue = b > 170 && b - r > 60 && b - g > 40;
            n += usize::from(red || green || blue);
        }
    }
    n
}

/// The names of the board's bars: three per edge (red, green, blue), an edge being the side
/// `s` (below 3) of cell `c` in a hexagon of radius 4 whose cell (q, r) has the index
/// `(q + 5) * 11 + (r + 5)`.
fn bars() -> Vec<String> {
    const DQ: [i64; 6] = [1, 0, -1, -1, 0, 1];
    const DR: [i64; 6] = [0, 1, 1, 0, -1, -1];
    let cell = |q: i64, r: i64| {
        let on_board =
            (-4..=4).contains(&q) && (-4..=4).contains(&r) && (-4..=4).contains(&(q + r));
        on_board.then_some(((q + 5) * 11 + (r + 5)) as usize)
    };
    let mut names = Vec::new();
    for q in -4..=4 {
        for r in -4..=4 {
            let Some(c) = cell(q, r) else { continue };
            for side in 0..3 {
                if cell(q + DQ[side], r + DR[side]).is_some() {
                    names.extend(["r", "g", "b"].map(|k| format!("b{c}_{side}{k}")));
                }
            }
        }
    }
    names
}

/// What each bar shows now: a bar the rules keep hidden (light that is not on the board,
/// the level before) must stay hidden once a picture with every bar hidden is taken.
fn bars_shown(s: &mut Server) -> Vec<bool> {
    bars()
        .iter()
        .map(|name| {
            let entity = s.ok("entity.get", json!({"id": name}));
            entity["components"]
                .as_array()
                .is_some_and(|cs| cs.iter().all(|c| c["visible"].as_bool().unwrap_or(true)))
        })
        .collect()
}

/// Gives the bars back what they showed (`bars_shown`).
fn show_bars(s: &mut Server, shown: &[bool]) {
    for (name, visible) in bars().iter().zip(shown) {
        s.ok("entity.set", json!({"id": name, "visible": visible}));
    }
}

/// Pixels of the board that differ between two pictures and carry a light colour in the
/// first: what a lit crystal's gem covers (a gem without light is dark and is not counted).
fn lit_pixels(a: &Picture, b: &Picture) -> usize {
    let (x0, y0, x1, y1) = BOARD;
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if a.2[i..i + 4] == b.2[i..i + 4] {
                continue;
            }
            let [r, g, b] = [a.2[i], a.2[i + 1], a.2[i + 2]].map(i32::from);
            let red = r > 190 && r - g > 60 && r - b > 70;
            let green = g > 170 && g - r > 40 && g - b > 50;
            let blue = b > 170 && b - r > 60 && b - g > 40;
            n += usize::from(red || green || blue);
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

fn widget(state: &Value, bind: &str) -> Value {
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
fn the_stills_show_the_start_screen_a_level_in_play_and_the_win() {
    let dir = Temp::new("mirror-garden-stills");
    let project = std::fs::canonicalize(example("mirror-garden").join("project")).unwrap();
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
            None => p["hud"] = json!("mirror-garden"),
        }
        p
    };
    // The start screen, as the game opens: the document's `phase` is 0, in English and in the
    // pack's Flemish Dutch.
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
    assert!(
        words(&state).join(" ").contains("prisms split"),
        "{}",
        words(&state).join(" | ")
    );
    s.ok("ui.setting", json!({"lang": "nl-BE"}));
    let nl = s.ok("view.render", still("start-nl-BE.png", Some("start")));
    assert_eq!(nl["ui"]["menu"], json!("start"), "{nl}");
    let state = s.ok("ui.state", json!({}));
    assert!(
        words(&state).join(" ").contains("Spiegels buigen"),
        "the start screen is in Flemish Dutch: {}",
        words(&state).join(" | ")
    );
    s.ok("ui.setting", json!({"lang": "en"}));

    // Play: the playthrough's first level, press by press. Two presses in: a level in play.
    s.ok("sim.start", json!({}));
    let script: Value = serde_json::from_str(
        &std::fs::read_to_string(example("mirror-garden").join("playthrough.json")).unwrap(),
    )
    .unwrap();
    let steps: Vec<(String, Value)> = script
        .as_array()
        .unwrap()
        .iter()
        .map(|step| (step[0].as_str().unwrap().to_string(), step[1].clone()))
        .collect();
    let level_end = steps
        .iter()
        .position(|(command, params)| command == "var.set" && params["name"] == "next")
        .expect("the playthrough changes level");
    // The first step starts the game (`phase` 1); then two presses are four steps: each press
    // is an input and the tick it gives.
    let (start, two) = (1, 4);
    assert!(level_end > start + two, "{:?}", &steps[..level_end.min(9)]);
    let first_level = &steps[..level_end];
    for (command, params) in &first_level[..start + two] {
        s.ok(command, params.clone());
    }
    let play = s.ok("view.render", still("play.png", None));
    // The profile and how many widgets it drew; `for`, the entity the HUD was worked out for,
    // is an id of the example's world and not pinned here.
    assert_eq!(play["hud"]["profile"], json!("mirror-garden"), "{play}");
    assert_eq!(play["hud"]["drawn"], json!(7), "{play}");
    assert_eq!(play["problems"], json!([]), "{play}");
    let state = s.ok("hud.state", json!({"profile": "mirror-garden"}));
    assert_eq!(widget(&state, "var.level"), json!(1.0), "{state}");
    assert_eq!(widget(&state, "var.phase"), json!(1.0), "{state}");
    assert_eq!(widget(&state, "var.moves"), json!(2.0), "{state}");
    assert_eq!(
        s.ok("ui.state", json!({}))["open"],
        json!(false),
        "no screen"
    );
    // The rest of the level's presses win it (four in all; the one that chooses a piece is not
    // a move): the won screen shows itself with the moves.
    for (command, params) in &first_level[start + two..] {
        s.ok(command, params.clone());
    }
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["menu"], json!("won"), "{state}");
    assert!(
        words(&state).join(" | ").contains("Solved in 3 moves"),
        "{}",
        words(&state).join(" | ")
    );
    let won = s.ok("view.render", still("won.png", Some("won")));
    assert_eq!(won["ui"]["menu"], json!("won"), "{won}");
    assert_eq!(
        widget(
            &s.ok("hud.state", json!({"profile": "mirror-garden"})),
            "var.moves"
        ),
        json!(3.0)
    );

    // The solved board itself, every crystal lit (a gem shows the colour it receives), so more
    // of the light colours are on the board than while it was in play: a picture asked with the
    // HUD draws no menu, the won screen included.
    assert_eq!(s.ok("ui.state", json!({}))["menu"], json!("won"));
    let solved = s.ok("view.render", still("solved.png", None));
    assert_eq!(solved["problems"], json!([]), "{solved}");
    assert!(solved["ui"].is_null(), "{solved}");
    // The same board with its five gems hidden: what the two pictures differ in, in a light
    // colour, is the lit crystals.
    for n in 0..5 {
        s.ok(
            "entity.set",
            json!({"id": format!("k{n}"), "visible": false}),
        );
    }
    let bare = s.ok("view.render", still("bare.png", None));
    assert_eq!(bare["problems"], json!([]), "{bare}");

    // The playthrough's keys are let go, as the window does after a tap: a key still held would
    // turn a piece of the next level in the tick that lights it.
    s.ok(
        "sim.input",
        json!({"entity": "Player", "actions": {"turn_cw": 0, "turn_ccw": 0, "select_next": 0}}),
    );
    // The Next level button: its command and the step of its move (`move: true` in the pack's
    // button), which the host sends; the won screen closes by its rule, and the rules ask for
    // the ticks the build still needs, so steps alone (no key) light the board. A step gives a
    // tick only for a pending move, so the steps past the build's last tick change nothing.
    let next = s.ok("ui.state", json!({}))["foot"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == "next")
        .unwrap()["act"]
        .clone();
    assert_eq!(next["move"], json!(true), "{next}");
    let tick = s.ok("sim.state", json!({"hash": false}))["tick"].clone();
    let clicked = s.ok("ui.act", next);
    assert_eq!(
        clicked["sent"].as_array().unwrap().len(),
        2,
        "the command and the step of its move: {clicked}"
    );
    assert_eq!(
        clicked["open"],
        json!(false),
        "the won screen is gone: {clicked}"
    );
    for _ in 0..12 {
        s.ok("sim.step", json!({"ticks": 1}));
    }
    let state = s.ok("hud.state", json!({"profile": "mirror-garden"}));
    assert_eq!(widget(&state, "var.level"), json!(2.0), "{state}");
    assert_eq!(
        widget(&state, "var.moves"),
        json!(0.0),
        "lit with no move made: {state}"
    );
    assert!(
        s.ok("sim.state", json!({"hash": false}))["tick"]
            .as_u64()
            .unwrap()
            > tick.as_u64().unwrap(),
        "the button's move ticked"
    );
    let next_level = s.ok("view.render", still("next-level.png", None));
    assert_eq!(next_level["problems"], json!([]), "{next_level}");
    // The same board with every bar hidden: what the two differ in, in a light colour, is
    // the light the rules drew before any key was pressed. What each bar showed is given
    // back after: the level before stays hidden.
    let shown = bars_shown(&mut s);
    for name in bars() {
        s.ok("entity.set", json!({"id": name, "visible": false}));
    }
    let next_unlit = s.ok("view.render", still("next-level-unlit.png", None));
    assert_eq!(next_unlit["problems"], json!([]), "{next_unlit}");
    show_bars(&mut s, &shown);
    // Then the first two presses of the second level: it is in play on level 2; a move taken
    // back leaves one.
    let second = &steps[level_end + 1..];
    assert!(second.len() >= two, "{}", second.len());
    for (command, params) in &second[..two] {
        s.ok(command, params.clone());
    }
    let state = s.ok("hud.state", json!({"profile": "mirror-garden"}));
    assert_eq!(widget(&state, "var.level"), json!(2.0), "{state}");
    // (The first press turns a piece; the second chooses the next one.)
    assert_eq!(widget(&state, "var.moves"), json!(1.0), "{state}");
    assert_eq!(s.ok("ui.state", json!({}))["open"], json!(false));
    let level2 = s.ok("view.render", still("level2.png", None));
    assert_eq!(level2["problems"], json!([]), "{level2}");
    // The choice is the turn taken back: the cursor is on the first piece again, and its turn
    // still counts.
    let undone = s.ok("sim.undo", json!({}));
    assert!(
        undone
            .get("turns")
            .and_then(Value::as_u64)
            .is_some_and(|t| t >= 1),
        "{undone}"
    );
    let state = s.ok("hud.state", json!({"profile": "mirror-garden"}));
    assert_eq!(widget(&state, "var.moves"), json!(1.0), "{state}");
    assert_eq!(widget(&state, "var.level"), json!(2.0), "{state}");
    // The same board with every bar hidden: the picture must lose the light that was on it.
    for name in bars() {
        s.ok("entity.set", json!({"id": name, "visible": false}));
    }
    let unlit = s.ok("view.render", still("unlit.png", None));
    assert_eq!(unlit["problems"], json!([]), "{unlit}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (start, start_nl, play, won, solved, bare, level2) = (
        pic("start.png"),
        pic("start-nl-BE.png"),
        pic("play.png"),
        pic("won.png"),
        pic("solved.png"),
        pic("bare.png"),
        pic("level2.png"),
    );
    let unlit = pic("unlit.png");
    let (next_level, next_unlit) = (pic("next-level.png"), pic("next-level-unlit.png"));
    let whole = (0_u32, 0, 1280, 720);
    let (light_play, light_solved, light_level2, lost, lit, light_next, next_lost) = (
        coloured_pixels(&play),
        coloured_pixels(&solved),
        coloured_pixels(&level2),
        differing(&level2, &unlit, BOARD),
        lit_pixels(&solved, &bare),
        coloured_pixels(&next_level),
        differing(&next_level, &next_unlit, BOARD),
    );
    println!(
        "stills: light pixels in play {light_play}, solved {light_solved}, on level 2 \
         {light_level2}, right after Next level {light_next}, of which the lit crystals {lit}, \
         lost with every bar hidden {lost}, after Next level {next_lost}; \
         the start screen differs between languages in {} pixels",
        differing(&start, &start_nl, whole)
    );
    assert!(
        lit > 500,
        "the lit crystals are not on the solved board: {lit}"
    );
    // The light is on the picture (hiding the bars changes the board) and only the light: with
    // every bar of the board shown the board carries many times more of these colours.
    assert!(lost > 300, "the bars were not on the picture: {lost}");
    assert!(
        (1_000..20_000).contains(&light_play),
        "not the lit bars alone: {light_play}"
    );
    assert!(
        (1_000..20_000).contains(&light_level2),
        "not the lit bars alone on level 2: {light_level2}"
    );
    // Right after the button, with no key pressed, the new board is lit: its bars carry the
    // light, as level 2's do two presses later.
    assert!(
        (1_000..20_000).contains(&light_next),
        "the board after Next level is not lit: {light_next}"
    );
    assert!(
        next_lost > 300,
        "the bars of the board after Next level were not on the picture: {next_lost}"
    );
    assert!(
        differing(&start, &start_nl, whole) > 200,
        "the start screen is the same in both languages"
    );
    assert!(
        differing(&play, &won, whole) > 10_000,
        "no won screen over the board"
    );
}
