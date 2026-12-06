//! The marking commands: `marking.list` and `marking.get`.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse};
use gamecraft_engine::Session;
use gamecraft_world::MarkingKind;
use serde_json::{Value, json};

fn ids(s: &mut Session) -> Vec<String> {
    s.run("marking.list", &json!({})).unwrap()["markings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_engine_s_kinds_are_listed_with_what_they_paint() {
    let mut s = example();
    assert_eq!(
        ids(&mut s),
        [
            "centre",
            "centre-dashed",
            "lane-dashed",
            "edge-left",
            "edge-right"
        ]
    );
    let kinds = s.run("marking.list", &json!({})).unwrap();
    let list = kinds["markings"].as_array().unwrap();
    for k in list {
        assert_eq!(k["source"], json!("engine"), "{k}");
        assert!(k["name"].is_string() && k["width_m"].is_number() && k["color"].is_array());
        assert!(k["image"].is_null() && k["wear"].is_null() && k["length_m"].is_null());
    }
    let dashed = &list[1];
    assert_eq!(dashed["id"], json!("centre-dashed"));
    assert_eq!(dashed["name"], json!("Dashed centre line"));
    assert_eq!(dashed["pattern"], json!({"dash_m": 3.0, "gap_m": 6.0}));
    assert_eq!(dashed["offset_m"], json!(0.0));
    assert_eq!(dashed["offset_from"], json!("centre"));
    assert_eq!(dashed["stop_m"], json!(0.0));
    let edge = &list[4];
    assert_eq!(edge["id"], json!("edge-right"));
    assert_eq!(edge["offset_m"], json!(0.3));
    assert_eq!(edge["offset_from"], json!("right"));
    // One kind by id, the same fields.
    let one = s.run("marking.get", &json!({"id": "edge-right"})).unwrap();
    assert_eq!(one, *edge);
    // Nothing changes.
    let before = s.document().to_json().unwrap();
    s.run("marking.list", &json!({})).unwrap();
    assert_eq!(s.document().to_json().unwrap(), before);
}

#[test]
fn a_misspelt_kind_names_the_nearest_one() {
    let mut s = example();
    refuse(
        &mut s,
        "marking.get",
        json!({"id": "centreline"}),
        &["the nearest is \"centre\""],
    );
    refuse(
        &mut s,
        "marking.get",
        json!({"id": "edgeleft"}),
        &["the nearest is \"edge-left\""],
    );
    refuse(
        &mut s,
        "marking.get",
        json!({"id": "nope"}),
        &["the kinds are centre, centre-dashed, lane-dashed, edge-left, edge-right"],
    );
    refuse(&mut s, "marking.get", json!({}), &["missing `id`"]);
    refuse(&mut s, "marking.get", json!({"id": 7}), &["`id`"]);
}

#[test]
fn a_pack_s_kinds_are_listed_over_the_engine_s_and_marked_as_the_pack_s() {
    let mut s = example();
    let mut yellow = MarkingKind::new("yellow-line");
    yellow.name = "Yellow line".into();
    yellow.color = [0.9, 0.75, 0.1];
    let mut centre = MarkingKind::new("centre");
    centre.color = [0.9, 0.75, 0.1];
    let mut arrow = MarkingKind::new("arrow");
    arrow.image = Some("markings/arrow.png".into());
    arrow.width_m = 1.2;
    arrow.length_m = Some(3.0);
    arrow.wear = Some(gamecraft_world::MarkingWear {
        strength: 0.4,
        scale_m: 2.0,
    });
    arrow.stop_m = 1.0;
    s.set_marking_catalog(vec![yellow, centre, arrow]);
    // The packs' by id, then the engine's that no pack replaced.
    assert_eq!(
        ids(&mut s),
        [
            "arrow",
            "centre",
            "yellow-line",
            "centre-dashed",
            "lane-dashed",
            "edge-left",
            "edge-right"
        ]
    );
    let list = s.run("marking.list", &json!({})).unwrap();
    let list = list["markings"].as_array().unwrap();
    let source = |i: usize| list[i]["source"].as_str().unwrap().to_string();
    assert_eq!(
        (source(0), source(1), source(2), source(3)),
        ("pack".into(), "pack".into(), "pack".into(), "engine".into())
    );
    let channel = |i: usize, c: usize| list[i]["color"][c].as_f64().unwrap();
    assert_eq!(list[1]["color"].as_array().map(Vec::len), Some(3));
    assert!(
        (channel(1, 0) - 0.9).abs() < 1e-6 && (channel(1, 1) - 0.75).abs() < 1e-6,
        "the pack's centre, in its colour: {:?}",
        list[1]["color"]
    );
    assert!(
        (channel(6, 0) - 0.8).abs() < 1e-6 && list[6]["color"].as_array().map(Vec::len) == Some(3),
        "the engine's, in white, every field given: {:?}",
        list[6]["color"]
    );
    assert_eq!(list[2]["name"], json!("Yellow line"));
    let arrow = s.run("marking.get", &json!({"id": "arrow"})).unwrap();
    let white = gamecraft_world::default_marking_kinds()[0].color;
    assert_eq!(
        arrow,
        json!({
            "id": "arrow",
            "name": "arrow",
            "source": "pack",
            "width_m": 1.2,
            "offset_m": 0.0,
            "offset_from": "centre",
            "color": white,
            "image": "markings/arrow.png",
            "length_m": 3.0,
            "wear": {"strength": 0.4, "scale_m": 2.0},
            "stop_m": 1.0,
            "pattern": null,
        })
    );
    // The catalog is data of the pack: the document's text does not change.
    assert!(!s.document().to_json().unwrap().contains("Yellow line"));
    // An empty catalog is the engine's alone again.
    s.set_marking_catalog(Vec::new());
    assert_eq!(ids(&mut s).len(), 5);
}

#[test]
fn a_kind_whose_fields_are_hostile_is_left_out_of_the_catalog() {
    let mut s = example();
    let mut bad = MarkingKind::new("too-wide");
    bad.width_m = 50.0;
    let mut good = MarkingKind::new("good");
    good.width_m = 0.25;
    let mut twice = MarkingKind::new("good");
    twice.width_m = 0.5;
    s.set_marking_catalog(vec![bad, good, twice]);
    let list: Vec<Value> = s.run("marking.list", &json!({})).unwrap()["markings"]
        .as_array()
        .unwrap()
        .clone();
    let good = list.iter().find(|k| k["id"] == "good").unwrap();
    assert_eq!(good["width_m"], json!(0.25), "the first stands");
    assert!(list.iter().all(|k| k["id"] != "too-wide"));
}
