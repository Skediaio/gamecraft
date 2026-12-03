//! The reticle of an optic on a real GPU: a test optic (a tube with four walls, a nearly clear
//! lens and a node that declares its reticle) is drawn through from behind, and the picture
//! shows a red dot where the sight's line meets the far distance, of the angular size the
//! model declares, and nothing else: a camera looking the same way with its eye 10 cm out of
//! the lens shows no dot, and with the crosshair switched off there is none. Mounted on a
//! walking character, the dot is where the character carries the optic, stays when the
//! character's own body is left out of a first-person view, and rises with the kick of a shot.
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The first
//! picture is written to `out/render-reticle.png`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, Quality, Shot, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Model, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(
    MutexGuard<'static, ()>,
    WorldRenderer,
    wgpu::Device,
    wgpu::Queue,
)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new(device.clone(), queue.clone()),
            device.clone(),
            queue.clone(),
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

const SIZE: (u32, u32) = (320, 192);
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// The clear radius of the test optic's lens, metres.
const APERTURE_M: f64 = 0.013;
/// The test optic's dot: two degrees of radius, so that it is a dozen pixels wide here.
const RADIUS_MOA: f64 = 120.0;

/// The 36 corners of a unit cube centred on the origin (each axis from -0.5 to 0.5): two
/// triangles per side, counter-clockwise from outside, as a triangle list.
fn cube() -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for (axis, sign) in [(0, 0.0), (0, 1.0), (1, 0.0), (1, 1.0), (2, 0.0), (2, 1.0)] {
        let (a, b) = match axis {
            0 => (1, 2),
            1 => (2, 0),
            _ => (0, 1),
        };
        let corner = |u: f32, v: f32| {
            let mut p = [0.0; 3];
            p[axis] = sign;
            p[a] = u;
            p[b] = v;
            p
        };
        let (c00, c10, c11, c01) = (
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        );
        let quad = if sign == 1.0 {
            [c00, c10, c11, c00, c11, c01]
        } else {
            [c00, c11, c10, c00, c01, c11]
        };
        out.extend(quad);
    }
    out.iter_mut().for_each(|p| {
        p[0] -= 0.5;
        p[1] -= 0.5;
        p[2] -= 0.5;
    });
    out
}

/// One box of the test optic: a unit cube scaled to `size`, centred on `at`, in its material.
struct Part {
    name: &'static str,
    at: [f64; 3],
    size: [f64; 3],
    material: usize,
}

/// The GLB of the test optic: a tube of four walls round its -Z (the sight's line), open at
/// the back, with a nearly clear lens across its front and, on the lens's centre, the node
/// `reticle` that declares the reticle when `declared`. The origin is the centre of the lens.
fn optic(declared: bool) -> Vec<u8> {
    optic_with_radius(declared, RADIUS_MOA, false)
}

fn optic_with_radius(declared: bool, radius_moa: f64, weapon: bool) -> Vec<u8> {
    let corners = cube();
    let mut bin: Vec<u8> = Vec::new();
    for p in &corners {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let black = 0;
    let glass = 1;
    // Walls 4 mm thick round a bore 28 mm across, from 5 mm behind the lens to 85 mm: the
    // rear rim stands 5 mm before the lens.
    let (t, half, length) = (0.004, 0.016, 0.09);
    let middle = 0.04;
    let mut parts = vec![
        Part {
            name: "WallTop",
            at: [0.0, half + t / 2.0, middle],
            size: [2.0 * (half + t), t, length],
            material: black,
        },
        Part {
            name: "WallBottom",
            at: [0.0, -(half + t / 2.0), middle],
            size: [2.0 * (half + t), t, length],
            material: black,
        },
        Part {
            name: "WallLeft",
            at: [-(half + t / 2.0), 0.0, middle],
            size: [t, 2.0 * half, length],
            material: black,
        },
        Part {
            name: "WallRight",
            at: [half + t / 2.0, 0.0, middle],
            size: [t, 2.0 * half, length],
            material: black,
        },
        // The lens: a window across the bore, a millimetre thick, nearly clear.
        Part {
            name: "Lens",
            at: [0.0; 3],
            size: [2.0 * half, 2.0 * half, 0.001],
            material: glass,
        },
    ];
    if weapon {
        parts.push(Part {
            name: "Receiver",
            at: [0.0, -0.06, 0.03],
            size: [0.06, 0.08, 0.24],
            material: black,
        });
    }
    let mut nodes: Vec<serde_json::Value> = parts
        .iter()
        .map(|p| {
            serde_json::json!({
                "name": p.name,
                "translation": p.at,
                "scale": p.size,
                "mesh": p.material,
            })
        })
        .collect();
    if declared {
        nodes.push(serde_json::json!({
            "name": "reticle",
            "extras": {"gamecraft": {"reticle": {
                "shape": "dot",
                "radius_moa": radius_moa,
                "color_srgb": [255, 40, 30],
                "brightness": 0.8,
                "aperture_m": APERTURE_M,
            }}},
        }));
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]},
                   {"primitives": [{"attributes": {"POSITION": 0}, "material": 1}]}],
        "materials": [
            {
                "name": "optic_black",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.02, 0.021, 0.023, 1.0],
                    "metallicFactor": 0.3,
                    "roughnessFactor": 0.55,
                },
            },
            {
                "name": "optic_lens",
                "alphaMode": "BLEND",
                "pbrMetallicRoughness": {
                    "baseColorFactor": [0.55, 0.7, 0.85, 0.12],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.05,
                },
            },
        ],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": corners.len(),
                       "type": "VEC3", "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A flat range at two in the afternoon.
fn range() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("range", 1);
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

/// A static rig: the optic standing at (0, 1.4, 0), its sight's line towards -Z.
fn world() -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = range();
    world
        .add_entity(EntityDraft {
            name: "Rig".into(),
            position: [0.0, 1.4, 0.0],
            components: vec![Component::Model(Model::of("models/optic.glb"))],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// Where the optic's centre is, world metres.
const OPTIC: [f64; 3] = [0.0, 1.4, 0.0];

/// A camera whose eye is at `eye`, looking level 8 degrees to the left of the sight's line
/// (so that the dot is off the centre of the frame, where a crosshair would be).
fn camera(eye: [f64; 3]) -> Camera {
    let (sin, cos) = (8.0f64.to_radians().sin(), 8.0f64.to_radians().cos());
    Camera {
        position: eye,
        target: [eye[0] - sin * 10.0, eye[1], eye[2] - cos * 10.0],
        fov_y_deg: 60.0,
    }
}

/// The eye 10 cm behind the lens, on its axis.
fn behind() -> [f64; 3] {
    [OPTIC[0], OPTIC[1], OPTIC[2] + 0.1]
}

/// Draws one live frame from `camera` and reads it back.
fn frame(
    r: &mut WorldRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera: &Camera,
) -> Picture {
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    // Two frames: the first lets the renderer settle what a live frame defers.
    for i in 0..2 {
        let mut encoder = device.create_command_encoder(&Default::default());
        r.draw(camera, f64::from(i) / 60.0, &view, &mut encoder)
            .unwrap();
        queue.submit([encoder.finish()]);
    }
    let row = SIZE.0 * 4;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test readback"),
        size: u64::from(row * SIZE.1),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: SIZE.0,
            height: SIZE.1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    Picture {
        width: SIZE.0,
        height: SIZE.1,
        rgba: buffer.slice(..).get_mapped_range().unwrap().to_vec(),
        stats: Default::default(),
        problems: Vec::new(),
    }
}

/// The pixels of `a` that are redder than in `b` by more than `threshold` (the dot is drawn
/// over whatever is behind it): their bounding box (x0, y0, x1, y1), their count and their
/// mean position.
fn redder(a: &Picture, b: &Picture, threshold: u8) -> Option<([usize; 4], usize, (f64, f64))> {
    let w = a.width as usize;
    let (mut bbox, mut count, mut sx, mut sy) = ([usize::MAX, usize::MAX, 0, 0], 0usize, 0.0, 0.0);
    for (i, (pa, pb)) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .enumerate()
    {
        let red = i64::from(pa[0]) - i64::from(pb[0]);
        let other = i64::from(pa[1]) - i64::from(pb[1]) + i64::from(pa[2]) - i64::from(pb[2]);
        if red > i64::from(threshold) && other < red / 2 {
            let (x, y) = (i % w, i / w);
            bbox = [
                bbox[0].min(x),
                bbox[1].min(y),
                bbox[2].max(x),
                bbox[3].max(y),
            ];
            sx += x as f64;
            sy += y as f64;
            count += 1;
        }
    }
    (count > 0).then_some((bbox, count, (sx / count as f64, sy / count as f64)))
}

/// Bounding box (x0, y0, x1, y1) and count of the pixels whose channels differ by more than
/// `threshold`.
fn difference(a: &Picture, b: &Picture, threshold: u8) -> Option<([usize; 4], usize)> {
    let w = a.width as usize;
    let (mut bbox, mut count) = ([usize::MAX, usize::MAX, 0, 0], 0usize);
    for (i, (pa, pb)) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .enumerate()
    {
        if (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold) {
            let (x, y) = (i % w, i / w);
            bbox = [
                bbox[0].min(x),
                bbox[1].min(y),
                bbox[2].max(x),
                bbox[3].max(y),
            ];
            count += 1;
        }
    }
    (count > 0).then_some((bbox, count))
}

/// Where a world point falls in the frame, in pixels from its top left corner.
fn pixel(camera: &Camera, point: [f64; 3]) -> (f64, f64) {
    let aspect = f64::from(SIZE.0) / f64::from(SIZE.1);
    let [x, y] = camera.project(point, aspect).unwrap();
    (
        (x * 0.5 + 0.5) * f64::from(SIZE.0),
        (0.5 - y * 0.5) * f64::from(SIZE.1),
    )
}

/// The pixel of the dot: where the sight's line meets the far distance.
fn aim() -> (f64, f64) {
    pixel(&camera(behind()), [OPTIC[0], OPTIC[1], OPTIC[2] - 10_000.0])
}

#[test]
fn looking_through_an_optic_shows_its_dot_on_the_sight_s_line_and_nothing_else() {
    let Some((_guard, mut r, device, queue)) = renderer() else {
        return;
    };
    r.set_quality(Quality::Low);
    r.resize(SIZE.0, SIZE.1);
    let (world, hf) = world();
    // Every sync's problems, to see at the end that none is about the optic's file.
    let mut problems = Vec::new();
    let mut sync = |r: &mut WorldRenderer, world: &World, hf: &gamecraft_world::HeightField| {
        let said = r.sync(world, Some(hf));
        problems.extend(said);
    };
    r.provide_asset("models/optic.glb", optic(true));
    sync(&mut r, &world, &hf);
    let view = camera(behind());
    let with = frame(&mut r, &device, &queue, &view);
    // The same optic without the declaration: the pictures differ only where the dot is.
    r.provide_asset("models/optic.glb", optic(false));
    sync(&mut r, &world, &hf);
    let plain = frame(&mut r, &device, &queue, &view);
    r.provide_asset("models/optic.glb", optic(true));
    sync(&mut r, &world, &hf);
    save("render-reticle.png", &with);
    let aim = aim();
    let radius = gamecraft_render::radius_px(RADIUS_MOA, view.fov_y_deg, SIZE.1);
    let (bbox, count, mean) = redder(&with, &plain, 30).expect("the dot is drawn");
    println!("dot: {count} pixels in {bbox:?}, mean {mean:?}, aim {aim:?}, radius {radius}");
    // Centred on the sight's line, within a pixel.
    assert!(
        (mean.0 - aim.0).abs() <= 1.0 && (mean.1 - aim.1).abs() <= 1.0,
        "{mean:?} against {aim:?}"
    );
    // Of the stated angular size: a disc of that radius, a tenth larger and smaller for the
    // anti-aliased edge.
    let area = std::f64::consts::PI * radius * radius;
    assert!(
        count as f64 > area * 0.8 && (count as f64) < area * 1.4,
        "{count} pixels for a radius of {radius}"
    );
    let width = (bbox[2] - bbox[0] + 1) as f64;
    let height = (bbox[3] - bbox[1] + 1) as f64;
    assert!(
        (width - 2.0 * radius).abs() <= 3.0 && (height - 2.0 * radius).abs() <= 3.0,
        "{bbox:?} for a radius of {radius}"
    );
    assert!(
        bbox[0] as f64 >= aim.0 - radius - 2.0
            && bbox[2] as f64 <= aim.0 + radius + 2.0
            && bbox[1] as f64 >= aim.1 - radius - 2.0
            && bbox[3] as f64 <= aim.1 + radius + 2.0,
        "{bbox:?} around {aim:?}"
    );
    // Nothing else changed: outside a box the dot's diameter round its centre, the pictures
    // are the same to the eye.
    let margin = radius as usize + 3;
    let (cx, cy) = (aim.0.round() as i64, aim.1.round() as i64);
    let mut outside = 0usize;
    let mut first: Option<(usize, usize)> = None;
    for y in 0..SIZE.1 as usize {
        for x in 0..SIZE.0 as usize {
            let on_the_dot =
                (x as i64 - cx).abs() <= margin as i64 && (y as i64 - cy).abs() <= margin as i64;
            if on_the_dot {
                continue;
            }
            let i = (y * SIZE.0 as usize + x) * 4;
            let changed = (0..3).any(|k| with.rgba[i + k].abs_diff(plain.rgba[i + k]) > 12);
            if changed && first.is_none() {
                first = Some((x, y));
            }
            outside += usize::from(changed);
        }
    }
    assert_eq!(
        outside, 0,
        "pixels changed outside the dot, first at {first:?}"
    );
    // No screen crosshair: the crosshair is off (as a realism-first world asks), and the
    // centre of the frame, where one would be, is the picture without the declaration.
    let (ccx, ccy) = (SIZE.0 as usize / 2, SIZE.1 as usize / 2);
    let at = |p: &Picture, x: usize, y: usize| -> [u8; 3] {
        let i = (y * SIZE.0 as usize + x) * 4;
        [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]]
    };
    for y in ccy - 16..=ccy + 16 {
        for x in ccx - 16..=ccx + 16 {
            if (x as f64 - aim.0).abs() <= radius + gamecraft_render::reticle::DOT_GLOW_PX + 1.0
                && (y as f64 - aim.1).abs() <= radius + gamecraft_render::reticle::DOT_GLOW_PX + 1.0
            {
                continue;
            }
            assert_eq!(at(&with, x, y), at(&plain, x, y), "({x}, {y})");
        }
    }
    // Switched on, the crosshair shows at the centre: the test would see one.
    r.set_crosshair(true);
    let crosshair = frame(&mut r, &device, &queue, &view);
    r.set_crosshair(false);
    let (bbox, _) = difference(&crosshair, &with, 12).expect("the crosshair is drawn");
    assert!(
        (bbox[0]..=bbox[2]).contains(&ccx) && (bbox[1]..=bbox[3]).contains(&ccy),
        "{bbox:?} round ({ccx}, {ccy})"
    );
    // The eye 5 mm to the side, still within the lens: the dot on the same far point.
    let near = camera([behind()[0] + 0.005, behind()[1], behind()[2]]);
    let with = frame(&mut r, &device, &queue, &near);
    r.provide_asset("models/optic.glb", optic(false));
    sync(&mut r, &world, &hf);
    let plain = frame(&mut r, &device, &queue, &near);
    r.provide_asset("models/optic.glb", optic(true));
    sync(&mut r, &world, &hf);
    let (_, _, mean) = redder(&with, &plain, 30).expect("the dot is seen from 5 mm aside");
    assert!(
        (mean.0 - aim.0).abs() <= 1.0 && (mean.1 - aim.1).abs() <= 1.0,
        "{mean:?} against {aim:?}"
    );
    // The eye 10 cm out of the lens: no dot, the picture is the optic's alone.
    let out = camera([behind()[0] + 0.1, behind()[1], behind()[2]]);
    let with = frame(&mut r, &device, &queue, &out);
    r.provide_asset("models/optic.glb", optic(false));
    sync(&mut r, &world, &hf);
    let plain = frame(&mut r, &device, &queue, &out);
    assert_eq!(difference(&with, &plain, 6), None, "no dot out of the lens");
    // The renderer said nothing of the optic's file.
    println!("problems: {problems:?}");
    assert!(problems.is_empty(), "{problems:?}");
}

/// A character's body with the optic mounted on its `sight` socket: the socket at the optic's
/// place, so that the lens is where the static rig has it; the body stands behind the eye.
fn rig() -> Vec<u8> {
    let corners = cube();
    let mut bin: Vec<u8> = Vec::new();
    for p in &corners {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"name": "Body", "translation": [0.0, 0.85, 0.25], "scale": [0.4, 1.7, 0.2], "mesh": 0},
            {"name": "socket_sight", "translation": OPTIC},
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": corners.len(),
                       "type": "VEC3", "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A character at the origin carrying the optic on its `sight` socket (which the host measured
/// at the optic's place, unturned).
fn walker() -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = range();
    world.set_model_sockets(
        [(
            "models/rig.glb".to_string(),
            [(
                "sight".to_string(),
                Socket {
                    position: OPTIC,
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    hides: Vec::new(),
                    joint: None,
                    local: Default::default(),
                    covers: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        )]
        .into_iter()
        .collect(),
    );
    let mut model = Model::of("models/rig.glb");
    model.attachments = vec![Attachment::new("sight", "models/optic.glb")];
    let id = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

#[test]
fn a_character_s_optic_draws_its_dot_where_it_carries_it_and_it_rises_with_a_shot() {
    let Some((_guard, mut r, device, queue)) = renderer() else {
        return;
    };
    r.set_quality(Quality::Low);
    r.resize(SIZE.0, SIZE.1);
    let (world, hf, walker) = walker();
    let view = camera(behind());
    let aim = aim();
    // With and without the declaration, the same character and camera: only the dot differs,
    // where the character carries the optic (the socket the host measured).
    r.provide_asset("models/rig.glb", rig());
    r.provide_asset("models/optic.glb", optic(true));
    let mut problems = r.sync(&world, Some(&hf));
    let with = frame(&mut r, &device, &queue, &view);
    r.provide_asset("models/optic.glb", optic(false));
    problems.extend(r.sync(&world, Some(&hf)));
    let plain = frame(&mut r, &device, &queue, &view);
    r.provide_asset("models/optic.glb", optic(true));
    problems.extend(r.sync(&world, Some(&hf)));
    let (_, _, mean) = redder(&with, &plain, 30).expect("the carried optic's dot is drawn");
    assert!(
        (mean.0 - aim.0).abs() <= 1.0 && (mean.1 - aim.1).abs() <= 1.0,
        "{mean:?} against {aim:?}"
    );
    // A first-person view leaves the character's body out: what it carries stays, the dot with
    // it. (The near plane is the eye's from now on.)
    r.set_hidden_character(Some(walker));
    let with = frame(&mut r, &device, &queue, &view);
    r.provide_asset("models/optic.glb", optic(false));
    problems.extend(r.sync(&world, Some(&hf)));
    let plain = frame(&mut r, &device, &queue, &view);
    r.provide_asset("models/optic.glb", optic(true));
    problems.extend(r.sync(&world, Some(&hf)));
    let (_, count, mean) = redder(&with, &plain, 30).expect("the dot stays with the body hidden");
    assert!(
        (mean.0 - aim.0).abs() <= 1.0 && (mean.1 - aim.1).abs() <= 1.0,
        "{mean:?} against {aim:?}"
    );
    // Only the dot differs, the body being out of both pictures: a hundred pixels or so.
    assert!(count < 400, "{count} pixels");
    // A shot kicks the optic up: the dot rises with it, by the kick at a sixtieth of a second
    // (1.84 degrees: 5.3 pixels here). The muzzle is out of the frame.
    r.shot(walker, Shot::Fire, 0.0, [0.0, 0.9, -0.6], None);
    let with = frame(&mut r, &device, &queue, &view);
    r.provide_asset("models/optic.glb", optic(false));
    problems.extend(r.sync(&world, Some(&hf)));
    let plain = frame(&mut r, &device, &queue, &view);
    r.provide_asset("models/optic.glb", optic(true));
    problems.extend(r.sync(&world, Some(&hf)));
    let (_, _, kicked) = redder(&with, &plain, 30).expect("the dot is drawn after a shot");
    println!("kicked: {kicked:?} against {aim:?}");
    assert!(
        (kicked.0 - aim.0).abs() <= 1.0 && (aim.1 - kicked.1 - 5.34).abs() < 1.0,
        "{kicked:?} against {aim:?}"
    );
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_small_dot_is_visible_on_sky_and_wall() {
    let Some((_guard, mut r, device, queue)) = renderer() else {
        return;
    };
    r.set_quality(Quality::Low);
    r.resize(SIZE.0, SIZE.1);
    let (mut world, hf, walker) = walker();
    let theta = 10.0_f64.to_radians();
    world.set_model_sockets(
        [(
            "models/rig.glb".to_string(),
            [(
                "sight".to_string(),
                Socket {
                    position: OPTIC,
                    rotation: [(theta / 2.0).sin(), 0.0, 0.0, (theta / 2.0).cos()],
                    hides: Vec::new(),
                    joint: None,
                    local: Default::default(),
                    covers: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        )]
        .into_iter()
        .collect(),
    );
    r.set_hidden_character(Some(walker));
    r.provide_asset("models/rig.glb", rig());
    let eye = [0.0, OPTIC[1] - theta.sin() * 0.25, theta.cos() * 0.25];
    let view = Camera {
        position: eye,
        target: [
            0.0,
            eye[1] + theta.sin() * 10.0,
            eye[2] - theta.cos() * 10.0,
        ],
        fov_y_deg: 70.0,
    };
    for wall in [false, true] {
        if wall {
            world
                .add_entity(EntityDraft {
                    name: "Wall".into(),
                    position: [0.0, 0.0, -4.0],
                    components: vec![Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: [10.0, 5.0, 0.3],
                        color: [0.0, 0.0, 0.0],
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        r.provide_asset("models/optic.glb", optic_with_radius(true, 2.0, true));
        r.sync(&world, Some(&hf));
        let with = frame(&mut r, &device, &queue, &view);
        r.provide_asset("models/optic.glb", optic_with_radius(false, 2.0, true));
        r.sync(&world, Some(&hf));
        let plain = frame(&mut r, &device, &queue, &view);
        let (bbox, count) = difference(&with, &plain, 30).expect("visible dot");
        let full = with
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[..3] == [255, 40, 30])
            .count();
        println!(
            "{}: {full} full-colour pixels, {count} pixels with contrast > 30 in {bbox:?}",
            if wall { "wall" } else { "sky" }
        );
        let area = std::f64::consts::PI * gamecraft_render::reticle::MIN_DOT_CORE_PX.powi(2);
        assert!(
            full as f64 >= area,
            "{full} full-colour pixels, area {area}"
        );
        assert!(count >= 8, "{count} pixels in {bbox:?}");
        save(
            if wall {
                "reticle-visible-wall.png"
            } else {
                "reticle-visible-sky.png"
            },
            &with,
        );
    }
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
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
