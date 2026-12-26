//! A game's map sheet is read and uploaded while its world loads (`docs/design/map.md`, *What
//! a frame costs*): the loading screen's frames take it along, no frame uploads more than its
//! portion, and the first opening of the map uploads nothing. Skips without a GPU adapter
//! (and fails with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::{Game, Start};
use gamecraft::input::Key;
use gamecraft::view::GameView;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SIDE: u32 = 1024;
const SIZE: (u32, u32) = (320, 180);

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// The demo pack in a folder of its own, with a map sheet of [`SIDE`] pixels.
fn project() -> PathBuf {
    let tmp = std::env::temp_dir().join(format!("gamecraft-map-window-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo"),
        &tmp,
    );
    let pixels: Vec<u8> = (0..SIDE * SIDE)
        .flat_map(|i| [(i % 251) as u8, (i / SIDE % 241) as u8, 120, 255])
        .collect();
    std::fs::create_dir_all(tmp.join("assets/maps")).unwrap();
    std::fs::write(
        tmp.join("assets/maps/sheet.png"),
        encode_png(&pixels, SIDE, SIDE).unwrap(),
    )
    .unwrap();
    std::fs::write(
        tmp.join("assets/maps/sheet.png.license.json"),
        r#"{"license": "CC0-1.0", "author": "Ada", "source_url": "x"}"#,
    )
    .unwrap();
    let manifest = tmp.join("pack.json");
    let mut pack: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest).unwrap()).unwrap();
    pack["maps"] = json!([{
        "name": "paper",
        "image": "maps/sheet.png",
        "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [1000, 0]},
        "grid": {"origin_m": [0, 0], "square_m": 100, "figures": 6}
    }]);
    std::fs::write(&manifest, pack.to_string()).unwrap();
    tmp
}

#[test]
fn the_sheet_is_there_before_the_map_is_opened() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            assert!(
                std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
                "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}"
            );
            println!("skipping GPU test: {e}");
            return;
        }
    };
    let folder = project();
    let start = Start {
        menu: false,
        ..Start::default()
    };
    let mut game = Game::from_project(&folder, &start).unwrap();
    game.set_map_notes_dir(Some(folder.join("notes")));
    let mut view = GameView::new(device.clone(), queue.clone(), Quality::Low, None, SIZE);
    view.provide_assets(game.take_assets());
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("window"),
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    // The frames of the loading screen alone take the whole sheet along.
    let clock = Instant::now();
    loop {
        let mut encoder = device.create_command_encoder(&Default::default());
        view.draw_loading(&mut game, &target, &mut encoder).unwrap();
        queue.submit([encoder.finish()]);
        let images = view.stats()["sheet_images"].clone();
        if images == json!({"there": 1, "coming": 0}) {
            break;
        }
        assert!(clock.elapsed() < Duration::from_secs(120), "{images}");
        std::thread::sleep(Duration::from_millis(2));
    }
    let uploaded = |view: &GameView| view.stats()["scene"]["sheet_bytes"].as_u64().unwrap();
    let whole: u64 = (0..=10).map(|mip| u64::from(SIDE >> mip).pow(2) * 4).sum();
    assert_eq!(uploaded(&view), whole);
    assert!(!game.map_open());
    // The map opens with it.
    game.key(Key::Map, true);
    game.key(Key::Map, false);
    assert!(game.map_open());
    let frame = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let fresh = view.draw(game, &target, &mut encoder).unwrap();
        queue.submit([encoder.finish()]);
        view.frame_over(0.0, 1.0);
        fresh
    };
    assert_eq!(frame(&mut game, &mut view), Vec::<String>::new());
    assert_eq!(uploaded(&view), whole);
    // A map that stands still builds nothing, and the window's statistics say so.
    view.reset_stats();
    frame(&mut game, &mut view);
    let stats = view.stats();
    assert_eq!(stats["work_max"]["map_quads_built"], 0, "{stats}");
    assert_eq!(stats["work_max"]["sheet_bytes"], 0, "{stats}");
    assert!(
        stats["work_max"]["map_quads"].as_u64().unwrap() >= 2,
        "{stats}"
    );
    let _ = std::fs::remove_dir_all(&folder);
}
