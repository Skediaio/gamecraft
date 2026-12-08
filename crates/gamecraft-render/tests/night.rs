//! A real night in the valley of the first prototype (`examples/lantern`), on a real GPU: the
//! night of the full moon of 28 October 2004 and the night of the new moon of 12 November
//! 2004, at midnight, seen from the player's eyes. The numbers, not "it is drawn": the mean
//! luminance of each still, its share of near-black pixels, and the moon's disc where its
//! direction projects. The stills are `night-valley-full-moon.png` (looking at the moon),
//! `night-valley-moonless.png` (the same view on the moonless night), and the same two nights
//! looking level over the valley (`night-valley-full-moon-level.png`,
//! `night-valley-moonless-level.png`: moonlight on the ground, and the lantern's pool alone).
//!
//! The tests skip with one printed line when `headless_gpu()` finds no adapter, and fail
//! instead when `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::DVec3;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{Date, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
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

/// The valley at midnight of `date`, at the place of its file (the latitude of the defaults,
/// the longitude of Greenwich) and UT, under a clear sky (no clouds, no mist: the example's
/// 0.6 cover hides the moon behind the cloud layer and takes a third of the moonlight): with a
/// date its clock runs and its night is dark.
fn valley_at_midnight(date: &str) -> World {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/lantern/world.gamecraft");
    let mut world = World::from_json(&std::fs::read_to_string(path).unwrap()).unwrap();
    world.environment.date = Some(Date::parse(date).unwrap());
    world.environment.time_of_day_h = 0.0;
    world.environment.longitude_deg = 0.0;
    world.environment.utc_offset_h = 0.0;
    world.environment.cloud_cover = 0.0;
    world.environment.mist = 0.0;
    world
}

fn player(world: &World) -> gamecraft_world::Entity {
    world
        .entities()
        .find(|e| e.character().is_some())
        .unwrap()
        .clone()
}

/// Saves a still to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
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

/// Mean luminance (Rec. 709, 0 to 255) of every pixel of `p`.
fn mean_luminance(p: &Picture) -> f64 {
    let mut sum = 0.0;
    let mut n = 0u64;
    for px in p.rgba.as_chunks::<4>().0.iter() {
        sum += 0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
        n += 1;
    }
    sum / n as f64
}

/// The share of the pixels of `p` that are near black: no channel above 2 of 255.
fn near_black(p: &Picture) -> f64 {
    let black = p
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0..3].iter().all(|c| *c <= 2))
        .count();
    black as f64 / (f64::from(p.width) * f64::from(p.height))
}

/// Mean luminance (0 to 255) of the bottom third of `p`: the ground near the eye in a view
/// that looks level.
fn near_ground_luminance(p: &Picture) -> f64 {
    let mut sum = 0.0;
    let mut n = 0u64;
    let from = (p.height - p.height / 3) as usize * p.width as usize;
    for px in p.rgba.as_chunks::<4>().0[from..].iter() {
        sum += 0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
        n += 1;
    }
    sum / n as f64
}

fn luminance_round(p: &Picture, px: i64, py: i64, half: i64) -> f64 {
    let mut sum = 0.0;
    let mut n = 0.0;
    for yy in py - half..=py + half {
        for xx in px - half..=px + half {
            assert!(
                (0..i64::from(p.width)).contains(&xx) && (0..i64::from(p.height)).contains(&yy),
                "({xx}, {yy}) is inside the picture"
            );
            let i = ((yy * i64::from(p.width) + xx) * 4) as usize;
            let c: [u8; 3] = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]];
            sum += 0.2126 * f64::from(c[0]) + 0.7152 * f64::from(c[1]) + 0.0722 * f64::from(c[2]);
            n += 1.0;
        }
    }
    sum / n
}

/// Where `point` is in the picture, in pixels.
fn pixel_of(p: &Picture, camera: &Camera, point: [f64; 3]) -> (i64, i64) {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, y] = camera.project(point, aspect).expect("the point is in view");
    (
        ((x * 0.5 + 0.5) * f64::from(p.width)) as i64,
        ((0.5 - y * 0.5) * f64::from(p.height)) as i64,
    )
}

fn request(camera: Camera) -> PictureRequest {
    PictureRequest {
        width: 960,
        height: 540,
        camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    }
}

/// The player's lantern, on or off: the world as it is, or with its only light out.
fn lantern(world: &mut World, on: bool) {
    let id = player(world).id;
    let e = world.entity_mut(id).unwrap();
    let mut light = e.light().unwrap().clone();
    light.on = on;
    e.set_component(gamecraft_world::Component::Light(light));
}

#[test]
fn the_valley_under_the_full_moon_and_on_a_moonless_night() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // ---- the night of the full moon: 28 October 2004, full at 03:00 UT ----
    let mut world = valley_at_midnight("2004-10-28");
    let player = player(&world);
    let eye = DVec3::from_array(Camera::first_person(&player).unwrap().position);
    let moon = world.environment.moon();
    assert!(moon.above_horizon && moon.illuminated > 0.99, "{moon:?}");
    assert!(world.environment.night_is_dark(), "a dated world");
    let towards = DVec3::from_array(moon.direction);
    // Looking at the moon, and level over the valley along its azimuth.
    let at_moon = Camera {
        position: eye.to_array(),
        target: (eye + towards * 10.0).to_array(),
        fov_y_deg: 50.0,
    };
    let level_towards = towards.with_y(0.0).normalize_or(DVec3::NEG_Z);
    let level = Camera {
        position: eye.to_array(),
        target: (eye + level_towards * 10.0).to_array(),
        fov_y_deg: 70.0,
    };
    r.set_hidden_character(Some(player.id));
    // The valley by moonlight alone: the lantern out.
    lantern(&mut world, false);
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    assert!(r.sync(&world, Some(&hf)).is_empty());
    // Looking at the moon, exposed for the moon itself: three stops darker than the
    // moonlight's automatic exposure, at which the clear moonlit sky round the disc would be as
    // bright as the disc, which the renderer clamps (its radiance is that of the sun's on a
    // grey twelve times darker).
    let mut at_the_disc = request(at_moon);
    at_the_disc.exposure = Some(-3.0);
    let full_moon = r.render(&at_the_disc).unwrap();
    assert!(full_moon.problems.is_empty(), "{:?}", full_moon.problems);
    save("night-valley-full-moon.png", &full_moon);
    let full_moon_level = r.render(&request(level)).unwrap();
    save("night-valley-full-moon-level.png", &full_moon_level);

    // ---- the moonless night: 12 November 2004, new at 14:11 UT: the moon is with the sun ----
    let mut world = valley_at_midnight("2004-11-12");
    assert!(
        !world.environment.moon().above_horizon,
        "{:?}",
        world.environment.moon()
    );
    lantern(&mut world, false);
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let moonless = r.render(&request(at_moon)).unwrap();
    save("night-valley-moonless.png", &moonless);
    let moonless_level = r.render(&request(level)).unwrap();
    save("night-valley-moonless-level.png", &moonless_level);

    // The same night with the lantern lit, the game as it is played: its pool is the picture.
    let carried = valley_at_midnight("2004-11-12");
    let hf = carried.terrain.as_ref().unwrap().build().unwrap();
    assert!(r.sync(&carried, Some(&hf)).is_empty());
    let lantern_level = r.render(&request(level)).unwrap();
    save("night-valley-lantern-level.png", &lantern_level);

    // And a world that says its nights are not dark: the sky's faint floor lights the valley.
    let mut floored = valley_at_midnight("2004-11-12");
    floored.environment.dark_night = Some(false);
    lantern(&mut floored, false);
    let hf = floored.terrain.as_ref().unwrap().build().unwrap();
    assert!(r.sync(&floored, Some(&hf)).is_empty());
    let floored_level = r.render(&request(level)).unwrap();
    save("night-valley-moonless-level-floored.png", &floored_level);

    let numbers = |p: &Picture| (mean_luminance(p), near_black(p));
    let (full_mean, full_black) = numbers(&full_moon);
    let (full_level_mean, full_level_black) = numbers(&full_moon_level);
    let (none_mean, none_black) = numbers(&moonless);
    let (none_level_mean, none_level_black) = numbers(&moonless_level);
    let (lantern_mean, lantern_black) = numbers(&lantern_level);
    let (floored_mean, floored_black) = numbers(&floored_level);
    let none_ground = near_ground_luminance(&moonless_level);
    let lantern_pool = near_ground_luminance(&lantern_level);
    let moon_ground = near_ground_luminance(&full_moon_level);
    let line = |what: &str, (mean, black): (f64, f64)| {
        println!(
            "{what}: mean luminance {mean:.2}/255, near black {:.1} %",
            100.0 * black
        );
    };
    line(
        "full moon, looking at it, three stops darker (exposed for the disc)",
        (full_mean, full_black),
    );
    line(
        "full moon, level over the valley",
        (full_level_mean, full_level_black),
    );
    line(
        "moonless, the same view of the sky",
        (none_mean, none_black),
    );
    line(
        "moonless, level, no lamp",
        (none_level_mean, none_level_black),
    );
    line(
        "moonless, level, the lantern carried",
        (lantern_mean, lantern_black),
    );
    line(
        "moonless, level, the night not dark",
        (floored_mean, floored_black),
    );
    println!(
        "the ground near the eye (the bottom third): {moon_ground:.2} under the full moon, \
         {lantern_pool:.2} with the lantern carried, {none_ground:.3} moonless without it"
    );

    // The moon's disc is where its direction projects: a bright point there, many times the
    // sky round it (a disc of 0.52 degrees is 5 pixels wide at this field of view).
    let centre = (eye + towards * 100.0).to_array();
    let (px, py) = pixel_of(&full_moon, &at_moon, centre);
    let disc = luminance_round(&full_moon, px, py, 1);
    let sky_below = luminance_round(&full_moon, px, py + 12, 1);
    let sky_above = luminance_round(&full_moon, px, py - 12, 1);
    println!(
        "the moon at ({px}, {py}): {disc:.1}; the sky 12 px below {sky_below:.1}, above {sky_above:.1}"
    );
    assert!(
        disc > 3.0 * sky_below.max(sky_above) && disc > 60.0,
        "the moon's disc is not where its direction projects: {disc} against {sky_below} and {sky_above}"
    );
    // The moonless sky is black but for the stars: nearly all of it near black, and darker
    // than under the full moon, whose sky is lit.
    assert!(
        none_black > 0.97,
        "a moonless dark night: {:.3} near black",
        none_black
    );
    assert!(none_mean < full_mean, "{none_mean} against {full_mean}");
    assert!(
        full_black < 0.97,
        "the full moon lights the sky: {:.3} near black",
        full_black
    );
    // Looking level: the full moon lights the valley, so far fewer pixels are black than on
    // the moonless night without a lamp, where nothing is lit but the stars.
    assert!(
        full_level_mean > 4.0 * none_level_mean && full_level_mean > 2.0,
        "the moonlit valley: {full_level_mean} against {none_level_mean}"
    );
    assert!(
        full_level_black < none_level_black - 0.2,
        "near black: {:.3} under the moon, {:.3} without it",
        full_level_black,
        none_level_black
    );
    // The ground near the eye under the full moon reads: moonlight one can see by.
    assert!(
        moon_ground > 5.0 && moon_ground > 20.0 * none_ground,
        "the ground near the eye under the full moon: {moon_ground}, against {none_ground} moonless"
    );
    // The lantern's pool carries the moonless night: the ground near the eye is lit (its
    // exposure is metered on the lantern: a 60 cd lantern at the hand, counted from 2 m, is
    // EV 2.3, so the pool reads and little else does), the night beyond is black. A lantern of
    // 8 m range lights a pace or two of ground: most of the picture stays near black.
    assert!(
        lantern_pool > 2.0 && lantern_pool > 20.0 * none_ground && lantern_mean > none_level_mean,
        "the lantern's pool: the ground near the eye {lantern_pool}, against {none_ground} \
         without it; the mean {lantern_mean} against {none_level_mean}"
    );
    assert!(
        lantern_black > 0.5,
        "the night beyond the pool is black: {lantern_black:.3}"
    );
    // A world that says its nights are not dark keeps the faint floor of the sky it always
    // had: the moonless valley is not black.
    assert!(
        floored_black < none_level_black - 0.2,
        "the sky's floor lights the valley: {:.3} against {:.3}",
        floored_black,
        none_level_black
    );
}
