//! Pictures of a camera authored in the world document, with a pixel oracle for its scale.

#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use gamecraft_render::{
    Camera, CameraView, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_sim::{Input, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, HeightField, Shape, ShapeKind, Terrain, TerrainSource, View,
    World, WorldCamera,
};
use serde_json::json;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const ASPECT: f64 = WIDTH as f64 / HEIGHT as f64;

fn renderer() -> Option<WorldRenderer> {
    match headless_gpu() {
        Ok((device, queue)) => Some(WorldRenderer::new_for_stills(device, queue)),
        Err(error) => {
            assert_ne!(
                std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref(),
                Ok("1"),
                "no GPU: {error}",
            );
            println!("skipping GPU test: {error}");
            None
        }
    }
}

fn scene(settings: serde_json::Value) -> (World, HeightField) {
    let mut world = World::new("camera evidence", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    };
    let heights = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    world.view = View {
        camera: Some(WorldCamera::read(&settings).unwrap()),
        ..View::default()
    };
    (world, heights)
}

fn cube(world: &mut World, position: [f64; 3], color: [f32; 3]) {
    world
        .add_entity(EntityDraft {
            position,
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.0; 3],
                color,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
}

fn picture(
    renderer: &mut WorldRenderer,
    world: &World,
    heights: &HeightField,
    time_s: f64,
    name: &str,
) -> (CameraView, Picture) {
    let problems = renderer.sync(world, Some(heights));
    assert!(problems.is_empty(), "{problems:?}");
    let camera = CameraView::resolve(
        world.view.camera.as_ref().unwrap(),
        world,
        Camera::framing(world, Some(heights), ASPECT),
    )
    .unwrap();
    let picture = renderer
        .render_view(
            &PictureRequest {
                width: WIDTH,
                height: HEIGHT,
                camera: camera.camera,
                time_s,
                exposure: None,
                shadow_filter: None,
            },
            &camera,
        )
        .unwrap();
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    let dir = out.join("camera-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&picture.rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
    (camera, picture)
}

fn is_red(picture: &Picture, x: i32, y: i32) -> bool {
    let i = (y as usize * WIDTH as usize + x as usize) * 4;
    let [red, green, blue, _] = &picture.rgba[i..i + 4] else {
        return false;
    };
    u16::from(*red) > u16::from(*green) + 35 && u16::from(*red) > u16::from(*blue) + 35
}

/// A horizontal or vertical run of red pixels through a cube's centre.
fn red_run(picture: &Picture, pixel: [i32; 2], axis: [i32; 2]) -> usize {
    let [x, y] = pixel;
    let [dx, dy] = axis;
    assert!(is_red(picture, x, y), "cube missing at {pixel:?}");
    let ahead = (1..=90)
        .take_while(|d| is_red(picture, x + d * dx, y + d * dy))
        .count();
    let behind = (1..=90)
        .take_while(|d| is_red(picture, x - d * dx, y - d * dy))
        .count();
    ahead + behind + 1
}

#[test]
fn authored_cameras_draw_plan_elevation_and_walk() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (mut plan, heights) = scene(json!({
        "mode": "fixed", "projection": "orthographic", "height_m": 12,
        "position": [0, 20, 0], "look_at": [0, 0, 0],
        "near_m": 0.1, "far_m": 40
    }));
    let mut centres = Vec::new();
    for x in [-8, -4, 0, 4, 8] {
        for z in [-4, 0, 4] {
            // Alternating heights make perspective scale errors visible even straight down.
            let y = if (x + z) % 8 == 0 { 0.0 } else { 6.0 };
            cube(
                &mut plan,
                [f64::from(x), y, f64::from(z)],
                [1.0, 0.01, 0.01],
            );
            centres.push([640 + 60 * x, 360 + 60 * z]);
        }
    }
    let (_, plan_png) = picture(&mut renderer, &plan, &heights, 0.0, "orthographic-grid.png");
    let runs: Vec<_> = centres
        .iter()
        .flat_map(|&p| [[1, 0], [0, 1]].map(|axis| red_run(&plan_png, p, axis)))
        .collect();
    println!("orthographic cube widths and heights in pixels: {runs:?}");
    let (min, max) = (runs.iter().min().unwrap(), runs.iter().max().unwrap());
    assert!(max - min <= 1, "{runs:?}");
    assert!(min.abs_diff(60) <= 1, "{runs:?}");

    let (mut side, heights) = scene(json!({
        "mode": "fixed", "projection": "orthographic", "height_m": 8,
        "position": [0, 2, 15], "yaw_deg": 0, "pitch_deg": 0,
        "far_m": 40
    }));
    for (x, y) in [(-4.0, 0.0), (-2.0, 1.0), (0.0, 2.0), (2.0, 3.0), (4.0, 4.0)] {
        cube(&mut side, [x, y, 0.0], [1.0, 0.01, 0.01]);
    }
    // A blue cube behind the red centre cube must not win the depth test.
    cube(&mut side, [0.0, 2.0, -2.0], [0.01, 0.01, 1.0]);
    let (_, side_png) = picture(&mut renderer, &side, &heights, 0.0, "fixed-side.png");
    assert!(is_red(&side_png, 640, 315));

    let (mut walk, heights) = scene(json!({
        "mode": "top_down", "projection": "perspective", "target": "Walker",
        "fov_deg": 50, "follow_height_m": 9
    }));
    let walker = walk
        .add_entity(EntityDraft {
            name: "Walker".into(),
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    for z in [-9.0, -6.0, -3.0, 0.0, 3.0] {
        cube(&mut walk, [-2.0, 0.0, z], [0.95, 0.32, 0.02]);
        cube(&mut walk, [2.0, 0.0, z], [0.01, 0.45, 0.95]);
    }
    let mut sim = Sim::new(walk).unwrap();
    sim.set_input(
        walker,
        Input {
            forward: 1.0,
            ..Input::default()
        },
    )
    .unwrap();
    let mut previous_z = 1.0;
    for step in 1..=3 {
        sim.step(30);
        let (camera, frame) = picture(
            &mut renderer,
            sim.world(),
            &heights,
            f64::from(step) / 2.0,
            &format!("top-down-walk-{step}.png"),
        );
        let position = sim.world().entity(walker).unwrap().position;
        assert!(
            position[2] < previous_z,
            "{position:?}, previous z {previous_z}"
        );
        previous_z = position[2];
        assert_eq!(camera.camera.target, position);
        assert_eq!(camera.project(position, ASPECT), Some([0.0, 0.0]));
        assert!(frame.stats.instances > 0);
    }
}
