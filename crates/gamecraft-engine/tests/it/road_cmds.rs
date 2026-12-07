//! The road commands: `road.add` and `road.set`, and roads in `query.raycast` and
//! `query.line_of_sight`.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse};
use gamecraft_engine::Session;
use gamecraft_world::{EntityId, Road, RoadEnds, RoadMaterial, RoadRuts, RoadWear};
use serde_json::{Value, json};

fn road(s: &Session, id: u64) -> Road {
    s.current_world()
        .entity(EntityId(id))
        .unwrap()
        .road()
        .unwrap()
        .clone()
}

fn ground(s: &Session, x: f64, z: f64) -> f64 {
    s.current_heights().unwrap().height_at(x, z).unwrap()
}

#[test]
fn a_road_is_added_at_its_first_point_with_its_shape() {
    let mut s = example();
    let r = s
        .run(
            "road.add",
            &json!({"name": "High Street", "points": [[-30, 20], [0, 18], [24, 36]], "width_m": 7, "ends": "flat"}),
        )
        .unwrap();
    assert_eq!(r["id"], json!(4));
    assert_eq!(r["tier"], json!(0));
    let length = (30.0f64 * 30.0 + 4.0).sqrt() + (24.0f64 * 24.0 + 18.0 * 18.0).sqrt();
    assert!(
        (r["length_m"].as_f64().unwrap() - length).abs() < 1e-9,
        "{r}"
    );
    let e = s.document().entity(EntityId(4)).unwrap();
    assert_eq!(e.name, "High Street");
    assert_eq!(e.position, [-30.0, ground(&s, -30.0, 20.0), 20.0]);
    let rd = e.road().unwrap();
    assert_eq!(rd.points, vec![[0.0, 0.0], [30.0, -2.0], [54.0, 16.0]]);
    assert_eq!(
        (rd.width_m, rd.ends, rd.lift_m),
        (7.0, RoadEnds::Flat, 0.03)
    );
    // One undo step.
    s.undo().unwrap();
    assert!(s.document().entity(EntityId(4)).is_none());
}

#[test]
fn crossing_roads_take_different_tiers_and_others_the_lowest() {
    let mut s = example();
    let add = |s: &mut Session, points: serde_json::Value| {
        s.run("road.add", &json!({"points": points})).unwrap()["tier"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(add(&mut s, json!([[-50, 0], [50, 0]])), 0);
    assert_eq!(add(&mut s, json!([[0, -50], [0, 50]])), 1);
    // Crosses both: the third tier.
    assert_eq!(add(&mut s, json!([[-40, -40], [40, 40]])), 2);
    // Meets none of them.
    assert_eq!(add(&mut s, json!([[-55, 30], [-30, 55]])), 0);
    // An explicit tier is kept, even where it is taken.
    let r = s
        .run(
            "road.add",
            &json!({"points": [[-50, 5], [50, 5]], "tier": 0}),
        )
        .unwrap();
    assert_eq!(r["tier"], json!(0));
    // retier_all sorts it out again, in id order.
    let r = s
        .run(
            "road.set",
            &json!({"id": 8, "lift_m": 0.04, "retier_all": true}),
        )
        .unwrap();
    assert_eq!(r["changed_tiers"], json!(1));
    assert_eq!(road(&s, 8).tier, 3);
}

#[test]
fn a_ray_onto_a_road_names_the_road() {
    let mut s = example();
    s.run(
        "road.add",
        &json!({"name": "Lane", "points": [[-40, -30], [40, -30]], "width_m": 5}),
    )
    .unwrap();
    let offset = road(&s, 4).surface_offset_m();
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [10, 80, -30.5], "direction": [0, -1, 0]}),
        )
        .unwrap();
    assert_eq!(r["kind"], json!("entity"));
    assert_eq!(r["entity"], json!(4));
    assert_eq!(r["name"], json!("Lane"));
    let y = r["point"][1].as_f64().unwrap();
    assert!((y - ground(&s, 10.0, -30.5) - offset).abs() < 1e-9, "{r}");
    let beside = s
        .run(
            "query.raycast",
            &json!({"origin": [10, 80, -36], "direction": [0, -1, 0]}),
        )
        .unwrap();
    assert_eq!(beside["kind"], json!("terrain"));
    // The ground under the asphalt is hidden by it; the asphalt itself can be seen.
    let g = ground(&s, 10.0, -30.0);
    let eye = [10.0, g + 30.0, 0.0];
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": eye, "to": [10, g, -30]}),
        )
        .unwrap();
    assert_eq!(r["clear"], json!(false));
    assert_eq!(r["blocked_by"]["entity"], json!(4));
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": eye, "to": [10, g + offset, -30]}),
        )
        .unwrap();
    assert_eq!(r["clear"], json!(true), "{r}");
}

#[test]
fn road_set_changes_only_what_it_is_given_and_keeps_the_entity_in_place() {
    let mut s = example();
    s.run("road.add", &json!({"points": [[0, 0], [20, 0]]}))
        .unwrap();
    s.run(
        "entity.set",
        &json!({"id": 4, "rotation_y_deg": 90, "scale": 2}),
    )
    .unwrap();
    let before = s.document().entity(EntityId(4)).unwrap().clone();
    let r = s
        .run(
            "road.set",
            &json!({"id": 4, "points": [[0, 0], [0, -30], [10, -40]], "widths_m": [4, 6, 8]}),
        )
        .unwrap();
    assert_eq!(r["tier"], json!(0));
    let e = s.document().entity(EntityId(4)).unwrap();
    assert_eq!(
        (e.position, e.rotation_y_deg, e.scale),
        (before.position, 90.0, gamecraft_world::Scale::uniform(2.0))
    );
    let line = e.road().unwrap().centre_line(e);
    for (got, want) in line.iter().zip([[0.0, 0.0], [0.0, -30.0], [10.0, -40.0]]) {
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
            "{line:?}"
        );
    }
    assert_eq!(e.road().unwrap().widths_m, vec![4.0, 6.0, 8.0]);
    assert_eq!(e.road().unwrap().width_m, 6.0);
    s.run(
        "road.set",
        &json!({"id": 4, "widths_m": [], "color": [0.3, 0.25, 0.2]}),
    )
    .unwrap();
    let rd = road(&s, 4);
    assert!(rd.widths_m.is_empty());
    assert_eq!(rd.color, [0.3, 0.25, 0.2]);
    // An entity without a road gets one from its points.
    s.run(
        "road.set",
        &json!({"id": "Crate", "points": [[-6, 4], [12, 4]]}),
    )
    .unwrap();
    let crate_ = s.document().entity(EntityId(1)).unwrap();
    assert!(crate_.road().is_some() && crate_.shape().is_some());
}

#[test]
fn bad_road_parameters_are_refused_naming_the_parameter() {
    let mut s = example();
    refuse(&mut s, "road.add", json!({}), &["points"]);
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[0, 0]]}),
        &["`points`", "2 to 4096"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[0, 0], ["a", 1]]}),
        &["`points[1]`"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[0, 0], [1e7, 1]]}),
        &["`points[1]`"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[0, 0], [5, 5], [5, 5.001]]}),
        &["`points[2]`", "0.01 m apart"],
    );
    let line = json!([[0, 0], [10, 0]]);
    for (extra, needle) in [
        (json!({"width_m": 0}), "width_m"),
        (json!({"width_m": 500}), "width_m"),
        (json!({"widths_m": [5]}), "widths_m"),
        (json!({"widths_m": [5, "wide"]}), "`widths_m[1]`"),
        (json!({"lift_m": 0}), "lift_m"),
        (json!({"tier": 8}), "`tier`"),
        (json!({"tier": "top"}), "`tier`"),
        (json!({"tier": -1}), "`tier`"),
        (json!({"color": [2, 0, 0]}), "color"),
        (json!({"ends": "square"}), "ends"),
        (json!({"retier_all": "yes"}), "retier_all"),
    ] {
        let mut params = extra.clone();
        params["points"] = line.clone();
        refuse(&mut s, "road.add", params, &[needle]);
    }
    refuse(
        &mut s,
        "road.set",
        json!({"id": "Oak", "width_m": 3}),
        &["has no road", "points"],
    );
    refuse(&mut s, "road.set", json!({"id": 99, "width_m": 3}), &["99"]);
}

#[test]
fn a_road_added_while_playing_is_in_the_running_world_and_seen_by_rays() {
    let mut s = playing();
    s.run("road.add", &json!({"points": [[-20, 12], [20, 12]]}))
        .unwrap();
    assert!(
        s.document().entity(EntityId(4)).is_none(),
        "the document waits"
    );
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [0, 80, 12], "direction": [0, -1, 0]}),
        )
        .unwrap();
    assert_eq!(r["entity"], json!(4));
}

#[test]
fn component_list_describes_the_road() {
    let s = example();
    let r = s.clone().run("component.list", &json!({})).unwrap();
    let road = r["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == json!("road"))
        .unwrap()
        .clone();
    let names: Vec<&str> = road["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "points", "width_m", "widths_m", "color", "lift_m", "tier", "ends", "material", "wear",
            "flatten", "ruts", "markings"
        ]
    );
    // A field left out of the defaults is in the example, with its doc; nothing is hidden.
    let field = |name: &str| {
        road["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == name)
            .unwrap()
            .clone()
    };
    for name in ["material", "wear", "flatten", "ruts"] {
        let f = field(name);
        assert_eq!(f["default"], Value::Null, "{f}");
        assert!(f["doc"].as_str().unwrap().len() > 40, "{f}");
        assert!(road["example"][name].is_object(), "{}", road["example"]);
    }
    assert_eq!(field("ruts")["type"], "{depth_m, width_m}");
    assert_eq!(
        road["example"]["ruts"],
        json!({"depth_m": 0.04, "width_m": 0.5})
    );
    // The example is a road the world accepts, ruts at most as deep as its lift.
    let mut s = example();
    s.run(
        "entity.add",
        &json!({"name": "Example road", "position": [0, 0, 0], "components": [road["example"].clone()]}),
    )
    .unwrap();
    let added = s
        .document()
        .entities()
        .find(|e| e.name == "Example road")
        .unwrap()
        .road()
        .unwrap()
        .clone();
    assert_eq!(
        added.ruts,
        Some(RoadRuts {
            depth_m: 0.04,
            width_m: 0.5
        })
    );
    assert_eq!(added.markings.len(), 3);
    assert!(added.flatten.is_some());
    // The markings name kinds of `marking.list`; the example shows the engine's lines.
    let markings = field("markings");
    assert_eq!(markings["default"], Value::Null, "{markings}");
    assert!(markings["doc"].as_str().unwrap().len() > 40, "{markings}");
    assert_eq!(markings["type"], "[{kind, offset_m?, from_m?, to_m?}, ...]");
    assert_eq!(
        road["example"]["markings"],
        json!([{"kind": "centre-dashed"}, {"kind": "edge-left"}, {"kind": "edge-right"}])
    );
    assert_eq!(
        field("material")["type"],
        "{base?, normal?, repeat_m?, tint?}"
    );
    assert_eq!(field("wear")["type"], "{strength, scale_m}");
    assert_eq!(road["example"]["material"]["base"], "roads/asphalt.png");
    assert_eq!(
        road["example"]["wear"],
        json!({"strength": 0.3, "scale_m": 2})
    );
}

// --------------------------------------------------------------- material and wear

#[test]
fn a_road_takes_a_material_and_wear_and_keeps_them_in_its_file() {
    let mut s = example();
    let r = s
        .run(
            "road.add",
            &json!({
                "name": "High Street",
                "points": [[-30, 20], [0, 18], [24, 36]],
                "material": {"base": "roads/asphalt.png", "normal": "roads/asphalt_n.jpg",
                             "repeat_m": [4, 7], "tint": [0.9, 0.9, 0.8]},
                "wear": {"strength": 0.3, "scale_m": 2},
            }),
        )
        .unwrap();
    let id = r["id"].as_u64().unwrap();
    assert_eq!(
        road(&s, id),
        Road {
            material: Some(RoadMaterial {
                base: Some("roads/asphalt.png".into()),
                normal: Some("roads/asphalt_n.jpg".into()),
                repeat_m: Some([4.0, 7.0]),
                tint: [0.9, 0.9, 0.8],
            }),
            wear: Some(RoadWear {
                strength: 0.3,
                scale_m: 2.0,
            }),
            ..Road::new(vec![[0.0, 0.0], [30.0, -2.0], [54.0, 16.0]])
        }
    );
    let text = s.document().to_json().unwrap();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let written = document["entities"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["components"].as_array().into_iter().flatten())
        .find(|c| c["type"] == "road")
        .unwrap();
    assert_eq!(
        written["material"],
        json!({"base": "roads/asphalt.png", "normal": "roads/asphalt_n.jpg",
               "repeat_m": [4.0, 7.0], "tint": [0.9, 0.9, 0.8]})
    );
    assert_eq!(written["wear"], json!({"strength": 0.3, "scale_m": 2.0}));
    // A material replaces the whole of the old one; what is left out stays.
    s.run(
        "road.set",
        &json!({"id": id, "material": {"base": "roads/concrete.png"}}),
    )
    .unwrap();
    let changed = road(&s, id);
    assert_eq!(
        changed.material,
        Some(RoadMaterial {
            base: Some("roads/concrete.png".into()),
            ..RoadMaterial::default()
        })
    );
    assert_eq!(changed.wear.as_ref().map(|w| w.strength), Some(0.3));
    // `null` removes them; nothing of them is left in the file.
    s.run(
        "road.set",
        &json!({"id": id, "wear": null, "material": null}),
    )
    .unwrap();
    assert_eq!(road(&s, id).material, None);
    assert_eq!(road(&s, id).wear, None);
    let text = s.document().to_json().unwrap();
    assert!(
        !text.contains("material") && !text.contains("\"wear\""),
        "{text}"
    );
    // Left out, they stay.
    s.run(
        "road.set",
        &json!({"id": id, "wear": {"strength": 0.5, "scale_m": 3}}),
    )
    .unwrap();
    s.run("road.set", &json!({"id": id, "width_m": 6.5}))
        .unwrap();
    assert_eq!(
        road(&s, id).wear,
        Some(RoadWear {
            strength: 0.5,
            scale_m: 3.0,
        })
    );
    // One undo step each: two back, the road has neither, and its file is what it was before
    // the fields existed.
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(road(&s, id).material, None);
    assert_eq!(road(&s, id).wear, None);
    let plain = s.document().to_json().unwrap();
    assert!(plain.contains("\"ends\": \"round\""), "{plain}");
    assert!(!plain.contains("material") && !plain.contains("\"wear\""));
    // entity.set_component takes them as given.
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "road", "points": [[0, 0], [10, 0]],
            "material": {"normal": "roads/bumps.png"}}}),
    )
    .unwrap();
    assert_eq!(
        road(&s, id)
            .material
            .as_ref()
            .and_then(|m| m.normal.clone()),
        Some("roads/bumps.png".into())
    );
}

#[test]
fn bad_materials_and_wear_are_refused_naming_the_field_and_change_nothing() {
    let mut s = example();
    let id = s
        .run(
            "road.add",
            &json!({"points": [[-30, 20], [24, 36]], "wear": {"strength": 0.3, "scale_m": 2}}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    for (params, needles) in [
        (
            json!({"material": {"base": "models/crate.glb"}}),
            vec!["material.base"],
        ),
        (
            json!({"material": {"base": "../roads/a.png"}}),
            vec!["material.base"],
        ),
        (json!({"material": {}}), vec!["road.material", "base"]),
        (
            json!({"material": {"normal": "roads/n.bmp", "base": "roads/a.png"}}),
            vec!["material.normal"],
        ),
        (
            json!({"material": {"base": "roads/a.png", "repeat_m": [0, 4]}}),
            vec!["material.repeat_m[0]"],
        ),
        (
            json!({"material": {"base": "roads/a.png", "repeat_m": [4]}}),
            vec!["`material`: field `repeat_m`", "length 1"],
        ),
        (
            json!({"material": {"base": "roads/a.png", "tint": [1, 2, 1]}}),
            vec!["material.tint[1]"],
        ),
        (
            json!({"wear": {"strength": 2, "scale_m": 1}}),
            vec!["wear.strength"],
        ),
        (
            json!({"wear": {"strength": 0.2, "scale_m": 0}}),
            vec!["wear.scale_m"],
        ),
        (
            json!({"wear": {"strength": 0.5}}),
            vec!["`wear`", "scale_m"],
        ),
        (
            json!({"material": {"colour": 1}}),
            vec!["`material`", "colour"],
        ),
        (json!({"material": "roads/a.png"}), vec!["`material`"]),
        (json!({"material": {"base": 3}}), vec!["`material`", "base"]),
        (json!({"wear": 1}), vec!["`wear`"]),
        (json!({"wear": [0.5, 2]}), vec!["`wear`"]),
        (json!({"material": [1]}), vec!["`material`"]),
    ] {
        let mut params = params;
        params["id"] = json!(id);
        refuse(&mut s, "road.set", params, &needles);
    }
    // The same on road.add; nothing is added.
    let n = s.document().entities().count();
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[-30, 20], [24, 36]], "material": {"base": "x.gif"}}),
        &["material.base"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[-30, 20], [24, 36]], "wear": {"strength": -1, "scale_m": 2}}),
        &["wear.strength"],
    );
    assert_eq!(s.document().entities().count(), n);
}

#[test]
fn a_material_is_set_on_a_running_world_without_moving_the_document() {
    let mut s = playing();
    let id = s
        .run("road.add", &json!({"points": [[-30, 20], [24, 36]]}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let before = s.document().to_json().unwrap();
    s.run(
        "road.set",
        &json!({"id": id, "material": {"base": "roads/asphalt.png"}}),
    )
    .unwrap();
    let current = s.current_world();
    assert_eq!(
        current
            .entity(EntityId(id))
            .unwrap()
            .road()
            .unwrap()
            .material
            .as_ref()
            .and_then(|m| m.base.clone()),
        Some("roads/asphalt.png".into())
    );
    assert_eq!(s.document().to_json().unwrap(), before);
}

#[test]
fn a_road_takes_markings_by_kind_and_keeps_them_in_its_file() {
    let mut s = example();
    let r = s
        .run(
            "road.add",
            &json!({
                "name": "High Street",
                "points": [[-30, 20], [0, 18], [24, 36]],
                "width_m": 7,
                "markings": [
                    {"kind": "centre-dashed"},
                    {"kind": "lane-dashed", "offset_m": -1.75, "from_m": 10, "to_m": 40},
                    {"kind": "edge-left"},
                    {"kind": "edge-right"}
                ],
            }),
        )
        .unwrap();
    let id = r["id"].as_u64().unwrap();
    let markings = road(&s, id).markings;
    assert_eq!(markings.len(), 4);
    assert_eq!(markings[0].kind, "centre-dashed");
    assert_eq!(
        (
            markings[1].kind.as_str(),
            markings[1].offset_m,
            markings[1].from_m,
            markings[1].to_m
        ),
        ("lane-dashed", Some(-1.75), Some(10.0), Some(40.0))
    );
    assert_eq!(markings[3].kind, "edge-right");
    // In the file: what was given, nothing else.
    let text = s.document().to_json().unwrap();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let written = document["entities"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|e| e["components"].as_array().into_iter().flatten())
        .find(|c| c["type"] == "road")
        .unwrap();
    assert_eq!(
        written["markings"],
        json!([
            {"kind": "centre-dashed"},
            {"kind": "lane-dashed", "offset_m": -1.75, "from_m": 10.0, "to_m": 40.0},
            {"kind": "edge-left"},
            {"kind": "edge-right"}
        ])
    );
    // A road without markings writes none.
    s.run("road.add", &json!({"points": [[0, 60], [30, 60]]}))
        .unwrap();
    assert!(!text.contains("\"markings\": []"), "{text}");
    // road.set replaces the whole list; [] and null remove it; left out, it stays.
    s.run(
        "road.set",
        &json!({"id": id, "markings": [{"kind": "centre", "to_m": 20}]}),
    )
    .unwrap();
    assert_eq!(road(&s, id).markings.len(), 1);
    s.run("road.set", &json!({"id": id, "width_m": 7.5}))
        .unwrap();
    assert_eq!(road(&s, id).markings.len(), 1);
    s.run("road.set", &json!({"id": id, "markings": []}))
        .unwrap();
    assert!(road(&s, id).markings.is_empty());
    s.run(
        "road.set",
        &json!({"id": id, "markings": [{"kind": "centre"}]}),
    )
    .unwrap();
    s.run("road.set", &json!({"id": id, "markings": null}))
        .unwrap();
    assert!(road(&s, id).markings.is_empty());
    let plain = s.document().to_json().unwrap();
    assert!(!plain.contains("\"markings\""), "{plain}");
    // One undo step each: one back, the list is back; two, it is empty again.
    s.undo().unwrap();
    assert_eq!(road(&s, id).markings.len(), 1);
    assert_eq!(road(&s, id).markings[0].kind, "centre");
    s.undo().unwrap();
    assert!(road(&s, id).markings.is_empty());
    // entity.set_component takes them as given, a kind the world does not know included
    // (it paints nothing, and is no error: the pack that has it may not be open).
    s.run(
        "entity.set_component",
        &json!({"id": id, "component": {"type": "road", "points": [[0, 0], [10, 0]],
            "markings": [{"kind": "zebra"}]}}),
    )
    .unwrap();
    assert_eq!(road(&s, id).markings[0].kind, "zebra");
}

#[test]
fn bad_markings_are_refused_naming_the_entry_the_kind_and_the_field() {
    let mut s = example();
    let n = s.document().entities().count();
    let points = json!([[-30, 20], [24, 36]]);
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "centr"}]}),
        &["markings[0].kind", "\"centr\"", "centre"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "edge-lefts"}]}),
        &["markings[0].kind", "edge-left"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "nope"}]}),
        &["markings[0].kind", "centre, ", "markings.json"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"offset_m": 1}]}),
        &["markings[0].kind"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": ["centre"]}),
        &["markings[0]", "object"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": "centre"}),
        &["markings", "array"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "centre", "colour": [1, 1, 1]}]}),
        &["markings[0]", "colour"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "centre", "offset_m": "left"}]}),
        &["markings[0]", "offset_m"],
    );
    // The numbers are checked with the road, naming the entry's field and the nearest valid
    // value.
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "centre", "to_m": -5}]}),
        &["road.markings[0].to_m", "-5"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "centre", "from_m": 2, "to_m": 1}]}),
        &["road.markings[0].to_m"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "centre", "offset_m": 1e30}]}),
        &["road.markings[0].offset_m"],
    );
    // Beyond the road's end: the road's length is the nearest valid value.
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[0, 0], [10, 0]], "markings": [{"kind": "centre", "from_m": 12}]}),
        &["road.markings[0].from_m", "10"],
    );
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": [{"kind": "centre", "from_m": 500}]}),
        &["road.markings[0].from_m"],
    );
    // Too many.
    let many: Vec<Value> = (0..17).map(|_| json!({"kind": "centre"})).collect();
    refuse(
        &mut s,
        "road.add",
        json!({"points": points, "markings": many}),
        &["markings", "17", "16"],
    );
    assert_eq!(s.document().entities().count(), n);
    // The same on road.set, and nothing changes.
    let id = s.run("road.add", &json!({"points": points})).unwrap()["id"]
        .as_u64()
        .unwrap();
    refuse(
        &mut s,
        "road.set",
        json!({"id": id, "markings": [{"kind": "centreline"}]}),
        &["markings[0].kind", "centre"],
    );
    assert!(road(&s, id).markings.is_empty());
}

#[test]
fn a_pack_s_kinds_are_named_like_the_engine_s_and_stand_in_their_place() {
    let mut s = example();
    let mut yellow = gamecraft_world::MarkingKind::new("yellow-line");
    yellow.color = [0.9, 0.75, 0.1];
    let mut centre = gamecraft_world::MarkingKind::new("centre");
    centre.color = [0.9, 0.75, 0.1];
    s.set_marking_catalog(vec![yellow, centre]);
    // A pack's kind by id; a replaced engine kind by the same id.
    let id = s
        .run(
            "road.add",
            &json!({"points": [[0, 0], [40, 0]], "markings": [{"kind": "yellow-line"}, {"kind": "centre"}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    assert_eq!(road(&s, id).markings.len(), 2);
    // The engine's kinds no pack replaced are still there.
    s.run(
        "road.set",
        &json!({"id": id, "markings": [{"kind": "edge-right"}]}),
    )
    .unwrap();
    // Undo brings the list back, with the catalog intact.
    s.undo().unwrap();
    assert_eq!(road(&s, id).markings.len(), 2);
    assert_eq!(
        s.current_world().marking_kind("centre").map(|k| k.color),
        Some([0.9, 0.75, 0.1])
    );
    // The catalog is not in the document: the road names its kind, but nothing of the kind's
    // data is written.
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"yellow-line\""), "the road names the kind");
    assert!(
        !text.contains("0.75") && !text.contains("\"pattern\""),
        "{text}"
    );
}

#[test]
fn markings_are_set_on_a_running_world_without_moving_the_document() {
    let mut s = playing();
    let id = s
        .run("road.add", &json!({"points": [[-30, 20], [24, 36]]}))
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let before = s.document().to_json().unwrap();
    s.run(
        "road.set",
        &json!({"id": id, "markings": [{"kind": "centre-dashed"}]}),
    )
    .unwrap();
    let current = s.current_world();
    assert_eq!(
        current
            .entity(EntityId(id))
            .unwrap()
            .road()
            .unwrap()
            .markings
            .len(),
        1
    );
    assert_eq!(s.document().to_json().unwrap(), before);
    // A pack's catalog handed over while playing reaches the running world: the state hash
    // does not move by it (paint is not state).
    let state = s.run("sim.state", &json!({})).unwrap()["hash"].clone();
    let mut bus = gamecraft_world::MarkingKind::new("bus-lane");
    bus.color = [0.9, 0.3, 0.1];
    s.set_marking_catalog(vec![bus]);
    assert_eq!(
        s.current_world().marking_kind("bus-lane").map(|k| k.color),
        Some([0.9, 0.3, 0.1])
    );
    assert_eq!(
        s.run("sim.state", &json!({})).unwrap()["hash"],
        state,
        "the catalog is not state"
    );
}
#[test]
fn a_road_takes_ruts_and_a_ray_meets_the_sunk_surface() {
    let mut s = example();
    let id = s
        .run(
            "road.add",
            &json!({"name": "Dirt lane", "points": [[-40, -30], [40, -30]], "width_m": 6,
                    "lift_m": 0.1, "ruts": {"depth_m": 0.08, "width_m": 0.6}}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    assert_eq!(
        road(&s, id).ruts,
        Some(RoadRuts {
            depth_m: 0.08,
            width_m: 0.6,
        })
    );
    // The file text carries them.
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"ruts\""), "{text}");
    // A ray straight down onto a track's centre (a quarter of the width in from the north
    // edge, z = -31.5) meets the sunk surface; one onto the middle of the road the rest.
    let offset = road(&s, id).surface_offset_m();
    fn hit(s: &mut Session, x: f64, z: f64) -> f64 {
        s.run(
            "query.raycast",
            &json!({"origin": [x, 80, z], "direction": [0, -1, 0]}),
        )
        .unwrap()["point"][1]
            .as_f64()
            .unwrap()
    }
    let y = hit(&mut s, 10.0, -31.5);
    assert!(
        (y - (ground(&s, 10.0, -31.5) + offset - 0.08)).abs() < 1e-9,
        "{y} against {} + {offset} - 0.08; {:?}",
        ground(&s, 10.0, -31.5),
        s.run(
            "query.raycast",
            &json!({"origin": [10.0, 80, -31.5], "direction": [0, -1, 0]}),
        )
    );
    let y = hit(&mut s, 10.0, -30.0);
    assert!((y - (ground(&s, 10.0, -30.0) + offset)).abs() < 1e-9, "{y}");
    // road.set changes and removes them; the rest of the road stays.
    s.run(
        "road.set",
        &json!({"id": id, "ruts": {"depth_m": 0.03, "width_m": 1.0}}),
    )
    .unwrap();
    assert_eq!(
        road(&s, id).ruts,
        Some(RoadRuts {
            depth_m: 0.03,
            width_m: 1.0,
        })
    );
    let y = hit(&mut s, 10.0, -31.5);
    assert!(
        (y - (ground(&s, 10.0, -31.5) + offset - 0.03)).abs() < 1e-9,
        "{y}"
    );
    s.run(
        "road.set",
        &json!({"id": id, "ruts": Value::Null, "width_m": 7}),
    )
    .unwrap();
    assert_eq!(road(&s, id).ruts, None);
    assert_eq!(road(&s, id).width_m, 7.0);
    let y = hit(&mut s, 10.0, -31.5);
    assert!((y - (ground(&s, 10.0, -31.5) + offset)).abs() < 1e-9, "{y}");
    assert!(!s.document().to_json().unwrap().contains("\"ruts\""));
    // Bad ones name the field and change nothing.
    for (ruts, needles) in [
        (json!({"depth_m": 0, "width_m": 0.6}), vec!["ruts.depth_m"]),
        (
            json!({"depth_m": 0.6, "width_m": 0.6}),
            vec!["ruts.depth_m"],
        ),
        // Deeper than the road's lift: the ground would show through it.
        (
            json!({"depth_m": 0.2, "width_m": 0.6}),
            vec!["ruts.depth_m", "lift_m"],
        ),
        (
            json!({"depth_m": 0.05, "width_m": 0.01}),
            vec!["ruts.width_m"],
        ),
        (json!({"depth_m": 0.05}), vec!["`ruts`", "width_m"]),
        (
            json!({"depth": 0.05, "width_m": 0.6}),
            vec!["`ruts`", "depth"],
        ),
        (
            json!({"depth_m": 0.05, "width_m": "wide"}),
            vec!["`ruts`", "width_m"],
        ),
        (json!(0.05), vec!["`ruts`"]),
        (json!([0.05, 0.6]), vec!["`ruts`"]),
    ] {
        let mut params = json!({"id": id});
        params["ruts"] = ruts;
        refuse(&mut s, "road.set", params, &needles);
    }
    let n = s.document().entities().count();
    refuse(
        &mut s,
        "road.add",
        json!({"points": [[-30, 20], [24, 36]], "ruts": {"depth_m": 0.05, "width_m": 500}}),
        &["ruts.width_m"],
    );
    assert_eq!(s.document().entities().count(), n);
}

// --------------------------------------------------------------- ruts and markings together

#[test]
fn a_road_keeps_its_ruts_and_its_markings_and_each_changes_alone() {
    let mut s = example();
    // A 6 m lane lifted 10 cm, its ruts 8 cm deep: a track's centre is a quarter of the width
    // in from an edge, 1.5 m from the middle. A line on the flat middle and one in a rut.
    let id = s
        .run(
            "road.add",
            &json!({"name": "Old lane", "points": [[-40, -30], [40, -30]], "width_m": 6,
                    "lift_m": 0.1, "ruts": {"depth_m": 0.08, "width_m": 0.6},
                    "markings": [{"kind": "centre"}, {"kind": "centre", "offset_m": 1.5}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let r = road(&s, id);
    assert_eq!(
        r.ruts,
        Some(RoadRuts {
            depth_m: 0.08,
            width_m: 0.6,
        })
    );
    assert_eq!(r.markings.len(), 2);
    assert_eq!(r.markings[1].offset_m, Some(1.5));
    // The file text and entity.get carry both.
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("\"ruts\"") && text.contains("\"markings\""),
        "{text}"
    );
    let shown = s.run("entity.get", &json!({"id": id})).unwrap().to_string();
    assert!(
        shown.contains("\"ruts\"") && shown.contains("\"markings\""),
        "{shown}"
    );
    // Each changes alone and leaves the other as it was.
    s.run(
        "road.set",
        &json!({"id": id, "markings": [{"kind": "centre-dashed"}]}),
    )
    .unwrap();
    assert_eq!(
        road(&s, id).ruts,
        Some(RoadRuts {
            depth_m: 0.08,
            width_m: 0.6,
        })
    );
    assert_eq!(road(&s, id).markings.len(), 1);
    s.run(
        "road.set",
        &json!({"id": id, "ruts": {"depth_m": 0.05, "width_m": 1.0}}),
    )
    .unwrap();
    assert_eq!(road(&s, id).markings[0].kind, "centre-dashed");
    assert_eq!(
        road(&s, id).ruts,
        Some(RoadRuts {
            depth_m: 0.05,
            width_m: 1.0
        })
    );
    s.run("road.set", &json!({"id": id, "ruts": Value::Null}))
        .unwrap();
    assert_eq!(road(&s, id).ruts, None);
    assert_eq!(road(&s, id).markings.len(), 1);
    s.run("road.set", &json!({"id": id, "markings": []}))
        .unwrap();
    assert!(road(&s, id).markings.is_empty());
    // A road with neither writes neither.
    let plain = s.document().to_json().unwrap();
    assert!(
        !plain.contains("\"ruts\"") && !plain.contains("\"markings\""),
        "{plain}"
    );
    // Four undo steps back, one per change: the ruts come back before the list does.
    s.undo().unwrap();
    assert!(road(&s, id).ruts.is_none() && road(&s, id).markings.len() == 1);
    s.undo().unwrap();
    assert_eq!(
        road(&s, id).ruts,
        Some(RoadRuts {
            depth_m: 0.05,
            width_m: 1.0
        })
    );
    s.undo().unwrap();
    assert_eq!(
        road(&s, id).ruts,
        Some(RoadRuts {
            depth_m: 0.08,
            width_m: 0.6
        })
    );
    s.undo().unwrap();
    assert_eq!(road(&s, id).markings.len(), 2);
    // A ray onto a track's centre meets the sunk surface, markings or not: the paint is no
    // surface.
    let offset = road(&s, id).surface_offset_m();
    let y = s
        .run(
            "query.raycast",
            &json!({"origin": [10.0, 80, -31.5], "direction": [0, -1, 0]}),
        )
        .unwrap()["point"][1]
        .as_f64()
        .unwrap();
    assert!(
        (y - (ground(&s, 10.0, -31.5) + offset - 0.08)).abs() < 1e-9,
        "{y}"
    );
    // Bad ruts on a marked road name the field and change nothing, the list included.
    let before = s.document().to_json().unwrap();
    refuse(
        &mut s,
        "road.set",
        json!({"id": id, "ruts": {"depth_m": 0.2, "width_m": 0.6}}),
        &["ruts.depth_m", "lift_m"],
    );
    assert_eq!(s.document().to_json().unwrap(), before);
    assert_eq!(road(&s, id).markings.len(), 2);
    // A bad marking on a rutted road too.
    refuse(
        &mut s,
        "road.set",
        json!({"id": id, "markings": [{"kind": "centreline"}]}),
        &["markings[0].kind", "centre"],
    );
    assert_eq!(s.document().to_json().unwrap(), before);
    assert_eq!(road(&s, id).ruts.as_ref().map(|r| r.depth_m), Some(0.08));
    // Both bad at once: the first fault is named and nothing changes.
    refuse(
        &mut s,
        "road.set",
        json!({"id": id, "ruts": {"depth_m": 0.2, "width_m": 0.6}, "markings": [{"kind": "nope"}]}),
        &["markings[0].kind"],
    );
    assert_eq!(s.document().to_json().unwrap(), before);
}

#[test]
fn ruts_and_markings_reach_a_running_world_together_without_moving_the_document() {
    let mut s = playing();
    let id = s
        .run(
            "road.add",
            &json!({"points": [[-30, 20], [24, 36]], "lift_m": 0.1,
                    "ruts": {"depth_m": 0.05, "width_m": 0.5},
                    "markings": [{"kind": "centre"}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let before = s.document().to_json().unwrap();
    s.run(
        "road.set",
        &json!({"id": id, "ruts": {"depth_m": 0.03, "width_m": 0.5},
                "markings": [{"kind": "edge-left"}]}),
    )
    .unwrap();
    let current = s.current_world();
    let r = current.entity(EntityId(id)).unwrap().road().unwrap();
    assert_eq!(
        r.ruts,
        Some(RoadRuts {
            depth_m: 0.03,
            width_m: 0.5
        })
    );
    assert_eq!(r.markings.len(), 1);
    assert_eq!(r.markings[0].kind, "edge-left");
    assert_eq!(s.document().to_json().unwrap(), before);
    // Both go the same way.
    s.run(
        "road.set",
        &json!({"id": id, "ruts": Value::Null, "markings": []}),
    )
    .unwrap();
    let current = s.current_world();
    let r = current.entity(EntityId(id)).unwrap().road().unwrap();
    assert!(r.ruts.is_none() && r.markings.is_empty());
    assert_eq!(s.document().to_json().unwrap(), before);
}
