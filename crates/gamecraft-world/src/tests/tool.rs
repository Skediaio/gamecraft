//! The tool component (`docs/design/soil.md`, *Tools*): its JSON, every field checked by
//! name, a body to dig with; the ground lowered to a tool's way takes exactly what stood
//! above it, loose soil first; and the ground rebuilt in place after a tick's digging is the
//! ground a whole rebuild gives, bit for bit.

use crate::limits::{
    MAX_TOOLS, SOIL_CUT_MAX_M, TOOL_BODY_TIP_DEG_DEFAULT, TOOL_CAPACITY_DEFAULT_M3,
    TOOL_CAPACITY_MAX_M3, TOOL_DUMP_DEG_DEFAULT, TOOL_DUMP_DEG_MAX, TOOL_EDGE_MAX_M,
    TOOL_EDGE_MIN_M, TOOL_WALL_MAX_M,
};
use crate::sculpt::TerrainLayer;
use crate::{
    Amount, Body, Component, EntityDraft, Footprint, Shape, Soil, SoilLayer, Terrain,
    TerrainSource, Tool, ToolKind, World,
};
use std::collections::BTreeMap;

const EDGE: [[f64; 3]; 2] = [[-0.6, 0.0, 0.6], [0.6, 0.0, 0.6]];

fn shape() -> Component {
    Component::Shape(Shape::default())
}

fn body() -> Component {
    Component::Body(Body::default())
}

/// A flat world of 9 x 9 samples a metre apart (x and z -4 to 4), whose ground is painted
/// `sand`.
fn sand_square() -> (World, crate::HeightField) {
    let mut world = World::new("w", 1);
    world.terrain = Some(Terrain {
        size_m: 8.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.8, 0.7, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    let firm = world.build_ground().unwrap().unwrap().field;
    (world, (*firm).clone())
}

/// Where the sample `[col, row]` of `world` lies, `[x, z]`.
fn at(world: &World, col: usize, row: usize) -> [f64; 2] {
    let grid = world.terrain.as_ref().unwrap().grid().unwrap();
    [grid.x(col), grid.z(row)]
}

#[test]
fn a_tool_is_read_and_written_like_every_component() {
    assert_eq!(Component::Tool(Tool::bucket(EDGE)).kind(), "tool");
    assert!(Component::KINDS.contains(&"tool"));
    assert_eq!(Component::KINDS.len(), 41);
    // A bucket's kind, capacity and dump angle are its defaults: only the edge is written.
    let json = serde_json::to_string(&Component::Tool(Tool::bucket(EDGE))).unwrap();
    assert_eq!(
        json,
        r#"{"type":"tool","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]]}"#
    );
    // A blade holds nothing: its kind is written, and nothing of a bucket's.
    let json = serde_json::to_string(&Component::Tool(Tool::blade(EDGE))).unwrap();
    assert_eq!(
        json,
        r#"{"type":"tool","kind":"blade","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]]}"#
    );
    // What is given is written, in a stable order.
    let given = Tool {
        kind: ToolKind::Bucket,
        edge: EDGE,
        capacity_m3: Some(2.5),
        dump_deg: 95.0,
        wall_m: None,
        sound: None,
    };
    assert_eq!(
        serde_json::to_string(&Component::Tool(given.clone())).unwrap(),
        r#"{"type":"tool","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]],"capacity_m3":2.5,"dump_deg":95.0}"#
    );
    // Read back: the defaults fill what is left out, and each given number is kept.
    let read: Component =
        serde_json::from_str(r#"{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]]}"#).unwrap();
    let Component::Tool(tool) = read else {
        panic!("a tool reads back as a tool");
    };
    assert_eq!(tool.kind, ToolKind::Bucket);
    assert_eq!(tool.capacity_m3(), TOOL_CAPACITY_DEFAULT_M3);
    assert_eq!(tool.dump_deg, TOOL_DUMP_DEG_DEFAULT);
    assert!((tool.length_m() - 1.0).abs() < 1e-12);
    assert!(tool.holds());
    let read: Component = serde_json::from_str(
        r#"{"type": "tool", "kind": "blade", "edge": [[0, 0, 0.5], [2, 0, 0.5]]}"#,
    )
    .unwrap();
    let Component::Tool(tool) = read else {
        panic!("a tool reads back as a tool");
    };
    assert_eq!(tool.capacity_m3(), 0.0);
    assert!(!tool.holds());
    // A kind that is not one, and a field that is not one, are refused.
    let e = serde_json::from_str::<Component>(
        r#"{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "kind": "spade"}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown variant `spade`"), "{e}");
    let e = serde_json::from_str::<Component>(
        r#"{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "width_m": 1}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `width_m`"), "{e}");
}

#[test]
fn a_body_is_read_and_written_with_its_own_tip_angle() {
    // A body's kind is written; its tip angle is its default, not a bucket's, so it is not
    // written either.
    let json = serde_json::to_string(&Component::Tool(Tool::body(EDGE))).unwrap();
    assert_eq!(
        json,
        r#"{"type":"tool","kind":"body","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]]}"#
    );
    // What is given is written, in the same order as a bucket's.
    let given = Tool {
        capacity_m3: Some(4.0),
        dump_deg: 40.0,
        ..Tool::body(EDGE)
    };
    assert_eq!(
        serde_json::to_string(&Component::Tool(given.clone())).unwrap(),
        r#"{"type":"tool","kind":"body","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]],"capacity_m3":4.0,"dump_deg":40.0}"#
    );
    // The body's default tip angle is not written, a bucket's would be.
    let at_default = Tool {
        capacity_m3: Some(4.0),
        ..Tool::body(EDGE)
    };
    assert_eq!(
        serde_json::to_string(&Component::Tool(at_default)).unwrap(),
        r#"{"type":"tool","kind":"body","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]],"capacity_m3":4.0}"#
    );
    // Read back: the body's own default tip angle, its kind, what it holds and what it does
    // not: a body cuts nothing, and keeps a load as a bucket does.
    let read: Component = serde_json::from_str(
        r#"{"type": "tool", "kind": "body", "edge": [[-1.2, 0, 2.8], [1.2, 0, 2.8]], "capacity_m3": 4}"#,
    )
    .unwrap();
    let Component::Tool(tool) = read else {
        panic!("a tool reads back as a tool");
    };
    assert_eq!(tool.kind, ToolKind::Body);
    assert_eq!(tool.dump_deg, TOOL_BODY_TIP_DEG_DEFAULT);
    assert_eq!(tool.capacity_m3(), 4.0);
    assert!(tool.holds() && !tool.cuts());
    assert!(Tool::bucket(EDGE).holds() && Tool::bucket(EDGE).cuts());
    assert!(!Tool::blade(EDGE).holds() && Tool::blade(EDGE).cuts());
    assert_eq!(
        [ToolKind::Bucket, ToolKind::Blade, ToolKind::Body].map(ToolKind::name),
        ToolKind::NAMES
    );
    // A bucket's dump angle written as its default reads as the default and is not written
    // again; a body's at the same number is not the body's default, and is kept.
    let read: Component = serde_json::from_str(
        r#"{"type": "tool", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "dump_deg": 100}"#,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&read).unwrap(),
        r#"{"type":"tool","edge":[[0.0,0.0,0.5],[1.0,0.0,0.5]]}"#
    );
    let read: Component = serde_json::from_str(
        r#"{"type": "tool", "kind": "body", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "dump_deg": 100}"#,
    )
    .unwrap();
    assert_eq!(
        serde_json::to_string(&read).unwrap(),
        r#"{"type":"tool","kind":"body","edge":[[0.0,0.0,0.5],[1.0,0.0,0.5]],"dump_deg":100.0}"#
    );
    // A body with an unknown field is refused as a bucket's is.
    let e = serde_json::from_str::<Component>(
        r#"{"type": "tool", "kind": "body", "edge": [[0, 0, 0.5], [1, 0, 0.5]], "tail": true}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `tail`"), "{e}");
}

#[test]
fn a_tool_is_checked_field_by_field() {
    let check = |tool: Tool| {
        let mut w = World::new("w", 1);
        w.add_entity(EntityDraft {
            name: "Bucket".into(),
            position: [0.0; 3],
            components: vec![shape(), body(), Component::Tool(tool)],
            ..EntityDraft::default()
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    // The edge's ends: each number finite and within the world's reach.
    let e = check(Tool::bucket([[0.0, f64::NAN, 0.0], [1.0, 0.0, 0.0]])).unwrap_err();
    assert!(e.contains("tool.edge[0][1]"), "{e}");
    let e = check(Tool::bucket([[1.0e7, 0.0, 0.0], [1.0, 0.0, 0.0]])).unwrap_err();
    assert!(e.contains("tool.edge[0][0]"), "{e}");
    // The two ends together, and too far apart.
    let e = check(Tool::bucket([[0.0; 3], [0.0; 3]])).unwrap_err();
    assert!(
        e.contains("tool.edge") && e.contains(&format!("{TOOL_EDGE_MIN_M}")),
        "{e}"
    );
    let e = check(Tool::bucket([[0.0; 3], [TOOL_EDGE_MAX_M + 1.0, 0.0, 0.0]])).unwrap_err();
    assert!(
        e.contains("tool.edge") && e.contains(&format!("{TOOL_EDGE_MAX_M}")),
        "{e}"
    );
    // The capacity: above 0 for a bucket, at most the largest bucket, and none for a blade.
    check(Tool::bucket(EDGE)).unwrap();
    let e = check(Tool {
        capacity_m3: Some(0.0),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err();
    assert!(e.contains("tool.capacity_m3"), "{e}");
    let e = check(Tool {
        capacity_m3: Some(TOOL_CAPACITY_MAX_M3 * 1.5),
        ..Tool::bucket(EDGE)
    })
    .unwrap_err();
    assert!(
        e.contains("tool.capacity_m3") && e.contains(&format!("{TOOL_CAPACITY_MAX_M3}")),
        "{e}"
    );
    let e = check(Tool {
        capacity_m3: Some(1.0),
        ..Tool::blade(EDGE)
    })
    .unwrap_err();
    assert!(e.contains("tool.capacity_m3") && e.contains("blade"), "{e}");
    // The dump angle: above 0 and at most a half turn; a blade's is its own business.
    for dump_deg in [0.0, TOOL_DUMP_DEG_MAX + 1.0, f64::INFINITY] {
        let e = check(Tool {
            dump_deg,
            ..Tool::bucket(EDGE)
        })
        .unwrap_err();
        assert!(e.contains("tool.dump_deg"), "{dump_deg}: {e}");
    }
    let e = check(Tool {
        dump_deg: 90.0,
        ..Tool::blade(EDGE)
    })
    .unwrap_err();
    assert!(e.contains("tool.dump_deg") && e.contains("blade"), "{e}");
    // A body holds a load and tips it out: a capacity and a tip angle are its own, and a
    // body's default tip angle is still not a blade's.
    check(Tool {
        capacity_m3: Some(4.0),
        ..Tool::body(EDGE)
    })
    .unwrap();
    for dump_deg in [0.0, TOOL_DUMP_DEG_MAX + 1.0, f64::INFINITY] {
        let e = check(Tool {
            dump_deg,
            ..Tool::body(EDGE)
        })
        .unwrap_err();
        assert!(e.contains("tool.dump_deg"), "{dump_deg}: {e}");
    }
    let e = check(Tool {
        dump_deg: TOOL_BODY_TIP_DEG_DEFAULT,
        ..Tool::blade(EDGE)
    })
    .unwrap_err();
    assert!(e.contains("tool.dump_deg") && e.contains("blade"), "{e}");
    let e = check(Tool {
        dump_deg: 0.0,
        ..Tool::body(EDGE)
    })
    .unwrap_err();
    assert!(
        e.contains("35"),
        "the nearest way out names the body's default: {e}"
    );
    // The shortest and the longest edges, the least angle and the largest, pass.
    check(Tool::bucket([[0.0; 3], [TOOL_EDGE_MIN_M, 0.0, 0.0]])).unwrap();
    check(Tool::bucket([
        [0.0; 3],
        [TOOL_EDGE_MAX_M * 0.6, 0.0, TOOL_EDGE_MAX_M * 0.8],
    ]))
    .unwrap();
    check(Tool {
        dump_deg: 1.0,
        ..Tool::bucket(EDGE)
    })
    .unwrap();
    check(Tool {
        dump_deg: TOOL_DUMP_DEG_MAX,
        ..Tool::bucket(EDGE)
    })
    .unwrap();
}

#[test]
fn a_tools_walls_have_a_height_struck_from_its_capacity_and_footprint() {
    // Left out, the walls are not written, and they stand as high as they hold the capacity
    // when the load lies level: the capacity over the footprint. A 4 m³ body on 2.4 by 5.6 m
    // has walls of 0.3 m; without a footprint to strike the level from, nothing can be above
    // the walls, and the tool holds its capacity as before.
    let bed = Tool {
        capacity_m3: Some(4.0),
        ..Tool::body(EDGE)
    };
    let footprint = Some(2.4 * 5.6);
    assert_eq!(bed.wall_height_m(footprint), Some(4.0 / (2.4 * 5.6)));
    assert!((bed.struck_m3(footprint) - 4.0).abs() < 1e-12);
    assert_eq!(bed.wall_height_m(None), None);
    assert_eq!(bed.struck_m3(None), 4.0);
    assert_eq!(bed.struck_m3(Some(0.0)), 4.0);
    assert_eq!(Tool::blade(EDGE).wall_height_m(footprint), None);
    assert_eq!(Tool::blade(EDGE).struck_m3(footprint), 0.0);
    // A bucket's walls are its box's: the same rule.
    assert_eq!(
        Tool::bucket(EDGE).wall_height_m(Some(1.0)),
        Some(TOOL_CAPACITY_DEFAULT_M3)
    );
    // Set, the walls are written after the dump angle, and read back as given: a bed of
    // 4 m³ with walls of 0.1 m holds 1.344 m³ level, and the rest of its load is a heap.
    let low = Tool {
        wall_m: Some(0.1),
        sound: None,
        capacity_m3: Some(4.0),
        dump_deg: 40.0,
        ..Tool::body(EDGE)
    };
    assert_eq!(
        serde_json::to_string(&Component::Tool(low.clone())).unwrap(),
        r#"{"type":"tool","kind":"body","edge":[[-0.6,0.0,0.6],[0.6,0.0,0.6]],"capacity_m3":4.0,"dump_deg":40.0,"wall_m":0.1}"#
    );
    let read: Component = serde_json::from_str(
        r#"{"type": "tool", "kind": "body", "edge": [[-0.6, 0, 0.6], [0.6, 0, 0.6]], "wall_m": 0.1}"#,
    )
    .unwrap();
    let Component::Tool(read) = read else {
        panic!("a tool reads back as a tool");
    };
    assert_eq!(read.wall_m, Some(0.1));
    assert_eq!(read.dump_deg, TOOL_BODY_TIP_DEG_DEFAULT);
    assert!((low.struck_m3(footprint) - 0.1 * 2.4 * 5.6).abs() < 1e-12);
    // The walls' height is checked by name: above 0, at most the largest, and none for a
    // blade.
    let check = |tool: Tool| {
        let mut w = World::new("w", 1);
        w.add_entity(EntityDraft {
            name: "Bed".into(),
            position: [0.0; 3],
            components: vec![shape(), body(), Component::Tool(tool)],
            ..EntityDraft::default()
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    for wall_m in [0.0, -1.0, TOOL_WALL_MAX_M + 1.0, f64::INFINITY, f64::NAN] {
        let e = check(Tool {
            wall_m: Some(wall_m),
            sound: None,
            ..Tool::body(EDGE)
        })
        .unwrap_err();
        assert!(e.contains("tool.wall_m"), "{wall_m}: {e}");
    }
    let e = check(Tool {
        wall_m: Some(TOOL_WALL_MAX_M + 1.0),
        sound: None,
        ..Tool::body(EDGE)
    })
    .unwrap_err();
    assert!(
        e.contains(&format!("{TOOL_WALL_MAX_M}")),
        "the nearest way out names the largest wall: {e}"
    );
    let e = check(Tool {
        wall_m: Some(0.1),
        sound: None,
        ..Tool::blade(EDGE)
    })
    .unwrap_err();
    assert!(e.contains("tool.wall_m") && e.contains("blade"), "{e}");
    check(Tool {
        wall_m: Some(TOOL_WALL_MAX_M),
        sound: None,
        ..Tool::body(EDGE)
    })
    .unwrap();
}

#[test]
fn a_tool_needs_a_body_and_is_counted() {
    // Without a body on its entity.
    let mut w = World::new("w", 1);
    let e = w
        .add_entity(EntityDraft {
            name: "Ghost".into(),
            position: [0.0; 3],
            components: vec![shape(), Component::Tool(Tool::bucket(EDGE))],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(e.contains("components.tool") && e.contains("`body`"), "{e}");
    // With one: read and changed through the entity.
    let id = w
        .add_entity(EntityDraft {
            name: "Bucket".into(),
            position: [0.0; 3],
            components: vec![shape(), body(), Component::Tool(Tool::bucket(EDGE))],
            ..EntityDraft::default()
        })
        .unwrap();
    assert_eq!(w.entity(id).unwrap().tool(), Some(&Tool::bucket(EDGE)));
    w.entity_mut(id).unwrap().tool_mut().unwrap().dump_deg = 110.0;
    assert_eq!(w.entity(id).unwrap().tool().unwrap().dump_deg, 110.0);
    w.entity_mut(id).unwrap().remove_component("tool").unwrap();
    assert!(w.entity(id).unwrap().tool().is_none());
    assert!(w.validate().is_ok());
    // A world holds at most MAX_TOOLS tools; one more is refused, naming the entity and the
    // count.
    let mut before = w.clone();
    for i in 0..MAX_TOOLS {
        w.add_entity(EntityDraft {
            name: format!("T{i}"),
            position: [i as f64 * 10.0, 0.0, 0.0],
            components: vec![shape(), body(), Component::Tool(Tool::bucket(EDGE))],
            ..EntityDraft::default()
        })
        .unwrap_or_else(|e| panic!("tool {i}: {e}"));
        assert!(w.validate_change(&before).is_ok());
        before = w.clone();
    }
    let tipper = w
        .add_entity(EntityDraft {
            name: "OneTooMany".into(),
            position: [0.0, 100.0, 0.0],
            components: vec![shape(), body(), Component::Tool(Tool::bucket(EDGE))],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = w.validate_change(&before).unwrap_err().to_string();
    assert!(
        e.contains("tools")
            && e.contains(&format!("{MAX_TOOLS}"))
            && e.contains(&tipper.to_string()),
        "{e}"
    );
}

#[test]
fn lowering_the_ground_to_a_way_takes_exactly_what_stood_above_it() {
    let (mut world, firm) = sand_square();
    // Three samples inside the field, half a metre down: each owns a square metre there (two
    // cells meet in them on each axis), so 1.5 m3 of sand comes out.
    let ways = BTreeMap::from([([1, 1], -0.5), ([2, 1], -0.5), ([3, 1], -0.5)]);
    let take = world.soil_lower(&firm, &ways).unwrap();
    assert!((take.volume_m3 - 1.5).abs() < 1e-12, "{:?}", take);
    assert_eq!(take.soil, "sand");
    assert_eq!(take.by_soil, vec![("sand".to_owned(), 1.5)]);
    assert_eq!(take.samples, 3);
    assert!((take.mass_kg - 1.5 * Soil::SAND.density_kg_m3).abs() < 1e-9);
    let layer = world.soil.as_ref().unwrap();
    for at in [[1, 1], [2, 1], [3, 1]] {
        let s = layer.get(at).unwrap();
        assert!((s.cut_m - 0.5).abs() < 1e-12 && s.fill_m == 0.0, "{s:?}");
    }
    assert_eq!(layer.len(), 3);
    assert!(
        (world.soil_volumes().unwrap().0 - 1.5).abs() < 1e-12,
        "the layer's own measure agrees"
    );
    // A way above the ground adds nothing; a sample off the terrain is not in the layer.
    let ways = BTreeMap::from([([2, 1], 5.0), ([40, 40], -1.0)]);
    let take = world.soil_lower(&firm, &ways).unwrap();
    assert_eq!(take.volume_m3, 0.0);
    assert_eq!(take.samples, 0);
    assert_eq!(world.soil.as_ref().unwrap().len(), 3);
    assert!((world.soil.as_ref().unwrap().get([2, 1]).unwrap().cut_m - 0.5).abs() < 1e-12);
    // Loose soil goes first: a cubic metre of gravel heaped over the middle sample (a disc
    // no other sample lies in, so the metre of it all lies there) is taken before the firm
    // ground is cut any deeper.
    world
        .soil_put(
            &Footprint::Disc {
                center: at(&world, 2, 1),
                radius_m: 0.6,
                falloff: 0.0,
            },
            1.0,
            "gravel",
        )
        .unwrap();
    let heap = world.soil.as_ref().unwrap().get([2, 1]).unwrap().fill_m;
    assert!(heap > 0.9 && heap < 1.1, "{heap}");
    let take = world
        .soil_lower(&firm, &BTreeMap::from([([2, 1], -0.5)]))
        .unwrap();
    let s = world.soil.as_ref().unwrap().get([2, 1]).unwrap();
    assert!((s.cut_m - 0.5).abs() < 1e-12, "{s:?}");
    assert!(s.fill_m.abs() < 1e-12, "{s:?}");
    assert_eq!(take.soil, "gravel");
    assert!((take.volume_m3 - heap).abs() < 1e-9, "{take:?}");
    assert_eq!(take.by_soil.len(), 1);
    // Deeper than the layer allows: the cut stops at SOIL_CUT_MAX_M and the take says so.
    let take = world
        .soil_lower(&firm, &BTreeMap::from([([2, 3], -100.0)]))
        .unwrap();
    let s = world.soil.as_ref().unwrap().get([2, 3]).unwrap();
    assert!((s.cut_m - SOIL_CUT_MAX_M).abs() < 1e-12, "{s:?}");
    assert!((take.volume_m3 - SOIL_CUT_MAX_M).abs() < 1e-9, "{take:?}");
    // The same through the command a load is filled by: the layer's measure of what was
    // taken equals the volume a take of the same shape reports for the same ground.
    let (mut other, firm) = sand_square();
    other
        .soil_take(
            &Footprint::Box {
                center: at(&other, 2, 2),
                size_m: [1.0, 1.0],
                rotation_deg: 0.0,
                falloff: 0.0,
            },
            Amount::Depth(0.5),
            Some(&firm),
        )
        .unwrap();
    assert_eq!(other.soil.as_ref().unwrap().get([2, 2]).unwrap().cut_m, 0.5);
}

#[test]
fn the_ground_rebuilt_after_a_tick_of_digging_is_a_whole_rebuild() {
    let (mut world, firm) = sand_square();
    let before = world.build_ground().unwrap().unwrap();
    assert!(before.firm.is_none());
    let previous = world.clone();
    let old_layer = SoilLayer::default();
    world
        .soil_lower(
            &firm,
            &BTreeMap::from([([1, 1], -0.5), ([2, 1], -0.5), ([3, 2], -0.2)]),
        )
        .unwrap();
    world
        .soil_put(
            &Footprint::Disc {
                center: [2.0, 2.0],
                radius_m: 1.0,
                falloff: 0.0,
            },
            2.0,
            "gravel",
        )
        .unwrap();
    let reground = world
        .reground_soil(Some(&old_layer), &before)
        .unwrap()
        .unwrap();
    let whole = world.rebuild_ground(&previous, &before).unwrap().unwrap();
    assert_eq!(reground.field.heights(), whole.field.heights());
    assert_eq!(reground.field.weights(), whole.field.weights());
    assert_eq!(reground.tiles, whole.tiles);
    assert_eq!(reground.tiles_total, whole.tiles_total);
    assert!(reground.firm.is_some() && whole.firm.is_some());
    assert_eq!(reground.firm.as_ref().unwrap().heights(), firm.heights());
    // The lowered samples stand at their way and the heap at its height, at their positions.
    let [x, z] = at(&world, 3, 2);
    assert!((reground.field.height_at(x, z).unwrap() + 0.2).abs() < 1e-6);
    assert!((reground.field.height_at(2.0, 2.0).unwrap() - 0.4).abs() < 1e-6);
    // From the reground, a second tick's change rebuilds the same as a whole build again.
    let previous2 = world.clone();
    let old_layer2 = world.soil.clone().unwrap();
    world
        .soil_lower(
            reground.firm.as_ref().unwrap(),
            &BTreeMap::from([([1, 1], -1.0)]),
        )
        .unwrap();
    let again = world
        .reground_soil(Some(&old_layer2), &reground)
        .unwrap()
        .unwrap();
    let whole = world
        .rebuild_ground(&previous2, &reground)
        .unwrap()
        .unwrap();
    assert_eq!(again.field.heights(), whole.field.heights());
    assert_eq!(again.field.weights(), whole.field.weights());
    // Nothing changed: the very same fields, and no tile computed again.
    let same = world
        .reground_soil(world.soil.as_ref(), &again)
        .unwrap()
        .unwrap();
    assert!(same.tiles.is_empty());
    assert_eq!(same.field.heights(), again.field.heights());
}
