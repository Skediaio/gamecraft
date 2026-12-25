//! Levels of detail of skinned meshes on a real GPU (`docs/design/characters.md`, *Levels of
//! detail of skinned meshes*): a character's body changes level where a rigid model of its
//! size would, with the rigid models' hysteresis, without a rebuild of the scene; a squad far
//! away submits a share of the triangles it submits up close. Counted on the numbers the
//! renderer reports with a picture (`Picture::stats`) for 1, 10 and 50 characters at near,
//! mid and far distance, before (the mannequin as committed, one level) and after (the
//! mannequin with a second level). The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`).
//!
//! The second level is built in the test, not by Blender: each body region `body_<x>` of the
//! mannequin becomes `body_<x>_LOD0`, and a twin `body_<x>_LOD1` draws the same vertices
//! (their skin and weights untouched) through an index list of its own, the region clustered
//! on a 5 cm grid: about a fifth of the triangles. With `GAMECRAFT_EVIDENCE=1` the squad of
//! ten is written as stills at 1280 x 720 to `out/m6b-evidence/`, the level in each name.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Model, ModelCollider, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// The mannequin as committed: one level.
const BEFORE: &str = "characters/mannequin.glb";
/// The mannequin with a second level, built in the test.
const AFTER: &str = "characters/mannequin-lod.glb";
/// The grid the second level clusters each region's vertices on, metres.
const CLUSTER_M: f32 = 0.05;
/// The squads counted.
const SQUADS: [usize; 3] = [1, 10, 50];
/// How far the camera stands from the squad's front row, metres: near, mid, far.
const DISTANCES: [(&str, f64); 3] = [("near", 4.0), ("mid", 20.0), ("far", 60.0)];
/// The size of the pictures, as the evidence asks.
const SIZE: (u32, u32) = (1280, 720);

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn body() -> Vec<u8> {
    std::fs::read(repo().join("examples/characters/mannequin.glb")).unwrap()
}

/// The bytes of accessor `index` of the document: its offset in `bin`, its count and its
/// stride (tightly packed when the view says none).
fn view_of(doc: &Value, index: usize, size: usize) -> (usize, usize, usize) {
    let a = &doc["accessors"][index];
    let v = &doc["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
    let offset = v["byteOffset"].as_u64().unwrap_or(0) + a["byteOffset"].as_u64().unwrap_or(0);
    let stride = v["byteStride"].as_u64().map_or(size, |s| s as usize);
    (
        offset as usize,
        a["count"].as_u64().unwrap() as usize,
        stride,
    )
}

/// The triangles of a primitive with its vertices clustered on a grid of `cell` metres: each
/// index replaced by the first vertex of its cell, the triangles that collapse and the ones
/// met twice left out. The vertices (positions, normals, joints, weights) are the original
/// ones: only the index list is new.
fn clustered(doc: &Value, bin: &[u8], primitive: &Value, cell: f32) -> Vec<u32> {
    let (at, count, stride) = view_of(
        doc,
        primitive["attributes"]["POSITION"].as_u64().unwrap() as usize,
        12,
    );
    let f = |o: usize| f32::from_le_bytes(bin[o..o + 4].try_into().unwrap());
    let mut first: BTreeMap<[i32; 3], u32> = BTreeMap::new();
    let mut to: Vec<u32> = Vec::with_capacity(count);
    for k in 0..count {
        let o = at + k * stride;
        let key = [0, 1, 2].map(|c| (f(o + 4 * c) / cell).floor() as i32);
        to.push(*first.entry(key).or_insert(k as u32));
    }
    let index = primitive["indices"].as_u64().unwrap() as usize;
    let wide = doc["accessors"][index]["componentType"] == 5125;
    let (at, count, stride) = view_of(doc, index, if wide { 4 } else { 2 });
    let read = |k: usize| -> u32 {
        let o = at + k * stride;
        if wide {
            u32::from_le_bytes(bin[o..o + 4].try_into().unwrap())
        } else {
            u32::from(u16::from_le_bytes(bin[o..o + 2].try_into().unwrap()))
        }
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for t in 0..count / 3 {
        let tri = [0, 1, 2].map(|c| to[read(3 * t + c) as usize]);
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
            continue;
        }
        let mut key = tri;
        key.sort_unstable();
        if seen.insert(key) {
            out.extend(tri);
        }
    }
    out
}

/// The mannequin with two levels: every node with a mesh (the body regions) renamed
/// `<name>_LOD0`, and a twin `<name>_LOD1` beside it in the scene with the same skin and a
/// mesh of the same vertices through clustered index lists.
fn two_levels(bytes: &[u8]) -> Vec<u8> {
    let (json, bin) = split_glb(bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(json).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let meshed: Vec<usize> = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, n)| n.get("mesh").is_some())
        .map(|(i, _)| i)
        .collect();
    for node in meshed {
        let name = doc["nodes"][node]["name"].as_str().unwrap().to_string();
        let mesh = doc["nodes"][node]["mesh"].as_u64().unwrap() as usize;
        let mut coarse = doc["meshes"][mesh].clone();
        for primitive in coarse["primitives"].as_array_mut().unwrap() {
            let indices = clustered(&doc, &bin, primitive, CLUSTER_M);
            while bin.len() % 4 != 0 {
                bin.push(0);
            }
            let views = doc["bufferViews"].as_array_mut().unwrap();
            views.push(json!({"buffer": 0, "byteOffset": bin.len(),
                              "byteLength": indices.len() * 4, "target": 34963}));
            let view = views.len() - 1;
            bin.extend(indices.iter().flat_map(|i| i.to_le_bytes()));
            let accessors = doc["accessors"].as_array_mut().unwrap();
            accessors.push(json!({"bufferView": view, "componentType": 5125,
                                  "count": indices.len(), "type": "SCALAR"}));
            primitive["indices"] = json!(accessors.len() - 1);
        }
        coarse["name"] = json!(format!("{name}_LOD1"));
        let meshes = doc["meshes"].as_array_mut().unwrap();
        meshes.push(coarse);
        let coarse_mesh = meshes.len() - 1;
        let mut twin = doc["nodes"][node].clone();
        twin["name"] = json!(format!("{name}_LOD1"));
        twin["mesh"] = json!(coarse_mesh);
        doc["nodes"][node]["name"] = json!(format!("{name}_LOD0"));
        let nodes = doc["nodes"].as_array_mut().unwrap();
        nodes.push(twin);
        let twin = nodes.len() - 1;
        doc["scenes"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!(twin));
    }
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

static SERIAL: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => {
            let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
            let bytes = body();
            r.provide_asset(BEFORE, bytes.clone());
            r.provide_asset(AFTER, two_levels(&bytes));
            Some((guard, r))
        }
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// Flat ground, overcast and still, and a squad of `n` characters wearing `asset` in rows of
/// ten, 1 m apart, the rows 1.5 m behind each other going away from the camera (+z), facing
/// it (-z). The front row's middle stands at the origin.
fn squad(asset: &str, n: usize) -> (World, gamecraft_world::HeightField, Vec<EntityId>) {
    let mut world = World::new("squad", 1);
    let terrain = gamecraft_world::Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 1.0;
    let row = n.min(10);
    let ids = (0..n)
        .map(|k| {
            let x = (k % 10) as f64 - (row as f64 - 1.0) / 2.0;
            let z = (k / 10) as f64 * 1.5;
            world
                .add_entity(EntityDraft {
                    name: format!("Soldier {k}"),
                    position: [x, 0.0, z],
                    components: vec![
                        Component::Model(Model {
                            asset: asset.into(),
                            scale: 1.0,
                            solid: false,
                            collider: ModelCollider::Box,
                            visible: true,
                            lod_distances_m: None,
                            draw_distance_m: None,
                            attachments: Vec::new(),
                            emissive: None,
                            wears: Vec::new(),
                        }),
                        Component::Character(Character::default()),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect();
    (world, hf, ids)
}

/// The camera in front of the squad's front row at eye height, looking at its middle, at `d`
/// metres of the detail rule's reference view (60 degrees). The far views look through a
/// narrower lens, so the squad is more than a few pixels; a view's field scales every distance
/// of detail as it magnifies (`decisions.md`, 2026-12-06), so the camera stands as much farther
/// back as the lens magnifies: tan 30 / tan 10 = 3.27 times `d`.
fn camera(d: f64) -> Camera {
    let (fov_y_deg, magnifies) = if d > 10.0 {
        (20.0, 30f64.to_radians().tan() / 10f64.to_radians().tan())
    } else {
        (60.0, 1.0)
    };
    Camera {
        position: [0.0, 1.7, -d * magnifies],
        target: [0.0, 0.9, 3.0],
        fov_y_deg,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: SIZE.0,
        height: SIZE.1,
        camera,
        time_s: 0.5,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// What a sync of the squad says: the mannequin's prone fallbacks and nothing else.
fn quiet(problems: &[String]) {
    assert!(
        problems.iter().all(|p| p.contains("prone")),
        "the squad is drawn without other problems: {problems:?}"
    );
}

/// One count: the triangles the view pass submitted for the bodies (the empty world's from
/// the same camera taken away), the draws of the picture, and how many bodies drew at each
/// level.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Count {
    triangles: u64,
    draws: u64,
    at: [usize; 2],
}

fn count(
    r: &mut WorldRenderer,
    asset: &str,
    n: usize,
    d: f64,
    empty: &BTreeMap<u64, Picture>,
) -> (Count, Picture) {
    let (world, hf, ids) = squad(asset, n);
    quiet(&r.sync(&world, Some(&hf)));
    let p = picture(r, camera(d));
    let mut at = [0; 2];
    for id in &ids {
        let level = r.skin_level(*id).expect("a skinned body has a level");
        at[level.min(1)] += 1;
    }
    let bare = &empty[&d.to_bits()];
    (
        Count {
            triangles: p.stats.forward_triangles - bare.stats.forward_triangles,
            draws: p.stats.draws,
            at,
        },
        p,
    )
}

fn save(name: &str, p: &Picture) {
    let dir = repo().join("out/m6b-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The second level is built as it should be: two levels named by the convention, the
/// coarser about a fifth of the finer's triangles, the same skin.
#[test]
fn the_fixture_has_two_levels() {
    let bytes = two_levels(&body());
    let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert_eq!(summary.lod.levels, 2, "{:?}", summary.lod);
    let (fine, coarse) = (summary.lod.triangles[0], summary.lod.triangles[1]);
    println!("mannequin levels: {fine} and {coarse} triangles");
    assert_eq!(fine, 10_088);
    assert!(
        coarse * 4 < fine && coarse * 10 > fine,
        "{coarse} of {fine}"
    );
    let report = gamecraft_project::model_check::check(&bytes, &|_: &str| None, None, AFTER);
    assert_eq!(report.verdict.name(), "ok", "{:?}", report.problems);
    assert_eq!(report.skins.len(), 1);
}

/// 1, 10 and 50 characters at near, mid and far distance, before and after: the numbers
/// printed as a table, and bounded. Up close the finest level draws exactly what the body
/// without levels draws; far away every body draws its coarse level, at most a third of
/// the triangles, with no more draws.
#[test]
fn a_squad_far_away_submits_a_share_of_its_triangles() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let mut empty = BTreeMap::new();
    let (world, hf, _) = squad(BEFORE, 0);
    quiet(&r.sync(&world, Some(&hf)));
    for (_, d) in DISTANCES {
        empty.insert(d.to_bits(), picture(&mut r, camera(d)));
    }
    let evidence = std::env::var("GAMECRAFT_EVIDENCE").as_deref() == Ok("1");
    println!(
        "| characters | distance | before: triangles, draws | after: triangles, draws | after: at LOD0 / LOD1 |"
    );
    println!("|---|---|---|---|---|");
    for n in SQUADS {
        for (name, d) in DISTANCES {
            let (before, _) = count(&mut r, BEFORE, n, d, &empty);
            let (after, p) = count(&mut r, AFTER, n, d, &empty);
            println!(
                "| {n} | {name} ({d} m) | {}, {} | {}, {} | {} / {} |",
                before.triangles,
                before.draws,
                after.triangles,
                after.draws,
                after.at[0],
                after.at[1]
            );
            assert_eq!(
                before.at,
                [n, 0],
                "without levels every body is at the finest"
            );
            assert!(before.triangles >= 10_088, "{n} at {name}: {before:?}");
            match name {
                "near" if n <= 10 => {
                    assert_eq!(after.at, [n, 0], "one row up close: all at the finest");
                    assert_eq!(
                        after.triangles, before.triangles,
                        "the finest level is the body"
                    );
                    assert_eq!(after.draws, before.draws, "one item per region drew");
                }
                "near" => {
                    assert!(
                        after.at[0] > 0 && after.at[1] > 0,
                        "the rows behind change level: {after:?}"
                    );
                    assert!(after.triangles < before.triangles);
                    assert!(
                        after.draws <= before.draws + 16,
                        "one more draw per region at most"
                    );
                }
                _ => {
                    assert_eq!(after.at, [0, n], "{name}: every body at the coarse level");
                    assert!(
                        after.triangles * 3 <= before.triangles,
                        "{n} at {name}: {} of {} triangles",
                        after.triangles,
                        before.triangles
                    );
                    assert!(after.draws <= before.draws, "{after:?} {before:?}");
                }
            }
            if evidence && n == 10 {
                let level = if after.at[1] == 0 {
                    "lod0"
                } else if after.at[0] == 0 {
                    "lod1"
                } else {
                    "lod0-lod1"
                };
                save(&format!("squad-{name}-{level}.png"), &p);
            }
        }
    }
}

/// A body changes level where a rigid model of its size would (the row's first end), with
/// the rigid models' hysteresis of 1 m either way, and a change of level is no rebuild of the
/// scene and no new item.
#[test]
fn a_body_changes_level_at_the_rigid_distance_with_hysteresis_and_no_rebuild() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let (world, hf, ids) = squad(AFTER, 1);
    quiet(&r.sync(&world, Some(&hf)));
    let id = ids[0];
    let bounds = gamecraft_project::inspect(&two_levels(&body()), &|_: &str| None)
        .unwrap()
        .bounds;
    let centre: Vec<f64> = (0..3)
        .map(|k| (bounds.min[k] + bounds.max[k]) / 2.0)
        .collect();
    let radius = (0..3)
        .map(|k| (bounds.max[k] - bounds.min[k]) / 2.0)
        .map(|h| h * h)
        .sum::<f64>()
        .sqrt();
    let looking = Camera {
        position: [0.0, 1.0, -5.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 60.0,
    };
    let row = r
        .count_models(&looking, 16.0 / 9.0)
        .into_iter()
        .find(|m| m.asset == AFTER)
        .unwrap();
    let switch = row.until_m[0];
    let size = gamecraft_project::lod::size_across(bounds.min, bounds.max);
    let rule = gamecraft_project::lod::rule(size, 2);
    assert!(
        (switch - rule.switch_m[0]).abs() < 1e-3,
        "the body's first end is the screen-size rule's: {switch} and {:?}",
        rule.switch_m
    );
    // The camera on the line through the sphere's centre: the distance to the sphere is the
    // distance to the centre less its radius.
    let at = |gap: f64| Camera {
        position: [centre[0], centre[1], centre[2] - radius - gap],
        target: [centre[0], centre[1], centre[2]],
        fov_y_deg: 60.0,
    };
    let rebuilds = r.rebuild_count();
    let items = r.item_count();
    let mut levels = Vec::new();
    for gap in [2.0, switch + 0.5, switch + 1.5, switch - 0.5, switch - 1.5] {
        picture(&mut r, at(gap));
        levels.push((gap, r.skin_level(id).unwrap()));
    }
    println!("switch {switch:.3} m: {levels:?}");
    let only: Vec<usize> = levels.iter().map(|l| l.1).collect();
    assert_eq!(
        only,
        [0, 0, 1, 1, 0],
        "finest up close, held half a metre past the end, coarse past the hysteresis, held \
         half a metre inside, finest again"
    );
    assert_eq!(
        r.rebuild_count(),
        rebuilds,
        "a change of level is no rebuild"
    );
    assert_eq!(r.item_count(), items, "and no new item");
}

/// The body without levels draws at its one level at every distance.
#[test]
fn the_before_body_has_one_level_everywhere() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let (world, hf, ids) = squad(BEFORE, 1);
    quiet(&r.sync(&world, Some(&hf)));
    for d in [2.0, 30.0, 300.0] {
        picture(&mut r, camera(d));
        assert_eq!(r.skin_level(ids[0]), Some(0), "one level at {d} m");
    }
}

/// Bodies at two levels that move within their ground cells are written in place in the item
/// of their level (`tests/char_move.rs` for one level, gear and weapons): no list is given,
/// and the picture is the one of a whole build where they stand.
#[test]
fn bodies_at_two_levels_moved_in_place_draw_as_a_whole_build() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let (mut world, hf, ids) = squad(AFTER, 50);
    quiet(&r.sync(&world, Some(&hf)));
    let looking = Camera {
        position: [0.0, 1.0, -5.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 60.0,
    };
    let switch = r
        .count_models(&looking, 16.0 / 9.0)
        .into_iter()
        .find(|m| m.asset == AFTER)
        .unwrap()
        .until_m[0];
    // The squad's rows stand from z = 0 to 6: the level changes about its middle row.
    let view = Camera {
        position: [0.0, 1.7, 3.0 - switch],
        target: [0.0, 0.9, 3.0],
        fov_y_deg: 60.0,
    };
    let levels = |r: &WorldRenderer| -> Vec<usize> {
        ids.iter().map(|id| r.skin_level(*id).unwrap()).collect()
    };
    picture(&mut r, view);
    let at_start = levels(&r);
    let coarse = at_start.iter().filter(|&&l| l > 0).count();
    println!("switch {switch:.3} m: {coarse} of 50 bodies at the coarse level");
    assert!(
        coarse > 0 && coarse < 50,
        "the squad draws at two levels: {at_start:?}"
    );

    // Each 10 cm to its left, and the camera with them: none leaves its ground cell, and
    // each is as far from the camera as before, so that its level is the one a whole build
    // chooses (a level is held half a metre past its end: a body that crossed an end by
    // moving would keep its level here and not there).
    for (k, id) in ids.iter().enumerate() {
        let x = (k % 10) as f64 - 4.5;
        let z = (k / 10) as f64 * 1.5;
        world.place_entity(*id, [x + 0.1, 0.0, z], 0.0).unwrap();
    }
    let (builds, lists, writes) = (r.rebuild_count(), r.instance_lists(), r.instance_writes());
    quiet(&r.sync(&world, Some(&hf)));
    let view = Camera {
        position: [view.position[0] + 0.1, view.position[1], view.position[2]],
        target: [view.target[0] + 0.1, view.target[1], view.target[2]],
        ..view
    };
    let moved = picture(&mut r, view);
    assert_eq!(r.rebuild_count(), builds, "nothing is built");
    assert_eq!(r.instance_lists(), lists, "no list is given whole");
    assert!(
        r.instance_writes() >= writes + 50,
        "each body is written in place: {}",
        r.instance_writes() - writes
    );
    let followed = levels(&r);
    let differing = |a: &Picture, b: &Picture| {
        a.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.rgba.as_chunks::<4>().0)
            .filter(|(a, b)| a[..3] != b[..3])
            .count()
    };
    assert_eq!(followed, at_start, "each body keeps its level");

    r.release_world();
    quiet(&r.sync(&world, Some(&hf)));
    assert_eq!(
        r.rebuild_count(),
        builds + 1,
        "the other picture is a whole build's"
    );
    let whole = picture(&mut r, view);
    assert_eq!(levels(&r), followed, "the levels are the same either way");
    save("skinned-lod-moved-in-place.png", &moved);
    if differing(&moved, &whole) != 0 {
        save("skinned-lod-moved-whole.png", &whole);
    }
    assert_eq!(
        differing(&moved, &whole),
        0,
        "the bodies written in place draw as the whole build draws"
    );
}
