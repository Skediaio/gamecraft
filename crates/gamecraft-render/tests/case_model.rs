//! The spent case of a round that names a model of its own (`docs/design/clips.md`, *Loose
//! parts*; `Ammo::case`): the case is a node of the round's own asset, which no entity shows.
//! It is uploaded with the scene that names the round, so a shot costs no upload; one the scene
//! does not name (the round sits in a stowed magazine, or came later) is uploaded when its
//! first case flies. What is drawn is counted, and looked for in the picture: the case is red
//! and nothing else is, nor is it the magenta of the stand-in. The models are built in the
//! test. The picture is `out/case-model.png`. The tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`).

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_render::{
    Camera, LoosePart, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_sim::Sim;
use gamecraft_world::named::visit_named;
use gamecraft_world::{Component, EntityDraft, EntityId, Terrain, TerrainSource, World};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and share the device.
static SERIAL: Mutex<()> = Mutex::new(());

const WEAPON: &str = "models/weapon.glb";
const BRASS: &str = "models/cases/brass.glb";
const AT: [f64; 3] = [0.0, 1.0, 0.0];
const W: u32 = 480;
const H: u32 = 360;

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => {
            let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
            r.provide_asset(WEAPON, weapon());
            r.provide_asset(BRASS, brass());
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

/// A box of a model: its node's name, its size, where it stands and its colour.
type Part = (&'static str, [f32; 3], [f32; 3], [f32; 3]);

/// A model of boxes, a node each, and empty nodes (its sockets).
fn glb(parts: &[Part], sockets: &[(&str, [f32; 3])]) -> Vec<u8> {
    let (mut positions, mut normals) = (Vec::new(), Vec::new());
    for axis in 0..3 {
        for sign in [-1.0_f32, 1.0] {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |a: f32, b: f32| {
                let mut p = [0.0; 3];
                p[axis] = 0.5 * sign;
                p[u] = a * sign;
                p[v] = b;
                p
            };
            let [a, b, c, d] = [
                corner(-0.5, -0.5),
                corner(0.5, -0.5),
                corner(0.5, 0.5),
                corner(-0.5, 0.5),
            ];
            let mut normal = [0.0_f32; 3];
            normal[axis] = sign;
            for p in [a, b, c, a, c, d] {
                positions.push(p);
                normals.push(normal);
            }
        }
    }
    let count = positions.len();
    let bin: Vec<u8> = positions
        .iter()
        .chain(&normals)
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let mut nodes: Vec<Value> = parts
        .iter()
        .enumerate()
        .map(|(i, (name, size, at, _))| {
            json!({"name": name, "mesh": i, "scale": size, "translation": at})
        })
        .collect();
    nodes.extend(
        sockets
            .iter()
            .map(|(name, at)| json!({"name": format!("socket_{name}"), "translation": at})),
    );
    let doc = json!({
        "asset": {"version": "2.0"}, "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": (0..parts.len()).map(|i| json!({"primitives": [
            {"attributes": {"POSITION": 0, "NORMAL": 1}, "material": i}]})).collect::<Vec<_>>(),
        "materials": parts.iter().map(|(_, _, _, [r, g, b])| json!({"pbrMetallicRoughness": {
            "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.8}}))
            .collect::<Vec<_>>(),
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len() / 2},
                        {"buffer": 0, "byteOffset": bin.len() / 2, "byteLength": bin.len() / 2}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3",
             "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]},
            {"bufferView": 1, "componentType": 5126, "count": count, "type": "VEC3"}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A grey weapon with a blue case of its own in it and the port the cases come out of.
fn weapon() -> Vec<u8> {
    glb(
        &[
            ("body", [0.05, 0.08, 0.6], [0.0; 3], [0.4, 0.4, 0.4]),
            ("case", [0.01; 3], [0.0; 3], [0.0, 0.0, 0.9]),
        ],
        &[("eject_port", [0.03, 0.0, 0.0])],
    )
}

/// The model of a round's case: a red box, large enough to be counted in a picture.
fn brass() -> Vec<u8> {
    glb(
        &[("spent", [0.05, 0.05, 0.08], [0.0; 3], [0.9, 0.02, 0.02])],
        &[],
    )
}

fn component(value: Value) -> Component {
    serde_json::from_value(value).unwrap()
}

fn launcher(more: Value) -> Component {
    let mut launcher = json!({"type": "launcher", "rate_s": 0.1, "magazine": 5, "reload_s": 1.5,
        "dispersion_mrad": 0, "ejects": {"node": "case", "socket": "eject_port", "speed_mps": 1,
        "spin_rps": 1, "mass_kg": 0.01, "life_s": 10}});
    for (key, value) in more.as_object().unwrap() {
        launcher[key] = value.clone();
    }
    component(launcher)
}

/// The weapon on its own above flat ground, with a launcher, measured as a host measures it,
/// and a catalog of one round, whose case is a node of a model of its own.
fn world(launcher: Component, more: Vec<Component>) -> (World, EntityId) {
    let mut w = World::new("case", 1);
    w.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.cloud_cover = 0.0;
    let (mut sockets, mut nodes) = (BTreeMap::new(), BTreeMap::new());
    for (path, bytes) in [(WEAPON, weapon()), (BRASS, brass())] {
        let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
        sockets.insert(path.to_string(), summary.sockets);
        nodes.insert(path.to_string(), summary.node_parts);
    }
    w.set_model_sockets(sockets);
    w.set_model_nodes(nodes);
    w.set_ammo_catalog(vec![
        serde_json::from_value(
            json!({"id": "blank", "name": "a blank", "calibre": "standard",
            "fires": "blank", "case": {"asset": BRASS, "node": "spent"}}),
        )
        .unwrap(),
    ]);
    let mut components = vec![
        component(json!({"type": "model", "asset": WEAPON})),
        launcher,
    ];
    components.extend(more);
    let id = w
        .add_entity(EntityDraft {
            name: "Weapon".into(),
            position: AT,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (w, id)
}

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera: Camera {
            position: [0.6, 1.25, 0.6],
            target: [0.08, 1.0, 0.0],
            fov_y_deg: 40.0,
        },
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// How many pixels a case of 5 x 5 x 8 cm about 80 cm from the eye covers: some, and never
/// the picture (its node is scaled, and the scale is part of the case).
const CASE: std::ops::Range<usize> = 200..10_000;

/// How many pixels are the case's red.
fn red(p: &Picture) -> usize {
    p.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p.map(u32::from))
        .filter(|[r, g, b, _]| *r > 60 && *r > 2 * g && *r > 2 * b)
        .count()
}

/// A case in the air beside the weapon, as a host hands it over.
fn in_the_air(at: [f64; 3]) -> LoosePart {
    LoosePart {
        asset: BRASS.into(),
        node: "spent".into(),
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
        thrown: None,
    }
}

const BESIDE: [f64; 3] = [0.12, 1.0, 0.0];

#[test]
fn a_shot_draws_the_case_model_its_round_names() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (w, id) = world(launcher(json!({"ammo": "blank"})), Vec::new());
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(red(&picture(&mut r)), 0, "nothing red before the shot");
    let before = r.model_uploads();

    let mut sim = Sim::new(w).unwrap();
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    sim.step(5);
    let parts: Vec<LoosePart> = sim
        .loose_parts()
        .iter()
        .map(|p| LoosePart {
            asset: p.asset.clone(),
            node: p.node.clone(),
            position: p.pose.position,
            rotation: p.pose.rotation,
            thrown: None,
        })
        .collect();
    assert_eq!(parts.len(), 1, "{:?}", sim.problems());
    assert_eq!((&*parts[0].asset, &*parts[0].node), (BRASS, "spent"));
    r.set_loose_parts(parts);
    let shot = picture(&mut r);
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let png = encode_png(&shot.rgba, shot.width, shot.height).unwrap();
    std::fs::write(dir.join("case-model.png"), png).unwrap();
    println!("the case covers {} pixels", red(&shot));
    assert_eq!(r.loose_instances(), [1], "the case is drawn");
    assert!(CASE.contains(&red(&shot)), "{} red pixels", red(&shot));
    assert_eq!(before, 2, "the weapon and the case, before any shot");
    assert_eq!(r.model_uploads(), before, "the shot uploaded nothing");
}

#[test]
fn a_case_the_scene_does_not_name_is_uploaded_once_when_it_flies() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (w, _) = world(launcher(json!({})), Vec::new());
    r.sync(&w, None);
    let before = r.model_uploads();
    assert_eq!(before, 1, "the weapon alone");
    for step in 0..3 {
        r.set_loose_parts(vec![in_the_air(BESIDE)]);
        r.sync(&w, None);
        let shot = picture(&mut r);
        assert_eq!(r.loose_instances(), [1], "picture {step}");
        assert!(CASE.contains(&red(&shot)), "picture {step}: {}", red(&shot));
        assert_eq!(r.model_uploads(), before + 1, "picture {step}");
    }
}

/// The case's model stands in the world as a plain model too: resident, without its node as a
/// part of its own.
#[test]
fn a_case_whose_model_is_shown_whole_elsewhere_flies_too() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (mut w, _) = world(launcher(json!({})), Vec::new());
    w.add_entity(EntityDraft {
        name: "On show".into(),
        position: [0.0, 1.0, 20.0],
        components: vec![component(json!({"type": "model", "asset": BRASS}))],
        ..EntityDraft::default()
    })
    .unwrap();
    r.sync(&w, None);
    r.set_loose_parts(vec![in_the_air(BESIDE)]);
    picture(&mut r);
    let rebuilds = r.rebuild_count();
    for _ in 0..3 {
        r.sync(&w, None);
        let shot = picture(&mut r);
        assert_eq!(r.loose_instances(), [1]);
        assert!(CASE.contains(&red(&shot)), "{}", red(&shot));
    }
    assert!(
        r.rebuild_count() <= rebuilds + 1,
        "one build with the node apart"
    );
}

/// A file that is not there is asked for once and flies as nothing; when it comes, it flies.
#[test]
fn a_case_whose_file_comes_later_flies_from_then_on() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let late = "models/cases/late.glb";
    let (w, _) = world(launcher(json!({})), Vec::new());
    r.sync(&w, None);
    let part = LoosePart {
        asset: late.into(),
        ..in_the_air(BESIDE)
    };
    r.set_loose_parts(vec![part]);
    assert_eq!(red(&picture(&mut r)), 0);
    r.provide_asset(late, brass());
    r.sync(&w, None);
    let shot = picture(&mut r);
    assert!(CASE.contains(&red(&shot)), "{}", red(&shot));
}

/// Whatever names a model that a visible entity can come to show, that model is resident
/// after the sync (`visit_named` says what that is).
#[test]
fn every_model_a_visible_entity_names_is_resident() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let model = |name: &str| format!("models/{name}.glb");
    let names = ["body", "sight", "lens", "slot", "mount", "round"];
    for name in names {
        r.provide_asset(&model(name), brass());
    }
    let mut w = World::new("named", 1);
    w.set_ammo_catalog(vec![
        serde_json::from_value(
            json!({"id": "blank", "name": "a blank", "calibre": "standard",
            "fires": "blank", "case": {"asset": model("round")}}),
        )
        .unwrap(),
    ]);
    let id = w
        .add_entity(EntityDraft {
            name: "Bearer".into(),
            components: vec![
                component(json!({"type": "character"})),
                component(
                    json!({"type": "model", "asset": model("body"), "attachments": [
                    {"socket": "top", "asset": model("sight"), "attachments": [
                        {"socket": "eye", "asset": model("lens")}]}]}),
                ),
                component(json!({"type": "weapons", "slots": [{"name": "rifle",
                    "launcher": {"ammo": "blank"}, "model": model("slot"),
                    "attachments": [{"socket": "top", "asset": model("mount")}]}]})),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut named = BTreeSet::new();
    visit_named(&w, &w.entity(id).unwrap().components, &mut |file| {
        named.insert(file.path.to_string());
    });
    assert_eq!(named.len(), names.len(), "{named:?}");
    r.sync(&w, None);
    assert_eq!(r.model_uploads(), named.len() as u64, "{named:?}");
}
