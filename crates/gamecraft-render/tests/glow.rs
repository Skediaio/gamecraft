//! The `glow` component on a real GPU: a wall with three lit windows at dusk, read from the
//! pixels of a picture and kept as a PNG (`out/render-glow-wall.png`, or `GAMECRAFT_OUT_DIR`);
//! the glow is seen from the front only unless it is two-sided; it casts no shadow; one item
//! per colour, strength and sides with an instance per glow, and nothing left behind; a glow
//! follows a walking character without a rebuild; and the same world without its glows keeps
//! every pixel of its own. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Character, Component, EntityDraft, Glow, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, WorldRenderer::new(device.clone(), queue.clone()))),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// The dusk of the example world's midsummer day at its latitude: the sun 2.5 degrees over
/// the horizon in the north-west.
const DUSK_H: f64 = 19.75;

/// A flat yard of 400 m at dusk, and its height field.
fn yard(time_of_day_h: f64) -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m: 400.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = time_of_day_h;
    (world, hf)
}

fn add(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    components: Vec<Component>,
) -> gamecraft_world::EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A grey wall 12 m wide, 4 m tall and half a metre thick at (0, 0, 4): its south face is
/// z = 4.25 (south is +Z).
fn wall() -> Component {
    Component::Shape(Shape {
        visible: true,
        kind: ShapeKind::Box,
        size: [12.0, 4.0, 0.5],
        color: [0.5, 0.5, 0.5],
        solid: true,
        ..Shape::default()
    })
}

/// Where a window entity stands: on the wall's south face, turned to face south.
fn window_at(
    world: &mut World,
    name: &str,
    x: f64,
    height: f64,
    glow: Glow,
) -> gamecraft_world::EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: [x, height, 4.25 + 0.01],
            rotation_y_deg: 180.0,
            components: vec![Component::Glow(glow)],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn shot(camera: Camera) -> PictureRequest {
    PictureRequest {
        width: 480,
        height: 360,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&shot(camera)).unwrap()
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(name),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

/// Mean (r, g, b) of a square of `half` pixels around (`x`, `y`).
fn mean_around(p: &Picture, x: usize, y: usize, half: usize) -> [f64; 3] {
    let w = p.width as usize;
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for row in y - half..y + half {
        for col in x - half..x + half {
            let i = (row * w + col) * 4;
            for (k, s) in sum.iter_mut().enumerate() {
                *s += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

fn luma(c: [f64; 3]) -> f64 {
    (c[0] + c[1] + c[2]) / 3.0
}

/// How many pixels differ by more than `tolerance` in a channel.
fn changed(a: &Picture, b: &Picture, tolerance: u8) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| (0..3).any(|k| p[k].abs_diff(q[k]) > tolerance))
        .count()
}

#[test]
fn a_wall_with_three_lit_windows_at_dusk() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = yard(DUSK_H);
    add(&mut world, "Wall", [0.0, 0.0, 4.0], vec![wall()]);
    // Three windows 1.2 by 1.5 m, a metre and a half up: two warm white, one orange; a
    // quarter of the wall between them.
    window_at(
        &mut world,
        "West window",
        -3.5,
        1.5,
        Glow::new([1.2, 1.5], [1.0, 0.85, 0.6], 4.0),
    );
    window_at(
        &mut world,
        "Middle window",
        0.0,
        1.5,
        Glow::new([1.2, 1.5], [1.0, 0.85, 0.6], 4.0),
    );
    window_at(
        &mut world,
        "East window",
        3.5,
        1.5,
        Glow::new([1.2, 1.5], [1.0, 0.55, 0.2], 6.0),
    );
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(
        (r.glow_items(), r.glow_instances()),
        (2, 3),
        "one item per colour"
    );
    // From the south-west, 11 m from the wall: the face is seen at an angle, so sample the
    // middle window straight on from the south, 9 m from the wall's face, 1.5 m up.
    let camera = Camera {
        position: [-5.0, 2.0, 13.0],
        target: [0.0, 1.6, 4.25],
        fov_y_deg: 50.0,
    };
    let p = picture(&mut r, camera);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    save("render-glow-wall.png", &p);
    // Face-on from the south, 9 m from the face: the focal length is 386 pixels (a vertical
    // field of view of 50 degrees over 360 pixels), so a metre is 42.9 pixels; a window is 52
    // by 64 pixels, the middle one's centre at (240, 180), the others at x = -+3.5 m = 240
    // -+ 150, and the wall between two windows 1.75 m either side of the middle.
    let face = Camera {
        position: [0.0, 1.5, 13.25],
        target: [0.0, 1.5, 4.25],
        fov_y_deg: 50.0,
    };
    let p = picture(&mut r, face);
    let (centre, west, east) = ((240, 180), (90, 180), (390, 180));
    let between = (315, 180);
    let (m, w, e) = (
        mean_around(&p, centre.0, centre.1, 12),
        mean_around(&p, west.0, west.1, 12),
        mean_around(&p, east.0, east.1, 12),
    );
    let wall_here = mean_around(&p, between.0, between.1, 8);
    let ground = mean_around(&p, 240, 330, 10);
    println!("windows {w:?} {m:?} {e:?}; wall {wall_here:?}; ground {ground:?}");
    // Each window glows: near twice the wall's brightness (the tone mapper compresses what
    // is far brighter into the last of the scale: measured 210 against the wall's 107, ground
    // 54; the bar is 1.7 times the wall), and warm: more red than blue.
    for (name, c) in [("west", w), ("middle", m), ("east", e)] {
        assert!(
            luma(c) > 1.7 * luma(wall_here) + 10.0,
            "{name} window {c:?} against the wall {wall_here:?}"
        );
        assert!(c[0] > c[2] + 12.0, "{name} window {c:?} is not warm");
    }
    // The orange one is redder than the warm white ones: a smaller share of blue in its red
    // (measured 0.75 against 0.91).
    assert!(
        e[2] / e[0] < m[2] / m[0] - 0.1,
        "orange {e:?} against warm white {m:?}"
    );
    // The same wall without its windows: the windows' places are dark where they glowed, and
    // nothing else changed by more than a rounding of the haze.
    let mut bare = world.clone();
    for name in ["West window", "Middle window", "East window"] {
        let id = bare.find(name).unwrap();
        bare.entity_mut(id).unwrap().remove_component("glow");
    }
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    assert_eq!(
        (r.glow_items(), r.glow_instances()),
        (0, 0),
        "nothing is left behind"
    );
    let q = picture(&mut r, face);
    let dark = luma(mean_around(&q, centre.0, centre.1, 12));
    assert!(
        dark * 1.7 < luma(m) && (dark - luma(wall_here)).abs() < 15.0,
        "without the glow the pane is the wall: {dark} against the wall {wall_here:?}"
    );
    let outside = |p: &Picture, q: &Picture, (x, y): (usize, usize), half: usize| {
        let a = mean_around(p, x, y, half);
        let b = mean_around(q, x, y, half);
        (luma(a) - luma(b)).abs()
    };
    // The sky above the wall, the wall 0.8 m outside each outer window (the windows span
    // x = -4.1 to -2.9 and 2.9 to 4.1), and the ground before it.
    for (at, half) in [
        ((240, 60), 10),
        ((30, 180), 8),
        ((450, 180), 8),
        ((240, 330), 10),
    ] {
        let d = outside(&p, &q, at, half);
        assert!(
            d < 12.0,
            "around ({} {}) the pictures differ by {d}",
            at.0,
            at.1
        );
    }
    // The glow lights nothing: the wall well under a window is the wall. (That is a `light`'s
    // work.) Half a metre below the middle window's lower edge, against the same height
    // between the windows, clear of the bloom of the panes.
    let under = luma(mean_around(&p, 240, 180 + 32 + 21, 4));
    let beside = luma(mean_around(&p, 315, 180 + 32 + 21, 4));
    assert!(
        under < beside * 1.6,
        "below the window {under} against the wall {beside}"
    );
}

#[test]
fn a_glow_shows_its_front_unless_it_is_two_sided_and_casts_no_shadow() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = yard(12.0);
    // Two green panes 1 m square, 3.5 m up at x = -1 and x = +1, facing south (their front
    // towards +Z), the east one two-sided.
    let front = Glow::new([1.0, 1.0], [0.2, 1.0, 0.4], 6.0);
    let both = front.clone().two_sided();
    let pane = |world: &mut World, name: &str, x: f64, glow: Glow| {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 3.5, 0.0],
                rotation_y_deg: 180.0,
                components: vec![Component::Glow(glow)],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let one_sided = pane(&mut world, "Front", -1.0, front);
    pane(&mut world, "Both", 1.0, both);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(
        (r.glow_items(), r.glow_instances()),
        (2, 2),
        "the sides are of the key"
    );
    // From the south, 8 m away: a metre is 48.3 pixels, the panes at x = 240 -+ 48.
    let at = |eye_z: f64| Camera {
        position: [0.0, 3.5, eye_z],
        target: [0.0, 3.5, 0.0],
        fov_y_deg: 50.0,
    };
    let (left, right) = ((192, 180), (288, 180));
    let green = |p: &Picture, at: (usize, usize)| mean_around(p, at.0, at.1, 8);
    let p = picture(&mut r, at(8.0));
    let (sl, sr) = (green(&p, left), green(&p, right));
    // Green where the sky is blue: the pane's green stands over its red and its blue (the
    // tone mapper compresses [0.2, 1, 0.4] at strength 6 to about [121, 180, 135]).
    let pane_is = |c: [f64; 3]| c[1] - c[0] > 30.0 && c[1] - c[2] > 25.0;
    assert!(pane_is(sl) && pane_is(sr), "{sl:?} {sr:?}");
    // The same world without its panes, from the north: what a pane hides when its back is
    // turned is what is there without it.
    let mut bare = world.clone();
    bare.entity_mut(one_sided).unwrap().remove_component("glow");
    bare.entity_mut(bare.find("Both").unwrap())
        .unwrap()
        .remove_component("glow");
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let sky = picture(&mut r, at(-8.0));
    let (bl, br) = (green(&sky, left), green(&sky, right));
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let q = picture(&mut r, at(-8.0));
    // Seen from the north the east pane (+x) is on the picture's left: the two-sided one.
    let (nl, nr) = (green(&q, left), green(&q, right));
    assert!(pane_is(nl), "two-sided from behind: {nl:?}");
    // (The noon sky is bright: the pane is no brighter than it once tone-mapped, measured
    // [93, 159, 114] against the sky's [152, 165, 150]; what tells it apart is its colour.)
    assert!(
        (0..3).any(|k| (nl[k] - bl[k]).abs() > 30.0),
        "the two-sided pane against the sky {bl:?}: {nl:?}"
    );
    assert!(
        (0..3).all(|k| (nr[k] - br[k]).abs() < 12.0),
        "one-sided from behind is not there: {nr:?} against the sky {br:?}"
    );
    save("render-glow-sides.png", &q);
    // No shadow: the one-sided pane 1.25 m in front of a sunlit wall, at noon (the sun 63
    // degrees up in the south), where its shadow would fall from 0.5 to 1.5 m up the wall.
    // The wall half a metre below that, against the wall beside it: the same.
    add(&mut world, "Wall", [0.0, 0.0, 1.0], vec![wall()]);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let p = picture(
        &mut r,
        Camera {
            position: [-1.0, 3.5, 9.0],
            target: [-1.0, 3.5, 1.25],
            fov_y_deg: 50.0,
        },
    );
    // 7.75 m from the wall: a metre is 49.9 pixels; the shadow's middle at 1 m up, 2.5 m
    // below the axis.
    let below = luma(mean_around(&p, 240, 180 + 125, 4));
    let beside = luma(mean_around(&p, 240 + 75, 180 + 125, 4));
    assert!(
        (below - beside).abs() < 0.1 * beside,
        "under the pane {below} against the wall {beside}"
    );
}

#[test]
fn a_glow_follows_a_walking_character_without_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = yard(DUSK_H);
    // A red lamp two-sided, wider than the character, at its feet (the quad is centred on the
    // entity's position: its lower half is under the ground), seen from above and the south.
    let walker = add(
        &mut world,
        "Walker",
        [0.0, 0.0, 0.0],
        vec![
            Component::Character(Character::default()),
            Component::Glow(Glow::new([1.2, 1.0], [1.0, 0.1, 0.1], 20.0).two_sided()),
        ],
    );
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let camera = Camera {
        position: [0.0, 6.0, 10.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    let builds = r.rebuild_count();
    // Three metres to the east: within the view (its horizontal half-angle is 31 degrees).
    world.entity_mut(walker).unwrap().position = [3.0, 0.0, 0.0];
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(
        r.rebuild_count(),
        builds,
        "a character's walk rebuilds nothing"
    );
    let after = picture(&mut r, camera);
    assert!(after.problems.is_empty(), "{:?}", after.problems);
    // The same character moved without its lamp: the lamp is what differs.
    let mut bare = world.clone();
    bare.entity_mut(walker).unwrap().remove_component("glow");
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let bare = picture(&mut r, camera);
    assert!(
        changed(&bare, &after, 40) >= 20,
        "{} pixels: the lamp did not follow",
        changed(&bare, &after, 40)
    );
    save("render-glow-walker.png", &after);
}
