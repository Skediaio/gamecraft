//! An attachment keeps its model's textures in a picture of `view.render` (the CLI's pictures,
//! on whatever adapter there is): a panel whose base colour is a checker texture, mounted on
//! a post with `attachment.add` after a first picture, draws both colours of the checker over
//! the box its faces fill on the screen, and the same panel standing as an entity of its own
//! gives the same picture, within the renderer's dither. Once with the image in the pack's
//! texture store (a model imported with `asset.import` refers to it there, as a pack built with
//! the engine does) and once embedded in the GLB. A game asked for it on showcase.10: its
//! mounted stock seemed to draw in its base colour only. That is the stock's data, not the
//! engine: where its UVs lie, its base colour map is one colour (sRGB 30), and these tests
//! hold that an attachment's maps arrive. The pictures are kept as
//! `out/attachment-textures-<store|embedded>-<bare|mounted|plain>.png` at the workspace root,
//! to look at.
//!
//! Without an adapter the tests print one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`,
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
use std::path::Path;

/// The two colours of the checker, sRGB: a red and a green, far apart after the sun and the
/// tone mapping (the sky behind the panel and the grey post are neither).
const RED: [u8; 3] = [220, 40, 40];
const GREEN: [u8; 3] = [40, 200, 40];
const RECORD: &str = r#"{"license": "CC0-1.0", "author": "The GameCraft project", "source_url": "https://example.org/models"}"#;

/// The size of every picture.
const WIDTH: usize = 320;
const HEIGHT: usize = 180;
/// The post's height: the panel is mounted on the top of it.
const POST_HEIGHT_M: f64 = 0.5;
/// The panel's side; it stands on its origin, so mounted it spans 0.5 to 0.9 m up.
const PANEL_SIDE_M: f64 = 0.4;
/// Where every picture is taken from: `CAMERA_DISTANCE_M` in front of the panel, at
/// `CAMERA_HEIGHT_M`, looking at the panel's middle.
const CAMERA_HEIGHT_M: f64 = 0.7;
const CAMERA_DISTANCE_M: f64 = 1.5;
const FOV_Y_DEG: u64 = 50;

/// Where every picture is taken from: in front of the panel, at its height.
fn camera() -> Value {
    json!({"position": [0, CAMERA_HEIGHT_M, CAMERA_DISTANCE_M], "target": [0, CAMERA_HEIGHT_M, 0],
           "fov_y_deg": FOV_Y_DEG})
}

/// The tangent of half the field of view: tan(25 degrees), written out (the standard
/// library's tangent is not to be called).
const TAN_HALF_FOV: f64 = 0.466_307_658_154_998_6;

/// Where the world point `x`, `y` on the panel's plane (z = 0) comes on the picture of
/// [`camera`]: x from the left and y from the top, in pixels. The camera looks straight down
/// -Z with the world's up, so a point's place is its x and its height over the camera's,
/// over its distance, each over the tangent of half the field of view (times the aspect for x).
fn on_screen(x: f64, y: f64) -> (f64, f64) {
    let aspect = WIDTH as f64 / HEIGHT as f64;
    let scale = CAMERA_DISTANCE_M * TAN_HALF_FOV;
    (
        (x / (scale * aspect) + 1.0) * (WIDTH as f64 / 2.0),
        (1.0 - (y - CAMERA_HEIGHT_M) / scale) * (HEIGHT as f64 / 2.0),
    )
}

/// The rows and columns of the picture that the panel's faces fill: its projection as the
/// camera sees it, three pixels in from the edges (a face's edge pixels blend with what is
/// behind it). The same box mounted and as an entity of its own: the mount has no turn.
fn panel_box() -> (usize, usize, usize, usize) {
    const MARGIN: f64 = 3.0;
    let (x0, y0) = on_screen(-PANEL_SIDE_M / 2.0, POST_HEIGHT_M + PANEL_SIDE_M);
    let (x1, y1) = on_screen(PANEL_SIDE_M / 2.0, POST_HEIGHT_M);
    (
        (x0 + MARGIN).ceil() as usize,
        (x1 - MARGIN).floor() as usize,
        (y0 + MARGIN).ceil() as usize,
        (y1 - MARGIN).floor() as usize,
    )
}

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

/// A PNG of 16 x 16 pixels: a checker of 2 x 2 squares, `a` and `b`.
fn checker(a: [u8; 3], b: [u8; 3]) -> Vec<u8> {
    const SIDE: usize = 16;
    let mut rgba = Vec::with_capacity(SIDE * SIDE * 4);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let c = if (x < SIDE / 2) == (y < SIDE / 2) {
                a
            } else {
                b
            };
            rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }
    gamecraft_render::encode_png(&rgba, SIDE as u32, SIDE as u32).unwrap()
}

/// A GLB from its glTF document and its binary buffer.
fn glb(doc: Value, bin: &[u8]) -> Vec<u8> {
    gamecraft_project::textures::pack_glb(
        &serde_json::to_vec(&doc).unwrap(),
        (!bin.is_empty()).then_some(bin),
    )
    .unwrap()
}

/// The bytes of the accessors of one mesh as a triangle list: positions, normals and UVs (the
/// UVs empty when the mesh has none), and the indices; each a buffer view over buffer 0.
fn views(
    positions: &[f32],
    normals: &[f32],
    uvs: &[f32],
    indices: &[u16],
) -> (Vec<Value>, Vec<Value>, Vec<u8>) {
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
    let mut buffer_views = vec![
        push(&f32s(positions), 34962),
        push(&f32s(normals), 34962),
        push(&u16s(indices), 34963),
    ];
    let mut accessors = vec![
        json!({"bufferView": 0, "componentType": 5126, "count": positions.len() / 3, "type": "VEC3",
               "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0]}),
        json!({"bufferView": 1, "componentType": 5126, "count": normals.len() / 3, "type": "VEC3"}),
        json!({"bufferView": 2, "componentType": 5123, "count": indices.len(), "type": "SCALAR"}),
    ];
    let mut attributes = json!({"POSITION": 0, "NORMAL": 1});
    if !uvs.is_empty() {
        buffer_views.push(push(&f32s(uvs), 34962));
        accessors.push(
            json!({"bufferView": 3, "componentType": 5126, "count": uvs.len() / 2, "type": "VEC2"}),
        );
        attributes["TEXCOORD_0"] = json!(accessors.len() - 1);
    }
    (buffer_views, accessors, bin)
}

/// The min and max of `positions` per axis, for the POSITION accessor.
fn bounds(positions: &[f32]) -> (Value, Value) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in positions.as_chunks::<3>().0 {
        for ((low, high), v) in lo.iter_mut().zip(&mut hi).zip(p) {
            *low = low.min(*v);
            *high = high.max(*v);
        }
    }
    (json!(lo), json!(hi))
}

/// A panel `size` m square standing on its origin, in the XY plane (x from -size/2 to
/// size/2, y from 0 to size), facing +Z, its UVs over it and the checker `png` as the base
/// colour of its one material, the image embedded in the GLB.
fn panel(png: &[u8], size: f32) -> Vec<u8> {
    let h = size / 2.0;
    let positions = [-h, 0.0, 0.0, h, 0.0, 0.0, h, size, 0.0, -h, size, 0.0];
    let normals = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let (mut buffer_views, mut accessors, mut bin) =
        views(&positions, &normals, &uvs, &[0, 1, 2, 0, 2, 3]);
    let at = bin.len();
    bin.extend_from_slice(png);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    buffer_views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": png.len()}));
    let (min, max) = bounds(&positions);
    accessors[0]["min"] = min;
    accessors[0]["max"] = max;
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Panel", "mesh": 0}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 3}, "indices": 2, "material": 0,
        }]}],
        "materials": [{"name": "checker", "doubleSided": true, "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
        "textures": [{"source": 0}],
        "images": [{"bufferView": 4, "mimeType": "image/png"}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": buffer_views,
        "accessors": accessors,
    });
    glb(doc, &bin)
}

/// A grey post 0.2 m square and `height` m tall standing on the origin, with the socket
/// `socket_top` at the centre of its top; its faces are a triangle list with normals.
fn post(height: f64) -> Vec<u8> {
    let (lo, hi) = ([-0.1, 0.0, -0.1], [0.1, height as f32, 0.1]);
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    // Per face: the axis it is perpendicular to, the side's sign, and the two other axes it
    // spans, in an order whose cross product is the outward normal (y x z for the faces along
    // x, z x x for the two ends, x x y for the faces along z), so that every triangle winds
    // counter-clockwise seen from outside.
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
            p[axis] = if sign > 0.0 { hi[axis] } else { lo[axis] };
            p[a] = u;
            p[b] = v;
            p
        };
        let (c00, c10, c11, c01) = (
            corner(lo[a], lo[b]),
            corner(hi[a], lo[b]),
            corner(hi[a], hi[b]),
            corner(lo[a], hi[b]),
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
    let (buffer_views, mut accessors, bin) = views(&positions, &normals, &[], &indices);
    let (min, max) = bounds(&positions);
    accessors[0]["min"] = min;
    accessors[0]["max"] = max;
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"name": "Post", "mesh": 0},
            {"name": "socket_top", "translation": [0.0, height, 0.0]},
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 0}]}],
        "materials": [{"name": "grey", "pbrMetallicRoughness": {
            "baseColorFactor": [0.5, 0.5, 0.5, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": buffer_views,
        "accessors": accessors,
    });
    glb(doc, &bin)
}

/// One picture of the scene, written to `name` in the temporary folder: the whole reply.
fn shot(s: &mut Server, name: &str) -> Value {
    s.reply(
        "view.render",
        json!({"width": WIDTH, "height": HEIGHT, "path": name, "camera": camera()}),
    )
}

/// One picture that must succeed: what the renderer said about it.
fn picture(s: &mut Server, name: &str) -> Value {
    let reply = shot(s, name);
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

/// The pixels of the PNG `name` in `dir`, RGBA.
fn pixels(dir: &Temp, name: &str) -> Vec<u8> {
    let mut reader =
        png::Decoder::new(std::io::Cursor::new(std::fs::read(dir.path(name)).unwrap()))
            .read_info()
            .unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!(info.color_type.samples(), 4, "{name} is not RGBA");
    buf.truncate(info.buffer_size());
    buf
}

fn is_red(c: [u8; 3]) -> bool {
    let (r, g, b) = (u16::from(c[0]), u16::from(c[1]), u16::from(c[2]));
    r > g + 40 && r > b + 40
}

fn is_green(c: [u8; 3]) -> bool {
    let (r, g, b) = (u16::from(c[0]), u16::from(c[1]), u16::from(c[2]));
    g > r + 40 && g > b + 20
}

/// Whether `at` is the position `want`, within a millimetre per axis.
fn is_at(at: &Value, want: [f64; 3]) -> bool {
    let Some(a) = at.as_array() else {
        return false;
    };
    a.iter()
        .zip(want)
        .all(|(v, w)| v.as_f64().is_some_and(|x| (x - w).abs() < 1e-3))
}

/// Of the pixels of the picture `name` inside the panel's box ([`panel_box`]; columns from
/// `x0` to `x1`, rows from `y0` to `y1`): how many there are, how many are the checker's red,
/// its green, and neither.
fn in_box(
    dir: &Temp,
    name: &str,
    bounds: (usize, usize, usize, usize),
) -> (usize, usize, usize, usize) {
    let (x0, x1, y0, y1) = bounds;
    let px = pixels(dir, name);
    assert_eq!(
        px.len(),
        WIDTH * HEIGHT * 4,
        "{name} is not {WIDTH} x {HEIGHT}"
    );
    let (mut all, mut red, mut green, mut neither) = (0, 0, 0, 0);
    for row in y0..y1 {
        for col in x0..x1 {
            let at = (row * WIDTH + col) * 4;
            let c = [px[at], px[at + 1], px[at + 2]];
            all += 1;
            if is_red(c) {
                red += 1;
            } else if is_green(c) {
                green += 1;
            } else {
                neither += 1;
            }
        }
    }
    (all, red, green, neither)
}

/// The box shows the checker ([`in_box`]'s counts): more than two fifths of its pixels red
/// and as many green (the squares are as large; the line between them blends), and at most a
/// tenth is neither. `what` names the picture in the error.
fn shows_the_checker(counts: (usize, usize, usize, usize), what: &str) {
    let (all, red, green, neither) = counts;
    let counts = format!("{red} red, {green} green, {neither} neither of {all}");
    assert!(red > all * 2 / 5, "{what} shows no red: {counts}");
    assert!(green > all * 2 / 5, "{what} shows no green: {counts}");
    assert!(
        red + green > all * 9 / 10,
        "{what} is not the checker: {counts}"
    );
}

/// How much one picture of a scene may differ from the next of the same scene: the renderer
/// dithers, so pixels move a step or two of 8-bit colour from one picture to the next.
const DITHER: u8 = 2;

/// How two pictures of the same size differ: how many pixels differ at all, how many differ by
/// more than [`DITHER`] in one channel, the largest difference of one channel, and the box
/// the pixels beyond the dither lie in (x from the left, y from the top: `[x0, y0, x1, y1]`,
/// the ends left out; all zero when none differ).
fn differing(a: &[u8], b: &[u8]) -> (usize, usize, u8, [usize; 4]) {
    assert_eq!(a.len(), b.len());
    let (mut any, mut over, mut largest) = (0, 0, 0u8);
    let (mut x0, mut y0, mut x1, mut y1) = (WIDTH, HEIGHT, 0, 0);
    for (at, (x, y)) in a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .enumerate()
    {
        let mut differs = false;
        let mut most = 0u8;
        for k in 0..4 {
            if x[k] != y[k] {
                differs = true;
                most = most.max(x[k].abs_diff(y[k]));
            }
        }
        if differs {
            any += 1;
            largest = largest.max(most);
        }
        if most > DITHER {
            over += 1;
            let (col, row) = (at % WIDTH, at / WIDTH);
            x0 = x0.min(col);
            y0 = y0.min(row);
            x1 = x1.max(col + 1);
            y1 = y1.max(row + 1);
        }
    }
    (
        any,
        over,
        largest,
        if over > 0 { [x0, y0, x1, y1] } else { [0; 4] },
    )
}

/// Keeps the three pictures of a run as plates under `out/` at the workspace root.
fn plates(dir: &Temp, tag: &str) {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&out).unwrap();
    for name in ["bare", "mounted", "plain"] {
        let _ = std::fs::copy(
            dir.path(&format!("{name}.png")),
            out.join(format!("attachment-textures-{tag}-{name}.png")),
        );
    }
}

/// A post with the checker panel mounted on its top, drawn by `view.render`: the panel's box
/// on the screen shows both colours of the checker, and the panel as an entity of its own
/// gives the same picture. With `store`, the panel is imported with `asset.import`, so its
/// image is a file of the pack's texture store and the model refers to it there; else the
/// image stays embedded in the GLB written into the pack.
fn attachment_keeps_its_textures(store: bool) {
    let dir = Temp::new("attach-tex");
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
    let models_dir = dir.path("game/assets/models");
    std::fs::create_dir_all(&models_dir).unwrap();
    std::fs::write(models_dir.join("post.glb"), post(POST_HEIGHT_M)).unwrap();
    std::fs::write(models_dir.join("post.glb.license.json"), RECORD).unwrap();
    let panel = panel(&checker(RED, GREEN), PANEL_SIDE_M as f32);
    if store {
        std::fs::create_dir_all(dir.path("downloads")).unwrap();
        std::fs::write(dir.path("downloads/panel.glb"), &panel).unwrap();
    } else {
        std::fs::write(models_dir.join("panel.glb"), &panel).unwrap();
        std::fs::write(models_dir.join("panel.glb.license.json"), RECORD).unwrap();
    }
    s.ok("project.open", json!({"path": "game"}));
    if store {
        let done = s.ok(
            "asset.import",
            json!({"file": "downloads/panel.glb", "to": "models/panel.glb", "license": "CC0-1.0",
                   "author": "The GameCraft project", "source_url": "https://example.org/panel"}),
        );
        assert_eq!(done["textures"].as_array().unwrap().len(), 1, "{done}");
    }
    s.ok(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Post", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/post.glb"}]}),
    );
    // A warm-up picture first, as the other GPU tests take one: the first picture a renderer
    // drew once differed from every later one by a step of 8-bit colour, so it is no reference.
    let warm = shot(&mut s, "warm.png");
    if warm["ok"] != true && !has_gpu(warm["error"].as_str().unwrap_or("")) {
        assert!(s.finish());
        return;
    }
    assert_eq!(warm["ok"], true, "{warm}");
    let bare = picture(&mut s, "bare.png");
    assert_eq!(bare["problems"], json!([]), "{}", bare["problems"]);
    let mode = if store { "store" } else { "embedded" };
    // The box on the screen is the panel's: the picture of the post alone holds neither colour
    // of the checker in it.
    let bounds = panel_box();
    let (empty, bare_red, bare_green, _) = in_box(&dir, "bare.png", bounds);
    assert!(
        empty > 1500,
        "the panel's box on the screen is {empty} pixels: too small to count"
    );
    assert!(
        bare_red + bare_green < empty / 20,
        "the box is not over the panel: {bare_red} red and {bare_green} green pixels without it"
    );

    // The panel mounted on the post.
    let mounted = s.ok(
        "attachment.add",
        json!({"entity": "Post", "socket": "top", "asset": "models/panel.glb"}),
    );
    assert!(
        is_at(&mounted["position"], [0.0, POST_HEIGHT_M, 0.0]),
        "the mount did not land on the top of the post: {mounted}"
    );
    let with = picture(&mut s, "mounted.png");
    assert_eq!(with["problems"], json!([]), "{}", with["problems"]);
    let counts = in_box(&dir, "mounted.png", bounds);
    let changed = differing(&pixels(&dir, "mounted.png"), &pixels(&dir, "bare.png")).0;
    println!(
        "mounted ({mode}): inside the panel's box {} pixels: {} red, {} green, {} neither; \
         {changed} pixels of the picture differ from the post alone",
        counts.0, counts.1, counts.2, counts.3
    );
    shows_the_checker(counts, "the mounted panel");

    // The same panel as an entity of its own, where the mount put it: the same picture.
    s.ok(
        "attachment.remove",
        json!({"entity": "Post", "path": ["top"]}),
    );
    s.ok(
        "entity.add",
        json!({"name": "Panel", "position": mounted["position"],
               "components": [{"type": "model", "asset": "models/panel.glb"}]}),
    );
    let plain = picture(&mut s, "plain.png");
    assert_eq!(plain["problems"], json!([]), "{}", plain["problems"]);
    assert!(s.finish());
    // The plates before any count is judged: a failed count has them to look at.
    plates(&dir, mode);
    let plain_counts = in_box(&dir, "plain.png", bounds);
    let (any, over, largest, box_) =
        differing(&pixels(&dir, "mounted.png"), &pixels(&dir, "plain.png"));
    println!(
        "plain ({mode}): inside the box {} pixels: {} red, {} green, {} neither; mounted and \
         plain differ in {any} pixels, {over} of them by more than the dither (the most by \
         {largest}, in the box {box_:?})",
        plain_counts.0, plain_counts.1, plain_counts.2, plain_counts.3
    );
    shows_the_checker(plain_counts, "the panel as an entity of its own");
    assert!(
        over <= WIDTH * HEIGHT / 100,
        "the mounted panel and the plain one are not the same picture: {over} pixels differ by \
         more than the dither, the most by {largest}, in the box {box_:?}"
    );
}

#[test]
fn an_attachment_shows_its_model_s_texture_from_the_store() {
    attachment_keeps_its_textures(true);
}

#[test]
fn an_attachment_shows_its_model_s_embedded_texture() {
    attachment_keeps_its_textures(false);
}
