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
