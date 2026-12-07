//! Decals through the commands: `entity.add`, `entity.set_component` and `entity.get` keep a
//! decal and its defaults; the file carries it; every hostile field is refused, naming it; and
//! a decal takes no part in the simulation: a ray and a line of sight pass through it, a
//! character walks over it, and what the simulation reports is the same with decals as
//! without.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{Component, Decal, Terrain, TerrainSource, World};
use serde_json::{Value, json};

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

/// A poster on the south face (+Z, at z = 5.5) of a wall at (10, 0, 5): every field set.
fn poster() -> Value {
    json!({
        "type": "decal",
        "image": "decals/poster.png",
        "size_m": [0.6, 0.9],
        "offset": [0.0, 1.6, 0.51],
        "normal": [0.0, 0.0, 1.0],
        "rotation_deg": 90.0,
        "tint": [0.5, 0.25, 1.0],
        "opacity": 0.8,
        "blend": "cutout",
        "repeat_m": [0.3, 0.45],
    })
}

/// A stain 36 m long and 0.6 m tall along the foot of a wall's south face, its image repeated
/// every 1.2 m: the tide mark of a wall base.
fn tide_mark() -> Value {
    json!({
        "type": "decal",
        "image": "decals/grime.png",
        "size_m": [36.0, 0.6],
        "offset": [0.0, 0.3, 0.51],
        "normal": [0.0, 0.0, 1.0],
        "repeat_m": [1.2, 0.6],
        "blend": "cutout",
    })
}

/// A grey wall 4 m wide, 3 m tall and 1 m thick at (10, 0, 5), solid: its south face is
/// z = 5.5.
fn wall() -> Value {
    json!({"name": "Wall", "position": [10.0, 0.0, 5.0], "components": [{"type": "shape", "kind": "box", "size": [4.0, 3.0, 1.0], "color": [0.5, 0.5, 0.5], "solid": true}]})
}

/// A grime stain 3 x 3 m on the ground at the origin.
fn grime() -> Value {
    json!({"name": "Grime", "position": [0.0, 0.0, 0.0], "components": [{"type": "decal", "image": "decals/grime.png", "size_m": [3.0, 3.0], "blend": "cutout"}]})
}

fn components_of(text: &str, name: &str) -> Value {
    let doc: Value = serde_json::from_str(text).unwrap();
    let e = doc["entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == json!(name))
        .unwrap_or_else(|| panic!("{name} in {text}"));
    e["components"].clone()
}

#[test]
fn a_decal_is_added_read_back_changed_and_kept_by_the_file() {
    let mut s = flat();
    s.run("entity.add", &wall()).unwrap();
    let added = s
        .run(
            "entity.add",
            &json!({"name": "Poster", "position": [10.0, 0.0, 5.0], "components": [poster()]}),
        )
        .unwrap();
    let id = added["id"].as_u64().unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"][0], poster(), "{e}");
    assert_eq!(e["position"], json!([10.0, 0.0, 5.0]));
    // The file keeps every field that is not a default; the wall's component is as before.
    let text = s.document().to_json().unwrap();
    assert_eq!(components_of(&text, "Poster"), json!([poster()]));
    assert_eq!(components_of(&text, "Wall")[0], wall()["components"][0]);
    // Save and reload: the same world, decal included.
    let reloaded = World::from_json(&text).unwrap();
    assert_eq!(&reloaded, s.document());
    let mut again = Session::new(reloaded);
    assert_eq!(
        again.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        poster()
    );
    // Changed in place: the new component as a whole, one decal on the entity.
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "decal", "image": "decals/oil.jpg", "size_m": [2, 2]}}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(
        e["components"][0],
        json!({"type": "decal", "image": "decals/oil.jpg", "size_m": [2.0, 2.0]}),
        "{e}"
    );
    assert_eq!(e["components"].as_array().unwrap().len(), 1);
    assert_eq!(
        s.document()
            .entity(gamecraft_world::EntityId(id))
            .unwrap()
            .decal(),
        Some(&Decal::new("decals/oil.jpg", [2.0, 2.0]))
    );
    // Found by its component type; removed by it, with undo.
    let found = s
        .run("entity.find", &json!({"component": "decal"}))
        .unwrap();
    assert_eq!(found["total"], 1, "{found}");
    assert_eq!(found["entities"][0]["id"], id);
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "decal"}),
    )
    .unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"],
        json!([])
    );
    s.undo().unwrap();
    assert!(s.document().to_json().unwrap().contains("decals/oil.jpg"));
}

#[test]
fn component_list_describes_the_decal_and_its_example_is_accepted() {
    let mut s = flat();
    let list = s.run("component.list", &json!({})).unwrap();
    let kind = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == json!("decal"))
        .unwrap();
    // The example as the engine writes it back (a tint is kept as f32).
    let written: Component = serde_json::from_value(kind["example"].clone()).unwrap();
    assert_eq!(serde_json::to_value(written).unwrap(), poster());
    let fields = kind["fields"].as_array().unwrap();
    let names: Vec<&str> = fields.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "image",
            "size_m",
            "offset",
            "normal",
            "rotation_deg",
            "tint",
            "opacity",
            "blend",
            "repeat_m"
        ]
    );
    // The six optional fields are written only when they are not the default, so there is no
    // default to show; the doc of each says what it is.
    for f in fields {
        let name = f["name"].as_str().unwrap();
        let doc = f["doc"].as_str().unwrap();
        if !["image", "size_m"].contains(&name) {
            assert!(doc.contains("Default "), "{name}: {doc}");
        }
    }
    // The example is accepted by entity.add, as it is.
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Poster", "position": [0.0, 0.0, 0.0], "components": [kind["example"].clone()]}),
        )
        .unwrap()["id"]
        .clone();
    let r = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(r["components"][0], poster(), "{r}");
}

#[test]
fn every_hostile_decal_is_refused_by_its_field_and_changes_nothing() {
    let mut s = flat();
    let stain = |extra: Value| {
        let mut c = json!({"type": "decal", "image": "decals/dirt.png", "size_m": [2.0, 1.0]});
        for (k, v) in extra.as_object().unwrap() {
            c[k] = v.clone();
        }
        json!({"name": "Bad", "position": [0.0, 0.0, 0.0], "components": [c]})
    };
    for (extra, needles) in [
        (json!({"image": "decals/dirt.bmp"}), &["decal.image"][..]),
        (
            json!({"image": "../dirt.png"}),
            &["decal.image", "`..`"][..],
        ),
        (json!({"size_m": [0.0, 1.0]}), &["decal.size_m[0]"][..]),
        (
            json!({"size_m": [1.0, 1001.0]}),
            &["decal.size_m[1]", "to 1000"][..],
        ),
        (json!({"offset": [0.0, 0.0, 1e7]}), &["decal.offset[2]"][..]),
        (
            json!({"normal": [0.0, 0.0, 0.0]}),
            &["decal.normal", "point out of the surface"][..],
        ),
        (
            json!({"normal": [0.0, 1e-9, 0.0]}),
            &["decal.normal", "0.000001"][..],
        ),
        (json!({"tint": [0.0, 2.0, 0.0]}), &["decal.tint[1]"][..]),
        (
            json!({"opacity": 2.0}),
            &["decal.opacity", "from 0 to 1"][..],
        ),
        (
            json!({"blend": "opaque"}),
            &["components[0]", "unknown variant"][..],
        ),
        // (A serde quirk of an internally tagged component with required fields: the
        // unknown field is reported through the first one.)
        (
            json!({"projection": "surface"}),
            &["components[0]", "decal"][..],
        ),
        (json!({"size_m": [1.0]}), &["components[0]"][..]),
        (json!({"image": 5}), &["components[0]"][..]),
        // The repeat of a tiled decal: a size in metres, and not so small that the image
        // repeats more than 4096 times along the quad's 2 m.
        (
            json!({"repeat_m": [0, 0.5]}),
            &["decal.repeat_m[0]", "from 0.01 to 1000 metres"][..],
        ),
        (
            json!({"repeat_m": [0.5, 1e9]}),
            &["decal.repeat_m[1]", "to 1000"][..],
        ),
        (
            json!({"repeat_m": [null, 0.5]}),
            &["components[0]", "repeat_m"][..],
        ),
        (
            json!({"repeat_m": [0.5]}),
            &["components[0]", "repeat_m"][..],
        ),
        (
            // The base stain is 2 m wide and a repeat is at least a centimetre, so 200 is its
            // most: this one is 60 m wide.
            json!({"size_m": [60.0, 1.0], "repeat_m": [0.01, 0.5]}),
            &[
                "decal.repeat_m[0]",
                "6000 times",
                "more than 4096",
                "0.0146 metres",
            ][..],
        ),
        (
            json!({"repeat_m": [0.5, -1.0]}),
            &["decal.repeat_m[1]", "from 0.01 to 1000 metres"][..],
        ),
    ] {
        refuse(&mut s, "entity.add", stain(extra), needles);
    }
    // The same checks on a component set later, and nothing changes.
    s.run("entity.add", &wall()).unwrap();
    refuse(
        &mut s,
        "entity.set_component",
        json!({"id": "Wall", "component": {"type": "decal", "image": "decals/dirt.png", "size_m": [2.0, 1.0], "opacity": -1.0}}),
        &["decal.opacity", "from 0 to 1"][..],
    );
}

#[test]
fn a_stain_repeats_its_image_along_a_wall_base_and_a_world_without_a_repeat_keeps_its_text() {
    let mut s = flat();
    s.run("entity.add", &wall()).unwrap();
    // The wall is 4 m wide: a 36 m stain would stand out of it, so the tide mark gets a wall
    // of its own, 40 m long.
    s.run(
        "entity.add",
        &json!({"name": "Long wall", "position": [10.0, 0.0, 5.0], "components": [{"type": "shape", "kind": "box", "size": [40.0, 3.0, 1.0], "color": [0.5, 0.5, 0.5], "solid": true}]}),
    )
    .unwrap();
    let added = s
        .run(
            "entity.add",
            &json!({"name": "Tide mark", "position": [10.0, 0.0, 5.0], "components": [tide_mark()]}),
        )
        .unwrap();
    let id = added["id"].as_u64().unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(e["components"][0], tide_mark(), "{e}");
    // The file carries the repeat, written only when set; a save and a reload keep it.
    let text = s.document().to_json().unwrap();
    assert_eq!(components_of(&text, "Tide mark"), json!([tide_mark()]));
    let reloaded = World::from_json(&text).unwrap();
    assert_eq!(&reloaded, s.document());
    let decal = s
        .document()
        .entity(gamecraft_world::EntityId(id))
        .unwrap()
        .decal()
        .unwrap()
        .clone();
    assert_eq!(decal.repeat_m, Some([1.2, 0.6]));
    // How many times the image shows: 30 along, once up.
    let repeats = decal.repeats();
    assert!((repeats[0] - 30.0).abs() < 1e-9 && (repeats[1] - 1.0).abs() < 1e-9);
    // Changed in place to a plain stain: the repeat is gone from the component and the file.
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "decal", "image": "decals/grime.png", "size_m": [36.0, 0.6]}}),
    )
    .unwrap();
    assert_eq!(
        s.run("entity.get", &json!({"id": id})).unwrap()["components"][0],
        json!({"type": "decal", "image": "decals/grime.png", "size_m": [36.0, 0.6]})
    );
    assert!(!s.document().to_json().unwrap().contains("repeat_m"));
    // A decal takes no part in the simulation: a tiled one neither. The same walker and wall
    // as below, with the tide mark: the same states, tick for tick.
    let walker = |with_mark: bool| {
        let mut s = flat();
        s.run("entity.add", &wall()).unwrap();
        s.run(
            "entity.add",
            &json!({"name": "Walker", "at": [10.0, -20.0], "components": [{"type": "character"}]}),
        )
        .unwrap();
        if with_mark {
            let mut mark = tide_mark();
            mark["size_m"] = json!([4.0, 0.6]);
            mark["repeat_m"] = json!([0.5, 0.6]);
            s.run(
                "entity.add",
                &json!({"name": "Tide mark", "position": [10.0, 0.0, 5.0], "components": [mark]}),
            )
            .unwrap();
        }
        s.run("sim.start", &Value::Null).unwrap();
        s.run(
            "sim.input",
            &json!({"entity": "Walker", "forward": 1, "yaw_deg": 180}),
        )
        .unwrap();
        s
    };
    // The hash covers the world's entities, and a world with the tide mark is another world;
    // so the walker is stepped in a third, equal world with the tide mark, and that one must
    // land on b's hash tick for tick.
    let (mut a, mut b, mut c) = (walker(false), walker(true), walker(true));
    for _ in 0..6 {
        let sa = a.run("sim.step", &json!({"seconds": 4})).unwrap();
        let sb = b.run("sim.step", &json!({"seconds": 4})).unwrap();
        let sc = c.run("sim.step", &json!({"seconds": 4})).unwrap();
        assert_eq!(
            sa["characters"], sb["characters"],
            "a tiled decal changes no character"
        );
        assert_eq!(sa["events"], sb["events"], "a tiled decal changes no event");
        assert_eq!(
            sb["hash"], sc["hash"],
            "a world with a tiled decal replays to its hash"
        );
    }
}

#[test]
fn rays_and_sight_pass_through_a_decal_and_the_ground_is_unchanged() {
    // The same wall with and without a poster on its south face, and a ground stain.
    let mut bare = flat();
    bare.run("entity.add", &wall()).unwrap();
    let mut with = flat();
    with.run("entity.add", &wall()).unwrap();
    with.run(
        "entity.add",
        &json!({"name": "Poster", "position": [10.0, 0.0, 5.0], "components": [poster()]}),
    )
    .unwrap();
    with.run("entity.add", &grime()).unwrap();
    let wall_id = bare.run("entity.get", &json!({"id": "Wall"})).unwrap()["id"].clone();
    // A ray over the ground stain hits nothing; a ray from the south at the poster reaches
    // the wall behind it, at the wall's own face (z = 5.5).
    for (origin, direction, hit) in [
        (json!([0.0, 1.0, -5.0]), json!([0.0, 0.0, 1.0]), false),
        (json!([10.0, 1.6, 10.5]), json!([0.0, 0.0, -1.0]), true),
    ] {
        let a = bare
            .run(
                "query.raycast",
                &json!({"origin": origin, "direction": direction}),
            )
            .unwrap();
        let b = with
            .run(
                "query.raycast",
                &json!({"origin": origin, "direction": direction}),
            )
            .unwrap();
        assert_eq!(a, b, "a decal changes no ray");
        assert_eq!(b["hit"], json!(hit), "{b}");
        if hit {
            assert_eq!(b["entity"], wall_id, "{b}");
            assert!(
                (b["distance_m"].as_f64().unwrap() - 5.0).abs() < 1e-9,
                "{b}"
            );
        }
    }
    // A line of sight from the south through the poster is stopped by the wall in both
    // worlds; one over the ground stain is clear in both.
    for (from, to) in [
        (json!([10.0, 1.6, 8.0]), json!([10.0, 1.6, 0.0])),
        (json!([-5.0, 1.0, 0.0]), json!([5.0, 1.0, 0.0])),
    ] {
        let a = bare
            .run("query.line_of_sight", &json!({"from": from, "to": to}))
            .unwrap();
        let b = with
            .run("query.line_of_sight", &json!({"from": from, "to": to}))
            .unwrap();
        assert_eq!(a, b, "a decal changes no line of sight");
    }
    // The ground under a stain is the ground.
    let ground = |s: &mut Session| {
        s.run("query.ground_height", &json!({"x": 0.0, "z": 0.0}))
            .unwrap()
    };
    assert_eq!(ground(&mut bare), ground(&mut with));
}

#[test]
fn the_simulation_reports_the_same_with_decals_as_without() {
    /// A walker at (10, -20) walking south over a ground stain at (10, -6), on to the wall.
    /// It is added first, so that it has the same id with decals and without.
    fn walker(with_decals: bool) -> Session {
        let mut s = flat();
        s.run("entity.add", &wall()).unwrap();
        s.run(
            "entity.add",
            &json!({"name": "Walker", "at": [10.0, -20.0], "components": [{"type": "character"}]}),
        )
        .unwrap();
        if with_decals {
            s.run(
                "entity.add",
                &json!({"name": "Poster", "position": [10.0, 0.0, 5.0], "components": [poster()]}),
            )
            .unwrap();
            s.run(
                "entity.add",
                &json!({"name": "Grime", "position": [10.0, 0.0, -6.0], "components": [{"type": "decal", "image": "decals/grime.png", "size_m": [3.0, 3.0], "blend": "cutout"}]}),
            )
            .unwrap();
        }
        s.run("sim.start", &Value::Null).unwrap();
        s.run(
            "sim.input",
            &json!({"entity": "Walker", "forward": 1, "yaw_deg": 180}),
        )
        .unwrap();
        s
    }
    let (mut a, mut b) = (walker(false), walker(true));
    for _ in 0..6 {
        let sa = a.run("sim.step", &json!({"seconds": 4})).unwrap();
        let sb = b.run("sim.step", &json!({"seconds": 4})).unwrap();
        assert_eq!(sa["characters"], sb["characters"]);
        assert_eq!(sa["events"], sb["events"]);
    }
    // The walker crossed the stain at (10, -6) and stopped at the wall's north face (z = 4.5,
    // so its centre at 4.2: its radius is 0.3), on the ground, in both worlds alike: the
    // decal neither blocked nor carried it.
    let last = b.run("sim.state", &json!({})).unwrap();
    let p = &last["characters"][0]["position"];
    assert!(
        (p[2].as_f64().unwrap() - 4.2).abs() < 0.05 && (p[1].as_f64().unwrap()).abs() < 1e-9,
        "{last}"
    );
    // A world without decals keeps its text: adding a decal and removing it again gives the
    // text of before, and the component itself is as the world crate writes it.
    let mut s = Session::new(example_world());
    let before = s.document().to_json().unwrap();
    assert!(!before.contains("decal"));
    let id = s.run("entity.get", &json!({"id": "Scout"})).unwrap()["id"].clone();
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": Component::Decal(Decal::new("decals/x.png", [1.0, 1.0]))}),
    )
    .unwrap();
    assert!(s.document().to_json().unwrap().contains("decals/x.png"));
    s.run(
        "entity.remove_component",
        &json!({"id": id, "type": "decal"}),
    )
    .unwrap();
    assert_eq!(s.document().to_json().unwrap(), before);
    assert_eq!(
        serde_json::to_value(Component::Decal(Decal::new("decals/x.png", [1.0, 1.0]))).unwrap(),
        json!({"type": "decal", "image": "decals/x.png", "size_m": [1.0, 1.0]})
    );
}
