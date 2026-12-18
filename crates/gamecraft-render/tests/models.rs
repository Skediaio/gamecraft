//! Models: the generated demo models read on the CPU (no GPU needed), and on a real GPU one
//! upload per asset with an instance per entity, a crate drawn in its texture's colours, and a
//! missing or broken model drawn as a magenta box with a problem line. The GPU tests skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`); `models_in_a_yard` writes
//! `out/render-models.png`. A character with a model is drawn as that model, which follows it
//! without a rebuild.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::model::{self, Alpha};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Character, Component, EntityDraft, HeightField, Model, ModelCollider, Terrain, TerrainSource,
    World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
const FENCE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/fence.glb");

#[test]
fn the_crate_reads_with_its_material_and_texture() {
    let m = model::parse(CRATE, &|_: &str| None).unwrap();
    assert_eq!(m.triangles(), 12);
    assert_eq!(m.prims.len(), 1);
    let mat = &m.materials[m.prims[0].material];
    assert_eq!(mat.alpha, Alpha::Opaque);
    assert!((mat.roughness - 0.8).abs() < 1e-6 && mat.metallic == 0.0);
    let base = mat.base_image.unwrap();
    assert!(!base.repeat, "the crate's sampler clamps");
    let img = model::decode_image(&m.images[base.image]).unwrap();
    assert_eq!((img.width, img.height), (64, 64));
    // Wood: more red than blue.
    let (mut r, mut b) = (0u64, 0u64);
    for px in img.pixels.as_chunks::<4>().0 {
        r += u64::from(px[0]);
        b += u64::from(px[2]);
    }
    assert!(r > 2 * b, "{r} {b}");
    let f = model::parse(FENCE, &|_: &str| None).unwrap();
    assert_eq!(f.triangles(), 48);
    assert!(f.materials[f.prims[0].material].base_image.unwrap().repeat);
}

#[test]
fn a_broken_model_or_image_is_an_error_never_a_panic() {
    for bytes in [CRATE, FENCE] {
        for cut in 0..bytes.len() {
            let _ = model::parse(&bytes[..cut], &|_: &str| None);
        }
        for at in (0..bytes.len()).step_by(3) {
            let mut bad = bytes.to_vec();
            bad[at] ^= 0xA5;
            if let Ok(m) = model::parse(&bad, &|_: &str| None) {
                for img in &m.images {
                    let _ = model::decode_image(img);
                }
            }
        }
    }
    let m = model::parse(CRATE, &|_: &str| None).unwrap();
    let png = &m.images[0];
    for cut in 0..png.len() {
        let _ = model::decode_image(&png[..cut]);
    }
    assert!(model::decode_image(&png[..png.len() / 2]).is_err());
}

#[test]
fn a_metal_rough_image_becomes_an_orm_image() {
    let img = model::Rgba {
        width: 1,
        height: 1,
        pixels: vec![0, 128, 255, 255],
    };
    assert_eq!(
        model::orm_from_metal_rough(img.clone(), false).pixels,
        [255, 128, 255, 255]
    );
    assert_eq!(
        model::orm_from_metal_rough(img, true).pixels,
        [0, 128, 255, 255]
    );
}

// ---------------------------------------------------------------------------- on a GPU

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

fn flat() -> (World, HeightField) {
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    (world, hf)
}

fn add_model(world: &mut World, name: &str, asset: &str, at: [f64; 3], yaw: f64, scale: f64) {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            rotation_y_deg: yaw,
            components: vec![Component::Model(Model {
                asset: asset.into(),
                scale,
                solid: true,
                collider: ModelCollider::Box,
                visible: true,
                lod_distances_m: None,
                draw_distance_m: None,
                attachments: Vec::new(),
                wears: Vec::new(),
                emissive: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// Mean (r, g, b) of a square of `half` pixels around the picture's centre.
fn centre(p: &Picture, half: usize) -> [f64; 3] {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in h / 2 - half..h / 2 + half {
        for x in w / 2 - half..w / 2 + half {
            let i = (y * w + x) * 4;
            for k in 0..3 {
                sum[k] += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

#[test]
fn a_hundred_crates_are_one_upload_and_a_hundred_instances() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    for i in 0..100 {
        let (x, z) = (f64::from(i % 10) * 2.0 - 9.0, f64::from(i / 10) * 2.0 - 9.0);
        add_model(
            &mut world,
            &format!("Crate {i}"),
            "models/crate.glb",
            [x, 0.0, z],
            0.0,
            1.0,
        );
    }
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.model_uploads(), 1);
    let base = picture(
        &mut r,
        Camera {
            position: [0.0, 25.0, 25.0],
            target: [0.0, 0.0, 0.0],
            fov_y_deg: 60.0,
        },
    );
    // A rebuild (a crate moved) reuses the upload.
    let id = world.entities().next().unwrap().id;
    world.entity_mut(id).unwrap().position[0] += 0.5;
    r.sync(&world, Some(&hf));
    assert_eq!(r.model_uploads(), 1);
    // The same bytes again change nothing; new bytes upload once more.
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    r.sync(&world, Some(&hf));
    assert_eq!(r.model_uploads(), 1);
    r.provide_asset("models/crate.glb", FENCE.to_vec());
    r.sync(&world, Some(&hf));
    assert_eq!(r.model_uploads(), 2);
    // The crates' instances: at least 100 drawn in the forward pass (shadows draw more).
    assert!(base.stats.instances >= 100, "{:?}", base.stats);
}

/// The vertices and indices of the prims of `data` with a material, as the renderer uploads
/// them: the room a model takes.
fn room(data: &model::ModelData) -> (u64, u64) {
    data.prims
        .iter()
        .filter(|p| data.materials.get(p.material).is_some())
        .fold((0, 0), |(v, i), p| {
            (v + p.positions.len() as u64, i + p.indices.len() as u64)
        })
}

#[test]
fn opening_a_world_reserves_the_room_of_its_models_before_they_are_uploaded() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    // A world without models asks for no room.
    r.sync(&world, Some(&hf));
    assert_eq!(r.reserved_meshes(), None);
    add_model(
        &mut world,
        "Crate",
        "models/crate.glb",
        [0.0, 0.0, 0.0],
        25.0,
        3.0,
    );
    add_model(
        &mut world,
        "Fence 1",
        "models/fence.glb",
        [-3.0, 0.0, -2.5],
        0.0,
        1.0,
    );
    add_model(
        &mut world,
        "Fence 2",
        "models/fence.glb",
        [3.0, 0.0, -2.5],
        0.0,
        1.0,
    );
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    r.provide_asset("models/fence.glb", FENCE.to_vec());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    // Asked for once, before the uploads: both assets' room, however many entities show them
    // (a cube's 24 vertices and 36 indices, a fence's 96 and 144), and both were uploaded.
    assert_eq!(r.reserved_meshes(), Some((120, 180)));
    let (crate_v, crate_i) = room(&model::parse(CRATE, &|_: &str| None).unwrap());
    let (fence_v, fence_i) = room(&model::parse(FENCE, &|_: &str| None).unwrap());
    assert_eq!(
        r.reserved_meshes(),
        Some((crate_v + fence_v, crate_i + fence_i))
    );
    assert_eq!(r.model_uploads(), 2);
    // The crate is drawn in its wood, as without the reservation.
    let [red, green, blue] = centre(&picture(&mut r, looking_at(0.0)), 6);
    assert!(
        red > 1.3 * blue && green > 0.6 * blue,
        "wood: {red} {green} {blue}"
    );
    // A rebuild that uploads nothing asks for nothing.
    let id = world.entities().next().unwrap().id;
    world.entity_mut(id).unwrap().position[0] += 0.5;
    r.sync(&world, Some(&hf));
    assert_eq!(r.model_uploads(), 2);
    assert_eq!(r.reserved_meshes(), None);
    // New bytes of the crate: room for it alone; the fence stays as it is.
    r.provide_asset("models/crate.glb", FENCE.to_vec());
    r.sync(&world, Some(&hf));
    assert_eq!(r.model_uploads(), 3);
    assert_eq!(r.reserved_meshes(), Some((96, 144)));
}

#[test]
fn models_in_a_yard() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    add_model(
        &mut world,
        "Crate",
        "models/crate.glb",
        [0.0, 0.0, 0.0],
        25.0,
        3.0,
    );
    add_model(
        &mut world,
        "Fence 1",
        "models/fence.glb",
        [-3.0, 0.0, -2.5],
        0.0,
        1.0,
    );
    add_model(
        &mut world,
        "Fence 2",
        "models/fence.glb",
        [3.0, 0.0, -2.5],
        0.0,
        1.0,
    );
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    r.provide_asset("models/fence.glb", FENCE.to_vec());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let p = picture(
        &mut r,
        Camera {
            position: [0.0, 2.2, 6.0],
            target: [0.0, 1.2, 0.0],
            fov_y_deg: 50.0,
        },
    );
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("render-models.png"),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
    // The crate fills the centre in its wood: red over blue, not magenta (green low too).
    let [red, green, blue] = centre(&p, 6);
    println!("centre {red} {green} {blue}");
    assert!(
        red > 1.3 * blue && green > 0.6 * blue,
        "wood, not magenta: {red} {green} {blue}"
    );
}

#[test]
fn a_missing_or_broken_model_is_a_magenta_box_and_a_problem_line() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    add_model(
        &mut world,
        "Ghost",
        "models/ghost.glb",
        [0.0, 0.0, 0.0],
        0.0,
        6.0,
    );
    let problems = r.sync(&world, Some(&hf));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("models/ghost.glb")
            && problems[0].contains("\"Ghost\"")
            && problems[0].contains("magenta"),
        "{problems:?}"
    );
    let camera = Camera {
        position: [0.0, 2.0, 8.0],
        target: [0.0, 1.5, 0.0],
        fov_y_deg: 40.0,
    };
    let [red, green, blue] = centre(&picture(&mut r, camera), 5);
    assert!(
        red > 1.5 * green && blue > 1.5 * green,
        "magenta: {red} {green} {blue}"
    );
    // A broken file: the same, with why.
    r.provide_asset("models/ghost.glb", CRATE[..CRATE.len() / 2].to_vec());
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems
            .iter()
            .any(|p| p.contains("models/ghost.glb") && p.contains("cut short")),
        "{problems:?}"
    );
    // Once the file is whole, it is drawn and the problem is gone.
    r.provide_asset("models/ghost.glb", CRATE.to_vec());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.model_uploads(), 1);
}

/// A character entity wearing `asset` at `scale`, at the origin facing north.
fn add_walker(world: &mut World, asset: &str, scale: f64) -> gamecraft_world::EntityId {
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model {
                    asset: asset.into(),
                    scale,
                    solid: false,
                    collider: ModelCollider::Box,
                    visible: true,
                    lod_distances_m: None,
                    draw_distance_m: None,
                    attachments: Vec::new(),
                    wears: Vec::new(),
                    emissive: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A view of the model at `x` on the ground, from the south.
fn looking_at(x: f64) -> Camera {
    Camera {
        position: [x, 2.2, 6.0],
        target: [x, 1.2, 0.0],
        fov_y_deg: 50.0,
    }
}

#[test]
fn a_character_with_a_model_is_drawn_as_the_model_and_walks_without_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    r.sync(&world, Some(&hf));
    let ground_items = r.item_count();
    let walker = add_walker(&mut world, "models/crate.glb", 3.0);
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    // One item, the model's: no capsule beside it.
    assert_eq!(r.item_count(), ground_items + 1, "the model alone");
    assert_eq!(r.model_uploads(), 1);
    let [red, green, blue] = centre(&picture(&mut r, looking_at(0.0)), 6);
    assert!(
        red > 1.3 * blue && green > 0.6 * blue,
        "wood at the start: {red} {green} {blue}"
    );
    let rebuilds = r.rebuild_count();
    for step in 1..=10 {
        let e = world.entity_mut(walker).unwrap();
        e.position = [f64::from(step), 0.0, 0.0];
        e.rotation_y_deg = 25.0;
        r.sync(&world, Some(&hf));
    }
    assert_eq!(r.rebuild_count(), rebuilds, "walking is no rebuild");
    assert_eq!(r.item_count(), ground_items + 1);
    let [red, green, blue] = centre(&picture(&mut r, looking_at(10.0)), 6);
    assert!(
        red > 1.3 * blue && green > 0.6 * blue,
        "the model followed: {red} {green} {blue}"
    );
}

#[test]
fn a_character_with_a_missing_model_is_a_magenta_box_that_follows_it() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    let walker = add_walker(&mut world, "models/ghost.glb", 6.0);
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems.len() == 1
            && problems[0].contains("models/ghost.glb")
            && problems[0].contains("\"Walker\"")
            && problems[0].contains("magenta"),
        "{problems:?}"
    );
    let rebuilds = r.rebuild_count();
    world.entity_mut(walker).unwrap().position = [10.0, 0.0, 0.0];
    r.sync(&world, Some(&hf));
    assert_eq!(r.rebuild_count(), rebuilds, "walking is no rebuild");
    let camera = Camera {
        position: [10.0, 2.0, 8.0],
        target: [10.0, 1.5, 0.0],
        fov_y_deg: 40.0,
    };
    let [red, green, blue] = centre(&picture(&mut r, camera), 5);
    assert!(
        red > 1.5 * green && blue > 1.5 * green,
        "magenta where the character went: {red} {green} {blue}"
    );
}

// ------------------------------------------------------------------------ the texture store

/// The bytes of the first image embedded in the demo GLB `glb`.
fn embedded_image(glb: &[u8]) -> Vec<u8> {
    let word = |at: usize| -> usize {
        u32::from_le_bytes([glb[at], glb[at + 1], glb[at + 2], glb[at + 3]]) as usize
    };
    let json_len = word(12);
    let doc: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let view = &doc["bufferViews"][doc["images"][0]["bufferView"].as_u64().unwrap() as usize];
    let at = view["byteOffset"].as_u64().unwrap() as usize;
    let len = view["byteLength"].as_u64().unwrap() as usize;
    let bin = 20 + json_len + 8;
    glb[bin + at..bin + at + len].to_vec()
}

/// The crate made ready for the texture store as the model `path` of a pack: its file and its
/// texture, as a host hands them to the renderer (paths inside `assets/`).
fn stored_as(path: &str) -> (Vec<u8>, (String, Vec<u8>)) {
    let imported = gamecraft_project::textures::import(CRATE, &|_: &str| None, path).unwrap();
    assert_eq!(imported.textures.len(), 1);
    let texture = imported.textures[0].clone();
    (imported.model, (texture.path, texture.bytes))
}

/// The crate read by the renderer's rule: a URI against the model's folder, then a lookup
/// among the handed files.
fn read(
    path: &str,
    files: &std::collections::BTreeMap<String, Vec<u8>>,
) -> Result<model::ModelData, String> {
    let folder = gamecraft_project::model::folder_of(path);
    let bytes = files.get(path).cloned().ok_or("the model was not handed")?;
    model::parse(&bytes, &|f: &str| {
        gamecraft_project::model::resolve_uri(folder, f)
            .ok()
            .and_then(|inside| files.get(&inside).cloned())
    })
}

#[test]
fn a_model_that_refers_to_a_texture_of_the_store_reads_exactly_as_before() {
    let (model, (texture_path, texture_bytes)) = stored_as("models/crate.glb");
    assert!(texture_path.starts_with("textures/") && texture_path.ends_with(".png"));
    // The stored model refers to the texture by a relative URI, and its binary chunk has no image.
    let image = embedded_image(CRATE);
    let (json, bin) = gamecraft_project::model::split_glb(&model).unwrap();
    let doc: serde_json::Value = serde_json::from_slice(json).unwrap();
    assert_eq!(
        doc["images"],
        serde_json::json!([{"uri": format!("../{texture_path}")}])
    );
    assert!(!bin.unwrap().windows(8).any(|w| w == &image[..8]));
    // With the texture handed over, the model is the one it was.
    let files: std::collections::BTreeMap<String, Vec<u8>> = [
        ("models/crate.glb".to_string(), model.clone()),
        (texture_path.clone(), texture_bytes.clone()),
    ]
    .into_iter()
    .collect();
    let m = read("models/crate.glb", &files).unwrap();
    assert_eq!(m, model::parse(CRATE, &|_: &str| None).unwrap());
    // A model deeper in the pack refers to it by a longer path; a host that hands the path
    // as written (`models/../textures/...`) is understood too.
    let (deep, _) = stored_as("models/houses/deep.glb");
    let files: std::collections::BTreeMap<String, Vec<u8>> = [
        ("models/houses/deep.glb".to_string(), deep),
        (texture_path.clone(), texture_bytes.clone()),
    ]
    .into_iter()
    .collect();
    assert_eq!(
        read("models/houses/deep.glb", &files).unwrap().triangles(),
        12
    );
    // Without the texture: an error that names it.
    let files: std::collections::BTreeMap<String, Vec<u8>> =
        [("models/crate.glb".to_string(), model)]
            .into_iter()
            .collect();
    let e = read("models/crate.glb", &files).unwrap_err();
    assert!(e.contains("../textures/") && e.contains("missing"), "{e}");
    // A reference that climbs out of assets/ is refused, never followed.
    let bad = {
        let (json, _) = gamecraft_project::model::split_glb(CRATE).unwrap();
        let mut doc: serde_json::Value = serde_json::from_slice(json).unwrap();
        doc["images"] = serde_json::json!([{"uri": "../../outside.png"}]);
        gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), None).unwrap()
    };
    let files: std::collections::BTreeMap<String, Vec<u8>> =
        [("models/crate.glb".to_string(), bad)]
            .into_iter()
            .collect();
    let e = read("models/crate.glb", &files).unwrap_err();
    assert!(e.contains("../../outside.png"), "{e}");
}

#[test]
fn models_that_share_a_texture_draw_with_it_uploaded_once() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    add_model(&mut world, "A", "models/a.glb", [-3.0, 0.0, 0.0], 20.0, 2.0);
    add_model(
        &mut world,
        "B",
        "models/houses/b.glb",
        [3.0, 0.0, 0.0],
        -20.0,
        2.0,
    );
    let (a, (texture_path, texture_bytes)) = stored_as("models/a.glb");
    let (b, (again, _)) = stored_as("models/houses/b.glb");
    assert_eq!(again, texture_path);
    r.provide_asset("models/a.glb", a);
    r.provide_asset("models/houses/b.glb", b);
    // The texture is missing: both are magenta boxes, and the problem names the texture.
    let problems = r.sync(&world, Some(&hf));
    assert_eq!(problems.len(), 2, "{problems:?}");
    for p in &problems {
        assert!(p.contains(&texture_path) && p.contains("not handed"), "{p}");
    }
    // Handed once (by its path, as a host that writes `..` would too): drawn in wood.
    r.provide_asset(
        &format!("models/houses/../../{texture_path}"),
        texture_bytes.clone(),
    );
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.model_uploads(), 2);
    for x in [-3.0, 3.0] {
        let [red, green, blue] = centre(&picture(&mut r, looking_at(x)), 6);
        assert!(
            red > 1.3 * blue && green > 0.6 * blue,
            "wood at {x}: {red} {green} {blue}"
        );
    }
    // The same bytes again change nothing.
    r.provide_asset(&texture_path, texture_bytes.clone());
    r.sync(&world, Some(&hf));
    assert_eq!(r.model_uploads(), 2);
    // Another texture: both models are read and uploaded again.
    r.provide_asset(&texture_path, embedded_image(FENCE));
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.model_uploads(), 4);
}

/// The first byte where two pictures differ, with its value in each.
fn first_difference(a: &Picture, b: &Picture) -> Option<(usize, u8, u8)> {
    if (a.width, a.height) != (b.width, b.height) {
        return Some((usize::MAX, 0, 0));
    }
    a.rgba
        .iter()
        .zip(&b.rgba)
        .position(|(x, y)| x != y)
        .map(|at| (at, a.rgba[at], b.rgba[at]))
}

/// Panics when two pictures are not the same, pixel for pixel.
fn same_picture(what: &str, a: &Picture, b: &Picture) {
    if let Some((at, x, y)) = first_difference(a, b) {
        let differing = a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x != y).count();
        panic!(
            "{what}: the pictures differ from byte {at} ({x} against {y}); {differing} of {} \
             bytes differ",
            a.rgba.len()
        );
    }
}

/// The crate at the origin, shown by `asset`, as a picture from the south: a fresh world each
/// time, so nothing else is in it.
fn crate_shot(r: &mut WorldRenderer, asset: &str) -> Picture {
    let (mut world, hf) = flat();
    add_model(&mut world, "Crate", asset, [0.0, 0.0, 0.0], 25.0, 3.0);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new(), "{asset}");
    picture(r, looking_at(0.0))
}

#[test]
fn models_that_share_an_image_use_one_gpu_texture_and_draw_as_before() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // The same crate three ways, as a pack has it after some imports and some not: with its
    // image embedded (imported before the store), and twice as the store keeps it (its image
    // a file of textures/), under two folders.
    let (stored, (texture_path, texture_bytes)) = stored_as("models/b.glb");
    let (deep, (again, _)) = stored_as("models/houses/c.glb");
    assert_eq!(again, texture_path);
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    r.provide_asset("models/b.glb", stored);
    r.provide_asset(&texture_path, texture_bytes.clone());
    r.provide_asset("models/houses/c.glb", deep);
    // The first picture of a renderer differs from every later one by one step of 8-bit colour
    // in a few percent of its bytes (11795 of 307200 on llvmpipe, measured 2026-11-27); from
    // the second on they are the same, pixel for pixel, across syncs, rebuilds and changed
    // models. So the comparison starts after one.
    drop(crate_shot(&mut r, "models/crate.glb"));
    let embedded = crate_shot(&mut r, "models/crate.glb");
    let stored_shot = crate_shot(&mut r, "models/b.glb");
    let deep_shot = crate_shot(&mut r, "models/houses/c.glb");
    // One upload per model, and one texture for the one image they share.
    assert_eq!(r.model_uploads(), 3);
    assert_eq!(r.texture_uploads(), 1, "one image, one texture on the GPU");
    let one = r.texture_bytes();
    assert!(one > 0, "a texture is on the GPU");
    // Each draws as the embedded one did, pixel for pixel.
    let [red, green, blue] = centre(&embedded, 6);
    assert!(
        red > 1.3 * blue && green > 0.6 * blue,
        "wood, not magenta: {red} {green} {blue}"
    );
    same_picture("the stored crate", &stored_shot, &embedded);
    same_picture("the crate deeper in the pack", &deep_shot, &embedded);
    // The texture's file changes to another image: the two models that refer to it are read
    // and uploaded again, and both use the new image, uploaded once; the embedded crate keeps
    // the old one.
    r.provide_asset(&texture_path, embedded_image(FENCE));
    let a = crate_shot(&mut r, "models/b.glb");
    let c = crate_shot(&mut r, "models/houses/c.glb");
    assert_eq!(r.model_uploads(), 5);
    assert_eq!(r.texture_uploads(), 2, "another image, another texture");
    same_picture("both read the new image", &a, &c);
    assert!(
        first_difference(&a, &embedded).is_some(),
        "the fence's image is not the crate's"
    );
    same_picture(
        "the embedded crate keeps its image",
        &embedded,
        &crate_shot(&mut r, "models/crate.glb"),
    );
    let two = r.texture_bytes();
    // The embedded crate is replaced by its stored form: nobody uses the old image any more,
    // so it is freed, and the three models share the new one.
    let (stored_crate, _) = stored_as("models/crate.glb");
    r.provide_asset("models/crate.glb", stored_crate);
    let last = [
        crate_shot(&mut r, "models/crate.glb"),
        crate_shot(&mut r, "models/b.glb"),
        crate_shot(&mut r, "models/houses/c.glb"),
    ];
    assert_eq!(r.model_uploads(), 6);
    assert_eq!(
        r.texture_uploads(),
        2,
        "the new image was shared, not uploaded again"
    );
    same_picture("the crate, stored", &last[0], &a);
    same_picture("b, still", &last[1], &a);
    same_picture("c, still", &last[2], &a);
    let three = r.texture_bytes();
    assert!(
        three > 0 && three < two,
        "one texture left: {three} of {two}"
    );
    assert_eq!(two, one + three, "the old image's texture was freed");
}

/// Reading off the frame (`docs/design/streaming.md`): a model read ahead of the build is
/// drawn as the model the build reads itself, pixel for pixel, and the build then reads
/// nothing; a read made from other bytes than the renderer holds, or before the file was
/// there, is not used.
#[test]
fn a_model_read_ahead_draws_as_one_the_build_reads_and_a_stale_read_is_not_used() {
    use gamecraft_render::read_model_ahead;
    use std::collections::BTreeMap;
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let files = |path: &str, bytes: &[u8]| -> BTreeMap<String, Vec<u8>> {
        [(path.to_string(), bytes.to_vec())].into_iter().collect()
    };
    // Read by the build: once for the room it takes, once for its upload.
    r.provide_asset("models/plain.glb", CRATE.to_vec());
    let plain = crate_shot(&mut r, "models/plain.glb");
    assert_eq!(r.model_reads(), (0, 2));
    // Read ahead, from the bytes the renderer holds: the build reads nothing.
    r.provide_model_ahead(read_model_ahead(
        "models/ahead.glb",
        &files("models/ahead.glb", CRATE),
    ));
    r.provide_asset("models/ahead.glb", CRATE.to_vec());
    let ahead = crate_shot(&mut r, "models/ahead.glb");
    assert_eq!(
        r.model_reads(),
        (2, 2),
        "both reads taken from the read ahead"
    );
    same_picture("read ahead and read by the build", &plain, &ahead);
    // Read ahead from other bytes (an older version of the file): not used.
    r.provide_asset("models/stale.glb", CRATE.to_vec());
    r.provide_model_ahead(read_model_ahead(
        "models/stale.glb",
        &files("models/stale.glb", FENCE),
    ));
    let stale = crate_shot(&mut r, "models/stale.glb");
    assert_eq!(r.model_reads(), (2, 4), "the build read it itself");
    same_picture("a stale read ahead", &plain, &stale);
    // Read ahead before its file was there (the read failed): not used once the file is.
    r.provide_model_ahead(read_model_ahead("models/late.glb", &BTreeMap::new()));
    r.provide_asset("models/late.glb", CRATE.to_vec());
    let late = crate_shot(&mut r, "models/late.glb");
    assert_eq!(r.model_reads(), (2, 6));
    same_picture("a read ahead of a file that came later", &plain, &late);
}
