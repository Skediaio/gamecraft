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
use gamecraft_math::Portable;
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

#[test]
fn first_person_picture_reports_aim_and_focus_field_of_view() {
    let dir = Temp::new("aim-fov");
    let mut s = Server::start("serve", &[], &dir.0);
    s.ok("file.new", json!({"name": "F"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.input", json!({"entity": "Scout", "aiming": true}));
    let eyes =
        json!({"width": 64, "height": 64, "follow": {"entity": "Scout", "view": "first_person"}});
    let reply = s.reply("view.render", eyes.clone());
    if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(reply["ok"], true, "{reply}");
    let fov = reply["result"]["camera"]["fov_y_deg"].as_f64().unwrap();
    assert!(
        (fov - 70.0 * gamecraft_render::held::AIM_FOV_SHARE).abs() < 1e-9,
        "{fov}"
    );
    let focused = s.ok("view.render", json!({"width": 64, "height": 64, "follow": {"entity": "Scout", "view": "first_person", "focus": 1}}));
    let fov = focused["camera"]["fov_y_deg"].as_f64().unwrap();
    let expected =
        70.0 * gamecraft_render::held::AIM_FOV_SHARE * gamecraft_world::held::FOCUS_ZOOM_DEFAULT;
    assert!((fov - expected).abs() < 1e-9, "{fov} != {expected}");
    s.ok("sim.input", json!({"entity": "Scout", "aiming": false}));
    let hip = s.ok("view.render", eyes);
    assert_eq!(hip["camera"]["fov_y_deg"], 70.0);
    assert!(s.finish());
}

/// A picture through a character's eyes looks up and down as its player does: the tilt of the
/// aim and of the head together, in every stance, never past straight up or down; and level
/// again once nothing plays.
#[test]
fn a_first_person_picture_looks_up_and_down_as_the_player_does() {
    let dir = Temp::new("eye-pitch");
    let mut s = Server::start("serve", &[], &dir.0);
    s.ok("file.new", json!({"name": "F"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    s.ok("sim.start", json!({}));
    let eyes =
        json!({"width": 64, "height": 64, "follow": {"entity": "Scout", "view": "first_person"}});
    for (stance, aim, head, want) in [
        ("stand", 0.0, 0.0, 0.0),
        ("stand", -40.0, 0.0, -40.0),
        ("stand", -30.0, -10.0, -40.0),
        ("crouch", 0.0, -40.0, -40.0),
        ("prone", -10.0, 30.0, 20.0),
        ("stand", -80.0, -60.0, -89.0),
    ] {
        s.ok(
            "sim.input",
            json!({"entity": "Scout", "stance": stance, "pitch_deg": aim, "head_pitch_deg": head}),
        );
        s.ok("sim.step", json!({"seconds": 2.5}));
        let reply = s.reply("view.render", eyes.clone());
        if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
            return;
        }
        assert_eq!(reply["ok"], true, "{reply}");
        let camera = &reply["result"]["camera"];
        let at = |which: &str, k: usize| camera[which][k].as_f64().unwrap();
        let ahead = [0, 1, 2].map(|k| at("target", k) - at("position", k));
        let pitch = ahead[1].patan2(ahead[0].phypot(ahead[2])).to_degrees();
        println!("{stance}, aim {aim}, head {head}: looks {pitch:.2} degrees up");
        assert!((pitch - want).abs() < 0.5, "{stance}: {pitch}, not {want}");
    }
    s.ok("sim.stop", json!({}));
    let camera = s.ok("view.render", eyes)["camera"].clone();
    assert_eq!(camera["target"][1], camera["position"][1], "{camera}");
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

/// The tangent of the slope of the test plane: it descends 20 degrees towards +x (east).
const TAN_20: f64 = 0.363_970_234_266_202_34;

/// A world of red posts (0.5 m wide, 3 m tall, a seed of their own) scattered on a plane that
/// descends 20 degrees towards +x: upright, or lying on the slope with `align: "slope"` when
/// `slope` is true. Returns the file.
fn posts(dir: &Temp, file: &str, slope: bool) {
    let heights: Vec<String> = (0..33 * 33)
        .map(|i| {
            let col = f64::from((i % 33) as u32) - 16.0;
            (-col * 2.0 * TAN_20).to_string()
        })
        .collect();
    let terrain = format!(
        r#"{{"kind":"grid","size_m":64,"cell_m":2,"cols":33,"rows":33,"heights":[{}]}}"#,
        heights.join(",")
    );
    let mut scatter = String::from(
        r#"{"count":14,"seed":3,"name":"Post","center":[0,0],"radius_m":20,"min_distance_m":9,"random_rotation":false,"components":[{"type":"shape","kind":"box","size":[0.5,3,0.5],"color":[1,0.05,0.05]}]}"#,
    );
    if slope {
        scatter.truncate(scatter.len() - 1);
        scatter.push_str(r#","align":"slope"}"#);
    }
    let args = [
        "run",
        "--new",
        r#"{"name":"slope","seed":3}"#,
        "--cmd",
        "terrain.set",
        "--params",
        &terrain,
        "--cmd",
        "entity.scatter",
        "--params",
        &scatter,
        "--out",
        file,
    ];
    let made = run_in(&dir.0, &args);
    assert_eq!(made.code, 0, "{}", made.err);
}

/// Renders `file` from the south, looking north over the posts: east, downhill, is to the
/// right. Returns the picture.
fn from_the_south(dir: &Temp, file: &str, png: &str) -> Option<(u32, u32, Vec<u8>)> {
    let r = run_in(
        &dir.0,
        &[
            "render",
            file,
            "--out",
            png,
            "--size",
            "480x270",
            "--camera",
            r#"{"position":[0,6,34],"target":[0,2,0],"fov_y_deg":60}"#,
        ],
    );
    if r.code != 0 && !has_gpu(&r.err) {
        return None;
    }
    assert_eq!(r.code, 0, "{}", r.err);
    Some(decode_rgba(&std::fs::read(dir.path(png)).unwrap()))
}

/// The red pixels of a picture: whether each pixel is the posts' red, how many there are, and
/// their centre of mass in columns from the left.
fn red(picture: &(u32, u32, Vec<u8>)) -> (Vec<bool>, usize, f64) {
    let (w, h, rgba) = (picture.0 as usize, picture.1 as usize, &picture.2);
    let mut mask = vec![false; w * h];
    let (mut n, mut sum) = (0usize, 0f64);
    for i in 0..w * h {
        let (r, g, b) = (
            i32::from(rgba[i * 4]),
            i32::from(rgba[i * 4 + 1]),
            i32::from(rgba[i * 4 + 2]),
        );
        if r > 110 && r > g * 2 && r > b * 2 {
            mask[i] = true;
            n += 1;
            sum += (i % w) as f64;
        }
    }
    let centre = if n == 0 { f64::NAN } else { sum / n as f64 };
    (mask, n, centre)
}

#[test]
fn scattered_posts_on_a_slope_lean_downhill() {
    let dir = Temp::new("slope");
    posts(&dir, "up.gamecraft", false);
    posts(&dir, "slope.gamecraft", true);
    let (Some(up), Some(laid)) = (
        from_the_south(&dir, "up.gamecraft", "up.png"),
        from_the_south(&dir, "slope.gamecraft", "slope.png"),
    ) else {
        return;
    };
    // The same posts stand at the same places; only their lean differs: the upright ones
    // have no tilt in the file, every leaning one has one.
    let text = |file: &str| std::fs::read_to_string(dir.path(file)).unwrap();
    let (up_text, laid_text) = (text("up.gamecraft"), text("slope.gamecraft"));
    let count = |t: &str, needle: &str| t.matches(needle).count();
    let posts_placed = count(&up_text, "\"name\": \"Post ");
    assert!(posts_placed >= 8, "{posts_placed} posts were placed");
    assert_eq!(count(&laid_text, "\"name\": \"Post "), posts_placed);
    assert_eq!(
        count(&up_text, "pitch_deg") + count(&up_text, "roll_deg"),
        0,
        "{up_text}"
    );
    assert_eq!(
        count(&laid_text, "pitch_deg") + count(&laid_text, "roll_deg"),
        posts_placed,
        "{laid_text}"
    );

    let (up_mask, up_n, up_centre) = red(&up);
    let (laid_mask, laid_n, laid_centre) = red(&laid);
    assert!(up_n > 200 && laid_n > 200, "{up_n} {laid_n}");
    // Every post leans downhill, to the right of the picture: its red moves right, and what
    // it covers is no longer what the upright post covered.
    assert!(
        laid_centre > up_centre + 1.0,
        "the leaning posts' centre is at {laid_centre}, the upright posts' at {up_centre}"
    );
    let moved = up_mask
        .iter()
        .zip(&laid_mask)
        .filter(|(a, b)| a != b)
        .count();
    assert!(moved * 5 > up_n, "{moved} pixels moved of {up_n} red ones");
    println!(
        "{posts_placed} posts; upright: {up_n} red pixels, centre at column {up_centre}; on \
         the slope: {laid_n} red pixels, centre at column {laid_centre}; {moved} pixels moved"
    );
    // For a person to look at.
    if let Some(out) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        for name in ["up.png", "slope.png"] {
            std::fs::copy(
                dir.path(name),
                out.join(format!("render-scatter-slope-{name}")),
            )
            .unwrap();
        }
    }
}

#[test]
fn a_picture_of_a_world_after_a_shot_shows_the_holes_and_the_dust_and_the_dust_goes() {
    let dir = Temp::new("marks");
    let mut s = Server::start("serve", &[], &dir.0);
    s.ok("file.new", json!({"name": "F"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Wall", "position": [0, 0, -10.006], "components": [
            {"type": "shape", "kind": "box", "size": [4.0, 3.0, 0.012]}]}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Gun", "position": [0, 0, 0], "components": [{"type": "launcher",
            "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
            "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
            "diameter_mm": 5.7, "penetrator": 0.6}]}),
    );
    let view = json!({"width": 160, "height": 90,
        "camera": {"position": [0, 1.5, -6.0], "target": [0, 1.5, -10.0], "fov_y_deg": 60}});
    s.ok("sim.start", json!({}));
    // Nothing has hit anything yet.
    let before = s.reply("view.render", view.clone());
    if before["ok"] != true && !has_gpu(before["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(before["ok"], true, "{before}");
    assert_eq!(
        before["result"]["stats"]["marks"],
        json!({"holes": 0, "scuffs": 0, "dust_puffs": 0, "followed": 0})
    );
    // A round that stops in the wall leaves a hole and dust while it lives (one through a
    // material leaves two of each: `gamecraft-automation`'s render tests). The hole is kept
    // in the wall's own frame, so it is followed: it stays on the wall if a command moves it.
    s.ok("sim.fire", json!({"entity": "Gun"}));
    s.ok("sim.step", json!({"ticks": 30}));
    let fresh = s.ok("view.render", view.clone());
    let marks = &fresh["stats"]["marks"];
    assert_eq!(marks["holes"], 1, "{fresh}");
    assert_eq!(marks["dust_puffs"], 6, "one mark of six puffs: {fresh}");
    assert_eq!(marks["followed"], 1, "{fresh}");
    // A second later the dust is gone and the holes stay.
    s.ok("sim.step", json!({"seconds": 1}));
    let later = s.ok("view.render", view);
    assert_eq!(
        later["stats"]["marks"],
        json!({"holes": 1, "scuffs": 0, "dust_puffs": 0, "followed": 1}),
        "{later}"
    );
    assert!(s.finish());
}

/// The darkest channel of a pixel that is a flash's: a flash tone-maps to near white.
const FLASH_MIN: u8 = 150;
/// How much a pixel of a flash differs from what the same picture shows without it.
const FLASH_CHANGE: u8 = 40;

/// The pixels of `p` within `radius` of (`cx`, `cy`) that are a flash's: near white, not
/// bluer than it is red (the sky above the horizon is), and not what `rest` shows there.
/// Nothing else in the test's world is all three: not the sky the kick's move of the weapon
/// uncovers, nor the ground the flash's light brightens, nor the weapon, dark where it is lit.
fn flash_pixels_near(
    p: &(u32, u32, Vec<u8>),
    rest: &(u32, u32, Vec<u8>),
    (cx, cy): (usize, usize),
    radius: usize,
) -> usize {
    let w = p.0 as usize;
    let mut n = 0;
    for y in (cy.saturating_sub(radius))..=(cy + radius).min(p.1 as usize - 1) {
        for x in (cx.saturating_sub(radius))..=(cx + radius).min(w - 1) {
            let i = (y * w + x) * 4;
            let (px, rx) = (&p.2[i..i + 3], &rest.2[i..i + 3]);
            let changed = px
                .iter()
                .zip(rx)
                .any(|(a, b)| a.abs_diff(*b) > FLASH_CHANGE);
            if px.iter().all(|v| *v >= FLASH_MIN) && px[0] >= px[2] && changed {
                n += 1;
            }
        }
    }
    n
}

/// A still one frame after a shot shows the muzzle flash at the muzzle, the kick on what
/// fired and the shot's clip, as the window does (M3 item 13, 2026-12-08): the shots
/// `sim.step` reports reach `view.render`, which hands them to its renderer with the
/// launcher's numbers, and the answer counts what it drew. Until then only the window handed
/// shots over, and a still right after a shot showed none of it. The flash is over after two
/// frames, the kick after half a second and the clip after the launcher's cycle, and a picture
/// then shows none of it. What fires is a model, the example weapon with a launcher: the kick
/// poses models, what an entity holds and its own (`design/animation.md`, *The kick*), never a
/// shape. A box with a launcher is counted among the kicks and moves nothing, in a picture as
/// in the window; the full gate found this test out on one (2026-12-08). (A GPU test: it runs
/// in the full gate; without an adapter it passes and says so.)
#[test]
fn a_still_one_frame_after_a_shot_shows_the_flash_and_none_half_a_second_on() {
    let dir = Temp::new("shots");
    let root = dir.0.to_str().unwrap().to_string();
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
    s.ok("file.new", json!({"name": "F"}));
    s.ok(
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    // The example weapon, imported as every model is.
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    std::fs::create_dir_all(dir.path("downloads")).unwrap();
    std::fs::copy(
        repo.join("examples/models/example-weapon.glb"),
        dir.path("downloads/example-weapon.glb"),
    )
    .unwrap();
    s.ok(
        "asset.import",
        json!({"file": "downloads/example-weapon.glb", "to": "example-weapon.glb",
               "license": "CC0-1.0", "author": "GameCraft", "source_url": "https://example.org/",
               "title": "example-weapon.glb"}),
    );
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    // A mounted weapon: the example weapon raised 10 cm, so that its magazine stands on the
    // ground, facing -Z and seen from 1.5 m to the side. The launcher's `muzzle_height_m` is
    // the height of its barrel above the model's origin, 13 cm: the muzzle the simulation
    // names, where a round leaves and its flash shows, is on the barrel above the receiver,
    // at the centre of the picture. The flash is the engine's quad of 0.45 m there.
    s.ok(
        "entity.add",
        json!({"name": "Gun", "position": [0, 0.1, 0], "components": [
            {"type": "model", "asset": "example-weapon.glb"},
            {"type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.00402,
             "ballistic_coefficient": 135, "dispersion_mrad": 0, "rate_s": 0.1,
             "magazine": 30, "reload_s": 2.4, "muzzle_height_m": 0.13}]}),
    );
    let picture = |file: &str| {
        json!({"width": 640, "height": 360, "path": file, "camera": {
            "position": [1.5, 0.23, 0.0], "target": [0.0, 0.23, 0.0], "fov_y_deg": 60}})
    };
    let nothing = json!({"flashes": 0, "kicks": 0, "clips": 0});
    let (flash_and_clip, all_three, kick_and_clip) = (
        json!({"flashes": 1, "kicks": 0, "clips": 1}),
        json!({"flashes": 1, "kicks": 1, "clips": 1}),
        json!({"flashes": 0, "kicks": 1, "clips": 1}),
    );
    s.ok("sim.start", json!({}));
    let rest = s.reply("view.render", picture("rest.png"));
    if rest["ok"] != true && !has_gpu(rest["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(rest["ok"], true, "{rest}");
    assert_eq!(rest["result"]["stats"]["shots"], nothing, "{rest}");
    // The weapon is in the picture, once: what the kick has to move.
    let models = rest["result"]["stats"]["models"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        models
            .iter()
            .any(|m| m["asset"] == "example-weapon.glb" && m["drawn"] == 1),
        "the weapon is drawn once: {}",
        rest["result"]["stats"]
    );
    // `sim.fire` fires now, at the tick the world stands on, and the next `sim.step` reports
    // it: a picture before that step shows it all the same, at the shot's own time: the
    // flash's first frame and the `fire` clip from its first pose, which is the rest. The
    // kick starts there: nothing of it yet.
    s.ok("sim.fire", json!({"entity": "Gun"}));
    let at_the_shot = s.ok("view.render", picture("shot.png"));
    assert_eq!(
        at_the_shot["stats"]["shots"], flash_and_clip,
        "{at_the_shot}"
    );
    // One frame after: the step told the same shot (kept once), the flash shows in its second
    // frame, the kick holds the weapon near its top and the clip is a frame in.
    let step = s.ok("sim.step", json!({"ticks": 1, "hash": false}));
    assert_eq!(step["shots"].as_array().map(Vec::len), Some(1), "{step}");
    let flash = s.ok("view.render", picture("flash.png"));
    assert_eq!(flash["stats"]["shots"], all_three, "{flash}");
    // Two frames more: the flash is over; the kick, half way back, still holds the weapon,
    // and the clip is half way through the launcher's cycle.
    s.ok("sim.step", json!({"ticks": 2, "hash": false}));
    let kicked = s.ok("view.render", picture("kicked.png"));
    assert_eq!(kicked["stats"]["shots"], kick_and_clip, "{kicked}");
    // Half a second after the shot: none of it, and the answer says so; the same picture again
    // is handed the same shots (none) and draws the same.
    s.ok("sim.step", json!({"ticks": 30, "hash": false}));
    let after = s.ok("view.render", picture("after.png"));
    assert_eq!(after["stats"]["shots"], nothing, "{after}");
    let again = s.ok("view.render", picture("again.png"));
    assert_eq!(again["stats"]["shots"], nothing, "{again}");
    assert!(s.finish());
    // For a person to look at.
    if let Some(out) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        for (name, kept) in [
            ("rest.png", "render-shot-rest.png"),
            ("shot.png", "render-shot-at-the-shot.png"),
            ("flash.png", "render-shot-one-frame-after.png"),
            ("kicked.png", "render-shot-three-frames-after.png"),
            ("after.png", "render-shot-half-a-second-after.png"),
        ] {
            std::fs::copy(dir.path(name), out.join(kept)).unwrap();
        }
    }
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (rest, at_the_shot, flash, kicked, after, again) = (
        pic("rest.png"),
        pic("shot.png"),
        pic("flash.png"),
        pic("kicked.png"),
        pic("after.png"),
        pic("again.png"),
    );
    assert_eq!((rest.0, rest.1), (640, 360));
    // The muzzle is the centre of the picture.
    let centre = (320, 180);
    let near = |p: &(u32, u32, Vec<u8>)| flash_pixels_near(p, &rest, centre, 60);
    let (a, b, c, d) = (
        near(&at_the_shot),
        near(&flash),
        near(&kicked),
        near(&after),
    );
    println!(
        "flash pixels near the muzzle: at the shot {a}, one frame after {b}, three frames after {c}, half a second after {d}"
    );
    assert!(a > 150, "the flash shows at the shot's own time: {a}");
    assert!(b > 150, "the flash shows one frame after the shot: {b}");
    assert_eq!(c, 0, "the flash is over after two frames: {c}");
    assert_eq!(d, 0, "no flash half a second after the shot: {d}");
    // The kick moves the weapon while it lasts: the whole of it, and counted apart around
    // the stock, the end behind the pivot, where the clip draws nothing (its case and its
    // trigger are by the grip and ahead of it), so that it is the kick and not the `fire`
    // clip. Three frames in, the kick slides the stock 5 px and tips its end 1.5 px.
    let stock = (225, 165, 302, 245);
    let slid = changed_in(&kicked, &rest, stock, 3);
    let moved = changed_by(&kicked, &rest, 3);
    println!(
        "pixels the kick moves, three frames after the shot: {slid} around the stock, {moved} in \
         the picture"
    );
    assert!(
        slid > 30,
        "the kick holds the weapon: {slid} pixels moved around the stock"
    );
    assert!(moved > 10, "the kick holds the weapon: {moved}");
    // Nothing of it is left half a second on: the weapon and its shadow are the picture
    // before the shot's, past the dithering of two frames (a level or two in a few pixels:
    // four of the five the first version allowed, measured in the gate). The same picture
    // again is the same picture.
    let left = changed_by(&after, &rest, 3);
    println!("pixels that differ half a second after the shot: {left}");
    assert_eq!(left, 0, "at rest half a second on: {left}");
    assert_eq!(changed_by(&again, &after, 3), 0, "the same picture again");
}

/// How many pixels of `a` and `b` inside the box `x0..x1` by `y0..y1` differ by `least`
/// levels or more in a channel.
fn changed_in(
    a: &(u32, u32, Vec<u8>),
    b: &(u32, u32, Vec<u8>),
    (x0, y0, x1, y1): (u32, u32, u32, u32),
    least: u8,
) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if (0..3).any(|k| a.2[i + k].abs_diff(b.2[i + k]) >= least) {
                n += 1;
            }
        }
    }
    n
}

/// How many pixels of `a` and `b` differ inside the box `x0..x1` by `y0..y1`.
fn differing(
    a: &(u32, u32, Vec<u8>),
    b: &(u32, u32, Vec<u8>),
    (x0, y0, x1, y1): (u32, u32, u32, u32),
) -> usize {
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

#[test]
fn view_render_draws_the_hud_of_a_profile_over_the_picture() {
    let dir = Temp::new("hud");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start("serve", &["--automation-write-root", &root], &dir.0);
    s.ok("file.new", json!({"name": "H"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 100, "current": 100},
            {"type": "launcher", "magazine": 30, "rate_s": 0.2}]}),
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 1, "hash": false}));
    // The built-in profile's magazine by feel, as `hud.state` shows it.
    let words = |s: &mut Server| -> Value {
        let state = s.ok("hud.state", json!({"for": "Scout", "profile": "builtin"}));
        state["widgets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["kind"] == "text" && w["bind"] == "weapon.magazine.share")
            .cloned()
            .unwrap_or_else(|| panic!("no magazine by feel in {state}"))
    };
    let params = |hud: Option<&str>, file: &str| {
        let mut p = json!({"width": 640, "height": 360, "path": file,
                           "follow": {"entity": "Scout", "view": "first_person"}});
        if let Some(hud) = hud {
            p["hud"] = json!(hud);
        }
        p
    };
    // The magazine felt before any shot (`hud.check`): full, and the corner says so.
    s.ok("hud.check", json!({"entity": "Scout"}));
    let full = words(&mut s);
    assert_eq!(full["drawn"], json!(true), "{full}");
    assert_eq!(full["value"], json!(1.0), "{full}");
    assert_eq!(full["text_key"], json!("hud.magazine.full"), "{full}");
    assert_eq!(full["text"], json!("MAGAZINE FULL"), "{full}");
    let full_png = s.reply("view.render", params(Some("builtin"), "full.png"));
    if full_png["ok"] != true && !has_gpu(full_png["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(full_png["ok"], true, "{full_png}");
    // One shot of thirty, given with `sim.fire`: the magazine is a round short, and the
    // corner says nearly full (2026-12-08: until then its top band held every share from
    // three quarters up, so the first shots of a full magazine read `MAGAZINE FULL`, in a
    // picture as in the window).
    let fired = s.ok("sim.fire", json!({"entity": "Scout"}));
    assert_eq!(fired["magazine"]["left"], json!(29), "{fired}");
    s.ok("sim.step", json!({"ticks": 3, "hash": false}));
    let shot = words(&mut s);
    assert_eq!(shot["drawn"], json!(true), "{shot}");
    assert_eq!(shot["value"], json!(29.0 / 30.0), "{shot}");
    assert_eq!(
        shot["text_key"],
        json!("hud.magazine.nearly_full"),
        "{shot}"
    );
    assert_eq!(shot["text"], json!("MAGAZINE NEARLY FULL"), "{shot}");
    let plain = s.reply("view.render", params(None, "plain.png"));
    assert_eq!(plain["ok"], true, "{plain}");
    assert!(
        plain["result"].get("hud").is_none(),
        "no HUD asked, none said"
    );
    let with = s.reply("view.render", params(Some("builtin"), "with.png"));
    assert_eq!(with["ok"], true, "{with}");
    assert_eq!(with["result"]["hud"]["profile"], "builtin");
    assert!(
        with["result"]["hud"]["drawn"].as_u64().unwrap() >= 1,
        "{with}"
    );
    assert_eq!(with["result"]["problems"], json!([]), "{with}");
    // A profile that does not exist is refused, naming the parameter and the profiles.
    let bad = s.reply("view.render", params(Some("nope"), "bad.png"));
    assert_eq!(bad["ok"], false, "{bad}");
    let why = bad["error"].as_str().unwrap();
    assert!(why.contains("hud") && why.contains("builtin"), "{why}");
    assert!(s.finish());
    // For a person to look at.
    if let Some(out) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        for (name, kept) in [
            ("with.png", "render-hud-after-a-shot.png"),
            ("full.png", "render-hud-magazine-full.png"),
        ] {
            std::fs::copy(dir.path(name), out.join(kept)).unwrap();
        }
    }
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (plain, with, full) = (pic("plain.png"), pic("with.png"), pic("full.png"));
    // After a shot the built-in profile shows the fire mode and the magazine by feel (nearly
    // full after one round) at the right; nothing is drawn at the top left.
    assert!(differing(&plain, &with, (400, 250, 640, 360)) > 100);
    assert_eq!(differing(&plain, &with, (0, 0, 300, 150)), 0);
    // With a full magazine that was felt, the corner shows words too (`full.png` was taken
    // before the shot, so the shot's effects are not in it, and its scene is compared with
    // nothing else).
    let felt = differing(&plain, &full, (400, 250, 640, 360));
    println!("the corner with a full magazine that was felt: {felt} pixels differ");
    assert!(felt > 20, "no words in the corner");
}

/// Whether the widget of `kind` bound to `bind` is drawn in a `hud.state` answer.
fn drawn(state: &Value, kind: &str, bind: &str) -> bool {
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["kind"] == kind && w["bind"] == bind)
        .is_some_and(|w| w["drawn"] == json!(true))
}

#[test]
fn view_render_draws_a_score_and_a_notice_from_scripts() {
    let dir = Temp::new("hud-scripts");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-write-root",
            &root,
            "--automation-read-root",
            &root,
        ],
        &dir.0,
    );
    // The HUD demo pack: its scripts count the hits in a variable and show a notice at the
    // start (`examples/hud-demo/README.md`).
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hud-demo");
    copy_tree(&demo, &dir.path("hud-demo"));
    s.ok("project.open", json!({"path": "hud-demo"}));
    let state = |s: &mut Server| s.ok("hud.state", json!({"for": "Shooter", "profile": "sparse"}));
    // Nothing played: the score is null (not drawn) and no notice shows.
    let before = state(&mut s);
    assert_eq!(before["notices"], json!([]), "{before}");
    assert!(!drawn(&before, "text", "var.hits"), "{before}");
    // The start shows the welcome notice in the objective colour; the shots that hit the crate
    // (aimed down at it) are counted by the `count-hits` script.
    s.ok("sim.start", json!({}));
    let started = state(&mut s);
    assert_eq!(
        started["notices"][0]["text"],
        json!("Search the supply crate ahead of you.")
    );
    assert_eq!(started["notices"][0]["role"], json!("objective"));
    assert!(!drawn(&started, "text", "var.hits"), "{started}");
    s.ok(
        "sim.input",
        json!({"entity": "Shooter", "fire": true, "pitch_deg": -45}),
    );
    s.ok("sim.step", json!({"ticks": 3, "hash": false}));
    s.ok(
        "sim.input",
        json!({"entity": "Shooter", "fire": false, "pitch_deg": 0}),
    );
    s.ok("sim.step", json!({"ticks": 10, "hash": false}));
    let played = state(&mut s);
    let score = played["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == "var.hits")
        .unwrap_or_else(|| panic!("no score widget in {played}"));
    assert!(score["value"].as_f64().unwrap() >= 1.0, "{score}");
    assert_eq!(
        score["text"],
        json!(format!("HITS {}", score["value"].as_f64().unwrap() as u64))
    );
    assert!(drawn(&played, "text", "var.hits"), "{played}");
    let notices = played["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["kind"] == "notices")
        .unwrap();
    assert_eq!(notices["drawn"], json!(true), "{notices}");
    assert_eq!(
        notices["lines"][0]["text"],
        json!("Search the supply crate ahead of you.")
    );
    let params = |hud: Option<&str>, file: &str| {
        let mut p = json!({"width": 1280, "height": 720, "path": file,
                           "follow": {"entity": "Shooter", "view": "first_person"}});
        if let Some(hud) = hud {
            p["hud"] = json!(hud);
        }
        p
    };
    let plain = s.reply("view.render", params(None, "plain.png"));
    if plain["ok"] != true && !has_gpu(plain["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(plain["ok"], true, "{plain}");
    let with = s.reply("view.render", params(Some("sparse"), "with.png"));
    assert_eq!(with["ok"], true, "{with}");
    assert_eq!(with["result"]["problems"], json!([]), "{with}");
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (plain, with) = (pic("plain.png"), pic("with.png"));
    // The score at the top left and the notice at the top centre are drawn over the world.
    assert!(
        differing(&plain, &with, (20, 15, 220, 45)) > 50,
        "the score"
    );
    assert!(
        differing(&plain, &with, (300, 62, 980, 95)) > 200,
        "the notice"
    );
    // The still, for a person to look at.
    if let Some(out) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let out = PathBuf::from(out);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::copy(dir.path("with.png"), out.join("hud-scripts.png")).unwrap();
    }
    assert!(s.finish());
}

#[test]
fn view_render_draws_the_inventory_screen_over_the_picture() {
    let dir = Temp::new("inventory-screen");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start("serve", &["--automation-write-root", &root], &dir.0);
    s.ok("file.new", json!({"name": "I"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "prefab.add",
        json!({"id": "rifle_b", "name": "Rifle B", "components": [
            {"type": "item", "mass_kg": 3.1, "volume_l": 4.5, "tags": ["weapon.long"]}]}),
    );
    let container = json!({"type": "container", "slots": [
        {"name": "primary", "accepts": {"all": ["weapon.long"]}, "max_count": 1},
        {"name": "hands", "max_count": 1}]});
    s.ok(
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [{"type": "character"}, container]}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Insurgent", "at": [1.5, 0], "components": [{"type": "character"},
            {"type": "health", "max": 100, "current": 0}, container]}),
    );
    s.ok(
        "inventory.spawn",
        json!({"prefab": "rifle_b", "into": {"container": "Insurgent", "slot": "primary"}}),
    );
    s.ok("sim.start", json!({}));
    let params = |ui: bool, file: &str| {
        let mut p = json!({"width": 640, "height": 360, "path": file,
                           "follow": {"entity": "Marine", "view": "first_person"}});
        if ui {
            p["ui"] = json!("inventory");
            p["for"] = json!("Marine");
            p["other"] = json!("Insurgent");
        }
        p
    };
    let plain = s.reply("view.render", params(false, "plain.png"));
    if plain["ok"] != true && !has_gpu(plain["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(plain["ok"], true, "{plain}");
    assert!(plain["result"].get("ui").is_none(), "no screen asked");
    let with = s.reply("view.render", params(true, "with.png"));
    assert_eq!(with["ok"], true, "{with}");
    assert_eq!(with["result"]["ui"]["screen"], "inventory");
    assert_eq!(
        with["result"]["ui"]["drawn"],
        json!(1),
        "the body's rifle: {with}"
    );
    assert_eq!(with["result"]["problems"], json!([]), "{with}");
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (plain, with) = (pic("plain.png"), pic("with.png"));
    // Both panes are drawn over the picture: the left and the right half differ.
    assert!(differing(&plain, &with, (20, 40, 300, 280)) > 1000);
    assert!(differing(&plain, &with, (340, 40, 620, 280)) > 1000);
    // `for` without `ui`, and an `other` out of reach, are refused naming the parameter.
    let mut bad = params(false, "bad.png");
    bad["for"] = json!("Marine");
    let bad = s.reply("view.render", bad);
    assert_eq!(bad["ok"], false, "{bad}");
    assert!(bad["error"].as_str().unwrap().contains("`ui`"), "{bad}");
    s.ok(
        "entity.set",
        json!({"id": "Insurgent", "position": [20, 0, 0]}),
    );
    let far = s.reply("view.render", params(true, "far.png"));
    assert_eq!(far["ok"], false, "{far}");
    assert!(far["error"].as_str().unwrap().contains("`other`"), "{far}");
    assert!(s.finish());
}

#[test]
fn a_scrolled_inventory_screen_shows_the_later_rows_of_its_list() {
    let dir = Temp::new("inventory-scroll");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start("serve", &["--automation-write-root", &root], &dir.0);
    s.ok("file.new", json!({"name": "I"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "prefab.add",
        json!({"id": "radio_a", "name": "Radio A", "components": [
            {"type": "item", "mass_kg": 1.2, "volume_l": 2.0, "tags": ["radio"]}]}),
    );
    let own = json!({"type": "container", "slots": [{"name": "hands", "max_count": 1}]});
    s.ok(
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [{"type": "character"}, own]}),
    );
    // A crate with one slot that holds more than a pane's list shows.
    s.ok(
        "entity.add",
        json!({"name": "Crate", "at": [1.0, 0], "components": [
            {"type": "container", "lootable": "always", "loot_prompt": "Search",
             "slots": [{"name": "main"}]}]}),
    );
    for _ in 0..40 {
        s.ok(
            "inventory.spawn",
            json!({"prefab": "radio_a", "into": {"container": "Crate", "slot": "main"}}),
        );
    }
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 1}));
    s.ok(
        "ui.open",
        json!({"screen": "inventory", "for": "Marine", "other": "Crate"}),
    );
    let params = |file: &str| {
        json!({"width": 1280, "height": 720, "path": file, "ui": "inventory",
               "follow": {"entity": "Marine", "view": "first_person"}})
    };
    let top = s.reply("view.render", params("top.png"));
    if top["ok"] != true && !has_gpu(top["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(top["ok"], true, "{top}");
    assert_eq!(top["result"]["problems"], json!([]), "{top}");
    // Ten rows down: the other pane's list shows other rows, so its picture differs; the own
    // pane, which did not scroll, is the same.
    let scrolled = s.ok("ui.act", json!({"op": "scroll", "pane": "other", "by": 10}));
    assert_eq!(scrolled["scroll"]["other"], json!(10), "{scrolled}");
    let down = s.reply("view.render", params("down.png"));
    assert_eq!(down["ok"], true, "{down}");
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["scroll"], json!({"own": 0, "other": 10}), "{state}");
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (top, down) = (pic("top.png"), pic("down.png"));
    assert!(
        differing(&top, &down, (660, 70, 1230, 570)) > 500,
        "the other pane's list moved"
    );
    assert_eq!(
        differing(&top, &down, (40, 70, 620, 570)),
        0,
        "the own pane"
    );
    assert!(s.finish());
}

#[test]
fn a_folded_kit_on_the_inventory_screen_is_one_row_until_it_is_unfolded() {
    let dir = Temp::new("inventory-fold");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start("serve", &["--automation-write-root", &root], &dir.0);
    s.ok("file.new", json!({"name": "K"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    for prefab in [
        json!({"id": "bandage", "name": "Bandage", "components": [
            {"type": "item", "mass_kg": 0.1, "volume_l": 0.2, "tags": ["bandage"]}]}),
        // The pack shows its slot from the start (`starts_folded: false`); the kit inside it
        // starts folded, as a container inside a container does.
        json!({"id": "pack_a", "name": "Pack A", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 30.0, "tags": ["worn", "worn.back"],
             "starts_folded": false},
            {"type": "container", "slots": [{"name": "main", "max_count": 4}]}]}),
        json!({"id": "kit_a", "name": "Kit A", "components": [
            {"type": "item", "mass_kg": 0.8, "volume_l": 6.0, "tags": ["kit"]},
            {"type": "container", "slots": [{"name": "main", "max_count": 8}]}]}),
        json!({"id": "radio_a", "name": "Radio A", "components": [
            {"type": "item", "mass_kg": 1.2, "volume_l": 2.0, "tags": ["radio"]}]}),
    ] {
        s.ok("prefab.add", prefab);
    }
    s.ok(
        "entity.add",
        json!({"name": "Marine", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "slots": [
                {"name": "back", "worn": true, "accepts": {"any": ["worn.back"]}, "max_count": 1},
                {"name": "hands", "max_count": 1}]}]}),
    );
    let id = |reply: &Value| -> u64 {
        assert_eq!(reply["ok"], json!(true), "{reply}");
        reply["result"]["id"].as_u64().unwrap()
    };
    let pack = id(&s.reply(
        "inventory.spawn",
        json!({"prefab": "pack_a", "into": {"container": "Marine", "slot": "back"}}),
    ));
    let kit = id(&s.reply(
        "inventory.spawn",
        json!({"prefab": "kit_a", "into": {"container": pack, "slot": "main"}}),
    ));
    for _ in 0..7 {
        s.ok(
            "inventory.spawn",
            json!({"prefab": "bandage", "into": {"container": kit, "slot": "main"}}),
        );
    }
    // Six radios within reach on the ground: the other pane's list.
    for at in [
        [-0.3, 0.0],
        [0.3, 0.0],
        [0.0, -0.3],
        [0.0, 0.3],
        [-0.5, 0.3],
        [0.5, -0.3],
    ] {
        s.ok(
            "prefab.spawn",
            json!({"prefab": "radio_a", "at": at, "name": "Radio"}),
        );
    }
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 1}));
    s.ok("ui.open", json!({"screen": "inventory", "for": "Marine"}));
    let params = |file: &str| {
        json!({"width": 1280, "height": 720, "path": file, "ui": "inventory",
               "follow": {"entity": "Marine", "view": "first_person"}})
    };
    // Folded: the pack's row, the kit's row (one row, with its count) and the six radios.
    let folded = s.reply("view.render", params("folded.png"));
    if folded["ok"] != true && !has_gpu(folded["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(folded["ok"], json!(true), "{folded}");
    assert_eq!(folded["result"]["problems"], json!([]), "{folded}");
    assert_eq!(folded["result"]["ui"]["drawn"], json!(8), "{folded}");
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["folded"], json!([kit]), "{state}");
    // A press: the kit's slot and its seven bandages are rows under it.
    let acted = s.ok("ui.act", json!({"op": "fold", "item": kit}));
    assert_eq!(acted["sent"], json!([]), "{acted}");
    assert_eq!(acted["folded"], json!([]), "{acted}");
    let unfolded = s.reply("view.render", params("unfolded.png"));
    assert_eq!(unfolded["ok"], json!(true), "{unfolded}");
    assert_eq!(unfolded["result"]["problems"], json!([]), "{unfolded}");
    assert_eq!(unfolded["result"]["ui"]["drawn"], json!(15), "{unfolded}");
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (a, b) = (pic("folded.png"), pic("unfolded.png"));
    // The own pane's list changed under the kit's row; the ground pane did not.
    let own = differing(&a, &b, (40, 150, 620, 570));
    assert!(own > 500, "{own} pixels of the own pane differ");
    assert_eq!(
        differing(&a, &b, (660, 70, 1230, 570)),
        0,
        "the ground pane is the same"
    );
    assert!(s.finish());
    // The stills, for a person to look at: in `GAMECRAFT_OUT_DIR`, else the work's evidence
    // folder next to the checkout (outside git).
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/inv-fold-evidence"),
        PathBuf::from,
    );
    if std::fs::create_dir_all(&out).is_ok() {
        let _ = std::fs::copy(dir.path("folded.png"), out.join("inv-fold-folded.png"));
        let _ = std::fs::copy(dir.path("unfolded.png"), out.join("inv-fold-unfolded.png"));
    }
}

/// A pack lays the screen out with a tall box for a slot that holds more than the box shows
/// (2026-12-08): the box scrolls by its own list and says what it leaves out, and a stack in
/// the own pane's box splits from the count entry. The stills: `out/inv-split-evidence/`.
#[test]
fn a_slot_in_a_box_scrolls_its_own_list_and_a_stack_splits_from_the_entry() {
    let dir = Temp::new("inventory-split");
    let root = dir.0.to_str().unwrap().to_string();
    let made = run_in(
        &dir.0,
        &["project", "new", "game", "--id", "game", "--name", "Game"],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    // The layout: each pane's one slot in a box half the pane tall (nine item rows).
    std::fs::create_dir_all(dir.path("game/ui")).unwrap();
    dir.write(
        "game/ui/inventory.json",
        r#"{"gamecraft_inventory": 1, "text_size": 0.018, "panes": {
            "own": {"slot_boxes": {"pouch": [0.05, 0.02, 0.30, 0.50]}},
            "other": {"slot_boxes": {"bin": [0.05, 0.02, 0.30, 0.50]}}}}"#,
    );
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
    s.ok("project.open", json!({"path": "game"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    for prefab in [
        json!({"id": "rounds", "name": "Rounds", "components": [
            {"type": "item", "mass_kg": 0.01, "volume_l": 0.001, "tags": ["ammo"],
             "stack_max": 60}]}),
        json!({"id": "bolt", "name": "Bolt", "components": [
            {"type": "item", "mass_kg": 1.0, "volume_l": 1.0, "tags": ["thing"]}]}),
        json!({"id": "nut", "name": "Nut", "components": [
            {"type": "item", "mass_kg": 0.05, "volume_l": 0.01, "tags": ["thing"]}]}),
    ] {
        s.ok("prefab.add", prefab);
    }
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [{"type": "character"},
            {"type": "container", "slots": [
                {"name": "pouch", "max_count": 200}, {"name": "hands", "max_count": 1}]}]}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Crate", "at": [1, 0], "components": [
            {"type": "container", "lootable": "always", "slots": [{"name": "bin"}]}]}),
    );
    // Fifteen bolts and then fifteen nuts, so that a scrolled box shows other rows.
    for prefab in ["bolt", "nut"] {
        for _ in 0..15 {
            s.ok(
                "inventory.spawn",
                json!({"prefab": prefab, "into": {"container": "Crate", "slot": "bin"}}),
            );
        }
    }
    let rounds = s.ok(
        "inventory.spawn",
        json!({"prefab": "rounds", "count": 60,
               "into": {"container": "Scout", "slot": "pouch"}}),
    )["id"]
        .as_u64()
        .unwrap();
    // A document, not a playing world: the split is the game master's hand and lands at once,
    // so every still shows the same scene behind the screen.
    s.ok(
        "ui.open",
        json!({"screen": "inventory", "for": "Scout", "other": "Crate"}),
    );
    let params = |file: &str| {
        json!({"width": 1280, "height": 720, "path": file, "ui": "inventory",
               "follow": {"entity": "Scout", "view": "first_person"}})
    };
    let window = |state: &Value, pane: &str| state["panes"][pane]["slots"][0]["window"].clone();
    // A warm-up picture first: the first picture a renderer drew once differed from every
    // later one, so it is no reference.
    let warm = s.reply("view.render", params("warm.png"));
    if warm["ok"] != true && !has_gpu(warm["error"].as_str().unwrap_or("")) {
        s.finish();
        return;
    }
    // The top of the box: nine bolts of the thirty, a sign below it for the other 21.
    let top = s.reply("view.render", params("box-top.png"));
    assert_eq!(top["ok"], json!(true), "{top}");
    assert_eq!(top["result"]["problems"], json!([]), "{top}");
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["layout"], json!(true), "{state}");
    assert_eq!(
        window(&state, "other"),
        json!({"first": 0, "total": 30, "fits": 9}),
        "{state}"
    );
    assert_eq!(
        window(&state, "own"),
        json!({"first": 0, "total": 1, "fits": 9}),
        "{state}"
    );
    // Eleven down: the box's own list moved (four bolts and five nuts), with a sign above
    // and below; the own pane and the pane's own scroll did not.
    let acted = s.ok(
        "ui.act",
        json!({"op": "scroll", "pane": "other", "slot": "bin", "by": 11}),
    );
    assert_eq!(
        acted["window"],
        json!({"pane": "other", "slot": "bin", "first": 11, "total": 30, "fits": 9}),
        "{acted}"
    );
    let scrolled = s.reply("view.render", params("box-scrolled.png"));
    assert_eq!(scrolled["ok"], json!(true), "{scrolled}");
    // The stack in the own pane's box: a press opens the count entry at half of it.
    let acted = s.ok("ui.act", json!({"op": "split", "item": rounds}));
    assert_eq!(acted["sent"], json!([]), "{acted}");
    assert_eq!(
        acted["split"],
        json!({"item": rounds, "count": 30, "of": 60}),
        "{acted}"
    );
    s.ok("ui.act", json!({"op": "split_count", "by": 5}));
    let entry = s.reply("view.render", params("split-entry.png"));
    assert_eq!(entry["ok"], json!(true), "{entry}");
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["split"]["count"], json!(35), "{state}");
    // The second press makes the split: the command is sent, and lands at once.
    let acted = s.ok("ui.act", json!({"op": "split", "item": rounds}));
    assert_eq!(
        acted["sent"][0]["command"],
        json!("inventory.move"),
        "{acted}"
    );
    assert_eq!(acted["sent"][0]["params"]["count"], json!(35), "{acted}");
    assert_eq!(acted["sent"][0]["ok"], json!(true), "{acted}");
    let state = s.ok("ui.state", json!({}));
    let counts: Vec<u64> = state["panes"]["own"]["slots"][0]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["count"].as_u64().unwrap())
        .collect();
    assert_eq!(counts, vec![25, 35], "{state}");
    assert!(state["split"].is_null(), "{state}");
    let done = s.reply("view.render", params("split-done.png"));
    assert_eq!(done["ok"], json!(true), "{done}");
    assert_eq!(done["result"]["problems"], json!([]), "{done}");
    assert!(s.finish());

    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (top, scrolled, entry, done) = (
        pic("box-top.png"),
        pic("box-scrolled.png"),
        pic("split-entry.png"),
        pic("split-done.png"),
    );
    // What changed, changed much; what did not, stayed the same picture to within a tenth
    // of it. The other pane's box and its signs: five rows of nuts where bolts were.
    let other = differing(&top, &scrolled, (665, 60, 870, 345));
    assert!(other > 300, "{other} pixels of the box differ");
    let own = differing(&top, &scrolled, (40, 40, 630, 580));
    assert!(own * 10 <= other, "the own pane: {own} pixels");
    let rest = differing(&top, &scrolled, (870, 40, 1240, 580));
    assert!(rest * 10 <= other, "the rest of the pane: {rest} pixels");
    // The count entry is a line under the panes: the band changed, the panes did not.
    let band = differing(&scrolled, &entry, (40, 580, 1240, 660));
    assert!(band > 200, "{band} pixels of the entry line differ");
    let panes = differing(&scrolled, &entry, (40, 40, 1240, 578));
    assert!(panes * 10 <= band, "the panes: {panes} pixels");
    // After the split the stack is two rows in its box, and the entry is gone.
    let own = differing(&entry, &done, (40, 60, 250, 345));
    assert!(own > 100, "{own} pixels of the own box differ");
    let closed = differing(&entry, &done, (40, 580, 1240, 660));
    assert!(closed > 100, "the entry closed: {closed} pixels");
    let list = differing(&entry, &done, (250, 40, 630, 580));
    assert!(list * 10 <= own, "the rest of the own pane: {list} pixels");
    let other = differing(&entry, &done, (660, 40, 1240, 580));
    assert!(other * 10 <= own, "the other pane: {other} pixels");
    // The stills, for a person to look at: in `GAMECRAFT_OUT_DIR`, else the work's evidence
    // folder next to the checkout (outside git).
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/inv-split-evidence"),
        PathBuf::from,
    );
    if std::fs::create_dir_all(&out).is_ok() {
        for (from, to) in [
            ("box-top.png", "inv-split-box-top.png"),
            ("box-scrolled.png", "inv-split-box-scrolled.png"),
            ("split-entry.png", "inv-split-entry.png"),
            ("split-done.png", "inv-split-done.png"),
        ] {
            let _ = std::fs::copy(dir.path(from), out.join(to));
        }
    }
}

#[test]
fn view_render_uses_the_world_camera_and_an_override() {
    let dir = Temp::new("camera-override");
    let root = dir.0.to_str().unwrap();
    let mut server = Server::start("serve", &["--automation-write-root", root], &dir.0);
    server.ok("file.new", json!({"name": "Camera"}));
    let settings = json!({
        "mode": "fixed", "projection": "orthographic", "height_m": 12,
        "position": [0, 20, 0], "look_at": [0, 0, 0]
    });
    let configured = server.ok("camera.set", settings)["camera"].clone();
    let picture = server.reply(
        "view.render",
        json!({
            "width": 64, "height": 64, "path": "world.png"
        }),
    );
    if picture["ok"] != true && !has_gpu(picture["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(picture["ok"], true, "{picture}");
    assert_eq!(picture["result"]["camera"]["settings"], configured);
    assert_eq!(
        picture["result"]["camera"]["position"],
        json!([0.0, 20.0, 0.0])
    );
    let override_camera = server.ok(
        "view.render",
        json!({
            "width": 64, "height": 64, "path": "override.png",
            "camera": {"mode": "fixed", "position": [0, 3, 10], "look_at": [0, 0, 0]}
        }),
    );
    assert_eq!(
        override_camera["camera"]["position"],
        json!([0.0, 3.0, 10.0])
    );
    assert_eq!(server.ok("camera.get", json!({}))["camera"], configured);
    assert!(server.finish());
}

#[test]
fn view_render_uses_the_world_fov_for_a_player_camera_without_its_own_fov() {
    let dir = Temp::new("camera-fov");
    let root = dir.0.to_str().unwrap();
    let mut server = Server::start("serve", &["--automation-write-root", root], &dir.0);
    server.ok("file.new", json!({"name": "Camera FOV"}));
    server.ok(
        "entity.add",
        json!({"name": "Scout", "position": [0, 0, 0], "components": [{"type": "character"}]}),
    );
    server.ok("view.set", json!({"fov_y_deg": 90}));
    server.ok("camera.set", json!({"mode": "third_person"}));
    let picture = server.reply(
        "view.render",
        json!({"width": 64, "height": 64, "path": "world.png"}),
    );
    if picture["ok"] != true && !has_gpu(picture["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(picture["ok"], true, "{picture}");
    assert_eq!(picture["result"]["camera"]["fov_y_deg"], json!(90.0));
    let explicit = server.ok(
        "view.render",
        json!({
            "width": 64, "height": 64, "path": "explicit.png",
            "camera": {"position": [0, 3, 10], "target": [0, 0, 0], "fov_y_deg": 42}
        }),
    );
    assert_eq!(explicit["camera"]["fov_y_deg"], json!(42.0));
    assert!(server.finish());
}

/// A frame of `attachment.posed` as numbers: `[position, rotation]`, of a socket's `rest` or
/// `posed`, or of the weapon.
fn frame_of(socket: &Value, which: &str) -> ([f64; 3], [f64; 4]) {
    frame_at(&socket[which])
}

/// The frame at `at`: `{position, rotation}` as numbers.
fn frame_at(at: &Value) -> ([f64; 3], [f64; 4]) {
    (
        [
            at["position"][0].as_f64().unwrap(),
            at["position"][1].as_f64().unwrap(),
            at["position"][2].as_f64().unwrap(),
        ],
        [
            at["rotation"][0].as_f64().unwrap(),
            at["rotation"][1].as_f64().unwrap(),
            at["rotation"][2].as_f64().unwrap(),
            at["rotation"][3].as_f64().unwrap(),
        ],
    )
}

/// `frame` turned about the world's Y axis by `yaw_deg`, counter-clockwise seen from above.
fn turned((position, rotation): ([f64; 3], [f64; 4]), yaw_deg: f64) -> ([f64; 3], [f64; 4]) {
    // The turn, about Y, as the engine makes it: its quaternion turns the frame's rotation,
    // its vectors its position.
    let turn = gamecraft_math::Orientation::yaw(yaw_deg);
    let q = turn.quaternion();
    let r = glam::DQuat::from_xyzw(rotation[0], rotation[1], rotation[2], rotation[3]);
    let r = q * r;
    (turn.turn(position), [r.x, r.y, r.z, r.w])
}

/// How far two frames are apart: the largest difference of their numbers.
fn apart(a: ([f64; 3], [f64; 4]), b: ([f64; 3], [f64; 4])) -> f64 {
    a.0.iter()
        .chain(&a.1)
        .zip(b.0.iter().chain(&b.1))
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

/// `attachment.posed` says where the sockets of a character's model are as a picture would
/// pose them now: the right hand is elsewhere low ready than aimed, its rest frame is the
/// document's and does not move, the weapon's frame is given too, and a character turned by
/// its input has its sockets turned with it. Without a renderer the command says so.
#[test]
fn attachment_posed_says_where_the_hand_is_low_ready_aimed_and_turned() {
    let dir = Temp::new("attachment-posed");
    let root = dir.0.display().to_string();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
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
    s.ok("file.new", json!({"name": "Range"}));
    s.ok(
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    std::fs::create_dir_all(dir.path("downloads")).unwrap();
    for file in ["mannequin.glb", "example-weapon.glb"] {
        let from = if file == "mannequin.glb" {
            repo.join("examples/characters")
        } else {
            repo.join("examples/models")
        }
        .join(file);
        std::fs::copy(&from, dir.path("downloads").join(file)).unwrap();
        s.ok(
            "asset.import",
            json!({"file": format!("downloads/{file}"), "to": file, "license": "CC0-1.0",
                   "author": "GameCraft", "source_url": "https://example.org/", "title": file}),
        );
    }
    s.ok(
        "entity.add",
        json!({"name": "Gunner", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "model", "asset": "mannequin.glb"},
            {"type": "weapons", "slots": [{"name": "rifle", "launcher": {}, "model": "example-weapon.glb",
                                           "held_socket": "hand_r", "stowed_socket": "back"}]}
        ]}),
    );
    let ask = json!({"entity": "Gunner", "sockets": ["hand_r", "head"]});
    let reply = s.reply("attachment.posed", ask.clone());
    if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(reply["ok"], true, "{reply}");
    // Nothing plays: the body stands in its stance as a picture of the document draws it, its
    // hand on the weapon it holds at the low ready (not at the bind pose the document's rest
    // frame describes), and the weapon's frame is given.
    let still = reply["result"].clone();
    assert_eq!(still["playing"], json!(false));
    assert_eq!(still["tick"], json!(0));
    assert!(still["weapon"].is_object(), "{still}");
    let low_ready = frame_at(&still["weapon"]);
    let rest = frame_of(&still["sockets"]["hand_r"], "rest");
    assert_eq!(still["sockets"]["hand_r"]["joint"], json!("hand_r"));
    let still_hand = frame_of(&still["sockets"]["hand_r"], "posed");
    println!("hand_r still {still_hand:?}, rest {rest:?}");
    assert!(
        apart(still_hand, rest) > 0.05,
        "the stance is the bind pose: {still_hand:?} against {rest:?}"
    );
    // The hand is on the weapon it holds.
    let grip = (
        still_hand.0[0] - low_ready.0[0],
        still_hand.0[1] - low_ready.0[1],
        still_hand.0[2] - low_ready.0[2],
    );
    let reach = (grip.0 * grip.0 + grip.1 * grip.1 + grip.2 * grip.2).sqrt();
    println!("hand_r to the weapon at rest: {reach:.3} m");
    assert!(reach < 0.15, "the hand is {reach} m from its weapon");
    // Low ready, then aimed: the hand moves, the document does not.
    s.ok("sim.start", json!({}));
    s.ok("sim.input", json!({"entity": "Gunner", "aiming": false}));
    s.ok("sim.step", json!({"ticks": 40}));
    let low = s.ok("attachment.posed", ask.clone());
    s.ok("sim.input", json!({"entity": "Gunner", "aiming": true}));
    s.ok("sim.step", json!({"ticks": 40}));
    let aimed = s.ok("attachment.posed", ask.clone());
    assert_eq!(low["playing"], json!(true));
    assert!(low["tick"].as_u64().unwrap() >= 40);
    let low_hand = frame_of(&low["sockets"]["hand_r"], "posed");
    let aimed_hand = frame_of(&aimed["sockets"]["hand_r"], "posed");
    println!("hand_r low ready {low_hand:?}, aimed {aimed_hand:?}");
    assert!(apart(low_hand, aimed_hand) > 0.02, "the hand does not move");
    assert_eq!(frame_of(&low["sockets"]["hand_r"], "rest"), rest);
    assert_eq!(frame_of(&aimed["sockets"]["hand_r"], "rest"), rest);
    // The weapon at the low ready is where it was at rest; aimed, it is at the eye.
    let aimed_weapon = frame_at(&aimed["weapon"]);
    // (up to the idle's sway while the simulation plays)
    let low_weapon = frame_at(&low["weapon"]);
    println!("weapon at the low ready {low_weapon:?}, at rest {low_ready:?}");
    assert!(
        apart(low_weapon, low_ready) < 0.02,
        "the low ready moved: {low_weapon:?} against {low_ready:?}"
    );
    assert!(
        apart(aimed_weapon, low_ready) > 0.02,
        "the weapon does not aim: {aimed_weapon:?}"
    );
    // Turned by its input: every socket and the weapon turn with the body about its place.
    s.ok(
        "sim.input",
        json!({"entity": "Gunner", "aiming": true, "yaw_deg": 90}),
    );
    s.ok("sim.step", json!({"ticks": 40}));
    let turned_reply = s.ok("attachment.posed", ask.clone());
    let turned_frame = turned(frame_of(&aimed["sockets"]["hand_r"], "posed"), 90.0);
    let got = frame_of(&turned_reply["sockets"]["hand_r"], "posed");
    println!("hand_r turned {got:?}, expected {turned_frame:?}");
    assert!(
        apart(got, turned_frame) < 0.01,
        "{got:?} against {turned_frame:?}"
    );
    // The rest frame turns with the entity: the document's, turned, is the document's still.
    let turned_rest = frame_of(&turned_reply["sockets"]["hand_r"], "rest");
    assert!(
        apart(turned_rest, turned(rest, 90.0)) < 1e-9,
        "{turned_rest:?}"
    );
    // A socket the model does not have is refused, naming the ones it has.
    let bad = s.reply(
        "attachment.posed",
        json!({"entity": "Gunner", "sockets": ["hand_x"]}),
    );
    assert_eq!(bad["ok"], json!(false), "{bad}");
    let error = bad["error"].as_str().unwrap();
    assert!(
        error.contains("attachment.posed")
            && error.contains("`hand_x`")
            && error.contains("`hand_r`"),
        "{error}"
    );
    // A body that is no model of the canonical skeleton: its sockets have their rest frames.
    s.ok(
        "entity.add",
        json!({"name": "Crate", "at": [3, 0], "components": [{"type": "model", "asset": "example-weapon.glb"}]}),
    );
    let crate_reply = s.ok("attachment.posed", json!({"entity": "Crate"}));
    assert!(crate_reply["weapon"].is_null());
    for (name, socket) in crate_reply["sockets"].as_object().unwrap() {
        assert_eq!(socket["posed"], socket["rest"], "{name}");
    }
    // A body that has fallen: its head is at the head end of the box the simulation laid, its
    // hips by the middle (until 2026-12-31 every socket was half the box's length towards the
    // feet, the head at the hips).
    s.ok(
        "entity.add",
        json!({"name": "Faller", "at": [-4, 0], "components": [
            {"type": "character", "collapse": {}},
            {"type": "health", "max": 100, "current": 100},
            {"type": "model", "asset": "mannequin.glb"}]}),
    );
    s.ok("sim.step", json!({"ticks": 1}));
    s.ok(
        "entity.set_component",
        json!({"id": "Faller", "component": {"type": "health", "max": 100, "current": 0}}),
    );
    s.ok("sim.step", json!({"ticks": 150}));
    let fallen = s.ok("collapse.inspect", json!({"entity": "Faller"}))["fallen"].clone();
    let numbers = |at: &Value| -> Vec<f64> {
        at.as_array()
            .unwrap_or_else(|| panic!("{fallen}"))
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect()
    };
    let (middle, turn, size) = (
        glam::DVec3::from_slice(&numbers(&fallen["at"])),
        glam::DQuat::from_slice(&numbers(&fallen["rotation"])),
        numbers(&fallen["size"]),
    );
    let posed = s.ok(
        "attachment.posed",
        json!({"entity": "Faller", "sockets": ["head", "hip_l"]}),
    );
    let along = |name: &str| {
        let (at, _) = frame_of(&posed["sockets"][name], "posed");
        (turn.inverse() * (glam::DVec3::from_array(at) - middle)).y
    };
    let (head, hip) = (along("head"), along("hip_l"));
    println!("fallen: the head {head:.3} m, the hip {hip:.3} m along a box of {size:?}");
    assert!(
        head > 0.3 * size[1] && head < 0.5 * size[1] + 0.1,
        "the head is {head} m from the middle of its box of {size:?}"
    );
    assert!(
        hip.abs() < 0.2 * size[1],
        "the hip is {hip} m from the middle of its box of {size:?}"
    );
    assert!(s.finish());
}

/// A rigid helmet as a glTF file: one dark box 26 cm wide, 22 cm high and 25 cm deep, whose
/// origin is the crown of the head, where the mannequin's `socket_head` is: the box ends 6 cm
/// under the crown and stands 16 cm over it, so that it covers the top of the skull.
fn helmet_glb() -> Vec<u8> {
    let (min, max) = ([-0.13, -0.06, -0.17], [0.13, 0.16, 0.08]);
    // The six faces, each four corners counter-clockwise seen from outside, and their normals.
    let (x0, y0, z0) = (min[0], min[1], min[2]);
    let (x1, y1, z1) = (max[0], max[1], max[2]);
    let faces: [([[f64; 3]; 4], [f64; 3]); 6] = [
        (
            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
            [0.0, 0.0, 1.0],
        ),
        (
            [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
            [0.0, 0.0, -1.0],
        ),
        (
            [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
            [1.0, 0.0, 0.0],
        ),
        (
            [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
            [-1.0, 0.0, 0.0],
        ),
        (
            [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
            [0.0, 1.0, 0.0],
        ),
        (
            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
            [0.0, -1.0, 0.0],
        ),
    ];
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for (corners, normal) in faces {
        let base = (positions.len() / 3) as u16;
        for c in corners {
            positions.extend_from_slice(&c.map(|v| v as f32));
        }
        for _ in 0..4 {
            normals.extend_from_slice(&normal.map(|v| v as f32));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let mut bin = Vec::new();
    fn view(bin: &mut Vec<u8>, bytes: &[u8]) -> Value {
        let at = bin.len();
        bin.extend_from_slice(bytes);
        json!({"buffer": 0, "byteOffset": at, "byteLength": bytes.len()})
    }
    let f32s = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>();
    let u16s = |v: &[u16]| v.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>();
    let buffer_views = [
        view(&mut bin, &f32s(&positions)),
        view(&mut bin, &f32s(&normals)),
        view(&mut bin, &u16s(&indices)),
    ];
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "helmet", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2,
                                    "material": 0}]}],
        "materials": [{"name": "helmet", "pbrMetallicRoughness": {
            "baseColorFactor": [0.1, 0.1, 0.1, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": buffer_views,
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": positions.len() / 3, "type": "VEC3",
             "min": min, "max": max},
            {"bufferView": 1, "componentType": 5126, "count": normals.len() / 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": indices.len(), "type": "SCALAR"},
        ],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A look the soldier is given through its input: aiming, where it aims (`pitch_deg`) and
/// where its head looks (`head_pitch_deg`), the same degrees up or down, in a stance (`None`
/// stands).
struct Look {
    name: &'static str,
    stance: Option<&'static str>,
    pitch_deg: f64,
}

const LOOKS: [Look; 4] = [
    Look {
        name: "aimed--45",
        stance: None,
        pitch_deg: -45.0,
    },
    Look {
        name: "aimed-0",
        stance: None,
        pitch_deg: 0.0,
    },
    Look {
        name: "aimed-45",
        stance: None,
        pitch_deg: 45.0,
    },
    Look {
        name: "crouched-aimed--45",
        stance: Some("crouch"),
        pitch_deg: -45.0,
    },
];

/// Views of the head: from its right side, and from its front right (the soldier faces -Z).
const VIEWS: [(&str, [f64; 3]); 2] = [("side", [2.2, 0.1, 0.0]), ("front34", [1.6, 0.25, -1.6])];

/// The width and height of the evidence pictures.
const SHOT: (usize, usize) = (1280, 720);

/// The project of the helmet's tests in `dir`, open in `s`: a flat terrain 64 m across and the
/// mannequin at the origin with the example weapon in its right hand, dressed in `wears`
/// (`model.wears`). The mannequin and the weapon are the repository's examples; the helmet is
/// made here.
fn dressed(dir: &Temp, s: &mut Server, wears: Value) {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    s.ok("file.new", json!({"name": "Range"}));
    s.ok(
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    std::fs::create_dir_all(dir.path("downloads")).unwrap();
    for (file, from) in [
        ("mannequin.glb", repo.join("examples/characters")),
        ("example-weapon.glb", repo.join("examples/models")),
    ] {
        std::fs::copy(from.join(file), dir.path("downloads").join(file)).unwrap();
        s.ok(
            "asset.import",
            json!({"file": format!("downloads/{file}"), "to": file, "license": "CC0-1.0",
                   "author": "GameCraft", "source_url": "https://example.org/", "title": file}),
        );
    }
    std::fs::write(dir.path("downloads/helmet.glb"), helmet_glb()).unwrap();
    s.ok(
        "asset.import",
        json!({"file": "downloads/helmet.glb", "to": "helmet.glb", "license": "CC0-1.0",
               "author": "GameCraft", "source_url": "https://example.org/", "title": "helmet.glb"}),
    );
    let mut model = json!({"type": "model", "asset": "mannequin.glb"});
    if !wears.as_array().unwrap().is_empty() {
        model["wears"] = wears;
    }
    s.ok(
        "entity.add",
        json!({"name": "Gunner", "at": [0, 0], "components": [
            {"type": "character"},
            model,
            {"type": "weapons", "slots": [{"name": "rifle", "launcher": {}, "model": "example-weapon.glb",
                                           "held_socket": "hand_r", "stowed_socket": "back"}]}
        ]}),
    );
}

/// A server on the dressed soldier, with the automation roots in `dir`; `None` without a GPU
/// adapter here (the server is finished then).
fn dressed_server(tag: &str, wears: Value) -> Option<(Temp, Server)> {
    let dir = Temp::new(tag);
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
    dressed(&dir, &mut s, wears);
    if !draws(&mut s, "Gunner") {
        assert!(s.finish());
        return None;
    }
    Some((dir, s))
}

/// Whether this machine draws, as `attachment.posed` says: it needs the renderer as a picture
/// does, and draws nothing (a picture of 64 x 64 was drawn for this alone until 2026-12-07,
/// and the fixed cost of a picture on a software adapter is seconds). `false` only without an
/// adapter: the server is the caller's to finish then.
fn draws(s: &mut Server, entity: &str) -> bool {
    let reply = s.reply("attachment.posed", json!({"entity": entity}));
    if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
        return false;
    }
    assert_eq!(reply["ok"], true, "{reply}");
    true
}

/// The clock of the renderer run to the simulation's now without drawing, as a picture after
/// a step ran it until 2026-12-07 (`attachment.posed` poses the soldier as a picture would,
/// which moves the clips): the clips fade in and the poses settle.
fn settle(s: &mut Server, entity: &str) {
    s.ok("attachment.posed", json!({"entity": entity}));
}

/// Where `p` lands in a picture of `camera` (its position and its target): (x, y) in pixels
/// of the [`SHOT`] size, and its distance to the eye. The field of view is the vertical one.
fn pixel(camera: &Value, p: [f64; 3]) -> (f64, f64, f64) {
    let at = |k: &str| {
        let v = &camera[k];
        [
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        ]
    };
    let (eye, target) = (at("position"), at("target"));
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let forward = sub(target, eye);
    let forward = forward.map(|v| v / dot(forward, forward).sqrt());
    let right = cross(forward, [0.0, 1.0, 0.0]);
    let right = right.map(|v| v / dot(right, right).sqrt());
    let up = cross(right, forward);
    let d = sub(p, eye);
    let (x, y, z) = (dot(d, right), dot(d, up), dot(d, forward));
    let f =
        (SHOT.1 as f64) / 2.0 / (camera["fov_y_deg"].as_f64().unwrap().to_radians() / 2.0).ptan();
    (
        SHOT.0 as f64 / 2.0 + f * x / z,
        SHOT.1 as f64 / 2.0 - f * y / z,
        z,
    )
}

/// How many pixels of `a` differ from `b` by more than a little inside the square of
/// half-width `half` round (`cx`, `cy`), and how many the square has.
fn changed(
    a: &(u32, u32, Vec<u8>),
    b: &(u32, u32, Vec<u8>),
    cx: f64,
    cy: f64,
    half: f64,
) -> (usize, usize) {
    let (w, h) = (a.0 as i64, a.1 as i64);
    let side = half.round() as i64;
    let (cx, cy) = (cx as i64, cy as i64);
    let (mut found, mut window) = (0, 0);
    for y in (cy - side).max(0)..=(cy + side).min(h - 1) {
        for x in (cx - side).max(0)..=(cx + side).min(w - 1) {
            let i = ((y * w + x) * 4) as usize;
            window += 1;
            if a.2[i..i + 4]
                .iter()
                .zip(&b.2[i..i + 4])
                .any(|(p, q)| p.abs_diff(*q) > 8)
            {
                found += 1;
            }
        }
    }
    (found, window)
}

/// A picture of a look with the camera it was taken by.
type Shot = (Value, (u32, u32, Vec<u8>));

/// One look as the soldier was put through it: where `attachment.posed` says its `head` socket
/// is (posed, and at rest), the pitch of its head as the simulation reports it, the names of
/// its two pictures and the pictures.
type Looked = ([f64; 3], [f64; 3], f64, Vec<String>, Vec<Shot>);

/// The soldier through its input for each look ([`Looked`]): a step with the renderer's clock
/// run until its body is where the input asks (a stance and a raise are met over time, as the
/// window's frames pass), then where `attachment.posed` says its `head` socket is, and two pictures
/// round it from [`VIEWS`], written as `<prefix>-<look>-<view>.png`; per look, in
/// [`LOOKS`]' order.
fn looked(s: &mut Server, dir: &Temp, prefix: &str) -> Vec<Looked> {
    s.ok("sim.start", json!({}));
    let mut out = Vec::new();
    for look in LOOKS {
        let mut files = Vec::new();
        let mut input = json!({"entity": "Gunner", "aiming": true, "pitch_deg": look.pitch_deg,
                               "head_pitch_deg": look.pitch_deg});
        if let Some(stance) = look.stance {
            input["stance"] = json!(stance);
        }
        s.ok("sim.input", input);
        // The body goes to its stance and its weapon comes up over time as the renderer's
        // clock runs: a second of play with the clock run every sixth, as the window draws
        // frames, before the pictures kept.
        for _ in 0..6 {
            s.ok("sim.step", json!({"ticks": 10}));
            settle(s, "Gunner");
        }
        let step = s.ok("sim.step", json!({"ticks": 40}));
        let state = s.ok("sim.state", json!({"for": "Gunner"}));
        let character = &state["characters"][0];
        println!(
            "after the step: stance {}, height {}, eye {:?}, head pitch {}; the step said {}",
            character["stance"],
            character["stance_height"],
            character["eye"],
            character["head_pitch_deg"],
            step["characters"][0]["stance"]
        );
        let pitch = character["head_pitch_deg"].as_f64().unwrap_or(f64::NAN);
        assert!(
            (pitch - look.pitch_deg).abs() < 1.0,
            "the head does not look {} degrees: {pitch}",
            look.pitch_deg
        );
        let height = character["stance_height"].as_f64().unwrap_or(f64::NAN);
        let want_height = look.stance.map_or(1.0, |_| 0.5);
        assert!(
            (height - want_height).abs() < 0.01,
            "the stance is not {:?}: {height}",
            look.stance
        );
        let posed = s.ok(
            "attachment.posed",
            json!({"entity": "Gunner", "sockets": ["head"]}),
        );
        let socket = &posed["sockets"]["head"];
        let place = |which: &str| {
            let v = &socket[which]["position"];
            [
                v[0].as_f64().unwrap(),
                v[1].as_f64().unwrap(),
                v[2].as_f64().unwrap(),
            ]
        };
        let (now, rest) = (place("posed"), place("rest"));
        let mut shots = Vec::new();
        files.clear();
        for (view, offset) in VIEWS {
            let target = [now[0], now[1] - 0.08, now[2] - 0.014];
            let camera = json!({
                "position": [now[0] + offset[0], now[1] - 0.08 + offset[1], now[2] - 0.014 + offset[2]],
                "target": target,
                "fov_y_deg": 38.0,
            });
            let name = format!("{prefix}-{}-{view}.png", look.name);
            let picture = s.ok(
                "view.render",
                json!({"width": SHOT.0, "height": SHOT.1, "path": name.clone(),
                       "camera": camera.clone()}),
            );
            assert_eq!(picture["width"].as_u64(), Some(SHOT.0 as u64), "{picture}");
            let rgba = decode_rgba(&std::fs::read(dir.path(&name)).unwrap());
            shots.push((camera, rgba));
            files.push(name);
        }
        println!(
            "{}: head_pitch_deg {pitch:.1}, socket_head posed at {now:?} (rest {rest:?})",
            look.name
        );
        out.push((now, rest, pitch, files, shots));
    }
    out
}

/// The window's half-width in pixels for `metres` at the distance `z` in the pictures of
/// [`VIEWS`] (a vertical field of view of 38 degrees).
fn half_px(metres: f64, z: f64) -> f64 {
    metres / (z * (19.0f64).to_radians().ptan()) * SHOT.1 as f64 / 2.0
}

/// A helmet worn through `model.wears` stays on the head through the simulation: aimed with
/// the look 45 degrees down, level and 45 degrees up, and crouched aiming 45 degrees down,
/// what the picture changes round `socket_head` as `attachment.posed` gives it is the helmet,
/// and nothing of it is drawn where the head at rest has the socket. The pictures are kept as
/// `out/helmet-evidence/cli-helmet-*.png` at the workspace root.
#[test]
fn a_worn_helmet_stays_on_the_head_through_an_aim_and_a_look() {
    let Some((dir, mut with)) = dressed_server(
        "worn-helmet",
        json!([{"mesh": "helmet.glb", "id": "helmet", "slot": "helmet", "mount": "socket_head"}]),
    ) else {
        return;
    };
    let worn = looked(&mut with, &dir, "cli-helmet");
    assert!(with.finish());
    let Some((bare_dir, mut without)) = dressed_server("worn-bare", json!([])) else {
        return;
    };
    let bare = looked(&mut without, &bare_dir, "cli-helmet-bare");
    assert!(without.finish());
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/helmet-evidence");
    std::fs::create_dir_all(&out).unwrap();
    for (k, ((now, rest, pitch, files, shots), (bare_now, _, _, bare_files, bare_shots))) in
        worn.into_iter().zip(bare).enumerate()
    {
        assert!(
            (now[0] - bare_now[0]).abs() < 0.01
                && (now[1] - bare_now[1]).abs() < 0.01
                && (now[2] - bare_now[2]).abs() < 0.01,
            "the helmet moves the pose: {now:?} against {bare_now:?}"
        );
        for (i, ((camera, still), (_, plain))) in shots.iter().zip(bare_shots).enumerate() {
            let (view, _) = VIEWS[i];
            let file = &files[i];
            let bare_file = &bare_files[i];
            let _ = std::fs::copy(dir.path(file), out.join(file));
            let _ = std::fs::copy(bare_dir.path(bare_file), out.join(bare_file));
            let (cx, cy, z) = pixel(camera, now);
            let (found, window) = changed(still, &plain, cx, cy, half_px(0.32, z));
            let (rx, ry, rz) = pixel(camera, rest);
            let away = (rest[0] - now[0])
                .phypot(rest[1] - now[1])
                .phypot(rest[2] - now[2]);
            let (mut stray, mut stray_window) = (0, 1);
            if away > 0.4 {
                (stray, stray_window) = changed(still, &plain, rx, ry, half_px(0.2, rz));
            }
            println!(
                "{} {view}: the helmet changes {found} of {window} pixels round the socket on \
                 the posed head and {stray} of {stray_window} round its rest place ({} m away; \
                 the head pitched {pitch:.0} degrees)",
                LOOKS[k].name, away
            );
            assert!(
                found * 20 > window,
                "{} {view}: only {found} of {window} pixels round socket_head on the posed head \
                 ({cx:.0}, {cy:.0}) changed with the helmet, the head pitched {pitch:.0} degrees",
                LOOKS[k].name
            );
            assert!(
                stray_window == 0 || stray * 50 < stray_window,
                "{} {view}: something of the helmet is drawn where the head at rest has the \
                 socket ({rx:.0}, {ry:.0}): {stray} of {stray_window} pixels",
                LOOKS[k].name
            );
        }
    }
}

/// One walk as the soldier was put through it: where `attachment.posed` says its `head` socket
/// is (posed, and at rest), how fast it goes, and its pictures with the cameras they were taken
/// by, written as `<prefix>-<view>.png`.
type Walked = ([f64; 3], [f64; 3], f64, Vec<String>, Vec<Shot>);

/// The soldier walks ([`Walked`]): a second of play with the renderer's clock run every
/// sixth, as the window draws frames, one more step to tick 84, then where `attachment.posed`
/// says its `head` socket is, and two pictures a camera that is not its eye takes: a
/// third-person `follow` three metres behind it, and one by its place, from its front right.
/// At tick 84 the stride has the head at its lowest, 8 cm under its rest place, so a helmet on
/// the one is told from a helmet on the other. (At tick 70, where this measured while the gait
/// still ran by the pictures and so began late, the head is at its highest, 3.5 cm under it.)
fn walked(s: &mut Server, dir: &Temp, prefix: &str) -> Walked {
    s.ok("sim.start", json!({}));
    s.ok("sim.input", json!({"entity": "Gunner", "forward": 1}));
    for _ in 0..6 {
        s.ok("sim.step", json!({"ticks": 10}));
        settle(s, "Gunner");
    }
    s.ok("sim.step", json!({"ticks": 24}));
    let state = s.ok("sim.state", json!({"for": "Gunner"}));
    let character = &state["characters"][0];
    let (vx, vz) = (
        character["velocity"][0].as_f64().unwrap_or(0.0),
        character["velocity"][2].as_f64().unwrap_or(0.0),
    );
    let speed = (vx * vx + vz * vz).sqrt();
    let posed = s.ok(
        "attachment.posed",
        json!({"entity": "Gunner", "sockets": ["head"]}),
    );
    let socket = &posed["sockets"]["head"];
    let place = |which: &str| {
        let v = &socket[which]["position"];
        [
            v[0].as_f64().unwrap(),
            v[1].as_f64().unwrap(),
            v[2].as_f64().unwrap(),
        ]
    };
    let (now, rest) = (place("posed"), place("rest"));
    let by_place = json!({
        "position": [now[0] + 1.6, now[1] - 0.08 + 0.25, now[2] - 0.014 - 1.6],
        "target": [now[0], now[1] - 0.08, now[2] - 0.014],
        "fov_y_deg": 38.0,
    });
    let follow = json!({"entity": "Gunner", "view": "third_person", "distance_m": 3});
    let mut shots = Vec::new();
    let mut files = Vec::new();
    for (view, camera) in [("follow", &follow), ("front34", &by_place)] {
        let name = format!("{prefix}-{view}.png");
        let mut params = json!({"width": SHOT.0, "height": SHOT.1, "path": name.clone()});
        if view == "follow" {
            params["follow"] = camera.clone();
        } else {
            params["camera"] = camera.clone();
        }
        let picture = s.reply("view.render", params);
        assert_eq!(picture["ok"], true, "{picture}");
        let camera = picture["result"]["camera"].clone();
        assert!(
            camera["position"].is_array() && camera["fov_y_deg"].is_number(),
            "the picture says its camera: {picture}"
        );
        let rgba = decode_rgba(&std::fs::read(dir.path(&name)).unwrap());
        shots.push((camera, rgba));
        files.push(name);
    }
    println!("walking {speed:.2} m/s: socket_head posed at {now:?} (rest {rest:?})",);
    (now, rest, speed, files, shots)
}

/// How many pixels of `a` differ from `b` by more than a little inside the square of
/// half-width `half` round (`cx`, `cy`), how many the square has, and where they are, summed
/// (their centre is the sums over the count).
fn changed_centre(
    a: &(u32, u32, Vec<u8>),
    b: &(u32, u32, Vec<u8>),
    cx: f64,
    cy: f64,
    half: f64,
) -> (usize, usize, f64, f64) {
    let (w, h) = (a.0 as i64, a.1 as i64);
    let side = half.round() as i64;
    let (cx, cy) = (cx as i64, cy as i64);
    let (mut found, mut window) = (0, 0);
    let (mut sum_x, mut sum_y) = (0.0, 0.0);
    for y in (cy - side).max(0)..=(cy + side).min(h - 1) {
        for x in (cx - side).max(0)..=(cx + side).min(w - 1) {
            let i = ((y * w + x) * 4) as usize;
            window += 1;
            if a.2[i..i + 4]
                .iter()
                .zip(&b.2[i..i + 4])
                .any(|(p, q)| p.abs_diff(*q) > 8)
            {
                found += 1;
                sum_x += x as f64;
                sum_y += y as f64;
            }
        }
    }
    (found, window, sum_x, sum_y)
}

/// A player that walks with a helmet worn through `model.wears`, seen by a camera that is not
/// its eye: a third-person `follow` behind it and a camera by its place. The helmet is on the
/// head the picture draws: what it changes in the picture has its centre where
/// `attachment.posed` puts `socket_head` on the walking head, the middle of the box 5 cm over
/// it, within 25 pixels, and at least twice as near that as the place where the head at rest
/// has the socket (a helmet that stayed there is 50 or more pixels off in the picture by its
/// place). A report came in of a helmet over the head of the player only, in a third-person
/// picture of a headless session; it was not reproduced here (2026-12-06), and this is the
/// oracle for it. The pictures are kept as `out/helmet-evidence/cli-walk*.png` at the
/// workspace root.
#[test]
fn a_walking_player_wears_its_helmet_in_a_third_person_picture() {
    let Some((dir, mut with)) = dressed_server(
        "walk-helmet",
        json!([{"mesh": "helmet.glb", "id": "helmet", "slot": "helmet", "mount": "socket_head"}]),
    ) else {
        return;
    };
    let (now, rest, speed, files, shots) = walked(&mut with, &dir, "cli-walk");
    assert!(with.finish());
    assert!(speed > 1.0, "the soldier walks: {speed:.2} m/s");
    let Some((bare_dir, mut without)) = dressed_server("walk-bare", json!([])) else {
        return;
    };
    let (bare_now, _, _, bare_files, bare_shots) = walked(&mut without, &bare_dir, "cli-walk-bare");
    assert!(without.finish());
    for k in 0..3 {
        assert!(
            (now[k] - bare_now[k]).abs() < 0.01,
            "the helmet moves the pose: {now:?} against {bare_now:?}"
        );
    }
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/helmet-evidence");
    std::fs::create_dir_all(&out).unwrap();
    for ((camera, still), (_, plain)) in shots.iter().zip(&bare_shots) {
        let centre = |at: [f64; 3]| [at[0], at[1] + 0.05, at[2]];
        let (ex, ey, z) = pixel(camera, centre(now));
        let (rx, ry, _) = pixel(camera, centre(rest));
        let (found, window, sum_x, sum_y) = changed_centre(still, plain, ex, ey, half_px(0.45, z));
        let (cx, cy) = (sum_x / found.max(1) as f64, sum_y / found.max(1) as f64);
        let (dx, dy) = (cx - ex, cy - ey);
        let off = (dx * dx + dy * dy).sqrt();
        let (dx, dy) = (cx - rx, cy - ry);
        let rest_off = (dx * dx + dy * dy).sqrt();
        println!(
            "walking, {speed:.2} m/s: the helmet changes {found} of {window} pixels; their \
             centre ({cx:.0}, {cy:.0}) is {off:.0} pixels from the posed head's socket and \
             {rest_off:.0} from the resting head's"
        );
        assert!(
            found * 40 > window,
            "only {found} of {window} pixels round the head changed with the helmet"
        );
        assert!(
            off < 25.0 && off * 2.0 < rest_off,
            "the helmet's pixels have their centre {off:.0} pixels from where the walking \
             head has its socket ({ex:.0}, {ey:.0}) and {rest_off:.0} from where the head at \
             rest has it: ({cx:.0}, {cy:.0})"
        );
    }
    for (file, bare_file) in files.iter().zip(&bare_files) {
        let _ = std::fs::copy(dir.path(file), out.join(file));
        let _ = std::fs::copy(bare_dir.path(bare_file), out.join(bare_file));
    }
}

/// The gait at a tick follows from the ticks before it, never from which pictures were asked
/// for: a soldier that walks for 1.3 seconds is in the same place of its stride, with its head
/// and its hands in the same place, whether no picture was taken on the way, one through its
/// own eyes, or four from beside it. Until 2026-12-23 the clips ran by the pictures: a still
/// without one before it stood at the start of its stride, and a first-person picture (which
/// follows the character, so the scene is built again) put every later one back there.
#[test]
fn a_gait_is_where_its_tick_has_it_whatever_pictures_were_taken_before() {
    let side = json!({"camera": {"position": [4.0, 1.5, -2.0], "target": [0.0, 1.0, -2.0]}});
    let eyes = json!({"follow": {"entity": "Gunner", "view": "first_person"}});
    let runs: [(&str, Vec<(u64, &Value)>); 3] = [
        ("no picture", vec![]),
        ("a first person", vec![(40, &eyes)]),
        (
            "four from the side",
            vec![(20, &side), (30, &side), (50, &side), (70, &side)],
        ),
    ];
    let mut found: Vec<(&str, Value, Value)> = Vec::new();
    for (tag, pictures) in &runs {
        let Some((_dir, mut s)) = dressed_server("gait-tick", json!([])) else {
            return;
        };
        s.ok("sim.start", json!({}));
        s.ok("sim.input", json!({"entity": "Gunner", "forward": 1}));
        let mut tick = 0;
        for (at, camera) in pictures {
            s.ok("sim.step", json!({"ticks": at - tick}));
            tick = *at;
            let mut params = (*camera).clone();
            params["width"] = json!(64);
            params["height"] = json!(64);
            params["path"] = json!("before.png");
            s.ok("view.render", params);
        }
        s.ok("sim.step", json!({"ticks": 78 - tick}));
        let posed = s.ok("attachment.posed", json!({"entity": "Gunner"}));
        let graph = s.ok("graph.state", json!({"entity": "Gunner"}));
        println!("{tag}: {}", graph["layers"]);
        assert!(s.finish());
        found.push((tag, posed["sockets"].clone(), graph["layers"].clone()));
    }
    let (_, posed, layers) = &found[0];
    assert!(posed.as_object().is_some_and(|s| !s.is_empty()), "{posed}");
    let clock = layers[0]["time_s"].as_f64().unwrap();
    assert!(clock > 0.05, "the walk runs on: {layers}");
    for (tag, sockets, playing) in &found[1..] {
        assert_eq!(playing, layers, "{tag} moved the stride");
        assert_eq!(sockets, posed, "{tag} moved the pose");
    }
}

/// How much of a first-person picture may differ, by 16 levels or more in a channel, between
/// two players in the same situation at two places (the poses are solved in single precision,
/// 160 m apart, and shadows and dithering land otherwise): measured at 0.01 %.
const PLACE_MAX_SHARE: f64 = 0.005;

/// How many pixels of `a` differ from `b` by `least` levels or more in a channel.
fn changed_by(a: &(u32, u32, Vec<u8>), b: &(u32, u32, Vec<u8>), least: u8) -> usize {
    a.2.as_chunks::<4>()
        .0
        .iter()
        .zip(b.2.as_chunks::<4>().0)
        .filter(|(p, q)| (0..3).any(|k| p[k].abs_diff(q[k]) >= least))
        .count()
}

/// The project of two players in two rooms in `dir`, open in `s`: a flat terrain 400 m across
/// and two mannequins with the example weapon, `Ref` at the origin and `Gunner` 160 m off (as
/// far as a bridge end is), both heading 83 degrees, each in the middle of a room of four walls
/// whose faces are 1.5 m away. The models are the repository's examples.
fn two_in_rooms(dir: &Temp, s: &mut Server) {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    s.ok("file.new", json!({"name": "Rooms"}));
    s.ok(
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 400, "cell_m": 2}),
    );
    std::fs::create_dir_all(dir.path("downloads")).unwrap();
    for (file, from) in [
        ("mannequin.glb", repo.join("examples/characters")),
        ("example-weapon.glb", repo.join("examples/models")),
    ] {
        std::fs::copy(from.join(file), dir.path("downloads").join(file)).unwrap();
        s.ok(
            "asset.import",
            json!({"file": format!("downloads/{file}"), "to": file, "license": "CC0-1.0",
                   "author": "GameCraft", "source_url": "https://example.org/", "title": file}),
        );
    }
    let walls = [
        (0.0, -1.65, [3.6, 3.0, 0.3]),
        (0.0, 1.65, [3.6, 3.0, 0.3]),
        (-1.65, 0.0, [0.3, 3.0, 3.6]),
        (1.65, 0.0, [0.3, 3.0, 3.6]),
    ];
    for (name, at) in [("Ref", [0.0, 0.0]), ("Gunner", [96.0, -131.0])] {
        for (n, (dx, dz, size)) in walls.iter().enumerate() {
            s.ok(
                "entity.add",
                json!({"name": format!("{name} wall {n}"), "at": [at[0] + dx, at[1] + dz],
                       "components": [{"type": "shape", "kind": "box", "size": size, "color": [0.7, 0.3, 0.2]}]}),
            );
        }
        s.ok(
            "entity.add",
            json!({"name": name, "at": at, "rotation_y_deg": 83.0, "components": [
                {"type": "character"},
                {"type": "model", "asset": "mannequin.glb"},
                {"type": "weapons", "slots": [{"name": "rifle", "launcher": {}, "model": "example-weapon.glb",
                                               "held_socket": "hand_r", "stowed_socket": "back"}]}
            ]}),
        );
    }
}

/// Six steps of ten ticks with the renderer's clock run after each ([`settle`]): the clips
/// fade in and the poses settle, as six small first-person pictures did until 2026-12-07.
fn settle_eyes(s: &mut Server) {
    for _ in 0..6 {
        s.ok("sim.step", json!({"ticks": 10}));
        settle(s, "Gunner");
    }
}

/// The first-person picture of `who` after `step`, of the size of [`SHOT`], with its camera;
/// a copy is kept in `out/fp-evidence/`.
fn first_person_of(
    s: &mut Server,
    dir: &Temp,
    who: &str,
    step: &str,
) -> (Value, (u32, u32, Vec<u8>)) {
    let file = format!("{}-{who}.png", step.replace(' ', "-"));
    let reply = s.reply(
        "view.render",
        json!({"width": SHOT.0, "height": SHOT.1, "path": file,
               "follow": {"entity": who, "view": "first_person"}}),
    );
    assert_eq!(reply["ok"], true, "{who} {step}: {reply}");
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/fp-evidence");
    std::fs::create_dir_all(&out).unwrap();
    let _ = std::fs::copy(dir.path(&file), out.join(&file));
    (
        reply["result"]["camera"].clone(),
        decode_rgba(&std::fs::read(dir.path(&file)).unwrap()),
    )
}

/// A first person is the same picture wherever its player stands and however it got there
/// (request 85, 2026-12-06): a player 160 m from the origin, heading 83 degrees, aimed and
/// beside walls, sees the weapon on the sight line with both hands on it, as a player at the
/// origin in the same room does: standing, after a look to another heading, and after walking
/// into a wall; and the camera is at its head's eye. Until 2026-12-06 the weapon was handed to
/// the body's pose in the world's axes while the pose works in the model's, so far from the
/// origin the arms stretched for a weapon as far off again and the weapon was drawn at the
/// hand they ended on, across the view or out of it.
#[test]
fn a_first_person_is_the_same_picture_wherever_the_player_stands() {
    let dir = Temp::new("fp-places");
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
    two_in_rooms(&dir, &mut s);
    if !draws(&mut s, "Gunner") {
        return;
    }
    s.ok("sim.start", json!({}));
    for (step, input) in [
        ("standing", json!({"aiming": true})),
        ("looked 180", json!({"aiming": true, "yaw_deg": 180.0})),
        ("looked 270", json!({"aiming": true, "yaw_deg": 270.0})),
        ("walked", json!({"aiming": true, "forward": 1})),
    ] {
        for who in ["Ref", "Gunner"] {
            let mut params = input.clone();
            params["entity"] = json!(who);
            s.ok("sim.input", params);
        }
        settle_eyes(&mut s);
        let (_, reference) = first_person_of(&mut s, &dir, "Ref", step);
        let (camera, gunner) = first_person_of(&mut s, &dir, "Gunner", step);
        let state = s.ok("sim.state", json!({"for": "Gunner"}));
        let gunner_state = state["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Gunner")
            .expect("Gunner's state")
            .clone();
        let c = &gunner_state;
        let at = |v: &Value| {
            [
                v[0].as_f64().unwrap(),
                v[1].as_f64().unwrap(),
                v[2].as_f64().unwrap(),
            ]
        };
        let (eye, own, head) = (
            at(&camera["position"]),
            at(&c["eye"]),
            at(&camera["target"]),
        );
        let (dx, dy, dz) = (eye[0] - own[0], eye[1] - own[1], eye[2] - own[2]);
        let off_eye = (dx * dx + dy * dy + dz * dz).sqrt();
        let ahead = c["rotation_y_deg"].as_f64().unwrap().to_radians();
        let (look_x, look_z) = (head[0] - eye[0], head[2] - eye[2]);
        let along = (look_x * -ahead.psin() + look_z * -ahead.pcos())
            / (look_x * look_x + look_z * look_z).sqrt().max(1e-9);
        let off = along.pacos().to_degrees();
        let (w, h) = (reference.0, reference.1);
        let changed = changed_by(&reference, &gunner, 16);
        let all = f64::from(w * h);
        println!(
            "{step}: Gunner's first person differs from Ref's in {changed} of {} pixels ({:.3} %); \
             its camera is {off_eye:.4} m from its eye and looks {off:.4} degrees off its heading",
            w * h,
            100.0 * changed as f64 / all
        );
        assert!(
            (changed as f64) < PLACE_MAX_SHARE * all,
            "{step}: {changed} of {} pixels differ",
            w * h
        );
        assert!(
            off_eye < 0.01 && off < 0.01,
            "{step}: the camera {eye:?} is not the eye the simulation reports ({own:?})"
        );
    }
    assert!(s.finish());
}

/// Copies a folder tree.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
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

/// A PNG of one colour.
fn plain_png(rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 8, 8);
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&rgb.repeat(64)).unwrap();
    writer.finish().unwrap();
    out
}

/// A menu's style with a backdrop image and a panel image: `view.render` names no problem and
/// shows the backdrop's blue at the picture's edge and the panel's green inside the panel.
#[test]
fn view_render_draws_the_images_of_a_menu_s_style() {
    let dir = Temp::new("menu-images");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-write-root",
            &root,
            "--automation-read-root",
            &root,
        ],
        &dir.0,
    );
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hud-demo");
    let game = dir.path("hud-demo");
    copy_tree(&demo, &game);
    for (name, rgb) in [("back", [20, 40, 220]), ("panel", [20, 200, 40])] {
        let file = game.join(format!("assets/ui/{name}.png"));
        std::fs::write(&file, plain_png(rgb)).unwrap();
        std::fs::write(
            game.join(format!("assets/ui/{name}.png.license.json")),
            json!({"license": "CC0-1.0", "author": "Ada", "source_url": "https://example.org"})
                .to_string(),
        )
        .unwrap();
    }
    std::fs::write(
        game.join("menus/pictured.json"),
        json!({"gamecraft_menu": 1, "id": "pictured",
               "style": {"backdrop_image": "ui/back.png", "panel_image": "ui/panel.png",
                         "panel_rect": [0.25, 0.25, 0.5, 0.5]},
               "screens": [{"title": "Pictured", "columns": [{"items": [
                   {"kind": "button", "id": "resume", "text": "Resume",
                    "act": {"op": "resume"}}]}]}]})
        .to_string(),
    )
    .unwrap();
    s.ok("project.open", json!({"path": "hud-demo"}));
    s.ok("ui.open", json!({"menu": "pictured"}));
    let drawn = s.reply(
        "view.render",
        json!({"width": 640, "height": 360, "path": "menu.png", "ui": "pictured"}),
    );
    if drawn["ok"] != true && !has_gpu(drawn["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(drawn["ok"], true, "{drawn}");
    assert_eq!(drawn["result"]["problems"], json!([]), "{drawn}");
    let (w, _, rgba) = decode_rgba(&std::fs::read(dir.path("menu.png")).unwrap());
    let at = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]].map(i32::from)
    };
    // Bottom corners: nothing of the menu is written there.
    let [r, g, b] = at(8, 350);
    assert!(
        b > 150 && b > r + 80 && b > g + 80,
        "the backdrop: {r} {g} {b}"
    );
    let [r, g, b] = at(440, 240);
    assert!(
        g > 130 && g > r + 80 && g > b + 80,
        "the panel: {r} {g} {b}"
    );
}

/// Pixels of a rectangle that are darker than the same pixel of `other`.
fn dimmed(
    a: &(u32, u32, Vec<u8>),
    b: &(u32, u32, Vec<u8>),
    (x0, y0, x1, y1): (u32, u32, u32, u32),
) -> usize {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * a.0 + x) * 4) as usize;
            if i32::from(a.2[i]) < i32::from(b.2[i])
                && i32::from(a.2[i + 1]) < i32::from(b.2[i + 1])
            {
                n += 1;
            }
        }
    }
    n
}

/// The controls in Dutch at 150 % (`design/ui.md`): the longest labels of the engine's
/// actions with their keys, whole: on one line, or wrapped with the keys on the line below.
/// Two stills for a person to look at: the top of the list and its end.
#[test]
fn view_render_draws_the_controls_in_dutch_at_150_percent_whole() {
    let dir = Temp::new("controls-nl-150");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-write-root",
            &root,
            "--automation-read-root",
            &root,
        ],
        &dir.0,
    );
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hud-demo");
    copy_tree(&demo, &dir.path("hud-demo"));
    s.ok("project.open", json!({"path": "hud-demo"}));
    s.ok("sim.start", json!({}));
    s.ok("ui.setting", json!({"lang": "nl-BE", "ui_scale": 1.5}));
    let plain = s.reply(
        "view.render",
        json!({"width": 1280, "height": 720, "path": "plain.png"}),
    );
    if plain["ok"] != true && !has_gpu(plain["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(plain["ok"], true, "{plain}");
    let shown = s.ok("ui.open", json!({"screen": "pause"}));
    assert_eq!(shown["screen"], "pause");
    assert_eq!(shown["settings"]["lang"], json!("nl-BE"), "{shown}");
    assert_eq!(shown["settings"]["ui_scale"], json!(1.5), "{shown}");
    let actions = shown["actions"].as_array().unwrap().len();
    assert!(actions >= 60, "{actions} actions");
    // The engine's words in Dutch, nothing else.
    for action in shown["actions"].as_array().unwrap() {
        assert!(
            action["label"]
                .as_str()
                .unwrap()
                .chars()
                .all(|c| c.is_ascii() || 'ä' <= c),
            "{}",
            action["label"]
        );
    }
    fn still(s: &mut Server, file: &str) -> serde_json::Value {
        s.reply(
            "view.render",
            json!({"width": 1280, "height": 720, "path": file, "ui": "pause"}),
        )
    }
    let top = still(&mut s, "top.png");
    assert_eq!(top["ok"], true, "{top}");
    assert_eq!(top["result"]["ui"]["screen"], json!("pause"));
    assert_eq!(top["result"]["problems"], json!([]), "{top}");
    // The end of the list: scrolled past its last row (the longest labels, with their keys).
    s.ok("ui.act", json!({"op": "scroll", "by": actions as u64}));
    let state = s.ok("ui.state", json!({}));
    assert!(state["scroll"].as_u64().unwrap_or(0) > 0, "{state}");
    let end = still(&mut s, "end.png");
    assert_eq!(end["ok"], true, "{end}");
    assert_eq!(end["result"]["problems"], json!([]), "{end}");
    assert!(
        end["result"]["ui"]["drawn"].as_u64().unwrap_or(0) >= 1,
        "{end}"
    );
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    // The controls column (the third, 8 % in from the right edge) shows other rows at the
    // end of the list than at its top.
    let moved = differing(&pic("top.png"), &pic("end.png"), (840, 150, 1170, 650));
    assert!(moved > 2000, "{moved} pixels differ between the two stills");
    assert!(s.finish());
    // The stills, for a person to look at: in `GAMECRAFT_OUT_DIR`, else the work's evidence
    // folder next to the checkout (outside git).
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/controls-nl-150-evidence"),
        PathBuf::from,
    );
    if std::fs::create_dir_all(&out).is_ok() {
        let _ = std::fs::copy(dir.path("top.png"), out.join("controls-nl-150-top.png"));
        let _ = std::fs::copy(dir.path("end.png"), out.join("controls-nl-150-end.png"));
    }
}

#[test]
fn view_render_draws_the_pause_menu_over_the_picture() {
    let dir = Temp::new("pause-menu");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-write-root",
            &root,
            "--automation-read-root",
            &root,
        ],
        &dir.0,
    );
    // The HUD demo pack: two profiles of its own over the engine's.
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hud-demo");
    copy_tree(&demo, &dir.path("hud-demo"));
    s.ok("project.open", json!({"path": "hud-demo"}));
    s.ok("sim.start", json!({}));
    let params = |ui: bool, file: &str| {
        let mut p = json!({"width": 1280, "height": 720, "path": file});
        if ui {
            p["ui"] = json!("pause");
        }
        p
    };
    let plain = s.reply("view.render", params(false, "plain.png"));
    if plain["ok"] != true && !has_gpu(plain["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(plain["ok"], true, "{plain}");
    // The menu: a rebind waiting for its key, a refusal shown, the list scrolled.
    let shown = s.ok("ui.open", json!({"screen": "pause"}));
    assert_eq!(shown["screen"], "pause");
    assert!(shown["profiles"].as_array().unwrap().len() >= 3, "{shown}");
    s.ok("ui.act", json!({"op": "rebind", "action": "run"}));
    let refused = s.ok("ui.act", json!({"op": "hud", "profile": "nope"}));
    assert_eq!(refused["sent"][0]["ok"], json!(false), "{refused}");
    assert!(refused["refusal"].is_string(), "{refused}");
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["rebinding"], json!("run"));
    let with = s.reply("view.render", params(true, "pause.png"));
    assert_eq!(with["ok"], true, "{with}");
    assert_eq!(with["result"]["ui"]["screen"], json!("pause"));
    // The rows the menu has: Resume, three profiles, the system's language and the engine's
    // two languages, the three settings, the four sliders of the volumes, the controls, the
    // refusal and Quit.
    let rows = 1
        + state["profiles"].as_array().unwrap().len()
        + (1 + state["settings"]["languages"].as_array().unwrap().len())
        + 3
        + state["mixer"].as_array().unwrap().len()
        + state["actions"].as_array().unwrap().len()
        + 1
        + 1;
    assert_eq!(state["mixer"].as_array().unwrap().len(), 4, "{state}");
    assert_eq!(with["result"]["ui"]["drawn"], json!(rows), "{with}");
    assert_eq!(with["result"]["problems"], json!([]), "{with}");
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let (plain, with) = (pic("plain.png"), pic("pause.png"));
    // The rest of the picture is dimmed: the strips above and beside the panel (the panel is
    // 8 % in from each side and 6 % from the top and the bottom, `design/ui.md`).
    let around = 1280 * 40 + 150 * 720;
    assert!(
        dimmed(&with, &plain, (0, 0, 1280, 40)) + dimmed(&with, &plain, (0, 0, 150, 720))
            > around * 9 / 10,
        "dimmed"
    );
    // The panel in the middle is drawn over the world: nearly every pixel of it differs.
    assert!(
        differing(&plain, &with, (200, 80, 1100, 660)) > 900 * 580 * 9 / 10,
        "the panel"
    );
    // A screen takes the HUD's place: the two are not asked together.
    let mut over = params(true, "over.png");
    over["hud"] = json!("sparse");
    let over = s.reply("view.render", over);
    assert_eq!(over["ok"], false, "{over}");
    assert!(
        over["error"].as_str().unwrap().contains("`hud` and `ui`"),
        "{over}"
    );
    // The list scrolled: the rows shown are the later ones.
    s.ok("ui.act", json!({"op": "scroll", "by": 4}));
    assert_eq!(s.ok("ui.state", json!({}))["scroll"], json!(4));
    let scrolled = s.reply("view.render", params(true, "scrolled.png"));
    assert_eq!(scrolled["ok"], true, "{scrolled}");
    // The controls are the right column (from 70 % into the panel, which is 8 % in from
    // each side: from x = 850 at 1280 wide).
    assert!(
        differing(
            &pic("pause.png"),
            &pic("scrolled.png"),
            (860, 60, 1160, 670)
        ) > 2000
    );
    // The language, the palette and the text size change what the menu says and how it looks.
    s.ok("ui.act", json!({"op": "language", "lang": "nl-BE"}));
    s.ok(
        "ui.act",
        json!({"op": "palette", "palette": "high_contrast"}),
    );
    s.ok("ui.act", json!({"op": "text_size", "ui_scale": 1.5}));
    let state = s.ok("ui.state", json!({}));
    assert_eq!(state["texts"]["menu.paused"], "Gepauzeerd");
    assert_eq!(state["settings"]["lang"], "nl-BE");
    let dutch = s.reply("view.render", params(true, "dutch.png"));
    assert_eq!(dutch["ok"], true, "{dutch}");
    assert!(
        differing(
            &pic("scrolled.png"),
            &pic("dutch.png"),
            (160, 50, 1120, 670)
        ) > 100_000,
        "the menu in Dutch, high contrast, at 150 %"
    );
    // The engine's other menus are drawn from their files the same way: `ui` names any menu,
    // open or not, over the picture (the words and the size back to the defaults first). The
    // start menu has Play, Settings and Quit; the settings menu its three settings, the
    // languages, the four sliders and Back.
    s.ok("ui.act", json!({"op": "language", "lang": "en"}));
    s.ok("ui.act", json!({"op": "palette", "palette": "default"}));
    s.ok("ui.act", json!({"op": "text_size", "ui_scale": 1.0}));
    for (menu, least) in [("start", 3), ("settings", 11)] {
        let with = s.reply(
            "view.render",
            json!({"width": 1280, "height": 720, "path": format!("{menu}.png"), "ui": menu}),
        );
        assert_eq!(with["ok"], true, "{with}");
        assert_eq!(with["result"]["ui"]["screen"], menu, "{with}");
        let drawn = with["result"]["ui"]["drawn"].as_u64().unwrap_or(0);
        assert!(drawn >= least, "{menu}: {drawn} rows drawn, {with}");
        assert_eq!(with["result"]["problems"], json!([]), "{with}");
        assert!(
            differing(
                &pic("plain.png"),
                &pic(&format!("{menu}.png")),
                (200, 80, 1100, 660)
            ) > 900 * 580 * 9 / 10,
            "the {menu} menu's panel over the world"
        );
    }
    // Resume closes it; a picture may still ask for the menu, as ui.state reports it closed.
    s.ok("ui.act", json!({"op": "resume"}));
    assert_eq!(s.ok("ui.state", json!({}))["open"], json!(false));
    let again = s.reply("view.render", params(true, "closed.png"));
    assert_eq!(again["result"]["ui"]["screen"], json!("pause"));
    assert!(s.finish());
    // The still, for a person to look at: in `GAMECRAFT_OUT_DIR`, else the work's evidence
    // folder next to the checkout (both outside git).
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/req-map-menu-evidence/after"),
        PathBuf::from,
    );
    if std::fs::create_dir_all(&out).is_ok() {
        let _ = std::fs::copy(dir.path("pause.png"), out.join("pause-menu.png"));
        let _ = std::fs::copy(
            dir.path("scrolled.png"),
            out.join("pause-menu-scrolled.png"),
        );
        let _ = std::fs::copy(dir.path("plain.png"), out.join("pause-menu-plain.png"));
        let _ = std::fs::copy(dir.path("dutch.png"), out.join("pause-menu-dutch.png"));
        let _ = std::fs::copy(dir.path("start.png"), out.join("start-menu.png"));
        let _ = std::fs::copy(dir.path("settings.png"), out.join("settings-menu.png"));
        // The evidence the localisation item names (`design/locale.md`): the menu in Dutch,
        // high contrast, at 150 %.
        let evidence = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/locale-evidence");
        if std::fs::create_dir_all(&evidence).is_ok() {
            let _ = std::fs::copy(
                dir.path("dutch.png"),
                evidence.join("pause-menu-nl-BE-150.png"),
            );
        }
        println!("wrote {}", out.join("pause-menu.png").display());
    }
}

/// A menu of a pack's data (`design/ui.md`, `design/save.md`): a line of 200 characters and a
/// button with a long label wrap in their column (nothing a problem at 1280 x 720, at 100 %
/// and at 150 %), the `saves` item lists what the host keeps with a Save and a Load button
/// around it, and a text too tall for its column is cut at the foot with its last line saying
/// how many are left, the scroll reaching what is below. Four stills for a person to look at:
/// `menu-wrap-100.png`, `menu-wrap-150.png`, `menu-wrap-saved.png` and `menu-wrap-cut.png`.
#[test]
fn view_render_draws_a_menu_s_wrapped_lines_and_its_saves_from_the_pack_s_data() {
    let dir = Temp::new("menu-wrap");
    let root = dir.0.to_str().unwrap().to_string();
    let mut s = Server::start(
        "serve",
        &[
            "--automation-write-root",
            &root,
            "--automation-read-root",
            &root,
        ],
        &dir.0,
    );
    let demo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hud-demo");
    copy_tree(&demo, &dir.path("hud-demo"));
    // A line of exactly 200 characters: a file's literal is at most 128, so it comes from
    // the pack's words, as a long line of a game does.
    let rules = "Save your game before the long walk back home, and load it once again when the night has fallen and the beacon has gone dark; the first checkpoint you passed is the one you come back to in the end. Go";
    assert_eq!(rules.len(), 200, "{}", rules.len());
    let label = "Save the game in the first slot, so that it can be loaded again from this very list later on";
    assert!(label.len() > 90 && label.len() <= 128, "{}", label.len());
    // A story in parts too tall for the column at 100 %: the first part whole, the second
    // cut at the foot, the rest for the scroll.
    let part = "The night the beacon went dark, the whole valley changed: the river found another bed, the road lost its stones, and the checkpoint at the old bridge kept its light on for the ones still coming. ";
    let fill = |sentences: usize| -> String {
        let text = part.repeat(sentences);
        assert!(text.len() <= 2000, "{}", text.len());
        text
    };
    let menus = json!({
        "saves": {"gamecraft_menu": 1, "id": "saves", "screens": [{
            "id": "main", "title": "Saved games",
            "columns": [
                {"width": 0.55, "items": [
                    {"kind": "text", "id": "rules", "text": {"key": "game.rules_long"}},
                    {"kind": "button", "id": "save", "text": label,
                     "act": {"op": "command", "command": "sim.save", "params": {"slot": "1"}}},
                    {"kind": "button", "id": "load", "text": "Load slot 1",
                     "act": {"op": "command", "command": "sim.load", "params": {"slot": "1"}}}
                ]},
                {"width": 0.45, "items": [
                    {"kind": "saves", "id": "list", "heading": "Saved games"}
                ]}
            ],
            "foot": {"refusal": true, "items": []}
        }]},
        "story": {"gamecraft_menu": 1, "id": "story", "screens": [{
            "id": "main", "title": "The story so far",
            "columns": [{"items": [
                {"kind": "text", "id": "part_one", "text": {"key": "game.part_one"}},
                {"kind": "text", "id": "part_two", "text": {"key": "game.part_two"}},
                {"kind": "text", "id": "part_three", "heading": "Part three",
                 "text": {"key": "game.part_three"}},
                {"kind": "text", "id": "after", "heading": "After", "text": "That was the story."}
            ]}],
            "foot": {"refusal": false, "items": []}
        }]}
    });
    let lang = json!({
        "gamecraft_lang": 1, "lang": "en",
        "messages": {
            "game.rules_long": rules,
            "game.part_one": fill(9),
            "game.part_two": fill(9),
            "game.part_three": fill(3)
        }
    });
    std::fs::create_dir_all(dir.path("hud-demo/menus")).unwrap();
    std::fs::create_dir_all(dir.path("hud-demo/lang")).unwrap();
    std::fs::write(dir.path("hud-demo/lang/en.json"), lang.to_string()).unwrap();
    std::fs::write(
        dir.path("hud-demo/menus/saves.json"),
        menus["saves"].to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path("hud-demo/menus/story.json"),
        menus["story"].to_string(),
    )
    .unwrap();
    s.ok("project.open", json!({"path": "hud-demo"}));
    s.ok("sim.start", json!({}));
    let plain = s.reply(
        "view.render",
        json!({"width": 1280, "height": 720, "path": "plain.png"}),
    );
    if plain["ok"] != true && !has_gpu(plain["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(plain["ok"], true, "{plain}");
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/menu-wrap-evidence"),
        PathBuf::from,
    );
    let _ = std::fs::create_dir_all(&out);
    let _ = std::fs::copy(dir.path("plain.png"), out.join("menu-wrap-plain.png"));
    // The still, kept with the evidence as soon as it exists (a failing check keeps it too).
    let still = |s: &mut Server, ui: &str, file: &str| {
        let reply = s.reply(
            "view.render",
            json!({"width": 1280, "height": 720, "path": file, "ui": ui}),
        );
        let _ = std::fs::copy(dir.path(file), out.join(file));
        reply
    };
    // The menu at 100 %: the long line and the long label wrap in their column, the list
    // says that nothing is saved yet; nothing is a problem, and four rows are drawn (the
    // line, two buttons, the list's one row).
    let with = still(&mut s, "saves", "menu-wrap-100.png");
    assert_eq!(with["ok"], true, "{with}");
    assert_eq!(with["result"]["ui"]["menu"], json!("saves"), "{with}");
    assert_eq!(with["result"]["ui"]["drawn"], json!(4), "{with}");
    assert_eq!(with["result"]["problems"], json!([]), "{with}");
    // At 150 % too.
    s.ok("ui.setting", json!({"ui_scale": 1.5}));
    let big = still(&mut s, "saves", "menu-wrap-150.png");
    assert_eq!(big["ok"], true, "{big}");
    assert_eq!(big["result"]["ui"]["drawn"], json!(4), "{big}");
    assert_eq!(big["result"]["problems"], json!([]), "{big}");
    // The Save button writes the slot, the list shows it (one row still), and the Load
    // button and a row of the list bring the saved state back.
    s.ok("ui.open", json!({"menu": "saves"}));
    let saved = s.ok(
        "ui.act",
        json!({"op": "command", "command": "sim.save", "params": {"slot": "1"}}),
    );
    assert_eq!(saved["sent"][0]["ok"], json!(true), "{saved}");
    let state = s.ok("ui.state", json!({}));
    let columns = state["columns"].as_array().unwrap();
    let list = columns
        .iter()
        .flat_map(|c| c.as_array().unwrap().iter())
        .find(|e| e["id"] == "list")
        .unwrap();
    assert_eq!(list["rows"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["rows"][0]["id"], json!("1"), "{list}");
    s.ok("sim.step", json!({"ticks": 30}));
    let with_save = still(&mut s, "saves", "menu-wrap-saved.png");
    assert_eq!(with_save["ok"], true, "{with_save}");
    assert_eq!(with_save["result"]["ui"]["drawn"], json!(4), "{with_save}");
    let row = list["rows"][0]["act"].clone();
    let loaded = s.ok("ui.act", row);
    assert_eq!(loaded["sent"][0]["ok"], json!(true), "{loaded}");
    assert_eq!(
        loaded["sent"][0]["result"]["tick"],
        saved["sent"][0]["result"]["tick"]
    );
    // The story at 100 %: the first part whole, the second cut at the foot with the words
    // that say how many lines are left; what is below waits for the scroll, each part named.
    s.ok("ui.setting", json!({"ui_scale": 1.0}));
    let cut = still(&mut s, "story", "menu-wrap-cut.png");
    assert_eq!(cut["ok"], true, "{cut}");
    let problems = cut["result"]["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 3, "{cut}");
    let said: Vec<&str> = problems.iter().map(|p| p.as_str().unwrap()).collect();
    assert!(
        said.iter()
            .any(|p| p.contains("item \"part_two\"") && p.contains("how many more"))
            && said.iter().any(|p| p.contains("item \"part_three\""))
            && said.iter().any(|p| p.contains("item \"after\"")),
        "{said:?}"
    );
    // `drawn` counts the rows of the menu's view, not of the picture.
    assert_eq!(cut["result"]["ui"]["drawn"], json!(4), "{cut}");
    // One notch of the wheel: the third part and what follows it fit, and nothing is a
    // problem (a notch past that shows the last block alone).
    s.ok("ui.open", json!({"menu": "story"}));
    s.ok("ui.act", json!({"op": "scroll", "by": 1}));
    let end = still(&mut s, "story", "menu-wrap-end.png");
    assert_eq!(end["ok"], true, "{end}");
    assert_eq!(end["result"]["problems"], json!([]), "{end}");
    // The panel is over the world in each still: nearly every pixel of it differs.
    let pic = |file: &str| decode_rgba(&std::fs::read(dir.path(file)).unwrap());
    let plain = pic("plain.png");
    for file in [
        "menu-wrap-100.png",
        "menu-wrap-150.png",
        "menu-wrap-saved.png",
        "menu-wrap-cut.png",
        "menu-wrap-end.png",
    ] {
        assert!(
            differing(&plain, &pic(file), (200, 80, 1100, 660)) > 900 * 580 * 9 / 10,
            "{file}: the panel over the world"
        );
    }
    // At 150 % the words are bigger: the last button of the column lies where the panel
    // was empty at 100 %.
    let small = pic("menu-wrap-100.png");
    let big = pic("menu-wrap-150.png");
    assert!(
        differing(&small, &big, (110, 540, 690, 605)) > 2_000,
        "the last button lies lower at 150 %"
    );
    assert!(differing(&small, &big, (104, 44, 1176, 676)) > 50_000);
    assert!(s.finish());
    println!("wrote {}", out.join("menu-wrap-100.png").display());
}

/// The rows a picture of a body differs from the same world without it: the topmost and the
/// lowest row where the two pictures differ, and how many pixels do.
fn body_rows(
    with: &(u32, u32, Vec<u8>),
    without: &(u32, u32, Vec<u8>),
) -> Option<(usize, usize, usize)> {
    let (w, h) = (with.0 as usize, with.1 as usize);
    let mut rows: Vec<usize> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            if (0..4).any(|k| with.2[i + k].abs_diff(without.2[i + k]) > 8) {
                rows.push(y);
                break;
            }
        }
    }
    let pixels = (0..w * h)
        .filter(|p| (0..4).any(|k| with.2[p * 4 + k].abs_diff(without.2[p * 4 + k]) > 8))
        .count();
    Some((*rows.first()?, *rows.last()?, pixels))
}

/// A picture of `view.render` puts a character's feet on the ground under them
/// (`docs/design/animation.md`, *Feet on uneven ground*): the mannequin standing across a 20
/// degree slope is drawn lower than on flat ground, by the pelvis drop that keeps its
/// downhill leg long, with both shoes on the slope, where a body drawn from its clip alone
/// would stand at one height with one shoe floating and one sunk. Nothing of the picture
/// else changes: the slope is the same slope with and without the body. The pictures are
/// kept under `out/foot-ik-picture/` to look at.
///
/// Without an adapter the test prints one line and passes, unless `GAMECRAFT_REQUIRE_GPU=1`.
#[test]
fn a_picture_puts_a_character_s_feet_on_the_ground_under_them() {
    let dir = Temp::new("foot-ik-picture");
    let root = dir.0.display().to_string();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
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
    s.ok("file.new", json!({"name": "Range"}));
    s.ok(
        "project.new",
        json!({"path": "game", "id": "game", "name": "Game"}),
    );
    std::fs::create_dir_all(dir.path("downloads")).unwrap();
    std::fs::copy(
        repo.join("examples/characters/mannequin.glb"),
        dir.path("downloads/mannequin.glb"),
    )
    .unwrap();
    s.ok(
        "asset.import",
        json!({"file": "downloads/mannequin.glb", "to": "mannequin.glb", "license": "CC0-1.0",
               "author": "GameCraft", "source_url": "https://example.org/", "title": "mannequin.glb"}),
    );
    let camera = json!({"position": [2.6, 1.2, -2.4], "target": [0.0, 0.75, 0.0], "fov_y_deg": 50});
    let shot = |s: &mut Server, name: &str| {
        s.reply(
            "view.render",
            json!({"width": 640, "height": 360, "path": name, "camera": camera}),
        )
    };
    let stander = json!({"name": "Stander", "at": [0, 0], "components": [
        {"type": "character"}, {"type": "model", "asset": "mannequin.glb"}]});
    // The tangent of 20 degrees, written out (the standard library's tangent is not to be
    // called): a 64 m slope rising towards +X through the origin.
    const TAN_20: f64 = 0.363_970_234_266_202_36;
    let slope = json!({"kind": "grid", "size_m": 64, "cell_m": 1, "cols": 2, "rows": 2,
                       "heights": [-32.0 * TAN_20, 32.0 * TAN_20, -32.0 * TAN_20, 32.0 * TAN_20]});

    // Flat ground, with the body and without it.
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    // The first picture says whether this machine draws (a picture of its own was drawn for
    // that alone until 2026-12-07).
    let flat_empty = shot(&mut s, "flat-empty.png");
    if flat_empty["ok"] != true && !has_gpu(flat_empty["error"].as_str().unwrap_or("")) {
        assert!(s.finish());
        return;
    }
    assert_eq!(flat_empty["ok"], true, "{flat_empty}");
    s.ok("entity.add", stander.clone());
    let flat = shot(&mut s, "flat.png");
    assert_eq!(flat["ok"], true, "{flat}");
    assert_eq!(
        flat["result"]["problems"],
        json!([]),
        "{}",
        flat["result"]["problems"]
    );
    // The slope, rising towards the body's right, through the origin it stands on.
    s.ok("terrain.set", slope);
    let slope = shot(&mut s, "slope.png");
    assert_eq!(slope["ok"], true, "{slope}");
    assert_eq!(
        slope["result"]["problems"],
        json!([]),
        "{}",
        slope["result"]["problems"]
    );
    s.ok("entity.remove", json!({"id": "Stander"}));
    let slope_empty = shot(&mut s, "slope-empty.png");
    assert_eq!(slope_empty["ok"], true, "{slope_empty}");

    let read = |name: &str| decode_rgba(&std::fs::read(dir.path(name)).unwrap());
    let (flat, flat_empty, slope, slope_empty) = (
        read("flat.png"),
        read("flat-empty.png"),
        read("slope.png"),
        read("slope-empty.png"),
    );
    let (top_flat, bottom_flat, pixels_flat) =
        body_rows(&flat, &flat_empty).expect("a body on flat ground");
    let (top_slope, bottom_slope, pixels_slope) =
        body_rows(&slope, &slope_empty).expect("a body on the slope");
    println!(
        "flat: rows {top_flat} to {bottom_flat}, {pixels_flat} pixels; slope: rows {top_slope} to \
         {bottom_slope}, {pixels_slope} pixels"
    );
    // The pictures, to look at, before anything is claimed of them.
    let out = repo.join("out/foot-ik-picture");
    std::fs::create_dir_all(&out).unwrap();
    for name in ["flat.png", "slope.png"] {
        std::fs::copy(dir.path(name), out.join(name)).unwrap();
    }
    assert!(s.finish());
    assert!(
        pixels_flat > 2000 && pixels_slope > 2000,
        "{pixels_flat} {pixels_slope}"
    );
    // The pelvis comes down by about 3.5 cm on the slope: the head is lower by a few rows.
    // (The lowest rows are the shadow's, which the slope changes too.)
    let drop_rows = top_slope as i64 - top_flat as i64;
    assert!(
        (2..=12).contains(&drop_rows),
        "the head on the slope is {drop_rows} rows from where it is on flat ground"
    );
    let _ = (bottom_flat, bottom_slope);
}

/// The pixels of an RGBA picture over `threshold` in luminance.
fn lit_pixels(rgba: &(u32, u32, Vec<u8>), threshold: f64) -> u32 {
    let (_, _, data) = rgba;
    data.as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            let [r, g, b] = [p[0], p[1], p[2]].map(|v| f64::from(v) / 255.0);
            0.2126 * r + 0.7152 * g + 0.0722 * b > threshold
        })
        .count() as u32
}

/// Two pictures of one playing world in a row over the control protocol: the cave of the
/// Hollow Bell example is black, and after its bell rang (`sound.emit` with its echo, run by
/// a trigger) the surfaces the echo came back from are lit in the next picture, through the
/// whole path of a host (the simulation's reveals, the `RenderRequest`, the renderer).
#[test]
fn a_picture_after_an_echo_shows_the_surfaces_the_sound_found() {
    let dir = Temp::new("echo-picture");
    let project = std::fs::canonicalize(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/hollow-bell/project"),
    )
    .unwrap();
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
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 1}));
    let eyes = json!({
        "width": 320,
        "height": 180,
        "follow": {"entity": "Player", "view": "first_person"}
    });
    let reply = s.reply("view.render", {
        let mut p = eyes.clone();
        p["path"] = json!("dark.png");
        p
    });
    if reply["ok"] != true && !has_gpu(reply["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(reply["ok"], true, "{reply}");
    let dark = decode_rgba(&std::fs::read(dir.path("dark.png")).unwrap());
    // The bell rings (the pack's `ring` action runs `sound.emit` with its echo), and the
    // echoes come back from the cave's surfaces within half a second.
    s.ok(
        "sim.input",
        json!({"entity": "Player", "actions": {"ring": true}}),
    );
    let stepped = s.ok("sim.step", json!({"ticks": 46}));
    let echoes = stepped["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "heard" && e["kind"] == "echo")
        .count();
    assert!(echoes >= 24, "{echoes} echoes heard: {stepped}");
    let rung = s.ok("view.render", {
        let mut p = eyes.clone();
        p["path"] = json!("rung.png");
        p
    });
    assert!(rung["problems"].as_array().unwrap().is_empty(), "{rung}");
    let rung = decode_rgba(&std::fs::read(dir.path("rung.png")).unwrap());
    let (lit_dark, lit_rung) = (lit_pixels(&dark, 0.04), lit_pixels(&rung, 0.04));
    println!("dark: {lit_dark} lit pixels; rung: {lit_rung} lit pixels over 0.04");
    assert_eq!(lit_dark, 0, "the cave is dark before the bell rings");
    assert!(
        lit_rung > 320 * 180 / 40,
        "the echo lights the surfaces it came back from: {lit_rung} pixels"
    );
    assert!(s.finish());
}

/// A weapon as a glTF file for the pixel count below: one orange box 0.9 m long along -Z, its
/// origin 0.2 m from its rear, with the `muzzle` socket in the middle of its front face and one
/// for the left hand. No other thing in the scene is orange, and a model that is not there is
/// drawn magenta: the two are told apart ([`is_stand_in`]).
fn orange_gun_glb() -> Vec<u8> {
    let (min, max) = ([-0.02_f32, 0.05, -0.7], [0.02_f32, 0.11, 0.2]);
    let corner = |i: usize| {
        [
            if i & 1 == 0 { min[0] } else { max[0] },
            if i & 2 == 0 { min[1] } else { max[1] },
            if i & 4 == 0 { min[2] } else { max[2] },
        ]
    };
    // Each face by its corners, counter-clockwise from outside, with its normal.
    let faces: [([usize; 4], [f32; 3]); 6] = [
        ([4, 5, 7, 6], [0.0, 0.0, 1.0]),
        ([1, 0, 2, 3], [0.0, 0.0, -1.0]),
        ([5, 1, 3, 7], [1.0, 0.0, 0.0]),
        ([0, 4, 6, 2], [-1.0, 0.0, 0.0]),
        ([6, 7, 3, 2], [0.0, 1.0, 0.0]),
        ([0, 1, 5, 4], [0.0, -1.0, 0.0]),
    ];
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for (n, (corners, normal)) in faces.iter().enumerate() {
        for c in corners {
            positions.extend(corner(*c).iter().flat_map(|v| v.to_le_bytes()));
            normals.extend(normal.iter().flat_map(|v| v.to_le_bytes()));
        }
        let base = (n * 4) as u16;
        for i in [0, 1, 2, 0, 2, 3] {
            indices.extend((base + i).to_le_bytes());
        }
    }
    let (p, n, i) = (positions.len(), normals.len(), indices.len());
    let bin = [positions, normals, indices].concat();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1, 2]}],
        "nodes": [{"name": "gun", "mesh": 0},
                  {"name": "socket_handguard", "translation": [0.0, 0.05, -0.3]},
                  {"name": "socket_muzzle", "translation": [0.0, 0.08, -0.7]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2,
                                    "material": 0}]}],
        "materials": [{"name": "gun", "pbrMetallicRoughness": {
            "baseColorFactor": [0.9, 0.2, 0.01, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": p},
            {"buffer": 0, "byteOffset": p, "byteLength": n},
            {"buffer": 0, "byteOffset": p + n, "byteLength": i},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 24, "type": "VEC3", "min": min, "max": max},
            {"bufferView": 1, "componentType": 5126, "count": 24, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": 36, "type": "SCALAR"},
        ],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// Whether a pixel is the orange of [`orange_gun_glb`], lit or in shadow.
fn is_orange(p: &[u8; 4]) -> bool {
    let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
    r > 24 && r * 2 > g * 3 && r > b * 2
}

/// Whether a pixel is the magenta of the box drawn for a model that cannot be.
fn is_stand_in(p: &[u8; 4]) -> bool {
    let (r, g, b) = (u32::from(p[0]), u32::from(p[1]), u32::from(p[2]));
    r > 24 && b > 24 && r * 2 > g * 3 && b * 2 > g * 3
}

/// The size of the pictures of the held weapon at a slab.
const SLAB_SHOT: (usize, usize) = (640, 360);

/// A picture through the Gunner's eyes, kept as `out/held-slab/<name>.png`: the answer and its
/// pixels.
fn at_the_slab(s: &mut Server, dir: &Temp, name: &str) -> (Value, (u32, u32, Vec<u8>)) {
    let file = format!("{name}.png");
    let answer = s.ok(
        "view.render",
        json!({"width": SLAB_SHOT.0, "height": SLAB_SHOT.1, "path": file,
               "follow": {"entity": "Gunner", "view": "first_person"}}),
    );
    assert_eq!(answer["problems"], json!([]), "{answer}");
    let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/held-slab");
    std::fs::create_dir_all(&out).unwrap();
    let _ = std::fs::copy(dir.path(&file), out.join(&file));
    let rgba = decode_rgba(&std::fs::read(dir.path(&file)).unwrap());
    let stand_in = rgba.2.as_chunks::<4>().0.iter().filter(|p| is_stand_in(p));
    assert_eq!(stand_in.count(), 0, "{name}: a stand-in is drawn");
    (answer, rgba)
}

/// While a simulation runs a picture keeps the held weapon out of a solid, as the window does
/// (`docs/design/held-weapon.md`, *Out of the walls and off the ground*): 0.45 m from a slab
/// 0.10 m thick the weapon is drawn back and turned up, settled, and `held` says by how much.
/// That no pixel of it is beyond the slab is counted: the same picture with the slab solid but
/// not drawn shows no more of the weapon than the one with the slab does. In the open, and
/// before the simulation starts, the answer says nothing.
#[test]
fn a_picture_keeps_the_held_weapon_out_of_a_slab_as_the_window_does() {
    let Some((dir, mut s)) = dressed_server("held-slab", json!([])) else {
        return;
    };
    std::fs::write(dir.path("downloads/orange.glb"), orange_gun_glb()).unwrap();
    s.ok(
        "asset.import",
        json!({"file": "downloads/orange.glb", "to": "orange.glb", "license": "CC0-1.0",
               "author": "GameCraft", "source_url": "https://example.org/", "title": "orange.glb"}),
    );
    let slab = |visible: bool| {
        json!({"type": "shape", "kind": "box", "size": [3.0, 3.0, 0.1],
               "color": [0.6, 0.6, 0.55], "visible": visible})
    };
    // Its face 0.45 m in front of the Gunner, who looks along -Z.
    s.ok(
        "entity.add",
        json!({"name": "Slab", "at": [0, -0.5], "components": [slab(true)]}),
    );
    // Nothing plays: the weapon as it is held, and nothing said.
    let (still, _) = at_the_slab(&mut s, &dir, "not-playing");
    assert!(still.get("held").is_none(), "{}", still["held"]);
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 30}));
    let (kept, _) = at_the_slab(&mut s, &dir, "example-weapon");
    let number = |held: &Value, key: &str| {
        held[key]
            .as_f64()
            .unwrap_or_else(|| panic!("`{key}` in {held}"))
    };
    let held = &kept["held"];
    // The muzzle 0.95 m ahead of the eye: 0.55 m past its clearance of 0.05 m into a face at
    // 0.45 m; half of that back, the rest raised.
    let into = number(held, "obstructed_m");
    assert!((into - 0.55).abs() < 0.03, "{held}");
    assert!(
        (number(held, "drawn_back_m") - into / 2.0).abs() < 1e-9,
        "{held}"
    );
    let raised = number(held, "raised_deg");
    assert!((30.0..80.0).contains(&raised), "{held}");
    // Aimed against the slab the view leaves the sights, as the window lets the aim go.
    let hip_fov = kept["camera"]["fov_y_deg"].as_f64().unwrap();
    s.ok("sim.input", json!({"entity": "Gunner", "aiming": true}));
    s.ok("sim.step", json!({"ticks": 30}));
    let (aimed, _) = at_the_slab(&mut s, &dir, "example-weapon-aiming");
    assert_eq!(aimed["camera"]["fov_y_deg"].as_f64(), Some(hip_fov));
    for key in ["obstructed_m", "drawn_back_m", "raised_deg"] {
        let (hip, let_go) = (number(held, key), number(&aimed["held"], key));
        assert!((hip - let_go).abs() < 0.05, "{key}: {hip} and {let_go}");
    }
    s.ok("sim.stop", json!({}));

    // The orange weapon, which first comes into the world here, after pictures were drawn, in
    // a weapon slot alone: how much of it the slab hides.
    s.ok(
        "entity.set_component",
        json!({"id": "Gunner", "component": {"type": "weapons", "slots": [
            {"name": "rifle", "launcher": {}, "model": "orange.glb",
             "held_socket": "hand_r", "stowed_socket": "back"}]}}),
    );
    let mut shown = Vec::new();
    for (name, visible) in [("slab", true), ("slab-not-drawn", false)] {
        s.ok(
            "entity.set_component",
            json!({"id": "Slab", "component": slab(visible)}),
        );
        s.ok("sim.start", json!({}));
        s.ok("sim.step", json!({"ticks": 30}));
        let (answer, picture) = at_the_slab(&mut s, &dir, name);
        s.ok("sim.stop", json!({}));
        shown.push((answer["held"].clone(), picture));
    }
    let orange: Vec<Vec<bool>> = shown
        .iter()
        .map(|(_, (_, _, px))| px.as_chunks::<4>().0.iter().map(is_orange).collect())
        .collect();
    let whole = orange[1].iter().filter(|m| **m).count();
    // A pixel on the weapon's outline is blended with what is behind it, the slab in one
    // picture and the sky in the other: what lies inside the outline is the weapon's alone.
    let (w, h) = SLAB_SHOT;
    let inside = |i: usize| {
        let (x, y) = (i % w, i / w);
        (y.saturating_sub(1)..=(y + 1).min(h - 1))
            .all(|y| (x.saturating_sub(1)..=(x + 1).min(w - 1)).all(|x| orange[1][y * w + x]))
    };
    let beyond = (0..w * h).filter(|i| inside(*i) && !orange[0][*i]).count();
    println!("the weapon covers {whole} pixels, {beyond} of them beyond the slab's face");
    assert!(whole > 1500, "the weapon is in the picture: {whole}");
    assert_eq!(beyond, 0, "of the weapon's {whole} pixels");
    assert!(shown[0].0["obstructed_m"].as_f64() > Some(0.0));
    assert_eq!(shown[0].0, shown[1].0, "the same solid, drawn or not");

    // In the open the picture says nothing of it.
    s.ok("entity.remove", json!({"id": "Slab"}));
    s.ok("sim.start", json!({}));
    s.ok("sim.step", json!({"ticks": 30}));
    let (open, _) = at_the_slab(&mut s, &dir, "open");
    assert!(open.get("held").is_none(), "{}", open["held"]);
    assert!(s.finish());
}
