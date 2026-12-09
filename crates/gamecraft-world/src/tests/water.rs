//! Water: the even-odd rule over an outline, an area's coverage and depth, the checks of the
//! component (its flow and its visibility too), the file format with and without water, and a
//! way under water: how many metres of it lie under the surface and what that takes from a
//! sight.

use crate::limits::{
    WATER_FLOW_MAX_MPS, WATER_POINTS_MAX, WATER_VISIBILITY_DEFAULT_M, WATER_VISIBILITY_MAX_M,
    WATER_VISIBILITY_MIN_M,
};
use crate::river::RiverCourse;
use crate::water::{
    UnderWater, Water, WaterArea, WaterStretch, depth_at, flow_at, inside_outline, sight_share,
    surface_at, under_water, under_water_through, water_areas,
};
use crate::{Component, EntityDraft, Terrain, TerrainSource, World};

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
        visibility_m: WATER_VISIBILITY_DEFAULT_M,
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

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// A flat terrain `height_m` high, 256 m square, as the areas are read over it.
fn ground(height_m: f64) -> crate::HeightField {
    Terrain::new(256.0, 4.0, TerrainSource::Flat { height_m })
        .build()
        .unwrap()
}

#[test]
fn the_visibility_is_checked_written_only_where_set_and_read_into_the_areas() {
    // The default is left out: the text of every water made before is the text it was.
    let json = serde_json::to_string(&Component::Water(Water::default())).unwrap();
    assert_eq!(json, r#"{"type":"water"}"#);
    let json = serde_json::to_string(&Component::Water(
        Water::new(1.0, square()).with_visibility_m(WATER_VISIBILITY_DEFAULT_M),
    ))
    .unwrap();
    assert_eq!(
        json,
        r#"{"type":"water","level_m":1.0,"outline":[[-5.0,-5.0],[5.0,-5.0],[5.0,5.0],[-5.0,5.0]]}"#
    );
    // Said: after the flow, and it reads back the same.
    let json = serde_json::to_string(&Component::Water(
        Water::new(1.0, square())
            .with_flow([1.0, 0.0])
            .with_visibility_m(2.5),
    ))
    .unwrap();
    assert_eq!(
        json,
        r#"{"type":"water","level_m":1.0,"outline":[[-5.0,-5.0],[5.0,-5.0],[5.0,5.0],[-5.0,5.0]],"flow":[1.0,0.0],"visibility_m":2.5}"#
    );
    let parsed: Component = serde_json::from_str(r#"{"type":"water","visibility_m":0.5}"#).unwrap();
    assert_eq!(
        parsed,
        Component::Water(Water::default().with_visibility_m(0.5))
    );
    // A river says it beside its block: it is the water's, not the area's.
    let parsed: Component = serde_json::from_str(
        r#"{"type":"water","visibility_m":3,"river":{"points":[[0,0],[10,0]],"levels_m":[1,0.5]}}"#,
    )
    .unwrap();
    assert_eq!(
        parsed,
        Component::Water(
            Water::with_river(crate::river::River::new(
                vec![[0.0, 0.0], [10.0, 0.0]],
                vec![1.0, 0.5],
            ))
            .with_visibility_m(3.0),
        )
    );
    // The areas say it, a river's as an area's.
    let mut w = World::new("w", 1);
    let pool = w
        .add_entity(EntityDraft {
            name: "Pond".into(),
            components: vec![Component::Water(
                Water::new(0.0, square()).with_visibility_m(4.0),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let brook = w
        .add_entity(EntityDraft {
            name: "Brook".into(),
            components: vec![Component::Water(
                Water::with_river(crate::river::River::new(
                    vec![[40.0, 0.0], [50.0, 0.0]],
                    vec![1.0, 0.5],
                ))
                .with_visibility_m(1.5),
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let areas = water_areas(&w);
    assert_eq!(areas.len(), 2);
    let said = |id| {
        areas
            .iter()
            .find(|a| a.entity == id)
            .map(|a| a.visibility_m)
    };
    assert_eq!(said(pool), Some(4.0));
    assert_eq!(said(brook), Some(1.5));
    // Out of range or not a number: refused, naming the field, with what is allowed.
    let mut w = World::new("w", 1);
    for bad in [0.0, -1.0, 0.09, 1000.5, f64::NAN, f64::INFINITY] {
        let e = w
            .add_entity(EntityDraft {
                name: "Mud".into(),
                components: vec![Component::Water(Water::default().with_visibility_m(bad))],
                ..EntityDraft::default()
            })
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("water.visibility_m")
                && e.contains(&format!(
                    "{WATER_VISIBILITY_MIN_M} to {WATER_VISIBILITY_MAX_M}"
                )),
            "{bad}: {e}"
        );
    }
    assert!(
        w.add_entity(EntityDraft {
            name: "Clear".into(),
            components: vec![Component::Water(
                Water::default().with_visibility_m(WATER_VISIBILITY_MAX_M),
            )],
            ..EntityDraft::default()
        })
        .is_ok()
    );
}

#[test]
fn the_share_of_a_sight_falls_with_the_murk_and_ends_at_one() {
    assert_eq!(sight_share(0.0), 1.0);
    assert_eq!(sight_share(0.25), 0.75);
    assert_eq!(sight_share(1.0), 0.0);
    assert_eq!(sight_share(2.0), 0.0);
    assert_eq!(sight_share(f64::INFINITY), 0.0);
    assert_eq!(sight_share(f64::NAN), 1.0, "no murk that is not a number");
    assert_eq!(sight_share(-1.0), 1.0);
}

/// The sea everywhere at `level`, seen through for `visibility_m` metres, without a terrain.
fn sea(level: f64, visibility_m: f64) -> WaterArea {
    WaterArea {
        entity: crate::EntityId(1),
        level,
        outline: Vec::new(),
        flow: [0.0; 2],
        visibility_m,
        river: None,
    }
}

#[test]
fn a_way_is_under_the_sea_from_the_surface_down_and_the_same_both_ways() {
    let areas = [sea(0.0, 10.0)];
    let down = under_water(&areas, [0.0, 5.0, 0.0], [0.0, -5.0, 0.0], None);
    assert_eq!(
        down,
        UnderWater {
            length_m: 5.0,
            murk: 0.5
        }
    );
    // The reverse way counts the same path.
    assert_eq!(
        under_water(&areas, [0.0, -5.0, 0.0], [0.0, 5.0, 0.0], None),
        down
    );
    // At the surface counts as under it; above it is air.
    assert_eq!(
        under_water(&areas, [-3.0, 0.0, 0.0], [3.0, 0.0, 0.0], None).length_m,
        6.0
    );
    assert_eq!(
        under_water(&areas, [-3.0, 0.5, 0.0], [3.0, 0.5, 0.0], None),
        UnderWater::DRY
    );
    // A diagonal from the air into the sea: the half of it below the surface, 3 m down and
    // 2 m along for each: half of sqrt(6^2 + 4^2).
    let way = under_water(&areas, [0.0, 3.0, 0.0], [4.0, -3.0, 0.0], None);
    assert!(close(way.length_m, 52.0f64.sqrt() / 2.0), "{way:?}");
    assert!(close(way.murk, way.length_m / 10.0), "{way:?}");
    // Murkier water takes more of the sight per metre, the same metres.
    let murky = [sea(0.0, 2.0)];
    assert_eq!(
        under_water(&murky, [0.0, 5.0, 0.0], [0.0, -5.0, 0.0], None),
        UnderWater {
            length_m: 5.0,
            murk: 2.5
        }
    );
    // Nothing without water, without length or with points that are not numbers.
    assert_eq!(
        under_water(&[], [0.0, 5.0, 0.0], [0.0, -5.0, 0.0], None),
        UnderWater::DRY
    );
    assert_eq!(
        under_water(&areas, [0.0, -5.0, 0.0], [0.0, -5.0, 0.0], None),
        UnderWater::DRY
    );
    for (from, to) in [
        ([f64::NAN, 5.0, 0.0], [0.0, -5.0, 0.0]),
        ([0.0, 5.0, 0.0], [0.0, f64::INFINITY, 0.0]),
        ([1e308, 5.0, 0.0], [-1e308, -5.0, 0.0]),
    ] {
        assert_eq!(under_water(&areas, from, to, None), UnderWater::DRY);
    }
}

/// A pond: `visibility_m` clear, its surface at `level` over the `outline` round the origin.
fn pond(outline: Vec<[f64; 2]>, level: f64, visibility_m: f64) -> WaterArea {
    WaterArea {
        entity: crate::EntityId(2),
        level,
        outline,
        flow: [0.0; 2],
        visibility_m,
        river: None,
    }
}

#[test]
fn a_way_through_a_pond_is_cut_at_its_edges_and_at_its_surface() {
    let areas = [pond(square(), 0.0, 10.0)];
    // Under the surface, across the pond from x = -8 to 8: the 10 m inside the outline.
    let across = under_water(&areas, [-8.0, -1.0, 0.0], [8.0, -1.0, 0.0], None);
    assert_eq!(
        across,
        UnderWater {
            length_m: 10.0,
            murk: 1.0
        }
    );
    assert_eq!(
        sight_share(across.murk),
        0.0,
        "ten metres of it: nothing seen"
    );
    // The same over a terrain below the surface, and none where the ground is the surface.
    assert_eq!(
        under_water(
            &areas,
            [-8.0, -1.0, 0.0],
            [8.0, -1.0, 0.0],
            Some(&ground(-2.0))
        ),
        across
    );
    assert_eq!(
        under_water(
            &areas,
            [-8.0, -1.0, 0.0],
            [8.0, -1.0, 0.0],
            Some(&ground(0.0))
        ),
        UnderWater::DRY,
        "the ground is the surface: no water"
    );
    // A diagonal from the air into the pond and out of it: under the surface from the middle
    // (x = 0) to where it leaves the outline (x = 5), five sixteenths of the way.
    let way = under_water(&areas, [-8.0, 3.0, 0.0], [8.0, -3.0, 0.0], None);
    let length = (16.0f64 * 16.0 + 6.0 * 6.0).sqrt();
    assert!(close(way.length_m, length * 5.0 / 16.0), "{way:?}");
    assert!(close(way.murk, way.length_m / 10.0), "{way:?}");
    let back = under_water(&areas, [8.0, -3.0, 0.0], [-8.0, 3.0, 0.0], None);
    assert!(
        close(back.length_m, way.length_m) && close(back.murk, way.murk),
        "the same path both ways: {way:?} {back:?}"
    );
    // Out of the water: beside the pond under its level (dry land), and above it.
    assert_eq!(
        under_water(&areas, [-8.0, -1.0, 7.0], [8.0, -1.0, 7.0], None),
        UnderWater::DRY
    );
    assert_eq!(
        under_water(&areas, [-8.0, 0.5, 0.0], [8.0, 0.5, 0.0], None),
        UnderWater::DRY
    );
    // A way under the surface that only clips a corner is in no water.
    let corner = under_water(&areas, [-10.0, -1.0, 0.0], [0.0, -1.0, 10.0], None);
    assert!(corner.length_m.abs() < 1e-9, "{corner:?}");
    // A concave outline (an L): counted by the even-odd rule, piece by piece.
    let ell = vec![
        [-5.0, -5.0],
        [5.0, -5.0],
        [5.0, 0.0],
        [0.0, 0.0],
        [0.0, 5.0],
        [-5.0, 5.0],
    ];
    let areas = [pond(ell, 0.0, 10.0)];
    assert_eq!(
        under_water(&areas, [-8.0, -1.0, 2.5], [8.0, -1.0, 2.5], None).length_m,
        5.0
    );
    assert_eq!(
        under_water(&areas, [-8.0, -1.0, -2.5], [8.0, -1.0, -2.5], None).length_m,
        10.0
    );
    // A pond with a notch cut into it from the north: two stretches, the notch dry.
    let notched = vec![
        [-5.0, -5.0],
        [5.0, -5.0],
        [5.0, 5.0],
        [2.0, 5.0],
        [2.0, -2.0],
        [-2.0, -2.0],
        [-2.0, 5.0],
        [-5.0, 5.0],
    ];
    let areas = [pond(notched, 0.0, 5.0)];
    assert_eq!(
        under_water(&areas, [-8.0, -1.0, 0.0], [8.0, -1.0, 0.0], None),
        UnderWater {
            length_m: 6.0,
            murk: 1.2
        }
    );
    // Ways along an edge and through corners never panic and never exceed their own length.
    for (from, to) in [
        ([-5.0, -1.0, -10.0], [-5.0, -1.0, 10.0]),
        ([-10.0, -1.0, -10.0], [10.0, -1.0, 10.0]),
        ([-5.0, 0.0, -5.0], [5.0, 0.0, 5.0]),
        ([5.0, -1.0, 5.0], [-5.0, -1.0, -5.0]),
        ([0.0, -1.0, 0.0], [0.0, -1.0, 0.0]),
    ] {
        let way = under_water(&areas, from, to, None);
        let own = {
            let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
            (dx * dx + dz * dz).sqrt()
        };
        assert!(
            (0.0..=own + 1e-9).contains(&way.length_m),
            "{from:?} {to:?}: {way:?}"
        );
    }
}

#[test]
fn of_two_waters_the_highest_surface_counts_along_the_way() {
    // The sea at 0.3, 10 m clear, and a pond at 1.0 over x and z from -5 to 5, 2 m clear.
    let areas = [sea(0.3, 10.0), pond(square(), 1.0, 2.0)];
    // In the pond, from above its surface to a metre under the sea's: the two metres under
    // the pond's surface are the pond's.
    let (under, stretches) = under_water_through(&areas, [0.0, 2.0, 0.0], [0.0, -1.0, 0.0], None);
    assert_eq!(
        under,
        UnderWater {
            length_m: 2.0,
            murk: 1.0
        }
    );
    assert_eq!(
        stretches,
        vec![WaterStretch {
            entity: crate::EntityId(2),
            length_m: 2.0,
            visibility_m: 2.0
        }]
    );
    // Outside the pond: the sea's water from 0.3 down.
    let (under, stretches) = under_water_through(&areas, [20.0, 2.0, 0.0], [20.0, -1.0, 0.0], None);
    assert!(
        close(under.length_m, 1.3) && close(under.murk, 0.13),
        "{under:?}"
    );
    assert_eq!(stretches.len(), 1);
    assert_eq!(stretches[0].visibility_m, 10.0);
    // Out of the pond into the sea along one way under both: two stretches, in the order of
    // the way, each its own water's.
    let (under, stretches) = under_water_through(&areas, [0.0, 0.2, 0.0], [20.0, 0.2, 20.0], None);
    let length = 800f64.sqrt();
    assert_eq!(stretches.len(), 2, "{stretches:?}");
    assert_eq!(stretches[0].entity, crate::EntityId(2));
    assert!(close(stretches[0].length_m, length / 4.0), "{stretches:?}");
    assert_eq!(stretches[1].entity, crate::EntityId(1));
    assert!(
        close(stretches[1].length_m, length * 3.0 / 4.0),
        "{stretches:?}"
    );
    assert!(close(under.length_m, length), "{under:?}");
    assert!(
        close(under.murk, length * (0.25 / 2.0 + 0.75 / 10.0)),
        "{under:?}"
    );
    let back = under_water(&areas, [20.0, 0.2, 20.0], [0.0, 0.2, 0.0], None);
    assert!(
        close(back.length_m, under.length_m) && close(back.murk, under.murk),
        "the same path both ways: {under:?} {back:?}"
    );
}

/// A river from (0, 0) to (`length`, 0) along x, its surface at `levels` at its two points,
/// `width` wide and 4 m clear.
fn river(length: f64, levels: [f64; 2], width: f64) -> WaterArea {
    WaterArea {
        entity: crate::EntityId(3),
        level: levels[0],
        outline: Vec::new(),
        flow: [0.0; 2],
        visibility_m: 4.0,
        river: Some(RiverCourse::new(
            vec![[0.0, levels[0], 0.0], [length, levels[1], 0.0]],
            width,
            0.0,
        )),
    }
}

fn under_is(under: UnderWater, length_m: f64, murk: f64) -> bool {
    close(under.length_m, length_m) && close(under.murk, murk)
}

#[test]
fn a_way_under_a_river_is_looked_for_along_it() {
    let areas = [river(100.0, [1.0, 1.0], 6.0)];
    // Straight down through the middle: from the surface at 1 to 3 m under it.
    let down = under_water(&areas, [50.0, 3.0, 0.0], [50.0, -3.0, 0.0], None);
    assert!(under_is(down, 4.0, 1.0), "{down:?}");
    assert_eq!(
        under_water(&areas, [50.0, -3.0, 0.0], [50.0, 3.0, 0.0], None),
        down,
        "the same path both ways"
    );
    // Within half the width of the course, and not beyond it.
    assert_eq!(
        under_water(&areas, [50.0, 3.0, 2.9], [50.0, -3.0, 2.9], None),
        down
    );
    assert_eq!(
        under_water(&areas, [50.0, 3.0, 3.1], [50.0, -3.0, 3.1], None),
        UnderWater::DRY
    );
    // A sloping way that comes into the river where it is under the surface, and leaves it
    // through the bank: from (0, 2, -10) to (0, 0, 10), under the surface from z = 0 to 3.
    let way = under_water(&areas, [0.0, 2.0, -10.0], [0.0, 0.0, 10.0], None);
    let length = 404.0f64.sqrt();
    assert!(
        under_is(way, length * 3.0 / 20.0, length * 3.0 / 20.0 / 4.0),
        "{way:?}"
    );
    // Along the river under its surface: the whole way, and nothing seen through it.
    let along = under_water(&areas, [0.0, 0.5, 0.0], [100.0, 0.5, 0.0], None);
    assert!(under_is(along, 100.0, 25.0), "{along:?}");
    assert_eq!(sight_share(along.murk), 0.0);
    // Over the ground: the river is water only where the ground lies below its surface.
    assert_eq!(
        under_water(
            &areas,
            [50.0, 3.0, 0.0],
            [50.0, -3.0, 0.0],
            Some(&ground(1.0))
        ),
        UnderWater::DRY
    );
    assert_eq!(
        under_water(
            &areas,
            [50.0, 3.0, 0.0],
            [50.0, -3.0, 0.0],
            Some(&ground(0.5))
        ),
        down
    );
    // A river that falls: the surface is where the way crosses it.
    let areas = [river(100.0, [2.0, 0.0], 6.0)];
    let (under, stretches) = under_water_through(&areas, [50.0, 3.0, 0.0], [50.0, -3.0, 0.0], None);
    assert!(under_is(under, 4.0, 1.0), "{under:?}");
    assert_eq!(stretches.len(), 1);
    assert_eq!(stretches[0].entity, crate::EntityId(3));
    assert_eq!(stretches[0].visibility_m, 4.0);
    let source = under_water(&areas, [0.0, 3.0, 0.0], [0.0, -3.0, 0.0], None);
    assert!(under_is(source, 5.0, 1.25), "{source:?}");
    let mouth = under_water(&areas, [100.0, 3.0, 0.0], [100.0, -3.0, 0.0], None);
    assert!(under_is(mouth, 3.0, 0.75), "{mouth:?}");
    // A way that misses the river's box is in none of it.
    assert_eq!(
        under_water(&areas, [200.0, 3.0, 0.0], [200.0, -3.0, 0.0], None),
        UnderWater::DRY
    );
}
