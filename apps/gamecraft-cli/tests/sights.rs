//! Sights through the protocol, on a GPU: `view.render` through a character's eyes aimed
//! through a telescopic sight reports the magnified field of view (a 4x lens narrows the
//! aimed field through the tangent: `docs/design/held-weapon.md`, *Magnification*), the focus
//! narrows what is left, and a lens that magnifies nothing leaves the aimed field as it was.
//! `asset.list` says what the lens declares. The pictures show an object four times as many
//! pixels through the scope as through the 1x optic, the eyepiece's dark edge over the
//! picture and the optic's own model left out; they are kept as
//! `out/t114-scope-evidence/cli-scope-*.png` at the workspace root, to look at.
//!
//! Without an adapter the test prints one line and passes, unless `GAMECRAFT_REQUIRE_GPU=1`,
//! which turns a missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

mod common;

use common::*;
use serde_json::{Value, json};
use std::path::Path;

const RECORD: &str = r#"{"license": "CC0-1.0", "author": "The GameCraft project", "source_url": "https://example.org/models"}"#;

/// The size of the evidence pictures.
const WIDTH: usize = 1280;
const HEIGHT: usize = 720;

/// The colour of the target, linear RGB: blue, which nothing else in the scene is.
const TARGET: [f64; 3] = [0.08, 0.18, 0.92];

/// One node of a test model: a box standing on `at` (its base), `size` metres, in a colour;
/// without a size an empty node (a socket, a lens). `extras` is the node's.
struct Part {
    name: &'static str,
    at: [f64; 3],
    size: Option<[f64; 3]>,
    color: [f64; 3],
    extras: Option<Value>,
}

impl Part {
    fn cube(name: &'static str, at: [f64; 3], size: [f64; 3], color: [f64; 3]) -> Part {
        Part {
            name,
            at,
            size: Some(size),
            color,
            extras: None,
        }
    }

    fn empty(name: &'static str, at: [f64; 3], extras: Value) -> Part {
        Part {
            name,
            at,
            size: None,
            color: [0.0; 3],
            extras: Some(extras),
        }
    }
}

/// A GLB of the parts: one mesh and one material per distinct colour, each node a unit cube
/// scaled and moved (POSITION and NORMAL only, a triangle list), the empty nodes as they
/// are, with each node's `extras`.
fn glb(parts: &[Part]) -> Vec<u8> {
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for (axis, sign, a, b) in [
        (0, 1.0, 1, 2),
        (0, -1.0, 1, 2),
        (1, 1.0, 2, 0),
        (1, -1.0, 2, 0),
        (2, 1.0, 0, 1),
        (2, -1.0, 0, 1),
    ] {
        let corner = |u: f32, v: f32| {
            let mut p = [0.0; 3];
            p[axis] = if sign > 0.0 { 1.0 } else { 0.0 };
            p[a] = u;
            p[b] = v;
            p
        };
        let (c00, c10, c11, c01) = (
            corner(-0.5, -0.5),
            corner(0.5, -0.5),
            corner(0.5, 0.5),
            corner(-0.5, 0.5),
        );
        let quad = if sign > 0.0 {
            [c00, c10, c11, c00, c11, c01]
        } else {
            [c00, c11, c10, c00, c01, c11]
        };
        let base = positions.len() / 3;
        for p in quad {
            positions.extend_from_slice(&p);
            let mut n = [0.0; 3];
            n[axis] = sign;
            normals.extend_from_slice(&n);
        }
        for i in 0..6 {
            indices.push((base + i) as u16);
        }
    }
    let mut bin = Vec::new();
    let mut push = |bytes: &[u8], target: u32| -> Value {
        let at = bin.len();
        bin.extend_from_slice(bytes);
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        json!({"buffer": 0, "byteOffset": at, "byteLength": bytes.len(), "target": target})
    };
    let f32s = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<_>>();
    let u16s = |v: &[u16]| v.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<_>>();
    let buffer_views = vec![
        push(&f32s(&positions), 34962),
        push(&f32s(&normals), 34962),
        push(&u16s(&indices), 34963),
    ];
    let accessors = vec![
        json!({"bufferView": 0, "componentType": 5126, "count": positions.len() / 3, "type": "VEC3",
               "min": [-0.5, 0.0, -0.5], "max": [0.5, 1.0, 0.5]}),
        json!({"bufferView": 1, "componentType": 5126, "count": normals.len() / 3, "type": "VEC3"}),
        json!({"bufferView": 2, "componentType": 5123, "count": indices.len(), "type": "SCALAR"}),
    ];
    // One material and one mesh per distinct colour, in the order the parts name them.
    let mut colors: Vec<[f64; 3]> = Vec::new();
    for p in parts.iter().filter(|p| p.size.is_some()) {
        if !colors.contains(&p.color) {
            colors.push(p.color);
        }
    }
    let materials: Vec<Value> = colors
        .iter()
        .map(|c| {
            json!({"name": "m", "pbrMetallicRoughness": {
                "baseColorFactor": [c[0], c[1], c[2], 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}})
        })
        .collect();
    let meshes: Vec<Value> = (0..materials.len())
        .map(|m| {
            json!({"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2,
                                   "material": m}]})
        })
        .collect();
    let nodes: Vec<Value> = parts
        .iter()
        .map(|p| {
            let mut node = json!({"name": p.name, "translation": p.at});
            if let Some(size) = p.size {
                node["scale"] = json!(size);
                node["mesh"] = json!(colors.iter().position(|c| *c == p.color).unwrap());
            }
            if let Some(extras) = &p.extras {
                node["extras"] = extras.clone();
            }
            node
        })
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": buffer_views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(
        &serde_json::to_vec(&doc).unwrap(),
        (!bin.is_empty()).then_some(&bin),
    )
    .unwrap()
}

const GUN: [f64; 3] = [0.16, 0.16, 0.17];
const GLASS: [f64; 3] = [0.55, 0.7, 0.85];

/// A soldier 1.8 m tall with `socket_rifle` at its chest.
fn soldier() -> Vec<u8> {
    glb(&[
        Part::cube("body", [0.0, 0.0, 0.0], [0.5, 1.8, 0.3], [0.25, 0.35, 0.2]),
        Part::empty("socket_rifle", [0.0, 1.5, -0.1], json!({})),
    ])
}

/// A rifle in the glTF axes (forward -Z) whose receiver declares the hold and names its rear
/// sight's point, with `socket_rail_top` over the receiver (as `crates/gamecraft-render`'s
/// held tests build it).
fn rifle() -> Vec<u8> {
    glb(&[
        Part::cube("receiver", [0.0, 0.017, -0.1], [0.05, 0.07, 0.5], GUN).extras(json!({
            "gamecraft": {"hold": {"hip_deg": [0.0, 2.0, 4.0], "sight": "rear_sight_point"}}
        })),
        Part::cube("rear_sight", [0.0, 0.06, 0.19], [0.02, 0.055, 0.01], GUN),
        Part::empty("rear_sight_point", [0.0, 0.10, 0.19], json!({})),
        Part::cube("barrel", [0.0, 0.042, -0.425], [0.02, 0.02, 0.15], GUN),
        Part::cube("stock", [0.0, 0.02, 0.205], [0.04, 0.05, 0.11], GUN),
        Part::empty("socket_rail_top", [0.0, 0.083, -0.042], json!({})),
    ])
}

impl Part {
    fn extras(mut self, extras: Value) -> Part {
        self.extras = Some(extras);
        self
    }
}

/// An optic: a tube of four walls with the window of nearly clear glass at its front, and a
/// lens node on the tube's axis declaring `reticle`.
fn optic_of(reticle: Value) -> Vec<u8> {
    let (lo, hi, wall) = (0.019, 0.049, 0.002);
    glb(&[
        Part::cube(
            "wall_top",
            [0.0, hi - wall, -0.004],
            [0.03, 0.002, 0.072],
            GUN,
        ),
        Part::cube("wall_bottom", [0.0, lo, -0.004], [0.03, 0.002, 0.072], GUN),
        Part::cube(
            "wall_left",
            [-0.015, lo + wall, -0.004],
            [0.002, 0.026, 0.072],
            GUN,
        ),
        Part::cube(
            "wall_right",
            [0.013, lo + wall, -0.004],
            [0.002, 0.026, 0.072],
            GUN,
        ),
        Part::empty(
            "lens",
            [0.0, 0.034, -0.039],
            json!({"gamecraft": {"reticle": reticle}}),
        ),
        Part::cube(
            "lens_glass",
            [0.0, lo + wall, -0.039],
            [0.026, 0.026, 0.002],
            GLASS,
        ),
    ])
}

/// The 1x red dot: its lens magnifies nothing.
fn optic_1x() -> Vec<u8> {
    optic_of(json!({"shape": "dot", "radius_moa": 2, "aperture_m": 0.012}))
}

/// The telescopic sight: 4x and an eyepiece 40 mm across, seen from the rifle's own eye
/// relief (the default, 20 cm).
fn optic_4x() -> Vec<u8> {
    optic_of(json!({
        "shape": "dot", "radius_moa": 2, "aperture_m": 0.012,
        "magnification": 4, "eyepiece_diameter_m": 0.04,
    }))
}

/// One picture through the Scout's eyes, aimed as its input says; the whole reply.
fn shot(s: &mut Server, name: &str, focus: Option<u64>) -> Value {
    let mut follow = json!({"entity": "Scout", "view": "first_person"});
    if let Some(focus) = focus {
        follow["focus"] = json!(focus);
    }
    s.reply(
        "view.render",
        json!({"width": WIDTH, "height": HEIGHT, "path": name, "follow": follow}),
    )
}

/// The pixels of the PNG `name` in `dir`, RGBA.
fn pixels(dir: &Temp, name: &str) -> (u32, u32, Vec<u8>) {
    let mut reader =
        png::Decoder::new(std::io::Cursor::new(std::fs::read(dir.path(name)).unwrap()))
            .read_info()
            .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type.samples(), 4, "{name} is not RGBA");
    buf.truncate(info.buffer_size());
    (info.width, info.height, buf)
}

/// The target's blue, lit by the sun and the sky (88, 133, 207 in the picture): bluer than
/// the sky over it, which is paler near the horizon and darker and less blue higher up.
fn is_target(c: [u8; 3]) -> bool {
    let (r, g, b) = (u16::from(c[0]), u16::from(c[1]), u16::from(c[2]));
    b > r + 90 && b > g + 50
}

fn is_black(c: [u8; 3]) -> bool {
    c.iter().all(|v| *v <= 5)
}

/// How many pixels of column `x` and of row `y` are the target's.
fn target_spans(rgba: &[u8], width: usize, x: usize, y: usize) -> (usize, usize) {
    let at = |x: usize, y: usize| {
        let i = (y * width + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let column = (0..HEIGHT).filter(|&yy| is_target(at(x, yy))).count();
    let row = (0..WIDTH).filter(|&xx| is_target(at(xx, y))).count();
    (column, row)
}

/// Copies the evidence pictures to `out/t114-scope-evidence/` at the workspace root.
fn plates(dir: &Temp, names: &[&str]) {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/t114-scope-evidence");
    std::fs::create_dir_all(&out).unwrap();
    for name in names {
        let _ = std::fs::copy(dir.path(name), out.join(format!("cli-scope-{name}")));
    }
}

#[test]
fn a_telescopic_sight_magnifies_the_first_person_view_and_view_render_says_the_field() {
    let dir = Temp::new("sights");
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
    let made = run_in(
        &dir.0,
        &["project", "new", "game", "--id", "game", "--name", "Game"],
    );
    assert_eq!(made.code, 0, "{}", made.err);
    let models = dir.path("game/assets/models");
    std::fs::create_dir_all(&models).unwrap();
    for (name, bytes) in [
        ("soldier.glb", soldier()),
        ("rifle.glb", rifle()),
        ("optic_1x.glb", optic_1x()),
        ("optic_4x.glb", optic_4x()),
    ] {
        std::fs::write(models.join(name), bytes).unwrap();
        std::fs::write(models.join(format!("{name}.license.json")), RECORD).unwrap();
    }
    s.ok("project.open", json!({"path": "game"}));
    // The reticle image of the test's scope: none here (the lens declares no image), so
    // nothing is handed over for it.
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "model", "asset": "models/soldier.glb"}]}),
    );
    // A blue cube of 1 m standing 10 m ahead, its centre at the eye's height.
    s.ok(
        "entity.add",
        json!({"name": "Target", "position": [0, 1.15, -10],
               "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1], "color": TARGET}]}),
    );
    s.ok(
        "attachment.add",
        json!({"entity": "Scout", "socket": "rifle", "asset": "models/rifle.glb"}),
    );
    // What the hosts measure of the optics, as `asset.list` says it.
    let list = s.ok("asset.list", json!({}));
    let asset = |path: &str| {
        list["assets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["path"] == path)
            .unwrap_or_else(|| panic!("{path} is not listed: {list}"))
            .clone()
    };
    let one = asset("models/optic_1x.glb");
    assert_eq!(
        one["held"]["lens"],
        Value::Null,
        "a red dot is no telescope: {one}"
    );
    assert_eq!(one["reticles"][0]["aperture_m"], 0.012);
    assert!(one["reticles"][0].get("magnification").is_none());
    let four = asset("models/optic_4x.glb");
    assert_eq!(four["held"]["lens"]["magnification"], 4.0);
    assert_eq!(four["held"]["lens"]["eyepiece_diameter_m"], 0.04);
    assert!(four["held"]["lens"].get("eye_relief_m").is_none());
    assert_eq!(four["reticles"][0]["magnification"], 4.0);
    assert_eq!(four["reticles"][0]["eyepiece_diameter_m"], 0.04);
    assert!(four["reticles"][0].get("reticle_image").is_none());

    // A warm-up picture first, as the other GPU tests take one.
    let warm = shot(&mut s, "warm.png", None);
    if warm["ok"] != true
        && warm["error"]
            .as_str()
            .is_some_and(|e| e.contains("no GPU was found"))
    {
        assert!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
            "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {}",
            warm["error"]
        );
        println!("skipped: no GPU adapter on this machine");
        assert!(s.finish());
        return;
    }
    assert_eq!(warm["ok"], true, "{warm}");

    let plain = gamecraft_world::Focus::default();
    let tangent = |deg: f64| (deg / 2.0).to_radians().tan();
    let expected = |magnification: f64, focus: f64| {
        gamecraft_render::held::fov_lens_deg(
            70.0,
            1.0,
            focus,
            plain,
            plain,
            Some(&gamecraft_world::held::Lens {
                magnification,
                ..gamecraft_world::held::Lens::PLAIN
            }),
        )
    };
    // The aimed view at 1x with nothing in hand: the reference the scope's picture is
    // measured against (aimed, the rifle's own rear sight and the 1x optic's tube stand in
    // front of the target).
    s.ok(
        "attachment.remove",
        json!({"entity": "Scout", "path": ["rifle"]}),
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.input", json!({"entity": "Scout", "aiming": true}));
    let bare = shot(&mut s, "bare.png", None);
    assert_eq!(bare["ok"], true, "{bare}");
    assert_eq!(
        bare["result"]["camera"]["fov_y_deg"].as_f64().unwrap(),
        70.0 * gamecraft_render::held::AIM_FOV_SHARE
    );
    s.ok("sim.stop", json!({}));
    s.ok(
        "attachment.add",
        json!({"entity": "Scout", "socket": "rifle", "asset": "models/rifle.glb"}),
    );
    let mut names = vec!["warm.png", "bare.png"];
    for (optic, magnification, tag) in [("optic_1x", 1.0, "1x"), ("optic_4x", 4.0, "4x")] {
        let mounted = s.ok(
            "attachment.add",
            json!({"entity": "Scout", "path": ["rifle"], "socket": "rail_top",
                   "asset": &format!("models/{optic}.glb")}),
        );
        assert!(
            mounted["path"].as_array().is_some_and(|p| p.len() == 2),
            "the optic is mounted on the rifle: {mounted}"
        );
        s.ok("sim.start", json!({}));
        s.ok("sim.input", json!({"entity": "Scout", "aiming": true}));
        // Aimed: the field is the aimed one through the lens; the focus narrows what is left;
        // at the hip the lens does nothing.
        let aimed = shot(&mut s, &format!("{tag}-aimed.png"), None);
        assert_eq!(aimed["ok"], true, "{aimed}");
        assert_eq!(
            aimed["result"]["problems"],
            json!([]),
            "{}",
            aimed["result"]["problems"]
        );
        let fov = aimed["result"]["camera"]["fov_y_deg"].as_f64().unwrap();
        let want = expected(magnification, 0.0);
        assert!(
            (fov - want).abs() < 1e-9,
            "{tag}: the field is {fov}, not {want}"
        );
        let focused = shot(&mut s, &format!("{tag}-focused.png"), Some(1));
        let fov = focused["result"]["camera"]["fov_y_deg"].as_f64().unwrap();
        let want = expected(magnification, 1.0);
        assert!(
            (fov - want).abs() < 1e-9,
            "{tag} focused: the field is {fov}, not {want}"
        );
        s.ok("sim.input", json!({"entity": "Scout", "aiming": false}));
        let hip = shot(&mut s, &format!("{tag}-hip.png"), None);
        assert_eq!(
            hip["result"]["camera"]["fov_y_deg"], 70.0,
            "{tag} at the hip: {hip}"
        );
        s.ok("sim.stop", json!({}));
        s.ok(
            "attachment.remove",
            json!({"entity": "Scout", "path": ["rifle", "rail_top"]}),
        );
        for name in ["aimed", "focused", "hip"] {
            names.push(&*format!("{tag}-{name}.png").leak());
        }
    }
    // The 4x lens over the 1x optic: the field is 61.6 degrees at 1x and a quarter of its
    // tangent at 4x, 16.9 degrees; the focus leaves 0.67 of each.
    assert!(
        (expected(1.0, 0.0) - 61.6).abs() < 1e-9,
        "{}",
        expected(1.0, 0.0)
    );
    assert!(
        (expected(4.0, 0.0) - 16.95).abs() < 0.01,
        "{}",
        expected(4.0, 0.0)
    );
    assert!((expected(1.0, 1.0) - 61.6 * gamecraft_world::held::FOCUS_ZOOM_DEFAULT).abs() < 1e-9);
    assert!(
        (expected(4.0, 1.0) - expected(4.0, 0.0) * gamecraft_world::held::FOCUS_ZOOM_DEFAULT).abs()
            < 1e-9
    );
    assert!(s.finish());

    // The plates before any count is judged: a failed count has them to look at.
    plates(&dir, &names);
    // The target spans four times the pixels through the scope: 60 pixels at 1x, 242 at 4x
    // over 720 lines (its front face 10 m ahead, half a metre either side of the line).
    let (one_h, one_w) = {
        let (w, h, rgba) = pixels(&dir, "bare.png");
        assert_eq!((w as usize, h as usize), (WIDTH, HEIGHT));
        target_spans(&rgba, w as usize, WIDTH / 2, HEIGHT / 2)
    };
    let (four_h, four_w) = {
        let (w, h, rgba) = pixels(&dir, "4x-aimed.png");
        assert_eq!((w as usize, h as usize), (WIDTH, HEIGHT));
        target_spans(&rgba, w as usize, WIDTH / 2, HEIGHT / 2)
    };
    let px = |fov: f64| HEIGHT as f64 * (0.5 / 10.0_f64).atan().tan() / tangent(fov);
    let (want_one, want_four) = (px(expected(1.0, 0.0)), px(expected(4.0, 0.0)));
    assert!(
        (want_one - 60.4).abs() < 0.5 && (want_four - 241.6).abs() < 0.5,
        "{want_one}, {want_four}"
    );
    assert!(
        (one_h as f64 - want_one).abs() <= 4.0 && (one_w as f64 - want_one).abs() <= 4.0,
        "at 1x the target is {want_one} pixels, counted {one_h} by {one_w}"
    );
    assert!(
        (four_h as f64 - want_four).abs() <= 16.0 && (four_w as f64 - want_four).abs() <= 16.0,
        "at 4x the target is {want_four} pixels, counted {four_h} by {four_w}"
    );
    let ratio = four_h as f64 / one_h as f64;
    assert!(
        (3.6..4.4).contains(&ratio),
        "the magnification is {ratio}, not 4"
    );
    // The eyepiece of the scope (40 mm across from the rifle's relief of 20 cm) is a disc of
    // tan(atan(0.02 / 0.2)) / tan(half the field) x 360 = 242 pixels of radius: the corners
    // of the picture are black, the target in the middle is seen through the eyepiece.
    let (_, _, rgba) = pixels(&dir, "4x-aimed.png");
    let at = |x: usize, y: usize| {
        let i = (y * WIDTH + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    for (x, y) in [
        (2, 2),
        (WIDTH - 3, 2),
        (2, HEIGHT - 3),
        (WIDTH - 3, HEIGHT - 3),
    ] {
        assert!(
            is_black(at(x, y)),
            "the corner {x}, {y} is black: {:?}",
            at(x, y)
        );
    }
    // The lens declares no image of a reticle: its dot is the reticle, on the sight line,
    // though the optic's own model is out of the picture; around it, the target.
    let (r, _, b) = (
        u16::from(at(WIDTH / 2, HEIGHT / 2)[0]),
        0,
        u16::from(at(WIDTH / 2, HEIGHT / 2)[2]),
    );
    assert!(
        r > 150 && r > b + 80,
        "the dot is on the sight line: {:?}",
        at(WIDTH / 2, HEIGHT / 2)
    );
    assert!(
        is_target(at(WIDTH / 2 + 12, HEIGHT / 2)) && is_target(at(WIDTH / 2, HEIGHT / 2 + 12)),
        "the target shows around the dot"
    );
    // At the hip nothing is drawn over the picture.
    let (_, _, rgba) = pixels(&dir, "4x-hip.png");
    let at = |x: usize, y: usize| {
        let i = (y * WIDTH + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    assert!(
        !is_black(at(2, 2)) && !is_black(at(WIDTH - 3, HEIGHT - 3)),
        "the hip picture has no eyepiece"
    );
}
