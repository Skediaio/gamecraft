#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use gamecraft_project::{MapSheet, bearing, distance_m};
use serde_json::{Value, json};

fn sheet() -> Value {
    json!({
        "name": "valley",
        "image": "maps/valley.png",
        "world_to_image": {
            "a": [10, 20], "a_px": [100, 200],
            "b": [110, 20], "b_px": [300, 200]
        },
        "grid": {"origin_m": [1000, 2000], "square_m": 1000, "figures": 6}
    })
}

fn parse(value: &Value) -> MapSheet {
    serde_json::from_value(value.clone()).unwrap()
}

fn close(actual: [f64; 2], expected: [f64; 2]) {
    assert!(
        (actual[0] - expected[0]).abs() < 1e-9,
        "{actual:?} != {expected:?}"
    );
    assert!(
        (actual[1] - expected[1]).abs() < 1e-9,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn control_points_and_round_trip() {
    let map = parse(&sheet());
    close(map.world_to_image(10.0, 20.0), [100.0, 200.0]);
    close(map.world_to_image(110.0, 20.0), [300.0, 200.0]);
    close(map.image_to_world(100.0, 200.0), [10.0, 20.0]);
    close(map.image_to_world(300.0, 200.0), [110.0, 20.0]);
    let [u, v] = map.world_to_image(45.0, -30.0);
    close(map.image_to_world(u, v), [45.0, -30.0]);
    assert_eq!(
        MapSheet::parse(&serde_json::to_string(&map).unwrap()).unwrap(),
        map
    );
}

#[test]
fn rotated_control_points() {
    let mut value = sheet();
    value["world_to_image"] = json!({
        "a": [10, 20], "b": [13, 24],
        "a_px": [100, 200], "b_px": [92, 206]
    });
    let map = parse(&value);
    close(map.world_to_image(10.0, 20.0), [100.0, 200.0]);
    close(map.world_to_image(13.0, 24.0), [92.0, 206.0]);
    close(map.image_to_world(100.0, 200.0), [10.0, 20.0]);
    close(map.image_to_world(92.0, 206.0), [13.0, 24.0]);
    close(map.world_to_image(11.0, 20.0), [100.0, 202.0]);
    let [u, v] = map.world_to_image(50.0, -17.0);
    close(map.image_to_world(u, v), [50.0, -17.0]);
}

#[test]
fn grid_precision_truncation_and_wrap() {
    let mut map = parse(&sheet());
    for (figures, expected) in [
        (4, "1245"),
        (6, "123456"),
        (8, "12344567"),
        (10, "1234545678"),
    ] {
        map.grid.figures = figures;
        assert_eq!(map.grid_reference(13345.99, -43678.99), expected);
        assert_eq!(map.grid_reference(113345.99, -143678.99), expected);
    }
    map.grid.figures = 10;
    assert_eq!(map.grid_reference(999.99, 2000.01), "9999999999");
    assert_eq!(map.grid_reference(1000.0, 2000.0), "0000000000");
    assert_eq!(map.grid_reference(f64::NAN, 0.0), "");
}

#[test]
fn cardinal_and_diagonal_bearings_and_distance() {
    for (to, degrees, mils) in [
        ([0.0, -1.0], 0.0, 0.0),
        ([1.0, 0.0], 90.0, 1600.0),
        ([0.0, 1.0], 180.0, 3200.0),
        ([-1.0, 0.0], 270.0, 4800.0),
        ([1.0, -1.0], 45.0, 800.0),
        ([0.0, 0.0], 0.0, 0.0),
    ] {
        let (actual_deg, actual_mils) = bearing([0.0, 0.0], to);
        assert!((actual_deg - degrees).abs() < 1e-9);
        assert!((actual_mils - mils).abs() < 1e-9);
    }
    assert_eq!(distance_m([1.0, 2.0], [4.0, 6.0]), 5.0);
}

#[test]
fn invalid_fields_are_refused_by_deserialization_and_named() {
    for (path, replacement, expected) in [
        ("/name", json!(""), "name"),
        ("/image", json!("../image.png"), "image"),
        ("/world_to_image/a", json!([0]), "world_to_image.a"),
        ("/world_to_image/b", json!([10, 20]), "world_to_image.b"),
        (
            "/world_to_image/b_px",
            json!([100, 200]),
            "world_to_image.b_px",
        ),
        ("/grid/origin_m", json!("bad"), "grid.origin_m"),
        ("/grid/square_m", json!(0), "grid.square_m"),
        ("/grid/square_m", json!(-1), "grid.square_m"),
        ("/grid/figures", json!(5), "grid.figures"),
        ("/grid/figures", json!("6"), "grid.figures"),
    ] {
        let mut value = sheet();
        *value.pointer_mut(path).unwrap() = replacement;
        let error = MapSheet::parse(&value.to_string()).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    for (path, key, expected) in [
        ("", "extra", "extra"),
        ("/world_to_image", "extra", "world_to_image.extra"),
        ("/grid", "extra", "grid.extra"),
    ] {
        let mut value = sheet();
        value.pointer_mut(path).unwrap()[key] = json!(1);
        let error = serde_json::from_value::<MapSheet>(value)
            .unwrap_err()
            .to_string();
        assert!(error.contains(expected), "{error}");
    }
    let mut map = parse(&sheet());
    map.world_to_image.a[0] = f64::NAN;
    assert!(map.validate().unwrap_err().contains("world_to_image.a"));
    map = parse(&sheet());
    map.grid.square_m = f64::INFINITY;
    assert!(map.validate().unwrap_err().contains("grid.square_m"));
}

// ---- the sheets a pack declares, and the player's private notes ----

mod common;

use common::{pack, packs};
use gamecraft_project::{Manifest, MapNotes, Project};

const WITH_MAP: &str = r#"{"gamecraft_pack": 1, "id": "land", "worlds": ["valley"],
  "maps": [{"name": "valley", "image": "maps/valley.png",
            "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [2000, 0]},
            "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}}]}"#;

#[test]
fn a_pack_declares_its_map_sheets_in_its_manifest() {
    let m = Manifest::parse(WITH_MAP, "pack.json").unwrap();
    assert_eq!(m.maps.len(), 1);
    assert_eq!(m.maps[0].name, "valley");
    assert_eq!(m.maps[0].image, "maps/valley.png");
    // East is +x and up the image is north (-z): two pixels a metre.
    close(m.maps[0].world_to_image(500.0, 500.0), [1000.0, 1000.0]);
    close(m.maps[0].world_to_image(500.0, -500.0), [1000.0, -1000.0]);
    // Written only when there are any, and read back the same.
    let plain = Manifest::new("land", "Land", vec!["valley".into()]);
    let text = plain.to_text().unwrap();
    assert!(!text.contains("maps"), "{text}");
    let text = m.to_text().unwrap();
    assert!(text.contains("\"maps\""), "{text}");
    assert!(text.contains("\"gamecraft_pack\": 1"), "{text}");
    let again = Manifest::parse(&text, "pack.json").unwrap();
    assert_eq!(again, m);
}

#[test]
fn a_manifest_refuses_a_bad_sheet_naming_its_field() {
    let bad = |maps: Value| {
        let mut value: Value = serde_json::from_str(WITH_MAP).unwrap();
        value["maps"] = maps;
        Manifest::parse(&value.to_string(), "pack.json")
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    };
    assert!(bad(json!([])).is_empty(), "no sheets is fine");
    for (maps, expected) in [
        // The sheet's own rules, through the manifest.
        (
            json!([{"name": "valley", "image": "maps/valley.png",
                    "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [0, 0]},
                    "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}}]),
            "maps[0].world_to_image.b_px",
        ),
        (
            json!([{"name": "valley", "image": "maps/valley.png",
                    "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [2000, 0]},
                    "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6},
                    "scale": 1}]),
            "maps[0].scale",
        ),
        // The image is an asset: inside assets/, a PNG or a JPEG.
        (
            json!([{"name": "valley", "image": "../valley.png",
                    "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [2000, 0]},
                    "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}}]),
            "maps[0].image",
        ),
        (
            json!([{"name": "valley", "image": "maps/valley.tiff",
                    "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [2000, 0]},
                    "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}}]),
            "maps[0].image",
        ),
        // A name twice.
        (
            json!([
                {"name": "valley", "image": "maps/a.png",
                 "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [2000, 0]},
                 "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}},
                {"name": "valley", "image": "maps/b.png",
                 "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [2000, 0]},
                 "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}}]),
            "maps[1].name",
        ),
    ] {
        let error = bad(maps);
        assert!(error.contains(expected), "{error}");
    }
    // At most 16 sheets.
    let many: Vec<Value> = (0..17)
        .map(|i| {
            json!({"name": format!("m{i}"), "image": "maps/a.png",
                   "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [2000, 0]},
                   "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}})
        })
        .collect();
    assert!(bad(json!(many)).contains("maps"));
    // A sheet's image is among the manifest's asset paths, as the sounds' samples are.
    let m = Manifest::parse(WITH_MAP, "pack.json").unwrap();
    assert_eq!(m.map_images(), ["maps/valley.png"]);
}

#[test]
fn a_project_lists_the_sheets_of_its_packs_by_name_and_a_later_pack_replaces_one() {
    let land = pack(
        "land",
        &[
            ("pack.json", WITH_MAP),
            ("worlds/valley/world.json", r#"{"gamecraft_world": 1}"#),
        ],
    );
    let game = pack(
        "game",
        &[(
            "pack.json",
            r#"{"gamecraft_pack": 1, "id": "game", "depends": [{"id": "land"}],
                    "maps": [
                      {"name": "aerial", "image": "maps/aerial.jpg",
                       "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [4000, 0]},
                       "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 8}},
                      {"name": "valley", "image": "maps/valley_v2.png",
                       "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [1000, 0], "b_px": [3000, 0]},
                       "grid": {"origin_m": [0, 0], "square_m": 1000, "figures": 6}}]}"#,
        )],
    );
    let all = packs(vec![("land", land), ("game", game)]);
    let (project, _world) = Project::load("game", &all, None).unwrap();
    let maps = project.maps();
    assert_eq!(maps.len(), 2);
    assert_eq!(maps["aerial"].grid.figures, 8);
    assert_eq!(maps["aerial"].image, "maps/aerial.jpg");
    // The later pack's sheet of the same name replaces the earlier one's.
    assert_eq!(maps["valley"].image, "maps/valley_v2.png");
    close(maps["valley"].world_to_image(1000.0, 0.0), [3000.0, 0.0]);
    let names: Vec<&str> = maps.keys().copied().collect();
    assert_eq!(names, ["aerial", "valley"], "by name");
    // The land pack alone has its own valley.
    let (project, _world) = Project::load("land", &all, None).unwrap();
    let maps = project.maps();
    assert_eq!(maps.len(), 1);
    assert_eq!(maps["valley"].image, "maps/valley.png");
}

#[test]
fn notes_are_strokes_and_markers_with_short_text() {
    let text = r#"{"gamecraft_map_notes": 1,
      "strokes": [[[10.5, 20.0], [11.0, 21.0]], [[0, 0], [1, 1], [2, 0]]],
      "markers": [{"at": [100.0, -50.0], "text": "bridge"}]}"#;
    let notes = MapNotes::parse(text).unwrap();
    assert_eq!(notes.strokes.len(), 2);
    assert_eq!(
        notes.strokes[1].points,
        [[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]]
    );
    assert_eq!(notes.markers[0].text, "bridge");
    assert_eq!(notes.markers[0].at, [100.0, -50.0]);
    // Written with a stable order and read back the same; empty notes are two empty lists.
    let written = notes.to_text().unwrap();
    assert!(
        written.starts_with("{\n  \"gamecraft_map_notes\": 1"),
        "{written}"
    );
    assert_eq!(MapNotes::parse(&written).unwrap(), notes);
    assert_eq!(
        MapNotes::default().to_text().unwrap(),
        "{\n  \"gamecraft_map_notes\": 1,\n  \"strokes\": [],\n  \"markers\": []\n}\n"
    );
    // The limits, each refusal naming its field.
    let point = |x: i32| json!([x, x]);
    let long_stroke: Vec<Value> = (0..257).map(point).collect();
    let many_strokes: Vec<Value> = (0..65).map(|_| json!([[0, 0], [1, 1]])).collect();
    let many_markers: Vec<Value> = (0..65)
        .map(|i| json!({"at": [0, 0], "text": format!("m{i}")}))
        .collect();
    for (pointer, replacement, expected) in [
        ("/strokes/0", json!([[0, 0]]), "strokes[0]"),
        ("/strokes", json!(long_stroke), "strokes[0]"),
        ("/strokes", json!(many_strokes), "strokes"),
        ("/strokes/0/0", json!([0, "x"]), "strokes[0][0]"),
        ("/strokes/0/0", json!([0]), "strokes[0][0]"),
        ("/markers", json!(many_markers), "markers"),
        ("/markers/0/at", json!([0, f64::NAN]), "markers[0].at"),
        ("/markers/0/text", json!(""), "markers[0].text"),
        ("/markers/0/text", json!("x".repeat(33)), "markers[0].text"),
        ("/markers/0/text", json!("a\nb"), "markers[0].text"),
        ("/markers/0/text", json!(7), "markers[0].text"),
    ] {
        let mut doc: Value = serde_json::from_str(text).unwrap();
        *doc.pointer_mut(pointer).unwrap() = replacement;
        let error = MapNotes::parse(&doc.to_string())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(error.contains(expected), "{pointer}: {error}");
    }
    for (key, expected) in [("extra", "extra"), ("colour", "colour")] {
        let mut value: Value = serde_json::from_str(text).unwrap();
        value[key] = json!(1);
        let error = MapNotes::parse(&value.to_string())
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(error.contains(expected), "{error}");
    }
    let mut value: Value = serde_json::from_str(text).unwrap();
    value["gamecraft_map_notes"] = json!(2);
    assert!(
        MapNotes::parse(&value.to_string())
            .unwrap_err()
            .contains("gamecraft_map_notes")
    );
    value.as_object_mut().unwrap().remove("gamecraft_map_notes");
    // A file without the key is version 1, as every format's is.
    assert_eq!(MapNotes::parse(&value.to_string()).unwrap(), notes);
    value.as_object_mut().unwrap().remove("strokes");
    value["markers"][0]["extra"] = json!(1);
    assert!(
        MapNotes::parse(&value.to_string())
            .unwrap_err()
            .contains("markers[0].extra"),
        "a marker's unknown key names the marker"
    );
    // Numbers that are not finite cannot come from a file; a program's are refused.
    let mut notes = MapNotes::default();
    notes.strokes.push(gamecraft_project::Stroke {
        points: vec![[0.0, f64::NAN], [1.0, 1.0]],
    });
    assert!(notes.validate().unwrap_err().contains("strokes[0][0]"));
}
