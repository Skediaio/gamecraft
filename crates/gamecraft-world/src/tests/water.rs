//! Water: the even-odd rule over an outline, an area's coverage and depth, the checks of the
//! component (its flow too), and the file format with and without water.

use crate::limits::{WATER_FLOW_MAX_MPS, WATER_POINTS_MAX};
use crate::water::{Water, WaterArea, depth_at, flow_at, inside_outline, surface_at, water_areas};
use crate::{Component, EntityDraft, World};

fn square() -> Vec<[f64; 2]> {
    vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]]
}

#[test]
fn the_even_odd_rule_holds_a_square_and_its_hole() {
    let s = square();
    assert!(inside_outline([0.0, 0.0], &s));
    assert!(inside_outline([4.9, -4.9], &s));
    assert!(!inside_outline([5.1, 0.0], &s));
    assert!(!inside_outline([0.0, -5.1], &s));
    assert!(!inside_outline([0.0, 0.0], &[]));
    assert!(!inside_outline([0.0, 0.0], &s[..2]));
    assert!(!inside_outline([f64::NAN, 0.0], &s));
    // A square inside a square: the inner ring is a hole by the even-odd rule.
    let ring = vec![
        [-5.0, -5.0],
        [5.0, -5.0],
        [5.0, 5.0],
        [-5.0, 5.0],
        [-2.0, -2.0],
        [-2.0, 2.0],
        [2.0, 2.0],
        [2.0, -2.0],
    ];
    assert!(!inside_outline([0.0, 0.0], &ring), "the hole");
    assert!(inside_outline([3.5, 0.0], &ring), "the ring itself");
}

#[test]
fn an_area_covers_and_measures_depth() {
    let mut w = World::new("w", 1);
    let id = w
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [10.0, 2.0, -3.0],
            rotation_y_deg: 90.0,
            components: vec![Component::Water(Water::new(0.5, square()))],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = w.entity(id).unwrap();
    let water = e.water().unwrap();
    assert_eq!(water.surface_y(e), Some(2.5));
    let outline = water.outline_in_world(e);
    // Turned 90 degrees: the square stays a square about the entity's position.
    assert_eq!(outline.len(), 4);
    for p in &outline {
        assert!(
            (p[0] - 10.0).abs() == 5.0 || (p[1] + 3.0).abs() == 5.0,
            "{p:?}"
        );
    }
    let areas = water_areas(&w);
    assert_eq!(areas.len(), 1);
    assert_eq!(areas[0].level, 2.5);
    assert_eq!(areas[0].signed_area_m2().abs(), 100.0);
    assert!(areas[0].covers(10.0, -3.0));
    assert_eq!(depth_at(&areas, 10.0, -3.0, 2.0), Some(0.5));
    assert_eq!(depth_at(&areas, 10.0, -3.0, 2.5), None, "at the surface");
    assert_eq!(depth_at(&areas, 10.0, -3.0, 3.0), None, "above it");
    assert_eq!(depth_at(&areas, 20.0, -3.0, 0.0), None, "dry land");
    // Everywhere: the sea.
    let sea = w
        .add_entity(EntityDraft {
            name: "Sea".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Water(Water::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let areas = water_areas(&w);
    assert_eq!(areas.len(), 2);
    assert_eq!(areas[1].entity, sea);
    assert!(areas[1].covers(1e5, -1e5));
    assert_eq!(depth_at(&areas, 20.0, -3.0, -1.0), Some(1.0));
    // The highest surface counts where two overlap.
    assert_eq!(
        surface_at(&areas, 10.0, -3.0).map(|s| s.area.entity),
        Some(id)
    );
    assert_eq!(depth_at(&areas, 10.0, -3.0, 0.0), Some(2.5));
}

#[test]
fn an_outline_is_checked() {
    let mut w = World::new("w", 1);
    let mut add = |outline: Vec<[f64; 2]>, level: f64| {
        w.add_entity(EntityDraft {
            name: "Water".into(),
            components: vec![Component::Water(Water::new(level, outline))],
            ..EntityDraft::default()
        })
    };
    assert!(add(vec![], 0.0).is_ok());
    assert!(add(square(), 1e6).is_ok());
    let e = add(vec![[0.0, 0.0], [1.0, 0.0]], 0.0)
        .unwrap_err()
        .to_string();
    assert!(e.contains("water.outline") && e.contains("2 points"), "{e}");
    let mut many = Vec::new();
    for i in 0..=WATER_POINTS_MAX {
        many.push([i as f64, 0.0]);
    }
    let e = add(many, 0.0).unwrap_err().to_string();
    assert!(e.contains("65 points"), "{e}");
    let e = add(vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]], 0.0);
    assert!(
        e.is_ok(),
        "a flat outline covers nothing but is not an error"
    );
    let e = add(vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.0]], 0.0)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("water.outline[0]") && e.contains("0.01 m apart"),
        "{e}"
    );
    let e = add(vec![[0.0, 0.0], [1.0, 0.0], [1.0, f64::NAN]], 0.0)
        .unwrap_err()
        .to_string();
    assert!(e.contains("water.outline[2][1]"), "{e}");
    let e = add(vec![], f64::INFINITY).unwrap_err().to_string();
    assert!(e.contains("water.level_m"), "{e}");
    let e = add(vec![], 2e6).unwrap_err().to_string();
    assert!(e.contains("water.level_m") && e.contains("1000000"), "{e}");
}

#[test]
fn water_round_trips_through_the_file_and_leaves_other_worlds_as_they_were() {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Pond".into(),
        position: [4.0, 1.5, -2.0],
        components: vec![Component::Water(Water::new(0.25, square()))],
        ..EntityDraft::default()
    })
    .unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"type\": \"water\"") && text.contains("\"level_m\": 0.25"),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    // The component alone, with its defaults left out.
    let json = serde_json::to_string(&Component::Water(Water::default())).unwrap();
    assert_eq!(json, r#"{"type":"water"}"#);
    let json = serde_json::to_string(&Component::Water(Water::new(1.0, square()))).unwrap();
    assert_eq!(
        json,
        r#"{"type":"water","level_m":1.0,"outline":[[-5.0,-5.0],[5.0,-5.0],[5.0,5.0],[-5.0,5.0]]}"#
    );
    let parsed: Component =
        serde_json::from_str(r#"{"type":"water","outline":[[0,0],[2,0],[2,2]]}"#).unwrap();
    assert_eq!(
        parsed,
        Component::Water(Water::new(0.0, vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]]))
    );
    // Unknown fields and a broken outline are refused.
    assert!(serde_json::from_str::<Component>(r#"{"type":"water","level":1.0}"#).is_err());
    let mut broken = World::new("w", 1);
    let e = broken
        .add_entity(EntityDraft {
            name: "Pond".into(),
            components: vec![Component::Water(Water::new(
                0.0,
                vec![[0.0, 0.0], [2.0, 0.0], [2.0, 0.0]],
            ))],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("water.outline[2]") && e.contains("0.01 m apart"),
        "{e}"
    );
}

#[test]
fn an_area_of_water_is_read_from_its_entity_s_frame() {
    // Scaled and turned: the outline follows the entity as a road's points do.
    let mut w = World::new("w", 1);
    let id = w
        .add_entity(EntityDraft {
            name: "Pool".into(),
            position: [0.0, 0.0, 0.0],
            rotation_y_deg: 90.0,
            scale: crate::Scale::per_axis(2.0, 1.0, 4.0),
            components: vec![Component::Water(Water::new(0.0, square()))],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = w.entity(id).unwrap();
    let outline = e.water().unwrap().outline_in_world(e);
    // Local x (scaled 2) turns to -z... local z (scaled 4) turns to +x: a 10 by 20 rectangle.
    for p in &outline {
        assert!(
            (p[0].abs() - 20.0).abs() < 1e-9 && (p[1].abs() - 10.0).abs() < 1e-9,
            "{p:?}"
        );
    }
    let areas = water_areas(&w);
    assert_eq!(areas[0].signed_area_m2().abs(), 800.0);
    assert!(
        areas[0].covers(19.0, 9.0) && !areas[0].covers(21.0, 0.0) && !areas[0].covers(0.0, 11.0)
    );
    // Moving the entity moves its water; an entity far above the limit has no surface.
    w.place_entity(id, [100.0, 5.0, 100.0], 0.0).unwrap();
    let areas = water_areas(&w);
    assert!(areas[0].covers(100.0 + 4.0, 100.0 + 4.0));
    assert!(!areas[0].covers(0.0, 0.0));
    w.entity_mut(id).unwrap().position[1] = 1e6;
    w.entity_mut(id).unwrap().water_mut().unwrap().level_m = 1.0;
    let areas = water_areas(&w);
    assert!(areas.is_empty(), "beyond the coordinate limit: no surface");
    // An area with an outline whose points collapsed (a zero scale is refused by the entity,
    // so through the file): fewer than three points cover nothing.
    let odd = WaterArea {
        entity: id,
        level: 0.0,
        outline: vec![[0.0, 0.0], [1.0, 0.0]],
        flow: [0.0; 2],
        river: None,
    };
    assert!(!odd.covers(0.5, 0.0));
}

/// An entity with water `level_m` deep, flowing at `flow`, turned by `turned` degrees and
/// scaled along x and z: its outline follows the entity, its flow does not.
fn flowing(flow: [f64; 2], level_m: f64, turned: f64) -> EntityDraft {
    EntityDraft {
        name: "Water".into(),
        rotation_y_deg: turned,
        scale: crate::Scale::per_axis(3.0, 1.0, 3.0),
        components: vec![Component::Water(
            Water::new(level_m, square()).with_flow(flow),
        )],
        ..EntityDraft::default()
    }
}

#[test]
fn a_flow_is_two_finite_speeds_within_the_maximum_and_shows_in_the_areas() {
    let mut w = World::new("w", 1);
    // Still water on both axes, each limit, and a flow upstream on an axis are fine.
    assert!(w.add_entity(flowing([0.0, 0.0], 0.0, 0.0)).is_ok());
    assert!(
        w.add_entity(flowing([WATER_FLOW_MAX_MPS, -WATER_FLOW_MAX_MPS], 0.0, 0.0))
            .is_ok()
    );
    // A flow that is not a finite number is refused, naming its axis and the nearest valid
    // values; so is one beyond the maximum.
    for (flow, axis) in [
        ([f64::NAN, 0.0], 0),
        ([0.0, f64::INFINITY], 1),
        ([-f64::INFINITY, 0.0], 0),
        ([0.0, WATER_FLOW_MAX_MPS + 0.5], 1),
    ] {
        let e = w
            .add_entity(flowing(flow, 0.0, 0.0))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains(&format!("water.flow[{axis}]"))
                && e.contains(&format!(
                    "from -{WATER_FLOW_MAX_MPS} to {WATER_FLOW_MAX_MPS}"
                ))
                && e.contains("metres per second"),
            "{e}"
        );
    }
    // The areas carry the flow as it was given, on the world axes: the entity's turn and
    // scale shape its outline, not where its water goes.
    let river = w.add_entity(flowing([1.5, -0.25], 0.0, 90.0)).unwrap();
    let areas = water_areas(&w);
    assert_eq!(areas.len(), 3);
    assert_eq!(areas[0].flow, [0.0; 2]);
    assert_eq!(areas[1].flow, [WATER_FLOW_MAX_MPS, -WATER_FLOW_MAX_MPS]);
    assert_eq!(areas[2].entity, river);
    assert_eq!(areas[2].flow, [1.5, -0.25]);
    // Three as high: of two as high the first in id order counts, so still water here.
    assert_eq!(flow_at(&areas, 0.0, 0.0), Some([0.0; 2]));
    // Where they overlap the highest surface's flow counts, as its level does: a still lake
    // on top of them is what counts there.
    let lake = w.add_entity(flowing([0.0, 0.0], 2.0, 0.0)).unwrap();
    let areas = water_areas(&w);
    assert_eq!(
        surface_at(&areas, 0.0, 0.0).map(|s| s.area.entity),
        Some(lake),
        "the lake is the highest surface"
    );
    assert_eq!(flow_at(&areas, 0.0, 0.0), Some([0.0; 2]));
    assert_eq!(flow_at(&areas, 100.0, 100.0), None, "dry land");
    // Higher still, and flowing: its flow counts there.
    let torrent = w.add_entity(flowing([0.0, 3.0], 3.0, 0.0)).unwrap();
    let areas = water_areas(&w);
    assert_eq!(flow_at(&areas, 0.0, 0.0), Some([0.0, 3.0]));
    assert_eq!(depth_at(&areas, 0.0, 0.0, 0.0), Some(3.0));
    assert_eq!(areas.iter().filter(|a| a.entity == torrent).count(), 1);
}

#[test]
fn still_water_is_not_written_and_a_flow_round_trips() {
    // Still water leaves the text as it was, to the character: a flow of 0 is the default.
    let mut a = World::new("w", 1);
    let mut b = World::new("w", 1);
    for (w, flow) in [(&mut a, None), (&mut b, Some([0.0, 0.0]))] {
        let mut water = Water::new(0.25, square());
        if let Some(flow) = flow {
            water.flow = flow;
        }
        w.add_entity(EntityDraft {
            name: "Pond".into(),
            position: [4.0, 1.5, -2.0],
            components: vec![Component::Water(water)],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    assert_eq!(a.to_json().unwrap(), b.to_json().unwrap());
    assert_eq!(a, b);
    // A flow is written after the outline, and reads back the same.
    let json = serde_json::to_string(&Component::Water(
        Water::new(1.0, square()).with_flow([1.25, 0.0]),
    ))
    .unwrap();
    assert_eq!(
        json,
        r#"{"type":"water","level_m":1.0,"outline":[[-5.0,-5.0],[5.0,-5.0],[5.0,5.0],[-5.0,5.0]],"flow":[1.25,0.0]}"#
    );
    let parsed: Component = serde_json::from_str(r#"{"type":"water","flow":[0,2.5]}"#).unwrap();
    assert_eq!(
        parsed,
        Component::Water(Water::default().with_flow([0.0, 2.5]))
    );
    // A flow that is not two numbers is refused by the file, as any other broken field.
    assert!(serde_json::from_str::<Component>(r#"{"type":"water","flow":[1,2,3]}"#).is_err());
    assert!(serde_json::from_str::<Component>(r#"{"type":"water","flow":1}"#).is_err());
    assert!(serde_json::from_str::<Component>(r#"{"type":"water","flow":[1,"fast"]}"#).is_err());
}
