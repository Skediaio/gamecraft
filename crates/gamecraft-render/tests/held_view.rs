//! A held item's view of its own on a real GPU (`docs/design/held-weapon.md`, *Held view*). A
//! raised view draws its overlay over the world: a plain green image with a transparent
//! circle is counted inside the circle (the world, untouched) and outside it (green, and a
//! blend at half raised); the overlay keeps its aspect and stretches its edge over the bars; an
//! image that is not handed over is a problem line, never a crash; a picture with an exposure
//! of its own keeps the overlay as authored over the world as exposed. The compass face laid by a
//! transform that is the window's own matches the raised view's pixel for pixel, a card's
//! north mark points at the world's north for a character facing east, and another transform
//! moves it. The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).
//! They write `out/render-held-view-*.png` for a person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_render::{
    Camera, HeldViewFrame, Picture, PictureRequest, Transform, Values, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_world::{HeightField, HeldView, Terrain, TerrainSource, World};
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
const OVERLAY: &str = "ui/overlay.png";
const CARD: &str = "ui/compass_card.png";
const DIGITS: &str = "ui/digits.png";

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

/// A camera at eye height looking north over the flat ground, a little down.
fn camera() -> Camera {
    Camera {
        position: [0.0, 1.65, 0.0],
        target: [0.0, 1.2, -30.0],
        fov_y_deg: 70.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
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
    let _ = picture(r, camera());
    picture(r, camera())
}

fn view(json: serde_json::Value) -> Arc<HeldView> {
    Arc::new(serde_json::from_value(json).unwrap())
}

fn frame(
    view: Arc<HeldView>,
    raise: f64,
    card_deg: f64,
    values: Values,
    place: Transform,
    overlay: bool,
) -> HeldViewFrame {
    HeldViewFrame {
        view,
        raise,
        card_deg,
        values,
        place,
        overlay,
    }
}

/// A PNG of `w` x `h` pixels: green everywhere but in a transparent circle of `radius` of the
/// height about the middle. An opaque border of `border` pixels, black, when `border` > 0.
fn overlay_png(w: u32, h: u32, radius: f64, border: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let (cx, cy) = (f64::from(w) / 2.0, f64::from(h) / 2.0);
    let r = radius * f64::from(h);
    for y in 0..h {
        for x in 0..w {
            let dx = f64::from(x) + 0.5 - cx;
            let dy = f64::from(y) + 0.5 - cy;
            let at = ((y * w + x) * 4) as usize;
            if x < border || y < border || x >= w - border || y >= h - border {
                px[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
            } else if dx * dx + dy * dy <= r * r {
                px[at..at + 4].copy_from_slice(&[0, 200, 0, 0]);
            } else {
                px[at..at + 4].copy_from_slice(&[0, 200, 0, 255]);
            }
        }
    }
    encode_png(&px, w, h).unwrap()
}

/// A PNG of a compass card `side` pixels wide: light grey, mostly opaque, with a red north
/// mark across its top tenth, and a thin dark rim.
fn card_png(side: u32) -> Vec<u8> {
    let mut px = vec![0u8; (side * side * 4) as usize];
    let c = f64::from(side) / 2.0;
    let r = f64::from(side) / 2.0;
    for y in 0..side {
        for x in 0..side {
            let dx = f64::from(x) + 0.5 - c;
            let dy = f64::from(y) + 0.5 - c;
            let at = ((y * side + x) * 4) as usize;
            let d = (dx * dx + dy * dy).sqrt();
            if d > r {
                // Outside the round card: clear.
            } else if y < side / 10 {
                px[at..at + 4].copy_from_slice(&[220, 30, 30, 255]);
            } else if d > r - f64::from(side) / 32.0 {
                px[at..at + 4].copy_from_slice(&[40, 40, 40, 255]);
            } else {
                px[at..at + 4].copy_from_slice(&[235, 232, 220, 255]);
            }
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// A PNG of a bitmap font: ten cells in a row (the digits), each a flat grey 25 times its
/// digit (so a glyph's pixels tell the digit), clear nowhere.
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
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold))
        .count()
}

/// Whether the pixel's colour is `rgb`'s within `tolerance` (its alpha does not count).
fn is(p: [u8; 4], rgb: [u8; 4], tolerance: u8) -> bool {
    (0..3).all(|k| p[k].abs_diff(rgb[k]) <= tolerance)
}

/// How many pixels lie within `radius` of the picture's height about its middle.
fn circle_pixels(radius: f64) -> usize {
    let (cx, cy) = (f64::from(W) / 2.0, f64::from(H) / 2.0);
    let r = radius * f64::from(H);
    let mut n = 0;
    for y in 0..H {
        for x in 0..W {
            let dx = f64::from(x) + 0.5 - cx;
            let dy = f64::from(y) + 0.5 - cy;
            if dx * dx + dy * dy <= r * r {
                n += 1;
            }
        }
    }
    n
}

/// Where the plates and their numbers go: `GAMECRAFT_OUT_DIR`, else the workspace's `out/`.
fn out_dir() -> std::path::PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    )
}

fn save(name: &str, p: &Picture) {
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// Counts over the picture of the overlay test: pixels inside the circle that differ from the
/// base picture, pixels outside it that are green, and pixels outside it in all.
fn counts(p: &Picture, base: &Picture, radius: f64) -> (usize, usize, usize) {
    let (cx, cy) = (f64::from(W) / 2.0, f64::from(H) / 2.0);
    let r = radius * f64::from(H);
    let (mut inside_changed, mut outside_green, mut outside) = (0, 0, 0);
    for y in 0..H {
        for x in 0..W {
            let dx = f64::from(x) + 0.5 - cx;
            let dy = f64::from(y) + 0.5 - cy;
            let inside = dx * dx + dy * dy <= (r - 2.0) * (r - 2.0);
            let clearly_outside = dx * dx + dy * dy >= (r + 2.0) * (r + 2.0);
            let now = pixel(p, x, y);
            if inside && !is(now, pixel(base, x, y), 2) {
                inside_changed += 1;
            }
            if clearly_outside {
                outside += 1;
                if is(now, [0, 200, 0, 255], 3) {
                    outside_green += 1;
                }
            }
        }
    }
    (inside_changed, outside_green, outside)
}

#[test]
fn a_raised_view_draws_its_overlay_over_the_world_and_keeps_its_aspect() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    // The overlay: the picture's own 4:3, a transparent circle of 0.3 of the height.
    r.provide_asset(OVERLAY, overlay_png(W, H, 0.3, 0));
    let base = settled(&mut r, &world, &hf);
    save("render-held-view-base.png", &base);
    assert!(r.held_view_problem().is_none());
    let binoculars = view(serde_json::json!({"fov_deg": 8.0, "overlay": OVERLAY}));
    let values = Values::of_yaw(0.0, [0.0; 3]);
    let window = Transform::window(f64::from(W), f64::from(H));
    r.set_held_view(Some(frame(
        binoculars.clone(),
        1.0,
        0.0,
        values,
        window,
        true,
    )));
    let raised = picture(&mut r, camera());
    save("render-held-view-raised.png", &raised);
    assert!(
        r.held_view_problem().is_none(),
        "{:?}",
        r.held_view_problem()
    );
    // Inside the circle the world shows, untouched; outside it the overlay is green, every
    // pixel but the few on the circle's edge.
    let (inside_changed, outside_green, outside) = counts(&raised, &base, 0.3);
    // The numbers, beside the stills, for the report.
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("render-held-view-numbers.txt"),
        format!(
            "raised: inside the circle {inside_changed} of {} pixels differ from the base; outside \
             it {outside_green} of {outside} are the overlay's green ({:.2} %)\n",
            circle_pixels(0.3),
            100.0 * outside_green as f64 / outside.max(1) as f64
        ),
    )
    .unwrap();
    assert_eq!(inside_changed, 0, "the world shows inside the circle");
    assert!(
        outside_green >= outside - 200 && outside_green <= outside,
        "{outside_green} green of {outside} outside the circle"
    );
    assert!(outside > (W * H / 2) as usize, "{outside}");
    // Half raised: the overlay blends, at about half, over the world outside the circle.
    r.set_held_view(Some(frame(
        binoculars.clone(),
        0.5,
        0.0,
        values,
        window,
        true,
    )));
    let half = picture(&mut r, camera());
    save("render-held-view-half.png", &half);
    let (_, outside_green, outside) = counts(&half, &base, 0.3);
    assert_eq!(outside_green, 0, "a blend is not the plain green");
    println!("half raised: {outside_green} of {outside} plain green outside the circle");
    let mut blended = 0;
    for y in 0..H {
        for x in 0..W {
            let a = pixel(&half, x, y);
            let b = pixel(&base, x, y);
            let g = (f64::from(a[1]) - f64::from(b[1])).abs();
            if a[0] != b[0] || a[2] != b[2] || g > 2.0 {
                blended += 1;
            }
        }
    }
    assert!(blended >= outside - 400, "{blended} of {outside}");
    // Lowered: the picture is the base's again (nothing is left behind).
    r.set_held_view(Some(frame(
        binoculars.clone(),
        0.0,
        0.0,
        values,
        window,
        true,
    )));
    let down = picture(&mut r, camera());
    assert_eq!(changed(&down, &base, 0), 0);
    r.set_held_view(None);
    assert_eq!(changed(&picture(&mut r, camera()), &base, 0), 0);
    // A wide overlay (16:9) on the 4:3 picture: shown in the middle band with black bars from
    // its own black border stretched above and below; the circle, 0.3 of the band's height
    // about the middle, still shows the world.
    r.provide_asset("ui/wide.png", overlay_png(160, 90, 0.3, 4));
    let wide = view(serde_json::json!({"fov_deg": 8.0, "overlay": "ui/wide.png"}));
    r.set_held_view(Some(frame(wide, 1.0, 0.0, values, window, true)));
    let bars = picture(&mut r, camera());
    save("render-held-view-bars.png", &bars);
    // The band is 480 x 270, from y = 45 to 315: above it and below it the picture is black.
    for (x, y) in [(10, 10), (240, 30), (470, 340), (100, 350)] {
        assert!(
            is(pixel(&bars, x, y), [0, 0, 0, 255], 1),
            "{x},{y}: {:?}",
            pixel(&bars, x, y)
        );
    }
    // Green in the band outside the circle (the circle's radius is 0.3 of 270 pixels).
    for (x, y) in [(40, 60), (440, 300), (100, 300)] {
        assert!(
            is(pixel(&bars, x, y), [0, 200, 0, 255], 3),
            "{x},{y}: {:?}",
            pixel(&bars, x, y)
        );
    }
    // The world in the circle: within 0.3 x 270 = 81 pixels of (240, 180).
    assert!(is(pixel(&bars, 240, 180), pixel(&base, 240, 180), 2));
    assert!(is(pixel(&bars, 200, 180), pixel(&base, 200, 180), 2));
    assert!(is(pixel(&bars, 240, 140), pixel(&base, 240, 140), 2));
    // An image that was not handed over is a problem line, never a crash: nothing is drawn.
    let missing = view(serde_json::json!({"fov_deg": 8.0, "overlay": "ui/nowhere.png"}));
    r.set_held_view(Some(frame(missing, 1.0, 0.0, values, window, true)));
    let none = picture(&mut r, camera());
    assert_eq!(changed(&none, &base, 0), 0);
    let problem = r.held_view_problem().unwrap_or_default();
    assert!(problem.contains("ui/nowhere.png"), "{problem}");
    // A file that is not an image.
    r.provide_asset("ui/broken.png", b"not a png".to_vec());
    let broken = view(serde_json::json!({"fov_deg": 8.0, "overlay": "ui/broken.png"}));
    r.set_held_view(Some(frame(broken, 1.0, 0.0, values, window, true)));
    assert_eq!(changed(&picture(&mut r, camera()), &base, 0), 0);
    let problem = r.held_view_problem().unwrap_or_default();
    assert!(
        problem.contains("ui/broken.png") && problem.contains("not drawn"),
        "{problem}"
    );
    assert!(
        r.sync(&world, Some(&hf))
            .iter()
            .any(|p| p.contains("ui/broken.png"))
    );
}

#[test]
fn the_compass_face_matches_the_raised_view_and_its_north_points_at_the_world_s_north() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    r.provide_asset(CARD, card_png(200));
    r.provide_asset(DIGITS, digits_png());
    let base = settled(&mut r, &world, &hf);
    let compass = view(
        serde_json::json!({"zoom": 1, "needle": {"image": CARD, "centre": [0.5, 0.5],
        "radius": 0.3, "turns_with": "heading"}, "readouts": [{"value": "heading_deg", "at": [0.5, 0.9],
        "format": "000"}], "font": {"image": DIGITS, "chars": "0123456789", "height": 0.08}}),
    );
    let window = Transform::window(f64::from(W), f64::from(H));
    // The character faces east: the card is turned so that its north mark is on the left.
    let east = Values::of_yaw(270.0, [0.0; 3]);
    let raised_frame = frame(compass.clone(), 1.0, 270.0, east, window, false);
    r.set_held_view(Some(raised_frame.clone()));
    let raised = picture(&mut r, camera());
    save("render-held-view-compass.png", &raised);
    assert!(
        r.held_view_problem().is_none(),
        "{:?}",
        r.held_view_problem()
    );
    assert!(
        changed(&raised, &base, 0) > 10_000,
        "the card covers a good part"
    );
    // The card: 216 pixels across (0.6 of 360) about (240, 180), from x = 132 to 348. Its
    // north mark, the top tenth of the image (22 pixels), lies on the left, from x = 132 to
    // 154: red 10 pixels from the card's left edge at its widest, and nothing red 80 pixels
    // above the centre (that is the card's west side now, plain).
    let left = pixel(&raised, 142, 180);
    assert!(
        is(left, [220, 30, 30, 255], 12),
        "the north mark on the left: {left:?}"
    );
    let top = pixel(&raised, 240, 100);
    assert!(is(top, [235, 232, 220, 255], 12), "no mark above: {top:?}");
    assert!(
        is(pixel(&raised, 320, 180), [235, 232, 220, 255], 12),
        "south on the right"
    );
    assert!(is(pixel(&raised, 240, 260), [235, 232, 220, 255], 12));
    // Outside the card: the world.
    assert!(is(pixel(&raised, 240, 50), pixel(&base, 240, 50), 2));
    // Facing north the mark is up.
    r.set_held_view(Some(frame(
        compass.clone(),
        1.0,
        0.0,
        Values::of_yaw(0.0, [0.0; 3]),
        window,
        false,
    )));
    let north = picture(&mut r, camera());
    assert!(
        is(pixel(&north, 240, 82), [220, 30, 30, 255], 12),
        "the north mark up"
    );
    assert!(is(pixel(&north, 160, 180), [235, 232, 220, 255], 12));
    // The readout says 090 (a character facing east), in the font's greys: 0, 225 (9 x 25)
    // and 0 across, each glyph 28.8 wide (0.08 x 360, square cells), the text centred at
    // (240, 324).
    r.set_held_view(Some(raised_frame.clone()));
    let raised = picture(&mut r, camera());
    let grey = |x: u32| pixel(&raised, x, 324)[0];
    assert!(
        grey(205) <= 3 && grey(275) <= 3,
        "the zeros: {} {}",
        grey(205),
        grey(275)
    );
    assert!((220..=230).contains(&grey(240)), "the nine: {}", grey(240));
    assert!(
        is(pixel(&raised, 240, 300), pixel(&base, 240, 300), 2),
        "nothing above the text"
    );
    // The same face laid by a transform that is the window's own: the same picture, to the bit.
    let same = Transform::at([f64::from(W) / 2.0, f64::from(H) / 2.0], 1.0, 0.0);
    r.set_held_view(Some(frame(compass.clone(), 1.0, 270.0, east, same, false)));
    let again = picture(&mut r, camera());
    assert_eq!(again.rgba, raised.rgba, "pixel for pixel");
    // Laid on a map's corner, half the size and turned 30 degrees: it moves.
    let corner = Transform::at([120.0, 90.0], 0.5, 30.0);
    r.set_held_view(Some(frame(
        compass.clone(),
        1.0,
        270.0,
        east,
        corner,
        false,
    )));
    let moved = picture(&mut r, camera());
    save("render-held-view-compass-on-a-map.png", &moved);
    assert!(changed(&moved, &raised, 4) > 5_000);
    assert!(changed(&moved, &base, 4) > 5_000);
    assert!(
        is(pixel(&moved, 120, 90), [235, 232, 220, 255], 12),
        "the card on the corner"
    );
    assert!(
        is(pixel(&moved, 300, 250), pixel(&base, 300, 250), 2),
        "nothing where it was"
    );
    // Half raised: the face fades in.
    r.set_held_view(Some(frame(compass, 0.5, 270.0, east, window, false)));
    let faded = picture(&mut r, camera());
    assert!(changed(&faded, &base, 0) > 10_000);
    assert!(changed(&faded, &raised, 0) > 10_000);
}

/// The mean luminance (0 to 255) of a picture.
fn mean_luma(p: &Picture) -> f64 {
    let mut sum = 0.0;
    for px in p.rgba.as_chunks::<4>().0 {
        sum += 0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
    }
    sum / f64::from(p.width * p.height)
}

/// A picture of `camera` three stops darker than the scene asks for.
fn dark_picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera: camera(),
        time_s: 0.0,
        exposure: Some(-3.0),
        shadow_filter: None,
    })
    .unwrap()
}

/// A picture with an exposure of its own (the real night: a still takes its target at once and
/// the live view's exposure is back on the renderer after it, `design/clock.md`, *The night*)
/// under a raised view (the merge of the two): the world in the circle is the un-raised
/// picture's at that exposure, pixel for pixel; the overlay outside it is as authored, not
/// darkened with the world; and with the view lowered, a picture of the world's own exposure is
/// the one from before the dark ones, pixel for pixel.
#[test]
fn a_picture_with_an_exposure_of_its_own_keeps_the_raised_view_s_overlay_as_authored() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    r.provide_asset(OVERLAY, overlay_png(W, H, 0.3, 0));
    let base = settled(&mut r, &world, &hf);
    let _ = dark_picture(&mut r);
    let base_dark = dark_picture(&mut r);
    save("render-held-view-exposure-base.png", &base_dark);
    let (luma, luma_dark) = (mean_luma(&base), mean_luma(&base_dark));
    println!("the picture's own exposure, -3 stops: mean luminance {luma} -> {luma_dark}");
    assert!(
        luma_dark < 0.75 * luma && changed(&base_dark, &base, 2) > (W * H / 2) as usize,
        "{luma} -> {luma_dark}: the picture's exposure is applied"
    );
    let binoculars = view(serde_json::json!({"fov_deg": 8.0, "overlay": OVERLAY}));
    let values = Values::of_yaw(0.0, [0.0; 3]);
    r.set_held_view(Some(frame(
        binoculars,
        1.0,
        0.0,
        values,
        Transform::window(f64::from(W), f64::from(H)),
        true,
    )));
    let raised_dark = dark_picture(&mut r);
    save("render-held-view-exposure-raised.png", &raised_dark);
    let (inside_changed, outside_green, outside) = counts(&raised_dark, &base_dark, 0.3);
    assert_eq!(
        inside_changed, 0,
        "the world shows inside the circle, as exposed"
    );
    assert!(
        outside_green >= outside - 200 && outside_green <= outside,
        "{outside_green} green of {outside} outside the circle: the overlay as authored"
    );
    // Lowered, with the world's own exposure: the picture from before the dark ones.
    r.set_held_view(None);
    let live = picture(&mut r, camera());
    assert_eq!(changed(&live, &base, 0), 0);
}
