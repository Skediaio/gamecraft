//! Collision from a model's own geometry through the commands (`collider: "mesh"`: the parts
//! come from the host) and shapes and models that collide but are not drawn (`visible: false`):
//! the file writes nothing for what is shown, the simulation and the rays keep a hidden one, a
//! model alone is hidden and shown by `entity.set`, and the command line of a model says which
//! collider it has.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, snapshot};
use gamecraft_engine::Session;
use gamecraft_world::{
    ConvexHull, ModelBounds, ModelBox, ModelCollider, ModelHull, ModelHulls, ModelMesh,
    ModelMeshes, Terrain, TerrainSource, TriMesh, World,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const HOUSE: &str = "models/house.glb";
const RUIN: &str = "models/ruin.glb";

/// A session of a flat terrain at height 0, 256 m square, 2 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

fn facade_parts() -> Vec<ModelBox> {
    vec![
        ModelBox {
            center: [-2.5, 2.0, 0.0],
            half: [1.5, 2.0, 0.15],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        },
        ModelBox {
            center: [2.5, 2.0, 0.0],
            half: [1.5, 2.0, 0.15],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        },
        ModelBox {
            center: [0.0, 3.25, 0.0],
            half: [1.0, 0.75, 0.15],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        },
    ]
}

fn bounds() -> ModelBounds {
    ModelBounds {
        min: [-4.0, 0.0, -0.15],
        max: [4.0, 4.0, 0.15],
    }
}

/// The session with a solid house model of the `mesh` collider and its bounds; the parts are
/// handed over later, as a host does when it has measured the asset.
fn house() -> Session {
    let mut s = flat();
    s.set_model_bounds(BTreeMap::from([(HOUSE.to_string(), bounds())]));
    s.run(
        "entity.add",
        &json!({"name": "House", "position": [0, 0, 0],
                 "components": [{"type": "model", "asset": "models/house.glb", "solid": true,
                                 "collider": "mesh"}]}),
    )
    .unwrap();
    s
}

fn z_of(s: &mut Session, name: &str) -> f64 {
    let e = s.run("entity.get", &json!({"id": name})).unwrap();
    e["position"][2].as_f64().unwrap()
}

fn walker(s: &mut Session, name: &str, at: [f64; 3]) -> Value {
    s.run(
        "entity.add",
        &json!({"name": name, "position": at, "components": [{"type": "character"}]}),
    )
    .unwrap()
}

fn ray(s: &mut Session, origin: [f64; 3], direction: [f64; 3]) -> Value {
    s.run(
        "query.raycast",
        &json!({"origin": origin, "direction": direction, "max_m": 12}),
    )
    .unwrap()
}

#[test]
fn a_mesh_collider_walks_through_the_doorway_and_a_ray_passes_the_opening() {
    let mut s = house();
    // Before the host measured the asset there is nothing to collide with, as for bounds.
    walker(&mut s, "Through", [0.0, 0.0, 6.0]);
    walker(&mut s, "Wall", [2.5, 0.0, 6.0]);
    s.run("sim.start", &json!({})).unwrap();
    for name in ["Through", "Wall"] {
        s.run(
            "sim.input",
            &json!({"entity": name, "forward": 1, "yaw_deg": 0}),
        )
        .unwrap();
    }
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    assert!(
        (z_of(&mut s, "Wall") - (6.0 - 1.6)).abs() < 1e-9,
        "through the wall: no parts yet"
    );
    // The host hands the parts over: from the next tick the walls stop the walker.
    s.set_model_parts(
        BTreeMap::from([(HOUSE.to_string(), facade_parts())]),
        BTreeMap::new(),
    );
    s.run("sim.input", &json!({"entity": "Wall", "yaw_deg": 180}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    s.run("sim.input", &json!({"entity": "Wall", "yaw_deg": 0}))
        .unwrap();
    s.run("sim.step", &json!({"seconds": 4})).unwrap();
    let z = z_of(&mut s, "Wall");
    assert!(
        (z - 0.45).abs() < 1e-9 || (z > 0.45 && z < 0.7),
        "stopped at the wall: z {z}"
    );
    // The other walker walks through the doorway.
    let z = z_of(&mut s, "Through");
    assert!(z < -1.0, "through the doorway: z {z}");
    // Rays: through the opening (the wall does not stop it; the walker beyond the doorway
    // is what it meets), and against the wall, beside the walker that stands at it.
    let hit = ray(&mut s, [0.0, 1.0, 6.0], [0.0, 0.0, -1.0]);
    assert_eq!(hit["solid"], false, "{hit}");
    assert_eq!(hit["kind"], json!("character"), "{hit}");
    assert_eq!(hit["name"], json!("Through"), "{hit}");
    let hit = ray(&mut s, [2.0, 1.0, 6.0], [0.0, 0.0, -1.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert!(
        (hit["distance_m"].as_f64().unwrap() - 5.85).abs() < 1e-9,
        "{hit}"
    );
    assert_eq!(hit["name"], "House");
    let hit = ray(&mut s, [0.0, 3.0, 6.0], [0.0, 0.0, -1.0]);
    assert_eq!(hit["hit"], true, "the lintel: {hit}");
    // While editing too (the document's index).
    let mut edit = house();
    edit.set_model_bounds(BTreeMap::from([(HOUSE.to_string(), bounds())]));
    edit.set_model_parts(
        BTreeMap::from([(HOUSE.to_string(), facade_parts())]),
        BTreeMap::new(),
    );
    assert_eq!(
        ray(&mut edit, [0.0, 1.0, 6.0], [0.0, 0.0, -1.0])["hit"],
        false
    );
    assert_eq!(
        ray(&mut edit, [3.0, 1.0, 6.0], [0.0, 0.0, -1.0])["hit"],
        true
    );
}

#[test]
fn the_collider_is_the_component_s_and_the_file_and_the_list_say_it() {
    let mut s = flat();
    s.run(
        "entity.add",
        &json!({"name": "House", "position": [0, 0, 0],
                 "components": [{"type": "model", "asset": "models/house.glb", "solid": true,
                                 "collider": "mesh"}]}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "House"})).unwrap();
    assert_eq!(e["components"][0]["collider"], "mesh");
    let text = s.document().to_json().unwrap();
    assert!(text.contains(r#""collider": "mesh""#), "{text}");
    // A collider left out is `auto`: the collider of the asset's file, else its box.
    s.run(
        "entity.add",
        &json!({"name": "Crate", "position": [10, 0, 0],
                 "components": [{"type": "model", "asset": "models/crate.glb"}]}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Crate"})).unwrap();
    assert_eq!(e["components"][0]["collider"], "auto");
    let text = s.document().to_json().unwrap();
    assert_eq!(text.matches("\"collider\": \"mesh\"").count(), 1, "{text}");
    assert_eq!(text.matches("\"collider\": \"auto\"").count(), 1, "{text}");
    // Only the colliders are accepted, and the nearest is named.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "X", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/x.glb", "collider": "meshh"}]}),
        &["collider", "mesh"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "X", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/x.glb", "collider": 3}]}),
        &["collider"],
    );
    let list = s.run("component.list", &json!({})).unwrap();
    let model = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "model")
        .unwrap();
    let collider = model["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "collider")
        .unwrap();
    assert!(
        collider["doc"].as_str().unwrap().contains("mesh"),
        "{collider}"
    );
    // Parts are derived data: setting them changes no revision and is not undone.
    let rev = s.revision();
    s.set_model_parts(
        BTreeMap::from([(HOUSE.to_string(), facade_parts())]),
        BTreeMap::new(),
    );
    assert_eq!(s.revision(), rev);
    assert_eq!(s.document().to_json().unwrap(), text);
    assert_eq!(
        s.document().model_parts(HOUSE).map(<[ModelBox]>::len),
        Some(3)
    );
    // A part that is not finite is not taken.
    s.set_model_parts(
        BTreeMap::from([(
            HOUSE.to_string(),
            vec![ModelBox {
                center: [f64::NAN, 0.0, 0.0],
                half: [1.0; 3],
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                roll_deg: 0.0,
            }],
        )]),
        BTreeMap::new(),
    );
    assert_eq!(s.document().model_parts(HOUSE), None);
}

#[test]
fn a_hidden_shape_collides_rays_and_is_written_only_when_hidden() {
    let mut s = flat();
    s.run(
        "entity.add",
        &json!({"name": "Curb", "position": [0, 0, 0],
                 "components": [{"type": "shape", "kind": "box", "size": [6, 1, 0.5], "visible": false}]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Wall", "position": [0, 0, -4],
                 "components": [{"type": "shape", "kind": "box", "size": [6, 1, 0.5]}]}),
    )
    .unwrap();
    let text = s.document().to_json().unwrap();
    assert!(text.contains(r#""visible": false"#), "{text}");
    assert_eq!(
        text.matches("\"visible\"").count(),
        1,
        "a visible shape writes nothing"
    );
    let e = s.run("entity.get", &json!({"id": "Curb"})).unwrap();
    assert_eq!(e["components"][0]["visible"], false);
    // A shown shape has no `visible` in the file form: the default is left out.
    let e = s.run("entity.get", &json!({"id": "Wall"})).unwrap();
    assert!(e["components"][0].get("visible").is_none(), "{e}");
    // Shown and hidden again: the text follows.
    s.run("entity.set", &json!({"id": "Curb", "visible": true}))
        .unwrap();
    assert!(!s.document().to_json().unwrap().contains("\"visible\""));
    s.run("entity.set", &json!({"id": "Curb", "visible": false}))
        .unwrap();
    assert!(
        s.document()
            .to_json()
            .unwrap()
            .contains(r#""visible": false"#)
    );
    // The simulation and the rays keep it.
    let hit = ray(&mut s, [0.0, 0.5, 6.0], [0.0, 0.0, -1.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Curb");
    assert!(
        (hit["distance_m"].as_f64().unwrap() - 5.75).abs() < 1e-9,
        "{hit}"
    );
    walker(&mut s, "Walker", [0.0, 0.0, 6.0]);
    s.run("sim.start", &json!({})).unwrap();
    s.run(
        "sim.input",
        &json!({"entity": "Walker", "forward": 1, "yaw_deg": 0}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 4})).unwrap();
    assert!(
        (z_of(&mut s, "Walker") - 0.55).abs() < 1e-9,
        "stopped by the hidden curb"
    );
    // Prefab children take it too, and a spawn keeps it.
    let mut p = flat();
    p.run("prefab.add", &json!({
        "id": "gate", "children": [
            {"name": "Post", "offset": [0, 0, 0], "components": [{"type": "shape", "kind": "box", "size": [0.2, 1.5, 0.2]}]},
            {"name": "Bar", "offset": [0, 1.2, 0], "components": [{"type": "shape", "kind": "box", "size": [2, 0.1, 0.1], "visible": false}]}
        ]}))
        .unwrap();
    p.run(
        "prefab.spawn",
        &json!({"prefab": "gate", "position": [20, 0, 20]}),
    )
    .unwrap();
    let e = p.run("entity.find", &json!({"name": "Bar"})).unwrap();
    let id = e["entities"][0]["id"].clone();
    let e = p.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"][0]["visible"], false, "{e}");
    // Bad values name the parameter.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "X", "position": [0, 0, 0],
               "components": [{"type": "shape", "kind": "box", "visible": "no"}]}),
        &["components[0]", "shape", "visible"],
    );
    refuse(
        &mut s,
        "entity.set",
        json!({"id": "Walker", "visible": "no"}),
        &["`visible` must be boolean"],
    );
    // A character is shown or hidden too (the unseen driver of a car, 2026-12-07); an
    // entity with none of what `visible` shows is refused, and says so.
    s.run("entity.set", &json!({"id": "Walker", "visible": true}))
        .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Note", "position": [0, 0, 0]}),
    )
    .unwrap();
    refuse(
        &mut s,
        "entity.set",
        json!({"id": "Note", "visible": true}),
        &["no shape or model", "no character either"],
    );
    let _ = snapshot(&s);
}

const CRATE: &str = "models/crate.glb";

/// The bounds of the crate's asset: a cube of 1 m standing on the origin.
fn crate_bounds() -> ModelBounds {
    ModelBounds {
        min: [-0.5, 0.0, -0.5],
        max: [0.5, 1.0, 0.5],
    }
}

/// The session with one solid crate model at the origin, and nothing else.
fn yard() -> Session {
    let mut s = flat();
    s.set_model_bounds(BTreeMap::from([(CRATE.to_string(), crate_bounds())]));
    // The crate's collider spelled out, as a world file of the engine writes it: left out, a
    // model says `auto` (2026-12-07), which is other text and so another state hash.
    s.run(
        "entity.add",
        &json!({"name": "Crate", "position": [0, 0, 0],
                 "components": [{"type": "model", "asset": "models/crate.glb", "solid": true,
                                 "collider": "box"}]}),
    )
    .unwrap();
    s
}

/// The crate's model component, as `entity.get` answers it.
fn crate_model(s: &mut Session) -> Value {
    let e = s.run("entity.get", &json!({"id": "Crate"})).unwrap();
    e["components"][0].clone()
}

#[test]
fn a_model_alone_is_hidden_and_shown_by_entity_set() {
    let mut s = yard();
    let shown = s.document().to_json().unwrap();
    assert!(!shown.contains("\"visible\""), "{shown}");
    // Hidden: no longer refused for an entity whose only component is a model.
    s.run("entity.set", &json!({"id": "Crate", "visible": false}))
        .unwrap();
    assert_eq!(crate_model(&mut s)["visible"], false);
    let hidden = s.document().to_json().unwrap();
    assert_eq!(hidden.matches("\"visible\": false").count(), 1, "{hidden}");
    // Hidden, it still counts for rays.
    let hit = ray(&mut s, [0.0, 0.5, 6.0], [0.0, 0.0, -1.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Crate");
    assert!(
        (hit["distance_m"].as_f64().unwrap() - 5.5).abs() < 1e-9,
        "{hit}"
    );
    // Shown again: the text is the one from before, to the character.
    s.run("entity.set", &json!({"id": "Crate", "visible": true}))
        .unwrap();
    // A shown model has no `visible`, as a shown shape has none: the default is left out.
    assert!(crate_model(&mut s).get("visible").is_none());
    assert_eq!(s.document().to_json().unwrap(), shown);
    // One undo step each way.
    s.undo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), hidden);
    s.undo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), shown);
    s.redo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), hidden);
    // A running world takes it too: the walker is stopped by the hidden crate, and the
    // document is untouched until the running world is kept.
    walker(&mut s, "Walker", [0.0, 0.0, 6.0]);
    s.run("entity.set", &json!({"id": "Crate", "visible": true}))
        .unwrap();
    let before_play = s.document().to_json().unwrap();
    assert!(!before_play.contains("\"visible\""), "{before_play}");
    s.run("sim.start", &json!({})).unwrap();
    s.run("entity.set", &json!({"id": "Crate", "visible": false}))
        .unwrap();
    assert_eq!(crate_model(&mut s)["visible"], false);
    s.run(
        "sim.input",
        &json!({"entity": "Walker", "forward": 1, "yaw_deg": 0}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 4})).unwrap();
    let z = z_of(&mut s, "Walker");
    assert!(
        (z - 0.8).abs() < 1e-9 || (z > 0.8 && z < 1.0),
        "stopped by the hidden crate: z {z}"
    );
    s.run("sim.stop", &json!({"keep": false})).unwrap();
    assert_eq!(s.document().to_json().unwrap(), before_play);
    // Kept: the hidden crate is in the document, as one undo step.
    s.run("sim.start", &json!({})).unwrap();
    s.run("entity.set", &json!({"id": "Crate", "visible": false}))
        .unwrap();
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert_eq!(crate_model(&mut s)["visible"], false);
    s.undo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), before_play);
    // Bad values name the parameter, and change nothing.
    refuse(
        &mut s,
        "entity.set",
        json!({"id": "Crate", "visible": "no"}),
        &["`visible` must be boolean"],
    );
}

#[test]
fn visible_leaves_a_collision_helper_beside_a_model_as_it_is() {
    let mut s = flat();
    s.run(
        "entity.add",
        &json!({"name": "Car", "position": [0, 0, 0],
        "components": [
            {"type": "model", "asset": "models/crate.glb"},
            {"type": "shape", "kind": "box", "size": [4, 1.5, 2], "visible": false}
        ]}),
    )
    .unwrap();
    let helper_hidden = s.document().to_json().unwrap();
    assert_eq!(
        helper_hidden.matches("\"visible\": false").count(),
        1,
        "{helper_hidden}"
    );
    let car = |s: &mut Session| s.run("entity.get", &json!({"id": "Car"})).unwrap();
    // Shown: the model is shown (it writes nothing) and the helper stays hidden.
    s.run("entity.set", &json!({"id": "Car", "visible": true}))
        .unwrap();
    assert_eq!(s.document().to_json().unwrap(), helper_hidden);
    // Hidden: the model hides; the helper is not touched.
    s.run("entity.set", &json!({"id": "Car", "visible": false}))
        .unwrap();
    let e = car(&mut s);
    assert_eq!(e["components"][0]["visible"], false, "{e}");
    assert_eq!(e["components"][1]["visible"], false, "{e}");
    assert_eq!(
        s.document()
            .to_json()
            .unwrap()
            .matches("\"visible\": false")
            .count(),
        2
    );
    // Hidden, the entity still counts for rays: its helper is hit.
    let hit = ray(&mut s, [0.0, 0.5, 6.0], [0.0, 0.0, -1.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Car");
    assert!(
        (hit["distance_m"].as_f64().unwrap() - 5.0).abs() < 1e-9,
        "{hit}"
    );
    // Shown again: the model comes back and the helper stays as it was.
    s.run("entity.set", &json!({"id": "Car", "visible": true}))
        .unwrap();
    let e = car(&mut s);
    assert!(e["components"][0].get("visible").is_none(), "{e}");
    assert_eq!(e["components"][1]["visible"], false, "{e}");
    assert_eq!(s.document().to_json().unwrap(), helper_hidden);
    // The helper itself changes as any field of a shape.
    s.run(
        "entity.set_component",
        &json!({"id": "Car", "component": {"type": "shape", "kind": "box", "size": [4, 1.5, 2]}}),
    )
    .unwrap();
    assert!(!s.document().to_json().unwrap().contains("\"visible\""));
}

/// The hash of `yard` with a house beside the crate, as it was before a model could be hidden
/// (2026-11-26): a world that never sets `visible` keeps its state hash.
const YARD_HASH: &str = "30885157aec25767";

#[test]
fn a_world_that_never_hides_a_model_keeps_its_state_hash() {
    let mut s = yard();
    s.set_model_bounds(BTreeMap::from([
        (CRATE.to_string(), crate_bounds()),
        (HOUSE.to_string(), bounds()),
    ]));
    s.run(
        "entity.add",
        &json!({"name": "House", "position": [20, 0, 0],
                 "components": [{"type": "model", "asset": "models/house.glb", "solid": true,
                                 "collider": "mesh"}]}),
    )
    .unwrap();
    let started = s.run("sim.start", &json!({})).unwrap();
    assert_eq!(started["hash"], json!(YARD_HASH));
    s.run("sim.stop", &json!({"keep": false})).unwrap();
    // Hidden and shown again is the world never touched.
    s.run("entity.set", &json!({"id": "Crate", "visible": false}))
        .unwrap();
    s.run("entity.set", &json!({"id": "Crate", "visible": true}))
        .unwrap();
    let started = s.run("sim.start", &json!({})).unwrap();
    assert_eq!(started["hash"], json!(YARD_HASH));
}

const RAMP: &str = "models/ramp.glb";

/// A ramp 2 m by 2 m: flat on top from z = 0 to z = 2 at the height `z / 2`, 1 m high at
/// its near edge. The box around it is 2 x 1 x 2 m: everything above the roof towards its far
/// edge is the empty corner.
fn ramp_points() -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
        [0.0, 1.0, 0.0],
        [2.0, 1.0, 0.0],
    ]
}

fn ramp_bounds() -> ModelBounds {
    ModelBounds {
        min: [0.0, 0.0, 0.0],
        max: [2.0, 1.0, 2.0],
    }
}

/// The hull of the ramp as the host measured it.
fn ramp_hulls() -> BTreeMap<String, ModelHulls> {
    BTreeMap::from([(
        RAMP.to_string(),
        ModelHulls {
            hulls: vec![ModelHull {
                name: "Ramp".into(),
                material: Some("wood".into()),
                hull: ConvexHull::build(&ramp_points()).unwrap(),
            }],
            notes: Vec::new(),
        },
    )])
}

/// A ray 0.75 m up from 5 m east, going west: over the ramp's roof, inside its box.
fn over_the_roof(s: &mut Session, at: [f64; 3]) -> Value {
    ray(
        s,
        [at[0] + 5.0, at[1] + 0.75, at[2] + 1.5],
        [-1.0, 0.0, 0.0],
    )
}

#[test]
fn a_convex_collider_meets_the_hulls_the_host_hands_over() {
    let mut s = flat();
    s.set_model_bounds(BTreeMap::from([(RAMP.to_string(), ramp_bounds())]));
    s.run(
        "entity.add",
        &json!({"name": "Ramp", "position": [0, 0, 0],
                 "components": [{"type": "model", "asset": "models/ramp.glb", "solid": true,
                                 "collider": {"shape": "convex", "from": "Ramp"}}]}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Ramp"})).unwrap();
    assert_eq!(
        e["components"][0]["collider"],
        json!({"shape": "convex", "from": "Ramp"})
    );
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("\"shape\": \"convex\"") && text.contains("\"from\": \"Ramp\""),
        "{text}"
    );
    // Until the host hands the hulls over, the box is the collider, as for the parts.
    let hit = over_the_roof(&mut s, [0.0; 3]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Ramp");
    // Handed over: derived data, no revision, nothing in the text; the empty corner is open.
    let rev = s.revision();
    s.set_model_hulls(ramp_hulls());
    assert_eq!(s.revision(), rev);
    assert_eq!(s.document().to_json().unwrap(), text);
    assert_eq!(s.document().model_hulls_of(RAMP, Some("Ramp")).len(), 1);
    let hit = over_the_roof(&mut s, [0.0; 3]);
    assert_eq!(hit["hit"], false, "{hit}");
    // The roof is still there: a ray going north at 0.75 m up meets it at z = 0.5, where
    // the slope is that high (what a hull is made of is what a projectile meets: the sim's
    // own tests say so).
    let hit = ray(&mut s, [1.0, 0.75, 5.0], [0.0, 0.0, -1.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Ramp");
    // The same while playing, and taken back the same way.
    s.run("sim.start", &json!({})).unwrap();
    let hit = over_the_roof(&mut s, [0.0; 3]);
    assert_eq!(hit["hit"], false, "{hit}");
    s.set_model_hulls(BTreeMap::new());
    let hit = over_the_roof(&mut s, [0.0; 3]);
    assert_eq!(hit["hit"], true, "{hit}");
    // A hull that is not one is not taken: the box, and the note stays.
    s.set_model_hulls(ramp_hulls());
    s.run("sim.stop", &json!({})).unwrap();
    assert_eq!(s.document().model_hulls_of(RAMP, None).len(), 1);
    // The list of components says what the collider can be.
    let list = s.run("component.list", &json!({})).unwrap();
    let model = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "model")
        .unwrap();
    let collider = model["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "collider")
        .unwrap();
    let doc = collider["doc"].as_str().unwrap();
    assert!(doc.contains("convex") && doc.contains("auto"), "{collider}");
}

/// The triangles of an L-shaped wall 3 m high as the host read them from the file: one side
/// along x from 0 to 6 at z = 0, one along z from 0 to 6 at x = 0, four triangles. The box
/// around it is 6 by 6 m; its quadrant with x > 0 and z > 0 is free.
fn ruin_meshes() -> BTreeMap<String, ModelMeshes> {
    let (h, k) = (3.0, 6.0);
    let corners = [
        [0.0, 0.0, 0.0],
        [k, 0.0, 0.0],
        [k, h, 0.0],
        [0.0, h, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, 0.0, k],
        [0.0, h, k],
        [0.0, h, 0.0],
    ];
    BTreeMap::from([(
        RUIN.to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "Ruin_collider".into(),
                material: Some("stone".into()),
                mesh: TriMesh::new(corners.to_vec(), vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7]),
            }],
            notes: Vec::new(),
        },
    )])
}

fn ruin_bounds() -> ModelBounds {
    ModelBounds {
        min: [0.0, 0.0, 0.0],
        max: [6.0, 3.0, 6.0],
    }
}

/// The collider is the triangles the host hands over, not the box. As `box` still does, a ray
/// east from inside the free quadrant of the L's box starts in the solid; handed over, the
/// quadrant is open and the wall is where its triangles are, while editing and while playing,
/// and the document never says so (derived data, no revision).
#[test]
fn a_trimesh_collider_meets_the_triangles_the_host_hands_over() {
    let mut s = flat();
    s.set_model_bounds(BTreeMap::from([(RUIN.to_string(), ruin_bounds())]));
    s.run(
        "entity.add",
        &json!({"name": "Ruin", "position": [0, 0, 0],
                 "components": [{"type": "model", "asset": "models/ruin.glb", "solid": true,
                                 "collider": "trimesh"}]}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Ruin"})).unwrap();
    assert_eq!(e["components"][0]["collider"], "trimesh");
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"collider\": \"trimesh\""), "{text}");
    // Until the host hands the triangles over, the box is the collider: a ray east through
    // the free quadrant starts inside it and is stopped at once.
    let hit = ray(&mut s, [3.0, 1.0, 3.0], [1.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Ruin");
    // Handed over: derived data, no revision, nothing in the text; the quadrant is open and
    // the wall is where its triangles are.
    let rev = s.revision();
    s.set_model_meshes(ruin_meshes());
    assert_eq!(s.revision(), rev);
    assert_eq!(s.document().to_json().unwrap(), text);
    assert_eq!(s.document().model_meshes_of(RUIN).len(), 1);
    let hit = ray(&mut s, [3.0, 1.0, 3.0], [1.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], false, "{hit}");
    let hit = ray(&mut s, [3.0, 1.0, -5.0], [0.0, 0.0, 1.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Ruin");
    assert!(
        (hit["distance_m"].as_f64().unwrap() - 5.0).abs() < 1e-9,
        "{hit}"
    );
    // The same while playing, and taken back the same way.
    s.run("sim.start", &json!({})).unwrap();
    let hit = ray(&mut s, [3.0, 1.0, 3.0], [1.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], false, "{hit}");
    s.set_model_meshes(BTreeMap::new());
    let hit = ray(&mut s, [3.0, 1.0, 3.0], [1.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    s.run("sim.stop", &json!({})).unwrap();
    // The list of components says the collider can be a trimesh.
    let list = s.run("component.list", &json!({})).unwrap();
    let model = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "model")
        .unwrap();
    let collider = model["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "collider")
        .unwrap();
    let doc = collider["doc"].as_str().unwrap();
    assert!(doc.contains("trimesh"), "{collider}");
    // A model with a body is refused the collider: the field, the collider and the way out.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Deck", "position": [20, 3, 20],
               "components": [{"type": "model", "asset": "models/ruin.glb", "solid": true,
                               "collider": "trimesh"}, {"type": "body"}]}),
        &["model.collider", "trimesh", "`convex`"],
    );
    // `trimesh` is written back as it was read: the text round-trips.
    let again = Session::new(World::from_json(&text).unwrap());
    assert_eq!(again.document().to_json().unwrap(), text);
}

#[test]
fn a_model_saying_auto_takes_the_collider_of_its_file() {
    let mut s = flat();
    s.set_model_bounds(BTreeMap::from([(RAMP.to_string(), ramp_bounds())]));
    s.set_model_hulls(ramp_hulls());
    s.run(
        "entity.add",
        &json!({"name": "Rock", "position": [10, 0, 0],
                 "components": [{"type": "model", "asset": "models/ramp.glb", "solid": true}]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Crate", "position": [20, 0, 10],
                 "components": [{"type": "model", "asset": "models/ramp.glb", "solid": true,
                                 "collider": "box"}]}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Rock"})).unwrap();
    assert_eq!(e["components"][0]["collider"], "auto");
    // Without a default: its box.
    let hit = over_the_roof(&mut s, [10.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Rock");
    // The file says the model is a convex hull: it is, from the next question.
    let text = s.document().to_json().unwrap();
    let rev = s.revision();
    s.set_model_defaults(BTreeMap::from([(
        RAMP.to_string(),
        ModelCollider::Convex { from: None },
    )]));
    assert_eq!(s.revision(), rev);
    assert_eq!(s.document().to_json().unwrap(), text);
    let hit = over_the_roof(&mut s, [10.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], false, "{hit}");
    // A model with a collider of its own keeps it.
    let hit = over_the_roof(&mut s, [20.0, 0.0, 10.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    assert_eq!(hit["name"], "Crate");
    // The file says no collider: the rock is walked and shot through.
    s.set_model_defaults(BTreeMap::from([(RAMP.to_string(), ModelCollider::None)]));
    let hit = over_the_roof(&mut s, [10.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], false, "{hit}");
    // `auto` says nothing: it is not kept as a default.
    s.set_model_defaults(BTreeMap::from([(RAMP.to_string(), ModelCollider::Auto)]));
    assert!(s.document().model_default(RAMP).is_none());
    let hit = over_the_roof(&mut s, [10.0, 0.0, 0.0]);
    assert_eq!(hit["hit"], true, "{hit}");
    // The mesh a collider names is checked: not too long, not blank; a wrong field is named.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "X", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/ramp.glb",
                               "collider": {"shape": "convex", "from": "x".repeat(201)}}]}),
        &["model.collider.from"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "X", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/ramp.glb",
                               "collider": {"shape": "convex", "from": "  "}}]}),
        &["model.collider.from"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "X", "position": [0, 0, 0],
               "components": [{"type": "model", "asset": "models/ramp.glb",
                               "collider": {"shape": "convex", "frm": "Ramp"}}]}),
        &["collider"],
    );
    // A convex collider is written back as it was read: the text round-trips.
    let again = Session::new(World::from_json(&text).unwrap());
    assert_eq!(again.document().to_json().unwrap(), text);
}
