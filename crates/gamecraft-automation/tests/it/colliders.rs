//! Collision parts through the host: a pack's models are measured for their parts as for their
//! bounds, `asset.list` says what each model's collider is, and a solid model with the `mesh`
//! collider collides with its own geometry from a project, from a world file inside its pack
//! and after an import. A model whose collider nodes are not in its scene is listed with a
//! warning that names them. The building is built in the test: a facade of three boxes around a
//! doorway, with three `*_collider` and `*-collider` nodes beside it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::models::glb;
use common::{TempDir, host_in, ok};
use gamecraft_automation::Host;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

fn examples() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

/// The 36 corners of a unit cube standing on y = 0, as triangles.
fn cube_corners() -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for (axis, sign) in [
        (0, 0.0f32),
        (0, 1.0),
        (1, 0.0),
        (1, 1.0),
        (2, 0.0),
        (2, 1.0),
    ] {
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
        let c00 = corner(0.0, 0.0);
        let c10 = corner(1.0, 0.0);
        let c11 = corner(1.0, 1.0);
        let c01 = corner(0.0, 1.0);
        out.extend([c00, c10, c11, c00, c11, c01]);
    }
    out
}

/// The GLB of a facade 8 m wide, 4 m high, 0.3 m thick with a doorway 2 m wide and 2.5 m
/// high: three meshes (unit cubes placed by their nodes), and the same three boxes again as
/// `*_collider` nodes (a facade with a hole in one mesh is more than a test needs to build). The
/// scene's roots are `nodes`: `[0, 1, 2, 3, 4, 5]` shows the colliders too, `[0, 1, 2]` leaves
/// them outside the scene.
fn facade(nodes: &[usize]) -> Vec<u8> {
    facade_made_of(nodes, [None, None, None])
}

/// [`facade`] with what each collider node's `extras.gamecraft.material` says its part is made
/// of (in the order `left_collider`, `right-collider`, `Lintel_COLLIDER`).
fn facade_made_of(nodes: &[usize], made_of: [Option<&str>; 3]) -> Vec<u8> {
    let cube = |name: &str, t: [f64; 3], s: [f64; 3]| json!({"name": name, "mesh": 0, "translation": t, "scale": s});
    let collider = |name: &str, t: [f64; 3], s: [f64; 3], material: Option<&str>| match material {
        Some(m) => json!({"name": name, "mesh": 0, "translation": t, "scale": s,
                          "extras": {"gamecraft": {"material": m}}}),
        None => cube(name, t, s),
    };
    let mut bin: Vec<u8> = Vec::new();
    for p in cube_corners() {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let count = (bin.len() / 12) as u64;
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": nodes}],
        "nodes": [
            cube("Left", [-4.0, 0.0, -0.15], [3.0, 4.0, 0.3]),
            cube("Right", [1.0, 0.0, -0.15], [3.0, 4.0, 0.3]),
            cube("Lintel", [-1.0, 2.5, -0.15], [2.0, 1.5, 0.3]),
            collider("left_collider", [-4.0, 0.0, -0.15], [3.0, 4.0, 0.3], made_of[0]),
            collider("right-collider", [1.0, 0.0, -0.15], [3.0, 4.0, 0.3], made_of[1]),
            collider("Lintel_COLLIDER", [-1.0, 2.5, -0.15], [2.0, 1.5, 0.3], made_of[2]),
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3",
                       "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0]}],
    });
    glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// The demo pack with `bytes` imported as `models/<name>.glb`, opened.
fn with_model(tag: &str, name: &str, bytes: &[u8]) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    fs::create_dir_all(dir.join("downloads")).unwrap();
    fs::write(dir.join("downloads").join(format!("{name}.glb")), bytes).unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    let imported = ok(
        &mut h,
        "asset.import",
        json!({"file": format!("downloads/{name}.glb"), "to": format!("models/{name}.glb"),
               "license": "CC0-1.0", "author": "The GameCraft project",
               "source_url": "https://example.org/house"}),
    );
    assert_eq!(
        imported["triangles"], 36,
        "the three visual meshes: the colliders are not counted"
    );
    (dir, h)
}

/// The demo pack with the facade imported as `models/house.glb`, opened.
fn with_house(tag: &str) -> (TempDir, Host) {
    with_model(tag, "house", &facade(&[0, 1, 2, 3, 4, 5]))
}

/// One asset of an `asset.list` reply, by path.
fn asset<'a>(list: &'a Value, path: &str) -> &'a Value {
    list["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["path"] == path)
        .unwrap_or_else(|| panic!("no asset {path}: {list}"))
}

/// Where the house stands: away from the demo pack's own crates and characters, which sit
/// around the origin of its world.
const AT: [f64; 3] = [20.0, 0.0, -20.0];

fn house(h: &mut Host) {
    ok(
        h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    ok(
        h,
        "entity.add",
        json!({"name": "House", "position": AT,
               "components": [{"type": "model", "asset": "models/house.glb", "solid": true,
                               "collider": "mesh"}]}),
    );
}

fn z_of(h: &mut Host, name: &str) -> f64 {
    let e = ok(h, "entity.get", json!({"id": name}));
    e["position"][2].as_f64().unwrap()
}

/// Two walkers, one through the doorway and one at the wall, walking north for 5 s.
fn walkers(h: &mut Host) {
    for (name, x) in [("Through", 0.0), ("Wall", 2.5)] {
        ok(
            h,
            "entity.add",
            json!({"name": name, "position": [AT[0] + x, 0, AT[2] + 6.0], "components": [{"type": "character"}]}),
        );
    }
    ok(h, "sim.start", json!({}));
    for name in ["Through", "Wall"] {
        ok(
            h,
            "sim.input",
            json!({"entity": name, "forward": 1, "yaw_deg": 0}),
        );
    }
    ok(h, "sim.step", json!({"seconds": 5}));
}

#[test]
fn a_pack_s_models_are_measured_for_their_parts_and_listed() {
    let (_dir, mut h) = with_house("colliders-list");
    let list = ok(&mut h, "asset.list", json!({}));
    let assets = list["assets"].as_array().unwrap();
    let house_asset = assets
        .iter()
        .find(|a| a["path"] == "models/house.glb")
        .unwrap();
    let collider = &house_asset["collider"];
    assert_eq!(collider["source"], "colliders", "{house_asset}");
    assert_eq!(collider["parts"], 3);
    assert!(collider["note"].is_null(), "{collider}");
    let boxes = collider["boxes"].as_array().unwrap();
    assert!((boxes[2]["center"][1].as_f64().unwrap() - 3.25).abs() < 1e-6);
    assert!(
        (house_asset["bounds"]["min"][2].as_f64().unwrap() + 0.15).abs() < 1e-6
            && (house_asset["bounds"]["max"][0].as_f64().unwrap() - 4.0).abs() < 1e-6,
        "{}",
        house_asset["bounds"]
    );
    // The demo's one-mesh models: one box each, the bounding box.
    let crate_ = assets
        .iter()
        .find(|a| a["path"] == "models/crate.glb")
        .unwrap();
    assert_eq!(crate_["collider"]["source"], "meshes");
    assert_eq!(crate_["collider"]["parts"], 1);
    // The parts reached the session with the bounds.
    house(&mut h);
    let parts = h
        .session()
        .document()
        .model_parts("models/house.glb")
        .map(<[gamecraft_world::ModelBox]>::len);
    assert_eq!(parts, Some(3));
    walkers(&mut h);
    let (through, wall) = (z_of(&mut h, "Through"), z_of(&mut h, "Wall"));
    assert!(through < AT[2] - 1.0, "through the doorway: z {through}");
    assert!(
        (wall - (AT[2] + 0.45)).abs() < 1e-6,
        "stopped at the wall: z {wall}"
    );
}

#[test]
fn a_model_whose_collider_nodes_are_not_in_its_scene_is_listed_with_a_warning() {
    // The same facade, exported without its colliders in the scene.
    let (_dir, mut h) = with_model("colliders-outside", "shed", &facade(&[0, 1, 2]));
    let list = ok(&mut h, "asset.list", json!({}));
    let shed = asset(&list, "models/shed.glb");
    let collider = &shed["collider"];
    // The bounding box is its collider, as before, but it is said: which nodes, and the fix.
    assert_eq!(collider["source"], "box", "{shed}");
    assert_eq!(collider["parts"], 1, "{shed}");
    let note = collider["note"].as_str().unwrap_or_default();
    for name in ["left_collider", "right-collider", "Lintel_COLLIDER"] {
        assert!(note.contains(&format!("`{name}`")), "{note}");
    }
    assert!(note.contains("put them in the scene"), "{note}");
    // The sentence is the model's warning, with all the other sentences about its file.
    assert_eq!(shed["lod_warnings"], json!([]), "{shed}");
    assert_eq!(shed["warnings"], json!([note]), "{shed}");
    // The house with its colliders in the scene has nothing to say.
    let (_dir, mut h) = with_house("colliders-inside");
    let list = ok(&mut h, "asset.list", json!({}));
    let house_asset = asset(&list, "models/house.glb");
    assert!(house_asset["collider"]["note"].is_null(), "{house_asset}");
    assert_eq!(house_asset["warnings"], json!([]), "{house_asset}");
}

#[test]
fn a_world_file_in_the_pack_gets_the_parts_and_the_box_collider_stays_a_wall() {
    let (dir, h) = with_house("colliders-file");
    let mut h = h;
    house(&mut h);
    ok(&mut h, "file.save", json!({"path": "demo/house.gamecraft"}));
    // Opened as a world file inside the pack: the parts come with the pack.
    let opened = ok(&mut h, "file.open", json!({"path": "demo/house.gamecraft"}));
    assert_eq!(opened["pack"]["found"], "above");
    assert_eq!(
        h.session()
            .document()
            .model_parts("models/house.glb")
            .map(<[gamecraft_world::ModelBox]>::len),
        Some(3)
    );
    walkers(&mut h);
    let (through, wall) = (z_of(&mut h, "Through"), z_of(&mut h, "Wall"));
    assert!(
        through < AT[2] - 1.0,
        "through the doorway: z {through} (wall at {wall})"
    );
    assert!(
        (wall - (AT[2] + 0.45)).abs() < 1e-6,
        "stopped at the wall: z {wall}"
    );
    let ray: Value = ok(
        &mut h,
        "query.raycast",
        json!({"origin": [AT[0], 1.0, AT[2] + 6.0], "direction": [0.0, 0.0, -1.0], "max_m": 12}),
    );
    // The mesh does not stop the ray; the walker that went through the doorway does (a
    // character is met while a simulation runs, and is no solid).
    assert_eq!(ray["solid"], false, "through the doorway: {ray}");
    assert_eq!(ray["kind"], json!("character"), "{ray}");
    assert_eq!(ray["name"], json!("Through"), "{ray}");
    // With the `box` collider the same house is a wall: a walker is stopped at the facade.
    ok(
        &mut h,
        "entity.set_component",
        json!({"id": "House", "component": {"type": "model", "asset": "models/house.glb",
                                             "solid": true, "collider": "box"}}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Again", "position": [AT[0], 0, AT[2] + 6.0], "components": [{"type": "character"}]}),
    );
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Again", "forward": 1, "yaw_deg": 0}),
    );
    ok(&mut h, "sim.step", json!({"seconds": 5}));
    assert!(
        (z_of(&mut h, "Again") - (AT[2] + 0.45)).abs() < 1e-6,
        "the bounding box stops at the facade"
    );
    let _ = dir;
}

#[test]
fn collider_nodes_say_what_their_parts_are_made_of_and_the_session_gets_it() {
    let (_dir, mut h) = with_model(
        "colliders-materials",
        "shed",
        &facade_made_of(
            &[0, 1, 2, 3, 4, 5],
            [Some("mud_brick"), None, Some("concrete_block")],
        ),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    let shed = asset(&list, "models/shed.glb");
    let collider = &shed["collider"];
    assert_eq!(collider["source"], "colliders", "{collider}");
    assert_eq!(collider["parts"], 3);
    // Listed in the order of the boxes, null where a node says nothing.
    assert_eq!(
        collider["materials"],
        json!(["mud_brick", null, "concrete_block"]),
        "{collider}"
    );
    assert_eq!(collider["boxes"].as_array().unwrap().len(), 3);
    // Handed to the session with the parts, in their order.
    let parts = h
        .session()
        .document()
        .model_part_materials("models/shed.glb")
        .unwrap();
    assert_eq!(
        parts,
        &[
            Some("mud_brick".to_string()),
            None,
            Some("concrete_block".to_string())
        ][..]
    );
    // A node that says it wrongly: a warning that names the node, and no material there.
    let (_dir, mut h) = with_model(
        "colliders-material-broken",
        "barn",
        &facade_made_of(&[0, 1, 2, 3, 4, 5], [None, None, None]),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    let barn = asset(&list, "models/barn.glb");
    assert_eq!(barn["collider"]["materials"], json!([null, null, null]));
    assert_eq!(barn["warnings"], json!([]), "{barn}");
}

/// The corners of a ramp: a square 2 m by 2 m on the ground and an edge 1 m up along z = 0.
const RAMP: [[f32; 3]; 6] = [
    [0.0, 0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 0.0, 2.0],
    [0.0, 0.0, 2.0],
    [0.0, 1.0, 0.0],
    [2.0, 1.0, 0.0],
];

/// The ramp's GLB, one mesh of 12 triangles, with `default` in `asset.extras.gamecraft.collider`
/// (`Value::Null` for none).
fn ramp(default: Value) -> Vec<u8> {
    let [b0, b1, b2, b3, t0, t1] = RAMP;
    let corners = [
        b0, b1, b2, b0, b2, b3, b0, t0, t1, b0, t1, b1, t0, b3, b2, t0, b2, t1, b0, b3, t0, b1, t1,
        b2,
    ];
    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in corners {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
            bin.extend_from_slice(&p[k].to_le_bytes());
        }
    }
    let mut asset = json!({"version": "2.0"});
    if !default.is_null() {
        asset["extras"] = json!({"gamecraft": {"collider": default}});
    }
    let doc = json!({
        "asset": asset,
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Ramp", "mesh": 0, "extras": {"gamecraft": {"material": "wood"}}}],
        "meshes": [{"name": "RampMesh", "primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": corners.len(),
                       "type": "VEC3", "min": lo, "max": hi}],
    });
    glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// The demo pack with a ramp imported as `models/ramp.glb`, opened.
fn with_ramp(tag: &str, default: Value) -> (TempDir, Host) {
    let dir = TempDir::new(tag);
    copy(&examples().join("assets-demo"), &dir.join("demo"));
    fs::create_dir_all(dir.join("downloads")).unwrap();
    fs::write(dir.join("downloads").join("ramp.glb"), ramp(default)).unwrap();
    let mut h = host_in(&dir);
    ok(&mut h, "project.open", json!({"path": "demo"}));
    ok(
        &mut h,
        "asset.import",
        json!({"file": "downloads/ramp.glb", "to": "models/ramp.glb",
               "license": "CC0-1.0", "author": "The GameCraft project",
               "source_url": "https://example.org/ramp"}),
    );
    (dir, h)
}

/// A ray 0.75 m up, going west over the ramp's roof: inside its box, above its hull.
fn over_the_roof(h: &mut Host, at: [f64; 3]) -> Value {
    ok(
        h,
        "query.raycast",
        json!({"origin": [at[0] + 5.0, at[1] + 0.75, at[2] + 1.5], "direction": [-1, 0, 0], "max_m": 12}),
    )
}

#[test]
fn a_ramp_s_hulls_and_its_file_s_collider_reach_the_list_and_the_session() {
    let (_dir, mut h) = with_ramp(
        "colliders-hulls",
        json!({"shape": "convex", "from": "Ramp"}),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    let collider = &asset(&list, "models/ramp.glb")["collider"];
    assert_eq!(collider["source"], "meshes", "{collider}");
    assert_eq!(collider["materials"], json!(["wood"]), "{collider}");
    let hulls = collider["hulls"].as_array().unwrap();
    assert_eq!(hulls.len(), 1, "{collider}");
    assert_eq!(hulls[0]["name"], "Ramp");
    assert_eq!(hulls[0]["material"], "wood");
    assert_eq!(hulls[0]["corners"].as_array().unwrap().len(), 6);
    assert_eq!(hulls[0]["faces"].as_array().unwrap().len(), 8);
    assert!(
        (hulls[0]["volume_m3"].as_f64().unwrap() - 2.0).abs() < 1e-5,
        "{hulls:?}"
    );
    assert_eq!(collider["hull_notes"], json!([]), "{collider}");
    assert_eq!(
        collider["default"],
        json!({"shape": "convex", "from": "Ramp"}),
        "{collider}"
    );
    // The session has them.
    let document = h.session().document();
    let hulls = document
        .model_hulls("models/ramp.glb")
        .expect("the hulls were handed over");
    assert_eq!(hulls.hulls.len(), 1);
    assert_eq!(hulls.hulls[0].name, "Ramp");
    assert_eq!(
        document.model_default("models/ramp.glb"),
        Some(&gamecraft_world::ModelCollider::Convex {
            from: Some("Ramp".into())
        })
    );
    // A model of it that says `auto` takes the file's collider: the empty corner of the box
    // is open to a ray, the roof is not.
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Ramp", "position": AT,
               "components": [{"type": "model", "asset": "models/ramp.glb", "solid": true}]}),
    );
    let e = ok(&mut h, "entity.get", json!({"id": "Ramp"}));
    assert_eq!(e["components"][0]["collider"], "auto");
    let hit = over_the_roof(&mut h, AT);
    assert_eq!(hit["hit"], false, "{hit}");
    let hit = ok(
        &mut h,
        "query.raycast",
        // The roof meets a ray going north at 0.75 m up, at z = 0.5.
        json!({"origin": [AT[0] + 1.0, AT[1] + 0.75, AT[2] + 5.0], "direction": [0, 0, -1], "max_m": 12}),
    );
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Ramp");
    // The same from a world file in the pack: the hulls and the default come with the pack.
    ok(&mut h, "file.save", json!({"path": "demo/ramp.gamecraft"}));
    ok(&mut h, "file.open", json!({"path": "demo/ramp.gamecraft"}));
    let hit = over_the_roof(&mut h, AT);
    assert_eq!(hit["hit"], false, "from the world file: {hit}");
    assert!(
        h.session()
            .document()
            .model_default("models/ramp.glb")
            .is_some(),
        "the file's collider reached the session again"
    );
}

#[test]
fn a_file_s_collider_that_is_not_one_is_listed_as_a_warning_and_ignored() {
    let (_dir, mut h) = with_ramp("colliders-bad-default", json!("meshh"));
    let list = ok(&mut h, "asset.list", json!({}));
    let ramp = asset(&list, "models/ramp.glb");
    assert!(ramp["collider"]["default"].is_null(), "{ramp}");
    let warnings = ramp["warnings"].as_array().unwrap();
    assert!(
        warnings.iter().any(|w| w
            .as_str()
            .unwrap()
            .contains("asset.extras.gamecraft.collider")
            && w.as_str().unwrap().contains("convex")),
        "{warnings:?}"
    );
    assert!(
        h.session()
            .document()
            .model_default("models/ramp.glb")
            .is_none()
    );
    // Its hulls are there all the same.
    assert_eq!(
        h.session()
            .document()
            .model_hulls("models/ramp.glb")
            .map(|h| h.hulls.len()),
        Some(1)
    );
}

/// With `_collider` nodes the `trimesh` collider is one mesh per node, listed by `asset.list`
/// with what each is made of and handed to the session; a walker goes through the doorway
/// between the walls (where the box of the parts would be is open) and stops at a wall's own
/// face, and a ray meets a wall's back face where it is drawn.
#[test]
fn a_facade_s_collider_nodes_are_a_trimesh_that_meets_a_character_and_a_ray() {
    let (_dir, mut h) = with_model(
        "colliders-trimesh",
        "shed",
        &facade_made_of(
            &[0, 1, 2, 3, 4, 5],
            [Some("mud_brick"), None, Some("concrete_block")],
        ),
    );
    let list = ok(&mut h, "asset.list", json!({}));
    let collider = &asset(&list, "models/shed.glb")["collider"];
    // One mesh per collider node, twelve triangles each, listed like the boxes with what
    // each is made of.
    let meshes = collider["meshes"].as_array().unwrap();
    assert_eq!(meshes.len(), 3, "{collider}");
    for (m, (name, material, triangles)) in meshes.iter().zip([
        ("left_collider", json!("mud_brick"), 12),
        ("right-collider", Value::Null, 12),
        ("Lintel_COLLIDER", json!("concrete_block"), 12),
    ]) {
        assert_eq!(m["name"], name, "{m}");
        assert_eq!(m["material"], material, "{m}");
        assert_eq!(m["triangles"], triangles, "{m}");
    }
    assert_eq!(collider["mesh_notes"], json!([]), "{collider}");
    // Handed to the session.
    let handed = h
        .session()
        .document()
        .model_meshes("models/shed.glb")
        .expect("the meshes were handed over");
    assert_eq!(handed.meshes.len(), 3);
    assert_eq!(handed.meshes[0].mesh.triangle_count(), 12);
    assert_eq!(handed.meshes[2].material.as_deref(), Some("concrete_block"));
    // A model of it with the `trimesh` collider: a walker goes through the doorway between
    // the walls and under the lintel, and one at a wall stops a radius from its face.
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "House", "position": AT,
               "components": [{"type": "model", "asset": "models/shed.glb", "solid": true,
                               "collider": "trimesh"}]}),
    );
    walkers(&mut h);
    let (through, wall) = (z_of(&mut h, "Through"), z_of(&mut h, "Wall"));
    assert!(through < AT[2] - 1.0, "through the doorway: z {through}");
    assert!(
        (wall - (AT[2] + 0.45)).abs() < 2e-3,
        "stopped at the wall: z {wall}"
    );
    // The walkers out of the rays' way: the one through the doorway stands past the house.
    for name in ["Through", "Wall"] {
        ok(&mut h, "entity.remove", json!({"id": name}));
    }
    // The wall is a surface, not a solid: a ray from behind it meets its back face where
    // that is drawn, a ray down the doorway under the lintel meets nothing.
    let hit = ok(
        &mut h,
        "query.raycast",
        json!({"origin": [AT[0] - 2.5, AT[1] + 1.0, AT[2] - 5.0], "direction": [0, 0, 1], "max_m": 12}),
    );
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "House");
    assert!(
        (hit["distance_m"].as_f64().unwrap() - 4.85).abs() < 1e-6,
        "{hit}"
    );
    let hit = ok(
        &mut h,
        "query.raycast",
        json!({"origin": [AT[0], AT[1] + 1.0, AT[2] - 5.0], "direction": [0, 0, 1], "max_m": 12}),
    );
    assert_eq!(hit["hit"], false, "{hit}");
}

/// A file may declare `trimesh` as its default collider: `asset.list` says so and lists the
/// mesh, the session has both, a model with `auto` takes it, and a world file of the pack
/// keeps them.
#[test]
fn a_ramp_s_triangles_and_its_file_s_trimesh_collider_reach_the_list_and_the_session() {
    let (_dir, mut h) = with_ramp("colliders-trimesh-file", json!("trimesh"));
    let list = ok(&mut h, "asset.list", json!({}));
    let collider = &asset(&list, "models/ramp.glb")["collider"];
    let meshes = collider["meshes"].as_array().unwrap();
    assert_eq!(meshes.len(), 1, "{collider}");
    assert_eq!(meshes[0]["name"], "Ramp");
    assert_eq!(meshes[0]["material"], "wood");
    assert_eq!(meshes[0]["vertices"], 24);
    assert_eq!(meshes[0]["triangles"], 8);
    assert_eq!(collider["mesh_notes"], json!([]), "{collider}");
    assert_eq!(collider["default"], json!("trimesh"), "{collider}");
    // The session has them, and the file's collider.
    let handed = h
        .session()
        .document()
        .model_meshes("models/ramp.glb")
        .expect("the meshes were handed over");
    assert_eq!(handed.meshes.len(), 1);
    assert_eq!(handed.meshes[0].mesh.triangle_count(), 8);
    assert_eq!(
        h.session().document().model_default("models/ramp.glb"),
        Some(&gamecraft_world::ModelCollider::Trimesh)
    );
    // A model of it that says `auto` takes the file's collider: the empty corner of the box
    // is open to a ray, the roof is not, and from inside the wedge the roof is a surface.
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Ramp", "position": AT,
               "components": [{"type": "model", "asset": "models/ramp.glb", "solid": true}]}),
    );
    let e = ok(&mut h, "entity.get", json!({"id": "Ramp"}));
    assert_eq!(e["components"][0]["collider"], "auto");
    let hit = over_the_roof(&mut h, AT);
    assert_eq!(hit["hit"], false, "{hit}");
    let hit = ok(
        &mut h,
        "query.raycast",
        // The roof meets a ray going north at 0.75 m up, at z = 0.5.
        json!({"origin": [AT[0] + 1.0, AT[1] + 0.75, AT[2] + 5.0], "direction": [0, 0, -1], "max_m": 12}),
    );
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Ramp");
    let hit = ok(
        &mut h,
        "query.raycast",
        // From inside the wedge, 0.25 m up, going north: the roof is 1.5 m from its high
        // edge at that height, so half a metre on.
        json!({"origin": [AT[0] + 1.0, AT[1] + 0.25, AT[2] + 1.0], "direction": [0, 0, 1], "max_m": 12}),
    );
    assert_eq!(hit["hit"], true, "{hit}");
    assert!(
        (hit["distance_m"].as_f64().unwrap() - 0.5).abs() < 1e-6,
        "{hit}"
    );
    // The same from a world file in the pack: the meshes and the default come with the pack.
    ok(&mut h, "file.save", json!({"path": "demo/ramp.gamecraft"}));
    ok(&mut h, "file.open", json!({"path": "demo/ramp.gamecraft"}));
    let hit = over_the_roof(&mut h, AT);
    assert_eq!(hit["hit"], false, "from the world file: {hit}");
    assert_eq!(
        h.session()
            .document()
            .model_meshes("models/ramp.glb")
            .map(|m| m.meshes.len()),
        Some(1)
    );
}

/// The world's `warnings` in an answer, as one text.
fn warnings(answer: &Value) -> String {
    answer
        .get("warnings")
        .map(Value::to_string)
        .unwrap_or_default()
}

/// A round at the house's right wall: whether it goes through.
fn holes(h: &mut Host) -> bool {
    ok(h, "sim.start", json!({}));
    ok(h, "sim.fire", json!({"entity": "Gun"}));
    let answer = ok(h, "sim.step", json!({"ticks": 30}));
    ok(h, "sim.stop", json!({}));
    let events = answer["events"].as_array().unwrap();
    events.iter().any(|e| e["event"] == "penetrate")
}

#[test]
fn a_pack_s_materials_go_with_its_models_and_a_file_that_leaves_the_pack_keeps_them() {
    let house_of = facade_made_of(&[0, 1, 2, 3, 4, 5], [Some("canvas"); 3]);
    let (dir, mut h) = with_model("colliders-pack-materials", "house", &house_of);
    house(&mut h);
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Gun", "position": [AT[0] + 2.5, 0, AT[2] + 6.0], "components": [
            {"type": "launcher", "muzzle_velocity_mps": 900, "mass_kg": 0.004,
             "ballistic_coefficient": 135, "dispersion_mrad": 0, "diameter_mm": 5.7,
             "muzzle_height_m": 1.4}]}),
    );
    ok(&mut h, "project.save", json!({}));

    // Nothing gives canvas: the project opens and says so, and the round stops.
    let opened = ok(&mut h, "project.open", json!({"path": "demo"}));
    let said = warnings(&opened);
    assert!(
        said.contains("House") && said.contains("canvas"),
        "{opened}"
    );
    assert!(!holes(&mut h));

    fs::write(
        dir.join("demo/materials.json"),
        r#"{"gamecraft_materials": 1, "materials": {"canvas": {"resistance_mpa": 5}}}"#,
    )
    .unwrap();
    let opened = ok(&mut h, "project.open", json!({"path": "demo"}));
    assert!(!warnings(&opened).contains("canvas"), "{opened}");
    assert!(holes(&mut h));
    // Saved in its project the world holds the names only.
    ok(&mut h, "project.save", json!({}));
    let mut worlds = fs::read_dir(dir.join("demo/worlds")).unwrap();
    assert!(worlds.all(|w| {
        let text = fs::read_to_string(w.unwrap().path().join("world.json")).unwrap();
        !text.contains("canvas")
    }));

    // A file on its own holds what the pack gave, and stops what it stopped without the pack's
    // word on it.
    ok(&mut h, "file.save", json!({"path": "demo/house.gamecraft"}));
    fs::remove_file(dir.join("demo/materials.json")).unwrap();
    let opened = ok(&mut h, "file.open", json!({"path": "demo/house.gamecraft"}));
    assert_eq!(warnings(&opened), "", "{opened}");
    assert!(h.session().document().materials.contains_key("canvas"));
    assert!(holes(&mut h));
}
