//! A road's image in its bends and over its round ends, on a real GPU (`docs/decisions.md`,
//! 2026-12-26, *A road's image runs on through a bend and straight over a round end*). A
//! checker image lies on a road with bends of 20, 60, 90 and 150 degrees and round ends; a
//! second road ends on it, its round cap on the first road; a third meets it end to end; a
//! fourth, worn, follows the same bends without an image. Seen from above: along the arc round
//! a bend's node, the checker changes colour as on a straight road (before the fix one colour ran round the whole arc: the image's column at the
//! node was smeared into arcs), and so it does along the axis of a round cap (before: one
//! colour from the node to the rim); the worn road's tracks stay darker than its edges round a
//! bend, as they are on a straight leg; and the checker runs on across a terrain chunk's
//! border. The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).
//! The test writes `out/render-road-bend-<view>.png` for a person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::cast_precision_loss
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, HeightField, Road, RoadMaterial, RoadWear, Terrain, TerrainSource,
    World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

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

const W: u32 = 640;
const H: u32 = 480;

/// The roads' width, metres.
const WIDTH: f64 = 6.0;
/// The radius of the arc round a bend the checker is read at: the middle of the third column
/// of squares from the centre line (2.5 squares of 0.5 m), where the filtered image is of one
/// colour and not the grey of a boundary between two columns.
const CHECKER_ARC: f64 = 1.875;
/// The checker's tile, metres along and across; its squares are a eighth of it.
const TILE: f64 = 4.0;

fn heading(deg: f64) -> [f64; 2] {
    [deg.to_radians().cos(), deg.to_radians().sin()]
}

fn perp(a: [f64; 2]) -> [f64; 2] {
    [-a[1], a[0]]
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// The headings of the bendy road's five legs, 40 m each: bends of 20, 60, 90 and 150 degrees.
const HEADINGS: [f64; 5] = [0.0, 20.0, 80.0, 170.0, 20.0];

/// The centre line of the bendy road from (-70, 0), shifted by `by`: six points, the bends at
/// the points 1 to 4.
fn bendy_points(by: [f64; 2]) -> Vec<[f64; 2]> {
    let mut points = vec![[-70.0, 0.0]];
    for deg in HEADINGS {
        let last = points[points.len() - 1];
        let u = heading(deg);
        points.push([last[0] + 40.0 * u[0], last[1] + 40.0 * u[1]]);
    }
    points
        .iter()
        .map(|p| [p[0] + by[0], p[1] + by[1]])
        .collect()
}

/// A PNG of the checker: 8 by 8 squares of light and dark grey, 64 pixels.
fn checker_png() -> Vec<u8> {
    let img = image::RgbaImage::from_fn(64, 64, |x, y| {
        let v = if (x / 8 + y / 8) % 2 == 0 { 215 } else { 45 };
        image::Rgba([v, v, v, 255])
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

fn add(world: &mut World, name: &str, road: Road) {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
}

/// A road of the checker, 6 m wide, round ends.
fn checked(points: Vec<[f64; 2]>, tier: u32) -> Road {
    let mut road = Road::new(points);
    road.width_m = WIDTH;
    road.tier = tier;
    road.material = Some(RoadMaterial {
        base: Some("roads/checker.png".into()),
        repeat_m: Some([TILE, TILE]),
        ..RoadMaterial::default()
    });
    road
}

/// The yard: flat ground of 200 m at 1 m cells (chunks of 64 cells: borders at -36, 28 and 92)
/// at noon; the bendy road, a road ending on its second leg, one meeting it end to end, and the
/// worn road 90 m south.
fn yard() -> (World, HeightField) {
    let mut world = World::new("road-bend", 1);
    let terrain = Terrain {
        size_m: 200.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    let bendy = bendy_points([0.0, 0.0]);
    add(&mut world, "Bendy", checked(bendy.clone(), 0));
    // From the southeast to the middle of the second leg: its round cap lies on the road.
    add(
        &mut world,
        "Tee",
        checked(vec![TEE_START, tee_end(&bendy)], 1),
    );
    // From the bendy road's last node on, 30 degrees off its heading.
    let last = bendy[5];
    let u = heading(50.0);
    add(
        &mut world,
        "Joined",
        checked(
            vec![last, [last[0] + 20.0 * u[0], last[1] + 20.0 * u[1]]],
            1,
        ),
    );
    let mut worn = Road::new(bendy_points([0.0, -90.0]));
    worn.width_m = WIDTH;
    worn.color = [0.3, 0.28, 0.25];
    worn.wear = Some(RoadWear {
        strength: 0.8,
        scale_m: 2.0,
    });
    add(&mut world, "Worn", worn);
    (world, hf)
}

/// Where the road that ends on the bendy one starts.
const TEE_START: [f64; 2] = [30.0, -25.0];

/// The middle of the bendy road's second leg, where the other road ends on it.
fn tee_end(bendy: &[[f64; 2]]) -> [f64; 2] {
    [
        0.5 * (bendy[1][0] + bendy[2][0]),
        0.5 * (bendy[1][1] + bendy[2][1]),
    ]
}

/// The camera straight down over `centre`, seeing `tall` metres from its top to its bottom.
fn above(centre: [f64; 2], tall: f64) -> Camera {
    Camera {
        position: [
            centre[0],
            tall / (2.0 * 30.0f64.to_radians().tan()),
            centre[1],
        ],
        target: [centre[0], 0.0, centre[1]],
        fov_y_deg: 60.0,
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

/// Where a ground point is in `p`.
fn pixel_of(p: &Picture, camera: &Camera, point: [f64; 2]) -> Option<(i64, i64)> {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, y] = camera.project([point[0], 0.05, point[1]], aspect)?;
    let (px, py) = (
        ((x * 0.5 + 0.5) * f64::from(p.width)) as i64,
        ((0.5 - y * 0.5) * f64::from(p.height)) as i64,
    );
    (px >= 0 && py >= 0 && px < i64::from(p.width) && py < i64::from(p.height)).then_some((px, py))
}

/// The light of a pixel, 0 to 255.
fn light(p: &Picture, (x, y): (i64, i64)) -> f64 {
    let i = ((y * i64::from(p.width) + x) * 4) as usize;
    (f64::from(p.rgba[i]) + f64::from(p.rgba[i + 1]) + f64::from(p.rgba[i + 2])) / 3.0
}

/// The light along a path of ground points, a sample each.
fn along(p: &Picture, camera: &Camera, path: &[[f64; 2]]) -> Vec<f64> {
    path.iter()
        .map(|&q| pixel_of(p, camera, q).map_or(f64::NAN, |at| light(p, at)))
        .collect()
}

/// How many runs of one colour `samples` hold: the light is split at the middle of its range
/// (a flat path is one run), and a change counts when the new colour holds for `hold` samples.
fn colour_runs(samples: &[f64], hold: usize) -> usize {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for s in samples.iter().filter(|s| s.is_finite()) {
        lo = lo.min(*s);
        hi = hi.max(*s);
    }
    if !lo.is_finite() || hi - lo < 40.0 {
        return 1;
    }
    let mid = 0.5 * (lo + hi);
    let side = |i: usize| samples.get(i).is_some_and(|s| s.is_finite() && *s > mid);
    let (mut runs, mut stable) = (1, side(0));
    for i in 1..samples.len() {
        let s = side(i);
        if s != stable && (i..i + hold).all(|j| side(j) == s) {
            stable = s;
            runs += 1;
        }
    }
    runs
}

/// The points along the arc of radius `r` about the bend `node` between the legs of directions
/// `u0` and `u1`, on the outer side of the bend, `inset` radians in from each edge, every
/// `step` metres.
fn arc(node: [f64; 2], u0: [f64; 2], u1: [f64; 2], r: f64, inset: f64, step: f64) -> Vec<[f64; 2]> {
    // As the engine places the join: the side the road does not turn to, from the end of the
    // first leg round to the start of the second.
    let sign = if cross(u0, u1) > 0.0 { -1.0 } else { 1.0 };
    let d0 = [sign * perp(u0)[0], sign * perp(u0)[1]];
    let d1 = [sign * perp(u1)[0], sign * perp(u1)[1]];
    let span = cross(d0, d1).abs().atan2(d0[0] * d1[0] + d0[1] * d1[1]);
    let sense = if cross(d0, d1) > 0.0 { 1.0 } else { -1.0 };
    let (a0, a1) = (inset, span - inset);
    let n = ((a1 - a0).abs() * r / step).ceil().max(1.0) as usize;
    (0..=n)
        .map(|i| {
            let phi = a0 + (a1 - a0) * i as f64 / n as f64;
            let (c, s) = (phi.cos(), phi.sin());
            let d = [
                d0[0] * c + sense * perp(d0)[0] * s,
                d0[1] * c + sense * perp(d0)[1] * s,
            ];
            [node[0] + r * d[0], node[1] + r * d[1]]
        })
        .collect()
}

/// The points from `from` along unit `dir` for `long` metres, every `step` metres.
fn line(from: [f64; 2], dir: [f64; 2], long: f64, step: f64) -> Vec<[f64; 2]> {
    let n = (long / step).ceil() as usize;
    (0..=n)
        .map(|i| {
            let t = long * i as f64 / n as f64;
            [from[0] + t * dir[0], from[1] + t * dir[1]]
        })
        .collect()
}

fn mean(samples: &[f64]) -> f64 {
    let (n, sum) = samples
        .iter()
        .filter(|s| s.is_finite())
        .fold((0usize, 0.0), |(n, sum), s| (n + 1, sum + s));
    assert!(n > 0, "no samples on the road");
    sum / n as f64
}

#[test]
fn a_road_s_image_runs_on_through_its_bends_and_straight_over_its_round_ends() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("roads/checker.png", checker_png());
    let (world, hf) = yard();
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let bendy = bendy_points([0.0, 0.0]);
    let square = TILE / 8.0;
    let tracks = WIDTH / 4.0;
    let (mut counts, mut faults) = (Vec::new(), Vec::new());
    // The arc is read at the middle of a column of squares (`CHECKER_ARC`): the tracks' own
    // radius lies on the boundary between two columns, where the filtered image is grey.
    for (k, deg, least) in [(1, 20.0, 1), (2, 60.0, 2), (3, 90.0, 3), (4, 150.0, 5)] {
        let node = bendy[k];
        let (u0, u1) = (heading(HEADINGS[k - 1]), heading(HEADINGS[k]));
        let cam = above(node, 24.0);
        let pic = picture(&mut r, cam);
        save(&format!("render-road-bend-{deg:.0}.png"), &pic);
        // The arc round the node at `CHECKER_ARC`, where the image is true to 6 percent (the
        // radius against two thirds of the half width, where it is true): a square every
        // 0.47 m of arc, so `least` runs of one colour at the least.
        let path = arc(node, u0, u1, CHECKER_ARC, 0.08, 0.05);
        let samples = along(&pic, &cam, &path);
        let runs = colour_runs(&samples, 3);
        counts.push((deg, runs));
        if runs < least {
            faults.push(format!(
                "the {deg}-degree bend: {runs} runs of one colour along the arc round the \
                 node, {least} at the least (a square every {square} m along it): the image \
                 is smeared into arcs"
            ));
        }
        if k == 3 {
            // Also seen from the side, over the 90-degree bend.
            let side = Camera {
                position: [node[0] + 8.0, 9.0, node[1] + 16.0],
                target: [node[0], 0.0, node[1]],
                fov_y_deg: 60.0,
            };
            let pic = picture(&mut r, side);
            save("render-road-bend-90-side.png", &pic);
        }
    }
    println!("runs along the arcs round the bends: {counts:?}");

    // The round cap of the road that ends on the bendy one: along its axis from the node to
    // the rim the checker changes as on the road itself (2.2 m: four squares and more).
    let end = tee_end(&bendy);
    let mut dir = [end[0] - TEE_START[0], end[1] - TEE_START[1]];
    let len = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
    dir = [dir[0] / len, dir[1] / len];
    let cam = above([end[0] + 1.5 * dir[0], end[1] + 1.5 * dir[1]], 24.0);
    let pic = picture(&mut r, cam);
    save("render-road-bend-tee.png", &pic);
    // A quarter of a metre beside the axis, the middle of a column of squares.
    let beside = [
        end[0] + 0.4 * dir[0] + 0.25 * perp(dir)[0],
        end[1] + 0.4 * dir[1] + 0.25 * perp(dir)[1],
    ];
    let runs = colour_runs(&along(&pic, &cam, &line(beside, dir, 2.2, 0.05)), 3);
    println!("runs along the cap's axis: {runs}");
    if runs < 3 {
        faults.push(format!(
            "the round cap: {runs} runs of one colour from the node to the rim, 3 at the \
             least: the image is smeared out of the node"
        ));
    }

    // The end-to-end meeting: the two round ends at the bendy road's last node.
    let cam = above(bendy[5], 24.0);
    let pic = picture(&mut r, cam);
    save("render-road-bend-joined.png", &pic);

    // The worn road: the tracks (a quarter of the width from each edge) are darker than the
    // ground near the edges, round its 90-degree bend as on its straight first leg.
    let worn_points = bendy_points([0.0, -90.0]);
    let drop = |pic: &Picture, cam: &Camera, track: &[[f64; 2]], edge: &[[f64; 2]]| {
        let (t, e) = (mean(&along(pic, cam, track)), mean(&along(pic, cam, edge)));
        (t, e, e - t)
    };
    let node = worn_points[3];
    let (u0, u1) = (heading(HEADINGS[2]), heading(HEADINGS[3]));
    let cam = above(node, 36.0);
    let pic = picture(&mut r, cam);
    save("render-road-bend-worn-90.png", &pic);
    let around = drop(
        &pic,
        &cam,
        &arc(node, u0, u1, tracks, 0.15, 0.05),
        &arc(node, u0, u1, 2.7, 0.15, 0.05),
    );
    let leg = worn_points[0];
    let cam = above([leg[0] + 15.0, leg[1]], 36.0);
    let pic = picture(&mut r, cam);
    save("render-road-bend-worn-straight.png", &pic);
    let straight = drop(
        &pic,
        &cam,
        &line([leg[0] + 5.0, leg[1] + tracks], [1.0, 0.0], 20.0, 0.05),
        &line([leg[0] + 5.0, leg[1] + 2.7], [1.0, 0.0], 20.0, 0.05),
    );
    println!(
        "worn: round the bend the tracks are {light:.0} and the edges {edge:.0} (drop \
         {drop:.1}); on the straight leg {light0:.0} and {edge0:.0} (drop {drop0:.1})",
        light = around.0,
        edge = around.1,
        drop = around.2,
        light0 = straight.0,
        edge0 = straight.1,
        drop0 = straight.2
    );
    if straight.2 <= 6.0 {
        faults.push(format!(
            "the worn road's tracks on a straight leg: {} against {}",
            straight.0, straight.1
        ));
    }
    if around.2 <= 6.0 {
        faults.push(format!(
            "the worn road's tracks round the bend: {} against {} (on the straight leg the \
             drop is {}): the bands do not go round the bend",
            around.0, around.1, straight.2
        ));
    }
    let node = worn_points[4];
    let cam = above(node, 36.0);
    let pic = picture(&mut r, cam);
    save("render-road-bend-worn-150.png", &pic);

    // Across the border of two terrain chunks (z = 28 on the third leg, x = -36 on the
    // first) the checker runs on: as many runs of one colour as over a stretch of the same
    // length away from the border and from the bend's overlap (a square every half metre:
    // 12 over 6 m), a quarter of a metre beside the centre line, the middle of a column.
    let beside = |p: [f64; 2], u: [f64; 2]| [p[0] - 0.25 * u[1], p[1] + 0.25 * u[0]];
    let u = heading(HEADINGS[2]);
    let at = |t: f64| [bendy[2][0] + t * u[0], bendy[2][1] + t * u[1]];
    let border = (28.0 - bendy[2][1]) / u[1];
    let cam = above(at(border), 30.0);
    let pic = picture(&mut r, cam);
    save("render-road-bend-chunk-border-z.png", &pic);
    let over = colour_runs(
        &along(&pic, &cam, &line(beside(at(border - 3.0), u), u, 6.0, 0.05)),
        3,
    );
    let plain = colour_runs(
        &along(&pic, &cam, &line(beside(at(border + 4.0), u), u, 6.0, 0.05)),
        3,
    );
    let u = heading(HEADINGS[0]);
    let at = |t: f64| [bendy[0][0] + t * u[0], bendy[0][1] + t * u[1]];
    let cam = above(at(34.0), 30.0);
    let pic = picture(&mut r, cam);
    save("render-road-bend-chunk-border-x.png", &pic);
    let over_x = colour_runs(
        &along(&pic, &cam, &line(beside(at(31.0), u), u, 6.0, 0.05)),
        3,
    );
    let plain_x = colour_runs(
        &along(&pic, &cam, &line(beside(at(20.0), u), u, 6.0, 0.05)),
        3,
    );
    println!(
        "runs over 6 m: across the border at z = 28 {over}, away from it {plain}; across the \
         border at x = -36 {over_x}, away from it {plain_x}"
    );
    if !(plain >= 11 && over.abs_diff(plain) <= 1 && plain_x >= 11 && over_x.abs_diff(plain_x) <= 1)
    {
        faults.push(format!(
            "the checker does not run on across a chunk's border: {over} against {plain}, \
             and {over_x} against {plain_x}"
        ));
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}
