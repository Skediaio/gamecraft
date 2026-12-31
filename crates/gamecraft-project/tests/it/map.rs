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
    let (written, left_out) = notes.to_text();
    assert!(left_out.is_empty(), "{left_out:?}");
    assert!(
        written.starts_with("{\n  \"gamecraft_map_notes\": 1"),
        "{written}"
    );
    assert_eq!(MapNotes::parse(&written).unwrap(), notes);
    assert_eq!(
        MapNotes::default().to_text(),
        (
            "{\n  \"gamecraft_map_notes\": 1,\n  \"strokes\": [],\n  \"markers\": []\n}\n"
                .to_string(),
            Vec::<String>::new()
        )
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

/// One mark that is refused never takes the others with it (request 231): the notes are
/// written with every stroke and marker that keeps the rules, and each that breaks one is left
/// out and named. Before, the first refusal kept the whole file from being written, so a marker
/// with a control character took every line drawn after it along.
#[test]
fn one_refused_mark_never_takes_the_others_with_it() {
    use gamecraft_project::{MAX_MARKERS, Marker, Stroke};
    let mut notes = MapNotes::new();
    notes.strokes.push(Stroke {
        points: vec![[10.0, 20.0], [11.0, 21.0]],
    });
    notes.strokes.push(Stroke {
        points: vec![[0.0, 0.0]],
    });
    notes.markers.push(Marker {
        at: [100.0, -50.0],
        text: "bridge".into(),
    });
    notes.markers.push(Marker {
        at: [1.0, 2.0],
        text: "wadi\r".into(),
    });
    notes.markers.push(Marker {
        at: [3.0, 4.0],
        text: String::new(),
    });
    notes.markers.push(Marker {
        at: [5.0, 6.0],
        text: "ford".into(),
    });
    assert!(notes.validate().is_err());
    let (text, left_out) = notes.to_text();
    assert_eq!(
        left_out,
        [
            "strokes[1] has 1 points; a stroke has 2 to 256",
            "markers[1].text has a control character; it must be text in one line",
            "markers[2].text is 0 characters; it must be 1 to 32",
        ]
    );
    let kept = MapNotes::parse(&text).unwrap();
    assert_eq!(kept.strokes.len(), 1);
    assert_eq!(kept.strokes[0].points, [[10.0, 20.0], [11.0, 21.0]]);
    let texts: Vec<&str> = kept.markers.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(texts, ["bridge", "ford"], "in the order of the notes");
    // A list past its cap keeps its first entries; the cap is named once.
    let mut many = MapNotes::new();
    for i in 0..(MAX_MARKERS + 2) {
        many.markers.push(Marker {
            at: [i as f64, 0.0],
            text: format!("m{i}"),
        });
    }
    let (text, left_out) = many.to_text();
    assert_eq!(
        left_out,
        [format!(
            "markers holds {}; a sheet's notes hold at most {MAX_MARKERS} markers",
            MAX_MARKERS + 2
        )]
    );
    let kept = MapNotes::parse(&text).unwrap();
    assert_eq!(kept.markers.len(), MAX_MARKERS);
    assert_eq!(kept.markers[0].text, "m0");
    assert_eq!(
        kept.markers.last().map(|m| m.text.as_str()),
        Some(format!("m{}", MAX_MARKERS - 1).as_str())
    );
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
    let layout = tiled
        .image
        .as_ref()
        .unwrap()
        .layout(&mut dimensions)
        .unwrap();
    assert_eq!(layout.pixels, (52, 42));
    assert_eq!(layout.tiles[3].offset, [32, 24]);
    for bad in [None, Some((19, 18)), Some((20, 17)), Some((33, 18))] {
        let Err(error) = tiled.image.as_ref().unwrap().layout(&mut |path| {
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
    let layout = wide
        .image
        .as_ref()
        .unwrap()
        .layout(&mut |_| Some((8192, 8192)))
        .unwrap();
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

#[test]
fn vector_only_sheet_accepts_each_feature_and_round_trips() {
    let value = json!({
        "name": "survey",
        "grid": {"origin_m": [0,0], "square_m": 100, "figures": 6},
        "font": {"image": "atlas.png", "chars": "AB"},
        "vector": {
            "extent_m": [[-10,-20],[100,200]], "features": [
                {"kind":"area","outer":[[0,0],[10,0],[10,10]],"fill":[0,1,0,1]},
                {"kind":"line","points":[[0,0],[1,1]],"color":[1,1,1,1],"width_px":1},
                {"kind":"label","at":[5,5],"text":"AB","size_px":12},
                {"kind":"point","at":[10,20],"image":"symbol.png","size_px":16}
            ]
        }
    });
    let parsed = MapSheet::parse(&value.to_string());
    assert!(parsed.is_ok(), "{parsed:?}");
    let map = parsed.unwrap();
    assert_eq!(parse(&serde_json::to_value(&map).unwrap()), map);
    close(map.world_to_image(-10.0, -20.0), [0.0, 0.0]);
}

#[test]
fn vector_line_caps_round_trip_and_default_to_flat() {
    let round = json!({"kind":"line","points":[[0,0],[1,1],[2,0]],"color":[1,1,1,1],
        "width_m":2,"caps":"round"});
    let parsed = MapSheet::parse(&vector_sheet(json!([round])).to_string()).unwrap();
    let Value::Object(map) = serde_json::to_value(&parsed).unwrap() else {
        panic!("a sheet serialises to an object");
    };
    let features = map["vector"]["features"].as_array().unwrap();
    assert_eq!(features[0]["caps"], json!("round"));
    assert_eq!(parse(&serde_json::to_value(&parsed).unwrap()), parsed);

    let flat = json!({"kind":"line","points":[[0,0],[1,1]],"color":[1,1,1,1],"width_px":1});
    let parsed = MapSheet::parse(&vector_sheet(json!([flat])).to_string()).unwrap();
    let Value::Object(map) = serde_json::to_value(&parsed).unwrap() else {
        panic!("a sheet serialises to an object");
    };
    let features = map["vector"]["features"].as_array().unwrap();
    assert!(features[0].get("caps").is_none(), "{features:?}");
}

fn vector_sheet(features: Value) -> Value {
    json!({
        "name": "survey",
        "grid": {"origin_m": [0,0], "square_m": 100, "figures": 6},
        "font": {"image": "atlas.png", "chars": "AB"},
        "vector": {"extent_m": [[-10,-20],[100,200]], "features": features}
    })
}

#[test]
fn vector_features_refuse_invalid_fields_by_index() {
    for (feature, field) in [
        (
            json!({"kind":"area","outer":[[0,0],[1,1],[2,2]],"fill":[0,1,0,1]}),
            "outer",
        ),
        (
            json!({"kind":"area","outer":[[0,0],[20,0],[10,20]],"holes":[[[40,40],[50,40],[45,50]]],"fill":[0,1,0,1]}),
            "holes[0]",
        ),
        (
            json!({"kind":"area","outer":[[0,0],[10,0],[0,10]],"fill":[0,2,0,1]}),
            "fill",
        ),
        (
            json!({"kind":"area","outer":[[0,0],[10,0],[0,10]],"fill":[0,1,0,1],"outline":{"color":[0,0,0,1],"width_px":0}}),
            "outline.width_px",
        ),
        (
            json!({"kind":"line","points":[[0,0],[1,1]],"color":[1,1,1,1],"width_px":1,"width_m":1}),
            "width_m",
        ),
        (
            json!({"kind":"line","points":[[0,0],[0,0]],"color":[1,1,1,1],"width_m":1}),
            "points[1]",
        ),
        (
            json!({"kind":"line","points":[[0,0],[1,1]],"color":[1,1,1,1],"width_px":1,"dash_m":0}),
            "dash_m",
        ),
        (
            json!({"kind":"line","points":[[0,0],[1,1]],"color":[1,1,1,1],"width_px":1,"caps":"pointy"}),
            "caps",
        ),
        (
            json!({"kind":"label","at":[5,5],"text":"C","size_px":12}),
            "text",
        ),
        (
            json!({"kind":"label","at":[5,5],"text":"AB","size_px":12,"min_zoom":2,"max_zoom":1}),
            "max_zoom",
        ),
        (
            json!({"kind":"label","at":[5,5],"text":"AB","size_px":12,"rotation_deg":"no"}),
            "rotation_deg",
        ),
        (
            json!({"kind":"label","at":[5,5],"text":"AB","size_px":12,"halo":{"color":[0,0,0,1],"width_px":0}}),
            "halo.width_px",
        ),
        (
            json!({"kind":"point","at":[10,20],"image":"../symbol.png","size_px":16}),
            "image",
        ),
        (
            json!({"kind":"point","at":[10,20],"image":"symbol.png","size_px":0}),
            "size_px",
        ),
        (
            json!({"kind":"point","at":[null,20],"image":"symbol.png","size_px":16}),
            "at",
        ),
        (
            json!({"kind":"point","at":[10,20],"image":"symbol.png","size_px":16,"layer":"top"}),
            "layer",
        ),
        (json!({"kind":"unknown"}), "kind"),
    ] {
        let value = vector_sheet(json!([feature]));
        let error = MapSheet::parse(&value.to_string()).unwrap_err();
        assert!(
            error.contains(&format!("vector.features[0].{field}")),
            "{error}"
        );
    }
    let mut value = vector_sheet(json!([{"kind":"label","at":[5,5],"text":"AB","size_px":12}]));
    value.as_object_mut().unwrap().remove("font");
    let error = MapSheet::parse(&value.to_string()).unwrap_err();
    assert!(
        error.contains("vector.features[0].text") && error.contains("font"),
        "{error}"
    );

    value["vector"]["extent_m"] = json!([[0, 0], [1, 0]]);
    let error = MapSheet::parse(&value.to_string()).unwrap_err();
    assert!(error.contains("vector.extent_m"), "{error}");
}

#[test]
fn vector_feature_and_generated_work_caps_name_the_feature() {
    use gamecraft_project::map::{
        MAX_MAP_VECTOR_DASHES, MAX_MAP_VECTOR_FEATURE_VERTICES, MAX_MAP_VECTOR_FEATURES,
        MAX_MAP_VECTOR_LABEL_CHARS, MAX_MAP_VECTOR_POINT_IMAGES, MAX_MAP_VECTOR_PRIMITIVES,
        MAX_MAP_VECTOR_VERTICES,
    };
    let point = json!({"kind":"point","at":[10,20],"image":"symbol.png","size_px":16});
    let line = |count: usize| {
        let points: Vec<_> = (0..count).map(|i| [i, 0]).collect();
        json!({"kind":"line","points":points,"color":[1,1,1,1],"width_px":1})
    };
    // A filled polygon under a parabola: its vertices cost one triangle each, so the sheet's
    // vertex cap binds before its quad cap (a line costs four quads a vertex: its discs).
    let polygon = |count: usize| {
        let points: Vec<_> = (0..count).map(|i| [i, i * i / 1000]).collect();
        json!({"kind":"area","outer":points,"fill":[0,1,0,1]})
    };
    let excess_label = json!({"kind":"label","at":[1,1],"size_px":16,
        "text": "A".repeat(MAX_MAP_VECTOR_LABEL_CHARS + 1)});
    let one_halo_label = json!({"kind":"label","at":[1,1],"size_px":16,
        "text": "A".repeat(MAX_MAP_VECTOR_LABEL_CHARS),
        "halo":{"color":[0,0,0,1],"width_px":8}});
    let label_limit = MAX_MAP_VECTOR_PRIMITIVES / (MAX_MAP_VECTOR_LABEL_CHARS * 198);
    let sprites = (0..=MAX_MAP_VECTOR_POINT_IMAGES)
        .map(|i| {
            json!({"kind":"point","at":[0,0],"size_px":16,
        "image":format!("symbol_{i}.png")})
        })
        .collect::<Vec<_>>();
    for (features, index, cap) in [
        (
            sprites,
            MAX_MAP_VECTOR_POINT_IMAGES,
            MAX_MAP_VECTOR_POINT_IMAGES,
        ),
        (
            vec![point; MAX_MAP_VECTOR_FEATURES + 1],
            MAX_MAP_VECTOR_FEATURES,
            MAX_MAP_VECTOR_FEATURES,
        ),
        (
            vec![line(MAX_MAP_VECTOR_FEATURE_VERTICES + 1)],
            0,
            MAX_MAP_VECTOR_FEATURE_VERTICES,
        ),
        (
            vec![
                polygon(MAX_MAP_VECTOR_FEATURE_VERTICES);
                MAX_MAP_VECTOR_VERTICES / MAX_MAP_VECTOR_FEATURE_VERTICES + 1
            ],
            MAX_MAP_VECTOR_VERTICES / MAX_MAP_VECTOR_FEATURE_VERTICES,
            MAX_MAP_VECTOR_VERTICES,
        ),
        (
            vec![
                json!({"kind":"line","points":[[0,0],[100,0]],"color":[1,1,1,1],
            "width_px":1,"dash_m":0.001}),
            ],
            0,
            MAX_MAP_VECTOR_DASHES,
        ),
        (vec![excess_label], 0, MAX_MAP_VECTOR_LABEL_CHARS),
        (
            vec![one_halo_label; label_limit + 1],
            label_limit,
            MAX_MAP_VECTOR_PRIMITIVES,
        ),
    ] {
        let value = vector_sheet(json!(features));
        let error = MapSheet::parse(&value.to_string()).unwrap_err();
        assert!(
            error.contains(&format!("vector.features[{index}]"))
                && error.contains(&cap.to_string()),
            "{error}"
        );
    }
}

#[test]
fn concave_polygon_with_hole_triangulates_its_exact_fill_area() {
    use gamecraft_project::map::VectorKind;
    let outer = [
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 10.0],
        [6.0, 10.0],
        [6.0, 4.0],
        [4.0, 4.0],
        [4.0, 10.0],
        [0.0, 10.0],
    ];
    let hole = [[1.0, 1.0], [1.0, 3.0], [3.0, 3.0], [3.0, 1.0]];
    let value =
        vector_sheet(json!([{"kind":"area","outer":outer,"holes":[hole],"fill":[0,1,0,1]}]));
    let map = parse(&value);
    let kind = &map.vector_layer().unwrap().features[0].kind;
    let VectorKind::Area { triangles, .. } = kind else {
        panic!("expected area")
    };
    let area = |ring: &[[f64; 2]]| {
        let doubled = ring
            .iter()
            .zip(ring.iter().cycle().skip(1))
            .map(|([ax, ay], [bx, by])| ax * by - ay * bx)
            .sum::<f64>();
        0.5 * doubled.abs()
    };
    let measured: f64 = triangles.iter().map(|tri| area(tri)).sum();
    let expected = area(&outer) - area(&hole);
    assert!(
        (measured - expected).abs() <= 1e-9,
        "{measured} ≠ {expected}"
    );
    for triangle in triangles {
        assert!(triangle.iter().flatten().all(|v| (0.0..=10.0).contains(v)));
        assert!(!overlaps_rect_interior(
            *triangle,
            [[4.0, 4.0], [6.0, 10.0]]
        ));
        assert!(!overlaps_rect_interior(*triangle, [[1.0, 1.0], [3.0, 3.0]]));
    }
}

// Separating axes for a triangle and axis-aligned rectangle. A shared
// boundary is allowed but every positive-area intersection is detected.
fn overlaps_rect_interior(triangle: [[f64; 2]; 3], [[x0, y0], [x1, y1]]: [[f64; 2]; 2]) -> bool {
    let rect = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let axes = [[1.0, 0.0], [0.0, 1.0]].into_iter().chain(
        triangle
            .iter()
            .zip(triangle.iter().cycle().skip(1))
            .map(|([x, y], [u, v])| [v - y, x - u]),
    );
    for [u, v] in axes {
        let project = |polygon: &[[f64; 2]]| {
            polygon
                .iter()
                .map(|[x, y]| u * x + v * y)
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), at| {
                    (lo.min(at), hi.max(at))
                })
        };
        let (a, b) = project(&triangle);
        let (c, d) = project(&rect);
        if b <= c || d <= a {
            return false;
        }
    }
    true
}

#[test]
fn an_external_vector_is_loaded_from_its_own_pack_and_keeps_its_reference() {
    use gamecraft_project::map::MAX_MAP_VECTOR_BYTES;
    let mut value = vector_sheet(json!([]));
    let vector = value["vector"].clone();
    let path = "maps/survey.json";
    value["vector"] = json!(path);
    let manifest =
        json!({"gamecraft_pack":1,"id":"land","worlds":["level"],"maps":[value]}).to_string();
    let source = pack(
        "land",
        &[
            ("pack.json", &manifest),
            ("worlds/level/world.json", r#"{"gamecraft_world":1}"#),
        ],
    );
    let load = |source| Project::load("land", &packs(vec![("land", source)]), None);
    let error = load(source.clone()).unwrap_err().to_string();
    assert!(
        error.contains(path) && error.contains("maps[0].vector"),
        "{error}"
    );
    let mut too_big = source.clone();
    too_big
        .files
        .insert(path.into(), " ".repeat(MAX_MAP_VECTOR_BYTES + 1));
    let error = load(too_big).unwrap_err().to_string();
    assert!(
        error.contains(path) && error.contains(&MAX_MAP_VECTOR_BYTES.to_string()),
        "{error}"
    );

    let mut source = source;
    source.files.insert(path.into(), vector.to_string());
    let (project, _) = load(source).unwrap();
    let maps = project.maps();
    let map = maps["survey"];
    assert_eq!(map.vector_path(), Some(path));
    assert_eq!(
        map.vector_layer().unwrap().extent_m,
        [[-10.0, -20.0], [100.0, 200.0]]
    );
    close(map.world_to_image(-10.0, -20.0), [0.0, 0.0]);
    assert_eq!(serde_json::to_value(map).unwrap()["vector"], json!(path));
}

#[test]
fn a_sheet_body_prepares_grid_clip_triangles_in_image_coordinates() {
    let mut raster = sheet();
    raster["body"] = json!([[50, 75], [110, 150]]);
    raster["max_zoom_px_per_m"] = json!(16);
    let rectangle = parse(&raster);
    assert_eq!(rectangle.max_zoom_px_per_m, Some(16.0));
    let rect = rectangle.body_image_triangles().unwrap();
    assert_eq!(rect.len(), 2);
    assert!(rect.iter().flatten().any(|&p| p == [50.0, 75.0]));
    assert!(rect.iter().flatten().any(|&p| p == [110.0, 150.0]));

    let mut vector = vector_sheet(json!([]));
    vector["body"] = json!([[-10, -20], [-5, -20], [-5, -10], [-8, -18], [-10, -10]]);
    let concave = parse(&vector);
    assert_eq!(parse(&serde_json::to_value(&concave).unwrap()), concave);
    let triangles = concave.body_image_triangles().unwrap();
    assert_eq!(triangles.len(), 3);
    assert!(triangles.iter().flatten().any(|&p| p == [0.0, 0.0]));
    assert!(
        triangles
            .iter()
            .flatten()
            .all(|p| p[0] >= 0.0 && p[1] >= 0.0)
    );

    for (field, invalid) in [
        ("body", json!([[100, 100], [0, 99]])),
        ("body", json!([[0, 0], [5, 5], [0, 5], [5, 0]])),
        ("max_zoom_px_per_m", json!(0)),
        ("max_zoom_px_per_m", json!(1e20)),
    ] {
        let mut bad = raster.clone();
        bad[field] = invalid;
        let error = MapSheet::parse(&bad.to_string()).unwrap_err();
        assert!(error.contains(field), "{error}");
    }
}

#[test]
fn polygon_with_multiple_holes_accepts_either_winding_and_file_order() {
    use gamecraft_project::map::VectorKind;
    let outer = [[0, 0], [0, 10], [10, 10], [10, 0]];
    let west = [[1, 2], [4, 2], [4, 8], [1, 8]];
    let east = [[7, 2], [7, 8], [9, 8], [9, 2]];
    for holes in [[west, east], [east, west]] {
        let value = vector_sheet(json!([{"kind":"area","outer":outer,
            "holes":holes,"fill":[0,1,0,1]}]));
        let map = parse(&value);
        let VectorKind::Area { triangles, .. } = &map.vector_layer().unwrap().features[0].kind
        else {
            panic!("expected area")
        };
        let mut area = 0.0;
        for &tri @ [[ax, ay], [bx, by], [cx, cy]] in triangles {
            area += ((bx - ax) * (cy - ay) - (by - ay) * (cx - ax)) * 0.5;
            assert!(!overlaps_rect_interior(tri, [[1.0, 2.0], [4.0, 8.0]]));
            assert!(!overlaps_rect_interior(tri, [[7.0, 2.0], [9.0, 8.0]]));
        }
        assert!((area - 70.0).abs() <= 1e-9, "{area}");
    }
}

#[test]
fn project_vector_labels_and_points_require_their_licensed_images() {
    use gamecraft_project::pack_assets;
    let label = json!({"kind":"label","at":[5,5],"text":"AB","size_px":12});
    let point = json!({"kind":"point","at":[10,20],"image":"symbol.png","size_px":16});
    let value = vector_sheet(json!([label, point]));
    let manifest = json!({"gamecraft_pack":1,"id":"land","maps":[value]}).to_string();
    let mut source = pack("land", &[("pack.json", &manifest)]);
    let check = |source| pack_assets("land", &packs(vec![("land", source)]));
    let error = check(source.clone()).unwrap_err().to_string();
    assert!(
        error.contains("maps[0].font.image") && error.contains("atlas.png"),
        "{error}"
    );

    let ofl = json!({"license":"OFL-1.1","author":"Example",
        "source_url":"https://example.com/font","copyright":"Copyright 2026 Example"})
    .to_string();
    let cc = json!({"license":"CC0-1.0","author":"Example",
        "source_url":"https://example.com/symbol"})
    .to_string();
    let mut add_image = |name, record: &str| {
        let asset = format!("assets/{name}");
        let record_path = format!("{asset}.license.json");
        source
            .assets
            .extend([(asset, 16), (record_path.clone(), record.len() as u64)]);
        source.files.insert(record_path, record.into());
        check(source.clone())
    };

    let error = add_image("atlas.png", &ofl).unwrap_err().to_string();
    assert!(
        error.contains("maps[0].vector.features[1].image") && error.contains("symbol.png"),
        "{error}"
    );
    let error = add_image("symbol.png", &ofl).unwrap_err().to_string();
    assert!(
        error.contains("maps[0].vector.features[1].image") && error.contains("OFL-1.1"),
        "{error}"
    );
    let assets = add_image("symbol.png", &cc).unwrap();
    assert!(assets.contains_key("atlas.png") && assets.contains_key("symbol.png"));

    let cap = gamecraft_project::map::MAX_MAP_VECTOR_POINT_IMAGE_BYTES;
    source.assets.insert("assets/symbol.png".into(), cap + 1);
    let error = check(source).unwrap_err().to_string();
    assert!(
        error.contains("maps[0].vector.features[1].image") && error.contains(&cap.to_string()),
        "{error}"
    );
}

#[test]
fn label_halo_samples_a_bounded_integer_disk() {
    use gamecraft_project::map::{MAX_MAP_VECTOR_HALO_WIDTH_PX, VectorKind};
    let label = |width| {
        json!({"kind":"label","at":[5,5],"text":"AB","size_px":12,
         "halo":{"color":[0,0,0,1],"width_px":width}})
    };
    let map = parse(&vector_sheet(json!([
        label(2.5),
        label(MAX_MAP_VECTOR_HALO_WIDTH_PX)
    ])));
    let offsets = |i| {
        let feature: &gamecraft_project::map::VectorFeature =
            &map.vector_layer().unwrap().features[i];
        let VectorKind::Label {
            halo: Some(halo), ..
        } = &feature.kind
        else {
            panic!("expected label halo");
        };
        halo.halo_offsets().collect::<Vec<_>>()
    };
    let offsets_2_5 = offsets(0);
    assert_eq!(offsets_2_5.len(), 21);
    assert!(offsets_2_5.contains(&[2.0, 1.0]));
    assert!(!offsets_2_5.contains(&[2.0, 2.0]));
    assert_eq!(offsets(1).len(), 197);

    let too_wide = vector_sheet(json!([label(MAX_MAP_VECTOR_HALO_WIDTH_PX + 0.1)]));
    let error = MapSheet::parse(&too_wide.to_string()).unwrap_err();
    assert!(
        error.contains("vector.features[0].halo.width_px"),
        "{error}"
    );
}
