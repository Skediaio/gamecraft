#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use gamecraft_math::Portable;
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
fn grid_frame_parses_and_rejects_bad_control_points() {
    let mut value = sheet();
    value["grid"] = json!({
        "world_to_grid": {"a_m": [0, 0], "a_grid": [0, 0],
                          "b_m": [1000, 0], "b_grid": [1000, 0]},
        "square_m": 1000, "figures": 10
    });
    let map = parse(&value);
    assert_eq!(parse(&serde_json::to_value(&map).unwrap()), map);
    for (field, replacement, expected) in [
        ("b_m", json!([0, 0]), "world_to_grid.b_m"),
        ("b_grid", json!([0, 0]), "world_to_grid.b_grid"),
        ("b_grid", json!([1200, 0]), "world_to_grid"),
        ("a_grid", json!([null, 0]), "world_to_grid.a_grid"),
    ] {
        let mut bad = value.clone();
        bad["grid"]["world_to_grid"][field] = replacement;
        let error = MapSheet::parse(&bad.to_string()).unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    value["grid"]["origin_m"] = json!([0, 0]);
    let error = MapSheet::parse(&value.to_string()).unwrap_err();
    assert!(
        error.contains("origin_m") && error.contains("world_to_grid"),
        "{error}"
    );
}

#[test]
fn rotated_grid_coordinates_and_references_at_sheet_corners() {
    let theta = 1.5_f64.to_radians();
    let (sin, cos) = theta.psin_cos();
    let mut value = sheet();
    value["world_to_image"] = json!({
        "a": [0, 0], "a_px": [0, 0], "b": [10000, 0], "b_px": [1000, 0]
    });
    value["grid"] = json!({
        "world_to_grid": {"a_m": [5000, 5000], "a_grid": [50000, 50000],
            "b_m": [6000, 5000], "b_grid": [50000.0 + 1000.0*cos, 50000.0 + 1000.0*sin]},
        "square_m": 1000, "figures": 10
    });
    let map = parse(&value);
    for (u, v) in [(0.0, 0.0), (1000.0, 0.0), (1000.0, 1000.0), (0.0, 1000.0)] {
        let [x, z] = map.image_to_world(u, v);
        let east = 50000.0 + cos * (x - 5000.0) + sin * (z - 5000.0);
        let north = 50000.0 + sin * (x - 5000.0) - cos * (z - 5000.0);
        let [actual_e, actual_n] = map.world_to_grid(x, z);
        assert!((actual_e - east).abs() < 0.01 && (actual_n - north).abs() < 0.01);
        assert!((actual_e - (50000.0 + x - 5000.0)).abs() > 100.0);
        assert_eq!(
            map.grid_reference(x, z),
            format!("{:05}{:05}", east.floor() as u32, north.floor() as u32)
        );
        close(map.grid_to_world(actual_e, actual_n), [x, z]);
    }
}

#[test]
fn grid_frame_validates_programmatic_nonfinite_and_manifest_paths() {
    let mut value = sheet();
    value["grid"] = json!({"world_to_grid": {
        "a_m": [0, 0], "b_m": [1000, 0], "a_grid": [0, 0], "b_grid": [1000, 0]
    }, "square_m": 1000, "figures": 6});
    for (field, expected) in [
        ("a_m", "a_m"),
        ("b_m", "b_m"),
        ("a_grid", "a_grid"),
        ("b_grid", "b_grid"),
    ] {
        let mut map = parse(&value);
        let frame = map.grid.world_to_grid.as_mut().unwrap();
        match field {
            "a_m" => frame.a_m[0] = f64::NAN,
            "b_m" => frame.b_m[0] = f64::INFINITY,
            "a_grid" => frame.a_grid[0] = f64::NAN,
            _ => frame.b_grid[0] = f64::INFINITY,
        }
        assert!(
            map.validate()
                .unwrap_err()
                .contains(&format!("grid.world_to_grid.{expected}"))
        );
    }
    value["grid"]["world_to_grid"]["b_grid"] = json!([1200, 0]);
    let manifest =
        json!({"gamecraft_pack": 1, "id": "land", "worlds": ["valley"], "maps": [value]});
    let error = Manifest::parse(&manifest.to_string(), "pack.json")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("maps[0].grid.world_to_grid.b_grid"),
        "{error}"
    );
}

#[test]
fn a_sheet_font_round_trips_and_names_invalid_fields() {
    let mut value = sheet();
    value["font"] = json!({"image": "ui/font.png", "chars": "0123456789 °", "height": 0.05});
    let map = parse(&value);
    assert_eq!(parse(&serde_json::to_value(&map).unwrap()), map);
    let manifest =
        json!({"gamecraft_pack": 1, "id": "land", "worlds": ["valley"], "maps": [value.clone()]});
    let parsed = Manifest::parse(&manifest.to_string(), "pack.json").unwrap();
    assert!(parsed.map_images().contains(&"ui/font.png"));
    for (field, invalid) in [
        ("chars", json!("01\t")),
        ("image", json!("../bad.png")),
        ("height", json!(0)),
    ] {
        let mut bad = manifest.clone();
        bad["maps"][0]["font"][field] = invalid;
        let error = Manifest::parse(&bad.to_string(), "pack.json")
            .unwrap_err()
            .to_string();
        assert!(error.contains(&format!("maps[0].font.{field}")), "{error}");
    }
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

use crate::common;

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
    assert_eq!(
        serde_json::to_value(&m.maps[0].image).unwrap(),
        json!("maps/valley.png")
    );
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
    assert_eq!(
        serde_json::to_value(&maps["aerial"].image).unwrap(),
        json!("maps/aerial.jpg")
    );
    // The later pack's sheet of the same name replaces the earlier one's.
    assert_eq!(
        serde_json::to_value(&maps["valley"].image).unwrap(),
        json!("maps/valley_v2.png")
    );
    close(maps["valley"].world_to_image(1000.0, 0.0), [3000.0, 0.0]);
    let names: Vec<&str> = maps.keys().copied().collect();
    assert_eq!(names, ["aerial", "valley"], "by name");
    // The land pack alone has its own valley.
    let (project, _world) = Project::load("land", &all, None).unwrap();
    let maps = project.maps();
    assert_eq!(maps.len(), 1);
    assert_eq!(
        serde_json::to_value(&maps["valley"].image).unwrap(),
        json!("maps/valley.png")
    );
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

#[test]
fn tiled_sheet_preserves_calibration_and_reports_bad_cells() {
    let single = parse(&sheet());
    let mut value = sheet();
    value["image"] = json!({
        "tiles": [["maps/a.png", "maps/b.png"], ["maps/c.png", "maps/d.png"]],
        "tile_px": [512, 512]
    });
    let tiled = parse(&value);
    for (x, z) in [(0.0, 0.0), (500.0, 500.0), (1000.0, 1000.0)] {
        assert_eq!(single.world_to_image(x, z), tiled.world_to_image(x, z));
        assert_eq!(single.grid_reference(x, z), tiled.grid_reference(x, z));
    }
    value["grid"] = json!({
        "world_to_grid": {
            "a_m": [0, 0], "a_grid": [500, 300],
            "b_m": [1000, 0], "b_grid": [500, 1300]
        },
        "square_m": 1000, "figures": 6
    });
    let tiled = parse(&value);
    let mut same_grid = value.clone();
    same_grid["image"] = sheet()["image"].clone();
    let single = parse(&same_grid);
    for (x, z) in [(0.0, 0.0), (500.0, 500.0), (1000.0, 1000.0)] {
        assert_eq!(single.grid_reference(x, z), tiled.grid_reference(x, z));
    }
    let serialized = serde_json::to_value(&tiled).unwrap();
    assert_eq!(serialized["image"], value["image"]);
    assert_eq!(parse(&serialized), tiled);

    for (image, field) in [
        (
            json!({"tiles": [["a.png"], []], "tile_px": [32, 32]}),
            "map.image.tiles[1][0]",
        ),
        (
            json!({"tiles": [["a.png", "../b.png"]], "tile_px": [32, 32]}),
            "map.image.tiles[0][1]",
        ),
        (
            json!({"tiles": [["a.png", 9]], "tile_px": [32, 32]}),
            "map.image.tiles[0][1]",
        ),
        (
            json!({"tiles": [["a.png"]], "tile_px": [8193, 32]}),
            "map.image.tile_px",
        ),
    ] {
        value["image"] = image;
        let error = MapSheet::parse(&value.to_string()).unwrap_err();
        assert!(error.contains(field), "{error}");
    }
}

#[test]
fn tile_dimensions_and_missing_assets_name_the_cell() {
    let mut value = sheet();
    value["image"] = json!({
        "tiles": [["a.png", "b.png"], ["c.png", "d.png"]],
        "tile_px": [32, 24]
    });
    let tiled = parse(&value);
    let mut dimensions = |path: &str| match path {
        "a.png" => Some((32, 24)),
        "b.png" => Some((20, 24)),
        "c.png" => Some((32, 18)),
        "d.png" => Some((20, 18)),
        _ => None,
    };
    let layout = tiled.image.layout(&mut dimensions).unwrap();
    assert_eq!(layout.pixels, (52, 42));
    assert_eq!(layout.tiles[3].offset, [32, 24]);
    for bad in [None, Some((19, 18)), Some((20, 17)), Some((33, 18))] {
        let Err(error) = tiled.image.layout(&mut |path| {
            if path == "d.png" {
                bad
            } else {
                dimensions(path)
            }
        }) else {
            panic!("accepted invalid edge dimensions {bad:?}");
        };
        assert!(error.contains("image.tiles[1][1]"), "{error}");
        assert!(error.contains("d.png"), "{error}");
    }

    value["image"] = json!({
        "tiles": [["a.png", "b.png"]], "tile_px": [8192, 8192]
    });
    let wide = parse(&value);
    let layout = wide.image.layout(&mut |_| Some((8192, 8192))).unwrap();
    assert_eq!(layout.pixels, (16384, 8192));
    value["image"]["tiles"][0] = json!(["a.png", "b.png", "c.png"]);
    assert!(
        MapSheet::parse(&value.to_string())
            .unwrap_err()
            .contains("image.tiles")
    );
    value["image"] = json!({
        "tiles": [["a.png", "b.png"]], "tile_px": [32, 24]
    });

    let mut manifest: Value = serde_json::from_str(WITH_MAP).unwrap();
    manifest["maps"][0] = value;
    let text = manifest.to_string();
    let mut source = pack("land", &[("pack.json", &text)]);
    let error = gamecraft_project::pack_assets("land", &packs(vec![("land", source.clone())]))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("maps[0].image.tiles[0][0]") && error.contains("a.png"),
        "{error}"
    );

    let asset = "assets/a.png";
    let record = "assets/a.png.license.json";
    source
        .assets
        .extend([(asset.into(), 16), (record.into(), 100)]);
    source.files.insert(
        record.into(),
        json!({
            "license": "OFL-1.1", "author": "Example", "source_url": "https://example.com/font",
            "copyright": "Copyright 2026 Example"
        })
        .to_string(),
    );
    let error = gamecraft_project::pack_assets("land", &packs(vec![("land", source)]))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("maps[0].image.tiles[0][0]") && error.contains("OFL-1.1"),
        "{error}"
    );
}
