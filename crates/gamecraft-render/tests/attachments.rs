//! Attachments on a real GPU: a chain of three models (a base, an adapter on its socket, an
//! optic on the adapter's) is drawn as three items, each in its own colour, where the engine
//! says they land (the composed transforms, with a socket rolled 90 degrees about the length
//! axis: each colour where its model's centre is, read from the pixels); on a walking
//! character the attachments follow without a rebuild; a removed attachment is gone; a model
//! stretched along one axis is drawn stretched, its attachment with it. The picture is written
//! to `out/render-attachments.png`. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the test: cubes, scaled, moved and
//! turned by their nodes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::attachments::{Attachment, Socket, place};
use gamecraft_world::{Component, EntityDraft, Model, Scale, Terrain, TerrainSource, World};
use std::collections::BTreeMap;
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

/// One node of a test model: a unit cube scaled, moved and turned, in a colour; without a
/// colour it is an empty node (a socket).
struct Part {
    name: &'static str,
    at: [f64; 3],
    size: Option<[f64; 3]>,
    color: Option<[f64; 3]>,
    /// A turn as a quaternion `[x, y, z, w]`.
    rotation: Option<[f64; 4]>,
}

impl Part {
    fn cube(name: &'static str, at: [f64; 3], size: [f64; 3], color: [f64; 3]) -> Part {
        Part {
            name,
            at,
            size: Some(size),
            color: Some(color),
            rotation: None,
        }
    }

    fn socket(name: &'static str, at: [f64; 3], rotation: [f64; 4]) -> Part {
        Part {
            name,
            at,
            size: None,
            color: None,
            rotation: Some(rotation),
        }
    }
}

/// The 36 corners of a box standing on the origin, 1 m on each side and centred on x and z
/// (x and z from -0.5 to 0.5, y from 0 to 1): two triangles per side, counter-clockwise from
/// outside, as a triangle list.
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

/// The GLB of the parts: one mesh and one material per cube (its POSITION data only).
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
        if let Some(r) = p.rotation {
            node["rotation"] = serde_json::json!(r);
        }
        if let (Some(size), Some(color)) = (p.size, p.color) {
            node["scale"] = serde_json::json!(size);
            let material = materials.len();
            materials.push(serde_json::json!({
                "name": format!("m{material}"),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [color[0], color[1], color[2], 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.9,
                },
            }));
            meshes.push(serde_json::json!({"primitives": [{
                "attributes": {"POSITION": 0}, "material": material}]}));
            node["mesh"] = serde_json::json!(meshes.len() - 1);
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

const RED: [f64; 3] = [0.8, 0.05, 0.05];
const GREEN: [f64; 3] = [0.05, 0.8, 0.05];
const BLUE: [f64; 3] = [0.05, 0.05, 0.8];
/// A turn of 90 degrees about +Z.
const ROLL_Z: [f64; 4] = [
    0.0,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
    std::f64::consts::FRAC_1_SQRT_2,
];
const IDENTITY: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

/// A red post 0.4 wide and 1 m tall with `socket_top` on top, rolled 90 degrees about z.
fn base() -> Vec<u8> {
    glb(&[
        Part::cube("Post", [0.0; 3], [0.4, 1.0, 0.4], RED),
        Part::socket("socket_top", [0.0, 1.0, 0.0], ROLL_Z),
    ])
}

/// A green bar 0.2 x 0.2 x 0.6 standing on its socket's origin (outwards along its +Y, along
/// its +Z), with `socket_tip` on its far upper corner; in the base's frame the roll turns the
/// bar sideways, to -X.
fn adapter() -> Vec<u8> {
    glb(&[
        Part::cube("Bar", [-0.1, 0.0, -0.3], [0.2, 0.2, 0.6], GREEN),
        Part::socket("socket_tip", [0.0, 0.2, 0.3], IDENTITY),
    ])
}

/// A blue cube of 0.15 m sitting on the tip.
fn optic() -> Vec<u8> {
    glb(&[Part::cube(
        "Cube",
        [-0.075, 0.0, -0.075],
        [0.15, 0.15, 0.15],
        BLUE,
    )])
}

/// The sockets the host measures in the three models.
fn sockets() -> BTreeMap<String, BTreeMap<String, Socket>> {
    [
        (
            "models/base.glb".to_string(),
            [(
                "top".to_string(),
                Socket {
                    position: [0.0, 1.0, 0.0],
                    rotation: ROLL_Z,
                    hides: Vec::new(),
                    joint: None,
                    local: Default::default(),
                    covers: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        ),
        (
            "models/adapter.glb".to_string(),
            [(
                "tip".to_string(),
                Socket {
                    position: [0.0, 0.2, 0.3],
                    rotation: IDENTITY,
                    hides: Vec::new(),
                    joint: None,
                    local: Default::default(),
                    covers: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        ),
    ]
    .into_iter()
    .collect()
}

/// The model component with the chain: the adapter on `top`, the optic on the adapter's `tip`.
fn mounted() -> Model {
    Model {
        attachments: vec![Attachment {
            attachments: vec![Attachment::new("tip", "models/optic.glb")],
            ..Attachment::new("top", "models/adapter.glb")
        }],
        ..Model::of("models/base.glb")
    }
}

fn world_with_chain(at: [f64; 3], character: bool) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets());
    let mut components = vec![Component::Model(mounted())];
    if character {
        components.push(Component::Character(Default::default()));
    }
    world
        .add_entity(EntityDraft {
            name: if character { "Walker" } else { "Rig" }.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

fn provide(r: &mut WorldRenderer) {
    r.provide_asset("models/base.glb", base());
    r.provide_asset("models/adapter.glb", adapter());
    r.provide_asset("models/optic.glb", optic());
}

const CAMERA: Camera = Camera {
    position: [2.2, 1.8, 2.8],
    target: [-0.15, 1.0, 0.0],
    fov_y_deg: 50.0,
};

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

/// The mean position of the pixels of a colour, in pixels.
fn centroid(p: &Picture, of: fn([f64; 3]) -> bool) -> Option<(f64, f64)> {
    let w = p.width as usize;
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for (i, px) in p.rgba.as_chunks::<4>().0.iter().enumerate() {
        let c = [f64::from(px[0]), f64::from(px[1]), f64::from(px[2])];
        if of(c) {
            sx += (i % w) as f64;
            sy += (i / w) as f64;
            n += 1.0;
        }
    }
    (n > 0.0).then_some((sx / n, sy / n))
}

fn is_red(c: [f64; 3]) -> bool {
    c[0] > 1.8 * c[1] + 25.0 && c[0] > 1.8 * c[2] + 25.0
}

/// The models' green, sunlit or shaded; the grass (117, 134, 78) is yellowish next to it
/// (a sunlit face reads 107, 185, 81).
fn is_green(c: [f64; 3]) -> bool {
    c[1] > 1.4 * c[0] + 20.0 && c[1] > 1.2 * c[2]
}

fn is_blue(c: [f64; 3]) -> bool {
    c[2] > 1.8 * c[0] + 20.0 && c[2] > 1.3 * c[1]
}

#[test]
fn a_chain_is_drawn_as_three_items_where_the_engine_says() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    provide(&mut r);
    let (world, hf) = world_with_chain([0.0; 3], false);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    // One item per model of the chain.
    let items = r.item_count();
    let p = picture(&mut r, CAMERA);
    // Where the engine says each model lands.
    let entity = world.entities().next().unwrap();
    let model = entity.model().unwrap();
    let sockets = world.all_model_sockets();
    let bar = place(entity, model, sockets, &["top".to_string()]).unwrap();
    let cube = place(
        entity,
        model,
        sockets,
        &["top".to_string(), "tip".to_string()],
    )
    .unwrap();
    for k in 0..3 {
        assert!(
            (bar.position[k] - [0.0, 1.0, 0.0][k]).abs() < 1e-9,
            "{bar:?}"
        );
        assert!(
            (cube.position[k] - [-0.2, 1.0, 0.3][k]).abs() < 1e-9,
            "{cube:?}"
        );
    }
    // The three colours are in the picture, each where the engine's placement puts it: the
    // green bar above the red post (it sits on the post's top), the blue cube beside the bar
    // at the same height (the socket's roll turned the adapter's up to the base's side), and
    // not on top of it.
    let red = centroid(&p, is_red).expect("the red post is in the picture");
    let green = centroid(&p, is_green).expect("the green bar is in the picture");
    let blue = centroid(&p, is_blue).expect("the blue cube is in the picture");
    assert!(
        green.1 < red.1 - 15.0,
        "the bar is above the post: {red:?} {green:?}"
    );
    assert!(
        (blue.1 - green.1).abs() < 30.0 && (blue.0 - green.0).abs() > 15.0,
        "the cube is beside the bar, at its height: {green:?} {blue:?}"
    );
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("render-attachments.png"),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
    // Without the optic: one item fewer.
    let mut bare = Model::of("models/base.glb");
    bare.attachments = vec![Attachment::new("top", "models/adapter.glb")];
    let mut world2 = world.clone();
    world2
        .entity_mut(entity.id)
        .unwrap()
        .set_component(Component::Model(bare));
    r.sync(&world2, Some(&hf));
    assert_eq!(r.item_count(), items - 1);
    let p2 = picture(&mut r, CAMERA);
    assert!(centroid(&p2, is_blue).is_none(), "the optic is gone");
    assert!(centroid(&p2, is_green).is_some(), "the bar stays");
}

#[test]
fn a_walker_s_attachments_follow_it_without_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    provide(&mut r);
    let (mut world, hf) = world_with_chain([4.0, 0.0, 4.0], true);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let camera = Camera {
        position: [6.0, 1.8, 7.0],
        target: [4.0, 1.0, 4.0],
        fov_y_deg: 50.0,
    };
    let rebuilds = r.rebuild_count();
    let id = world.entities().next().unwrap().id;
    let before = centroid(&picture(&mut r, camera), is_blue).expect("the optic is in the picture");
    for step in 1..=6 {
        let e = world.entity_mut(id).unwrap();
        e.position = [4.0 - 0.3 * f64::from(step), 0.0, 4.0];
        e.rotation_y_deg = 5.0 * f64::from(step);
        r.sync(&world, Some(&hf));
    }
    assert_eq!(r.rebuild_count(), rebuilds, "walking is no rebuild");
    // The engine says where the bar landed (the socket on the walker, turned 30 degrees), and
    // the picture shows the optic moved with it, without a rebuild.
    let entity = world.entity(id).unwrap();
    let bar = place(
        entity,
        entity.model().unwrap(),
        world.all_model_sockets(),
        &["top".to_string()],
    )
    .unwrap();
    assert!(
        (bar.position[0] - 2.2).abs() < 1e-9 && (bar.position[2] - 4.0).abs() < 1e-9,
        "{bar:?}"
    );
    let after = centroid(&picture(&mut r, camera), is_blue).expect("the optic is still drawn");
    assert!(
        (after.0 - before.0).abs() > 20.0 || (after.1 - before.1).abs() > 20.0,
        "the attachments followed the walker: {before:?} -> {after:?}"
    );
}

/// The extent of the pixels of a colour between the columns `columns` (pixel x, from, to):
/// left, right, top and bottom, in pixels.
fn extent(
    p: &Picture,
    of: fn([f64; 3]) -> bool,
    columns: std::ops::Range<usize>,
) -> Option<(f64, f64, f64, f64)> {
    let w = p.width as usize;
    let mut found: Option<(f64, f64, f64, f64)> = None;
    for (i, px) in p.rgba.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        if !columns.contains(&x) {
            continue;
        }
        let c = [f64::from(px[0]), f64::from(px[1]), f64::from(px[2])];
        if !of(c) {
            continue;
        }
        let (x, y) = (x as f64, y as f64);
        found = Some(match found {
            None => (x, x, y, y),
            Some((l, r, t, b)) => (l.min(x), r.max(x), t.min(y), b.max(y)),
        });
    }
    found
}

/// A red post 1 m on each side with `socket_side` on its right face, unturned.
fn post() -> Vec<u8> {
    glb(&[
        Part::cube("Post", [0.0; 3], [1.0; 3], RED),
        Part::socket("socket_side", [0.5, 0.0, 0.0], IDENTITY),
    ])
}

/// A green slab 0.5 m wide, 1 m tall and as deep as the post, standing on its socket's
/// origin: its front is the post's front.
fn slab() -> Vec<u8> {
    glb(&[Part::cube("Slab", [0.0; 3], [0.5, 1.0, 1.0], GREEN)])
}

#[test]
fn a_model_stretched_along_one_axis_is_drawn_stretched_its_attachment_with_it() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("models/post.glb", post());
    r.provide_asset("models/slab.glb", slab());
    // Two rigs with the same mount, 16 m apart: one as the models are, the other stretched to
    // twice its width along the entity's x.
    let (mut world, hf) = flat();
    world.set_model_sockets(
        [(
            "models/post.glb".to_string(),
            [(
                "side".to_string(),
                Socket {
                    position: [0.5, 0.0, 0.0],
                    rotation: IDENTITY,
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
    for (name, x, scale) in [("Plain", -8.0, [1.0; 3]), ("Wide", 8.0, [2.0, 1.0, 1.0])] {
        let mut model = Model::of("models/post.glb");
        model.attachments = vec![Attachment::new("side", "models/slab.glb")];
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 0.0],
                scale: Scale::per_axis(scale[0], scale[1], scale[2]),
                components: vec![Component::Model(model)],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    // A picture straight in front of each rig, from the same distance: no side face shows,
    // so the widths are the models' own.
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let mut shots = Vec::new();
    for (name, x) in [("plain", -8.0), ("wide", 8.0)] {
        let p = picture(
            &mut r,
            Camera {
                position: [x, 0.5, 10.0],
                target: [x, 0.5, 0.0],
                fov_y_deg: 50.0,
            },
        );
        std::fs::write(
            dir.join(format!("render-attachments-stretched-{name}.png")),
            encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
        shots.push(p);
    }
    let width = |e: (f64, f64, f64, f64)| e.1 - e.0 + 1.0;
    let (plain, wide) = (
        extent(&shots[0], is_red, 0..320).expect("the plain post is in the picture"),
        extent(&shots[1], is_red, 0..320).expect("the wide post is in the picture"),
    );
    // The post is twice as wide stretched, and as tall as before.
    assert!(
        width(wide) > 1.7 * width(plain),
        "the wide post is twice as wide: {plain:?} {wide:?}"
    );
    assert!(
        (wide.2 - plain.2).abs() <= 1.5 && (wide.3 - plain.3).abs() <= 2.5,
        "and as tall: {plain:?} {wide:?}"
    );
    // The slab on its right face is stretched with the rig, and as tall as on the plain one.
    // The engine says where: the socket moved out with the stretch.
    let entity = world.entities().nth(1).unwrap();
    let placed = place(
        entity,
        entity.model().unwrap(),
        world.all_model_sockets(),
        &["side".to_string()],
    )
    .unwrap();
    assert!((placed.position[0] - 9.0).abs() < 1e-9, "{placed:?}");
    let (plain, wide) = (
        extent(&shots[0], is_green, 0..320).expect("the plain slab is in the picture"),
        extent(&shots[1], is_green, 0..320).expect("the wide slab is in the picture"),
    );
    assert!(
        width(wide) > 1.7 * width(plain),
        "the slab on the wide rig is twice as wide: {plain:?} {wide:?}"
    );
    assert!(
        (wide.2 - plain.2).abs() <= 1.5 && (wide.3 - plain.3).abs() <= 2.5,
        "and as tall: {plain:?} {wide:?}"
    );
}

/// A green slab 4 m on each side standing on its socket's origin: large enough that the rule
/// alone would draw it from a kilometre away.
fn slab_big() -> Vec<u8> {
    glb(&[Part::cube("Slab", [0.0; 3], [4.0; 3], GREEN)])
}

/// A tiny blue cube of 0.1 m with `socket_side`: the rule alone stops drawing it at some
/// twenty metres.
fn tiny() -> Vec<u8> {
    glb(&[
        Part::cube("Cube", [-0.05, 0.0, -0.05], [0.1, 0.1, 0.1], BLUE),
        Part::socket("socket_side", [0.0, 0.05, 0.0], IDENTITY),
    ])
}

/// The stand-in's magenta in sunlight (208, 104, 200): red and blue high, green well under.
fn is_magenta(c: [f64; 3]) -> bool {
    c[0] > 150.0 && c[2] > 150.0 && c[1] < 140.0 && c[0] > 1.5 * c[1] && c[2] > 1.5 * c[1]
}

/// The pixels per metre at `distance` m straight ahead of a camera of 50 degrees over 240
/// pixels.
fn px_per_m(distance: f64) -> f64 {
    120.0 / (distance * (25.0f64).to_radians().tan())
}

#[test]
fn a_missing_attachment_s_stand_in_sits_at_its_socket_not_near_the_origin() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    provide(&mut r);
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets());
    // A rig far from the origin whose mount's model was never given: a stand-in on its
    // socket `top`, a metre up.
    let mut model = Model::of("models/base.glb");
    model.attachments = vec![Attachment::new("top", "models/absent.glb")];
    world
        .add_entity(EntityDraft {
            name: "Rig".into(),
            position: [500.0, 0.0, 500.0],
            components: vec![Component::Model(model)],
            ..EntityDraft::default()
        })
        .unwrap();
    // The one problem line: the model of the mount, drawn as a stand-in.
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems.len() == 1
            && problems[0].contains("models/absent.glb")
            && problems[0].contains("magenta"),
        "{problems:?}"
    );
    let looking = |at: [f64; 3]| Camera {
        position: [at[0], at[1], at[2] + 10.0],
        target: at,
        fov_y_deg: 50.0,
    };
    let near = picture(&mut r, looking([500.0, 0.6, 500.0]));
    let far = picture(&mut r, looking([0.0, 0.6, 0.0]));
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, p) in [("near", &near), ("far", &far)] {
        std::fs::write(
            dir.join(format!("render-attachments-stand-in-{name}.png")),
            encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
    }
    let found = centroid(&near, is_magenta).expect("the stand-in is at the socket, by the rig");
    assert!(
        centroid(&far, is_magenta).is_none(),
        "nothing stands in for it near the origin"
    );
    // At 10 m the socket is where the camera looks, 0.4 m above its height. The stand-in is
    // the cube of half a metre in the socket's frame, which `top` rolls 90 degrees about z:
    // it lies to the left of the socket and is centred on its height. Its centre is a
    // quarter of a metre to the left of the middle, and 0.4 m above it.
    assert!(
        (found.0 - (160.0 - 0.25 * px_per_m(10.0))).abs() < 3.0,
        "{found:?}"
    );
    assert!(
        (found.1 - (120.0 - 0.4 * px_per_m(10.0))).abs() < 3.0,
        "{found:?}"
    );
}

#[test]
fn an_attachment_is_never_drawn_beyond_where_its_root_s_model_stops_drawing() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    provide(&mut r);
    r.provide_asset("models/slab.glb", slab_big());
    r.provide_asset("models/tiny.glb", tiny());
    let (mut world, hf) = flat();
    let mut sockets = sockets();
    sockets.insert(
        "models/tiny.glb".to_string(),
        [(
            "side".to_string(),
            Socket {
                position: [0.0, 0.05, 0.0],
                rotation: IDENTITY,
                hides: Vec::new(),
                joint: None,
                local: Default::default(),
                covers: Vec::new(),
            },
        )]
        .into_iter()
        .collect(),
    );
    world.set_model_sockets(sockets);
    // Left: a post that stops at 40 m (its component says so) with a slab on its socket.
    // Right: a cube of 0.1 m, which the rule stops at some twenty metres, with a slab on it.
    // The slabs alone would be drawn from a kilometre away.
    let mut post = Model {
        draw_distance_m: Some(40.0),
        ..Model::of("models/base.glb")
    };
    post.attachments = vec![Attachment::new("top", "models/slab.glb")];
    let mut cube = Model::of("models/tiny.glb");
    cube.attachments = vec![Attachment::new("side", "models/slab.glb")];
    for (name, x, model) in [("Post", -5.0, post), ("Cube", 5.0, cube)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 0.0],
                components: vec![Component::Model(model)],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let looking_from = |z: f64| Camera {
        position: [0.0, 3.0, z],
        target: [0.0, 3.0, 0.0],
        fov_y_deg: 50.0,
    };
    // A hundred metres away: the roots are not drawn, and neither is what sits on them.
    let far = picture(&mut r, looking_from(100.0));
    assert!(centroid(&far, is_red).is_none(), "the post ends at 40 m");
    assert!(
        centroid(&far, is_green).is_none(),
        "the slabs end where their roots do"
    );
    // Fourteen metres away: both draw.
    let near = picture(&mut r, looking_from(14.0));
    assert!(centroid(&near, is_green).is_some(), "near, the slabs draw");
}

// ----------------------------------------------------- the nodes a mount hides

/// One node of [`launcher`]: its name, its mesh (so many unit cubes side by side along x, in
/// a colour) or none for a socket, its scale and where it stands.
#[derive(Clone, Copy)]
struct Spec {
    name: &'static str,
    mesh: Option<(usize, [f64; 3])>,
    scale: [f64; 3],
    at: [f64; 3],
}

const fn cube_spec(
    name: &'static str,
    cubes: usize,
    color: [f64; 3],
    scale: [f64; 3],
    at: [f64; 3],
) -> Spec {
    Spec {
        name,
        mesh: Some((cubes, color)),
        scale,
        at,
    }
}

const fn socket_spec(name: &'static str, at: [f64; 3]) -> Spec {
    Spec {
        name,
        mesh: None,
        scale: [1.0; 3],
        at,
    }
}

/// A launcher with a red body 1 m long and `socket_muzzle_thread` at the muzzle, with
/// `declaration` on it (its `extras`); with `muzzle`, a muzzle device of three levels of detail
/// named Unity style (3, 2 and 1 cubes of 0.1 m, each its own material, green), without it the
/// same body and socket and nothing else.
fn launcher(declaration: serde_json::Value, muzzle: bool) -> Vec<u8> {
    let corners = cube();
    let all = [
        cube_spec("Body", 1, RED, [1.0, 0.2, 0.2], [0.5, 0.0, 0.0]),
        cube_spec("Muzzle_LOD0", 3, GREEN, [0.1; 3], [1.0, 0.05, 0.0]),
        cube_spec("Muzzle_LOD1", 2, GREEN, [0.1; 3], [1.0, 0.05, 0.0]),
        cube_spec("Muzzle_LOD2", 1, GREEN, [0.12; 3], [1.0, 0.04, 0.0]),
        socket_spec("socket_muzzle_thread", [1.0, 0.1, 0.0]),
    ];
    let specs: Vec<Spec> = all
        .iter()
        .copied()
        .filter(|s| muzzle || !s.name.starts_with("Muzzle"))
        .collect();
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    let mut nodes = Vec::new();
    for (i, spec) in specs.iter().enumerate() {
        let Spec {
            name,
            mesh,
            scale,
            at,
        } = spec;
        let mut node = serde_json::json!({"name": name, "translation": at, "scale": scale});
        if let Some((cubes, color)) = mesh {
            let offset = bin.len();
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for b in 0..*cubes {
                for p in &corners {
                    let p = [p[0] + b as f32, p[1], p[2]];
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                        bin.extend_from_slice(&p[k].to_le_bytes());
                    }
                }
            }
            views.push(serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
            accessors.push(serde_json::json!({
                "bufferView": views.len() - 1, "componentType": 5126, "count": cubes * 36,
                "type": "VEC3", "min": lo, "max": hi,
            }));
            materials.push(serde_json::json!({
                "name": format!("m{i}"),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [color[0], color[1], color[2], 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.9,
                },
            }));
            meshes.push(serde_json::json!({"primitives": [{
                "attributes": {"POSITION": accessors.len() - 1}, "material": i}]}));
            node["mesh"] = serde_json::json!(i);
        }
        if name.starts_with("socket_") && !declaration.is_null() {
            node["extras"] = declaration.clone();
        }
        nodes.push(node);
    }
    let roots: Vec<usize> = (0..nodes.len()).collect();
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The launcher whose muzzle thread declares that a mount on it hides the muzzle device.
fn threaded() -> Vec<u8> {
    launcher(
        serde_json::json!({"gamecraft": {"hides": ["Muzzle"]}}),
        true,
    )
}

/// The same launcher without its muzzle device, its socket declaring nothing: what the other
/// one draws once its muzzle device is hidden.
fn plain() -> Vec<u8> {
    launcher(serde_json::Value::Null, false)
}

/// A blue suppressor 0.3 m on each side, standing on its socket's origin.
fn suppressor() -> Vec<u8> {
    glb(&[Part::cube(
        "Suppressor",
        [-0.15, 0.0, -0.15],
        [0.3, 0.3, 0.3],
        BLUE,
    )])
}

/// The sockets of a model as the host measures them from its file.
fn measured(asset: &str, bytes: &[u8]) -> BTreeMap<String, BTreeMap<String, Socket>> {
    let summary = gamecraft_project::inspect(bytes, &|_: &str| None).unwrap();
    [(asset.to_string(), summary.sockets.clone())]
        .into_iter()
        .collect()
}

/// A model at `at`: its levels end at 3 m and 6 m, it is drawn to 300 m, where its
/// cell's merged mesh takes over; with a suppressor on its muzzle thread when `mounted`.
fn launcher_entity(name: &str, at: [f64; 3], asset: &str, mounted: bool) -> EntityDraft {
    let mut model = Model {
        lod_distances_m: Some(vec![3.0, 6.0]),
        draw_distance_m: Some(300.0),
        ..Model::of(asset)
    };
    if mounted {
        model.attachments = vec![Attachment::new("muzzle_thread", "models/suppressor.glb")];
    }
    EntityDraft {
        name: name.into(),
        position: at,
        components: vec![Component::Model(model)],
        ..EntityDraft::default()
    }
}

fn provide_launcher(r: &mut WorldRenderer) {
    r.provide_asset("models/launcher.glb", threaded());
    r.provide_asset("models/plain.glb", plain());
    r.provide_asset("models/suppressor.glb", suppressor());
}

/// The sockets of both models as the host measures them, in one map.
fn measured_both() -> BTreeMap<String, BTreeMap<String, Socket>> {
    let mut sockets = measured("models/launcher.glb", &threaded());
    for (asset, own) in measured("models/plain.glb", &plain()) {
        sockets.insert(asset, own);
    }
    sockets
}

/// A world with one model at the origin: the launcher (`models/launcher.glb`) or the same
/// without its muzzle device (`models/plain.glb`), with a suppressor on its muzzle thread
/// when `mounted`.
fn launcher_world(asset: &str, mounted: bool) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    world.set_model_sockets(measured_both());
    world
        .add_entity(launcher_entity(
            if mounted { "Mounted" } else { "Bare" },
            [0.0; 3],
            asset,
            mounted,
        ))
        .unwrap();
    (world, hf)
}

/// A camera `d` metres in front of a launcher at the origin, at its height: its levels end at
/// 3 m and 6 m, so 2.5 m draws the finest, 4 m the second and 10 m the coarsest.
fn looking(d: f64) -> Camera {
    Camera {
        position: [0.6, 0.5, d],
        target: [0.6, 0.15, 0.0],
        fov_y_deg: 50.0,
    }
}

/// The level the model `asset` drew at in a picture, and the triangles it submitted there.
fn drew(p: &Picture, asset: &str) -> (usize, u64) {
    let row = p
        .stats
        .models
        .iter()
        .find(|m| m.asset == asset)
        .unwrap_or_else(|| panic!("{asset} is in the picture's stats: {:?}", p.stats.models));
    let drawn: Vec<(usize, u64)> = row
        .levels
        .iter()
        .filter(|l| l.instances > 0)
        .map(|l| (l.level, l.triangles))
        .collect();
    assert_eq!(drawn.len(), 1, "one level draws: {:?}", row.levels);
    (drawn[0].0, drawn[0].1)
}

fn save(p: &Picture, name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("render-hidden-nodes-{name}.png")),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

/// How many pixels differ between two pictures of one size by more than `tolerance` in a
/// channel, and the least and the greatest column they lie in. Two items of one asset that
/// hold the same geometry with other levels of detail shade the ground about them a step
/// differently (the renderer's dither), so "the same picture" is compared with a tolerance of
/// 2, and a part that is drawn or not differs by far more.
fn differences(a: &Picture, b: &Picture, tolerance: u8) -> (usize, usize, usize) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let (mut n, mut left, mut right) = (0usize, usize::MAX, 0usize);
    for (i, (pa, pb)) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        let far = (0..3).any(|k| pa[k].abs_diff(pb[k]) > tolerance);
        if far {
            n += 1;
            let x = i % a.width as usize;
            left = left.min(x);
            right = right.max(x);
        }
    }
    (n, left, right)
}

/// Two pictures show the same thing: no pixel differs by more than the dither.
fn same_picture(a: &[Picture], b: &[Picture], what: &str) {
    for (p, was) in a.iter().zip(b) {
        let (n, left, _) = differences(p, was, 2);
        assert_eq!(n, 0, "{what}: {n} pixels differ, from column {left}");
    }
}

#[test]
fn the_parse_leaves_a_hidden_node_out_of_every_level() {
    let bytes = threaded();
    let all = gamecraft_render::model::parse(&bytes, &|_: &str| None).unwrap();
    assert_eq!(
        (
            all.triangles_at(0),
            all.triangles_at(1),
            all.triangles_at(2)
        ),
        (Some(48), Some(36), Some(24))
    );
    let hidden =
        gamecraft_render::model::parse_hidden(&bytes, &|_: &str| None, &["Muzzle".to_string()])
            .unwrap();
    // The body alone, 12 triangles, at every level: the three muzzle nodes are not read.
    assert_eq!(
        (
            hidden.triangles_at(0),
            hidden.triangles_at(1),
            hidden.triangles_at(2)
        ),
        (Some(12), Some(12), Some(12))
    );
    // Part for part what the launcher without its muzzle device holds.
    let plain = gamecraft_render::model::parse(&plain(), &|_: &str| None).unwrap();
    assert_eq!(hidden.prims, plain.prims);
    // The levels of the file are the model's own (three, all drawn, nothing broken); only
    // their triangles are fewer. Its distances and its images are the model's own too.
    assert_eq!(hidden.lods.read.levels, 3);
    assert_eq!(hidden.lods.read.drawn, all.lods.read.drawn);
    assert_eq!(hidden.lods.read.triangles, [12, 12, 12]);
    assert!(
        hidden.lods.read.warnings.is_empty(),
        "{:?}",
        hidden.lods.read
    );
    assert_eq!(hidden.lods.read.file, all.lods.read.file);
    assert_eq!(hidden.images, all.images);
    // A name no node has changes nothing.
    assert_eq!(
        gamecraft_render::model::parse_hidden(&bytes, &|_: &str| None, &["Nothing".to_string()])
            .unwrap(),
        all
    );
    // Every node hidden: nothing is read, and no error (an item of it draws nothing).
    let nothing = gamecraft_render::model::parse_hidden(
        &bytes,
        &|_: &str| None,
        &["Body".to_string(), "Muzzle".to_string()],
    )
    .unwrap();
    assert!(nothing.prims.is_empty(), "{:?}", nothing.prims);
    assert_eq!(nothing.triangles_at(0), None);
    // The host reads the same declaration off the socket; the other model's socket declares
    // nothing.
    let sockets = measured_both();
    assert_eq!(
        sockets["models/launcher.glb"]["muzzle_thread"].hides,
        ["Muzzle"]
    );
    assert!(
        sockets["models/plain.glb"]["muzzle_thread"]
            .hides
            .is_empty()
    );
}

#[test]
fn a_mount_hides_the_nodes_its_socket_declares_at_every_level_and_taking_it_off_shows_them() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    provide_launcher(&mut r);
    let far = Camera {
        position: [0.6, 80.0, 500.0],
        target: [0.6, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    // The model from 2.5 m (its finest level), 4 m (the second), 10 m (the coarsest), and
    // its cell from 500 m (the merged far level, beyond the cell's 300 m).
    let shots = |r: &mut WorldRenderer, tag: &str| -> Vec<Picture> {
        let mut out = Vec::new();
        for (name, camera) in [
            ("lod0", looking(2.5)),
            ("lod1", looking(4.0)),
            ("lod2", looking(10.0)),
            ("far", far),
        ] {
            let p = picture(r, camera);
            save(&p, &format!("{tag}-{name}"));
            out.push(p);
        }
        out
    };
    const LAUNCHER: &str = "models/launcher.glb";
    const PLAIN: &str = "models/plain.glb";
    let (bare, hf) = launcher_world(LAUNCHER, false);
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let before = shots(&mut r, "bare");
    for (p, (level, triangles)) in before.iter().zip([(0, 48), (1, 36), (2, 24)]) {
        assert_eq!(drew(p, LAUNCHER), (level, triangles), "bare, level {level}");
    }
    assert_eq!(
        (before[3].stats.hlod.drawn, before[3].stats.hlod.triangles),
        (1, 24),
        "the far level merges the body and the muzzle device"
    );
    // The same model without its muzzle device: the pictures differ, and only at the muzzle
    // end (right of the middle).
    let (plain, _) = launcher_world(PLAIN, false);
    // The model has one level, so the component's two switch distances are more than it has
    // changes of level: said, and not used.
    let problems = r.sync(&plain, Some(&hf));
    assert!(
        problems.len() == 1
            && problems[0].starts_with("Model `models/plain.glb`: `lod_distances_m` gives 2"),
        "{problems:?}"
    );
    let without = shots(&mut r, "plain");
    for p in &without[..3] {
        let level = drew(p, PLAIN).0;
        assert_eq!(drew(p, PLAIN), (level, 12), "plain, level {level}");
    }
    // Seen from 2.5 m and from 4 m the difference is the muzzle device, right of the middle.
    // (From 10 m its shaded side is a few dark pixels, as the ground's: the counts say it.)
    for i in 0..2 {
        let (n, left, _) = differences(&without[i], &before[i], 2);
        assert!(
            n > 0 && left > 160,
            "{n} pixels differ, from column {left}: the muzzle device is at the muzzle end"
        );
    }
    assert_eq!(
        (without[3].stats.hlod.drawn, without[3].stats.hlod.triangles),
        (1, 12),
        "the far level merges the body alone"
    );

    // A suppressor on the muzzle thread: the socket hides the muzzle device, and what is drawn
    // is what the model without it draws, with the suppressor: the same picture, pixel for
    // pixel, at every level.
    let (mounted, _) = launcher_world(LAUNCHER, true);
    assert_eq!(r.sync(&mounted, Some(&hf)), Vec::<String>::new());
    let hidden = shots(&mut r, "mounted");
    for (p, level) in hidden.iter().zip([0, 1, 2]) {
        assert_eq!(drew(p, LAUNCHER), (level, 12), "mounted: the body alone");
    }
    assert_eq!(
        (hidden[3].stats.hlod.drawn, hidden[3].stats.hlod.triangles),
        (1, 12),
        "the far level merges the body alone"
    );
    let (plain_mounted, _) = launcher_world(PLAIN, true);
    assert_eq!(r.sync(&plain_mounted, Some(&hf)).len(), 1);
    let reference = shots(&mut r, "plain-mounted");
    same_picture(
        &reference,
        &hidden,
        "a hidden muzzle device leaves what a model without one draws",
    );

    // Taken off: the nodes are shown again, as before (to the dither), and where the model
    // without the muzzle device has none.
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let again = shots(&mut r, "again");
    same_picture(&again, &before, "shown again after unmounting");
    for (p, (level, triangles)) in again.iter().zip([(0, 48), (1, 36), (2, 24)]) {
        assert_eq!(
            drew(p, LAUNCHER),
            (level, triangles),
            "again, level {level}"
        );
    }
    assert_eq!(
        (again[3].stats.hlod.drawn, again[3].stats.hlod.triangles),
        (1, 24),
        "the far level merges the muzzle device again"
    );
    for i in 0..2 {
        let (n, left, _) = differences(&again[i], &without[i], 2);
        assert!(
            n > 0 && left > 160,
            "{n} pixels differ from the model without the muzzle device, from column {left}"
        );
    }
}

#[test]
fn a_mounted_launcher_and_a_bare_one_of_the_same_asset_each_draw_their_own_nodes() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    provide_launcher(&mut r);
    const LAUNCHER: &str = "models/launcher.glb";
    const PLAIN: &str = "models/plain.glb";
    // Both of them in the picture, from above their height: each farther than 3 m, at its
    // second level.
    let camera = Camera {
        position: [2.0, 1.0, 5.5],
        target: [1.9, 0.1, 0.0],
        fov_y_deg: 50.0,
    };
    // Left: a launcher with a suppressor on its muzzle thread. Right: a bare one.
    let (mut world, hf) = flat();
    world.set_model_sockets(measured_both());
    world
        .add_entity(launcher_entity("Mounted", [0.0; 3], LAUNCHER, true))
        .unwrap();
    world
        .add_entity(launcher_entity("Bare", [3.0, 0.0, 0.0], LAUNCHER, false))
        .unwrap();
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let p = picture(&mut r, camera);
    save(&p, "two-launchers");
    let rows: Vec<&gamecraft_render::ModelStats> = p
        .stats
        .models
        .iter()
        .filter(|m| m.asset == LAUNCHER)
        .collect();
    assert_eq!(rows.len(), 2, "one item for each, of the same asset");
    let mut triangles: Vec<u64> = rows
        .iter()
        .map(|row| {
            row.levels
                .iter()
                .filter(|l| l.instances > 0)
                .map(|l| l.triangles)
                .sum()
        })
        .collect();
    triangles.sort_unstable();
    // The mounted one is near (its finest level, the body alone); the bare one is farther
    // than 3 m (its second level: the body and the muzzle device).
    assert_eq!(triangles, [12, 36], "{triangles:?}");
    // What they draw is what a model without the muzzle device with a suppressor and a bare
    // launcher draw: the same picture.
    let (mut reference, _) = flat();
    reference.set_model_sockets(measured_both());
    reference
        .add_entity(launcher_entity("Mounted", [0.0; 3], PLAIN, true))
        .unwrap();
    reference
        .add_entity(launcher_entity("Bare", [3.0, 0.0, 0.0], LAUNCHER, false))
        .unwrap();
    assert_eq!(r.sync(&reference, Some(&hf)).len(), 1);
    let was = picture(&mut r, camera);
    save(&was, "two-launchers-reference");
    same_picture(&[was], &[p], "each launcher draws its own nodes");
}

#[test]
fn a_model_of_which_a_mount_hides_everything_draws_nothing() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // The launcher with a socket that hides its body and its muzzle device.
    let all = launcher(
        serde_json::json!({"gamecraft": {"hides": ["Body", "Muzzle"]}}),
        true,
    );
    r.provide_asset("models/all.glb", all.clone());
    r.provide_asset("models/suppressor.glb", suppressor());
    let (mut world, hf) = flat();
    let mut sockets = measured("models/all.glb", &all);
    for (asset, own) in measured("models/launcher.glb", &threaded()) {
        sockets.insert(asset, own);
    }
    world.set_model_sockets(sockets);
    world
        .add_entity(launcher_entity("All", [0.0; 3], "models/all.glb", true))
        .unwrap();
    let problems = r.sync(&world, Some(&hf));
    assert_eq!(problems, Vec::<String>::new(), "{problems:?}");
    let p = picture(&mut r, looking(2.5));
    save(&p, "all-hidden");
    assert!(
        centroid(&p, is_red).is_none() && centroid(&p, is_green).is_none(),
        "nothing of the model is drawn"
    );
    assert!(
        centroid(&p, is_blue).is_some(),
        "the suppressor on it is drawn"
    );
    assert!(
        p.stats.models.iter().all(|m| m.asset != "models/all.glb"),
        "no item of the model: {:?}",
        p.stats.models
    );
}

/// The vertices and indices of the prims of `data` with a material, as the renderer uploads
/// them: the room a model takes.
fn room(data: &gamecraft_render::model::ModelData) -> (u64, u64) {
    data.prims
        .iter()
        .filter(|p| data.materials.get(p.material).is_some())
        .fold((0, 0), |(v, i), p| {
            (v + p.positions.len() as u64, i + p.indices.len() as u64)
        })
}

#[test]
fn a_mounted_model_reserves_room_for_itself_its_variant_and_its_mount_once() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = launcher_world("models/launcher.glb", true);
    provide_launcher(&mut r);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    // Asked for once, before the uploads: the launcher as its file has it (four prims of a
    // cube's 36 vertices each, numbered, so 36 indices), again with its muzzle device left out
    // for the suppressor's socket (the body), and the suppressor (a cube): nine cubes.
    // `models/plain.glb` is handed over too, but shown by nobody.
    let launcher = gamecraft_render::model::parse(&threaded(), &|_: &str| None).unwrap();
    let without_muzzle = gamecraft_render::model::parse_hidden(
        &threaded(),
        &|_: &str| None,
        &["Muzzle".to_string()],
    )
    .unwrap();
    let suppressor = gamecraft_render::model::parse(&suppressor(), &|_: &str| None).unwrap();
    assert_eq!(r.reserved_meshes(), Some((324, 324)));
    let (lv, li) = room(&launcher);
    let (mv, mi) = room(&without_muzzle);
    let (sv, si) = room(&suppressor);
    assert_eq!(r.reserved_meshes(), Some((lv + mv + sv, li + mi + si)));
    assert_eq!(r.model_uploads(), 2);
    // Opened again with the suppressor off, and once more on: everything is on the GPU, the
    // variant included, so nothing is asked for.
    let (bare, hf) = launcher_world("models/launcher.glb", false);
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.reserved_meshes(), None);
    let (mounted, hf) = launcher_world("models/launcher.glb", true);
    assert_eq!(r.sync(&mounted, Some(&hf)), Vec::<String>::new());
    assert_eq!(r.reserved_meshes(), None);
    assert_eq!(r.model_uploads(), 2);
}

/// A body of [`rifle`]: its levels are `name_LOD0`, `_LOD1` and `_LOD2`, three nodes that
/// stand at the pivot `at` with their geometry about their own origin (a pack builds a
/// moving part so: an animation turns or slides the node there), and they share one material
/// per colour with the other bodies.
#[derive(Clone)]
struct Body {
    name: &'static str,
    at: [f64; 3],
    color: [f64; 3],
}

/// A rifle the way a pack builds one: every body a node per level beside the others at the
/// root of the scene, standing at its pivot; `socket_tube` with `declaration` on it.
fn rifle(declaration: serde_json::Value, bodies: &[Body]) -> Vec<u8> {
    let corners = cube();
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut meshes = Vec::new();
    let mut materials: Vec<([f64; 3], serde_json::Value)> = Vec::new();
    let mut nodes = Vec::new();
    let mut add = |name: String,
                   at: [f64; 3],
                   scale: [f64; 3],
                   cubes: Option<usize>,
                   color: Option<[f64; 3]>| {
        let mut node = serde_json::json!({"name": name, "translation": at});
        if let (Some(cubes), Some(color)) = (cubes, color) {
            let offset = bin.len();
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for b in 0..cubes {
                for p in &corners {
                    let p = [p[0] + b as f32, p[1], p[2]];
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                        bin.extend_from_slice(&p[k].to_le_bytes());
                    }
                }
            }
            views.push(serde_json::json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
            accessors.push(serde_json::json!({
                "bufferView": views.len() - 1, "componentType": 5126, "count": cubes * 36,
                "type": "VEC3", "min": lo, "max": hi,
            }));
            let material = match materials.iter().position(|(c, _)| *c == color) {
                Some(i) => i,
                None => {
                    materials.push((
                        color,
                        serde_json::json!({
                            "name": format!("m{}", materials.len()),
                            "pbrMetallicRoughness": {
                                "baseColorFactor": [color[0], color[1], color[2], 1.0],
                                "metallicFactor": 0.0,
                                "roughnessFactor": 0.9,
                            },
                        }),
                    ));
                    materials.len() - 1
                }
            };
            meshes.push(serde_json::json!({"primitives": [{
                "attributes": {"POSITION": accessors.len() - 1}, "material": material}]}));
            node["mesh"] = serde_json::json!(meshes.len() - 1);
            node["scale"] = serde_json::json!(scale);
        }
        if name == "socket_tube" && !declaration.is_null() {
            node["extras"] = declaration.clone();
        }
        nodes.push(node);
    };
    for body in bodies {
        for (level, (cubes, size)) in [(3usize, 0.1f64), (2, 0.1), (1, 0.12)]
            .into_iter()
            .enumerate()
        {
            add(
                format!("{}_LOD{level}", body.name),
                body.at,
                [size; 3],
                Some(cubes),
                Some(body.color),
            );
        }
    }
    add(
        "socket_tube".to_string(),
        [0.6, 0.15, 0.0],
        [1.0; 3],
        None,
        None,
    );
    let roots: Vec<usize> = (0..nodes.len()).collect();
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials.iter().map(|(_, m)| m.clone()).collect::<Vec<_>>(),
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The bodies of the rifle: a receiver, a stock and its lever (one material), a grip of the
/// stock's material that stays, and a sling ring.
fn bodies() -> Vec<Body> {
    vec![
        Body {
            name: "receiver",
            at: [0.0; 3],
            color: RED,
        },
        Body {
            name: "stock",
            at: [0.7, 0.1, 0.0],
            color: GREEN,
        },
        Body {
            name: "stock_lever",
            at: [0.75, 0.05, 0.0],
            color: GREEN,
        },
        Body {
            name: "grip",
            at: [0.3, -0.1, 0.0],
            color: GREEN,
        },
        Body {
            name: "stock_ring",
            at: [0.9, 0.1, 0.0],
            color: BLUE,
        },
    ]
}

/// The rifle with every body, its tube declaring that a stock mounted there hides the stock
/// and its lever; and the same rifle built without them.
fn full_and_bare() -> (Vec<u8>, Vec<u8>) {
    let bodies = bodies();
    let bare: Vec<Body> = bodies
        .iter()
        .filter(|b| b.name != "stock" && b.name != "stock_lever")
        .cloned()
        .collect();
    (
        rifle(
            serde_json::json!({"gamecraft": {"hides": ["stock", "stock_lever"]}}),
            &bodies,
        ),
        rifle(serde_json::Value::Null, &bare),
    )
}

#[test]
fn bodies_standing_at_their_pivots_are_hidden_at_every_level_sharing_their_materials() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    const RIFLE: &str = "models/rifle.glb";
    const BARE: &str = "models/bare.glb";
    const STOCK: &str = "models/waffle.glb";
    let (full, bare) = full_and_bare();
    // The file read without the stock and its lever is the rifle built without them, part for
    // part: the bodies that share a material are hidden one by one.
    let hidden = gamecraft_render::model::parse_hidden(
        &full,
        &|_: &str| None,
        &["stock".to_string(), "stock_lever".to_string()],
    )
    .unwrap();
    assert_eq!(
        hidden.prims,
        gamecraft_render::model::parse(&bare, &|_: &str| None)
            .unwrap()
            .prims
    );
    assert_eq!(
        (
            hidden.triangles_at(0),
            hidden.triangles_at(1),
            hidden.triangles_at(2)
        ),
        (Some(108), Some(72), Some(36))
    );
    r.provide_asset(RIFLE, full.clone());
    r.provide_asset(BARE, bare.clone());
    r.provide_asset(STOCK, suppressor());
    let mut sockets = measured(RIFLE, &full);
    for (asset, own) in measured(BARE, &bare) {
        sockets.insert(asset, own);
    }
    assert_eq!(sockets[RIFLE]["tube"].hides, ["stock", "stock_lever"]);
    let rifle_world = |asset: &'static str| -> (World, gamecraft_world::HeightField) {
        let (mut world, hf) = flat();
        world.set_model_sockets(sockets.clone());
        let model = Model {
            lod_distances_m: Some(vec![3.0, 6.0]),
            draw_distance_m: Some(300.0),
            attachments: vec![Attachment::new("tube", STOCK)],
            ..Model::of(asset)
        };
        world
            .add_entity(EntityDraft {
                name: "Rifle".into(),
                position: [0.0; 3],
                components: vec![Component::Model(model)],
                ..EntityDraft::default()
            })
            .unwrap();
        (world, hf)
    };
    let shots = |r: &mut WorldRenderer, tag: &str| -> Vec<Picture> {
        let far = Camera {
            position: [0.6, 80.0, 500.0],
            target: [0.6, 0.0, 0.0],
            fov_y_deg: 50.0,
        };
        let mut out = Vec::new();
        for (name, camera) in [
            ("lod0", looking(2.5)),
            ("lod1", looking(4.0)),
            ("lod2", looking(10.0)),
            ("far", far),
        ] {
            let p = picture(r, camera);
            save(&p, &format!("pivots-{tag}-{name}"));
            out.push(p);
        }
        out
    };
    // A stock on the tube: the stock and its lever are not drawn, at any level, nor in the
    // merged far level; what is drawn is what the rifle without them draws with the stock.
    let (mounted, hf) = rifle_world(RIFLE);
    assert_eq!(r.sync(&mounted, Some(&hf)), Vec::<String>::new());
    let hidden = shots(&mut r, "mounted");
    for (p, level) in hidden.iter().zip([0, 1, 2]) {
        assert_eq!(
            drew(p, RIFLE),
            (level, [108, 72, 36][level]),
            "level {level}"
        );
    }
    assert_eq!(
        (hidden[3].stats.hlod.drawn, hidden[3].stats.hlod.triangles),
        (1, 36),
        "the far level merges the receiver, the grip and the ring: {:?} {:?}",
        hidden[3].stats.hlod,
        hidden[3].problems
    );
    // The reference has three levels, so nothing is said of its distances.
    let (bare, _) = rifle_world(BARE);
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let reference = shots(&mut r, "reference");
    same_picture(
        &reference,
        &hidden,
        "the hidden stock and lever leave what a rifle without them draws",
    );
}
