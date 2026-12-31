//! The map screen on a real GPU (`docs/design/map.md`): the pack's sheet is drawn where the
//! view puts it, over a dark table, and the rest of the world is not seen; the grid, a line
//! drawn in private, a marker and the ruler are counted in their colours; the grid reference
//! under the cursor is written in the pack's font; the compass laid on the sheet is where the
//! player put it and its card turns with the heading; a sheet whose image is missing is a
//! problem line and a dark table, never a crash, and the map closes back onto the world. The
//! GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). They write
//! `out/render-map-*.png` for a person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_project::{MapNotes, MapSheet, Marker, Stroke};
use gamecraft_render::{
    COMPASS_SCALE, CompassOnSheet, MapFrame, MapView, Picture, PictureRequest, Protractor, Tool,
    Values, WorldRenderer, encode_png, headless_gpu, panned, resolve, zoomed,
};
use gamecraft_world::{
    HeightField, HeldView, Terrain, TerrainSource, World, held_view::BitmapFont,
};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

const W: u32 = 480;
const H: u32 = 360;
const SHEET: &str = "maps/sheet.png";
const CARD: &str = "ui/compass_card.png";
const DIGITS: &str = "ui/digits.png";
const PAPER: [u8; 4] = [222, 210, 178, 255];
const SHEET_BORDER: [u8; 4] = [150, 135, 110, 255];
const LEGEND: [u8; 4] = [90, 110, 140, 255];
const RED: [u8; 4] = [220, 30, 30, 255];
const CARD_GREY: [u8; 4] = [235, 232, 220, 255];

/// A flat world of 400 m at noon, and its height field.
fn flat() -> (World, HeightField) {
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m: 400.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    (world, hf)
}

fn camera() -> gamecraft_render::Camera {
    gamecraft_render::Camera {
        position: [0.0, 1.65, 0.0],
        target: [0.0, 1.2, -30.0],
        fov_y_deg: 70.0,
    }
}

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera: camera(),
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// A picture of `world` after one warm-up picture (the first after a sync differs from the
/// next ones: the environment settles).
fn settled(r: &mut WorldRenderer, world: &World, hf: &HeightField) -> Picture {
    let _ = r.sync(world, Some(hf));
    let _ = picture(r);
    picture(r)
}

/// A sheet 200 x 150 pixels over a world 1000 m wide and 750 m deep, north up (two pixels
/// every ten metres), a grid of 200 m squares of six figures from the south-west corner.
fn sheet() -> Arc<MapSheet> {
    Arc::new(
        serde_json::from_value(serde_json::json!({
            "name": "sheet",
            "image": SHEET,
            "world_to_image": {
                "a": [0, 750], "a_px": [0, 150], "b": [1000, 750], "b_px": [200, 150]
            },
            "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6}
        }))
        .unwrap(),
    )
}

/// A PNG of the sheet: paper with a border of two pixels and a legend square of 20 pixels in
/// its top left corner.
fn sheet_png() -> Vec<u8> {
    let (w, h) = (200u32, 150u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let at = ((y * w + x) * 4) as usize;
            let colour = if x < 2 || y < 2 || x >= w - 2 || y >= h - 2 {
                SHEET_BORDER
            } else if (5..25).contains(&x) && (5..25).contains(&y) {
                LEGEND
            } else {
                PAPER
            };
            px[at..at + 4].copy_from_slice(&colour);
        }
    }
    encode_png(&px, w, h).unwrap()
}

/// A PNG of a compass card 64 pixels wide: light grey with a red north mark across its top
/// tenth, and a thin dark rim.
fn card_png() -> Vec<u8> {
    let side = 64u32;
    let mut px = vec![0u8; (side * side * 4) as usize];
    let (c, r) = (32.0, 32.0);
    for y in 0..side {
        for x in 0..side {
            let dx = f64::from(x) + 0.5 - c;
            let dy = f64::from(y) + 0.5 - c;
            let at = ((y * side + x) * 4) as usize;
            let d = (dx * dx + dy * dy).sqrt();
            if d > r {
                // Outside the round card: clear.
            } else if y < 6 {
                px[at..at + 4].copy_from_slice(&RED);
            } else if d > r - 2.0 {
                px[at..at + 4].copy_from_slice(&[40, 40, 40, 255]);
            } else {
                px[at..at + 4].copy_from_slice(&CARD_GREY);
            }
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// A PNG of a bitmap font: ten cells in a row (the digits), each a flat grey 25 times its
/// digit, so a glyph's pixels tell the digit.
fn digits_png() -> Vec<u8> {
    let (w, h) = (100u32, 10u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let grey = (x / 10) as u8 * 25;
            let at = ((y * w + x) * 4) as usize;
            px[at..at + 4].copy_from_slice(&[grey, grey, grey, 255]);
        }
    }
    encode_png(&px, w, h).unwrap()
}

fn font() -> Arc<BitmapFont> {
    Arc::new(
        serde_json::from_value(serde_json::json!({
            "image": DIGITS, "chars": "0123456789", "height": 0.05
        }))
        .unwrap(),
    )
}

fn compass(card_deg: f64, at_m: [f64; 2]) -> CompassOnSheet {
    CompassOnSheet {
        view: Arc::new(
            serde_json::from_value::<HeldView>(serde_json::json!({
                "zoom": 1,
                "needle": {"image": CARD, "centre": [0.5, 0.7], "radius": 0.4,
                           "turns_with": "heading"},
                "font": {"image": DIGITS, "chars": "0123456789", "height": 0.05}
            }))
            .unwrap(),
        ),
        card_deg,
        values: Values::of_yaw(card_deg, [500.0, 0.0, 375.0]),
        at_m,
    }
}

/// The frame of a map with every tool and the cursor on the sheet's middle: the whole sheet
/// as it fits the picture.
fn frame() -> MapFrame {
    let mut frame = MapFrame::new(sheet());
    frame.view = MapView::WHOLE;
    frame.font = Some(font());
    frame.cursor_px = Some([240.0, 180.0]);
    frame
}

const SIZE: [f64; 2] = [W as f64, H as f64];

fn provide(r: &mut WorldRenderer) {
    r.provide_asset(SHEET, sheet_png());
    r.provide_asset(CARD, card_png());
    r.provide_asset(DIGITS, digits_png());
}

fn pixel(p: &Picture, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * p.width + x) * 4) as usize;
    p.rgba[at..at + 4].try_into().unwrap()
}

/// How many pixels the two pictures differ in, by more than `threshold` on a channel.
fn changed(a: &Picture, b: &Picture, threshold: u8) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold))
        .count()
}

/// Whether the pixel's colour is `rgb`'s within `tolerance` (its alpha does not count).
fn is(p: [u8; 4], rgb: [u8; 4], tolerance: u8) -> bool {
    (0..3).all(|k| p[k].abs_diff(rgb[k]) <= tolerance)
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

#[test]
fn a_rotated_grid_is_drawn_at_its_frame_angle() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let _ = settled(&mut r, &world, &hf);
    provide(&mut r);
    let angle = 1.5_f64.to_radians();
    let (sin, cos) = angle.psin_cos();
    let mut value = serde_json::to_value(sheet().as_ref()).unwrap();
    value["grid"] = serde_json::json!({
        "world_to_grid": {"a_m": [500, 375], "a_grid": [0, 0],
            "b_m": [1500, 375], "b_grid": [1000.0 * cos, 1000.0 * sin]},
        "square_m": 1000, "figures": 6
    });
    let mut frame = MapFrame::new(Arc::new(serde_json::from_value(value).unwrap()));
    frame.cursor_px = None;
    r.set_map(Some(frame));
    let image = picture(&mut r);
    save("render-map-rotated-grid.png", &image);
    let x_at = |y| (225..255).min_by_key(|&x| pixel(&image, x, y)[0]).unwrap() as f64;
    let dx = x_at(300) - x_at(60);
    let measured = (dx / 240.0).patan().to_degrees();
    println!("grid angle from vertical: {measured:.3} degrees (dx {dx} pixels over 240 pixels)");
    assert!((measured + 1.5).abs() < 0.4, "angle {measured}");
}

#[test]
fn a_sheet_font_draws_the_reference_without_a_carried_font() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let _ = settled(&mut r, &world, &hf);
    provide(&mut r);
    let mut value = serde_json::to_value(sheet().as_ref()).unwrap();
    value["font"] = serde_json::json!({"image": DIGITS, "chars": "0123456789", "height": 0.05});
    let mut frame = MapFrame::new(Arc::new(serde_json::from_value(value).unwrap()));
    frame.cursor_px = Some([240.0, 180.0]);
    r.set_map(Some(frame.clone()));
    let with_font = picture(&mut r);
    save("render-map-sheet-font.png", &with_font);
    assert!(is(pixel(&with_font, 55, 341), [125, 125, 125, 255], 6));
    frame.sheet = sheet();
    r.set_map(Some(frame));
    let without_font = picture(&mut r);
    assert!(!is(pixel(&without_font, 55, 341), [125, 125, 125, 255], 6));
}

#[test]
fn the_map_shows_the_pack_s_sheet_where_the_view_puts_it() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let base = settled(&mut r, &world, &hf);
    provide(&mut r);
    // The window asks for the sheet's pixels before it lays the map out.
    assert_eq!(r.image_size(SHEET), Some((200, 150)));
    r.set_map(Some(frame()));
    let map = picture(&mut r);
    save("render-map-screen.png", &map);
    assert!(r.map_problem().is_none(), "{:?}", r.map_problem());
    // The world is not seen: the table is dark, warm, everywhere round the sheet.
    assert!(changed(&map, &base, 8) > (W * H / 2) as usize);
    let table = pixel(&map, 5, 5);
    assert!(table[0] < 80 && table[1] < 80 && table[2] < 80, "{table:?}");
    assert!(table[0] > table[1] && table[1] > table[2], "{table:?}");
    // The sheet as it fits (2.304 times its pixels, a margin of 9.6 around): its border at x
    // 10 to 14, paper inside, the legend where its image has it (image 5..25 -> picture
    // 21..67 across, 19..65 down).
    assert!(is(pixel(&map, 5, 180), table, 6), "outside the sheet");
    assert!(
        is(pixel(&map, 11, 180), SHEET_BORDER, 6),
        "the sheet's border"
    );
    assert!(is(pixel(&map, 44, 40), LEGEND, 6), "the legend");
    assert!(is(pixel(&map, 300, 200), PAPER, 4), "the paper");
    // The grid the sheet declares: a line every 200 m, dark over the paper (the line of
    // 400 m at picture x 194).
    let on_line = pixel(&map, 194, 200);
    assert!(
        on_line[0] < PAPER[0] - 25 && on_line[1] < PAPER[1] - 25,
        "{on_line:?}"
    );
    // The cursor's cross and its grid reference, 005 003 (five squares east and three north
    // of the grid's origin, 100 m a square), bottom left in the font: a zero is grey 0, the
    // five grey 125.
    let cross = pixel(&map, 240, 186);
    assert!(cross[0] > 240 && cross[2] > 235, "{cross:?}");
    assert!(is(pixel(&map, 12, 341), [0, 0, 0, 255], 6), "a zero");
    assert!(
        is(pixel(&map, 55, 341), [125, 125, 125, 255], 6),
        "the five"
    );
    assert!(is(pixel(&map, 109, 341), [75, 75, 75, 255], 6), "the three");
    // The whole sheet's view: the fit, 2.304 times its pixels.
    let whole = resolve(&sheet(), MapView::WHOLE, SIZE, Some((200, 150)));
    assert!((whole.zoom - 2.304).abs() < 1e-9);
    // Zooming about a point of the picture keeps the world point under it, and the sheet
    // grows past the picture: paper at the point, at the middle, and in the corners.
    let mut zoomed_frame = frame();
    zoomed_frame.view = zoomed(&sheet(), whole, whole.zoom, [100.0, 90.0], SIZE, 4.0);
    r.set_map(Some(zoomed_frame));
    let closer = picture(&mut r);
    assert!(
        is(pixel(&closer, 100, 90), PAPER, 4),
        "the point zoomed about stays paper"
    );
    assert!(
        is(pixel(&closer, 239, 180), PAPER, 4),
        "paper at the middle"
    );
    assert!(
        is(pixel(&closer, 477, 357), PAPER, 4),
        "paper in the corner"
    );
    // A pan by a third of the picture to the right, at the zoom of the whole sheet.
    let moved = panned(&sheet(), whole, [f64::from(W) / 3.0, 0.0], whole.zoom);
    let mut panned_frame = frame();
    panned_frame.view = moved;
    r.set_map(Some(panned_frame));
    let shifted = picture(&mut r);
    // The sheet fits whole across at that zoom, so the middle stays centred on it: nothing
    // moved (the picture is the first one's, pixel for pixel).
    assert_eq!(
        changed(&shifted, &map, 0),
        0,
        "a sheet that fits whole does not move"
    );
    // The map closes: the world again, pixel for pixel.
    r.set_map(None);
    assert_eq!(changed(&picture(&mut r), &base, 0), 0);
}

#[test]
fn the_notes_and_the_tools_are_drawn_in_their_colours() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let base = settled(&mut r, &world, &hf);
    provide(&mut r);
    let mut frame = frame();
    frame.cursor_px = None;
    // Three times the sheet's scale, the sheet's middle under the picture's.
    frame.view = MapView::at([500.0, 375.0], 3.0);
    let mut notes = MapNotes::new();
    // A line from the sheet's bottom left corner to its top right corner: red pencil, through
    // the picture's middle.
    notes.strokes.push(Stroke {
        points: vec![[0.0, 750.0], [1000.0, 0.0]],
    });
    // A marker at 250 m east, 187.5 m south of the sheet's top edge: picture 90, 67.
    notes.markers.push(Marker {
        at: [250.0, 187.5],
        text: "12".into(),
    });
    frame.notes = Arc::new(notes);
    // The ruler due north from the middle: a light line up the picture's middle.
    frame.ruler_m = Some([[500.0, 375.0], [500.0, 0.0]]);
    // The protractor's centre 250 m east and 187.5 m south of the sheet's top edge: picture
    // 390, 67, its ring of 90 pixels.
    frame.protractor = Some(Protractor {
        centre_m: [750.0, 187.5],
        arm_m: None,
    });
    r.set_map(Some(frame));
    let map = picture(&mut r);
    save("render-map-tools.png", &map);
    assert!(r.map_problem().is_none(), "{:?}", r.map_problem());
    // The pencil: red, through the picture's middle (read beside the ruler, which is drawn
    // over it there).
    let pencil = pixel(&map, 200, 210);
    assert!(
        pencil[0] > 200 && pencil[1] < 110 && pencil[2] < 100,
        "{pencil:?}"
    );
    // The marker's cross: a darker red at picture 90, 67; its text "12" to the right, at
    // x from 98, grey 25 and 50.
    let marker = pixel(&map, 90, 67);
    assert!(
        marker[0] > 200 && marker[1] < 130 && marker[2] < 110,
        "{marker:?}"
    );
    assert!(is(pixel(&map, 107, 67), [25, 25, 25, 255], 5), "the one");
    assert!(is(pixel(&map, 125, 67), [50, 50, 50, 255], 5), "the two");
    // The ruler: light, at x 240 between y 180 and the top, with its readout above it.
    let ruler = pixel(&map, 240, 100);
    assert!(
        ruler[0] > 225 && ruler[1] > 215 && ruler[2] > 190,
        "{ruler:?}"
    );
    assert!(
        is(pixel(&map, 310, 100), PAPER, 4),
        "the paper beside the ruler"
    );
    // The protractor's ring: light at 90 pixels left of 390, 67.
    let ring = pixel(&map, 300, 67);
    assert!(ring[0] > 225 && ring[2] > 190, "{ring:?}");
    assert!(
        is(pixel(&map, 430, 67), PAPER, 4),
        "the paper inside the ring, off its ticks"
    );
    // The tools cycle in the order of the key.
    assert_eq!(Tool::None.next(), Tool::Ruler);
    assert_eq!(Tool::Marker.next(), Tool::None);
    // Nothing of it stays once the map is closed.
    r.set_map(None);
    assert_eq!(changed(&picture(&mut r), &base, 0), 0);
}

#[test]
fn the_compass_lies_where_it_was_laid_and_its_card_turns() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let _base = settled(&mut r, &world, &hf);
    provide(&mut r);
    // Laid three quarters across the sheet and half way down (image 150, 75): with the sheet
    // as it fits, picture 355.2, 180; its card 0.4 of the picture's height times the
    // compass's scale: 50.4 pixels.
    let mut frame = frame();
    frame.cursor_px = None;
    frame.compass = Some(compass(0.0, [750.0, 375.0]));
    let (laid, radius) = frame.compass_card_px(SIZE, Some((200, 150))).unwrap();
    assert!(
        (laid[0] - 355.2).abs() < 1e-9 && (laid[1] - 180.0).abs() < 1e-9,
        "{laid:?}"
    );
    assert!((radius - 0.4 * 360.0 * COMPASS_SCALE).abs() < 1e-9 && (radius - 50.4).abs() < 1e-9);
    r.set_map(Some(frame.clone()));
    let north = picture(&mut r);
    save("render-map-compass-north.png", &north);
    assert!(r.map_problem().is_none(), "{:?}", r.map_problem());
    // Facing north: the card's red north mark is up, its grey body below the middle.
    assert!(is(pixel(&north, 355, 136), RED, 8), "the north mark up");
    assert!(
        is(pixel(&north, 355, 220), CARD_GREY, 8),
        "the card's body down"
    );
    // Facing south: the mark is down.
    frame.compass = Some(compass(180.0, [750.0, 375.0]));
    r.set_map(Some(frame));
    let south = picture(&mut r);
    save("render-map-compass-south.png", &south);
    assert!(is(pixel(&south, 355, 223), RED, 8), "the north mark down");
    assert!(
        is(pixel(&south, 355, 139), CARD_GREY, 8),
        "the card's body up"
    );
    assert!(changed(&south, &north, 8) > 800, "the mark moved");
}

#[test]
fn a_sheet_whose_image_is_missing_is_a_problem_and_a_dark_table() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let base = settled(&mut r, &world, &hf);
    r.provide_asset(DIGITS, digits_png());
    r.set_map(Some(frame()));
    let missing = picture(&mut r);
    let problem = r.map_problem().unwrap_or_default();
    assert!(problem.contains(SHEET), "{problem}");
    assert!(problem.contains("sheet"), "{problem}");
    // The table alone: dark everywhere.
    let table = pixel(&missing, 240, 180);
    assert!(table[0] < 80 && table[1] < 80 && table[2] < 80, "{table:?}");
    assert!(r.image_size(SHEET).is_none());
    // A file that is not an image.
    r.provide_asset(SHEET, b"not a png".to_vec());
    let _broken = picture(&mut r);
    let problem = r.map_problem().unwrap_or_default();
    assert!(problem.contains(SHEET), "{problem}");
    assert!(is(pixel(&_broken, 240, 180), table, 6));
    // Handed over after all: the sheet.
    r.provide_asset(SHEET, sheet_png());
    assert_eq!(r.image_size(SHEET), Some((200, 150)));
    let sheet = picture(&mut r);
    assert!(r.map_problem().is_none(), "{:?}", r.map_problem());
    assert!(is(pixel(&sheet, 300, 200), PAPER, 4));
    r.set_map(None);
    assert_eq!(changed(&picture(&mut r), &base, 0), 0);
}

// ---- the signs of a hit over the map (2026-12-31) ----

/// A profile with a red hit marker in the middle of the frame, a text at the bottom left and
/// a red veil over the whole frame (the built-in profile's signs of a hit and of damage).
fn hit_profile() -> gamecraft_project::hud::Profile {
    gamecraft_project::hud::Profile::parse(
        r#"{"gamecraft_hud": 1, "id": "hits", "widgets": [
            {"kind": "marker", "anchor": "center", "size": 0.1, "color": [1, 0, 0, 1],
             "bind": "hit.marker_s", "fade_s": 0.2},
            {"kind": "text", "anchor": "bottom_left", "offset": [0.02, 0.02], "size": 0.1,
             "color": [0, 0, 1, 1], "format": "Hello"},
            {"kind": "screen_effect", "effect": "veil", "color": [1, 0, 0, 0.5],
             "bind": "damage.flash_s", "curve": [[0, 1], [0.4, 0]]}
        ]}"#,
        "hits.json",
    )
    .unwrap()
}

/// What the profile shows `age` seconds after a hit (`damage.flash_s` is its binding).
fn hit_frame(age: f64, with: &str) -> gamecraft_render::hud::HudFrame {
    use gamecraft_project::hud::{ViewKind, evaluate};
    let profile = std::sync::Arc::new(hit_profile());
    let shown = evaluate(
        &profile,
        ViewKind::First,
        &|name| {
            if name == with {
                serde_json::json!(age)
            } else {
                serde_json::Value::Null
            }
        },
        &|_: &str| None,
        &gamecraft_project::locale::CatalogTexts::default(),
        &[],
    );
    gamecraft_render::hud::HudFrame { profile, shown }
}

/// A hit is seen while the map is open (request 232): the HUD's hit marker and the flash of
/// a wound are drawn over the sheet, and the rest of the HUD (its text) is not. The still is
/// `out/render-map-hit.png`.
#[test]
fn the_hit_marker_and_a_wound_s_flash_are_drawn_over_the_map() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let _ = settled(&mut r, &world, &hf);
    provide(&mut r);
    let mut plain = frame();
    plain.cursor_px = None;
    r.set_map(Some(plain));
    let sheet = picture(&mut r);
    assert!(is(pixel(&sheet, 240, 180), PAPER, 4), "the sheet's middle");
    // A hit four hundredths of a second ago: the marker at four fifths of its strength, the
    // centre of the sheet under it. Its four ticks run from 0.35 to 0.9 of half a side of 36
    // pixels (0.1 of the height) along the diagonals: the middle of one lies 8 pixels right
    // and down of the centre.
    r.set_hud(Some(hit_frame(0.04, "hit.marker_s")));
    let hit = picture(&mut r);
    save("render-map-hit.png", &hit);
    let red = |p: [u8; 4]| p[0] > 200 && p[1] < 100 && p[2] < 100;
    let ticks = (-3..=3)
        .flat_map(|dx| (-3..=3).map(move |dy| (dx, dy)))
        .filter(|(dx, dy)| red(pixel(&hit, (248 + dx) as u32, (188 + dy) as u32)))
        .count();
    assert!(
        ticks >= 3,
        "the marker's tick over the paper: {} red pixels around (248, 188), there {:?}",
        ticks,
        pixel(&hit, 248, 188)
    );
    assert!(
        is(pixel(&hit, 243, 183), PAPER, 6),
        "inside the ticks: the sheet"
    );
    // Only the marker: nothing else of the picture moved (the text is not drawn over the map).
    for (x, y) in [(10, 350), (470, 10), (470, 350), (240, 20)] {
        assert!(
            is(pixel(&hit, x, y), pixel(&sheet, x, y), 4),
            "({x}, {y}) is the sheet's"
        );
    }
    // The flash of a wound: the whole frame reddened, the sheet included.
    r.set_hud(Some(hit_frame(0.0, "damage.flash_s")));
    let hurt = picture(&mut r);
    save("render-map-wound.png", &hurt);
    // Half pure red, half the paper, mixed as light and not as the numbers of the picture.
    let at = pixel(&hurt, 240, 180);
    assert!(
        is(at, [239, 154, 130, 255], 3),
        "the sheet under a red veil: {at:?}"
    );
    // No hit, no wound: the map as it was, and the HUD's own frame is nothing to the map.
    r.set_hud(Some(hit_frame(5.0, "hit.marker_s")));
    let none = picture(&mut r);
    assert_eq!(
        changed(&none, &sheet, 0),
        0,
        "a marker faded: nothing drawn"
    );
    r.set_hud(None);
    r.set_map(None);
}
