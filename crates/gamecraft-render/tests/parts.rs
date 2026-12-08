//! Separable parts in a picture (`docs/design/clips.md`): the example weapon
//! (`examples/models/example-weapon.glb`, made by `tools/models/example_weapon.py`) with a
//! launcher that holds a cover and a bolt by state, ejects a part and drops the magazine. A
//! node no clip moves is a list of its own when a launcher names it, so it can be hidden and
//! drawn loose; a held part is drawn at the last pose of its state's clip; a node that is out
//! draws nothing; a loose part is drawn with its node's mesh where its body lies. The GPU
//! test skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`). The stills are
//! written next to the example weapon's (`render-parts-{rest,held,out,loose}.png`), and the
//! selector's with them (`render-parts-selector-{semi,auto,mid}.png`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_render::model;
use gamecraft_render::{
    Camera, HeldPart, LoosePart, Picture, PictureRequest, Shot, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, EntityId, FireMode, Model, World};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());
const ASSET: &str = "models/example-weapon.glb";
/// How far the bolt carrier travels back in `bolt_back`: the script's `BACK_M`.
const BACK_M: f64 = 0.10;
/// Where the example weapon stands: its magazine hangs from 10 cm above its origin to 10 cm
/// below.
const AT: [f64; 3] = [0.0, 0.3, 0.0];
const W: usize = 480;
const H: usize = 360;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn weapon() -> Vec<u8> {
    let path = repo().join("examples/models/example-weapon.glb");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// The launcher the example weapon is shown with: its cover and its bolt held by state, its
/// selector at the fire mode's position, a part ejected on every shot (here the front sight,
/// a node no clip moves: the demanding case) and the magazine dropped on an empty reload.
fn launcher(ejected: &str) -> Component {
    serde_json::from_value(serde_json::json!({
        "type": "launcher", "rate_s": 0.1, "magazine": 2, "reload_s": 1.5, "dispersion_mrad": 0,
        "parts": {
            "cover": {"node": "port_cover", "states": {"open": "cover_open"}},
            "bolt": {"node": "bolt_carrier", "states": {"back": "bolt_back"}},
            "selector": {"node": "selector", "at_start": "semi",
                         "states": {"semi": "selector_semi", "auto": "selector_auto"}},
        },
        "ejects": {"node": ejected, "socket": "eject_port", "speed_mps": 3, "spin_rps": 6,
                   "mass_kg": 0.01, "life_s": 10},
        "drops": {"node": "magazine", "mass_kg": 0.2, "life_s": 30},
    }))
    .expect("a launcher")
}

/// A world with the example weapon on one entity, in still air under a clear sky.
fn world(ejected: &str) -> (World, EntityId) {
    let mut w = World::new("parts", 1);
    w.environment.wind_speed_mps = 0.0;
    w.environment.cloud_cover = 0.0;
    let id = w
        .add_entity(EntityDraft {
            name: "Example weapon".into(),
            position: AT,
            components: vec![Component::Model(Model::of(ASSET)), launcher(ejected)],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, id)
}

/// From the weapon's right side, 1 m away, at the height of the bolt carrier: its travel
/// back (along +z) is a move to the left of the picture.
fn side() -> Camera {
    Camera {
        position: [AT[0] + 1.0, AT[1] + 0.155, AT[2] - 0.10],
        target: [AT[0], AT[1] + 0.155, AT[2] - 0.10],
        fov_y_deg: 40.0,
    }
}

/// From the right and a little above, 2 m away: the whole weapon from the muzzle to the
/// stock, the magazine under it, and the ground beside it.
fn whole() -> Camera {
    Camera {
        position: [AT[0] + 2.0, AT[1] + 0.2, AT[2] - 0.35],
        target: [AT[0] + 0.2, AT[1], AT[2] - 0.35],
        fov_y_deg: 50.0,
    }
}

/// From the weapon's left side, 25 cm from the selector lever (which sticks out to the left
/// of the receiver, pointing back from its pivot): close enough that its 30-degree turn is
/// tens of pixels. The lever's pivot, 12 cm over the origin and 3 cm behind it.
const LEVER: [f64; 3] = [-0.02, AT[1] + 0.12, 0.03];

fn lever() -> Camera {
    Camera {
        position: [LEVER[0] - 0.25, LEVER[1], LEVER[2] + 0.015],
        target: [LEVER[0], LEVER[1], LEVER[2] + 0.015],
        fov_y_deg: 40.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: W as u32,
        height: H as u32,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The pixel column and row of `point` in a picture of `camera`.
fn pixel(camera: &Camera, point: [f64; 3]) -> (usize, usize) {
    let [x, y] = camera
        .project(point, W as f64 / H as f64)
        .expect("in front");
    (
        ((x + 1.0) * 0.5 * W as f64).round() as usize,
        ((1.0 - y) * 0.5 * H as f64).round() as usize,
    )
}

/// Mean luma of a `n` x `n` square of pixels around (`x`, `y`).
fn luma_around(p: &Picture, x: usize, y: usize, n: usize) -> f64 {
    let half = n / 2;
    let mut sum = 0.0;
    let mut count = 0;
    for row in y.saturating_sub(half)..(y + half + 1).min(H) {
        for col in x.saturating_sub(half)..(x + half + 1).min(W) {
            let i = (row * W + col) * 4;
            sum +=
                (f64::from(p.rgba[i]) + f64::from(p.rgba[i + 1]) + f64::from(p.rgba[i + 2])) / 3.0;
            count += 1;
        }
    }
    sum / count as f64
}

fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

/// How many pixels of `a` and `b` differ, how many of those lie within `radius` pixels of the
/// pixel of `point` in a picture of `camera` (the lever's neighbourhood), and how many of the
/// rest are stray: outside it and not below it, where a part's shadow falls onto what is under
/// it.
fn differing_near(
    a: &Picture,
    b: &Picture,
    camera: &Camera,
    point: [f64; 3],
    radius: usize,
) -> (usize, usize, usize) {
    let (cx, cy) = pixel(camera, point);
    let mut inside = 0;
    let mut total = 0;
    let mut stray = 0;
    for row in 0..a.height as usize {
        for col in 0..a.width as usize {
            let i = (row * a.width as usize + col) * 4;
            let differs = (0..4).any(|c| a.rgba[i + c].abs_diff(b.rgba[i + c]) > 2);
            if differs {
                total += 1;
                let dx = col as i64 - cx as i64;
                let dy = row as i64 - cy as i64;
                if dx * dx + dy * dy <= (radius * radius) as i64 {
                    inside += 1;
                } else if dy <= 0 {
                    stray += 1;
                }
            }
        }
    }
    (inside, total, stray)
}

fn save(name: &str, p: &Picture) {
    let dir =
        std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(|| repo().join("out"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

// ------------------------------------------------------------------------- on the CPU

/// A node no clip moves is a list of its own when a launcher names it: the front sight's
/// triangles move with the front sight, as the bolt carrier's do with it; without the name
/// they are the model's at rest. Every node has its name.
#[test]
fn a_named_part_is_a_list_of_its_own_whether_a_clip_moves_it() {
    let bytes = weapon();
    let plain = model::parse(&bytes, &|_: &str| None).expect("the renderer reads it");
    let apart = model::parse_parts(
        &bytes,
        &|_: &str| None,
        &[],
        &["front_sight".to_string(), "case".to_string()],
    )
    .expect("the renderer reads it");
    let a = plain.animation.as_ref().expect("animated");
    let b = apart.animation.as_ref().expect("animated");
    let sight = (0..b.names.len())
        .find(|&i| b.names[i] == "front_sight")
        .expect("the front sight");
    let case = (0..b.names.len())
        .find(|&i| b.names[i] == "case")
        .expect("the case");
    assert_eq!(b.names.len(), b.rig.parents.len());
    assert!(a.separable.is_empty());
    assert_eq!(b.separable, BTreeSet::from([case, sight]));
    // The front sight: at rest without the name, its own mover with it; the case moves with
    // itself either way (`fire` keys it).
    assert_eq!(a.mover_of(sight), None);
    assert_eq!(b.mover_of(sight), Some(sight));
    assert_eq!(a.mover_of(case), Some(case));
    assert_eq!(b.mover_of(case), Some(case));
    let of = |data: &model::ModelData, node: Option<usize>| {
        data.prims
            .iter()
            .filter(|p| p.mover == node)
            .map(|p| p.indices.len() / 3)
            .sum::<usize>()
    };
    // The model's triangles at rest lose the front sight's twelve; they are a list of their own.
    assert_eq!(of(&plain, None) - of(&apart, None), 12);
    assert_eq!(of(&apart, Some(sight)), 12);
    assert_eq!(of(&plain, Some(sight)), 0);
    // Nothing else moved, and nothing is wrong.
    assert_eq!(plain.prims.len() + 1, apart.prims.len());
    assert!(apart.warnings.is_empty(), "{:?}", apart.warnings);
    // A `_LOD<n>` node is named by its base, and the name is the group's finest: the coarser
    // level is not separable itself and stands in for the finest, as with a clip.
    let lods = model::parse_parts(&bytes, &|_: &str| None, &[], &["receiver".to_string()])
        .expect("the renderer reads it");
    let c = lods.animation.as_ref().expect("animated");
    let (fine, coarse) = (
        (0..c.names.len())
            .find(|&i| c.names[i] == "receiver_LOD0")
            .expect("receiver_LOD0"),
        (0..c.names.len())
            .find(|&i| c.names[i] == "receiver_LOD1")
            .expect("receiver_LOD1"),
    );
    assert_eq!(c.separable, BTreeSet::from([fine]));
    assert_eq!(c.mover_of(fine), Some(fine));
    assert_eq!(c.mover_of(coarse), Some(fine), "LOD1 stands in for LOD0");
    assert_eq!(
        lods.prims.iter().filter(|p| p.mover == Some(fine)).count(),
        2,
        "both levels in one list"
    );
}

// ------------------------------------------------------------------------- on the GPU

/// A held part is drawn at the last pose of its state's clip and a node that is out draws
/// nothing, with the instance lists as the rows have them; a loose part is drawn with its
/// node's mesh where its body lies, and goes when it is no longer set.
#[test]
fn held_out_and_loose_parts_show_in_the_picture() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new_for_stills(device, queue);
    r.provide_asset(ASSET, weapon());
    let (w, id) = world("front_sight");
    assert_eq!(r.sync(&w, None), Vec::<String>::new());

    // ---- held: the cover open, the bolt back, seen from the right at the carrier's height.
    let camera = side();
    let rest = picture(&mut r, camera, 0.0);
    save("render-parts-rest.png", &rest);
    // On the carrier's bar, 2.5 cm before its front end: the 10 cm it travels back leaves
    // that end clear (the bar is 14 cm long), the case that sits in the port shows beside it
    // once the carrier has left, and where the sample ends up is clear of the rear sight; so
    // the samples are 3 x 3 pixels.
    let bolt_at = |dz: f64| [AT[0], AT[1] + 0.155, AT[2] - 0.075 + dz];
    let (x0, y0) = pixel(&camera, bolt_at(0.0));
    let (x1, y1) = pixel(&camera, bolt_at(BACK_M));
    let (cx, cy) = pixel(&camera, [AT[0] + 0.02, AT[1] + 0.1735, AT[2] - 0.10]);
    println!(
        "BOLT rest at ({x0}, {y0}), back at ({x1}, {y1}); COVER at ({cx}, {cy}); projected \
         shift {} px for {BACK_M} m",
        x0 as i64 - x1 as i64
    );
    let is_bolt = |v: f64| (120.0..170.0).contains(&v);
    let is_sky = |v: f64| v > 170.0;
    let is_dark = |v: f64| v < 90.0;
    let luma = |p: &Picture, x: usize, y: usize, n: usize| luma_around(p, x, y, n);
    let here = |p: &Picture| luma(p, x0, y0, 3);
    let there = |p: &Picture| luma(p, x1, y1, 3);
    // At rest the bolt is where it rests, the sky is where it goes, and the cover (dark
    // steel) hangs beside the carrier's upper edge.
    println!(
        "REST where the bolt rests / where it goes: {} / {}; cover closed: {}",
        here(&rest),
        there(&rest),
        luma(&rest, cx, cy, 1)
    );
    assert!(
        is_bolt(here(&rest)) && is_sky(there(&rest)),
        "at rest the bolt is where it rests"
    );
    assert!(
        is_dark(luma(&rest, cx, cy, 1)),
        "the cover closed: {}",
        luma(&rest, cx, cy, 1)
    );
    let part = |node: &str, clip: Option<&str>| HeldPart {
        node: node.into(),
        clip: clip.map(str::to_string),
    };
    r.set_held_parts(BTreeMap::from([(
        id,
        vec![part("bolt_carrier", Some("bolt_back"))],
    )]));
    let back = picture(&mut r, camera, 0.0);
    save("render-parts-bolt-back.png", &back);
    // The bolt carrier is 10 cm back, the same bar.
    println!(
        "HELD where the bolt rests / where it goes: {} / {}",
        here(&back),
        there(&back)
    );
    assert!(
        is_sky(here(&back)) && is_bolt(there(&back)),
        "the bolt is held back"
    );
    assert!(
        (there(&back) - here(&rest)).abs() < 15.0,
        "the same bar, moved"
    );
    // Measured off the picture: the bar's left edge along its row, at rest and held back.
    let left_edge = |p: &Picture, y: usize| {
        (0..W)
            .find(|&x| is_bolt(luma(p, x, y, 7)) && is_bolt(luma(p, x + 4, y, 7)))
            .unwrap_or(usize::MAX)
    };
    let measured = left_edge(&rest, y0) as i64 - left_edge(&back, y0) as i64;
    let projected = x0 as i64 - x1 as i64;
    println!("BOLT left edge moved {measured} px, projected {projected} px");
    assert!(
        (measured - projected).abs() <= 3,
        "{measured} against {projected}"
    );

    // The cover open alone: it swung up and away, and the sky shows where it hung.
    r.set_held_parts(BTreeMap::from([(
        id,
        vec![part("port_cover", Some("cover_open"))],
    )]));
    let open = picture(&mut r, camera, 0.0);
    save("render-parts-held.png", &open);
    let cover = luma(&open, cx, cy, 1);
    println!(
        "COVER open: {cover}, closed: {}; the bolt stayed home: {}",
        luma(&rest, cx, cy, 1),
        here(&open)
    );
    assert!(is_sky(cover), "the cover is open: {cover}");
    assert!(is_bolt(here(&open)), "the bolt stayed home");

    // A state without a clip, a clip the model has not and a node the file has not change
    // nothing; the next picture without them is the rest again.
    let mut nothing = BTreeMap::new();
    nothing.insert(
        id,
        vec![
            HeldPart {
                node: "port_cover".into(),
                clip: None,
            },
            HeldPart {
                node: "bolt_carrier".into(),
                clip: Some("no_such_clip".into()),
            },
            HeldPart {
                node: "no_such_node".into(),
                clip: Some("bolt_back".into()),
            },
        ],
    );
    r.set_held_parts(nothing);
    assert_eq!(differing(&picture(&mut r, camera, 0.0), &rest), 0);
    r.set_held_parts(BTreeMap::new());

    // ---- out and loose, from further away: the magazine, the front sight, the ground beside.
    let camera = whole();
    let rest = picture(&mut r, camera, 0.0);
    save("render-parts-whole.png", &rest);
    // The magazine's side, 5 cm under the receiver; the front sight's post at the muzzle's.
    let (mx, my) = pixel(&camera, [AT[0] + 0.015, AT[1] - 0.05, AT[2] - 0.08]);
    let (sx, sy) = pixel(&camera, [AT[0], AT[1] + 0.16, AT[2] - 0.72]);
    // A front sight and a magazine lying beside the weapon, half a metre to its right.
    let sight_at = [AT[0] + 0.6, AT[1] + 0.02, AT[2] - 0.30];
    let mag_at = [AT[0] + 0.6, AT[1] + 0.2, AT[2] - 0.42];
    let (lx, ly) = pixel(&camera, [sight_at[0], sight_at[1] + 0.02, sight_at[2]]);
    let (gx, gy) = pixel(&camera, [mag_at[0], mag_at[1] - 0.10, mag_at[2]]);
    println!(
        "MAGAZINE at ({mx}, {my}), SIGHT at ({sx}, {sy}), loose sight at ({lx}, {ly}), loose \
         magazine at ({gx}, {gy})"
    );
    // The front sight's post is a pixel and a half wide at this distance: the darkest pixel
    // of a strip of columns along its row is the post when it stands, the sky when not.
    let darkest = |p: &Picture, x: usize, y: usize| {
        (x.saturating_sub(3)..=x + 3)
            .map(|col| luma(p, col, y, 1))
            .fold(f64::MAX, f64::min)
    };
    println!(
        "REST magazine {}, sight {} (darkest), loose sight's place {} (darkest), loose \
         magazine's place {}",
        luma(&rest, mx, my, 5),
        darkest(&rest, sx, sy),
        darkest(&rest, lx, ly),
        luma(&rest, gx, gy, 5)
    );
    assert!(
        is_dark(luma(&rest, mx, my, 5)),
        "the magazine hangs under the receiver: {}",
        luma(&rest, mx, my, 5)
    );
    assert!(
        is_dark(darkest(&rest, sx, sy)),
        "the front sight stands on the barrel: {}",
        darkest(&rest, sx, sy)
    );
    let beside = (darkest(&rest, lx, ly), luma(&rest, gx, gy, 5));
    println!("BESIDE the weapon, nothing: {} and {}", beside.0, beside.1);

    // Out: the magazine and the front sight draw nothing; the receiver stays.
    let mut out = BTreeMap::new();
    out.insert(id, vec!["magazine".to_string(), "front_sight".to_string()]);
    r.set_out_nodes(out);
    let gone = picture(&mut r, camera, 0.0);
    save("render-parts-out.png", &gone);
    let (mag, sight) = (luma(&gone, mx, my, 5), darkest(&gone, sx, sy));
    println!("OUT: magazine {mag}, sight {sight} (darkest)");
    assert!(
        (mag - luma(&rest, mx, my, 5)).abs() > 30.0,
        "the magazine is out: {mag}"
    );
    assert!(is_sky(sight), "the sight is out: {sight}");
    let (rx, ry) = pixel(&camera, [AT[0] + 0.02, AT[1] + 0.12, AT[2] - 0.05]);
    assert!(
        (luma(&gone, rx, ry, 5) - luma(&rest, rx, ry, 5)).abs() < 3.0,
        "the receiver stays"
    );
    // Measured: how many pixels differ, against what the magazine's face covers.
    let changed = differing(&gone, &rest);
    let [ax, ay] = camera
        .project(
            [AT[0] + 0.015, AT[1] - 0.10, AT[2] - 0.08],
            W as f64 / H as f64,
        )
        .unwrap();
    let [bx, _by] = camera
        .project(
            [AT[0] + 0.015, AT[1] - 0.10, AT[2] + 0.08],
            W as f64 / H as f64,
        )
        .unwrap();
    let [_cx2, cy2] = camera
        .project(
            [AT[0] + 0.015, AT[1] + 0.10, AT[2] - 0.08],
            W as f64 / H as f64,
        )
        .unwrap();
    let wide = ((ax - bx).abs() * 0.5 * W as f64).round() as usize;
    let tall = ((ay - cy2).abs() * 0.5 * H as f64).round() as usize;
    // (The grip stands before part of the face, so fewer differ than it covers.)
    println!("OUT {changed} pixels differ; the magazine's face is about {wide} x {tall} px");
    assert!(
        changed >= wide * tall / 3,
        "{changed} against {wide} x {tall}"
    );

    // Loose: a front sight and a magazine lie beside the weapon, each with its node's mesh.
    let frame = |at: [f64; 3]| LoosePart {
        asset: ASSET.to_string(),
        node: String::new(),
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
        thrown: None,
    };
    let mut sight_part = frame(sight_at);
    sight_part.node = "front_sight".to_string();
    let mut mag_part = frame(mag_at);
    mag_part.node = "magazine".to_string();
    r.set_loose_parts(vec![sight_part, mag_part]);
    let loose = picture(&mut r, camera, 0.0);
    save("render-parts-loose.png", &loose);
    assert_eq!(r.loose_items(), 2, "one item per (asset, node)");
    assert_eq!(r.loose_instances(), [1, 1]);
    let (l_sight, l_mag) = (darkest(&loose, lx, ly), luma(&loose, gx, gy, 5));
    println!(
        "LOOSE sight {l_sight} (was {}), magazine {l_mag} (was {})",
        beside.0, beside.1
    );
    assert!(
        is_dark(l_sight) && (l_mag - beside.1).abs() > 30.0,
        "both lie there, drawn"
    );
    // They are where their frames are: the magazine hangs 10 cm below its frame's origin.
    let (gx2, gy2) = pixel(&camera, [mag_at[0], mag_at[1] - 0.015, mag_at[2]]);
    let top = luma(&loose, gx2, gy2, 1);
    let (gx3, gy3) = pixel(&camera, [mag_at[0], mag_at[1] + 0.03, mag_at[2]]);
    let above = luma(&loose, gx3, gy3, 1);
    println!(
        "LOOSE magazine just under its origin {top}, 3 cm above it {above} (nothing there \
         before: {})",
        luma(&rest, gx3, gy3, 1)
    );
    assert!(
        (top - luma(&rest, gx2, gy2, 1)).abs() > 30.0
            && (above - luma(&rest, gx3, gy3, 1)).abs() < 6.0,
        "the magazine's top is its frame's origin"
    );

    // No longer loose: nothing is drawn, and the item waits empty.
    r.set_loose_parts(Vec::new());
    assert_eq!(differing(&picture(&mut r, camera, 0.0), &gone), 0);
    assert_eq!(r.loose_instances(), [0, 0]);
    // A part of a model that is not shown is not drawn, and says nothing.
    let mut elsewhere = frame([0.0, 0.0, 0.0]);
    elsewhere.asset = "models/nothing.glb".into();
    elsewhere.node = "case".into();
    r.set_loose_parts(vec![elsewhere]);
    assert_eq!(r.loose_items(), 2);
    assert_eq!(differing(&picture(&mut r, camera, 0.0), &gone), 0);

    // The out nodes back in: the rest again; a build frees the loose items with the scene.
    r.set_loose_parts(Vec::new());
    r.set_out_nodes(BTreeMap::new());
    assert_eq!(differing(&picture(&mut r, camera, 0.0), &rest), 0);
    let mut moved = w.clone();
    moved.entity_mut(id).expect("the weapon").position = [AT[0], AT[1] + 0.01, AT[2]];
    assert_eq!(r.sync(&moved, None), Vec::<String>::new());
    assert_eq!(r.loose_items(), 0, "freed with the build");
}

/// The selector follows the fire mode (`feat/parts` met `feat/actions`,
/// `docs/design/clips.md`): a change told by the simulation plays the lever's clip and the
/// picture shows the lever turning, between where it was and where the state holds it; from
/// the clip's end on the state holds it; nothing else in the picture moves.
#[test]
fn a_selector_change_plays_its_clip_and_then_the_state_holds_it() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let (w, id) = world("front_sight");
    let mut r = WorldRenderer::new_for_stills(device, queue);
    r.provide_asset(ASSET, weapon());
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let camera = lever();
    let held = |state: &str| {
        BTreeMap::from([(
            id,
            vec![HeldPart {
                node: "selector".into(),
                clip: Some(format!("selector_{state}")),
            }],
        )])
    };
    // Where the lever rests for each mode: the end of its clip.
    r.set_held_parts(held("semi"));
    let semi = picture(&mut r, camera, 1.0);
    r.set_held_parts(held("auto"));
    let auto = picture(&mut r, camera, 1.0);
    save("render-parts-selector-semi.png", &semi);
    save("render-parts-selector-auto.png", &auto);
    let (inside, total, stray) = differing_near(&semi, &auto, &camera, LEVER, 80);
    println!(
        "LEVER pivot at pixel {:?}: {inside} pixels near the lever, {total} in all, {stray} \
         stray",
        pixel(&camera, LEVER)
    );
    assert!(inside >= 60, "the lever turned 30 degrees: {inside}");
    assert_eq!(
        stray, 0,
        "nothing moved above or beside the lever: only its shadow"
    );
    // The simulation changed the mode to semi and told it at 1.0 s: the clip turns the lever
    // for 0.25 s and the picture shows it on the way, from where it was (auto) towards where
    // the state now holds it (semi).
    r.shot(id, Shot::Selector(FireMode::Semi), 1.0, AT, None);
    r.set_held_parts(held("semi"));
    let early = picture(&mut r, camera, 1.05);
    let mid = picture(&mut r, camera, 1.125);
    let (early_auto, _, _) = differing_near(&early, &auto, &camera, LEVER, 80);
    let (mid_auto, _, mid_stray) = differing_near(&mid, &auto, &camera, LEVER, 80);
    let (mid_semi, _, _) = differing_near(&mid, &semi, &camera, LEVER, 80);
    println!(
        "LEVER playing: 0.05 s from auto {early_auto}; 0.125 s from auto {mid_auto}, from semi \
         {mid_semi}"
    );
    assert!(
        early_auto >= 20,
        "the lever is leaving where it was: {early_auto}"
    );
    assert!(
        mid_auto >= 40 && mid_semi >= 40,
        "the lever is between the two"
    );
    assert_eq!(
        mid_stray, 0,
        "nothing moved above or beside the lever while it plays"
    );
    save("render-parts-selector-mid.png", &mid);
    // From the clip's end on, the state holds it: exactly the picture of the state.
    let after = picture(&mut r, camera, 1.25);
    assert_eq!(differing(&after, &semi), 0, "the state holds the lever");
    save("render-parts-selector-semi.png", &semi);
    save("render-parts-selector-auto.png", &auto);
}
