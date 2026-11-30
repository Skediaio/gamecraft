//! The held weapon on a real GPU: through a character's eyes, the rifle mounted on its model
//! is drawn at the hip (the middle of the view free, the weapon lower right), and aimed (the
//! lens of the optic mounted on the rifle on the eye's line: the middle of the view is the
//! lens), with the optic and, on the default sight line, without one. The holds, the sockets
//! and the lens are measured from the models' files as the host measures them. The dot of the
//! optic's reticle is where the weapon is held: on the middle of the view when it is aimed,
//! nowhere at the hip or when the eye hangs out of the lens. A reticle that cannot be drawn is
//! no lens: the weapon is then aimed on its own sight line, and with two reticles of which the
//! first cannot be drawn the lens is the second's. The pictures are written to
//! `out/render-held-*.png`. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::held::{AIM_FOV_SHARE, Held, fov_deg};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::held::HeldModels;
use gamecraft_world::{Component, EntityDraft, Model, Terrain, TerrainSource, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;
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
/// plate 40 x 20 mm stands on that face between 60 and 80 mm over the receiver's base: the
/// near end of the receiver, 6 cm from the eye.
fn rifle_cheek() -> Vec<u8> {
    let mut parts = rifle_parts(json!({
        "hip_deg": [0.0, 2.0, 4.0],
        "sight": "rear_sight_point",
        "eye_relief_m": 0.02,
    }));
    parts.push(Part::cube(
        "rear_plate",
        [0.0, 0.06, 0.151],
        [0.04, 0.02, 0.002],
        PLATE,
    ));
    glb(&parts)
}

/// The same rifle declaring only the hip turn: it is aimed on the default sight line.
fn rifle_default() -> Vec<u8> {
    glb(&rifle_parts(json!({"hip_deg": [0.0, 2.0, 4.0]})))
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
const FILES: [ModelFile; 6] = [
    ("models/soldier.glb", soldier),
    ("models/rifle.glb", rifle),
    ("models/rifle_default.glb", rifle_default),
    ("models/rifle_cheek.glb", rifle_cheek),
    ("models/optic.glb", optic),
    ("models/optic_clear.glb", optic_clear),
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
    /// The rifle on the default sight line.
    DefaultSight,
    /// The rifle at a cheek weld: its rear sight 2 cm from the eye, its receiver's rear
    /// face 6 cm from it, with the orange plate on that face.
    CheekWeld,
    /// That rifle with the optic whose only reticle cannot be drawn: no lens, so it is
    /// aimed on the default sight line all the same, the optic standing over the middle.
    RifleBrokenOptic,
    /// That rifle with the optic of two reticles, the first of which cannot be drawn: the
    /// lens is the second's, on the tube's axis.
    RifleTwoReticles,
}

/// A world with one character at the origin carrying `weapon`, and the ground it stands on.
fn world(weapon: Weapon) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    let (sockets, held) = measure();
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    let (asset, optic) = match weapon {
        Weapon::None => ("models/soldier.glb", None),
        Weapon::Rifle { optic } => ("models/rifle.glb", optic.then_some("models/optic.glb")),
        Weapon::RifleClearOptic => ("models/rifle.glb", Some("models/optic_clear.glb")),
        Weapon::DefaultSight => ("models/rifle_default.glb", None),
        Weapon::CheekWeld => ("models/rifle_cheek.glb", None),
        Weapon::RifleBrokenOptic => ("models/rifle_default.glb", Some("models/optic_broken.glb")),
        Weapon::RifleTwoReticles => ("models/rifle_default.glb", Some("models/optic_two.glb")),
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
    // barrel's top then shows just under the middle of the view, and nothing over it.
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
/// orange plate on it is drawn: the near end of the weapon is whole. Known to fail: the near
/// plane of a view through the eyes is 10 cm (`camera.rs`), which cuts everything nearer, so
/// with this depth buffer the plate and the receiver's rear are not drawn
/// (`docs/decisions.md`). The test stays ignored until the depth buffer lets that near plane
/// be 1 cm (`cargo test -- --ignored` runs it meanwhile): it is the picture that must change
/// then.
#[test]
#[ignore = "blocked on a reversed-Z depth buffer in VisionCraft (docs/decisions.md, 2026-11-30)"]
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
    let plate = root.transform_point3(gamecraft_math::DVec3::new(0.0, 0.07, 0.152));
    assert!(
        (plate.z + 0.058).abs() < 1e-6 && (plate.y + 0.03).abs() < 1e-6,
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
    println!(
        "cheek weld: {orange} orange pixels; the pixel where the plate's centre is projected: \
         {:?}",
        pixel(&weld, WIDTH / 2, 320)
    );
    assert!(
        orange > 8_000,
        "the plate on the receiver's rear face, 6 cm from the eye, is not drawn: {orange} \
         orange pixels; the near plane through the eyes is 10 cm"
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
