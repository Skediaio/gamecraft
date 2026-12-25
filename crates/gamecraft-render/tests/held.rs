//! The held weapon on a real GPU: through a character's eyes, the rifle mounted on its model
//! is drawn at the hip (the middle of the view free, the weapon lower right), and aimed (the
//! lens of the optic mounted on the rifle on the eye's line: the middle of the view is the
//! lens), with the optic and, on the default sight line, without one. The holds, the sockets
//! and the lens are measured from the models' files as the host measures them. The dot of the
//! optic's reticle is where the weapon is held: on the middle of the view when it is aimed,
//! nowhere at the hip or when the eye hangs out of the lens. A reticle that cannot be drawn is
//! no lens: the weapon is then aimed on its own sight line, and with two reticles of which the
//! first cannot be drawn the lens is the second's. A shot fired in the first person shows a
//! small flash at the held weapon's muzzle, never a square in the eye, while every other
//! flash is the engine's quad. Through a sight that magnifies, the viewer's own weapon is
//! out of the picture, where a red dot still draws it; the window's own frame shows what the
//! still does. The pictures are written to `out/render-held-*.png`. The GPU tests skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the
//! test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::{DMat4, DVec3, deg_to_rad, yaw_forward};
use gamecraft_render::held::{
    AIM_EYE_FOLLOW, AIM_FOV_SHARE, Held, Mount, carried as what_it_carries, eye_follow, fov_deg,
    lens_magnifies, root_frame,
};
use gamecraft_render::obstruct::{Obstruction, target};
use gamecraft_render::{
    Camera, Picture, PictureRequest, Shot, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::held::{Focus, HeldModels, Hold, Lens};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Model, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

/// The adapter of the tests' renderer, and the guard every test of this file holds while it
/// draws: one device for them all, also for the frames a window draws
/// ([`window_frame`]).
fn gpu() -> Option<(MutexGuard<'static, ()>, (wgpu::Device, wgpu::Queue))> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, (device.clone(), queue.clone()))),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    let (guard, (device, queue)) = gpu()?;
    Some((guard, WorldRenderer::new_for_stills(device, queue)))
}

/// The frame a window draws from `camera`: the live path ([`WorldRenderer::draw`]) into a
/// texture of the live size, read back. Two frames, the first letting the renderer settle
/// what a live frame defers.
fn window_frame(
    r: &mut WorldRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    camera: &Camera,
) -> Picture {
    let (width, height) = r.size();
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test window target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    for i in 0..2 {
        let mut encoder = device.create_command_encoder(&Default::default());
        r.draw(camera, f64::from(i) / 60.0, &view, &mut encoder)
            .unwrap();
        queue.submit([encoder.finish()]);
    }
    let row = width * 4;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test window readback"),
        size: u64::from(row * height),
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
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    Picture {
        width,
        height,
        rgba: buffer.slice(..).get_mapped_range().unwrap().to_vec(),
        stats: Default::default(),
        problems: Vec::new(),
    }
}

fn flat() -> (World, gamecraft_world::HeightField) {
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

/// One node of a test model: a unit cube scaled and moved, in a colour; without a colour it
/// is an empty node (a socket). With `alpha` below 1 the cube's material blends (a lens).
struct Part {
    name: &'static str,
    /// The centre in x and z, the base in y, metres.
    at: [f64; 3],
    size: Option<[f64; 3]>,
    color: Option<[f64; 3]>,
    alpha: Option<f64>,
    extras: Option<Value>,
}

impl Part {
    fn cube(name: &'static str, at: [f64; 3], size: [f64; 3], color: [f64; 3]) -> Part {
        Part {
            name,
            at,
            size: Some(size),
            color: Some(color),
            alpha: None,
            extras: None,
        }
    }

    fn empty(name: &'static str, at: [f64; 3]) -> Part {
        Part {
            name,
            at,
            size: None,
            color: None,
            alpha: None,
            extras: None,
        }
    }

    fn extras(mut self, extras: Value) -> Part {
        self.extras = Some(extras);
        self
    }

    fn alpha(mut self, alpha: f64) -> Part {
        self.alpha = Some(alpha);
        self
    }
}

const BODY: [f64; 3] = [0.25, 0.35, 0.2];
const GUN: [f64; 3] = [0.16, 0.16, 0.17];
const LENS: [f64; 3] = [0.8, 0.04, 0.03];

/// A soldier 1.8 m tall with `socket_rifle` at its chest, the rifle's frame the body's.
fn soldier() -> Vec<u8> {
    glb(&[
        Part::cube("body", [0.0, 0.0, 0.0], [0.5, 1.8, 0.3], BODY),
        Part::empty("socket_rifle", [0.0, 1.5, -0.1]),
    ])
}

/// The nodes of a rifle in the glTF axes (forward -Z): a receiver 50 x 70 x 500 mm whose top
/// is 87 mm up and whose rear face is 150 mm behind the origin, a rear sight standing behind
/// it on the stock's neck whose sight point is 100 mm up, 190 mm behind the origin, a barrel to
/// 500 mm ahead, a stock to 260 mm behind, `socket_rail_top` 83 mm up and `socket_muzzle` on
/// the bore at 52 mm. `hold` is what its receiver declares.
fn rifle_parts(hold: Value) -> Vec<Part> {
    vec![
        Part::cube("receiver", [0.0, 0.017, -0.1], [0.05, 0.07, 0.5], GUN).extras(json!({
            "gamecraft": {"hold": hold}
        })),
        Part::cube("rear_sight", [0.0, 0.06, 0.19], [0.02, 0.055, 0.01], GUN),
        Part::empty("rear_sight_point", [0.0, 0.10, 0.19]),
        Part::cube("barrel", [0.0, 0.042, -0.425], [0.02, 0.02, 0.15], GUN),
        Part::cube("stock", [0.0, 0.02, 0.205], [0.04, 0.05, 0.11], GUN),
        Part::empty("socket_rail_top", [0.0, 0.083, -0.042]),
        Part::empty("socket_muzzle", [0.0, 0.052, -0.5033]),
    ]
}

/// A rifle that declares a hip turn and its rear sight's point; the rest of its hold is the
/// default.
fn rifle() -> Vec<u8> {
    glb(&rifle_parts(
        json!({"hip_deg": [0.0, 2.0, 4.0], "sight": "rear_sight_point"}),
    ))
}

/// The colour of the plate on the cheek-weld rifle's receiver: orange, which nothing else in
/// the test's world is.
const PLATE: [f64; 3] = [1.0, 0.5, 0.05];

/// A rifle at a cheek weld: its hold puts the eye 2 cm behind the rear sight's point, so the
/// receiver's rear face is 6 cm from the eye (the default relief is 20 cm), and an orange
/// plate 40 x 16 mm stands 2 mm proud of that face, between 68 and 84 mm up (above the
/// stock's neck, whose top is 70 mm up): the near end of the receiver, 6 cm from the eye. The
/// rear sight is a post 6 mm across, as a real one is thin: the test rifle's block of a sight
/// would cover the whole rear face from an eye 2 cm behind it; the post covers the plate's
/// middle and leaves its two wings.
fn rifle_cheek() -> Vec<u8> {
    let mut parts = rifle_parts(json!({
        "hip_deg": [0.0, 2.0, 4.0],
        "sight": "rear_sight_point",
        "eye_relief_m": 0.02,
    }));
    parts.retain(|p| p.name != "rear_sight");
    parts.push(Part::cube(
        "rear_sight",
        [0.0, 0.075, 0.19],
        [0.006, 0.025, 0.006],
        GUN,
    ));
    parts.push(Part::cube(
        "rear_plate",
        [0.0, 0.068, 0.151],
        [0.04, 0.016, 0.002],
        PLATE,
    ));
    glb(&parts)
}

/// The rifle at a weld, its aperture sight as it is: the hold puts the eye 7 cm behind the
/// rear sight's point, and the rear sight is the test rifle's block of one, 40 mm under the
/// point and 15 mm over it. Aimed from there the block is within the near plane of the view
/// ([`gamecraft_render::held::sight_near_m`]: the relief and 2 cm), so the sight is drawn
/// around the view, not over it (`docs/design/held-weapon.md`, *An aperture sight*); at arm's
/// length the same block covers the middle of the view.
fn rifle_weld() -> Vec<u8> {
    glb(&rifle_parts(json!({
        "hip_deg": [0.0, 2.0, 4.0],
        "sight": "rear_sight_point",
        "eye_relief_m": 0.07,
    })))
}

/// The repository's example weapon (`examples/models/example-weapon.glb`: its rear sight a
/// block 30 x 40 x 20 mm whose top, `socket_sight`, is the sight point; its front sight a post
/// on the barrel's end) declaring a hold that names `socket_sight` and puts the eye `relief`
/// behind it: a real weld at 7 cm, arm's length at the default. Its file declares no hold, so
/// the declaration is written into the root node of a copy.
fn example_weapon(relief: f64) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/models/example-weapon.glb");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut doc: Value = serde_json::from_slice(&bytes[20..20 + json_len]).unwrap();
    doc["nodes"][0]["extras"] = json!({"gamecraft": {"hold": {
        "sight": "socket_sight", "eye_relief_m": relief
    }}});
    let bin = &bytes[20 + json_len + 8..];
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(bin)).unwrap()
}

/// The same rifle declaring how the view focuses with it in hand: at the hip, and through its
/// own sights, the view narrows to 0.5 of its field and the weapon's sway is 0.6 of itself.
fn rifle_focus() -> Vec<u8> {
    glb(&rifle_parts(json!({
        "hip_deg": [0.0, 2.0, 4.0],
        "sight": "rear_sight_point",
        "focus_zoom": 0.5,
        "focus_steady": 0.6,
    })))
}

/// A rifle that declares only the hip turn, so it is aimed on the default sight line, 70 mm
/// over its origin (`DEFAULT_SIGHT_M`): where the iron sights of most rifles meet the eye, so
/// its receiver (60 mm at the top) and its stock (50 mm) sit under that line and it has no rear
/// sight block: the line clears the model. Since the near plane of a view through the eyes is
/// 1 cm (2026-12-01) the receiver's rear face, 5 cm from the eye at the default relief, is
/// drawn under the middle of the view, where the 10 cm plane cut it; a model whose receiver
/// rises over the line declares its sight, as [`rifle`] does.
fn rifle_default() -> Vec<u8> {
    let mut parts = rifle_parts(json!({"hip_deg": [0.0, 2.0, 4.0]}));
    parts.retain(|p| p.name != "rear_sight" && p.name != "rear_sight_point");
    for p in &mut parts {
        match p.name {
            "receiver" => p.at = [0.0, -0.01, -0.1],
            "stock" => p.at = [0.0, 0.0, 0.205],
            _ => {}
        }
    }
    glb(&parts)
}

/// The clear radius of the test optics' lens, metres (the bore is 24 mm across).
const APERTURE_M: f64 = 0.012;

/// A red-dot optic: a tube of four walls 30 mm square whose axis is 34 mm above its clamp,
/// and in its front a window that declares the reticle. Looking through it from behind, the
/// window is the middle of the view.
fn optic() -> Vec<u8> {
    optic_of(LENS, None, &[("lens", [0.0, 0.034, -0.039], dot_of(None))])
}

/// The same optic with the nearly clear glass of a real red dot, and a dot of 2 degrees
/// across: through it the dot is seen against what is ahead.
fn optic_clear() -> Vec<u8> {
    optic_of(
        [0.55, 0.7, 0.85],
        Some((0.12, 60.0)),
        &[("lens", [0.0, 0.034, -0.039], dot_of(Some(60.0)))],
    )
}

/// The red-dot optic that declares its focus: through it the view does not zoom (a red dot
/// magnifies nothing) and the weapon is held to a quarter of its sway.
fn optic_focus() -> Vec<u8> {
    optic_of(
        LENS,
        None,
        &[(
            "lens",
            [0.0, 0.034, -0.039],
            json!({"shape": "dot", "radius_moa": 2, "aperture_m": APERTURE_M,
                   "focus_zoom": 1.0, "focus_steady": 0.25}),
        )],
    )
}

/// The clear optic as a telescopic sight: its lens magnifies 4x, the image of its reticle is
/// [`RETICLE_IMAGE`] and its eyepiece is 40 mm across (`docs/design/held-weapon.md`,
/// *Magnification*). Aimed through, the optic's own model is left out and the eyepiece is
/// drawn over the picture.
fn optic_scope() -> Vec<u8> {
    optic_of(
        [0.55, 0.7, 0.85],
        Some((0.12, 60.0)),
        &[(
            "lens",
            [0.0, 0.034, -0.039],
            json!({
                "shape": "dot", "radius_moa": 2, "aperture_m": APERTURE_M,
                "magnification": 4, "reticle_image": RETICLE_IMAGE, "eyepiece_diameter_m": 0.04,
            }),
        )],
    )
}

/// The telescopic sight with an eye relief of its own, 9 cm: the weapon it is mounted on is
/// aimed from there, not from its hold's relief.
fn optic_scope_relief() -> Vec<u8> {
    optic_of(
        [0.55, 0.7, 0.85],
        Some((0.12, 60.0)),
        &[(
            "lens",
            [0.0, 0.034, -0.039],
            json!({
                "shape": "dot", "radius_moa": 2, "aperture_m": APERTURE_M,
                "magnification": 4, "eyepiece_diameter_m": 0.04, "eye_relief_m": 0.09,
            }),
        )],
    )
}

/// The telescopic sight of the owner's example, 2.7x: the image of its reticle and a 40 mm
/// eyepiece, seen from the rifle's relief.
fn optic_scope_27() -> Vec<u8> {
    optic_of(
        [0.55, 0.7, 0.85],
        Some((0.12, 60.0)),
        &[(
            "lens",
            [0.0, 0.034, -0.039],
            json!({
                "shape": "dot", "radius_moa": 2, "aperture_m": APERTURE_M,
                "magnification": 2.7, "reticle_image": RETICLE_IMAGE, "eyepiece_diameter_m": 0.04,
            }),
        )],
    )
}

/// The path of the test's reticle image, as the scope's lens names it (inside `assets/`).
const RETICLE_IMAGE: &str = "ui/reticles/crosshair.png";

/// The test's reticle image: 64 x 64 pixels, a black cross two pixels wide whose crossing is
/// the image's centre (the corner the four middle pixels share), a gap of 16 pixels (of 64)
/// around it, transparent elsewhere, and a green marker of the four middle pixels: where the
/// marker lands is where the sight line is (a PNG with alpha).
fn reticle_image() -> Vec<u8> {
    let mut rgba = vec![0u8; 64 * 64 * 4];
    let mut paint = |x: usize, y: usize, rgb: [u8; 3]| {
        let i = (y * 64 + x) * 4;
        rgba[i..i + 3].copy_from_slice(&rgb);
        rgba[i + 3] = 255;
    };
    for k in 0..64 {
        if (24..40).contains(&k) {
            continue;
        }
        for arm in [31, 32] {
            paint(k, arm, [0, 0, 0]);
            paint(arm, k, [0, 0, 0]);
        }
    }
    for x in [31, 32] {
        for y in [31, 32] {
            paint(x, y, [0, 255, 0]);
        }
    }
    encode_png(&rgba, 64, 64).unwrap()
}

/// The optic of the red window whose only reticle cannot be drawn (an aperture out of
/// range): the host warns and measures no lens, so a weapon it is mounted on is aimed on its
/// own sight line.
fn optic_broken() -> Vec<u8> {
    optic_of(
        LENS,
        None,
        &[("lens", [0.0, 0.034, -0.039], json!({"aperture_m": 0.5}))],
    )
}

/// The optic of the red window with two reticles: the first in the file's order cannot be
/// drawn (a shape that is not known) and stands 26 mm over the tube's axis; the second is the
/// one on the axis. The lens is the second's.
fn optic_two() -> Vec<u8> {
    optic_of(
        LENS,
        None,
        &[
            (
                "lens_broken",
                [0.0, 0.06, -0.039],
                json!({"shape": "chevron", "aperture_m": APERTURE_M}),
            ),
            ("lens", [0.0, 0.034, -0.039], dot_of(None)),
        ],
    )
}

/// The reticle the test optics declare on the tube's axis: a dot of `radius_moa` (the default
/// when `None`) in a lens of [`APERTURE_M`].
fn dot_of(radius_moa: Option<f64>) -> Value {
    let mut reticle = json!({"shape": "dot", "radius_moa": 2, "aperture_m": APERTURE_M});
    if let Some(radius_moa) = radius_moa {
        reticle["radius_moa"] = json!(radius_moa);
    }
    reticle
}

/// The optic with a window of `glass`, blended with `blend` when given (the alpha of the
/// glass; else an opaque red window), and the empty nodes that declare a reticle, `reticles`
/// in the file's order: `(name, at, declaration)`.
fn optic_of(
    glass: [f64; 3],
    blend: Option<(f64, f64)>,
    reticles: &[(&'static str, [f64; 3], Value)],
) -> Vec<u8> {
    let (lo, hi, wall) = (0.019, 0.049, 0.002);
    let (left, right) = (-0.015, 0.013);
    let window = match blend {
        Some((alpha, _)) => Part::cube(
            "lens_glass",
            [0.0, lo + wall, -0.039],
            [0.026, 0.026, 0.002],
            glass,
        )
        .alpha(alpha),
        None => Part::cube(
            "lens_glass",
            [0.0, lo + wall, -0.039],
            [0.026, 0.026, 0.002],
            glass,
        ),
    };
    let mut parts = vec![
        Part::cube(
            "wall_top",
            [0.0, hi - wall, -0.004],
            [0.03, 0.002, 0.072],
            GUN,
        ),
        Part::cube("wall_bottom", [0.0, lo, -0.004], [0.03, 0.002, 0.072], GUN),
        Part::cube(
            "wall_left",
            [left, lo + wall, -0.004],
            [0.002, 0.026, 0.072],
            GUN,
        ),
        Part::cube(
            "wall_right",
            [right, lo + wall, -0.004],
            [0.002, 0.026, 0.072],
            GUN,
        ),
    ];
    // The lens nodes have their origin where their reticle is seen, and declare it; the
    // window's glass is a node of its own after them.
    parts.extend(
        reticles
            .iter()
            .map(|(name, at, declared)| {
                Part::empty(name, *at).extras(json!({"gamecraft": {"reticle": declared}}))
            })
            .chain([window]),
    );
    glb(&parts)
}

/// The 36 corners of a box standing on the origin, 1 m on each side and centred on x and z.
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
        p[2] -= 0.5;
    });
    out
}

/// The GLB of the parts: one mesh and one material per cube (its POSITION data only), the
/// empty nodes as they are, with each node's `extras`.
fn glb(parts: &[Part]) -> Vec<u8> {
    let corners = cube();
    let mut bin: Vec<u8> = Vec::new();
    for p in &corners {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let count = corners.len();
    let mut materials = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for p in parts {
        let mut node = serde_json::json!({"name": p.name, "translation": p.at});
        if let (Some(size), Some(color)) = (p.size, p.color) {
            node["scale"] = serde_json::json!(size);
            let material = materials.len();
            let mut entry = serde_json::json!({
                "name": format!("m{material}"),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [color[0], color[1], color[2], 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.9,
                },
            });
            if let Some(alpha) = p.alpha {
                entry["alphaMode"] = serde_json::json!("BLEND");
                entry["pbrMetallicRoughness"]["baseColorFactor"][3] = serde_json::json!(alpha);
            }
            materials.push(entry);
            meshes.push(serde_json::json!({"primitives": [{
                "attributes": {"POSITION": 0}, "material": material}]}));
            node["mesh"] = serde_json::json!(meshes.len() - 1);
        }
        if let Some(extras) = &p.extras {
            node["extras"] = extras.clone();
        }
        nodes.push(node);
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3",
                       "min": [-0.5, 0.0, -0.5], "max": [0.5, 1.0, 0.5]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A model's path inside a pack and the bytes of its file.
type ModelFile = (&'static str, fn() -> Vec<u8>);

/// The files of the models.
const FILES: [ModelFile; 12] = [
    ("models/soldier.glb", soldier),
    ("models/rifle.glb", rifle),
    ("models/rifle_default.glb", rifle_default),
    ("models/rifle_cheek.glb", rifle_cheek),
    ("models/rifle_weld.glb", rifle_weld),
    ("models/rifle_focus.glb", rifle_focus),
    ("models/optic.glb", optic),
    ("models/optic_clear.glb", optic_clear),
    ("models/optic_focus.glb", optic_focus),
    ("models/optic_scope.glb", optic_scope),
    ("models/optic_scope_relief.glb", optic_scope_relief),
    ("models/optic_scope_27.glb", optic_scope_27),
];

/// The optics with a reticle the reader of the reticles refuses: what the host measures of
/// them comes with that one warning.
const REFUSED: [ModelFile; 2] = [
    ("models/optic_broken.glb", optic_broken),
    ("models/optic_two.glb", optic_two),
];

/// What the host measures in the models: their sockets, and what the rifles and the optics
/// declare for the first person.
fn measure() -> (BTreeMap<String, BTreeMap<String, Socket>>, HeldModels) {
    let mut sockets = BTreeMap::new();
    let mut held = HeldModels::new();
    for (path, bytes) in FILES {
        let summary = gamecraft_project::inspect(&bytes(), &|_: &str| None).unwrap();
        assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
        sockets.insert(path.to_string(), summary.sockets.clone());
        if !summary.held.is_empty() {
            held.insert(path.to_string(), summary.held);
        }
    }
    // The optics with a refused reticle: the reader's sentence is the only thing wrong with
    // them.
    for (path, bytes) in REFUSED {
        let summary = gamecraft_project::inspect(&bytes(), &|_: &str| None).unwrap();
        let warnings = summary.warnings();
        assert_eq!(warnings.len(), 1, "{path}: {warnings:?}");
        assert!(
            warnings[0].contains("no reticle is drawn on this node"),
            "{path}: {warnings:?}"
        );
        if !summary.held.is_empty() {
            held.insert(path.to_string(), summary.held);
        }
    }
    let rifle = held.get("models/rifle.glb").unwrap();
    // Measured through f32, as the file stores it.
    assert!(close(rifle.hold().sight_m, [0.0, 0.10, 0.19], 1e-6));
    let lens = held.get("models/optic.glb").unwrap().lens_m.unwrap();
    assert!(close(lens, [0.0, 0.034, -0.039], 1e-6));
    // The same lens in the clear optic, and one reticle declared on each of the two, at the
    // lens's centre: what the reader of the reticles and the reader of the hold agree on.
    for path in ["models/optic.glb", "models/optic_clear.glb"] {
        let summary = gamecraft_project::inspect(
            &FILES.iter().find(|f| f.0 == path).unwrap().1(),
            &|_: &str| None,
        )
        .unwrap();
        assert_eq!(summary.reticles.len(), 1, "{path}");
        assert!(
            close(summary.reticles[0].centre(), [0.0, 0.034, -0.039], 1e-6),
            "{path}: {:?}",
            summary.reticles[0].centre()
        );
    }
    (sockets, held)
}

/// Which rifle a character carries, and whether the optic is on it.
#[derive(Clone, Copy, PartialEq)]
enum Weapon {
    None,
    /// The rifle that declares its sight point.
    Rifle {
        optic: bool,
    },
    /// The rifle with the optic of nearly clear glass, on the default sight line of the
    /// optic's lens: the dot of its reticle is seen against what is ahead.
    RifleClearOptic,
    /// The rifle on the default sight line, its receiver under it.
    DefaultSight,
    /// The rifle at a weld of 7 cm, its rear sight the block of the test rifle.
    RifleWeld,
    /// The repository's example weapon at a weld of 7 cm behind `socket_sight`, or at the
    /// default relief (`weld` false).
    Example {
        weld: bool,
    },
    /// The rifle at a cheek weld: its rear sight 2 cm from the eye, its receiver's rear
    /// face 6 cm from it, with the orange plate on that face.
    CheekWeld,
    /// That rifle with the optic whose only reticle cannot be drawn: no lens, so it is
    /// aimed on the default sight line all the same, the optic standing over the middle.
    RifleBrokenOptic,
    /// That rifle with the optic of two reticles, the first of which cannot be drawn: the
    /// lens is the second's, on the tube's axis.
    RifleTwoReticles,
    /// The rifle that declares its focus, with the optic that declares its own or without
    /// one.
    RifleFocus {
        optic: bool,
    },
    /// The rifle with the telescopic sight: 4x, the image of its reticle, a 40 mm eyepiece.
    RifleScope,
    /// The rifle with the telescopic sight that declares its own eye relief.
    RifleScopeRelief,
    /// The rifle with the 2.7x telescopic sight.
    RifleScope27,
}

/// A world with one character at the origin carrying `weapon`, and the ground it stands on.
fn world(weapon: Weapon) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    let (sockets, held) = measure();
    let (sockets, held) = match weapon {
        Weapon::Example { weld } => {
            let bytes = example_weapon(if weld { 0.07 } else { 0.2 });
            let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
            let mut sockets = sockets;
            let mut held = held;
            sockets.insert("models/example-weapon.glb".into(), summary.sockets.clone());
            assert!(summary.held.hold.is_some(), "the copy declares a hold");
            held.insert("models/example-weapon.glb".into(), summary.held);
            (sockets, held)
        }
        _ => (sockets, held),
    };
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    let (asset, optic) = match weapon {
        Weapon::None => ("models/soldier.glb", None),
        Weapon::Rifle { optic } => ("models/rifle.glb", optic.then_some("models/optic.glb")),
        Weapon::RifleClearOptic => ("models/rifle.glb", Some("models/optic_clear.glb")),
        Weapon::DefaultSight => ("models/rifle_default.glb", None),
        Weapon::RifleWeld => ("models/rifle_weld.glb", None),
        Weapon::Example { .. } => ("models/example-weapon.glb", None),
        Weapon::CheekWeld => ("models/rifle_cheek.glb", None),
        Weapon::RifleBrokenOptic => ("models/rifle_default.glb", Some("models/optic_broken.glb")),
        Weapon::RifleTwoReticles => ("models/rifle_default.glb", Some("models/optic_two.glb")),
        Weapon::RifleFocus { optic } => (
            "models/rifle_focus.glb",
            optic.then_some("models/optic_focus.glb"),
        ),
        Weapon::RifleScope => ("models/rifle.glb", Some("models/optic_scope.glb")),
        Weapon::RifleScopeRelief => ("models/rifle.glb", Some("models/optic_scope_relief.glb")),
        Weapon::RifleScope27 => ("models/rifle.glb", Some("models/optic_scope_27.glb")),
    };
    let model = Model {
        attachments: if weapon == Weapon::None {
            Vec::new()
        } else {
            vec![Attachment {
                attachments: match optic {
                    Some(optic) => vec![Attachment::new("rail_top", optic)],
                    None => Vec::new(),
                },
                ..Attachment::new("rifle", asset)
            }]
        },
        ..Model::of("models/soldier.glb")
    };
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(gamecraft_world::Character {
                    eye_height_m: 1.65,
                    ..Default::default()
                }),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// The view through the character's eyes, level, aimed or not.
fn camera(aiming: bool) -> Camera {
    Camera {
        position: [0.0, 1.65, 0.0],
        target: [0.0, 1.65, -10.0],
        fov_y_deg: if aiming {
            fov_deg(70.0, AIM_FOV_SHARE)
        } else {
            70.0
        },
    }
}

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

fn shoot(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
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

/// The colour of the pixel at (`x`, `y`), 0 to 1.
fn pixel(p: &Picture, x: u32, y: u32) -> [f64; 3] {
    let i = ((y * p.width + x) * 4) as usize;
    [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(|v| f64::from(v) / 255.0)
}

fn close(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// How many pixels of a rectangle differ from the other picture by more than a twentieth.
fn changed(a: &Picture, b: &Picture, x0: u32, y0: u32, x1: u32, y1: u32) -> u32 {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if !close(pixel(a, x, y), pixel(b, x, y), 0.05) {
                n += 1;
            }
        }
    }
    n
}

/// Shows the world of `weapon` through its character's eyes, held as `held` says, with a
/// view aimed or not, after the renderer followed that character.
fn show(r: &mut WorldRenderer, weapon: Weapon, held: Option<Held>, aiming: bool) -> Picture {
    let (world, hf) = world(weapon);
    let walker = world.entities().next().unwrap().id;
    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.sync(&world, Some(&hf));
    r.set_held(held);
    shoot(r, camera(aiming))
}

#[test]
fn a_first_person_picture_holds_the_rifle_at_the_hip_and_aims_it() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    // The view without a weapon: what the picture shows where nothing is held.
    let free = show(&mut r, Weapon::None, None, false);
    save("render-held-free.png", &free);

    // The rifle with the optic on it, at the hip: the middle of the view is as it was, and
    // the weapon is lower right (its receiver about 0.3 m ahead of the eye).
    let hip = show(
        &mut r,
        Weapon::Rifle { optic: true },
        Some(Held::HIP),
        false,
    );
    save("render-held-hip.png", &hip);
    assert!(
        close(pixel(&hip, cx, cy), pixel(&free, cx, cy), 0.02),
        "the middle of the view is free at the hip: {:?} against {:?}",
        pixel(&hip, cx, cy),
        pixel(&free, cx, cy)
    );
    let lower_right = changed(&hip, &free, cx, cy, WIDTH, HEIGHT);
    assert!(lower_right > 3000, "the weapon is drawn: {lower_right}");
    let upper_left = changed(&hip, &free, 0, 0, cx, cy);
    assert!(upper_left == 0, "nothing of it upper left: {upper_left}");

    // Aimed: the lens of the optic is on the eye's line, so the middle of the view is the
    // lens; the hip is empty again.
    let aimed = show(
        &mut r,
        Weapon::Rifle { optic: true },
        Some(Held::settled(true)),
        true,
    );
    save("render-held-aim.png", &aimed);
    let centre = pixel(&aimed, cx, cy);
    assert!(
        centre[0] > centre[1] + 0.2 && centre[0] > centre[2] + 0.2,
        "the middle of the view is the red lens: {centre:?}"
    );
    assert!(
        close(pixel(&aimed, 440, 306), pixel(&free, 440, 306), 0.02),
        "the weapon left the hip: {:?}",
        pixel(&aimed, 440, 306)
    );
    // The window fills the tube's opening around the middle: red 14 pixels out on every
    // side, and the tube's walls (not red) 20 pixels out.
    let red = |p: &Picture, x: u32, y: u32| {
        let c = pixel(p, x, y);
        c[0] > c[1] + 0.2 && c[0] > c[2] + 0.2
    };
    for (x, y) in [(cx - 14, cy), (cx + 14, cy), (cx, cy - 14), (cx, cy + 14)] {
        assert!(
            red(&aimed, x, y),
            "the window at {x}, {y}: {:?}",
            pixel(&aimed, x, y)
        );
    }
    for (x, y) in [(cx - 20, cy), (cx + 20, cy), (cx, cy - 22), (cx, cy + 22)] {
        assert!(
            !red(&aimed, x, y),
            "the tube's wall at {x}, {y}: {:?}",
            pixel(&aimed, x, y)
        );
    }

    // A lag, as of a turn to the left: the lens hangs 4 degrees to the right, about 21
    // pixels, and the left of the view is clear of it.
    let lagged = show(
        &mut r,
        Weapon::Rifle { optic: true },
        Some(Held {
            lag_deg: [0.0, -4.0],
            ..Held::settled(true)
        }),
        true,
    );
    save("render-held-lag.png", &lagged);
    assert!(
        red(&lagged, cx + 20, cy),
        "the window hangs to the right: {:?}",
        pixel(&lagged, cx + 20, cy)
    );
    assert!(
        !red(&lagged, cx - 12, cy),
        "and off the left: {:?}",
        pixel(&lagged, cx - 12, cy)
    );

    // Without the optic, the rifle's declared sight point is on the eye's line: the rear
    // sight, which stands 15 mm under it, fills the lower middle of the view.
    let irons = show(
        &mut r,
        Weapon::Rifle { optic: false },
        Some(Held::settled(true)),
        true,
    );
    save("render-held-aim-irons.png", &irons);
    let under = pixel(&irons, cx, cy + 6);
    assert!(
        under[2] < under[0] + 0.03 && under[0] < 0.7,
        "the rear sight is grey, under the middle: {under:?}"
    );
    assert!(
        changed(&irons, &free, cx - 10, cy + 1, cx + 10, cy + 40) > 500,
        "the sight stands under the middle of the view"
    );
    assert!(
        close(pixel(&irons, 440, 306), pixel(&free, 440, 306), 0.02),
        "the weapon left the hip"
    );

    // A rifle that declares no sight point is aimed on the default line, 70 mm up: its
    // barrel's top then shows just under the middle of the view, and nothing over it. With
    // the near plane at 1 cm the receiver's rear face (5 cm from the eye) is drawn from 11
    // degrees under the middle down, where the 10 cm plane cut it.
    let default = show(
        &mut r,
        Weapon::DefaultSight,
        Some(Held::settled(true)),
        true,
    );
    save("render-held-aim-default.png", &default);
    assert!(
        changed(&default, &free, cx - 8, cy + 1, cx + 8, cy + 16) > 40,
        "the barrel is under the middle of the view"
    );
    assert!(
        changed(&default, &free, cx - 8, cy - 20, cx + 8, cy - 1) == 0,
        "nothing over the middle"
    );
    // The receiver's rear face, 5 cm from the eye, its top 10 mm under the line: drawn, grey,
    // where the 10 cm plane cut it (the lower middle of the view, 11 degrees down).
    let rear = pixel(&default, cx, cy + 70);
    assert!(
        rear[2] < rear[0] + 0.03 && (rear[0] - rear[1]).abs() < 0.03 && rear[0] < 0.7,
        "the receiver's rear face under the middle: {rear:?}"
    );
}

/// A solid wall across the view with its face `face_m` in front of the character's eyes: 4 m
/// wide, 3 m tall and 10 cm thick, the colour of sand.
fn wall(face_m: f64) -> EntityDraft {
    EntityDraft {
        name: "Wall".into(),
        position: [0.0, 0.0, -(face_m + 0.05)],
        components: vec![Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [4.0, 3.0, 0.1],
            color: [0.78, 0.7, 0.55],
            solid: true,
            ..Shape::default()
        })],
        ..EntityDraft::default()
    }
}

/// The world of `weapon` with a wall across the view, its face `face_m` in front of the eyes.
fn walled(weapon: Weapon, face_m: f64) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = world(weapon);
    world.add_entity(wall(face_m)).unwrap();
    (world, hf)
}

/// A cast against the box between `lo` and `hi`, as the window's is against a solid: how far
/// along the ray from `from` the box is entered, `None` when the ray misses it or the box is
/// beyond `reach`.
fn box_cast(lo: [f64; 3], hi: [f64; 3]) -> impl Fn(DVec3, DVec3, f64) -> Option<f64> {
    move |from, dir, reach| {
        let mut near: f64 = 0.0;
        let mut far = reach;
        for a in 0..3 {
            let (o, d) = (from[a], dir[a]);
            if d.abs() < 1e-12 {
                if o < lo[a] || o > hi[a] {
                    return None;
                }
            } else {
                let (t1, t2) = ((lo[a] - o) / d, (hi[a] - o) / d);
                near = near.max(t1.min(t2));
                far = far.min(t1.max(t2));
            }
        }
        (far >= near).then_some(near)
    }
}

fn nothing(_: DVec3, _: DVec3, _: f64) -> Option<f64> {
    None
}

/// Whether a pixel is the grey of the test's weapon, its sunlit top as well as its shaded
/// side: neutral (the ground is green, the sky blue, the wall sand), darker than the pale
/// grey-blue of a cloud's edge and the white of a cloud, lighter than the black of a bore.
fn is_gun(c: [f64; 3]) -> bool {
    let lo = c.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = c.iter().copied().fold(0.0_f64, f64::max);
    hi - lo < 0.04 && (0.08..0.65).contains(&c[1])
}

/// How many pixels of a rectangle are the weapon's: what is drawn of it there, its shadow
/// on what is behind it left out.
fn gun_pixels(p: &Picture, x0: u32, y0: u32, x1: u32, y1: u32) -> u32 {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if is_gun(pixel(p, x, y)) {
                n += 1;
            }
        }
    }
    n
}

/// What a picture aimed at the scope's field draws of the held rifle where it stood before
/// 2026-12-08: under the sight line (its receiver, from 16 pixels below the middle at its
/// muzzle end and 56 at its rear face to the eyepiece's edge, 100 pixels out) and over it
/// (its rear sight's block, 12 to 70 pixels up, 29 to each side). Not the whole eyepiece:
/// the soft edge of the reticle's arms over the pale sky is a neutral grey too, on the
/// middle rows alone.
fn gun_stood(p: &Picture) -> u32 {
    let (cx, cy) = (p.width / 2, p.height / 2);
    gun_pixels(p, cx - 100, cy + 36, cx + 100, cy + 110)
        + gun_pixels(p, cx - 52, cy - 70, cx + 52, cy - 12)
}

/// A wall 0.4 m in front of the eyes: the rifle at the hip would go into it with its barrel
/// and the front of its receiver, and the wall's face cuts it there. The window casts a ray
/// from the eye along the weapon and draws the weapon back and turns it up about its origin,
/// smoothly over some twenty frames, until its muzzle is its clearance in front of the wall:
/// the whole weapon is in front of the wall's face, rising from the right of the view into
/// its upper half, the left of the view free of it. The muzzle in the world is where the
/// renderer says it is. Writes `out/render-held-wall-*.png`.
#[test]
fn a_wall_in_front_of_the_muzzle_keeps_the_weapon_in_front_of_it() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    let face_m = 0.4;
    let (world, hf) = walled(Weapon::Rifle { optic: true }, face_m);
    let walker = world.entities().next().unwrap().id;
    let carried = gamecraft_render::held::carried(&world, world.entity(walker).unwrap())
        .expect("a weapon is carried");
    let sight = gamecraft_world::held::Hold {
        sight_m: carried.sight_m,
        ..carried.hold
    };
    let camera = camera(false);
    let eye = DVec3::from_array(camera.position);
    let forward = DVec3::from_array(camera.target) - eye;
    let cast = box_cast([-2.0, 0.0, -(face_m + 0.1)], [2.0, 3.0, -face_m]);
    // The same cast in the open meets nothing; against the wall, the weapon is drawn back
    // and raised.
    let open = target(eye, forward, &Held::HIP, &sight, carried.muzzle_m, &nothing);
    assert_eq!(open, gamecraft_render::obstruct::Ahead::OPEN);
    let ahead = target(eye, forward, &Held::HIP, &sight, carried.muzzle_m, &cast);
    assert!(ahead.is_met(0.0), "{ahead:?}");
    assert!(
        ahead.target.back_m > 0.1 && ahead.target.back_m < 0.3,
        "{ahead:?}"
    );
    assert!(
        ahead.target.raise_deg > 30.0 && ahead.target.raise_deg < 60.0,
        "{ahead:?}"
    );
    // The window's frames, at sixty a second: on its way over a few frames, then there.
    let mut state = Obstruction::OPEN;
    let mut held = Held::HIP;
    let mut frames = 0;
    while frames < 300 {
        frames += 1;
        held.obstruct = state.follow(ahead.target, f64::from(frames) / 60.0);
        if (held.obstruct.raise_deg - ahead.target.raise_deg).abs() < 0.05
            && (held.obstruct.back_m - ahead.target.back_m).abs() < 1e-4
        {
            break;
        }
    }
    assert!(
        frames > 3 && frames < 90,
        "smoothly, in a few frames: {frames}"
    );

    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.sync(&world, Some(&hf));
    r.set_held(None);
    let free = shoot(&mut r, camera);
    save("render-held-wall-free.png", &free);
    // At the hip as held: the weapon goes into the wall, its muzzle 0.3 m behind the face,
    // and the face cuts it: the upper half of the view is the wall alone.
    r.set_held(Some(Held::HIP));
    let poked = shoot(&mut r, camera);
    save("render-held-wall-poked.png", &poked);
    let muzzle = r.held_muzzle().expect("a muzzle was placed");
    assert!(muzzle[2] < -(face_m + 0.25), "{muzzle:?}");
    assert!(
        changed(&poked, &free, 0, 0, WIDTH, cy) == 0,
        "cut by the wall's face"
    );
    assert!(
        changed(&poked, &free, cx, cy, WIDTH, HEIGHT) > 3000,
        "drawn in the lower right"
    );
    // Kept out of it: the muzzle its clearance in front of the face, the weapon rising
    // through the right of the view into its upper half (its shadow alone reaches the left
    // half), the view not filled.
    r.set_held(Some(held));
    let kept = shoot(&mut r, camera);
    save("render-held-wall-raised.png", &kept);
    let muzzle = r.held_muzzle().expect("a muzzle was placed");
    let clearance = gamecraft_render::obstruct::CLEARANCE_M;
    assert!(muzzle[2] >= -face_m + clearance - 1e-3, "{muzzle:?}");
    assert!(muzzle[2] <= -face_m + clearance + 0.02, "{muzzle:?}");
    assert_eq!(
        gun_pixels(&kept, 0, 0, cx, HEIGHT),
        0,
        "the left is free of the weapon"
    );
    assert!(
        changed(&kept, &free, cx, 0, WIDTH, cy) > 200,
        "raised into the upper right"
    );
    let drawn = changed(&kept, &free, 0, 0, WIDTH, HEIGHT);
    assert!(
        drawn * 5 < WIDTH * HEIGHT * 2,
        "the view is not filled by the weapon and its shadow: {drawn} of {}",
        WIDTH * HEIGHT
    );
    assert!(
        gun_pixels(&kept, 0, 0, WIDTH, HEIGHT) * 4 < WIDTH * HEIGHT,
        "the weapon covers under a quarter of the view: {}",
        gun_pixels(&kept, 0, 0, WIDTH, HEIGHT)
    );
}

/// The test rifle with a magazine 20 cm long hanging under its receiver, as a rifle's does:
/// lying with the weapon 20 cm under the eye, it goes under the ground.
fn rifle_magazine() -> Vec<u8> {
    let mut parts = rifle_parts(json!({"hip_deg": [0.0, 2.0, 4.0], "sight": "rear_sight_point"}));
    parts.push(Part::cube(
        "magazine",
        [0.0, -0.15, -0.03],
        [0.03, 0.2, 0.06],
        GUN,
    ));
    glb(&parts)
}

/// Through the eyes of a body lying on flat ground, 0.33 m up on its elbows, looking level:
/// with the weapon at the height a standing body carries it, 20 cm under the eye, its
/// magazine is under the ground, below the view, and only the top of the receiver and the
/// optic are seen; resting at the height of its sight (as a lying body holds it), the optic
/// stands on the horizon line of the ground and the receiver and the magazine under it are
/// whole in the picture. Writes `out/render-held-prone-*.png`.
#[test]
fn lying_the_weapon_rests_over_the_ground_and_is_whole_in_the_picture() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    let extra: [ModelFile; 1] = [("models/rifle_magazine.glb", rifle_magazine)];
    for (path, bytes) in FILES.iter().chain(&extra) {
        r.provide_asset(path, bytes());
    }
    // Measured as the host measures them, the rifle with the magazine included.
    let mut sockets = BTreeMap::new();
    let mut held = HeldModels::new();
    for (path, bytes) in FILES.iter().chain(&extra) {
        let summary = gamecraft_project::inspect(&bytes(), &|_: &str| None).unwrap();
        assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
        sockets.insert(path.to_string(), summary.sockets.clone());
        if !summary.held.is_empty() {
            held.insert(path.to_string(), summary.held);
        }
    }
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(gamecraft_world::Character {
                    eye_height_m: 1.65,
                    ..Default::default()
                }),
                Component::Model(Model {
                    attachments: vec![Attachment {
                        attachments: vec![Attachment::new("rail_top", "models/optic.glb")],
                        ..Attachment::new("rifle", "models/rifle_magazine.glb")
                    }],
                    ..Model::of("models/soldier.glb")
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let walker = world.entities().next().unwrap().id;
    let carried = gamecraft_render::held::carried(&world, world.entity(walker).unwrap())
        .expect("a weapon is carried");
    let sight = gamecraft_world::held::Hold {
        sight_m: carried.sight_m,
        ..carried.hold
    };
    // On the elbows, looking level: the horizon line of the flat ground is the middle row.
    let eye = DVec3::new(0.0, 0.33, 0.0);
    let forward = DVec3::new(0.0, 0.0, -10.0);
    let camera = Camera {
        position: eye.to_array(),
        target: (eye + forward).to_array(),
        fov_y_deg: 70.0,
    };
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    // A point of the weapon, in its own axes, on the picture: where the camera shows it.
    let shown = |held: Held, at: [f64; 3]| {
        let root = gamecraft_render::held::root_frame(eye, forward, held, &sight).unwrap();
        camera.project(
            root.transform_point3(DVec3::from_array(at)).to_array(),
            aspect,
        )
    };
    let lens = [0.0, 0.117, -0.081];
    let magazine = [0.0, -0.14, -0.03];
    // Carried 20 cm under the eye, the magazine's lower half is under the ground.
    let root = gamecraft_render::held::root_frame(eye, forward, Held::HIP, &sight).unwrap();
    let under = root.transform_point3(DVec3::from_array(magazine));
    assert!(under.y < 0.0, "{under}");
    // Resting at the height of its sight (the optic's lens): the lens is on the horizon line
    // of the ground, the top of the optic over it, the receiver and the magazine under it
    // and over the ground, all in the picture.
    let lie = Held::HIP.lying(1.0);
    let [lx, ly] = shown(lie, lens).expect("the lens is in the picture");
    assert!(lx.abs() < 0.9 && ly.abs() < 0.03, "the lens at {lx}, {ly}");
    let [_, top] = shown(lie, [0.0, 0.132, -0.042]).expect("the optic is in the picture");
    assert!(
        top > 0.05,
        "the top of the optic over the horizon line: {top}"
    );
    let root = gamecraft_render::held::root_frame(eye, forward, lie, &sight).unwrap();
    let over = root.transform_point3(DVec3::from_array(magazine));
    assert!(over.y > 0.05, "{over}");
    for at in [
        [0.0, 0.087, -0.35],
        [0.0, 0.017, -0.35],
        [0.0, 0.132, -0.042],
    ] {
        let [x, y] = shown(lie, at).expect("in the picture");
        assert!(x.abs() < 0.98 && y.abs() < 0.98, "{at:?} at {x}, {y}");
    }

    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.sync(&world, Some(&hf));
    r.set_held(None);
    let free = shoot(&mut r, camera);
    save("render-held-prone-free.png", &free);
    r.set_held(Some(Held::HIP));
    let sunk = shoot(&mut r, camera);
    save("render-held-prone-sunk.png", &sunk);
    r.set_held(Some(lie));
    let resting = shoot(&mut r, camera);
    save("render-held-prone-resting.png", &resting);

    // The pixel a point of the weapon is seen at.
    let pixel_at = |p: &Picture, at: Option<[f64; 2]>| {
        let [x, y] = at.expect("in the picture");
        let column = ((x + 1.0) * 0.5 * f64::from(WIDTH)).round();
        let row = ((1.0 - y) * 0.5 * f64::from(HEIGHT)).round();
        pixel(
            p,
            column.clamp(0.0, f64::from(WIDTH - 1)) as u32,
            row.clamp(0.0, f64::from(HEIGHT - 1)) as u32,
        )
    };
    // Under the ground in the standing hold, the magazine is not in the picture: it is below
    // the view's lower edge (and under the ground where it would be seen).
    assert!(
        shown(Held::HIP, magazine).is_none_or(|[x, y]| x.abs() > 1.0 || y < -1.0),
        "{:?}",
        shown(Held::HIP, magazine)
    );
    // Resting: the same part of the magazine is drawn, dark, and so is the receiver's front
    // and the optic.
    for at in [magazine, [0.0, 0.087, -0.35], [0.0, 0.132, -0.042]] {
        let c = pixel_at(&resting, shown(lie, at));
        assert!(is_gun(c), "{at:?}: {c:?}");
        assert!(
            !close(c, pixel_at(&free, shown(lie, at)), 0.05),
            "{at:?}: {c:?}"
        );
    }
    // The optic stands over the horizon line: something of the weapon is drawn in the upper
    // half, on the right; the left is free of it (its shadow may reach it).
    assert!(
        gun_pixels(&resting, WIDTH / 2, 0, WIDTH, HEIGHT / 2) > 40,
        "over the horizon"
    );
    assert_eq!(
        gun_pixels(&resting, 0, 0, WIDTH / 2, HEIGHT),
        0,
        "the left is free"
    );
}

/// The red pixels of a picture and where their centre lies: `None` when there is none. The
/// dot of a reticle is red by a wide margin (its colour at 0.8 over what is behind it);
/// nothing else in the test's world is.
fn red_pixels(p: &Picture) -> Option<(f64, f64, u32)> {
    let (mut n, mut sx, mut sy) = (0u32, 0f64, 0f64);
    for y in 0..p.height {
        for x in 0..p.width {
            let c = pixel(p, x, y);
            if c[0] > c[1] + 0.2 && c[0] > c[2] + 0.2 {
                n += 1;
                sx += f64::from(x);
                sy += f64::from(y);
            }
        }
    }
    (n > 0).then(|| (sx / f64::from(n), sy / f64::from(n), n))
}

/// The dot of the held optic is where the weapon is held, not where the body would carry
/// it. Aimed, it is a red disc on the middle of the view (the sight's line through the clear
/// glass) and nothing else is red. A lag of 4 degrees to the right swings the weapon about
/// the eye: the eye stays behind the lens and the dot goes with the sight, 21 pixels right
/// of the middle (the eye relief, 0.2 m, over 4 degrees), and the middle of the view is
/// clear of it. At the hip the eye is far out of the lens: no dot anywhere.
#[test]
fn the_dot_of_the_held_optic_is_on_the_sights_line_of_the_held_weapon() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    let red = |p: &Picture, x: u32, y: u32| {
        let c = pixel(p, x, y);
        c[0] > c[1] + 0.2 && c[0] > c[2] + 0.2
    };

    let aimed = show(
        &mut r,
        Weapon::RifleClearOptic,
        Some(Held::settled(true)),
        true,
    );
    save("render-held-aim-dot.png", &aimed);
    assert!(
        red(&aimed, cx, cy),
        "the dot is on the middle of the view: {:?}",
        pixel(&aimed, cx, cy)
    );
    // A disc 2 degrees across is 10.5 pixels wide aimed (61.6 degrees over 360 lines): the
    // dot is the only red there is.
    let (_, _, around) = red_pixels(&aimed).expect("the dot is red");
    assert!(
        (40..=200).contains(&around),
        "the dot and nothing else is red: {around} pixels"
    );
    for (x, y) in [(cx - 9, cy), (cx + 9, cy), (cx, cy - 9), (cx, cy + 9)] {
        assert!(
            !red(&aimed, x, y),
            "the glass 9 pixels from the middle, at {x}, {y}: {:?}",
            pixel(&aimed, x, y)
        );
    }

    let lagged = show(
        &mut r,
        Weapon::RifleClearOptic,
        Some(Held {
            lag_deg: [0.0, -4.0],
            ..Held::settled(true)
        }),
        true,
    );
    save("render-held-lag-dot.png", &lagged);
    let (x, y, n) = red_pixels(&lagged).expect("the dot goes with the lens it is seen through");
    assert!(
        (x - f64::from(cx) - 21.0).abs() <= 3.0 && (y - f64::from(cy)).abs() <= 3.0,
        "the dot hangs to the right with the lens: ({x}, {y}) around ({cx}, {cy} + 21), {n} pixels"
    );
    assert!(
        !red(&lagged, cx, cy),
        "the middle of the view is clear of it: {:?}",
        pixel(&lagged, cx, cy)
    );

    let hip = show(&mut r, Weapon::RifleClearOptic, Some(Held::HIP), false);
    save("render-held-hip-dot.png", &hip);
    assert!(
        red_pixels(&hip).is_none(),
        "no dot at the hip: {:?}",
        red_pixels(&hip)
    );
}

/// The pixels of `p` that are the orange of the cheek-weld rifle's plate (its colour over
/// what is lit: red over green over blue by a wide margin).
fn orange_pixels(p: &Picture) -> usize {
    (0..p.height)
        .flat_map(|y| (0..p.width).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let c = pixel(p, x, y);
            c[0] > 0.25 && c[0] - c[1] > 0.12 && c[1] - c[2] > 0.12
        })
        .count()
}

/// A rifle at a cheek weld, aimed: its receiver's rear face is 6 cm from the eye, and the
/// orange plate on it is drawn: the near end of the weapon is whole. Until 2026-12-01 the near
/// plane of a view through the eyes was 10 cm (`camera.rs`), which cut everything nearer, so
/// the plate and the receiver's rear were not drawn; VisionCraft's depth buffer is reversed-Z
/// since v0.2.4 and the near plane is 1 cm (`docs/decisions.md`, 2026-12-01), and this is the
/// picture that turned: `render-held-cheek-weld.png`.
#[test]
fn a_rifle_at_a_cheek_weld_is_drawn_to_its_rear_face() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    // Where the hold puts the plate: the eye at the origin looking along -Z.
    let (world, _) = world(Weapon::CheekWeld);
    let walker = world.entities().next().unwrap();
    let carried = gamecraft_render::held::carried(&world, walker).expect("a weapon is carried");
    assert_eq!(carried.hold.eye_relief_m, 0.02, "{:?}", carried.hold);
    let root = gamecraft_render::held::root_frame(
        gamecraft_math::DVec3::ZERO,
        gamecraft_math::DVec3::NEG_Z,
        Held::settled(true),
        &carried.hold,
    )
    .expect("finite numbers");
    // The plate's centre (the rear face 6 cm from the eye, 2 mm proud): 5.9 cm in the view,
    // 2.4 cm under the sight's line.
    let plate = root.transform_point3(gamecraft_math::DVec3::new(0.0, 0.076, 0.151));
    assert!(
        (plate.z + 0.059).abs() < 1e-6 && (plate.y + 0.024).abs() < 1e-6,
        "the plate's centre in the view's axes: {plate:?}"
    );

    // Nothing is orange without the weapon: the count below sees the plate and nothing else.
    let free = show(&mut r, Weapon::None, None, true);
    assert_eq!(
        orange_pixels(&free),
        0,
        "something is orange without a weapon"
    );
    let weld = show(&mut r, Weapon::CheekWeld, Some(Held::settled(true)), true);
    save("render-held-cheek-weld.png", &weld);
    let orange = orange_pixels(&weld);
    // The plate's centre, 2.4 cm under the sight's line and 5.9 cm ahead, is 19.5 degrees below
    // the view's axis: the row (0.5 + tan(19.5) / tan(35) / 2) x 360 = 285.
    println!(
        "cheek weld: {orange} orange pixels; the pixel where the plate's centre is projected: \
         {:?}",
        pixel(&weld, WIDTH / 2, 285)
    );
    // The plate's two wings beside the sight post, which covers its middle: 7394 pixels
    // measured at 640 x 360; the whole plate would be twice that.
    assert!(
        orange > 5_000,
        "the plate on the receiver's rear face, 6 cm from the eye, is not drawn: {orange} \
         orange pixels; the near plane through the eyes is 1 cm"
    );
}

/// How the view focuses with what the character carries, as `held::carried` makes of what the
/// host measured (no GPU): the weapon's own declaration at the hip and through its iron
/// sights, the optic's through the optic, and the defaults where nothing is declared.
#[test]
fn the_focus_is_the_weapon_s_at_the_hip_and_the_optic_s_through_it() {
    for (weapon, name, sight) in [
        (
            Weapon::RifleFocus { optic: true },
            "the optic's through the optic",
            Focus {
                zoom: 1.0,
                steady: 0.25,
            },
        ),
        (
            Weapon::RifleFocus { optic: false },
            "the weapon's own through its iron sights",
            Focus {
                zoom: 0.5,
                steady: 0.6,
            },
        ),
        (
            Weapon::Rifle { optic: false },
            "the defaults where nothing is declared",
            Focus::default(),
        ),
    ] {
        let (world, _hf) = world(weapon);
        let walker = world.entities().next().unwrap();
        let carried = gamecraft_render::held::carried(&world, walker).expect("a weapon is carried");
        assert_eq!(
            carried.focus_sight, sight,
            "{name}: {:?}",
            carried.focus_sight
        );
    }
    // The hip is the weapon's own, whatever is mounted on it; the measured optic says its
    // focus with its lens.
    let (world, _hf) = world(Weapon::RifleFocus { optic: true });
    let walker = world.entities().next().unwrap();
    let carried = gamecraft_render::held::carried(&world, walker).expect("a weapon is carried");
    assert_eq!(
        carried.focus_hip,
        Focus {
            zoom: 0.5,
            steady: 0.6
        }
    );
    assert!(carried.sight_is_lens);
    let optic = world.model_held("models/optic_focus.glb").unwrap();
    assert_eq!(
        optic.lens_focus,
        Some(Focus {
            zoom: 1.0,
            steady: 0.25
        })
    );
    let plain = world.model_held("models/optic.glb").unwrap();
    assert_eq!(plain.lens_focus, Some(Focus::default()), "nothing declared");
    assert_eq!(
        world.model_held("models/rifle.glb").unwrap().hold().focus,
        Focus::default()
    );
}

/// What the held weapon aims on, as the host measured it and `held::carried` makes of it
/// (no GPU): the centre of the lens of the first optic mounted on the weapon that has one,
/// the centre of the first reticle the reader of the reticles lists. An optic with two
/// reticles, the first of which cannot be drawn, has the second's centre for its lens. An
/// optic whose only reticle cannot be drawn has no lens: the weapon is aimed on its own sight
/// line, here the default one, 70 mm over its origin.
#[test]
fn the_weapon_aims_on_the_lens_of_the_first_reticle_the_reader_lists() {
    // The lens of the test optics in the rifle's axes: the `rail_top` socket 83 mm up and
    // 42 mm ahead of the origin, the lens 34 mm over the optic's and 39 mm into it.
    let lens = [0.0, 0.117, -0.081];
    for (weapon, name) in [
        (Weapon::Rifle { optic: true }, "an optic with one reticle"),
        (
            Weapon::RifleTwoReticles,
            "an optic with two reticles, the first of which cannot be drawn",
        ),
    ] {
        let (world, _hf) = world(weapon);
        let walker = world.entities().next().unwrap();
        let carried = gamecraft_render::held::carried(&world, walker).expect("a weapon is carried");
        assert!(carried.sight_is_lens, "{name}: {:?}", carried.sight_m);
        assert!(
            close(carried.sight_m, lens, 1e-6),
            "{name}: {:?} against {lens:?}",
            carried.sight_m
        );
    }
    let (world, _hf) = world(Weapon::RifleBrokenOptic);
    let walker = world.entities().next().unwrap();
    let carried = gamecraft_render::held::carried(&world, walker).expect("a weapon is carried");
    assert!(
        !carried.sight_is_lens,
        "an optic whose only reticle cannot be drawn is no lens: {:?}",
        carried.sight_m
    );
    assert_eq!(
        carried.sight_m,
        gamecraft_world::held::DEFAULT_SIGHT_M,
        "the default sight line"
    );
}

/// A reticle that cannot be drawn is no lens. The optic whose only reticle is refused is
/// mounted on the rifle of the default sight line, aimed: the middle of the view is what it is
/// without the optic (the top of the barrel just under it, nothing over it), not the red
/// window, and the optic stands over the middle, out of the way. The optic of two reticles,
/// the first refused, is aimed on the second: the middle of the view is the red lens, as it is
/// for the optic of one reticle.
#[test]
fn a_refused_reticle_is_no_lens_and_the_weapon_is_aimed_on_its_own_sight_line() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES.into_iter().chain(REFUSED) {
        r.provide_asset(path, bytes());
    }
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    let red = |p: &Picture, x: u32, y: u32| {
        let c = pixel(p, x, y);
        c[0] > c[1] + 0.2 && c[0] > c[2] + 0.2
    };

    // Without a weapon: what the picture shows where nothing is held.
    let free = show(&mut r, Weapon::None, None, false);
    // Without the optic, on the default sight line: what the weapon alone shows.
    let bare = show(
        &mut r,
        Weapon::DefaultSight,
        Some(Held::settled(true)),
        true,
    );
    // The optic whose only reticle cannot be drawn: the weapon is on the default sight line,
    // as if the optic declared no lens.
    let broken = show(
        &mut r,
        Weapon::RifleBrokenOptic,
        Some(Held::settled(true)),
        true,
    );
    save("render-held-aim-refused.png", &broken);
    assert!(
        !red(&broken, cx, cy),
        "the middle of the view is no lens: {:?}",
        pixel(&broken, cx, cy)
    );
    // The barrel is under the middle of the view and nothing is over it, as on the default
    // sight line without the optic.
    assert!(
        changed(&broken, &free, cx - 8, cy + 1, cx + 8, cy + 16) > 40,
        "the barrel is under the middle of the view"
    );
    assert!(
        changed(&broken, &free, cx - 8, cy - 20, cx + 8, cy - 1) == 0,
        "nothing over the middle"
    );
    // The optic is drawn, over the middle: its lens 47 mm over the sight point, seen from
    // 0.2 m behind it.
    assert!(
        changed(&broken, &bare, 0, 0, WIDTH, cy - 24) > 300,
        "the optic stands over the middle: {} pixels",
        changed(&broken, &bare, 0, 0, WIDTH, cy - 24)
    );

    // Two reticles, the first refused: the lens is the second's, on the tube's axis, so the
    // middle of the view is the red window, 14 pixels out on every side, and the tube's
    // walls are not red.
    let two = show(
        &mut r,
        Weapon::RifleTwoReticles,
        Some(Held::settled(true)),
        true,
    );
    save("render-held-aim-two-reticles.png", &two);
    assert!(
        red(&two, cx, cy),
        "the middle of the view is the red lens: {:?}",
        pixel(&two, cx, cy)
    );
    for (x, y) in [(cx - 14, cy), (cx + 14, cy), (cx, cy - 14), (cx, cy + 14)] {
        assert!(
            red(&two, x, y),
            "the window at {x}, {y}: {:?}",
            pixel(&two, x, y)
        );
    }
    for (x, y) in [(cx - 20, cy), (cx + 20, cy), (cx, cy - 22), (cx, cy + 22)] {
        assert!(
            !red(&two, x, y),
            "the tube's wall at {x}, {y}: {:?}",
            pixel(&two, x, y)
        );
    }
}
/// Where a point of the world falls in a picture that `camera` takes over WIDTH x HEIGHT:
/// pixels from the top left corner.
fn projected(camera: &Camera, p: [f64; 3]) -> (f64, f64) {
    let eye = DVec3::from_array(camera.position);
    let forward = (DVec3::from_array(camera.target) - eye).normalize();
    let right = forward.cross(DVec3::Y).normalize();
    let up = right.cross(forward);
    let d = DVec3::from_array(p) - eye;
    let (ahead, side, above) = (d.dot(forward), d.dot(right), d.dot(up));
    let tan_v = deg_to_rad(camera.fov_y_deg / 2.0).tan();
    let tan_h = tan_v * f64::from(WIDTH) / f64::from(HEIGHT);
    (
        (side / ahead / tan_h + 1.0) * 0.5 * f64::from(WIDTH),
        (1.0 - above / ahead / tan_v) * 0.5 * f64::from(HEIGHT),
    )
}

/// A world with the character the view follows, its first.
struct Scene {
    world: World,
    hf: gamecraft_world::HeightField,
    walker: EntityId,
}

/// How a picture of a scene is taken: through the walker's eyes (its body left out, the
/// weapon `held` in its hands), or from outside it.
enum View {
    Eyes(Held),
    Outside,
}

/// The scene of `weapon`, with `add` done to its world before the renderer sees it.
fn followed(weapon: Weapon, add: impl FnOnce(&mut World)) -> Scene {
    let (mut world, hf) = world(weapon);
    let walker = world.entities().next().unwrap().id;
    add(&mut world);
    Scene { world, hf, walker }
}

/// Where the muzzle of what the scene's walker carries is in the world: the frame the
/// renderer holds the weapon on for a view through its eyes ([`root_frame`] on what it
/// carries), aimed or at the hip, still.
fn held_muzzle(scene: &Scene, aiming: bool) -> [f64; 3] {
    let entity = scene.world.entity(scene.walker).unwrap();
    let carried = what_it_carries(&scene.world, entity).expect("it carries a weapon");
    let sight = Hold {
        sight_m: carried.sight_m,
        ..carried.hold
    };
    let view = camera(aiming);
    let eye = DVec3::from_array(view.position);
    let ahead = DVec3::from_array(view.target) - eye;
    let root = root_frame(eye, ahead, Held::settled(aiming), &sight).unwrap();
    root.transform_point3(DVec3::from_array(carried.muzzle_m.unwrap()))
        .to_array()
}

/// A picture of the scene through `camera` at `time_s`, as `view` says: a sync comes first,
/// then `prepare` on the renderer (a shot to show).
fn picture_of(
    r: &mut WorldRenderer,
    scene: &Scene,
    view: &View,
    camera: Camera,
    time_s: f64,
    prepare: impl FnOnce(&mut WorldRenderer),
) -> Picture {
    let Scene { world, hf, walker } = scene;
    r.set_followed_character(Some(*walker));
    let (hidden, held) = match view {
        View::Eyes(held) => (Some(*walker), Some(*held)),
        View::Outside => (None, None),
    };
    r.set_hidden_character(hidden);
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_held(held);
    prepare(r);
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// A flash tone-maps to near white; the darkest channel of a pixel that is a flash's.
const FLASH_MIN: f64 = 0.6;
/// How much a pixel of a flash differs from what the same picture shows without it.
const FLASH_CHANGE: f64 = 0.2;

/// Whether the pixel at (`x`, `y`) of `p` is a flash's: near white, and not what `rest`
/// shows there. Nothing else in the test's world is both.
fn flash_pixel(p: &Picture, rest: &Picture, x: u32, y: u32) -> bool {
    let (c, r) = (pixel(p, x, y), pixel(rest, x, y));
    c.iter().all(|v| *v > FLASH_MIN) && c.iter().zip(r).any(|(a, b)| (a - b).abs() > FLASH_CHANGE)
}

/// The flash's pixels of `p` against `rest` in the rectangle, and where their centre lies
/// (pixels from the top left corner): `None` when there is none.
fn flash_pixels(
    p: &Picture,
    rest: &Picture,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> Option<(f64, f64, u32)> {
    let (mut n, mut sx, mut sy) = (0u32, 0f64, 0f64);
    for y in y0..y1 {
        for x in x0..x1 {
            if flash_pixel(p, rest, x, y) {
                n += 1;
                sx += f64::from(x);
                sy += f64::from(y);
            }
        }
    }
    (n > 0).then(|| (sx / f64::from(n), sy / f64::from(n), n))
}

/// The other character: 10 m ahead and 3 m to the right, facing the first, with the rifle.
fn opponent(world: &mut World) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Other".into(),
            position: [3.0, 0.0, -10.0],
            rotation_y_deg: 180.0,
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model {
                    attachments: vec![Attachment::new("rifle", "models/rifle.glb")],
                    ..Model::of("models/soldier.glb")
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A shot fired in the first person, aimed through the optic: the flash of the view's own
/// weapon is a small flash at the weapon's muzzle, 6.5 cm under the sight line and 62 cm
/// ahead, as the engine's quad looks from 4 m; there the weapon itself hides it (the optic
/// and the receiver are in front of it), and the middle of the view about the optic is as it
/// was without the shot, where before the engine's quad of 0.35 m, 62 cm from the eye, filled
/// everything about the optic. At the hip the muzzle is in view, lower right, and the flash
/// is a small square about it. In the third person the same shot is the engine's quad at the
/// muzzle, and another character's flash 10 m ahead is one at the muzzle its rifle is drawn
/// with, not where the simulation names it. A
/// character whose muzzle is not known shows no quad at all in the first person, whatever
/// was held the frame before: at night, its light alone.
#[test]
fn the_flash_of_the_held_weapon_is_small_at_its_muzzle_and_another_s_shows_at_a_distance() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    let weapon = Weapon::Rifle { optic: true };
    // The muzzle the simulation names for a character: its eye, lowered by the sight height.
    let bore = [0.0, 1.62, 0.0];
    let whole = |p: &Picture, rest: &Picture| flash_pixels(p, rest, 0, 0, WIDTH, HEIGHT);
    let (aimed, hip, outside) = (
        View::Eyes(Held::settled(true)),
        View::Eyes(Held::HIP),
        View::Outside,
    );

    // Aimed through the optic. Where the muzzle of the held weapon is: 31 pixels under the
    // middle of the view, the optic's window 14 pixels out on every side of it.
    let scene = followed(weapon, |_| {});
    let at = projected(&camera(true), held_muzzle(&scene, true));
    println!("aimed: the muzzle projects to {at:?}");
    assert!(
        (at.0 - f64::from(cx)).abs() <= 1.0 && (at.1 - f64::from(cy) - 31.0).abs() <= 2.0,
        "the muzzle of the held weapon: {at:?} against ({cx}, {})",
        cy + 31
    );
    // A flash shows for two frames: every shot here is fired a second after the one before,
    // and its picture is taken with it, so what the shots before left does not show then.
    let rest = picture_of(&mut r, &scene, &aimed, camera(true), 0.0, |_| {});
    let firing = picture_of(&mut r, &scene, &aimed, camera(true), 1.0, |r| {
        r.shot(scene.walker, Shot::Fire, 1.0, bore, None)
    });
    save("render-held-fire-aim.png", &firing);
    let middle = flash_pixels(&firing, &rest, cx - 60, cy - 60, cx + 61, cy + 61);
    let all = whole(&firing, &rest);
    println!("aimed: the middle of the view holds {middle:?}; the picture {all:?}");
    assert!(
        middle.is_none_or(|(_, _, n)| n <= 8),
        "the middle of the view about the optic is as it was without the shot: {middle:?}"
    );
    assert!(
        all.is_none_or(|(_, _, n)| n <= 1200),
        "a small flash, not a square in the eye: {all:?}"
    );

    // At the hip: the weapon is lower right, its muzzle in view, and the flash is about it.
    let at = projected(&camera(false), held_muzzle(&scene, false));
    let rest = picture_of(&mut r, &scene, &hip, camera(false), 2.0, |_| {});
    let firing = picture_of(&mut r, &scene, &hip, camera(false), 3.0, |r| {
        r.shot(scene.walker, Shot::Fire, 3.0, bore, None)
    });
    save("render-held-fire-hip.png", &firing);
    let all = whole(&firing, &rest);
    println!("at the hip: the muzzle projects to {at:?}; the flash {all:?}");
    let (x, y, n) = all.expect("the flash of the held weapon shows at the hip");
    assert!(
        (x - at.0).abs() <= 4.0 && (at.1 - 20.0..=at.1 + 4.0).contains(&y),
        "about the muzzle: ({x}, {y}) against {at:?}"
    );
    assert!((80..=1500).contains(&n), "a small flash: {n} pixels");

    // The third person: the engine's quad, where the simulation puts the muzzle.
    let from_the_side = Camera {
        position: [3.0, 2.5, 1.0],
        target: [0.0, 1.4, -0.3],
        fov_y_deg: 70.0,
    };
    let muzzle = [0.0, 1.55, -0.6];
    let at = projected(&from_the_side, muzzle);
    let rest = picture_of(&mut r, &scene, &outside, from_the_side, 4.0, |_| {});
    let firing = picture_of(&mut r, &scene, &outside, from_the_side, 5.0, |r| {
        r.shot(scene.walker, Shot::Fire, 5.0, muzzle, None)
    });
    save("render-held-fire-outside.png", &firing);
    let all = whole(&firing, &rest);
    println!("third person: the muzzle projects to {at:?}; the flash {all:?}");
    let (x, y, n) = all.expect("the engine's quad shows from outside");
    assert!(
        (x - at.0).abs() <= 3.0 && (y - at.1).abs() <= 3.0 && n >= 300,
        "the engine's quad at the muzzle: ({x}, {y}, {n}) against {at:?}"
    );

    // Another character's flash, 10 m ahead: the engine's quad there, seen through the
    // first person's own sight.
    let scene = followed(weapon, |world| {
        opponent(world);
    });
    let other = scene
        .world
        .entities()
        .find(|e| e.name == "Other")
        .unwrap()
        .id;
    // The simulation names a point of its own; the flash is where the rifle is drawn: its
    // `socket_muzzle` (52 mm up, 503.3 mm ahead) on the body's `socket_rifle` (1.5 m up,
    // 0.1 m ahead), the body turned round.
    let muzzle = [3.0, 1.3, -9.7];
    let drawn = [3.0, 1.5 + 0.052, -10.0 + 0.1 + 0.5033];
    let at = projected(&camera(true), drawn);
    let rest = picture_of(&mut r, &scene, &aimed, camera(true), 6.0, |_| {});
    let firing = picture_of(&mut r, &scene, &aimed, camera(true), 7.0, |r| {
        r.shot(other, Shot::Fire, 7.0, muzzle, None)
    });
    save("render-held-fire-other.png", &firing);
    let all = whole(&firing, &rest);
    println!("the other: the muzzle projects to {at:?}; the flash {all:?}");
    let (x, y, n) = all.expect("another character's flash shows");
    assert!(
        (x - at.0).abs() <= 3.0 && (y - at.1).abs() <= 3.0 && (60..=400).contains(&n),
        "the engine's quad 10 m ahead: ({x}, {y}, {n}) against {at:?}"
    );

    // A character whose muzzle is not known (it carries nothing): no quad in the first
    // person, whatever was held the frame before.
    let scene = followed(Weapon::None, |_| {});
    let rest = picture_of(&mut r, &scene, &hip, camera(false), 8.0, |_| {});
    let firing = picture_of(&mut r, &scene, &hip, camera(false), 9.0, |r| {
        r.shot(scene.walker, Shot::Fire, 9.0, bore, None)
    });
    save("render-held-fire-no-muzzle.png", &firing);
    let all = whole(&firing, &rest);
    println!("no muzzle: the flash {all:?}");
    assert!(all.is_none(), "no quad without a muzzle: {all:?}");

    // At night its light is seen: the ground about the character, for the flash's two frames.
    let mut scene = followed(Weapon::None, |_| {});
    scene.world.environment.time_of_day_h = 2.0;
    let rest = picture_of(&mut r, &scene, &hip, camera(false), 10.0, |_| {});
    let firing = picture_of(&mut r, &scene, &hip, camera(false), 11.0, |r| {
        r.shot(scene.walker, Shot::Fire, 11.0, bore, None)
    });
    save("render-held-fire-light-night.png", &firing);
    save("render-held-fire-night-rest.png", &rest);
    let lit = changed(&firing, &rest, 0, 0, WIDTH, HEIGHT);
    println!("at night: {lit} pixels lit");
    assert!(
        lit > 300,
        "the light of the flash shows at night: {lit} pixels"
    );
}

/// A shot of the mount of the seat the view's character sits on (request 113's follow-up):
/// through its eyes the flash is at the mount's muzzle and not at that of the rifle in its
/// hands, small there as the held weapon's is, and it shows with nothing in its hands too.
#[test]
fn the_flash_of_a_mount_fired_in_the_first_person_sits_at_the_mount_s_muzzle() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let eyes = View::Eyes(Held::settled(false));
    let view = camera(false);
    // The mount's muzzle: 1.3 m ahead of the eye, left of the middle, where no rifle is held.
    let (eye, target) = (
        DVec3::from_array(view.position),
        DVec3::from_array(view.target),
    );
    let ahead = (target - eye).normalize();
    let right = ahead.cross(DVec3::Y).normalize();
    let muzzle = (eye + ahead * 1.3 - right * 0.35 - DVec3::Y * 0.1).to_array();
    let at = projected(&view, muzzle);
    let mut found = Vec::new();
    for (n, weapon) in [Weapon::Rifle { optic: true }, Weapon::None]
        .into_iter()
        .enumerate()
    {
        let scene = followed(weapon, |_| {});
        let start = 20.0 + 10.0 * n as f64;
        let rest = picture_of(&mut r, &scene, &eyes, view, start, |_| {});
        let firing = picture_of(&mut r, &scene, &eyes, view, start + 1.0, |r| {
            r.mount_shot(scene.walker, Shot::Fire, start + 1.0, muzzle, None)
        });
        save(&format!("render-held-mount-fire-{n}.png"), &firing);
        let flash = flash_pixels(&firing, &rest, 0, 0, WIDTH, HEIGHT);
        println!("the mount's muzzle projects to {at:?}; the flash {flash:?}");
        found.push(flash);
    }
    for flash in found {
        let (x, y, n) = flash.expect("the flash of the mount shows");
        assert!(
            (x - at.0).abs() <= 3.0 && (y - at.1).abs() <= 3.0,
            "at the mount's muzzle: ({x}, {y}) against {at:?}"
        );
        assert!((80..=1500).contains(&n), "a small flash: {n} pixels");
    }
}

/// The shots of a burst do not show the same star: each flash is turned and sized by its own
/// shot's tick, the same at every drawing of the same shot.
#[test]
fn two_flashes_of_a_burst_are_not_the_same_star() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let scene = followed(Weapon::Rifle { optic: true }, |_| {});
    let side = Camera {
        position: [1.6, 1.6, -0.6],
        target: [0.0, 1.55, -0.6],
        fov_y_deg: 40.0,
    };
    let muzzle = [0.0, 1.55, -0.6];
    let rest = picture_of(&mut r, &scene, &View::Outside, side, 0.0, |_| {});
    // Six ticks apart, as an automatic rifle fires; the kick has the weapon elsewhere, so
    // the flash alone is compared: which pixels are a flash's.
    let shot_at = |r: &mut WorldRenderer, tick: u32| {
        let at_s = f64::from(tick) / 60.0;
        picture_of(r, &scene, &View::Outside, side, at_s, |r| {
            r.shot(scene.walker, Shot::Fire, at_s, muzzle, None)
        })
    };
    let first = shot_at(&mut r, 600);
    let second = shot_at(&mut r, 606);
    let again = shot_at(&mut r, 600);
    save("render-flash-burst-1.png", &first);
    save("render-flash-burst-2.png", &second);
    let star = |p: &Picture| -> Vec<bool> {
        (0..HEIGHT)
            .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
            .map(|(x, y)| flash_pixel(p, &rest, x, y))
            .collect()
    };
    let (a, b, c) = (star(&first), star(&second), star(&again));
    let differ = |a: &[bool], b: &[bool]| a.iter().zip(b).filter(|(a, b)| a != b).count();
    let size = a.iter().filter(|f| **f).count();
    println!(
        "a flash of {size} pixels: {} differ in the next shot's, {} in the same shot's",
        differ(&a, &b),
        differ(&a, &c)
    );
    assert!(size > 500, "the flash shows: {size}");
    assert!(
        differ(&a, &b) * 20 > size,
        "another star: {} of {size} pixels",
        differ(&a, &b)
    );
    assert_eq!(differ(&a, &c), 0, "one shot is one star");
}

/// The flash of the held weapon is at the muzzle socket of the weapon as drawn: its frame
/// (turned with the look, at the hip or aimed, hung by the sway's lag, bobbing) and the kick of
/// the shot that lit it, which rotates the weapon about its origin and slides it back. The
/// rifle is mounted on the character's model, with an optic on its rail.
#[test]
fn the_flash_of_the_held_weapon_sits_on_the_drawn_muzzle_with_sway_and_recoil() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let scene = followed(Weapon::Rifle { optic: true }, |_| {});
    let entity = scene.world.entity(scene.walker).unwrap();
    let carried = what_it_carries(&scene.world, entity).expect("it carries a weapon");
    let sight = Hold {
        sight_m: carried.sight_m,
        ..carried.hold
    };
    let muzzle = DVec3::from_array(carried.muzzle_m.expect("the rifle has a muzzle socket"));
    for (n, aiming) in [false, true].into_iter().enumerate() {
        let held = Held {
            lag_deg: [1.5, -2.5],
            bob_m: [0.01, 0.02],
            ..Held::settled(aiming)
        };
        let view = camera(aiming);
        // The shot is 20 ms old: the kick is up, the weapon is back.
        let (fired_s, at_s) = (1.0 + n as f64, 1.02 + n as f64);
        let _ = picture_of(&mut r, &scene, &View::Eyes(held), view, at_s, |r| {
            r.shot(scene.walker, Shot::Fire, fired_s, [0.0, 1.62, 0.0], None)
        });
        let (pitch, back) = r.playback().recoil_of(scene.walker, at_s);
        assert!(
            pitch > 0.1 && back > 0.001,
            "a kick: {pitch} degrees, {back} m"
        );
        let eye = DVec3::from_array(view.position);
        let ahead = DVec3::from_array(view.target) - eye;
        let root = root_frame(eye, ahead, held, &sight).unwrap();
        let kick = DMat4::from_rotation_x(deg_to_rad(pitch))
            * DMat4::from_translation(DVec3::new(0.0, 0.0, back));
        let drawn = (root * kick).transform_point3(muzzle);
        let flash = DVec3::from_array(r.held_muzzle().expect("a muzzle was placed"));
        println!("aiming {aiming}: the flash {flash:?}, the drawn muzzle {drawn:?}");
        assert!(
            (flash - drawn).length() < 1e-6,
            "aiming {aiming}: the flash {flash:?} is not at the drawn muzzle {drawn:?}"
        );
    }
}

/// Where the red of the optic's lens is on row `y`: the mean x of its red pixels, from the
/// middle of the view (to the right when positive).
fn lens_x(p: &Picture, y: u32) -> Option<f64> {
    let xs: Vec<f64> = (0..p.width)
        .filter(|&x| {
            let c = pixel(p, x, y);
            c[0] > c[1] + 0.2 && c[0] > c[2] + 0.2
        })
        .map(f64::from)
        .collect();
    (!xs.is_empty()).then(|| xs.iter().sum::<f64>() / xs.len() as f64 - f64::from(WIDTH / 2))
}

/// The sway of the held weapon under a held breath, as the window hands it to the renderer:
/// the lag of a turn scaled by the simulation's share of the dispersion
/// ([`gamecraft_sim::weapon::BREATH_STEADY`] while the breath is held,
/// [`gamecraft_sim::weapon::BREATH_SPENT`] once it is spent; the window's `held_motion`), with
/// the 4 degrees of the turn above: the lens hangs 1.6 degrees with the breath held and 6.4
/// once it is spent, so it hangs 4 degrees' 21 pixels, 8 and 34. The window's own test says
/// it hands these lags (`apps/gamecraft`, *the held weapon sways with the breath*). Writes
/// `out/render-held-breath-{plain,held,spent}.png`.
#[test]
fn a_held_breath_sways_the_held_weapon_less_and_a_spent_breath_more() {
    use gamecraft_sim::weapon::{BREATH_SPENT, BREATH_STEADY};
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let cy = HEIGHT / 2;
    let mut hang = |name: &str, share: f64| {
        let lag = -4.0 * share;
        let p = show(
            &mut r,
            Weapon::Rifle { optic: true },
            Some(Held {
                lag_deg: [0.0, lag],
                ..Held::settled(true)
            }),
            true,
        );
        save(name, &p);
        (
            lag,
            lens_x(&p, cy).expect("the lens is on the row of the middle"),
        )
    };
    let (plain_lag, plain) = hang("render-held-breath-plain.png", 1.0);
    let (held_lag, held) = hang("render-held-breath-held.png", BREATH_STEADY);
    let (spent_lag, spent) = hang("render-held-breath-spent.png", BREATH_SPENT);
    println!(
        "the lens hangs {plain} pixels at {plain_lag} degrees, {held} at {held_lag} (the \
         breath held), {spent} at {spent_lag} (spent)"
    );
    assert!(
        (plain - 21.0).abs() < 3.0,
        "4 degrees hang 21 pixels: {plain}"
    );
    assert!(
        (held - BREATH_STEADY * plain).abs() < 2.0,
        "held: {held} against {}",
        BREATH_STEADY * plain
    );
    assert!(
        (spent - BREATH_SPENT * plain).abs() < 3.0,
        "spent: {spent} against {}",
        BREATH_SPENT * plain
    );
}

/// Aimed through the red dot with the weapon swayed 4 degrees to the right (a lag of -4), as the
/// window shares it: the camera turns by `AIM_EYE_FOLLOW` of the sway, the weapon by the rest,
/// so the dot drifts off the middle by the rest, `1 - AIM_EYE_FOLLOW` of the 21 pixels the
/// whole sway would be: the projection of a far point on the sight's axis (the sway's full
/// angle off the world's look) through the turned camera. A held breath (0.4) and a spent one
/// (1.6) scale the drift. Writes `out/render-held-drift-{plain,held,spent}.png`.
#[test]
fn the_dot_drifts_by_the_sway_the_eye_did_not_follow() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (cx, cy) = (f64::from(WIDTH / 2), f64::from(HEIGHT / 2));
    let mut drift = |name: &str, share: f64| {
        let sway = [0.0, -4.0 * share];
        let (turn, rest) = eye_follow(sway, 1.0, AIM_EYE_FOLLOW);
        let eye = DVec3::new(0.0, 1.65, 0.0);
        let camera = Camera {
            target: (eye + yaw_forward(turn[1]) * 10.0).to_array(),
            ..camera(true)
        };
        let (world, hf) = world(Weapon::RifleClearOptic);
        let walker = world.entities().next().unwrap().id;
        r.set_followed_character(Some(walker));
        r.set_hidden_character(Some(walker));
        r.sync(&world, Some(&hf));
        r.set_held(Some(Held {
            lag_deg: rest,
            ..Held::settled(true)
        }));
        let p = shoot(&mut r, camera);
        save(name, &p);
        // The sight's axis at infinity: a far point along the world's look turned by the sway.
        let far = eye + yaw_forward(sway[1]) * 1.0e4;
        let want = projected(&camera, far.to_array()).0 - cx;
        let (x, y, n) = red_pixels(&p).expect("the dot is seen through the lens");
        println!(
            "share {share}: the dot is {} px off the middle (projected {want}), {n} pixels",
            x - cx
        );
        assert!((y - cy).abs() <= 3.0, "level with the middle: {y}");
        assert!(
            (x - cx - want).abs() <= 1.5,
            "share {share}: the dot at {} against the projected {want}",
            x - cx
        );
        x - cx
    };
    let plain = drift("render-held-drift-plain.png", 1.0);
    let held = drift("render-held-drift-held.png", 0.4);
    let spent = drift("render-held-drift-spent.png", 1.6);
    assert!(
        (plain - (1.0 - AIM_EYE_FOLLOW) * 21.1).abs() <= 1.5,
        "{plain}: the share the eye did not follow of 21 pixels"
    );
    assert!((held - 0.4 * plain).abs() <= 1.5, "{held} against {plain}");
    assert!(
        (spent - 1.6 * plain).abs() <= 2.0,
        "{spent} against {plain}"
    );
}

/// The colour of the target of the telescopic sight: blue, which nothing else in the test's
/// world is (the sky is pale, the ground green, the weapon grey).
const TARGET: [f64; 3] = [0.05, 0.15, 0.95];

fn is_target(c: [f64; 3]) -> bool {
    c[2] > c[0] + 0.4 && c[2] > c[1] + 0.3
}

/// From the first to the last pixel of the column `x` that `is` says is the target, plus one.
fn column_span(p: &Picture, x: u32, is: fn([f64; 3]) -> bool) -> u32 {
    let rows: Vec<u32> = (0..p.height).filter(|&y| is(pixel(p, x, y))).collect();
    rows.last().zip(rows.first()).map_or(0, |(l, f)| l - f + 1)
}

/// From the first to the last pixel of the row `y` that `is` says is the target, plus one.
fn row_span(p: &Picture, y: u32, is: fn([f64; 3]) -> bool) -> u32 {
    let columns: Vec<u32> = (0..p.width).filter(|&x| is(pixel(p, x, y))).collect();
    columns
        .last()
        .zip(columns.first())
        .map_or(0, |(l, f)| l - f + 1)
}

fn is_black(c: [f64; 3]) -> bool {
    c.iter().all(|v| *v <= 0.02)
}

/// The scene of `weapon` with a blue cube of 1 m standing 10 m ahead, its centre at the
/// eye's height (a shape stands on its position).
fn with_target(weapon: Weapon) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = world(weapon);
    world
        .add_entity(EntityDraft {
            name: "Target".into(),
            position: [0.0, 1.15, -10.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.0, 1.0, 1.0],
                color: TARGET.map(|v| v as f32),
                solid: false,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// The pixels of `p` that are the green of the reticle's centre marker, and their centre.
fn green_centre(p: &Picture) -> Option<(f64, f64, u32)> {
    let is_green = |c: [f64; 3]| c[1] > c[0] + 0.3 && c[1] > c[2] + 0.3;
    let mut n = 0;
    let mut x = 0.0;
    let mut y = 0.0;
    for row in 0..p.height {
        for column in 0..p.width {
            if is_green(pixel(p, column, row)) {
                n += 1;
                x += f64::from(column);
                y += f64::from(row);
            }
        }
    }
    (n > 0).then_some((x / f64::from(n), y / f64::from(n), n))
}

/// Shows `weapon`'s scene with the target through the character's eyes, held as `held` says,
/// with a view of `fov_y_deg`.
fn show_target(
    r: &mut WorldRenderer,
    weapon: Weapon,
    held: Option<Held>,
    fov_y_deg: f64,
) -> Picture {
    let (world, hf) = with_target(weapon);
    let walker = world.entities().next().unwrap().id;
    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.sync(&world, Some(&hf));
    r.set_held(held);
    shoot(
        r,
        Camera {
            position: [0.0, 1.65, 0.0],
            target: [0.0, 1.65, -10.0],
            fov_y_deg,
        },
    )
}

/// Aimed through a telescopic sight the view is magnified (`docs/design/held-weapon.md`,
/// *Magnification*): a 4x lens shows the target four times as many pixels as the same aimed
/// view through the 1x optic, the tangent of half the field over four; the optic's own model
/// is left out of the first person, and what the eye sees is drawn over the picture: the
/// image of the reticle, its centre on the sight line and its height the lens's true field,
/// and the dark round edge of the eyepiece seen from the eye relief, black outside it. At the
/// hip the optic is drawn as any other. Writes `out/render-held-scope-*.png`.
#[test]
fn a_telescopic_sight_magnifies_the_aimed_view_and_shows_its_eyepiece() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    r.provide_asset(RETICLE_IMAGE, reticle_image());
    let (_, held) = measure();
    let scope = held
        .get("models/optic_scope.glb")
        .unwrap()
        .lens
        .clone()
        .expect("the scope's lens declares its telescope");
    assert_eq!(scope.magnification, 4.0);
    assert_eq!(scope.eyepiece_diameter_m, Some(0.04));
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    let plain = Focus::default();
    let tangent = |deg: f64| deg_to_rad(deg / 2.0).tan();

    // The same aimed view at 1x, with nothing in hand (the 1x optic's tube would stand in
    // front of the target), and at 4x through the scope.
    let one = show_target(&mut r, Weapon::None, None, fov_deg(70.0, 1.0));
    save("render-held-scope-1x.png", &one);
    let one_dot = show_target(
        &mut r,
        Weapon::RifleClearOptic,
        Some(Held::settled(true)),
        fov_deg(70.0, 1.0),
    );
    save("render-held-scope-1x-dot.png", &one_dot);
    let fov_4x = gamecraft_render::held::fov_lens_deg(70.0, 1.0, 0.0, plain, plain, Some(&scope));
    let four = show_target(
        &mut r,
        Weapon::RifleScope,
        Some(Held::settled(true)),
        fov_4x,
    );
    save("render-held-scope-4x.png", &four);
    // A 1 m cube 10 m ahead: its front face spans tan(atan(0.5 / 10)) of the tangent of half
    // the field, 30 pixels at 1x and 121 at 4x over 360 lines.
    let face = (0.5 / 10.0_f64).atan();
    let expected = |fov: f64| f64::from(HEIGHT) * face.tan() / tangent(fov);
    let (want_one, want_four) = (expected(fov_deg(70.0, 1.0)), expected(fov_4x));
    assert!(
        (want_one - 30.2).abs() < 0.5 && (want_four - 120.7).abs() < 0.5,
        "{want_one}, {want_four}"
    );
    let (h_one, w_one) = (
        column_span(&one, cx, is_target),
        row_span(&one, cy, is_target),
    );
    // Through the scope the reticle's arms, 11 pixels of black, lie on the target's middle
    // row and column: the target is measured beside them, from edge to edge.
    let (h_four, w_four) = (
        column_span(&four, cx + 20, is_target),
        row_span(&four, cy - 20, is_target),
    );
    assert!(
        (f64::from(h_one) - want_one).abs() <= 2.5 && (f64::from(w_one) - want_one).abs() <= 2.5,
        "at 1x the target is {want_one} pixels, counted {h_one} by {w_one}"
    );
    assert!(
        (f64::from(h_four) - want_four).abs() <= 6.0
            && (f64::from(w_four) - want_four).abs() <= 6.0,
        "at 4x the target is {want_four} pixels, counted {h_four} by {w_four}"
    );
    let ratio = f64::from(h_four) / f64::from(h_one);
    assert!(
        (3.6..4.4).contains(&ratio),
        "the magnification is {ratio}, not 4"
    );

    // The eyepiece: 40 mm across from the eye relief of the hold (20 cm), a disc of
    // tan(atan(0.02 / 0.2)) / tan(half the field) x 180 lines = 121 pixels of radius; black
    // outside it, the world inside.
    let relief = held.get("models/rifle.glb").unwrap().hold().eye_relief_m;
    let radius = f64::from(HEIGHT / 2) * (0.02 / relief).atan().tan() / tangent(fov_4x);
    assert!((radius - 121.0).abs() < 1.0, "{radius}");
    for (x, y) in [
        (2, 2),
        (WIDTH - 3, 2),
        (2, HEIGHT - 3),
        (WIDTH - 3, HEIGHT - 3),
    ] {
        assert!(
            is_black(pixel(&four, x, y)),
            "the corner {x}, {y} is black outside the eyepiece: {:?}",
            pixel(&four, x, y)
        );
    }
    // Up and left along the diagonal: the world until the edge of the eyepiece, then black.
    let mut first_black = None;
    for d in 0..200 {
        let (x, y) = (cx - d, cy - d);
        if is_black(pixel(&four, x, y)) {
            first_black = Some(f64::from(d) * 2.0_f64.sqrt());
            break;
        }
    }
    let found = first_black.expect("the edge of the eyepiece is on the diagonal");
    assert!(
        (found - radius).abs() <= 6.0,
        "the eyepiece's edge is {radius} pixels from the middle, found at {found}"
    );
    // The optic's own model is not drawn: where its tube's walls would stand inside the
    // eyepiece (72 to 91 pixels from the middle: 13 to 15 mm at 20 cm) there is the world
    // (looked beside the reticle's arms, which lie on the middle row and column).
    for (x, y, name) in [
        (cx - 82, cy + 20, "the left wall"),
        (cx + 82, cy + 20, "the right wall"),
        (cx + 20, cy - 84, "the top wall"),
    ] {
        let c = pixel(&four, x, y);
        assert!(
            !is_gun(c) && !is_black(c),
            "{name} is not drawn at {x}, {y}: {c:?}"
        );
    }
    // The image of the reticle: 360 pixels tall and wide, its centre on the sight line (the
    // green marker is looked for at 2.7x, below); its arms two pixels of 64, so 11 pixels
    // here, black over the target; a gap of 16 pixels of 64, so 90 here, around the centre,
    // where the target shows.
    assert!(
        is_target(pixel(&four, cx + 30, cy + 30)),
        "inside the gap of the reticle, the target shows: {:?}",
        pixel(&four, cx + 30, cy + 30)
    );
    for (x, y, name) in [
        (cx + 60, cy, "the right arm over the target"),
        (cx - 60, cy, "the left arm over the target"),
        (cx, cy + 60, "the lower arm over the target"),
        (cx, cy - 60, "the upper arm over the target"),
    ] {
        assert!(
            is_black(pixel(&four, x, y)),
            "{name} is black at {x}, {y}: {:?}",
            pixel(&four, x, y)
        );
    }
    // Beside the arms, inside the eyepiece: the world, not the reticle.
    assert!(
        !is_black(pixel(&four, cx + 80, cy - 80)),
        "{:?}",
        pixel(&four, cx + 80, cy - 80)
    );
    assert!(
        !is_black(pixel(&four, cx + 30, cy - 30)),
        "{:?}",
        pixel(&four, cx + 30, cy - 30)
    );

    // At the hip the eye is not on the sight line: nothing is drawn over the picture and the
    // optic's model is where it is, as the clear optic's is (the two differ only in what
    // their lens declares).
    let hip = show_target(&mut r, Weapon::RifleScope, Some(Held::HIP), 70.0);
    save("render-held-scope-hip.png", &hip);
    assert!(!is_black(pixel(&hip, 2, 2)) && !is_black(pixel(&hip, WIDTH - 3, HEIGHT - 3)));
    let clear_hip = show_target(&mut r, Weapon::RifleClearOptic, Some(Held::HIP), 70.0);
    let differ = changed(&hip, &clear_hip, 0, 0, WIDTH, HEIGHT);
    assert_eq!(
        differ, 0,
        "the scope at the hip is drawn as the 1x optic is"
    );

    // The owner's example, 2.7x: the same target is 2.7 times the pixels of the 1x view, and
    // the centre of the reticle is on the sight line, within a pixel, still and with the
    // weapon lagging beside a turn.
    let scope27 = held
        .get("models/optic_scope_27.glb")
        .unwrap()
        .lens
        .clone()
        .expect("the 2.7x scope's lens");
    let fov_27 = gamecraft_render::held::fov_lens_deg(70.0, 1.0, 0.0, plain, plain, Some(&scope27));
    let eye = DVec3::new(0.0, 1.65, 0.0);
    let view = Camera {
        position: eye.to_array(),
        target: [0.0, 1.65, -10.0],
        fov_y_deg: fov_27,
    };
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    let rifle = held.get("models/rifle.glb").unwrap().hold();
    // The weapon lagging 1.5 degrees beside a turn: the eye is still within 7.5 mm of the
    // sight line (the sight point is 20 cm ahead), so the scope is still looked through and
    // its reticle follows the weapon.
    let lagging = Held {
        lag_deg: [0.0, -1.5],
        ..Held::settled(true)
    };
    for (pose, name) in [(Held::settled(true), "27x"), (lagging, "27x-lag")] {
        let picture = show_target(&mut r, Weapon::RifleScope27, Some(pose), fov_27);
        save(&format!("render-held-scope-{name}.png"), &picture);
        let h_27 = column_span(&picture, cx + 20, is_target);
        let want_27 = expected(fov_27);
        assert!(
            (f64::from(h_27) - want_27).abs() <= 6.0,
            "at 2.7x the target is {want_27} pixels, counted {h_27}"
        );
        let ratio = f64::from(h_27) / f64::from(h_one);
        assert!(
            (2.7 - ratio).abs() <= 2.7 * 0.03,
            "the 2.7x magnification is {ratio}"
        );
        // Where the sight line meets the picture: the lens's centre on the frame the weapon
        // is held on, as the camera projects it.
        let carried = {
            let scene = followed(Weapon::RifleScope27, |_| {});
            let entity = scene.world.entity(scene.walker).unwrap();
            what_it_carries(&scene.world, entity).expect("it carries a weapon")
        };
        let sight_hold = Hold {
            sight_m: carried.sight_m,
            ..rifle
        };
        let root = root_frame(eye, DVec3::new(0.0, 0.0, -1.0), pose, &sight_hold).unwrap();
        let sight = root.transform_point3(DVec3::from_array(carried.sight_m));
        let [x, y] = view.project(sight.to_array(), aspect).unwrap();
        let (want_x, want_y) = (
            (x + 1.0) * 0.5 * f64::from(WIDTH),
            (1.0 - y) * 0.5 * f64::from(HEIGHT),
        );
        let (found_x, found_y, n) = green_centre(&picture).expect("the reticle's marker is drawn");
        assert!(
            (found_x - want_x).abs() <= 1.0 && (found_y - want_y).abs() <= 1.0,
            "{name}: the reticle's centre is at ({found_x}, {found_y}), the sight line at ({want_x}, {want_y}); {n} pixels"
        );
    }

    // A telescopic sight with an eye relief of its own: the weapon is aimed from it, in place
    // of the hold's relief; the lens and where its model is mounted are what the renderer
    // is told.
    let scene = followed(Weapon::RifleScopeRelief, |_| {});
    let entity = scene.world.entity(scene.walker).unwrap();
    let carried = what_it_carries(&scene.world, entity).expect("it carries a weapon");
    assert!(carried.sight_is_lens);
    assert!(
        (carried.hold.eye_relief_m - 0.09).abs() < 1e-9,
        "{:?}",
        carried.hold
    );
    let lens = carried.lens.clone().expect("the scope's lens");
    assert_eq!(lens.magnification, 4.0);
    assert_eq!(lens.eye_relief_m, Some(0.09));
    assert_eq!(
        carried.lens_model,
        Some(Mount::Attached(vec!["rifle".into(), "rail_top".into()]))
    );
    let plain = followed(Weapon::RifleClearOptic, |_| {});
    let entity = plain.world.entity(plain.walker).unwrap();
    let carried = what_it_carries(&plain.world, entity).expect("it carries a weapon");
    assert_eq!(carried.lens, None, "a red dot is no telescope");
    // Its lens is a lens still: the dot is drawn from where its model is mounted.
    assert_eq!(
        carried.lens_model,
        Some(Mount::Attached(vec!["rifle".into(), "rail_top".into()]))
    );
    assert!((carried.hold.eye_relief_m - gamecraft_world::held::DEFAULT_EYE_RELIEF_M).abs() < 1e-9);
}

/// What makes a sight a magnified one: the magnification of its lens over the view aimed
/// through it ([`lens_magnifies`]; a red dot's is 1). Through one that is, the picture is the
/// lens's alone (`docs/design/held-weapon.md`, *Magnification*; 2026-12-08, a game's
/// request): aimed through the 4x scope no pixel of the picture is the rifle, whose receiver
/// stood under the sight line and whose rear sight over it, both magnified with the world
/// until they covered the lower half of the lens; the world shows where they stood as it does
/// to empty hands. Through the red dot, which magnifies nothing, the rifle is drawn as it
/// always was. The window's own frame shows what the still does. Writes
/// `out/render-held-scope-own-*.png`.
#[test]
fn a_magnified_sight_leaves_the_viewer_s_own_weapon_out_of_its_picture() {
    let Some((_guard, gpu)) = gpu() else {
        return;
    };
    let (device, queue) = gpu;
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    r.provide_asset(RETICLE_IMAGE, reticle_image());
    let (_, held) = measure();
    let scope = held
        .get("models/optic_scope.glb")
        .unwrap()
        .lens
        .clone()
        .expect("the scope's lens");
    // The red dot's reticle declares no telescope: its lens is the plain one, 1x.
    assert!(
        held.get("models/optic_clear.glb").unwrap().lens.is_none(),
        "a red dot's lens is not a telescope's"
    );
    assert!(lens_magnifies(Some(&scope), 70.0), "the 4x scope magnifies");
    assert!(
        !lens_magnifies(Some(&Lens::PLAIN), 70.0),
        "a red dot magnifies nothing"
    );

    let plain = Focus::default();
    let fov_4x = gamecraft_render::held::fov_lens_deg(70.0, 1.0, 0.0, plain, plain, Some(&scope));
    let fov_dot = fov_deg(70.0, AIM_FOV_SHARE);
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    let view = |fov: f64| Camera {
        position: [0.0, 1.65, 0.0],
        target: [0.0, 1.65, -10.0],
        fov_y_deg: fov,
    };

    // The world at the scope's field to empty hands: what the lens is to show.
    let empty = show_target(&mut r, Weapon::None, None, fov_4x);
    save("render-held-scope-own-4x-empty.png", &empty);
    let four = show_target(
        &mut r,
        Weapon::RifleScope,
        Some(Held::settled(true)),
        fov_4x,
    );
    save("render-held-scope-own-4x.png", &four);
    // Where the receiver stood (under the sight line: its top 13 mm below it, 16 pixels down
    // at its muzzle end and 56 at its rear face) and the rear sight's block (15 mm over the
    // sight line at 20 cm: 75 pixels up, 29 to each side): no pixel of the rifle's grey.
    let stood = gun_stood(&four);
    println!(
        "where the rifle stood: {stood} pixels of its grey, {} in the whole picture",
        gun_pixels(&four, 0, 0, WIDTH, HEIGHT)
    );
    assert_eq!(stood, 0, "the rifle is drawn in the scope's picture");
    // Beside the reticle's arms (11 pixels wide on the middle row and column, their soft
    // edge four more), inside the eyepiece (121 pixels), the picture is the world to empty
    // hands, pixel for pixel: over the receiver and over the rear sight's block.
    for (x0, y0, x1, y1, name) in [
        (cx - 45, cy + 60, cx - 10, cy + 100, "over the receiver"),
        (cx + 10, cy + 60, cx + 45, cy + 100, "over the receiver"),
        (cx - 28, cy - 70, cx - 10, cy - 12, "over the rear sight"),
        (cx + 10, cy - 70, cx + 28, cy - 12, "over the rear sight"),
    ] {
        let differ = changed(&four, &empty, x0, y0, x1, y1);
        assert_eq!(differ, 0, "{name}: {differ} pixels differ from empty hands");
    }
    // The lens still magnifies the world: the target is as many pixels as at this field to
    // empty hands, and the eyepiece is drawn.
    let (h_four, h_empty) = (
        column_span(&four, cx + 20, is_target),
        column_span(&empty, cx + 20, is_target),
    );
    assert!(
        h_four.abs_diff(h_empty) <= 2 && h_four > 100,
        "the target is {h_four} pixels through the scope, {h_empty} at its field to empty hands"
    );
    assert!(
        is_black(pixel(&four, 2, 2)) && is_black(pixel(&four, WIDTH - 3, HEIGHT - 3)),
        "black outside the eyepiece"
    );

    // The red dot magnifies nothing: its picture is the eye's own view, the rifle drawn in it
    // as ever (the receiver under the sight line, the optic's tube around the middle).
    let one = show_target(
        &mut r,
        Weapon::RifleClearOptic,
        Some(Held::settled(true)),
        fov_dot,
    );
    save("render-held-scope-own-dot.png", &one);
    let drawn = gun_pixels(&one, 0, 0, WIDTH, HEIGHT);
    println!("the red dot's view draws {drawn} pixels of the rifle");
    assert!(
        drawn > 2000,
        "the rifle is drawn through the red dot: {drawn} pixels"
    );

    // The window's own frame, the live path: the same lens view.
    let window = |r: &mut WorldRenderer, weapon: Weapon, held: Option<Held>, fov: f64| {
        let (world, hf) = with_target(weapon);
        let walker = world.entities().next().unwrap().id;
        r.set_followed_character(Some(walker));
        r.set_hidden_character(Some(walker));
        r.sync(&world, Some(&hf));
        r.set_held(held);
        window_frame(r, &device, &queue, &view(fov))
    };
    let empty_frame = window(&mut r, Weapon::None, None, fov_4x);
    let frame = window(
        &mut r,
        Weapon::RifleScope,
        Some(Held::settled(true)),
        fov_4x,
    );
    save("render-held-scope-own-4x-window.png", &frame);
    let stood = gun_stood(&frame);
    assert_eq!(
        stood, 0,
        "the rifle is drawn in the window's frame: {stood} pixels"
    );
    // Over the receiver's place the window's frame is as light as its frame to empty hands
    // (the live quality's shadows aside).
    let mean = |p: &Picture, x0: u32, y0: u32, x1: u32, y1: u32| -> [f64; 3] {
        let mut sum = [0.0; 3];
        for y in y0..y1 {
            for x in x0..x1 {
                for (sum, c) in sum.iter_mut().zip(pixel(p, x, y)) {
                    *sum += c;
                }
            }
        }
        sum.map(|v| v / f64::from((x1 - x0) * (y1 - y0)))
    };
    let (a, b) = (
        mean(&frame, cx + 10, cy + 60, cx + 45, cy + 100),
        mean(&empty_frame, cx + 10, cy + 60, cx + 45, cy + 100),
    );
    assert!(
        close(a, b, 0.02),
        "over the receiver's place the window's frame is {a:?}, to empty hands {b:?}"
    );
    for (x, y) in [
        (2, 2),
        (WIDTH - 3, 2),
        (2, HEIGHT - 3),
        (WIDTH - 3, HEIGHT - 3),
    ] {
        assert!(
            is_black(pixel(&frame, x, y)),
            "the window's frame is black outside the eyepiece at {x}, {y}: {:?}",
            pixel(&frame, x, y)
        );
    }
    // Where nothing of the rifle stands, the window's frame is the still's world: the
    // target's edge within two pixels of the still's.
    let h_frame = column_span(&frame, cx + 20, is_target);
    assert!(
        h_frame.abs_diff(h_four) <= 3,
        "the target is {h_four} pixels in the still, {h_frame} in the window's frame"
    );
    for (x, y, name) in [
        (cx + 60, cy, "the right arm of the reticle"),
        (cx, cy + 60, "the lower arm of the reticle"),
        (cx, cy - 60, "the upper arm of the reticle"),
    ] {
        assert!(
            is_black(pixel(&frame, x, y)),
            "{name} is black in the window's frame at {x}, {y}: {:?}",
            pixel(&frame, x, y)
        );
    }
    let frame = window(
        &mut r,
        Weapon::RifleClearOptic,
        Some(Held::settled(true)),
        fov_dot,
    );
    save("render-held-scope-own-dot-window.png", &frame);
    let drawn = gun_pixels(&frame, 0, 0, WIDTH, HEIGHT);
    println!("the window's frame through the red dot draws {drawn} pixels of the rifle");
    assert!(
        drawn > 2000,
        "the rifle is drawn in the window's frame through the red dot: {drawn} pixels"
    );
}

/// A sight without a lens, aimed from a weld (`docs/design/held-weapon.md`, *An aperture
/// sight*): the eye relief is the hold's, 7 cm here against the 20 cm of the default, and the
/// near plane of the view goes past the rear sight (the relief and 2 cm,
/// [`gamecraft_render::held::sight_near_m`]), so the block of the test rifle's rear sight, 15
/// mm over its sight point, is not drawn over the view: the middle of the picture is the
/// target, while the receiver's top, 11 cm from the eye, still is. At arm's length the same
/// block covers the middle. Writes `out/render-held-weld-*.png`.
#[test]
fn an_aperture_sight_at_a_weld_is_drawn_around_the_view_not_over_it() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (_, held) = measure();
    assert_eq!(
        held.get("models/rifle_weld.glb")
            .unwrap()
            .hold()
            .eye_relief_m,
        0.07,
        "the weld is the hold's"
    );
    assert_eq!(
        held.get("models/rifle.glb").unwrap().hold().eye_relief_m,
        gamecraft_world::held::DEFAULT_EYE_RELIEF_M
    );
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    // The eye is 7 cm behind the sight point, on its line.
    let hold = held.get("models/rifle_weld.glb").unwrap().hold();
    let forward = DVec3::new(0.0, 0.0, -1.0);
    let root = root_frame(
        DVec3::new(0.0, 1.65, 0.0),
        forward,
        Held::settled(true),
        &hold,
    )
    .unwrap();
    let sight = root.transform_point3(DVec3::from_array(hold.sight_m));
    assert!(
        (sight - DVec3::new(0.0, 1.65, -0.07)).length() < 1e-9,
        "the sight point is 7 cm ahead of the eye: {sight}"
    );

    // At arm's length: the rear sight's block covers the middle of the view.
    let far = show_target(
        &mut r,
        Weapon::Rifle { optic: false },
        Some(Held::settled(true)),
        fov_deg(70.0, 1.0),
    );
    save("render-held-weld-arm.png", &far);
    assert!(
        is_gun(pixel(&far, cx, cy)),
        "at 20 cm the rear sight is over the middle of the view: {:?}",
        pixel(&far, cx, cy)
    );
    // At the weld: the target's centre is clear, and the near end of the weapon is drawn.
    let weld = show_target(
        &mut r,
        Weapon::RifleWeld,
        Some(Held::settled(true)),
        fov_deg(70.0, 1.0),
    );
    save("render-held-weld.png", &weld);
    assert!(
        is_target(pixel(&weld, cx, cy)),
        "at 7 cm the middle of the view is the target: {:?}",
        pixel(&weld, cx, cy)
    );
    // (the front post stands under the line, in the middle column).
    assert!(
        is_gun(pixel(&weld, cx, cy + 10)),
        "the front post stands under the sight line: {:?}",
        pixel(&weld, cx, cy + 10)
    );
    for (x, y) in [
        (cx - 10, cy),
        (cx + 10, cy),
        (cx, cy - 10),
        (cx - 12, cy + 4),
        (cx + 12, cy + 4),
    ] {
        assert!(
            is_target(pixel(&weld, x, y)),
            "the target shows around the middle at {x}, {y}: {:?}",
            pixel(&weld, x, y)
        );
    }
    // The receiver's top, under the line: from some 10 pixels under the middle downwards,
    // the weapon is in the picture, and above that nothing of it is over the target.
    let drawn = gun_pixels(&weld, cx - 40, cy + 20, cx + 40, cy + 80);
    assert!(
        drawn > 1500,
        "the near end of the weapon is drawn: {drawn} pixels"
    );
    assert_eq!(
        gun_pixels(&weld, cx - 40, cy - 40, cx + 40, cy + 4),
        0,
        "nothing of the weapon over the target"
    );
    // The repository's example weapon, at a weld of 7 cm behind `socket_sight`: the sight
    // point is 7 cm ahead of the eye on its line, and the block of its rear sight, whose top
    // is that point, is 6 to 8 cm from the eye: within the near plane (9 cm), so the
    // middle of the view is the target, but for the front post, 2 pixels wide at 84 cm.
    let bytes = example_weapon(0.07);
    let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
    let hold = summary.held.hold();
    assert!((hold.eye_relief_m - 0.07).abs() < 1e-9);
    assert!(
        hold.sight_m[0].abs() < 1e-6
            && (hold.sight_m[1] - 0.18).abs() < 1e-6
            && (hold.sight_m[2] - 0.05).abs() < 1e-6,
        "{:?}",
        hold.sight_m
    );
    let root = root_frame(
        DVec3::new(0.0, 1.65, 0.0),
        forward,
        Held::settled(true),
        &hold,
    )
    .unwrap();
    let sight = root.transform_point3(DVec3::from_array(hold.sight_m));
    assert!(
        (sight - DVec3::new(0.0, 1.65, -0.07)).length() < 1e-9,
        "the eye is 7 cm behind `socket_sight`, on its line: {sight}"
    );
    r.provide_asset("models/example-weapon.glb", bytes);
    let example = show_target(
        &mut r,
        Weapon::Example { weld: true },
        Some(Held::settled(true)),
        fov_deg(70.0, 1.0),
    );
    save("render-held-weld-example.png", &example);
    let target_around = |p: &Picture| {
        (cy - 10..=cy + 10)
            .flat_map(|y| (cx - 10..=cx + 10).map(move |x| (x, y)))
            .filter(|&(x, y)| is_target(pixel(p, x, y)))
            .count()
    };
    let clear = target_around(&example);
    assert!(
        clear >= 380,
        "the target shows in the middle through the iron sight: {clear} of 441 pixels"
    );
    // At arm's length the block's rear face, 19 cm from the eye, is drawn and covers the
    // lower half of the middle.
    r.provide_asset("models/example-weapon.glb", example_weapon(0.2));
    let arm = show_target(
        &mut r,
        Weapon::Example { weld: false },
        Some(Held::settled(true)),
        fov_deg(70.0, 1.0),
    );
    save("render-held-weld-example-arm.png", &arm);
    let covered = target_around(&arm);
    assert!(
        covered <= 260,
        "at 20 cm the rear sight covers the middle of the view: {covered} of 441 pixels"
    );
}
