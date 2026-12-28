//! Decoding off the frame (`docs/design/streaming.md`, *Reading off the frame*), on a real
//! GPU: a world that names every kind of image a frame decoded before (a worn road's two
//! images, a terrain layer's two, a decal, a sheet a sprite shows, and a model's own texture)
//! is built with every image decoded, the surface baked and the layer read on a frame when
//! nothing was made ahead; with the results a host's threads made ahead it decodes, bakes and
//! reads nothing on the frame, and draws the same picture to the pixel; a result made from
//! other bytes than the renderer holds is not used. The tests skip without an adapter (and
//! fail with `GAMECRAFT_REQUIRE_GPU=1`). The first writes `out/render-decode-ahead.png`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, DecodedAhead, Make, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
    makes_of, read_model_ahead, read_model_ahead_with_parts,
};
use gamecraft_world::named::Looks;
use gamecraft_world::{
    Component, Decal, EntityDraft, HeightField, HeldView, Model, Road, RoadMaterial, RoadWear,
    Sheet, Sprite, Terrain, TerrainLayer, TerrainLayerMaterial, TerrainSource, Vehicle, Wheel,
    World,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");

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

/// A PNG of `width` by `height` pixels: a gradient with `shade` in its red, so that two
/// images of one size differ.
fn png(width: u32, height: u32, shade: u8) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend([
                shade.wrapping_add((x % 32) as u8),
                (y % 32) as u8,
                shade / 3,
                255,
            ]);
        }
    }
    encode_png(&pixels, width, height).unwrap()
}

const FILES: [(&str, u32, u32, u8); 6] = [
    ("roads/a.png", 64, 64, 200),
    ("roads/a_n.png", 32, 32, 90),
    ("ground/g.png", 100, 100, 120),
    ("ground/g_n.png", 16, 16, 60),
    ("decals/d.png", 8, 8, 230),
    ("sprites/s.png", 4, 4, 250),
];

fn files() -> BTreeMap<String, Vec<u8>> {
    FILES
        .iter()
        .map(|(path, w, h, shade)| ((*path).to_string(), png(*w, *h, *shade)))
        .chain([("models/crate.glb".to_string(), CRATE.to_vec())])
        .collect()
}

/// The world: a worn road along x, a painted terrain layer under it, a decal, a sprite on a
/// sheet, and the crate; at noon.
fn world() -> (World, HeightField) {
    world_with_vehicle(false)
}

/// [`world`], the crate a vehicle of four wheels when `vehicle` (its model then has parts of
/// its own: the wheels' and hubs' nodes, which a build reads it with).
fn world_with_vehicle(vehicle: bool) -> (World, HeightField) {
    let mut world = World::new("every image", 1);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            made_of: None,
            name: "grass".into(),
            color: [0.2, 0.4, 0.1],
            roughness: 0.9,
            material: Some(TerrainLayerMaterial {
                base: Some("ground/g.png".into()),
                normal: Some("ground/g_n.png".into()),
                ..Default::default()
            }),
        }]
        .into(),
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world
        .sheets
        .insert("s".into(), Sheet::new("sprites/s.png", [1, 1]));
    for (name, at, component) in [
        (
            "Lane",
            [0.0, 0.0, 0.0],
            Component::Road(Road {
                material: Some(RoadMaterial {
                    base: Some("roads/a.png".into()),
                    normal: Some("roads/a_n.png".into()),
                    ..Default::default()
                }),
                wear: Some(RoadWear {
                    strength: 0.5,
                    scale_m: 1.0,
                }),
                ..Road::new(vec![[-20.0, 0.0], [20.0, 0.0]])
            }),
        ),
        (
            "Sign",
            [4.0, 0.0, 4.0],
            Component::Decal(Decal::new("decals/d.png", [2.0, 2.0])),
        ),
        (
            "Lamp",
            [-5.0, 1.0, 3.0],
            Component::Sprite(Sprite::new("s", 0, [1.0, 1.0])),
        ),
        (
            "Crate",
            [8.0, 0.0, -3.0],
            Component::Model(Model {
                scale: 1.5,
                solid: true,
                ..Model::of("models/crate.glb")
            }),
        ),
    ] {
        let mut components = vec![component];
        if vehicle && name == "Crate" {
            components.push(Component::Body(Default::default()));
            components.push(Component::Vehicle(Vehicle::on(vec![
                Wheel::at([-0.8, 0.3, 0.9]),
                Wheel::at([-0.8, 0.3, -0.9]),
                Wheel::at([0.8, 0.3, 0.9]),
                Wheel::at([0.8, 0.3, -0.9]),
            ])));
        }
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components,
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    (world, hf)
}

fn request() -> PictureRequest {
    PictureRequest {
        width: 480,
        height: 320,
        camera: Camera {
            position: [2.0, 9.0, 16.0],
            target: [2.0, 0.0, 0.0],
            fov_y_deg: 55.0,
        },
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    }
}

/// Two pictures of the world: the first of a renderer differs from every later one by a step
/// of 8-bit colour in a few of its bytes, so the second is the one compared.
fn shots(r: &mut WorldRenderer) -> Picture {
    let (world, hf) = world();
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "nothing is missing"
    );
    let first = r.render(&request()).unwrap();
    let second = r.render(&request()).unwrap();
    let third = r.render(&request()).unwrap();
    assert_eq!(first.rgba.len(), second.rgba.len());
    assert_eq!(
        second.rgba, third.rgba,
        "the pictures after the first are the same"
    );
    second
}

/// What a host's threads make of the world's files, as the window's reader does
/// (`apps/gamecraft/src/asset_reader.rs`): every image file decoded, the model's own images
/// with its read, the road's surface baked and the layer's images read, within `budget`.
fn decoded_ahead(
    budget: &gamecraft_render::SharedBudget,
    files: &BTreeMap<String, Vec<u8>>,
) -> DecodedAhead {
    let mut decoded = DecodedAhead::default();
    for (path, bytes) in files {
        if gamecraft_world::is_image_path(path) {
            decoded
                .images
                .extend(budget.decode_image(path, bytes.clone()));
        }
    }
    let model = read_model_ahead("models/crate.glb", files);
    decoded
        .images
        .extend(model.decode_images_ahead(budget).unwrap_or_default());
    let (world, _) = world();
    let mut looks = gamecraft_world::named::Looks::default();
    let look = looks.look(&world);
    for make in makes_of(&look) {
        match make {
            gamecraft_render::Make::Surface(surface) => {
                decoded
                    .surfaces
                    .extend(budget.bake_surface(&surface, files));
            }
            gamecraft_render::Make::Layer(material) => {
                decoded.layers.extend(budget.read_layer(&material, files));
            }
            gamecraft_render::Make::Read { .. } => {}
            // A dressed character's variants are read by a job of their own
            // (`tests/dressed_ahead.rs`); this world has none.
            gamecraft_render::Make::Variants { .. } => {}
        }
    }
    decoded
}

fn same_picture(what: &str, a: &Picture, b: &Picture) {
    if a.rgba.len() != b.rgba.len() || a.rgba != b.rgba {
        let differing = a.rgba.iter().zip(&b.rgba).filter(|(x, y)| x != y).count();
        panic!(
            "{what}: the pictures differ; {differing} of {} bytes differ",
            a.rgba.len()
        );
    }
}

/// Runs `with` on a renderer of its own and gives what it gave: one renderer at a time,
/// since the GPU guard is a mutex a second renderer in the same test would wait on for ever.
fn with_renderer<T>(with: impl FnOnce(&mut WorldRenderer) -> T) -> Option<T> {
    let (_gpu, mut r) = renderer()?;
    Some(with(&mut r))
}

#[test]
fn a_build_decodes_nothing_on_its_frame_with_what_was_made_ahead_and_draws_the_same() {
    let files = files();
    let provide = |r: &mut WorldRenderer, files: &BTreeMap<String, Vec<u8>>| {
        for (path, bytes) in files {
            r.provide_asset(path, bytes.clone());
        }
    };
    // Made on the spot: without a result ahead, the frame decodes every image (the six files
    // and the crate's texture), bakes the surface and reads the layer.
    let Some((on_the_spot, counts)) = with_renderer(|r| {
        provide(r, &files);
        let picture = shots(r);
        (picture, r.image_decodes())
    }) else {
        return;
    };
    std::fs::create_dir_all("out").unwrap();
    std::fs::write(
        "out/render-decode-ahead.png",
        encode_png(&on_the_spot.rgba, on_the_spot.width, on_the_spot.height).unwrap(),
    )
    .unwrap();
    assert_eq!(
        counts.images,
        gamecraft_render::DecodeCount { taken: 0, made: 7 },
        "every image decoded on the frame"
    );
    assert_eq!(
        counts.surfaces,
        gamecraft_render::DecodeCount { taken: 0, made: 1 }
    );
    assert_eq!(
        counts.layers,
        gamecraft_render::DecodeCount { taken: 0, made: 1 }
    );
    assert_eq!(counts.waiting, 0);

    // With what the threads made ahead, handed over before the files.
    let budget = gamecraft_render::DecodeBudget::shared();
    let decoded = decoded_ahead(&budget, &files);
    assert_eq!(decoded.images.len(), 7);
    assert_eq!(decoded.surfaces.len(), 1);
    assert_eq!(decoded.layers.len(), 1);
    // What no build takes waits for the bound: the four decoded images the surface and the
    // layer were made of, which a build would have decoded one by one without them.
    let unused: u64 = decoded
        .images
        .iter()
        .filter(|image| {
            [
                "roads/a.png",
                "roads/a_n.png",
                "ground/g.png",
                "ground/g_n.png",
            ]
            .iter()
            .any(|path| {
                files
                    .get(*path)
                    .is_some_and(|bytes| bytes.as_slice() == image.encoded())
            })
        })
        .map(|image| image.bytes())
        .sum();
    assert!(unused > 0);
    let Some((made_ahead, counts)) = with_renderer(|r| {
        r.set_decode_budget(Arc::clone(&budget));
        r.provide_decoded_ahead(decoded);
        provide(r, &files);
        let picture = shots(r);
        (picture, r.image_decodes())
    }) else {
        return;
    };
    same_picture(
        "made ahead against made on the spot",
        &on_the_spot,
        &made_ahead,
    );
    // The decal's image, the sheet's and the crate's were taken decoded; the road's and the
    // layer's four images were not decoded one by one at all, their surface being baked and
    // their layer read ahead. No image was decoded on the frame.
    assert_eq!(
        counts.images,
        gamecraft_render::DecodeCount { taken: 3, made: 0 },
        "no image decoded on the frame"
    );
    assert_eq!(
        counts.surfaces,
        gamecraft_render::DecodeCount { taken: 1, made: 0 },
        "the surface baked ahead"
    );
    assert_eq!(
        counts.layers,
        gamecraft_render::DecodeCount { taken: 1, made: 0 },
        "the layer read ahead"
    );
    // The four images the surface and the layer were made of were not taken one by one
    // (the surface and the layer were): one build after they came they still wait, at the
    // end of the second they are let go of and their room is back. A reader skips those
    // files anyway (it does not decode a file a make names unless a decal or a sheet shows
    // it); this test's host made everything.
    assert!(unused > 0);
    assert_eq!(
        counts.waiting, unused,
        "one build after they came: they wait"
    );
    assert_eq!(counts.refused, 0);

    // A result made from other bytes than the renderer holds (an older version of the decal's
    // image and of the road's base) is not used: the frame decodes and bakes those itself,
    // and the picture is the same.
    let mut older = files.clone();
    older.insert("decals/d.png".to_string(), png(8, 8, 10));
    older.insert("roads/a.png".to_string(), png(64, 64, 10));
    let older_budget = gamecraft_render::DecodeBudget::shared();
    let Some((stale_shot, counts)) = with_renderer(|r| {
        r.set_decode_budget(Arc::clone(&older_budget));
        r.provide_decoded_ahead(decoded_ahead(&older_budget, &older));
        provide(r, &files);
        let picture = shots(r);
        (picture, r.image_decodes())
    }) else {
        return;
    };
    same_picture("a stale result ahead", &on_the_spot, &stale_shot);
    assert_eq!(
        counts.images,
        gamecraft_render::DecodeCount { taken: 3, made: 2 },
        "the decal's image and the road's base decoded here; the normal map, the sheet \
         and the crate's taken ahead"
    );
    assert_eq!(
        counts.surfaces,
        gamecraft_render::DecodeCount { taken: 0, made: 1 },
        "the surface baked here: its base is another file"
    );
    assert_eq!(
        counts.layers,
        gamecraft_render::DecodeCount { taken: 1, made: 0 }
    );
}

/// What the window's reader hands over is taken as it is: a broken image ahead is the same
/// error as a broken image on the spot, said by the build, and the world still draws.
#[test]
fn a_broken_image_ahead_is_the_error_of_the_spot() {
    let files = files();
    // The decal's file is no image.
    let mut broken = files.clone();
    broken.insert("decals/d.png".to_string(), b"not an image".to_vec());
    let build = |r: &mut WorldRenderer| {
        let (world, hf) = world();
        let problems = r.sync(&world, Some(&hf));
        (problems, r.render(&request()).unwrap(), r.image_decodes())
    };
    let Some((on_the_spot, problems)) = with_renderer(|r| {
        for (path, bytes) in &broken {
            r.provide_asset(path, bytes.clone());
        }
        let (problems, picture, _) = build(r);
        assert!(
            r.uploaded_images().contains("decals/d.png"),
            "a file whose image failed is done with: its job is not asked again"
        );
        (picture, problems)
    }) else {
        return;
    };
    assert!(
        problems.iter().any(|p| p.contains("decals/d.png")),
        "the decal is said: {problems:?}"
    );
    let broken_budget = gamecraft_render::DecodeBudget::shared();
    let Some((problems, made_ahead, counts)) = with_renderer(|r| {
        r.set_decode_budget(Arc::clone(&broken_budget));
        r.provide_decoded_ahead(decoded_ahead(&broken_budget, &broken));
        for (path, bytes) in &broken {
            r.provide_asset(path, bytes.clone());
        }
        build(r)
    }) else {
        return;
    };
    assert!(
        problems.iter().any(|p| p.contains("decals/d.png")),
        "the decal is said: {problems:?}"
    );
    same_picture(
        "a broken image, ahead and on the spot",
        &on_the_spot,
        &made_ahead,
    );
    // A file whose header cannot be read has no cost to reserve: it is not decoded ahead
    // (its cost is unknown), and the frame makes it and says the same sentence. The sheet's
    // and the crate's images were taken ahead.
    assert_eq!(
        counts.images,
        gamecraft_render::DecodeCount { taken: 2, made: 1 }
    );
}

/// A model with parts of its own is read on the thread as its build reads it (the world says
/// which parts over a look at the whole world): the build then reads nothing for the model's
/// room or for its upload, and draws the same.
#[test]
fn a_model_with_parts_is_read_on_the_thread_as_its_build_reads_it() {
    let files = files();
    let (world, hf) = world_with_vehicle(true);
    let mut looks = Looks::default();
    let look = looks.look(&world);
    let reads: Vec<(String, Vec<String>)> = makes_of(&look)
        .into_iter()
        .filter_map(|make| match make {
            Make::Read { asset, parts } => Some((asset, parts)),
            _ => None,
        })
        .collect();
    assert_eq!(reads.len(), 1, "the crate is a vehicle's model now");
    assert!(
        reads[0].1.iter().any(|part| part.contains("wheel")),
        "{reads:?}"
    );
    let Some((on_the_spot, shot_reads)) = with_renderer(|r| {
        for (path, bytes) in &files {
            r.provide_asset(path, bytes.clone());
        }
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        let _first = r.render(&request()).unwrap();
        let second = r.render(&request()).unwrap();
        (second, r.model_reads())
    }) else {
        return;
    };
    // Read once on the frame, for the room and the upload: both taken from that one read.
    assert_eq!(shot_reads, (2, 1), "one read made on the frame");
    let budget = gamecraft_render::DecodeBudget::shared();
    let Some((made_ahead, read_ahead)) = with_renderer(|r| {
        let (asset, parts) = &reads[0];
        let read = read_model_ahead_with_parts(asset, &files, parts);
        let mut decoded = decoded_ahead(&budget, &files);
        decoded.images.clear();
        decoded
            .images
            .extend(read.decode_images_ahead(&budget).unwrap_or_default());
        decoded.surfaces.clear();
        decoded.layers.clear();
        r.provide_decoded_ahead(decoded);
        r.provide_model_ahead(read);
        for (path, bytes) in &files {
            r.provide_asset(path, bytes.clone());
        }
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        let _first = r.render(&request()).unwrap();
        let second = r.render(&request()).unwrap();
        (second, r.model_reads())
    }) else {
        return;
    };
    assert_eq!(read_ahead, (2, 0), "both reads taken from the thread's");
    same_picture("read ahead with its parts", &on_the_spot, &made_ahead);
}

/// What no build takes is let go of when the build has what it needs, so the room goes back
/// to the threads: the same image in a second model (the two share the GPU's texture, so
/// the second result is never taken), and a model no entity shows by the time it is there.
#[test]
fn what_no_build_takes_is_let_go_of_when_the_build_has_what_it_needs() {
    let mut files = files();
    files.insert("models/twin.glb".to_string(), CRATE.to_vec());
    files.insert("models/ghost.glb".to_string(), CRATE.to_vec());
    let budget = gamecraft_render::DecodeBudget::shared();
    let mut decoded = decoded_ahead(&budget, &files);
    // The twin's and the ghost's own images: the crate's bytes again, decoded ahead twice.
    for asset in ["models/twin.glb", "models/ghost.glb"] {
        decoded.images.extend(
            read_model_ahead(asset, &files)
                .decode_images_ahead(&budget)
                .unwrap_or_default(),
        );
    }
    assert_eq!(decoded.images.len(), 9);
    let cost: u64 = decoded.images.iter().map(|image| image.bytes()).sum();
    let (mut world, hf) = world();
    world
        .add_entity(EntityDraft {
            name: "Twin".into(),
            position: [-8.0, 0.0, -3.0],
            components: vec![Component::Model(Model {
                scale: 1.5,
                solid: true,
                ..Model::of("models/twin.glb")
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let Some((_, counts)) = with_renderer(|r| {
        r.set_decode_budget(Arc::clone(&budget));
        r.provide_decoded_ahead(decoded);
        provide_all(r, &files);
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        let _ = r.render(&request()).unwrap();
        let one = r.image_decodes();
        assert!(one.waiting > 0, "one build after they came: they wait");
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        let _ = r.render(&request()).unwrap();
        ((), r.image_decodes())
    }) else {
        return;
    };
    assert_eq!(
        counts.waiting, 0,
        "the twin's and the ghost's results are let go of at the second build: the room is back ({counts:?})"
    );
    assert!(cost > 0);
    assert_eq!(budget.waiting(), 0);
    assert_eq!(
        counts.images.made, 0,
        "every image the build needed was ahead"
    );
}

/// A result for a thing a build made on the spot already is let go of as well: a surface
/// whose wear changed alone (its files were handed over before) is baked on the spot, and a
/// result that comes for it later than the build does not wait for good.
#[test]
fn a_result_that_comes_after_the_build_made_its_thing_is_let_go_of() {
    let files = files();
    let budget = gamecraft_render::DecodeBudget::shared();
    let (world, hf) = world();
    let Some((_, counts)) = with_renderer(|r| {
        r.set_decode_budget(Arc::clone(&budget));
        // The files come, and the first build bakes the surface on the spot.
        provide_all(r, &files);
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        let after_first = r.image_decodes();
        assert_eq!(after_first.surfaces.made, 1);
        assert_eq!(
            after_first.waiting, 0,
            "nothing waited before the first build"
        );
        // The result of the surface, baked ahead, comes now: after the build made it. The
        // store knows the surface was baked here (until its file changes), so the late
        // result is dropped when it comes.
        let decoded = decoded_ahead(&budget, &files);
        r.provide_decoded_ahead(decoded);
        assert_eq!(
            r.image_decodes().waiting,
            0,
            "the late surface result is dropped at the door"
        );
        // And the next build needs nothing of what came: the images and the layer are let
        // go of at its end (the second since they came, the first build being the one before
        // they came).
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        let _ = r.render(&request()).unwrap();
        ((), r.image_decodes())
    }) else {
        return;
    };
    assert_eq!(counts.waiting, 0, "{counts:?}");
    assert_eq!(
        budget.waiting(),
        0,
        "what came late is let go of: the room is back"
    );
}

/// Every file of `files` is handed to the renderer.
fn provide_all(r: &mut WorldRenderer, files: &BTreeMap<String, Vec<u8>>) {
    for (path, bytes) in files {
        r.provide_asset(path, bytes.clone());
    }
}

/// An icon is taken when it is drawn, after the frame's sync: an icon's image handed over in
/// play (a held view's overlay here) outlives that sync and is taken by the draw, so it is
/// not decoded on the spot.
#[test]
fn an_icon_handed_over_in_play_is_taken_by_the_draw() {
    const OVERLAY: &str = "ui/overlay.png";
    let mut files = files();
    let budget = gamecraft_render::DecodeBudget::shared();
    let mut decoded = decoded_ahead(&budget, &files);
    // The icon's file comes with the frame's own files (the interface's images), decoded
    // ahead like any other.
    let overlay = png(64, 48, 180);
    decoded
        .images
        .extend(budget.decode_image(OVERLAY, overlay.clone()));
    files.insert(OVERLAY.to_string(), overlay);
    assert_eq!(decoded.images.len(), 8);
    let (world, hf) = world();
    let Some((_, counts)) = with_renderer(|r| {
        r.set_decode_budget(Arc::clone(&budget));
        r.provide_decoded_ahead(decoded);
        provide_all(r, &files);
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        // The frame draws a held view whose overlay is the icon: after the sync.
        let view: Arc<HeldView> =
            serde_json::from_value(serde_json::json!({"fov_deg": 60.0, "overlay": OVERLAY}))
                .unwrap();
        r.set_held_view(Some(gamecraft_render::HeldViewFrame {
            view,
            raise: 1.0,
            card_deg: 0.0,
            values: gamecraft_render::Values::of_yaw(0.0, [0.0; 3]),
            place: gamecraft_render::Transform::window(480.0, 320.0),
            overlay: true,
        }));
        let _ = r.render(&request()).unwrap();
        let second = r.render(&request()).unwrap();
        assert!(
            r.held_view_problem().is_none(),
            "{:?}",
            r.held_view_problem()
        );
        (second, r.image_decodes())
    }) else {
        return;
    };
    assert_eq!(
        counts.images,
        gamecraft_render::DecodeCount { taken: 4, made: 0 },
        "the icon taken from the result ahead: nothing decoded on the frame"
    );
}

/// A file that never comes (a pack with a broken reference, a mod) does not keep what waits
/// for good: a result no build takes is let go of at the end of the second finished build
/// after it came, whatever is missing. What a retry then lacks is made on the spot, as before.
#[test]
fn what_waits_goes_even_when_a_file_never_comes() {
    let files = files();
    let budget = gamecraft_render::DecodeBudget::shared();
    let (mut world, hf) = world();
    // A decal whose image is never handed over.
    world
        .add_entity(EntityDraft {
            name: "Lost".into(),
            position: [-4.0, 0.0, 4.0],
            components: vec![Component::Decal(Decal::new("decals/never.png", [2.0, 2.0]))],
            ..EntityDraft::default()
        })
        .unwrap();
    let Some((_, counts)) = with_renderer(|r| {
        r.set_decode_budget(Arc::clone(&budget));
        r.provide_decoded_ahead(decoded_ahead(&budget, &files));
        provide_all(r, &files);
        assert!(
            r.sync(&world, Some(&hf))
                .iter()
                .any(|p| p.contains("decals/never.png")),
            "the decal is missing its file"
        );
        let first = r.image_decodes();
        assert!(
            first.waiting > 0,
            "the four images of the surface and the layer wait"
        );
        let _ = r.render(&request()).unwrap();
        // The second build after they came: still missing the file, and they go.
        assert_eq!(r.sync(&world, Some(&hf)).len(), 1, "still missing the file");
        let _ = r.render(&request()).unwrap();
        ((), r.image_decodes())
    }) else {
        return;
    };
    assert_eq!(
        counts.waiting, 0,
        "at the end of the second build after they came: let go of, {counts:?}"
    );
    assert_eq!(
        budget.waiting(),
        0,
        "the room is back although a file never comes"
    );
}
