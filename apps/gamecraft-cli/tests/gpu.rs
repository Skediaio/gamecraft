//! Pictures: they need a GPU. Without an adapter these tests print one line and pass, unless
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

/// Decodes a PNG into (width, height, whether any two pixels differ).
fn decode(bytes: &[u8]) -> (u32, u32, bool) {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    let data = &buf[..info.buffer_size()];
    let step = info.color_type.samples();
    let first = &data[..step];
    let varied = data.chunks_exact(step).any(|p| p != first);
    (info.width, info.height, varied)
}

#[test]
fn render_writes_a_png_of_the_asked_size() {
    let dir = Temp::new("render");
    let made = run_in(
        &dir.0,
        &[
            "run",
            "--cmd",
            "terrain.set",
            "--params",
            r#"{"kind":"noise","size_m":64,"cell_m":2,"relief_m":6,"feature_m":40,"seed":1}"#,
            "--cmd",
            "entity.add",
            "--params",
            r#"{"name":"Rock","at":[3,3],"components":[{"type":"shape","kind":"sphere","size":[2,2,2],"color":[0.5,0.5,0.5]}]}"#,
            "--out",
            "w.gamecraft",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    let r = run_in(
        &dir.0,
        &[
            "render",
            "w.gamecraft",
            "--out",
            "w.png",
            "--size",
            "320x180",
        ],
    );
    if r.code != 0 && !has_gpu(&r.err) {
        return;
    }
    assert_eq!(r.code, 0, "{}", r.err);
    let info = &r.json_lines()[0];
    assert_eq!(info["renderer"], "gpu", "{info}");
    assert!(info["stats"]["triangles"].as_u64().unwrap() > 0);
    let (w, h, varied) = decode(&std::fs::read(dir.path("w.png")).unwrap());
    assert_eq!((w, h), (320, 180));
    assert!(varied, "the picture is one flat colour");

    // A named entity is followed; a missing one is an error that says so.
    let missing = run_in(
        &dir.0,
        &[
            "render",
            "w.gamecraft",
            "--out",
            "m.png",
            "--follow",
            "Nobody",
        ],
    );
    assert_eq!(missing.code, 1);
    let no_eyes = run_in(
        &dir.0,
        &[
            "render",
            "w.gamecraft",
            "--out",
            "m.png",
            "--follow",
            "Rock",
            "--view",
            "first",
        ],
    );
    assert_eq!(no_eyes.code, 1);
    assert!(no_eyes.err.contains("character"), "{}", no_eyes.err);
    let both = run_in(
        &dir.0,
        &[
            "render",
            "w.gamecraft",
            "--out",
            "m.png",
            "--follow",
            "Rock",
            "--camera",
            "{}",
        ],
    );
    assert_eq!(both.code, 2);
}

#[test]
fn view_render_over_serve_follows_an_entity() {
    let dir = Temp::new("follow");
    let mut s = Server::start("serve", &[], &dir.0);
    s.ok("file.new", json!({"name": "F"}));
    s.ok(
        "terrain.set",
        json!({"kind": "noise", "size_m": 64, "cell_m": 2, "relief_m": 3, "seed": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    let reply = s.reply(
        "view.render",
        json!({"width": 240, "height": 135, "follow": {"entity": "Scout"}}),
    );
    if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(reply["ok"], true, "{reply}");
    let result = &reply["result"];
    assert_eq!(result["mime"], "image/png");
    assert_eq!(result["renderer"], "gpu");
    let b64 = result["base64"].as_str().unwrap();
    assert!(b64.starts_with("iVBORw0KGgo"), "not a PNG");
    // A second picture of an unchanged world reuses the scene.
    let again = s.ok("view.render", json!({"width": 240, "height": 135}));
    assert!(again["stats"]["draws"].as_u64().unwrap() > 0);
    assert!(s.finish());
}

/// Decodes a PNG into RGBA8 pixels (width, height, rgba).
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

/// Pixels of the character's safety orange in the rows `from` to `to` thirds of the picture.
fn orange(rgba: &[u8], width: u32, height: u32, from: usize, to: usize) -> usize {
    let (w, h) = (width as usize, height as usize);
    let mut n = 0;
    for y in from * h / 3..to * h / 3 {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let (r, g, b) = (
                i32::from(rgba[i]),
                i32::from(rgba[i + 1]),
                i32::from(rgba[i + 2]),
            );
            if r > 120 && r > g + 40 && g > b {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn a_first_person_picture_hides_the_followed_character_s_own_body() {
    // As the window does: in a character's eyes its own capsule would fill the view; from
    // behind it, the body is drawn.
    let dir = Temp::new("first-person");
    let made = run_in(
        &dir.0,
        &[
            "run",
            "--cmd",
            "terrain.set",
            "--params",
            r#"{"kind":"flat","size_m":64,"cell_m":2}"#,
            "--cmd",
            "entity.add",
            "--params",
            r#"{"name":"Scout","at":[0,0],"components":[{"type":"character"}]}"#,
            "--out",
            "w.gamecraft",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    let render = |out: &str, view: &str| {
        let r = run_in(
            &dir.0,
            &[
                "render",
                "w.gamecraft",
                "--follow",
                "Scout",
                "--view",
                view,
                "--out",
                out,
                "--size",
                "240x135",
            ],
        );
        if r.code != 0 && !has_gpu(&r.err) {
            return None;
        }
        assert_eq!(r.code, 0, "{}", r.err);
        Some(decode_rgba(&std::fs::read(dir.path(out)).unwrap()))
    };
    let Some((w, h, third)) = render("third.png", "third") else {
        return;
    };
    let body = orange(&third, w, h, 0, 3);
    println!("third person: {body} orange pixels");
    assert!(body > 30, "the followed character is drawn from behind");
    let (w, h, first) = render("first.png", "first").expect("the adapter was there");
    let lower = orange(&first, w, h, 2, 3);
    let anywhere = orange(&first, w, h, 0, 3);
    println!("first person: {lower} orange pixels in the lower third, {anywhere} anywhere");
    assert!(lower < 20, "the character's own body is not in its view");
    assert!(anywhere < 50, "the character's own body is not in its view");
    // Without --follow the body is drawn too: the framing view is nobody's eyes.
    let (w, h, framed) = render("framed.png", "third").unwrap();
    assert_eq!((w, h), (240, 135));
    assert!(orange(&framed, w, h, 0, 3) > 0);
    // Over one server: the same renderer goes from the eyes to behind and back while the
    // world stands still, and each picture is right.
    let root = dir.0.display().to_string();
    let mut s = Server::start("serve", &["--automation-read-root", &root], &dir.0);
    s.ok("file.open", json!({"path": "w.gamecraft"}));
    for view in ["first_person", "third_person", "first_person"] {
        let reply = s.reply(
            "view.render",
            json!({"width": 120, "height": 68, "follow": {"entity": "Scout", "view": view}}),
        );
        if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
            return;
        }
        assert_eq!(reply["ok"], true, "{view}: {reply}");
    }
    assert!(s.finish());
}

#[test]
fn a_picture_takes_a_shadow_filter_of_its_own() {
    // A wall's shadow on sloped ground: where the filter shows, at the edge.
    let dir = Temp::new("shadow");
    let made = run_in(
        &dir.0,
        &[
            "run",
            "--cmd",
            "terrain.set",
            "--params",
            r#"{"kind":"flat","size_m":64,"cell_m":1}"#,
            "--cmd",
            "entity.add",
            "--params",
            r#"{"name":"Wall","position":[0,0,0],"components":[{"type":"shape","kind":"box","size":[6,4,0.5],"color":[0.8,0.8,0.8]}]}"#,
            "--out",
            "w.gamecraft",
        ],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    let render = |out: &str, extra: &[&str]| {
        let mut args: Vec<&str> = vec!["render", "w.gamecraft", "--out", out, "--size", "320x180"];
        args.extend_from_slice(extra);
        run_in(&dir.0, &args)
    };
    let plain = render("plain.png", &[]);
    if plain.code != 0 && !has_gpu(&plain.err) {
        return;
    }
    assert_eq!(plain.code, 0, "{}", plain.err);
    assert_eq!(plain.json_lines()[0]["shadow"], Value::Null, "the preset's");
    let plain_png = std::fs::read(dir.path("plain.png")).unwrap();
    for (filter, radius, said) in [
        (
            "pcss",
            None::<&str>,
            json!({"filter": "pcss", "radius_m": 0.15}),
        ),
        (
            "pcf16",
            Some("0.3"),
            json!({"filter": "pcf16", "radius_m": 0.3}),
        ),
        (
            "hard",
            None::<&str>,
            json!({"filter": "hard", "radius_m": null}),
        ),
    ] {
        let extra: Vec<&str> = match radius {
            Some(r) => vec!["--shadow-filter", filter, "--shadow-radius", r],
            None => vec!["--shadow-filter", filter],
        };
        let r = render(&format!("{}.png", filter), &extra);
        assert_eq!(r.code, 0, "{filter}: {}", r.err);
        let info = &r.json_lines()[0];
        assert_eq!(info["shadow"], said, "{filter}: {info}");
        assert_eq!(info["renderer"], "gpu");
        let png = std::fs::read(dir.path(&format!("{}.png", filter))).unwrap();
        assert_eq!(decode(&png).0, 320, "{filter}: the asked size");
        assert_ne!(
            png, plain_png,
            "{filter}: the shadows differ from the preset's"
        );
    }
    // Refusals that say what is wrong; nothing is written.
    let r = render(
        "bad.png",
        &["--shadow-filter", "pcf9", "--shadow-radius", "0.2"],
    );
    assert_eq!(r.code, 1);
    assert!(
        r.err.contains("pcf16") && r.err.contains("shadow_radius_m"),
        "{}",
        r.err
    );
    let r = render("bad.png", &["--shadow-filter", "soft"]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("pcss"), "{}", r.err);
    let r = render("bad.png", &["--shadow-radius", "0.2"]);
    assert_eq!(r.code, 1);
    assert!(
        r.err.contains("--shadow-filter") || r.err.contains("shadow_filter"),
        "{}",
        r.err
    );
    assert!(!dir.path("bad.png").exists());
}

#[test]
fn the_m0_scenario_ends_with_a_picture() {
    let out: PathBuf = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&out).unwrap();
    let dir = Temp::new("m0pic");
    let mut s = Server::start(
        "serve",
        &["--automation-write-root", out.to_str().unwrap()],
        &dir.0,
    );
    let scenario = m0_scenario(&mut s);
    let reply = s.reply(
        "view.render",
        json!({"path": "m0-scenario.png", "width": 960, "height": 540,
               "follow": {"entity": "Scout", "view": "third_person", "distance_m": 9}}),
    );
    if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(reply["ok"], true, "{reply}");
    let (w, h, varied) = decode(&std::fs::read(out.join("m0-scenario.png")).unwrap());
    assert_eq!((w, h), (960, 540));
    assert!(varied);
    assert!(scenario.final_position[2] > scenario.wall_front_z);
    let _: &Value = &reply;
    assert!(s.finish());
}
