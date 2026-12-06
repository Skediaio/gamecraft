//! What a lens shows far away is what the eye shows as many times nearer, on a real GPU
//! (`docs/decisions.md`, *2026-12-06: A view's field of view scales every distance of detail*).
//! A rigid item a character wears (a helmet on its head, a pack on its back) changes level and
//! stops drawing by its model's distances, and those are metres of the rule's reference view
//! (`gamecraft_project::lod::REFERENCE_FOV_Y_DEG`, 60 degrees): a view of another field keeps
//! the detail as far as it magnifies. A 4x lens has a field of a quarter of the aimed eye's
//! tangent (`gamecraft_render::held::fov_lens_deg`), so a character 300 m away through the lens
//! wears what the same character wears 75 m away through the aimed eye
//! (`gamecraft_render::held::fov_deg`): the same items are drawn (counted on `Picture::stats`,
//! and on the triangles the view pass submits), and its silhouette is as tall and as big.
//! Beyond the lens's reach the cap stays: 450 m away through the lens the helmet is gone (its
//! own draw distance) and 1000 m away the pack is too; 300 m away by the eye, without the lens,
//! both are gone, as they always were. Before 2026-12-06 the distances were metres of every
//! view, and the lens showed a character 300 m away without its helmet and its pack.
//!
//! The GPU test skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`). The middle
//! of each picture, eight times enlarged, is written as `lenslod-*.png` to
//! `out/lenslod-evidence/` (or `GAMECRAFT_OUT_DIR`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::glb::box_mesh;
use common::soldier::*;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::{Camera, ModelStats, Picture, PictureRequest, WorldRenderer};
use gamecraft_world::gear::Worn;
use gamecraft_world::held::{Focus, Lens};
use serde_json::json;
use std::path::PathBuf;

/// A rigid pack on the wearer's back, to mount on `socket_back`.
const PACK: &str = "gear/pack.glb";

/// The size of the pictures, as the other evidence is.
const SIZE: (u32, u32) = (1280, 720);

/// Half the width of the square round the middle of a picture the silhouette is measured in,
/// and is cut out of, pixels.
const HALF_PX: usize = 40;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A rigid pack: an olive box over the back, 30 wide, 50 high and 30 deep, its origin the
/// body's `socket_back`, to mount on it.
fn pack(back: [f32; 3]) -> Vec<u8> {
    let mut bin = Vec::new();
    let mut doc = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [], "meshes": [], "materials": [], "bufferViews": [], "accessors": []});
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "pack",
        (
            [back[0] - 0.15, back[1] - 0.25, back[2]],
            [back[0] + 0.15, back[1] + 0.25, back[2] + 0.30],
            back,
        ),
        (None, [0.3, 0.35, 0.2]),
    );
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "pack", "mesh": mesh}));
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

fn pack_item() -> Worn {
    let mut w = Worn::of(PACK);
    w.id = "pack".into();
    w.slot = "back".into();
    w.layer = 30;
    w.mount = "socket_back".into();
    w
}

/// A renderer with the body, the helmet and the pack provided.
fn renderer(adapter: &Adapter, back: [f32; 3]) -> WorldRenderer {
    let mut r = gear_renderer(adapter);
    r.provide_asset(PACK, pack(back));
    r
}

/// A camera `distance` metres to the soldier's right, level, looking at a point 1 m up: the
/// pack shows behind the body, the helmet over its crown.
fn camera(distance_m: f64, fov_y_deg: f64) -> Camera {
    Camera {
        position: [distance_m, 1.0, 0.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: SIZE.0,
        height: SIZE.1,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// The row of `asset` in the models of a picture.
fn row<'a>(p: &'a Picture, asset: &str) -> &'a ModelStats {
    p.stats
        .models
        .iter()
        .find(|m| m.asset == asset)
        .unwrap_or_else(|| {
            panic!(
                "{asset} is not among the models of the picture: {:?}",
                p.stats.models
            )
        })
}

/// How far away `distance_m` through a view of `fov_y_deg` is for the rule: the same share of
/// the picture's height as in the reference view.
fn as_in_the_reference_view(distance_m: f64, fov_y_deg: f64) -> f64 {
    distance_m * (fov_y_deg / 2.0).to_radians().tan()
        / (gamecraft_project::lod::REFERENCE_FOV_Y_DEG / 2.0)
            .to_radians()
            .tan()
}

/// The square of [`HALF_PX`] round the middle of `p`, each pixel `times` times: a picture
/// of its own.
fn enlarged(p: &Picture, times: usize) -> Picture {
    let (w, _) = (p.width as usize, p.height as usize);
    let (x0, y0) = (w / 2 - HALF_PX, p.height as usize / 2 - HALF_PX);
    let side = HALF_PX * 2 * times;
    let mut rgba = Vec::with_capacity(side * side * 4);
    for y in 0..side {
        let line = &p.rgba[((y0 + y / times) * w + x0) * 4..];
        for x in 0..side {
            let at = (x / times) * 4;
            rgba.extend_from_slice(&line[at..at + 4]);
        }
    }
    Picture {
        width: side as u32,
        height: side as u32,
        rgba,
        ..p.clone()
    }
}

/// The middle of `p` as `lenslod-<name>.png`, in `out/lenslod-evidence/` (or
/// `GAMECRAFT_OUT_DIR`).
fn keep(p: &Picture, name: &str) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out/lenslod-evidence"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let big = enlarged(p, 8);
    let path = dir.join(format!("lenslod-{name}.png"));
    std::fs::write(
        &path,
        gamecraft_render::encode_png(&big.rgba, big.width, big.height).unwrap(),
    )
    .unwrap();
    println!("wrote {}", path.display());
}

/// What stands in the square round the middle of a picture: the first and the last of its
/// rows and of its columns, and how many pixels it has.
#[derive(Debug)]
struct Standing {
    rows: (usize, usize),
    cols: (usize, usize),
    pixels: usize,
}

/// What stands in the square round the middle of `p`, against `empty` (the same view without
/// it): its rows, its columns and how many pixels differ. `None` when nothing differs.
fn silhouette(p: &Picture, empty: &Picture) -> Option<Standing> {
    let (w, h) = (p.width as usize, p.height as usize);
    let (cx, cy) = (w / 2, h / 2);
    let mut rows = (usize::MAX, 0);
    let mut cols = (usize::MAX, 0);
    let mut differing = 0;
    for y in (cy - HALF_PX)..(cy + HALF_PX) {
        for x in (cx - HALF_PX)..(cx + HALF_PX) {
            let i = (y * w + x) * 4;
            if p.rgba[i..i + 4]
                .iter()
                .zip(&empty.rgba[i..i + 4])
                .any(|(a, b)| a.abs_diff(*b) > 8)
            {
                differing += 1;
                rows = (rows.0.min(y), rows.1.max(y));
                cols = (cols.0.min(x), cols.1.max(x));
            }
        }
    }
    (differing > 0).then_some(Standing {
        rows,
        cols,
        pixels: differing,
    })
}

#[test]
fn a_lens_shows_at_300_m_what_the_aimed_eye_shows_at_75_m() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    // Where the body's `socket_back` is at rest: the pack's origin, as the helmet's is its
    // socket's.
    let body = read("examples/characters/mannequin.glb");
    let back = sockets_of(&[(BODY, body.as_slice())])[BODY]["back"]
        .position
        .map(|v| v as f32);
    let (world, hf, _id) = dressed(vec![helmet_item(), pack_item()]);
    let mut r = renderer(&adapter, back);

    // The fields: the aimed eye's (a lens's magnification is over it) and the 4x lens's.
    let plain = Focus::default();
    let lens = Lens {
        magnification: 4.0,
        ..Lens::PLAIN
    };
    let eye_deg = gamecraft_render::held::fov_deg(70.0, 1.0);
    let lens_deg = gamecraft_render::held::fov_lens_deg(70.0, 1.0, 0.0, plain, plain, Some(&lens));
    println!("the eye {eye_deg} degrees, the lens {lens_deg}");
    assert!((eye_deg - 61.6).abs() < 1e-9 && (lens_deg - 16.95).abs() < 0.01);
    // The premise of the lens's magnification: 300 m through the lens is 75 m to the aimed
    // eye, pixel for pixel.
    let through = as_in_the_reference_view(300.0, lens_deg);
    let aimed = as_in_the_reference_view(75.0, eye_deg);
    println!(
        "300 m through the lens are {through} m of the reference view; 75 m to the aimed eye {aimed}"
    );
    assert!((through - aimed).abs() < 0.05, "{through} against {aimed}");

    // The rule's distances of the two items, as the picture reports them.
    let (empty, _) = flat();
    let problems = r.sync(&empty, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let eye = camera(75.0, eye_deg);
    let bare_eye = picture(&mut r, eye);
    let scope = camera(300.0, lens_deg);
    let bare_scope = picture(&mut r, scope);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let seen = picture(&mut r, eye);
    keep(&seen, "eye-75m");
    let helmet = row(&seen, HELMET);
    let pack = row(&seen, PACK);
    println!(
        "helmet {:?}; pack {:?}",
        (
            helmet.instances,
            helmet.drawn,
            helmet.culled,
            &helmet.until_m
        ),
        (pack.instances, pack.drawn, pack.culled, &pack.until_m)
    );
    assert_eq!((helmet.instances, pack.instances), (1, 1));
    let (helmet_draw, pack_draw) = (
        *helmet.until_m.last().unwrap(),
        *pack.until_m.last().unwrap(),
    );
    let extent = |lo: [f64; 3], hi: [f64; 3]| {
        gamecraft_project::lod::rule(gamecraft_project::lod::size_across(lo, hi), 1).draw_m
    };
    let want_helmet = extent([-0.13, 1.74, -0.17], [0.13, 1.96, 0.08]);
    let want_pack = extent([-0.15, -0.25, 0.0], [0.15, 0.25, 0.30]);
    assert!(
        (helmet_draw - want_helmet).abs() < 0.5,
        "{helmet_draw} against {want_helmet}"
    );
    assert!(
        (pack_draw - want_pack).abs() < 0.5,
        "{pack_draw} against {want_pack}"
    );
    // Between the distances the cases are set at, with room to spare.
    assert!(
        (85.0..100.0).contains(&helmet_draw) && (150.0..185.0).contains(&pack_draw),
        "the helmet draws to {helmet_draw}, the pack to {pack_draw}"
    );
    assert_eq!(
        (helmet.drawn, helmet.culled),
        (1, 0),
        "75 m to the aimed eye"
    );
    assert_eq!((pack.drawn, pack.culled), (1, 0), "75 m to the aimed eye");

    // 300 m through the lens: both drawn, as 75 m to the aimed eye.
    r.sync(&world, Some(&hf));
    let through_lens = picture(&mut r, scope);
    keep(&through_lens, "lens-300m");
    let (helmet, pack) = (row(&through_lens, HELMET), row(&through_lens, PACK));
    println!(
        "300 m through the lens: helmet {:?}; pack {:?}",
        (helmet.drawn, helmet.culled),
        (pack.drawn, pack.culled)
    );
    assert_eq!(
        (helmet.drawn, pack.drawn),
        (1, 1),
        "300 m through the lens wears what 75 m to the aimed eye wears"
    );
    // What the view pass submitted agrees: against the same view without the character, both
    // pictures add the body, the helmet and the pack.
    let added =
        |p: &Picture, empty: &Picture| p.stats.forward_triangles - empty.stats.forward_triangles;
    let added_eye = added(&seen, &bare_eye);
    let added_lens = added(&through_lens, &bare_scope);
    println!(
        "the character adds {added_eye} triangles at 75 m to the eye, {added_lens} at 300 m through the lens"
    );
    assert_eq!(added_eye, added_lens, "the same items drawn");

    // The silhouette: as tall, as wide, as big.
    let Standing {
        rows: rows_eye,
        cols: cols_eye,
        pixels: pixels_eye,
    } = silhouette(&seen, &bare_eye).expect("the soldier is there");
    let Standing {
        rows: rows_lens,
        cols: cols_lens,
        pixels: pixels_lens,
    } = silhouette(&through_lens, &bare_scope).expect("the soldier is there");
    let height = |rows: (usize, usize)| rows.1 - rows.0 + 1;
    let width = |cols: (usize, usize)| cols.1 - cols.0 + 1;
    println!(
        "eye: rows {rows_eye:?} ({} tall), cols {cols_eye:?} ({} wide), {pixels_eye} pixels; lens: rows {rows_lens:?} ({} tall), cols {cols_lens:?} ({} wide), {pixels_lens} pixels",
        height(rows_eye),
        width(cols_eye),
        height(rows_lens),
        width(cols_lens)
    );
    let tall = height(rows_eye) as f64;
    assert!(
        height(rows_eye) >= 12 && height(rows_eye) <= 20,
        "the soldier with its helmet is about 16 pixels tall at 720 lines: {}",
        tall
    );
    assert!(
        height(rows_lens).abs_diff(height(rows_eye)) <= 2,
        "as tall through the lens at 300 m as to the aimed eye at 75 m"
    );
    assert!(
        width(cols_lens).abs_diff(width(cols_eye)) <= 2,
        "as wide through the lens as to the eye"
    );
    assert!(
        (pixels_lens as f64 - pixels_eye as f64).abs() <= 0.12 * pixels_eye as f64,
        "{pixels_lens} pixels through the lens, {pixels_eye} to the eye: the pack and the helmet are in both"
    );

    // Beyond the lens's reach the cap stays: 450 m through the lens the helmet is gone, its
    // own draw distance nearer than the pack's; 1000 m through it the pack is gone too.
    r.sync(&world, Some(&hf));
    let far = picture(&mut r, camera(450.0, lens_deg));
    keep(&far, "lens-450m");
    let (helmet, pack) = (row(&far, HELMET), row(&far, PACK));
    assert_eq!((helmet.drawn, pack.drawn), (0, 1), "450 m through the lens");
    r.sync(&world, Some(&hf));
    let very_far = picture(&mut r, camera(1000.0, lens_deg));
    let (helmet, pack) = (row(&very_far, HELMET), row(&very_far, PACK));
    assert_eq!(
        (helmet.drawn, pack.drawn),
        (0, 0),
        "1000 m through the lens"
    );

    // By the eye, 300 m is beyond both: as it was before, and as the rule says.
    r.sync(&world, Some(&hf));
    let eye_far = picture(&mut r, camera(300.0, eye_deg));
    keep(&eye_far, "eye-300m");
    let (helmet, pack) = (row(&eye_far, HELMET), row(&eye_far, PACK));
    assert_eq!((helmet.drawn, pack.drawn), (0, 0), "300 m to the aimed eye");
}
