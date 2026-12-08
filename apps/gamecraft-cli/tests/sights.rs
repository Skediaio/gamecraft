//! Sights through the protocol, on a GPU: `view.render` through a character's eyes aimed
//! through a telescopic sight reports the magnified field of view (a 4x lens narrows the
//! aimed field through the tangent: `docs/design/held-weapon.md`, *Magnification*), the focus
//! narrows what is left, and a lens that magnifies nothing leaves the aimed field as it was.
//! `asset.list` says what the lens declares. The pictures show an object four times as many
//! pixels through the scope as through the 1x optic, the eyepiece's dark edge over the
//! picture and the optic's own model left out; they are kept as
//! `out/t114-scope-evidence/cli-scope-*.png` at the workspace root, to look at.
//!
//! Through the eyes of a body lying on the ground a picture rests what it carries at the
//! height of its sight, as the window does: the stills of that are kept in
//! `GAMECRAFT_OUT_DIR` as `render-held-*.png`.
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
use gamecraft_math::{DMat4, DVec3};
use gamecraft_render::held::{Held, root_frame};
use gamecraft_world::held::Hold;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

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
/// The magenta of a test weapon that must be told from everything around it: the target is
/// blue, the soldier green and the ground the terrain's own colour.
const MAGENTA: [f64; 3] = [0.9, 0.0, 0.9];

/// A soldier 1.8 m tall with `socket_rifle` at its chest.
fn soldier() -> Vec<u8> {
    glb(&[
        Part::cube("body", [0.0, 0.0, 0.0], [0.5, 1.8, 0.3], [0.25, 0.35, 0.2]),
        Part::empty("socket_rifle", [0.0, 1.5, -0.1], json!({})),
    ])
}

/// A rifle in the glTF axes (forward -Z) whose receiver declares the hold and names its rear
/// sight's point, with `socket_rail_top` over the receiver (as `crates/gamecraft-render`'s
/// held tests build it): its parts' colour `color`.
fn rifle_in(color: [f64; 3]) -> Vec<u8> {
    glb(&[
        Part::cube("receiver", [0.0, 0.017, -0.1], [0.05, 0.07, 0.5], color).extras(json!({
            "gamecraft": {"hold": {"hip_deg": [0.0, 2.0, 4.0], "sight": "rear_sight_point"}}
        })),
        Part::cube("rear_sight", [0.0, 0.06, 0.19], [0.02, 0.055, 0.01], color),
        Part::empty("rear_sight_point", [0.0, 0.10, 0.19], json!({})),
        Part::cube("barrel", [0.0, 0.042, -0.425], [0.02, 0.02, 0.15], color),
        Part::cube("stock", [0.0, 0.02, 0.205], [0.04, 0.05, 0.11], color),
        Part::empty("socket_rail_top", [0.0, 0.083, -0.042], json!({})),
    ])
}

/// The rifle in the gun's grey.
fn rifle() -> Vec<u8> {
    rifle_in(GUN)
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

/// Copies the evidence pictures to `out/t114-scope-evidence/<folder>/` at the workspace
/// root (the root of that folder for an empty `folder`).
fn plates(dir: &Temp, folder: &str, names: &[&str]) {
    let out = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../out/t114-scope-evidence")
        .join(folder);
    std::fs::create_dir_all(&out).unwrap();
    for name in names {
        let _ = std::fs::copy(dir.path(name), out.join(format!("cli-scope-{name}")));
    }
}

/// A pack: a red box of 30 cm, to mount on a body's `socket_rifle` (the chest). By the rule
/// from its size it is drawn to 182 m of the reference view (`asset.list` says so, and the
/// test reads it from there).
fn pack() -> Vec<u8> {
    glb(&[Part::cube(
        "pack",
        [0.0, 0.0, 0.0],
        [0.3, 0.3, 0.3],
        [0.8, 0.1, 0.1],
    )])
}

/// The project of these tests in `dir`, open in `s`: a flat terrain 64 m across, the Scout at
/// the origin with the example soldier's body, a blue cube of 1 m standing 10 m ahead of it
/// (its centre at the eye's height) and the rifle in its hands. The reticle image of the
/// test's scope: none (the lens declares no image), so nothing is handed over for it.
fn scene(dir: &Temp, s: &mut Server) {
    scene_with(dir, s, &[]);
}

/// [`scene`] with more model files beside the rest, `(file, bytes)` under `assets/models/`,
/// written before the project opens.
fn scene_with(dir: &Temp, s: &mut Server, extra: &[(&str, Vec<u8>)]) {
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
        ("pack.glb", pack()),
    ] {
        std::fs::write(models.join(name), bytes).unwrap();
        std::fs::write(models.join(format!("{name}.license.json")), RECORD).unwrap();
    }
    for (name, bytes) in extra {
        std::fs::write(models.join(name), bytes).unwrap();
        std::fs::write(models.join(format!("{name}.license.json")), RECORD).unwrap();
    }
    s.ok("project.open", json!({"path": "game"}));
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Scout", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "model", "asset": "models/soldier.glb"}]}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Target", "position": [0, 1.15, -10],
               "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1], "color": TARGET}]}),
    );
    s.ok(
        "attachment.add",
        json!({"entity": "Scout", "socket": "rifle", "asset": "models/rifle.glb"}),
    );
}

/// A server with the automation roots in `dir`.
fn serve(dir: &Temp) -> Server {
    let root = dir.0.display().to_string();
    Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    )
}

/// A warm-up picture through the Scout's eyes, as the other GPU tests take one: `false` when
/// this machine has no GPU adapter (the server is finished then, and the test returns).
fn warmed(mut s: Server) -> Option<Server> {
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
        return None;
    }
    assert_eq!(warm["ok"], true, "{warm}");
    Some(s)
}

#[test]
fn a_telescopic_sight_magnifies_the_first_person_view_and_view_render_says_the_field() {
    let dir = Temp::new("sights");
    let mut s = serve(&dir);
    scene(&dir, &mut s);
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
    let Some(mut s) = warmed(s) else {
        return;
    };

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
    plates(&dir, "", &names);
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

/// One picture of the Scout in the third person at the clock's 0; the whole reply.
fn third(s: &mut Server, name: &str) -> Value {
    s.reply(
        "view.render",
        json!({"width": WIDTH, "height": HEIGHT, "path": name, "time_s": 0,
               "follow": {"entity": "Scout", "view": "third_person"}}),
    )
}

/// One picture through the Scout's eyes at the clock's 0; the whole reply.
fn shot_at_zero(s: &mut Server, name: &str) -> Value {
    s.reply(
        "view.render",
        json!({"width": WIDTH, "height": HEIGHT, "path": name, "time_s": 0,
               "follow": {"entity": "Scout", "view": "first_person"}}),
    )
}

/// The mean luma (0 to 255) of a picture: the whole of it, or the square of half-width
/// `half` round (`cx`, `cy`).
fn mean_luma(rgba: &[u8], window: Option<(usize, usize, usize)>) -> f64 {
    let mut sum = 0u64;
    let mut n = 0u64;
    for (i, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if let Some((cx, cy, half)) = window {
            let (x, y) = (i % WIDTH, i / WIDTH);
            if x < cx - half || x > cx + half || y < cy - half || y > cy + half {
                continue;
            }
        }
        sum += u64::from(px[0]) + u64::from(px[1]) + u64::from(px[2]);
        n += 1;
    }
    sum as f64 / (3.0 * n.max(1) as f64)
}

/// How many pixels of two pictures differ by more than a little.
fn differing(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count()
}

/// How many pixels of a picture are black.
fn black(rgba: &[u8]) -> usize {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|px| is_black([px[0], px[1], px[2]]))
        .count()
}

fn at(rgba: &[u8], x: usize, y: usize) -> [u8; 3] {
    let i = (y * WIDTH + x) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

const CORNERS: [(usize, usize); 4] = [
    (2, 2),
    (WIDTH - 3, 2),
    (2, HEIGHT - 3),
    (WIDTH - 3, HEIGHT - 3),
];

/// The eyepiece of a telescopic sight belongs to the view that looks through it alone: after
/// a picture through the scope, a third-person picture of the same character, still aiming
/// its scoped rifle, has no black disc over it (it is the picture taken before the scope was
/// looked through), and neither has one with nothing left in its hands. Before 2026-12-06
/// the frame of the lens stayed over every later picture of the renderer that did not look
/// through it.
#[test]
fn the_eyepiece_is_drawn_by_the_view_that_looks_through_it_alone() {
    let dir = Temp::new("sights-frame");
    let mut s = serve(&dir);
    scene(&dir, &mut s);
    let Some(mut s) = warmed(s) else {
        return;
    };
    let mounted = s.ok(
        "attachment.add",
        json!({"entity": "Scout", "path": ["rifle"], "socket": "rail_top",
               "asset": "models/optic_4x.glb"}),
    );
    assert!(
        mounted["path"].as_array().is_some_and(|p| p.len() == 2),
        "the optic is mounted on the rifle: {mounted}"
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.input", json!({"entity": "Scout", "aiming": true}));
    // The reference: the Scout in the third person, aiming its rifle, before any lens was
    // looked through.
    let before = third(&mut s, "third-before.png");
    assert_eq!(before["ok"], true, "{before}");
    // Through the scope: the eyepiece's black over the picture.
    let scoped = shot_at_zero(&mut s, "scoped.png");
    assert_eq!(scoped["ok"], true, "{scoped}");
    // The third person again, the rifle still in its hands: no eyepiece.
    let after = third(&mut s, "third-after.png");
    assert_eq!(after["ok"], true, "{after}");
    assert_eq!(
        after["result"]["problems"],
        json!([]),
        "{}",
        after["result"]["problems"]
    );
    // With nothing in its hands any more (the optic on the rifle goes with it): no eyepiece
    // either.
    s.ok(
        "attachment.remove",
        json!({"entity": "Scout", "path": ["rifle"], "cascade": true}),
    );
    let empty_handed = third(&mut s, "third-empty-handed.png");
    assert_eq!(empty_handed["ok"], true, "{empty_handed}");
    s.ok("sim.stop", json!({}));
    assert!(s.finish());
    // The plates before any count is judged: a failed count has them to look at.
    plates(
        &dir,
        "lenslod",
        &[
            "scoped.png",
            "third-before.png",
            "third-after.png",
            "third-empty-handed.png",
        ],
    );

    // The picture through the scope: black outside the eyepiece.
    let (_, _, through) = pixels(&dir, "scoped.png");
    for (x, y) in CORNERS {
        assert!(
            is_black(at(&through, x, y)),
            "through the scope the corner {x}, {y} is not black: {:?}",
            at(&through, x, y)
        );
    }
    // The third person after it: the picture taken before the scope was looked through.
    let (_, _, reference) = pixels(&dir, "third-before.png");
    let (_, _, then) = pixels(&dir, "third-after.png");
    for (x, y) in CORNERS {
        assert!(
            !is_black(at(&then, x, y)),
            "the third person after the scope has a black corner {x}, {y}: the eyepiece \
             stayed over the picture ({:?})",
            at(&then, x, y)
        );
    }
    let centre = Some((WIDTH / 2, HEIGHT / 2, 64));
    let (was, is) = (mean_luma(&reference, centre), mean_luma(&then, centre));
    assert!(
        (was - is).abs() <= 2.0,
        "the centre of the third person: luma {is} after the scope, {was} before"
    );
    let (was, is) = (mean_luma(&reference, None), mean_luma(&then, None));
    assert!(
        (was - is).abs() <= 2.0,
        "the whole of the third person: luma {is} after the scope, {was} before"
    );
    let changed = differing(&reference, &then);
    assert!(
        changed * 200 <= WIDTH * HEIGHT,
        "{changed} pixels of the third person changed after the scope was looked through"
    );
    // With nothing in its hands: no black over the picture.
    let (_, _, bare) = pixels(&dir, "third-empty-handed.png");
    for (x, y) in CORNERS {
        assert!(
            !is_black(at(&bare, x, y)),
            "the third person with nothing held has a black corner {x}, {y}"
        );
    }
    let black = black(&bare);
    assert!(
        black * 200 < WIDTH * HEIGHT,
        "{black} black pixels with nothing held and no lens looked through"
    );
}

/// The row of `asset` in the models a `view.render` reply reports.
fn model_row<'a>(reply: &'a Value, asset: &str) -> &'a Value {
    reply["result"]["stats"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["asset"] == asset)
        .unwrap_or_else(|| {
            panic!(
                "{asset} is not among the models: {}",
                reply["result"]["stats"]
            )
        })
}

/// What a lens shows far away is what the aimed eye shows as many times nearer
/// (`docs/decisions.md`, *2026-12-06: A view's field of view scales every distance of
/// detail*): through the protocol, three men with a red pack on the chest stand 75, 300 and
/// 800 m ahead. To the aimed eye at 1x (61.6 degrees) only the nearest pack is within its
/// draw distance (182 m of the rule's reference view). Through the 4x scope (16.9 degrees, a
/// quarter of the tangent) the pack 300 m away is drawn too, as it is 75 m away to the eye;
/// the one 800 m away is not, beyond the lens's reach: the cap stays. Before 2026-12-06 the
/// distances were metres of every view, and the pack 300 m away was not drawn through the
/// scope.
#[test]
fn a_lens_shows_at_300_m_what_the_aimed_eye_shows_at_75_m() {
    let dir = Temp::new("sights-lens");
    let mut s = serve(&dir);
    scene(&dir, &mut s);
    let Some(mut s) = warmed(s) else {
        return;
    };
    // A larger flat ground than the other tests': the men stand to 800 m away. Without the
    // blue cube, which would cover them through the scope; the three stand a little apart, so
    // that in the pictures each is its own figure.
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 2048, "cell_m": 8}),
    );
    s.ok("entity.remove", json!({"id": "Target"}));
    for (name, x, z) in [("Near", 0, -75), ("Far", 3, -300), ("Beyond", -8, -800)] {
        s.ok(
            "entity.add",
            json!({"name": name, "at": [x, z], "components": [
                {"type": "model", "asset": "models/soldier.glb"}]}),
        );
        s.ok(
            "attachment.add",
            json!({"entity": name, "socket": "rifle", "asset": "models/pack.glb"}),
        );
    }
    let list = s.ok("asset.list", json!({}));
    let draw_m = list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == "models/pack.glb")
        .unwrap()["draw_distance_m"]
        .as_f64()
        .unwrap();
    println!("the pack draws to {draw_m} m of the reference view");
    assert!((170.0..195.0).contains(&draw_m), "{draw_m}");
    // What a view of `field` degrees shows at `metres` is what the reference view shows at
    // `metres` times the tangent of half its field over the tangent of half the reference's.
    let reference = |deg: f64| (deg / 2.0).to_radians().tan() / 30.0f64.to_radians().tan();
    for (metres, field) in [(75.0, 61.6), (300.0, 16.95)] {
        let as_far = metres * reference(field);
        println!("{metres} m at {field} degrees are {as_far} m of the reference view");
        assert!(as_far < draw_m, "{as_far} against {draw_m}");
    }
    // ... and both caps stay: the pack 300 m away is beyond the eye's reach, the one 800 m
    // away beyond the lens's.
    assert!(300.0 * reference(61.6) > draw_m && 800.0 * reference(16.95) > draw_m);

    // The aimed eye at 1x: nothing in hand.
    s.ok(
        "attachment.remove",
        json!({"entity": "Scout", "path": ["rifle"]}),
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.input", json!({"entity": "Scout", "aiming": true}));
    let bare = shot(&mut s, "men-bare.png", None);
    assert_eq!(bare["ok"], true, "{bare}");
    let pack = model_row(&bare, "models/pack.glb");
    println!("to the eye at 1x: {pack}");
    assert_eq!(pack["instances"], 3);
    assert_eq!(
        (pack["drawn"].as_u64(), pack["culled"].as_u64()),
        (Some(1), Some(2)),
        "to the aimed eye only the nearest pack is drawn: {pack}"
    );
    // Through the 4x scope.
    s.ok(
        "attachment.add",
        json!({"entity": "Scout", "socket": "rifle", "asset": "models/rifle.glb"}),
    );
    s.ok(
        "attachment.add",
        json!({"entity": "Scout", "path": ["rifle"], "socket": "rail_top",
               "asset": "models/optic_4x.glb"}),
    );
    let scoped = shot(&mut s, "men-scoped.png", None);
    assert_eq!(scoped["ok"], true, "{scoped}");
    let fov = scoped["result"]["camera"]["fov_y_deg"].as_f64().unwrap();
    assert!((fov - 16.95).abs() < 0.01, "the field is {fov}");
    let pack = model_row(&scoped, "models/pack.glb");
    println!("through the 4x scope: {pack}");
    assert_eq!(pack["instances"], 3);
    assert_eq!(
        (pack["drawn"].as_u64(), pack["culled"].as_u64()),
        (Some(2), Some(1)),
        "through the scope the packs 75 m and 300 m away are drawn, the one 800 m away is not: {pack}"
    );
    s.ok("sim.stop", json!({}));
    assert!(s.finish());
    plates(&dir, "lenslod", &["men-bare.png", "men-scoped.png"]);
}

/// Whether a pixel is the test weapon's magenta: red and blue well over the green, whatever
/// the light (a face in the sun or in the sky's shade).
fn is_magenta(c: [u8; 3]) -> bool {
    let (r, g, b) = (i32::from(c[0]), i32::from(c[1]), i32::from(c[2]));
    r > 45 && b > 45 && r > g + 30 && b > g + 30
}

/// Whether two pictures differ at a pixel by more than a little.
fn differs(a: &[u8], b: &[u8], x: usize, y: usize) -> bool {
    let i = (y * WIDTH + x) * 4;
    (0..3).any(|k| a[i + k].abs_diff(b[i + k]) >= 24)
}

/// The pixel a point of the weapon is seen at through `camera`: `point` is in the weapon's
/// own axes, on the frame `root` ([`root_frame`]); the renderer's own projection says where
/// the camera shows it. `None` outside the picture (or behind the eye).
fn seen_at(camera: &Value, root: DMat4, point: [f64; 3]) -> Option<(usize, usize)> {
    let v = |k: &str| -> DVec3 {
        let a = &camera[k];
        DVec3::new(
            a[0].as_f64().unwrap(),
            a[1].as_f64().unwrap(),
            a[2].as_f64().unwrap(),
        )
    };
    let camera = gamecraft_render::Camera {
        position: v("position").to_array(),
        target: v("target").to_array(),
        fov_y_deg: camera["fov_y_deg"].as_f64().unwrap(),
    };
    let [x, y] = camera.project(
        root.transform_point3(DVec3::from_array(point)).to_array(),
        WIDTH as f64 / HEIGHT as f64,
    )?;
    let column = ((x + 1.0) * 0.5 * WIDTH as f64).round();
    let row = ((1.0 - y) * 0.5 * HEIGHT as f64).round();
    Some((
        usize::try_from(column as isize)
            .ok()
            .filter(|c| *c < WIDTH)?,
        usize::try_from(row as isize).ok().filter(|r| *r < HEIGHT)?,
    ))
}

/// Copies stills of `dir` to `GAMECRAFT_OUT_DIR` under the names given, for a person to look
/// at (CI collects that folder as the `pictures-<shard>` artifact); nothing without it.
fn keep(dir: &Temp, stills: &[(&str, &str)]) {
    let Some(out) = std::env::var_os("GAMECRAFT_OUT_DIR") else {
        return;
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    for (name, kept) in stills {
        std::fs::copy(dir.path(name), out.join(kept)).unwrap();
    }
}

/// Through the eyes of a body lying on the ground, a picture rests what it carries at the
/// height of its sight, as the window does (`docs/design/held-weapon.md`, *Lying*): on the
/// elbows the eye is 0.33 m up, and the weapon's receiver is level with the horizon line,
/// whole in the view, where a standing body carries it 20 cm under the eye and the lower
/// half of it is under the ground. Until 2026-12-08 `view.render` did not hand the renderer
/// the body's lie share (only the window worked it out), so a still of a lying character drew
/// the weapon where a standing body holds it (found by the weapon-stance work, PR #13). The
/// same picture without the weapon says where the weapon is: where the two differ. The
/// stills are kept as `render-held-standing.png`, `render-held-prone.png` and
/// `render-held-prone-bare.png`.
#[test]
fn a_picture_through_a_lying_body_s_eyes_rests_its_weapon_at_its_sight() {
    let dir = Temp::new("sights-prone");
    let mut s = serve(&dir);
    scene_with(&dir, &mut s, &[("rifle_magenta.glb", rifle_in(MAGENTA))]);
    let Some(mut s) = warmed(s) else {
        return;
    };
    // The magenta rifle in the Scout's hands, in place of the grey one.
    s.ok(
        "attachment.remove",
        json!({"entity": "Scout", "path": ["rifle"]}),
    );
    s.ok(
        "attachment.add",
        json!({"entity": "Scout", "socket": "rifle", "asset": "models/rifle_magenta.glb"}),
    );
    s.ok("sim.start", json!({}));
    let standing = shot(&mut s, "standing.png", None);
    assert_eq!(standing["ok"], true, "{standing}");
    let up = standing["result"]["camera"]["position"][1]
        .as_f64()
        .unwrap();
    assert!(
        (up - 1.65).abs() < 1e-6,
        "standing, the eye is 1.65 m up: {up}"
    );
    // Prone, up on the elbows, in time (the body goes down at its stated rate).
    s.ok("sim.input", json!({"entity": "Scout", "stance": "prone"}));
    s.ok("sim.step", json!({"ticks": 150}));
    let state = s.ok("sim.state", json!({"for": "Scout"}));
    let scout = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Scout")
        .unwrap();
    let prone = shot(&mut s, "prone.png", None);
    assert_eq!(prone["ok"], true, "{prone}");
    assert_eq!(
        prone["result"]["problems"],
        json!([]),
        "{}",
        prone["result"]["problems"]
    );
    // The same picture with empty hands, at the same tick: where the two differ, the weapon
    // is.
    s.ok(
        "attachment.remove",
        json!({"entity": "Scout", "path": ["rifle"]}),
    );
    let bare = shot(&mut s, "bare.png", None);
    assert_eq!(bare["ok"], true, "{bare}");
    assert_eq!(
        prone["result"]["camera"], bare["result"]["camera"],
        "the camera does not move when the weapon goes"
    );
    assert!(s.finish());
    keep(
        &dir,
        &[
            ("standing.png", "render-held-standing.png"),
            ("prone.png", "render-held-prone.png"),
            ("bare.png", "render-held-prone-bare.png"),
        ],
    );

    // The eye on the elbows: 0.33 m over the ground (the upright share of 1.65 m), as the
    // simulation says of it, and level.
    let camera = &prone["result"]["camera"];
    let eye = DVec3::new(
        camera["position"][0].as_f64().unwrap(),
        camera["position"][1].as_f64().unwrap(),
        camera["position"][2].as_f64().unwrap(),
    );
    let own = scout["eye"].as_array().unwrap();
    let own_y = own[1].as_f64().unwrap();
    assert!(
        (eye.y - 0.33).abs() < 0.01,
        "on the elbows: {eye:?} ({own_y})"
    );
    assert!(
        (eye.y - own_y).abs() < 1e-9,
        "{eye:?} against the simulation's {own_y}"
    );
    let target = DVec3::new(
        camera["target"][0].as_f64().unwrap(),
        camera["target"][1].as_f64().unwrap(),
        camera["target"][2].as_f64().unwrap(),
    );
    assert!((target.y - eye.y).abs() < 1e-6, "looking level: {target:?}");
    // The hold the rifle declares (its receiver's `extras.gamecraft.hold`): the hip pose's
    // defaults, and its rear sight's point 10 cm over the origin and 19 cm behind it.
    let hold = Hold {
        sight_m: [0.0, 0.10, 0.19],
        ..Hold::default()
    };
    let ahead = target - eye;
    let resting = root_frame(eye, ahead, Held::settled(false).lying(1.0), &hold).unwrap();
    let carried = root_frame(eye, ahead, Held::settled(false), &hold).unwrap();
    // Points on the weapon in its own axes, well inside a face (the eye looks down on the
    // top faces at a grazing angle, so they are a thin band of rows far from the eye): the
    // top of the receiver near its rear and further along, the top of the barrel, and the
    // receiver's left side.
    let tops = [
        [0.0, 0.087, -0.1],
        [0.0, 0.087, -0.2],
        [0.0, 0.052, -0.425],
        [-0.025, 0.052, -0.2],
    ];
    let (w, h, armed) = pixels(&dir, "prone.png");
    assert_eq!((w as usize, h as usize), (WIDTH, HEIGHT));
    let (_, _, empty_handed) = pixels(&dir, "bare.png");
    let mut magenta = 0;
    for p in tops {
        let Some(pixel) = seen_at(camera, resting, p) else {
            panic!("the resting weapon's {p:?} is not in the picture");
        };
        let (c, free) = (
            at(&armed, pixel.0, pixel.1),
            at(&empty_handed, pixel.0, pixel.1),
        );
        println!("resting {p:?} at {pixel:?}: {c:?}, without the weapon {free:?}");
        assert!(
            differs(&armed, &empty_handed, pixel.0, pixel.1),
            "the resting weapon's {p:?} is not drawn at {pixel:?}: {c:?} against {free:?}"
        );
        magenta += usize::from(is_magenta(c));
    }
    assert!(
        magenta >= 3,
        "{magenta} of the resting weapon's four points are its colour"
    );
    // The same points of the weapon carried 20 cm under the eye, as a standing body holds
    // it: none of it is there in the lying body's picture (the ground is, and under the
    // weapon its shadow, which is not magenta).
    let mut checked = 0;
    for p in [tops[0], tops[1], tops[3]] {
        let Some(pixel) = seen_at(camera, carried, p) else {
            continue;
        };
        let c = at(&armed, pixel.0, pixel.1);
        println!("carried low {p:?} at {pixel:?}: {c:?}");
        assert!(
            !is_magenta(c),
            "the weapon is drawn 20 cm under the eye, as a standing body carries it: \
             {p:?} at {pixel:?}: {c:?}"
        );
        checked += 1;
    }
    assert!(
        checked == 3,
        "{checked} of the low weapon's points were in the picture"
    );
}
