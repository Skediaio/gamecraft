//! The navigation mesh end to end on small worlds: walls, courtyards, slopes, stairs, a
//! bridge, water, and the bytes of a tile built twice.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_nav::path::{Found, PathResult, Place, TileSet, find_path};
use gamecraft_nav::raster::TileInput;
use gamecraft_nav::tile::{
    BorderEdge, EAST, Link, NORTH, OffLink, Point, Rect, SOUTH, TileMesh, WEST, opposite,
};
use gamecraft_nav::{
    Agent, AgentKey, DEFAULT_TILE_M, NavCache, Swim, VOXEL_M, WaterBox, solids_of, solids_on,
    water_boxes,
};
use gamecraft_world::LinkKind;
use gamecraft_world::{
    Component, EntityDraft, EntityId, GridHeights, HeightField, River, Shape, ShapeKind, Terrain,
    TerrainSource, Water, WaterArea, World,
};

/// A flat world of `size_m` with its height field.
fn flat(size_m: f64) -> (World, HeightField) {
    let mut world = World::new("nav", 1);
    world.terrain = Some(Terrain::new(
        size_m,
        1.0,
        TerrainSource::Flat { height_m: 0.0 },
    ));
    let field = world.terrain.clone().unwrap().build().unwrap();
    (world, field)
}

/// A solid box named `name` of `size` centred on the ground plane at (`x`, `z`), its base
/// at `y`.
fn box_(
    world: &mut World,
    name: &str,
    x: f64,
    y: f64,
    z: f64,
    size: [f64; 3],
    yaw_deg: f64,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: [x, y, z],
            rotation_y_deg: yaw_deg,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn ids(world: &World) -> Vec<EntityId> {
    world.entities().map(|e| e.id).collect()
}

/// Every tile of the terrain of `world` for `agent`, as a set a search reads.
fn build(world: &World, field: &HeightField, tile_m: f64, agent: Agent) -> TileSet {
    let key = agent.key().unwrap();
    let n = (tile_m / VOXEL_M).round() as u32;
    let candidates = ids(world);
    let water = water_boxes(&gamecraft_world::water_areas(world));
    let half = (world.terrain.as_ref().unwrap().size_m / 2.0 / tile_m).ceil() as i64;
    let mut set = TileSet::new(tile_m);
    for tx in -half..half {
        for tz in -half..half {
            let mesh = TileMesh::build(&TileInput {
                tile: [tx, tz],
                n,
                key,
                world,
                heights: Some(field),
                candidates: &candidates,
                water: &water,
                links: &[],
                doors: &[],
            })
            .unwrap();
            set.meshes.insert([tx, tz], mesh);
        }
    }
    set
}

fn place(x: f64, z: f64) -> Place {
    Place {
        x: gamecraft_nav::to_fixed(x).unwrap(),
        z: gamecraft_nav::to_fixed(z).unwrap(),
        near_h: None,
    }
}

fn place_at(x: f64, y: f64, z: f64) -> Place {
    Place {
        near_h: Some(gamecraft_nav::quantise_mm(y).unwrap()),
        ..place(x, z)
    }
}

fn path(set: &mut TileSet, agent: Agent, from: Place, to: Place) -> Found {
    let key = agent.key().unwrap();
    match find_path(set, key, from, to, 1.0) {
        PathResult::Found(found) => found,
        PathResult::NotFound(miss) => panic!("no path: {}", miss.reason),
    }
}

/// The corners of a path in metres.
fn corners(found: &Found) -> Vec<[f64; 3]> {
    found.points.iter().map(|p| p.metres()).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Whether a corner is at the place asked for, within the half voxel a polygon ends inside
/// its columns (a place on the line between two tiles snaps to the nearer one).
fn at(p: &[f64; 3], x: f64, z: f64) -> bool {
    (p[0] - x).abs() <= 0.126 && (p[2] - z).abs() <= 0.126
}

#[test]
fn a_wall_splits_the_ground_and_the_path_goes_round_it() {
    let (mut world, field) = flat(64.0);
    // A wall 1 m thick and 3 m high from z = -10 to z = 20, with room north of it.
    box_(&mut world, "Wall", 0.0, 0.0, 5.0, [1.0, 3.0, 30.0], 0.0);
    let agent = Agent::new();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    // The ground is walkable on both sides of the wall and not in it: the mesh is cut.
    let total: usize = set.meshes.values().map(|m| m.counts().0).sum();
    assert!(total >= 2, "{total} polygons");
    let west = set.meshes.get(&[-1, 0]).unwrap();
    // On the ground: the top of the wall is walkable too, 3 m up.
    let inside_wall = |x: i64, z: i64| {
        set.meshes.values().any(|m| {
            m.rects
                .iter()
                .any(|r| m.contains(r, x, z) && m.height_at(r, x, z) == Some(0))
        })
    };
    let (wx, wz) = (
        gamecraft_nav::to_fixed(0.0).unwrap(),
        gamecraft_nav::to_fixed(5.0).unwrap(),
    );
    assert!(!inside_wall(wx, wz), "the wall's columns are not walkable");
    let (ax, az) = (
        gamecraft_nav::to_fixed(0.4).unwrap(),
        gamecraft_nav::to_fixed(5.0).unwrap(),
    );
    assert!(
        !inside_wall(ax, az),
        "0.4 m from the wall's middle is within the agent's reach of it"
    );
    // The polygons end at the centres of the last columns kept: 0.875 m from the wall's
    // middle, where the agent still clears it.
    let (bx, bz) = (
        gamecraft_nav::to_fixed(0.875).unwrap(),
        gamecraft_nav::to_fixed(5.0).unwrap(),
    );
    assert!(inside_wall(bx, bz), "0.875 m from the wall is walkable");
    let (cx, cz) = (
        gamecraft_nav::to_fixed(0.75).unwrap(),
        gamecraft_nav::to_fixed(5.0).unwrap(),
    );
    assert!(!inside_wall(cx, cz), "0.75 m from the wall is not walkable");
    assert!(!west.is_empty());
    let found = path(&mut set, agent, place(-10.0, 0.0), place(10.0, 0.0));
    let pts = corners(&found);
    assert!(pts.len() >= 3 && pts.len() <= 7, "{pts:?}");
    assert!(found.length_m > 28.0, "{} {pts:?}", found.length_m);
    // It starts and ends where asked, and keeps the agent's reach from the wall.
    assert!(
        at(&pts[0], -10.0, 0.0) && at(&pts[pts.len() - 1], 10.0, 0.0),
        "{pts:?}"
    );
    // The distance from the wall's footprint (x within 0.5, z from -10 to 20), and whether
    // the point is in it.
    let wall = |p: &[f64; 3]| {
        let dx = (p[0].abs() - 0.5).max(0.0);
        let dz = ((-10.0 - p[2]).max(p[2] - 20.0)).max(0.0);
        ((dx * dx + dz * dz).sqrt(), dx == 0.0 && dz == 0.0)
    };
    for p in &pts {
        assert!(near(p[1], 0.0), "flat ground: {p:?}");
        let (clear, inside) = wall(p);
        assert!(!inside, "in the wall: {p:?}");
        assert!(
            clear >= 0.29,
            "nearer to the wall than the agent's radius: {p:?} {clear}"
        );
    }
    // It went round the north end.
    let north = pts.iter().map(|p| p[2]).fold(f64::MAX, f64::min);
    assert!(north <= -9.5, "{pts:?}");
    // The same question again gives the same answer.
    let again = path(&mut set, agent, place(-10.0, 0.0), place(10.0, 0.0));
    assert_eq!(again, found);
}

#[test]
fn a_closed_courtyard_is_unreachable_until_its_gate_opens() {
    let (mut world, field) = flat(80.0);
    let wall = |world: &mut World, name: &str, x: f64, z: f64, size: [f64; 3]| {
        box_(world, name, x, 0.0, z, size, 0.0)
    };
    // Four walls round a courtyard of 20 m, closed by a gate that is a solid box.
    wall(&mut world, "North", 0.0, -10.0, [21.0, 3.0, 1.0]);
    wall(&mut world, "South", 0.0, 10.0, [21.0, 3.0, 1.0]);
    wall(&mut world, "West", -10.0, 0.0, [1.0, 3.0, 20.0]);
    wall(&mut world, "East", 10.0, 0.0, [1.0, 3.0, 20.0]);
    let agent = Agent::new();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    let key = agent.key().unwrap();
    let miss = match find_path(&mut set, key, place(-25.0, 0.0), place(0.0, 0.0), 1.0) {
        PathResult::Found(found) => panic!("a closed courtyard was entered: {:?}", corners(&found)),
        PathResult::NotFound(miss) => miss,
    };
    assert!(miss.reason.contains("not connected"), "{}", miss.reason);
    assert!(miss.nearest.is_some());
    // Inside to inside is fine.
    let inside = path(&mut set, agent, place(-5.0, -5.0), place(5.0, 5.0));
    assert!(inside.length_m < 15.0, "{}", inside.length_m);

    // A gate in the west wall: two walls with a 3 m gap, closed by a solid gate.
    let mut open = flat(80.0).0;
    box_(&mut open, "North", 0.0, 0.0, -10.0, [21.0, 3.0, 1.0], 0.0);
    box_(&mut open, "South", 0.0, 0.0, 10.0, [21.0, 3.0, 1.0], 0.0);
    box_(&mut open, "East", 10.0, 0.0, 0.0, [1.0, 3.0, 20.0], 0.0);
    box_(&mut open, "West N", -10.0, 0.0, -6.25, [1.0, 3.0, 8.5], 0.0);
    box_(&mut open, "West S", -10.0, 0.0, 6.25, [1.0, 3.0, 8.5], 0.0);
    let gate = box_(&mut open, "Gate", -10.0, 0.0, 0.0, [1.0, 3.0, 3.0], 0.0);
    let field_open = open.terrain.clone().unwrap().build().unwrap();
    let mut set = build(&open, &field_open, DEFAULT_TILE_M, agent);
    assert!(matches!(
        find_path(&mut set, key, place(-25.0, 0.0), place(0.0, 0.0), 1.0),
        PathResult::NotFound(_)
    ));
    // The gate is not solid: the path goes through the gap.
    open.entity_mut(gate).unwrap().components.clear();
    open.entity_mut(gate)
        .unwrap()
        .components
        .push(Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: [1.0, 3.0, 3.0],
            solid: false,
            ..Shape::default()
        }));
    let mut set = build(&open, &field_open, DEFAULT_TILE_M, agent);
    let through = path(&mut set, agent, place(-25.0, 5.0), place(0.0, 0.0));
    let pts = corners(&through);
    // It bends to pass through the gap, and never through a wall.
    assert!(pts.len() >= 3, "{pts:?}");
    assert!(
        pts.iter()
            .all(|p| p[2].abs() < 1.5 || p[0] < -10.5 || p[0] > -9.5),
        "through the west wall: {pts:?}"
    );
    assert!(through.length_m < 35.0, "{}", through.length_m);
    // Straight through the middle of the gap needs no corner.
    let straight = path(&mut set, agent, place(-25.0, 0.0), place(0.0, 0.0));
    assert_eq!(corners(&straight).len(), 2);
    assert!(
        (straight.length_m - 24.875).abs() < 1e-6,
        "{} {:?}",
        straight.length_m,
        corners(&straight)
    );
    assert_eq!(straight.from.snapped_um, 125_000);
}

/// A world whose ground is a step of 10 m along x, steep in the middle and a gentle ramp in
/// its north band.
fn stepped() -> (World, HeightField) {
    let mut world = World::new("step", 1);
    let (cols, rows, cell) = (65u32, 65u32, 1.0f64);
    let mut heights = Vec::new();
    for row in 0..rows {
        let z = -32.0 + row as f64 * cell;
        for col in 0..cols {
            let x = -32.0 + col as f64 * cell;
            let steep = if x <= -4.0 {
                0.0
            } else if x >= 4.0 {
                10.0
            } else {
                10.0 * (x + 4.0) / 8.0
            };
            let ramp = if x <= -16.0 {
                0.0
            } else if x >= 0.0 {
                10.0
            } else {
                10.0 * (x + 16.0) / 16.0
            };
            heights.push(if z <= -20.0 { ramp } else { steep });
        }
    }
    world.terrain = Some(Terrain::new(
        64.0,
        cell,
        TerrainSource::Grid {
            cols,
            rows,
            heights: GridHeights::from(heights),
        },
    ));
    let field = world.terrain.clone().unwrap().build().unwrap();
    (world, field)
}

#[test]
fn a_path_keeps_off_ground_steeper_than_the_agent_walks() {
    let (world, field) = stepped();
    let agent = Agent::new();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    let found = path(&mut set, agent, place(-12.0, 0.0), place(12.0, 0.0));
    let pts = corners(&found);
    // The direct line is 24 m; round by the ramp it is at least 40 m.
    assert!(found.length_m > 40.0, "{} {pts:?}", found.length_m);
    for p in &pts {
        let normal = field.normal_at(p[0], p[2]).unwrap();
        assert!(
            normal[1] >= 2f64.sqrt() / 2.0 - 1e-9,
            "steeper than 45: {p:?} {normal:?}"
        );
        // The climb from 0 to 10 m happens in the ramp band.
        if p[0] > -4.0 && p[0] < 4.0 {
            assert!(p[2] <= -20.0, "{p:?}");
        }
    }
    assert!(pts.iter().any(|p| p[2] < -20.0), "{pts:?}");
    // An agent that walks up 60 degrees takes the short way.
    let sure_footed = Agent {
        max_slope_deg: 60.0,
        ..Agent::new()
    };
    let mut set = build(&world, &field, DEFAULT_TILE_M, sure_footed);
    let direct = path(&mut set, sure_footed, place(-12.0, 0.0), place(12.0, 0.0));
    assert!(
        direct.length_m < 30.0,
        "{} {:?}",
        direct.length_m,
        corners(&direct)
    );
}

#[test]
fn stairs_are_climbed_and_a_high_step_is_not() {
    let (mut world, field) = flat(40.0);
    // Three steps of 0.3 m, each 1 m deep, onto a platform.
    box_(&mut world, "Step 1", 0.0, 0.0, 0.5, [4.0, 0.3, 1.0], 0.0);
    box_(&mut world, "Step 2", 0.0, 0.0, 1.5, [4.0, 0.6, 1.0], 0.0);
    box_(&mut world, "Step 3", 0.0, 0.0, 2.5, [4.0, 0.9, 1.0], 0.0);
    box_(&mut world, "Platform", 0.0, 0.0, 5.5, [4.0, 0.9, 5.0], 0.0);
    let agent = Agent::new();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    let up = path(&mut set, agent, place(0.0, -4.0), place_at(0.0, 0.9, 5.5));
    let pts = corners(&up);
    assert!(
        near(pts[0][1], 0.0) && near(pts[pts.len() - 1][1], 0.9),
        "{pts:?}"
    );
    assert!(up.length_m < 15.0, "{}", up.length_m);

    // A single step of 1 m is not climbed: the platform is another region.
    let (mut world, field) = flat(40.0);
    box_(&mut world, "Platform", 0.0, 0.0, 5.5, [4.0, 1.0, 5.0], 0.0);
    let key = agent.key().unwrap();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    assert!(matches!(
        find_path(
            &mut set,
            key,
            place(0.0, -4.0),
            place_at(0.0, 1.0, 5.5),
            1.0
        ),
        PathResult::NotFound(_)
    ));
    // The platform is on the mesh all the same: a path on it exists.
    let on_top = path(
        &mut set,
        agent,
        place_at(0.0, 1.0, 4.0),
        place_at(0.0, 1.0, 6.5),
    );
    assert!(near(corners(&on_top)[0][1], 1000.0 / 1000.0));
}

#[test]
fn a_bridge_over_a_street_is_a_layer_of_its_own() {
    let (mut world, field) = flat(40.0);
    // A deck 8 m by 8 m, 3 m up, with nothing to climb onto it.
    box_(&mut world, "Deck", 0.0, 3.0, 0.0, [8.0, 0.5, 8.0], 0.0);
    let agent = Agent::new();
    let key = agent.key().unwrap();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    // Under it.
    let under = path(&mut set, agent, place(-10.0, 0.0), place(10.0, 0.0));
    assert!(near(under.length_m, 20.0), "{}", under.length_m);
    assert!(corners(&under).iter().all(|p| near(p[1], 0.0)));
    // On it, and not from the street.
    let over = path(
        &mut set,
        agent,
        place_at(-3.0, 3.5, 0.0),
        place_at(3.0, 3.5, 0.0),
    );
    assert!(
        corners(&over).iter().all(|p| near(p[1], 3.5)),
        "{:?}",
        corners(&over)
    );
    assert!(matches!(
        find_path(
            &mut set,
            key,
            place(-10.0, 0.0),
            place_at(0.0, 3.5, 0.0),
            1.0
        ),
        PathResult::NotFound(_)
    ));
    // Without a height asked for, the street is taken (the lowest layer).
    let low = path(&mut set, agent, place(0.0, 0.0), place(10.0, 0.0));
    assert!(near(corners(&low)[0][1], 0.0));
}

#[test]
fn deep_water_is_not_waded_and_shallow_water_is() {
    let (world, field) = flat(40.0);
    let agent = Agent::new();
    let key = agent.key().unwrap();
    let area = |level: f64| WaterArea {
        entity: EntityId(1),
        level,
        outline: vec![[-2.0, -20.0], [2.0, -20.0], [2.0, 20.0], [-2.0, 20.0]],
        flow: [0.0; 2],
        visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
        river: None,
    };
    let build_with = |level: f64| {
        let water = vec![WaterBox::of(area(level))];
        let candidates = ids(&world);
        let mut set = TileSet::new(DEFAULT_TILE_M);
        for tx in -1..1 {
            for tz in -1..1 {
                let mesh = TileMesh::build(&TileInput {
                    tile: [tx, tz],
                    n: 128,
                    key,
                    world: &world,
                    heights: Some(&field),
                    candidates: &candidates,
                    water: &water,
                    links: &[],
                    doors: &[],
                })
                .unwrap();
                set.meshes.insert([tx, tz], mesh);
            }
        }
        set
    };
    let mut deep = build_with(2.0);
    assert!(matches!(
        find_path(&mut deep, key, place(-10.0, 0.0), place(10.0, 0.0), 1.0),
        PathResult::NotFound(_)
    ));
    let mut shallow = build_with(1.0);
    let waded = path(&mut shallow, agent, place(-10.0, 0.0), place(10.0, 0.0));
    assert!(near(waded.length_m, 20.0), "{}", waded.length_m);
}

#[test]
fn a_river_is_water_at_the_level_of_its_course_there() {
    // A river 6 m wide along z across the whole terrain, its surface falling from 2 m at
    // z = -20 to 1 m at z = 20. Where the way at z = -10 crosses it, it is 1.75 m deep: too
    // deep to wade. A way is found round the south, where the river has fallen below 1.5 m: a
    // column reads the river's level there, and not the 2 m of its source.
    let (mut world, field) = flat(40.0);
    world
        .add_entity(EntityDraft {
            name: "River".into(),
            components: vec![Component::Water(Water::with_river(River::new(
                vec![[0.0, -20.0], [0.0, 20.0]],
                vec![2.0, 1.0],
            )))],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut set = build(&world, &field, DEFAULT_TILE_M, Agent::new());
    let round = path(
        &mut set,
        Agent::new(),
        place(-10.0, -10.0),
        place(10.0, -10.0),
    );
    assert!(round.length_m > 30.0, "{}", round.length_m);
    assert_eq!(round.swim_m, 0.0, "it wades where it crosses");
    // Straight across at z = 10 the river is 1.25 m deep there, and is waded on the way.
    let straight = path(
        &mut set,
        Agent::new(),
        place(-10.0, 10.0),
        place(10.0, 10.0),
    );
    assert!(near(straight.length_m, 20.0), "{}", straight.length_m);
    // Its box is its course grown by half its width; its area is its strip, with a disc at
    // either end.
    let boxes = water_boxes(&gamecraft_world::water_areas(&world));
    assert_eq!(boxes.len(), 1);
    assert!(boxes[0].may_cover(2.9, 0.0) && !boxes[0].may_cover(3.1, 0.0));
    assert!(!boxes[0].may_cover(0.0, -23.1) && boxes[0].may_cover(0.0, -22.9));
    assert!(
        (boxes[0].area.signed_area_m2() - (40.0 * 6.0 + std::f64::consts::PI * 9.0)).abs() < 1e-9
    );
}

#[test]
fn a_swimmer_crosses_deep_water_and_anyone_else_goes_round() {
    // A pond 16 m by 28 m, 2 m deep over flat ground, between the two shores; 6 m of dry
    // ground left on its north and south sides.
    let (world, field) = flat(40.0);
    let area = WaterArea {
        entity: EntityId(1),
        level: 2.0,
        outline: vec![[-8.0, -14.0], [8.0, -14.0], [8.0, 14.0], [-8.0, 14.0]],
        flow: [0.0; 2],
        visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
        river: None,
    };
    let build_for = |agent: Agent| {
        let key = agent.key().unwrap();
        let water = vec![WaterBox::of(area.clone())];
        let candidates = ids(&world);
        let mut set = TileSet::new(DEFAULT_TILE_M);
        for tx in -1..1 {
            for tz in -1..1 {
                let mesh = TileMesh::build(&TileInput {
                    tile: [tx, tz],
                    n: 128,
                    key,
                    world: &world,
                    heights: Some(&field),
                    candidates: &candidates,
                    water: &water,
                    links: &[],
                    doors: &[],
                })
                .unwrap();
                set.meshes.insert([tx, tz], mesh);
            }
        }
        set
    };
    let swum = |set: &TileSet| -> usize {
        set.meshes
            .values()
            .map(|mesh| mesh.rects.iter().filter(|rect| rect.swim).count())
            .sum()
    };
    // Anyone: deep water is not walkable, and the way leads round the pond.
    let walker = Agent::new();
    let mut set = build_for(walker);
    assert_eq!(
        swum(&set),
        0,
        "nothing is swum for an agent that does not swim"
    );
    assert!(
        set.meshes
            .values()
            .all(|mesh| mesh.bytes().starts_with(b"GCNAV02")),
        "its tiles are written as they always were"
    );
    let round = path(&mut set, walker, place(-12.0, 0.0), place(12.0, 0.0));
    assert!(round.length_m > 44.0, "{}", round.length_m);
    assert_eq!(round.swim_m, 0.0);
    // A swimmer at the engine's numbers: the pond is one swimmable area at the level it
    // floats at (2 - 1.5 = 0.5 m), the straight way is shorter than the way round even at
    // 1.6 m of walking per metre of swimming, and the answer says how much is swum.
    let swimmer = Agent {
        swim: Some(Swim::default()),
        ..Agent::new()
    };
    let mut set = build_for(swimmer);
    assert!(swum(&set) > 0, "the pond is swum for a swimmer");
    // The level it floats at is flat over the whole pond: 500 mm.
    let mut floated = 0usize;
    for mesh in set.meshes.values() {
        for rect in mesh.rects.iter().filter(|rect| rect.swim) {
            assert!(
                rect.heights.iter().all(|&h| h == 500),
                "the surface it floats on is flat at 0.5 m: {:?}",
                rect.heights
            );
            floated += 1;
        }
    }
    assert!(floated > 0, "the pond is swum for a swimmer");
    assert!(
        set.meshes
            .values()
            .any(|mesh| mesh.bytes().starts_with(b"GCNAV03")),
        "a tile with swum polygons is written in layout 3"
    );
    let across = path(&mut set, swimmer, place(-12.0, 0.0), place(12.0, 0.0));
    assert!(near(across.length_m, 24.0), "{}", across.length_m);
    assert!(
        (across.swim_m - 16.0).abs() < 0.6,
        "16 m of the 24 are swum: {}",
        across.swim_m
    );
    assert!(across.links.is_empty(), "swimming is walking to the search");
    assert_eq!(
        across.points.len(),
        2,
        "straight across: {:?}",
        across.points
    );
    // The cost is data: at 5 m of walking per metre of swimming the same swimmer goes round.
    let dear = Agent {
        swim: Some(Swim {
            cost: 5.0,
            ..Swim::default()
        }),
        ..Agent::new()
    };
    let mut set = build_for(dear);
    let round = path(&mut set, dear, place(-12.0, 0.0), place(12.0, 0.0));
    assert!(round.length_m > 44.0, "{}", round.length_m);
    assert_eq!(round.swim_m, 0.0);
    // The same tiles for both swimmers (the cost is not in the polygons), and another key
    // than the walker's.
    assert_ne!(swimmer.key().unwrap(), walker.key().unwrap());
    assert_ne!(
        swimmer.key().unwrap(),
        dear.key().unwrap(),
        "the cost is part of the agent"
    );
    // An agent that swims is refused nothing it could not wade: shallow water is walked as
    // before, and the swum flag stays off there.
    let shallow = WaterArea {
        level: 1.0,
        river: None,
        ..area.clone()
    };
    let water = vec![WaterBox::of(shallow)];
    let candidates = ids(&world);
    let mesh = TileMesh::build(&TileInput {
        tile: [0, 0],
        n: 128,
        key: swimmer.key().unwrap(),
        world: &world,
        heights: Some(&field),
        candidates: &candidates,
        water: &water,
        links: &[],
        doors: &[],
    })
    .unwrap();
    assert!(
        mesh.rects.iter().all(|rect| !rect.swim),
        "water it can wade is ground"
    );
    assert!(mesh.bytes().starts_with(b"GCNAV02"));
}

#[test]
fn a_swimmer_gets_out_of_the_water_onto_a_low_bank_and_not_a_high_one() {
    // The 2 m pond (a swimmer floats at 0.5 m) with a slab standing in it on each side: the
    // top of the west one is 0.8 m, 0.3 above the float level (a step: a way out), and the
    // top of the east one 1.2 m, 0.7 above it (no step: no way out there).
    let (mut world, field) = flat(40.0);
    box_(
        &mut world,
        "Low bank",
        -5.5,
        0.0,
        0.0,
        [3.0, 0.8, 30.0],
        0.0,
    );
    box_(
        &mut world,
        "High bank",
        5.5,
        0.0,
        0.0,
        [3.0, 1.2, 30.0],
        0.0,
    );
    let area = WaterArea {
        entity: EntityId(3),
        level: 2.0,
        outline: vec![[-10.0, -15.0], [10.0, -15.0], [10.0, 15.0], [-10.0, 15.0]],
        flow: [0.0; 2],
        visibility_m: gamecraft_world::limits::WATER_VISIBILITY_DEFAULT_M,
        river: None,
    };
    let swimmer = Agent {
        swim: Some(Swim::default()),
        ..Agent::new()
    };
    let key = swimmer.key().unwrap();
    let water = vec![WaterBox::of(area)];
    let candidates = ids(&world);
    let mut set = TileSet::new(DEFAULT_TILE_M);
    for tx in -1..1 {
        for tz in -1..1 {
            let mesh = TileMesh::build(&TileInput {
                tile: [tx, tz],
                n: 128,
                key,
                world: &world,
                heights: Some(&field),
                candidates: &candidates,
                water: &water,
                links: &[],
                doors: &[],
            })
            .unwrap();
            set.meshes.insert([tx, tz], mesh);
        }
    }
    // Out of the middle of the pond onto the low slab: it swims to it and steps up onto its
    // top, which is waded (1.2 m of water over it).
    let out = path(&mut set, swimmer, place(0.0, 0.0), place_at(-5.5, 0.8, 0.0));
    assert!(out.length_m < 6.5, "{}", out.length_m);
    assert!(out.swim_m > 0.0, "{}", out.swim_m);
    assert_eq!(out.points.last().unwrap().h, 800, "{:?}", out.points);
    // Not onto the high slab: 0.7 m is no step.
    assert!(matches!(
        find_path(&mut set, key, place(0.0, 0.0), place_at(5.5, 1.2, 0.0), 1.0),
        PathResult::NotFound(_)
    ));
    // Off it into the water there is a way, as off any ledge: a jump down, one way.
    let jump = path(&mut set, swimmer, place_at(5.5, 1.2, 0.0), place(0.0, 0.0));
    assert_eq!(jump.links.len(), 1, "{:?}", jump.links);
    assert_eq!(jump.links[0].kind, LinkKind::Drop);
    assert!(jump.swim_m > 0.0, "{:?}", jump.swim_m);
}

/// A tile of 4 m (16 voxels) built by hand: the polygons given, an edge on every border each
/// of them reaches, and the off-mesh links given.
fn hand_made(
    tile: [i64; 2],
    key: AgentKey,
    rects: Vec<Rect>,
    links: Vec<Link>,
    offmesh: Vec<OffLink>,
) -> TileMesh {
    const N: i64 = 16;
    let (ox, oz) = (tile[0].saturating_mul(N), tile[1].saturating_mul(N));
    let mut border: [Vec<BorderEdge>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for (index, rect) in rects.iter().enumerate() {
        let Ok(index) = u32::try_from(index) else {
            continue;
        };
        let (c0, c1) = (i64::from(rect.c0), i64::from(rect.c1));
        let (r0, r1) = (i64::from(rect.r0), i64::from(rect.r1));
        let along = BorderEdge {
            lo: oz + r0,
            hi: oz + r1 + 1,
            rect: index,
        };
        let across = BorderEdge {
            lo: ox + c0,
            hi: ox + c1 + 1,
            rect: index,
        };
        if c0 == 0 {
            border[WEST].push(along);
        }
        if c1 + 1 == N {
            border[EAST].push(along);
        }
        if r0 == 0 {
            border[NORTH].push(across);
        }
        if r1 + 1 == N {
            border[SOUTH].push(across);
        }
    }
    TileMesh {
        tile,
        n: 16,
        key,
        epoch: 0,
        rects,
        links,
        border,
        offmesh,
        rejected: Vec::new(),
        cells: 0,
        regions: 0,
        spans: 0,
        surfaces: 0,
        micros: 0,
    }
}

#[test]
fn the_metres_swum_survive_a_way_that_runs_between_the_polygons_of_two_tiles() {
    // Hand-made tiles of 4 m. Water a swimmer floats on at -1.5 m everywhere, but for a dry
    // bank 0.5 m up over the west 2 m of tile [-1, 0], which it jumps down from (a drop link,
    // as the raster places one), and a dry column 0.5 m up at the east edge of tile [0, -1].
    // The way from the bank to that column: over the link, along row 0 of tile [-1, 0] to the
    // corner (0, 0.125), the north end of the portal over the tile border x = 0, and from
    // there on the slant to (3.75, -0.125), the north end of the portal onto the dry column.
    // That last leg lies between the polygons of the two tiles it crosses for its whole
    // length: a polygon ends half a voxel inside its columns, the polygons of tile [0, 0] end
    // at z = 0.125 and those of tile [0, -1] at z = -0.125. Until 2026-12-10 no sample of it
    // lay in a polygon, and 3.8 m of swimming counted as nothing.
    const N: u32 = 16;
    let swimmer = Agent {
        swim: Some(Swim::default()),
        ..Agent::new()
    };
    let key = swimmer.key().unwrap();
    let rect = |c0: u32, c1: u32, h: i32, swim: bool, links: Vec<u32>| Rect {
        c0,
        r0: 0,
        c1,
        r1: N - 1,
        region: 0,
        k: 0,
        heights: vec![h; ((c1 - c0 + 1) * N) as usize],
        swim,
        links,
    };
    let point = |x: f64, z: f64, h: i32| Point {
        x: gamecraft_nav::to_fixed(x).unwrap(),
        z: gamecraft_nav::to_fixed(z).unwrap(),
        h,
    };
    let west = hand_made(
        [-1, 0],
        key,
        vec![
            rect(0, 7, 500, false, Vec::new()),
            rect(8, 15, -1500, true, Vec::new()),
        ],
        Vec::new(),
        vec![OffLink {
            kind: LinkKind::Drop,
            from: 0,
            to: Some(1),
            p: point(-2.125, 0.125, 500),
            q: point(-1.625, 0.125, -1500),
            entity: None,
        }],
    );
    let north = hand_made(
        [0, 0],
        key,
        vec![rect(0, 15, -1500, true, Vec::new())],
        Vec::new(),
        Vec::new(),
    );
    let south = hand_made(
        [0, -1],
        key,
        vec![
            rect(0, 14, -1500, true, vec![0]),
            rect(15, 15, 500, false, vec![0]),
        ],
        vec![Link {
            a: 0,
            b: 1,
            vertical: true,
            line: 15,
            lo: -16,
            hi: 0,
        }],
        Vec::new(),
    );
    let mut set = TileSet::new(4.0);
    for mesh in [west, north, south] {
        set.meshes.insert(mesh.tile, mesh);
    }
    // The columns as the mesh counts them: (3.75, -0.125) is the dry column's, though it
    // lies in a crack of the polygons (the water ends at 3.625, the dry column starts at
    // 3.875); a point on the line between two columns is in the eastern (the southern) one.
    let fixed = |v: f64| gamecraft_nav::to_fixed(v).unwrap();
    let south = set.meshes.get(&[0, -1]).unwrap();
    assert_eq!(south.column_of(fixed(3.75), fixed(-0.125)), Some((15, 15)));
    assert_eq!(south.column_of(fixed(3.749), fixed(-3.9)), Some((14, 0)));
    assert_eq!(
        south.column_of(fixed(4.0), fixed(-0.125)),
        None,
        "the tile beyond"
    );
    assert!(south.rects[0].holds(14, 0) && !south.rects[0].holds(15, 0));
    let found = path(&mut set, swimmer, place(-3.0, 0.125), place(3.875, -0.125));
    // The way as described: the jump, the corner on the tile border, then the slant.
    assert_eq!(found.links.len(), 1, "{:?}", found.links);
    assert_eq!(found.links[0].kind, LinkKind::Drop);
    assert_eq!(
        found.points,
        vec![
            point(-3.0, 0.125, 500),
            point(-2.125, 0.125, 500),
            point(-1.625, 0.125, -1500),
            point(0.0, 0.125, -1500),
            point(3.75, -0.125, 500),
            point(3.875, -0.125, 500),
        ],
        "{:?}",
        corners(&found)
    );
    // The last leg but one lies in no polygon of any tile: it is the strip the polygons
    // leave on either side of the border z = 0.
    for i in 0..=100 {
        let t = i as f64 / 100.0;
        let x = gamecraft_nav::to_fixed(3.75 * t).unwrap();
        let z = gamecraft_nav::to_fixed(0.125 - 0.25 * t).unwrap();
        assert!(
            set.meshes
                .values()
                .all(|m| m.rects.iter().all(|r| !m.contains(r, x, z))),
            "the sample {i} lies in a polygon"
        );
    }
    // The closed form: water from x = -2 (the first swum column of tile [-1, 0]) on, and
    // south of the tile border z = 0 only up to x = 3.75, where the dry column begins. The
    // way sampled a millimetre at a time. Within 0.15 m: half a sample at either edge of the
    // water, and the corner sample that lies in the dry column.
    let wet = |x: f64, z: f64| x >= -2.0 && (z >= 0.0 || x < 3.75);
    let mut closed = 0.0;
    for pair in found.points.windows(2) {
        let (a, b) = (pair[0].ground(), pair[1].ground());
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let length = (dx * dx + dz * dz).sqrt();
        let steps = (length * 1000.0).ceil() as usize;
        for i in 0..steps {
            let t = (i as f64 + 0.5) / steps as f64;
            if wet(a[0] + dx * t, a[1] + dz * t) {
                closed += length / steps as f64;
            }
        }
    }
    assert!(
        (found.swim_m - closed).abs() < 0.15,
        "{} m of {} m swum: {:?}",
        found.swim_m,
        closed,
        corners(&found)
    );
}

#[test]
fn the_same_tile_gives_the_same_bytes_and_hash() {
    let make = || {
        let (mut world, field) = flat(64.0);
        box_(&mut world, "Wall", 1.5, 0.0, 5.0, [1.0, 3.0, 30.0], 30.0);
        box_(&mut world, "Crate", -9.0, 0.0, -7.0, [1.0, 1.0, 1.0], 0.0);
        (world, field)
    };
    let (a, field_a) = make();
    let (b, field_b) = make();
    let agent = Agent::new();
    let sa = build(&a, &field_a, DEFAULT_TILE_M, agent);
    let sb = build(&b, &field_b, DEFAULT_TILE_M, agent);
    assert_eq!(sa.meshes.len(), sb.meshes.len());
    for (tile, ma) in &sa.meshes {
        let mb = sb.meshes.get(tile).unwrap();
        assert_eq!(ma.bytes(), mb.bytes(), "tile {tile:?}");
        assert_eq!(ma.hash(), mb.hash());
        assert!(ma.bytes().len() > 16);
    }
    // Another world: other bytes.
    let (mut c, field_c) = flat(64.0);
    box_(&mut c, "Wall", 1.5, 0.0, 5.0, [1.0, 3.0, 30.0], 31.0);
    let sc = build(&c, &field_c, DEFAULT_TILE_M, agent);
    let changed = sa
        .meshes
        .iter()
        .filter(|(t, m)| sc.meshes.get(*t).is_some_and(|o| o.hash() != m.hash()))
        .count();
    assert!(changed >= 1, "a turned wall changes its tiles");

    // A cache keeps a tile per agent and builds it again when it is stale.
    let key = agent.key().unwrap();
    let mut cache = NavCache::new();
    let built = cache
        .tile_or_build([-1, 0], key, || {
            Some(sa.meshes.get(&[-1, 0]).unwrap().clone())
        })
        .unwrap()
        .clone();
    assert!(cache.is_current([-1, 0], key));
    cache.mark_all_dirty();
    assert!(!cache.is_current([-1, 0], key));
    let other = Agent {
        radius_m: 0.6,
        ..Agent::new()
    };
    let other_key = other.key().unwrap();
    assert!(
        cache
            .tile_or_build([-1, 0], other_key, || Some(TileMesh::empty(
                [-1, 0],
                128,
                other_key
            )))
            .is_some()
    );
    assert_eq!(cache.tiles_of(key), 1);
    assert_eq!(cache.tile_count(), 1);
    assert_eq!(built.tile, [-1, 0]);
}

#[test]
fn tiles_link_across_their_borders_and_sides_pair_up() {
    let (world, field) = flat(64.0);
    let agent = Agent::new();
    let set = build(&world, &field, 16.0, agent);
    assert_eq!(set.meshes.len(), 16);
    for (tile, mesh) in &set.meshes {
        // A flat world without solids is one rectangle per tile.
        assert_eq!(mesh.rects.len(), 1, "{tile:?}");
        // On the borders it shares with a tile inside the terrain; the rim of the world is a
        // drop, kept clear like any edge.
        for side in [0usize, 1, 2, 3] {
            let next = gamecraft_nav::path::neighbour(*tile, side);
            let inner = set.meshes.contains_key(&next) && next.iter().all(|t| (-2..2).contains(t));
            let edges = mesh.border.get(side).unwrap().len();
            assert_eq!(edges, usize::from(inner), "{tile:?} side {side}");
        }
    }
    let a = set.meshes.get(&[0, 0]).unwrap();
    let east = set.meshes.get(&[1, 0]).unwrap();
    let crossings = gamecraft_nav::path::across(a, EAST, east, agent.key().unwrap());
    assert_eq!(crossings.len(), 1, "{crossings:?}");
    assert_eq!(opposite(EAST), gamecraft_nav::tile::WEST);
    // The long path crosses every tile on its row.
    let mut set = set;
    let found = path(&mut set, agent, place(-31.0, 0.25), place(31.0, 0.25));
    assert!(
        (found.length_m - 62.0).abs() < 0.01,
        "{} {:?}",
        found.length_m,
        corners(&found)
    );
    assert_eq!(found.polygons, 4);
    assert_eq!(found.tiles, 4);
}

#[test]
fn a_border_links_its_edges_by_place_not_by_rectangle() {
    // Tiles of 16 m, 64 columns. North of the line z = 0, in tile [0, -1]: a block leaves the
    // ground under it walkable only in the last three rows, west of a wall that runs down to the
    // line; east of that wall the ground is open from the first row on, the same run in every
    // row. So the rectangle east of the wall, made in the first row, has the lower index and
    // touches the south border east of the rectangle of the band. South of the line, in tile
    // [0, 0], the wall goes on from the line and splits the ground in two. The borders were
    // listed by rectangle, and the sweep that pairs two of them had passed the west edge of
    // the south tile by the time it came to the band of the north one: the way from the band
    // to the ground south of the line went round through the tiles west of both instead of
    // over the line (found on a large map, 2026-11-29: the first route point of a patrol was
    // shut in by a tile line).
    let (mut world, field) = flat(32.0);
    box_(&mut world, "Block", 3.5, 0.0, -8.5, [7.0, 3.0, 15.0], 0.0);
    box_(
        &mut world,
        "Wall north",
        7.5,
        0.0,
        -8.0,
        [1.0, 3.0, 16.0],
        0.0,
    );
    box_(
        &mut world,
        "Wall south",
        7.5,
        0.0,
        8.0,
        [1.0, 3.0, 16.0],
        0.0,
    );
    let agent = Agent::new();
    let mut set = build(&world, &field, 16.0, agent);
    let north = set.meshes.get(&[0, -1]).unwrap().clone();
    let south = set.meshes.get(&[0, 0]).unwrap().clone();
    // North: the roofs (the block's, and the wall's down to the line), the open ground east
    // of the wall from the first row on, and the band under the block.
    assert_eq!(north.rects.len(), 4, "{:?}", north.rects);
    let (east, band) = (1usize, 3usize);
    assert!(
        north.rects[east].r0 < 61 && north.rects[east].r1 == 63,
        "{:?}",
        north.rects
    );
    assert!(
        north.rects[band].r0 == 61 && north.rects[band].r1 == 63,
        "{:?}",
        north.rects
    );
    assert!(
        north.rects[east].c0 > north.rects[band].c1,
        "the lower index lies east: {:?}",
        north.rects
    );
    let south_border = &north.border[gamecraft_nav::tile::SOUTH];
    assert_eq!(south_border.len(), 3, "{south_border:?}");
    assert!(
        south_border.windows(2).all(|w| w[0].lo <= w[1].lo),
        "a border is listed by place: {south_border:?}"
    );
    // South: the ground west of the wall, the wall's roof, the ground east of it.
    assert_eq!(south.rects.len(), 3, "{:?}", south.rects);
    let crossings = gamecraft_nav::path::across(
        &north,
        gamecraft_nav::tile::SOUTH,
        &south,
        agent.key().unwrap(),
    );
    assert_eq!(crossings.len(), 3, "{crossings:?}");
    assert!(
        crossings
            .iter()
            .any(|(a, b, _)| *a == band as u32 && *b == 0),
        "the band joins the west of the south tile: {crossings:?}"
    );
    // Over the line: a step, not a way round through the tiles west of both.
    let found = path(&mut set, agent, place(3.5, -0.25), place(3.5, 0.125));
    assert!(
        found.length_m < 0.6,
        "{} {:?}",
        found.length_m,
        corners(&found)
    );
    let pts = corners(&found);
    assert!(
        pts.iter().all(|p| p[0] < 5.0 && p[2].abs() < 0.3),
        "{pts:?}"
    );
}

#[test]
fn solids_of_an_entity_follow_the_simulation() {
    let (mut world, _field) = flat(64.0);
    let id = box_(&mut world, "Turned", 10.0, 1.0, -4.0, [2.0, 3.0, 6.0], 90.0);
    let entity = world.entity(id).unwrap();
    let mut solids = Vec::new();
    solids_of(&world, entity, &mut solids);
    assert_eq!(solids.len(), 1);
    let solid = solids.first().unwrap();
    assert!((solid.bottom - 1.0).abs() < 1e-9 && (solid.top - 4.0).abs() < 1e-9);
    let (lo, hi) = gamecraft_nav::solid_bounds(solid);
    assert!((lo[0] - 7.0).abs() < 1e-9 && (hi[0] - 13.0).abs() < 1e-9);
    assert!((lo[1] - -5.0).abs() < 1e-9 && (hi[1] - -3.0).abs() < 1e-9);
    assert!(solid.footprint.contains(12.5, -4.0) && !solid.footprint.contains(10.0, -2.0));
}

/// A solid box named `name` of `size` with its base centre at `at`, tipped by `tilt`, its
/// pitch and its roll in degrees, about that point.
fn tipped_box(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    size: [f64; 3],
    tilt: [f64; 2],
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            pitch_deg: tilt[0],
            roll_deg: tilt[1],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_tipped_box_is_the_prism_around_where_it_lies() {
    let (mut world, _field) = flat(64.0);
    // 2 x 4 x 6 (x, y, z), its base centre 1 m up, pitched 90 degrees: it lies along +Z from
    // the base centre, so it runs from y = -2 to 4 and from z = -4 to 0, 2 m wide.
    let id = tipped_box(
        &mut world,
        "Pitched",
        [10.0, 1.0, -4.0],
        [2.0, 4.0, 6.0],
        [90.0, 0.0],
    );
    let entity = world.entity(id).unwrap();
    let mut solids = Vec::new();
    solids_of(&world, entity, &mut solids);
    assert_eq!(solids.len(), 1);
    let solid = solids.first().unwrap();
    assert!(solid.standable);
    assert!(
        (solid.bottom - -2.0).abs() < 1e-9 && (solid.top - 4.0).abs() < 1e-9,
        "{solid:?}"
    );
    let (lo, hi) = gamecraft_nav::solid_bounds(solid);
    assert!(
        (lo[0] - 9.0).abs() < 1e-9 && (hi[0] - 11.0).abs() < 1e-9,
        "{lo:?} {hi:?}"
    );
    assert!(
        (lo[1] - -4.0).abs() < 1e-9 && (hi[1] - 0.0).abs() < 1e-9,
        "{lo:?} {hi:?}"
    );
    // Rolled 45 degrees about its base centre: it leans to its left (-X), its top edge out to
    // x = -(4 sin 45 + 1 cos 45), its low corner as far under the ground; its +X side runs
    // from x = cos 45 to 4 cos 45 + sin 45.
    let id = tipped_box(
        &mut world,
        "Rolled",
        [-10.0, 0.0, 4.0],
        [2.0, 4.0, 6.0],
        [0.0, 45.0],
    );
    let entity = world.entity(id).unwrap();
    let mut solids = Vec::new();
    solids_of(&world, entity, &mut solids);
    assert_eq!(solids.len(), 1);
    let solid = solids.first().unwrap();
    let (sin, cos) = gamecraft_math::deg_to_rad(45.0).psin_cos();
    let reach = 4.0 * sin + cos;
    let (lo, hi) = gamecraft_nav::solid_bounds(solid);
    assert!((lo[0] - (-10.0 - reach)).abs() < 1e-9, "{lo:?}");
    assert!((hi[0] - (-10.0 + cos)).abs() < 1e-9, "{hi:?}");
    assert!(
        (lo[1] - 1.0).abs() < 1e-9 && (hi[1] - 7.0).abs() < 1e-9,
        "{lo:?} {hi:?}"
    );
    assert!((solid.bottom - -sin).abs() < 1e-9, "{solid:?}");
    assert!((solid.top - (4.0 * cos + sin)).abs() < 1e-9, "{solid:?}");
    // A world where nothing is tilted gives the solids it gave before the tilt was read.
    let id = box_(
        &mut world,
        "Upright",
        0.0,
        0.0,
        -20.0,
        [2.0, 4.0, 6.0],
        30.0,
    );
    let entity = world.entity(id).unwrap();
    let mut solids = Vec::new();
    solids_of(&world, entity, &mut solids);
    let solid = solids.first().unwrap();
    let (sin, cos) = gamecraft_math::deg_to_rad(30.0).psin_cos();
    assert_eq!(
        solid.footprint,
        gamecraft_nav::solid::Footprint::Rect {
            cx: 0.0,
            cz: -20.0,
            hx: 1.0,
            hz: 3.0,
            sin,
            cos,
        }
    );
    assert!((solid.bottom - 0.0).abs() < 1e-12 && (solid.top - 4.0).abs() < 1e-12);
}

#[test]
fn a_straight_street_between_two_houses_is_not_swapped_for_a_detour() {
    // Two houses leave a 5 m street between them on the line from south to north. The open
    // ground south of them meets the street's rectangle over a portal that runs on to the
    // rim of the terrain, and north of the street the ground opens again the same way. A
    // search that costs a walk from one portal's middle to the next one's reads that as a
    // detour to the rim and back, and until 2026-12-05 it took the way round the west house
    // (51.7 m for 48 m): the Courier example's patrols walked it. The cost is the closest
    // distance between the portals crossed, which no walk undercuts, so the street is taken.
    let (mut world, field) = flat(96.0);
    box_(
        &mut world,
        "West house",
        -5.0,
        0.0,
        10.5,
        [5.0, 4.0, 6.0],
        0.0,
    );
    box_(
        &mut world,
        "South house",
        5.5,
        0.0,
        5.0,
        [6.0, 4.0, 5.0],
        0.0,
    );
    let agent = Agent::new();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    let found = path(&mut set, agent, place(0.0, -24.0), place(0.0, 24.0));
    let pts = corners(&found);
    assert!(
        pts.len() == 2 && near(found.length_m, 48.0),
        "the street is the shortest way: {} {:?}",
        found.length_m,
        pts
    );
    assert!(at(&pts[0], 0.0, -24.0) && at(&pts[1], 0.0, 24.0), "{pts:?}");
    // The other way round the west house is a way too, when it is the only one.
    box_(&mut world, "Blocked", 0.0, 0.0, 10.5, [5.0, 4.0, 6.0], 0.0);
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    let round = path(&mut set, agent, place(0.0, -24.0), place(0.0, 24.0));
    let pts = corners(&round);
    assert!(round.length_m > 50.0, "{} {pts:?}", round.length_m);
    let west = pts.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
    assert!(
        (-8.6..=-7.8).contains(&west),
        "round the west house: {pts:?}"
    );
    for p in &pts {
        let in_house =
            |x0: f64, x1: f64, z0: f64, z1: f64| p[0] > x0 && p[0] < x1 && p[2] > z0 && p[2] < z1;
        assert!(
            !in_house(-7.5, -2.5, 7.5, 13.5)
                && !in_house(-2.5, 2.5, 7.5, 13.5)
                && !in_house(2.5, 8.5, 2.5, 7.5),
            "through a house: {p:?}"
        );
    }
}

/// A solid model with the `trimesh` collider whose one collision mesh is `triangles`, named
/// `name`, standing on `at`: its asset's bounds and meshes handed over as a host does.
fn mesh_model(
    world: &mut World,
    name: &str,
    at: [f64; 3],
    triangles: &[[[f64; 3]; 3]],
) -> EntityId {
    use gamecraft_world::{Model, ModelBounds, ModelCollider, ModelMesh, ModelMeshes, TriMesh};
    use std::collections::BTreeMap;
    const ASSET: &str = "models/ruin.glb";
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for c in triangles.iter().flatten() {
        for k in 0..3 {
            lo[k] = lo[k].min(c[k]);
            hi[k] = hi[k].max(c[k]);
        }
    }
    world.set_model_bounds(BTreeMap::from([(
        ASSET.to_string(),
        ModelBounds { min: lo, max: hi },
    )]));
    world.set_model_meshes(BTreeMap::from([(
        ASSET.to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "ruin_collider".into(),
                material: None,
                mesh: TriMesh::new(
                    triangles.iter().flatten().copied().collect(),
                    (0..triangles.len() * 3).map(|i| i as u32).collect(),
                ),
            }],
            notes: Vec::new(),
        },
    )]));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Model(Model {
                collider: ModelCollider::Trimesh,
                solid: true,
                ..Model::of(ASSET)
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_trimesh_collider_is_a_panel_a_surface_and_a_block_to_the_mesh() {
    let (mut world, field) = flat(64.0);
    // A wall along x at z = 0 from x = -8 to 8, 3 m high (one quad, two triangles), a flat
    // deck 0.5 m up over x and z from 10 to 14 (two triangles), and a ramp rising from z =
    // -14 to z = -10 at x from -2 to 2 (two triangles).
    let quad = |a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]| vec![[a, b, c], [a, c, d]];
    let mut triangles = quad(
        [-8.0, 0.0, 0.0],
        [8.0, 0.0, 0.0],
        [8.0, 3.0, 0.0],
        [-8.0, 3.0, 0.0],
    );
    triangles.extend(quad(
        [10.0, 0.5, 10.0],
        [14.0, 0.5, 10.0],
        [14.0, 0.5, 14.0],
        [10.0, 0.5, 14.0],
    ));
    triangles.extend(quad(
        [-2.0, 0.0, -14.0],
        [2.0, 0.0, -14.0],
        [2.0, 2.0, -10.0],
        [-2.0, 2.0, -10.0],
    ));
    let id = mesh_model(&mut world, "Ruin", [0.0; 3], &triangles);
    let entity = world.entity(id).unwrap();
    let mut solids = Vec::new();
    solids_of(&world, entity, &mut solids);
    assert_eq!(solids.len(), 6, "{solids:?}");
    // The wall: two panels a wall's thickness wide, from the ground to its top.
    for s in solids.iter().take(2) {
        assert!(s.panel && !s.standable, "{s:?}");
        assert!(
            (s.bottom - 0.0).abs() < 1e-9 && (s.top - 3.0).abs() < 1e-9,
            "{s:?}"
        );
        let (lo, hi) = gamecraft_nav::solid_bounds(s);
        assert!(
            (lo[1] + 0.02).abs() < 1e-9 && (hi[1] - 0.02).abs() < 1e-9,
            "{lo:?} {hi:?}"
        );
    }
    // The deck: a surface to stand on at its height, a span two centimetres thick.
    for s in solids.iter().skip(2).take(2) {
        assert!(s.standable && !s.panel, "{s:?}");
        assert!(
            (s.bottom - 0.48).abs() < 1e-9 && (s.top - 0.5).abs() < 1e-9,
            "{s:?}"
        );
    }
    let (lo, hi) = gamecraft_nav::solid_bounds(solids.first().unwrap());
    assert!(
        (lo[0] + 8.0).abs() < 1e-9 && (hi[0] - 8.0).abs() < 1e-9,
        "{lo:?} {hi:?}"
    );
    // The ramp: a block over its shadow, as a tipped box is.
    for s in solids.iter().skip(4) {
        assert!(!s.standable && !s.panel, "{s:?}");
        assert!(
            (s.bottom - 0.0).abs() < 1e-9 && (s.top - 2.0).abs() < 1e-9,
            "{s:?}"
        );
    }
    // A way across the wall goes round its end; the mesh is cut where the wall stands.
    let agent = Agent::new();
    let mut set = build(&world, &field, DEFAULT_TILE_M, agent);
    let round = path(&mut set, agent, place(0.0, -4.0), place(0.0, 4.0));
    assert!(
        round.length_m > 17.0,
        "{} {:?}",
        round.length_m,
        corners(&round)
    );
    for p in corners(&round) {
        assert!(
            !(p[0].abs() < 7.5 && p[2].abs() < 0.5),
            "{p:?} through the wall"
        );
    }
    let along = path(&mut set, agent, place(3.0, -4.0), place(3.0, -1.0));
    assert!(along.length_m < 3.5, "{}", along.length_m);
}

/// A solid prism `outline`, `height_m` high, its base at `at`, turned by `yaw`; on the terrain
/// with `on_it`, with a body of 1 kg with `body`.
fn prism_(
    world: &mut World,
    outline: Vec<[f64; 2]>,
    height_m: f64,
    at: [f64; 3],
    yaw: f64,
    on_it: bool,
    body: bool,
) -> EntityId {
    let mut components = vec![Component::Shape(Shape {
        kind: ShapeKind::Prism,
        outline,
        height_m: Some(height_m),
        base: if on_it {
            gamecraft_world::prism::Base::Terrain
        } else {
            gamecraft_world::prism::Base::Flat
        },
        solid: true,
        ..Shape::default()
    })];
    if body {
        components.push(Component::Body(gamecraft_world::Body::of_mass(1.0)));
    }
    world
        .add_entity(EntityDraft {
            name: "prism".into(),
            position: at,
            rotation_y_deg: yaw,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

#[test]
fn a_rigid_prism_that_is_tilted_is_the_prism_around_its_turned_hull() {
    let (mut world, _field) = flat(64.0);
    // A 1 m square 4 m high, pitched 90 degrees: it lies along +Z from its base centre, half
    // a metre under the ground plane and half a metre over it.
    let id = prism_(
        &mut world,
        vec![[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]],
        4.0,
        [10.0, 0.0, 0.0],
        0.0,
        false,
        true,
    );
    world.entity_mut(id).unwrap().pitch_deg = 90.0;
    let entity = world.entity(id).unwrap();
    let mut solids = Vec::new();
    solids_of(&world, entity, &mut solids);
    assert_eq!(solids.len(), 1);
    let solid = solids.first().unwrap();
    assert!(!solid.standable, "nothing stands on a tumbled prism's top");
    assert!(
        (solid.bottom - -0.5).abs() < 1e-9 && (solid.top - 0.5).abs() < 1e-9,
        "{solid:?}"
    );
    let (lo, hi) = gamecraft_nav::solid_bounds(solid);
    assert!(
        (lo[0] - 9.5).abs() < 1e-9 && (hi[0] - 10.5).abs() < 1e-9,
        "{lo:?} {hi:?}"
    );
    assert!(
        (lo[1] - 0.0).abs() < 1e-9 && (hi[1] - 4.0).abs() < 1e-9,
        "{lo:?} {hi:?}"
    );
    // Upright, it is the prism of its outline as it always was.
    world.entity_mut(id).unwrap().pitch_deg = 0.0;
    let entity = world.entity(id).unwrap();
    let mut solids = Vec::new();
    solids_of(&world, entity, &mut solids);
    let solid = solids.first().unwrap();
    assert!(
        solid.standable && solid.bottom == 0.0 && solid.top == 4.0,
        "{solid:?}"
    );
}

/// A 12-degree slope rising along x over 64 m, cells of 1 m: the ground at x is `x * tan 12`.
fn slope() -> (World, HeightField) {
    let k = 0.21255656167002213_f64;
    let mut world = World::new("nav", 1);
    world.terrain = Some(Terrain::new(
        64.0,
        1.0,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: GridHeights::from(vec![-32.0 * k, 32.0 * k, -32.0 * k, 32.0 * k]),
        },
    ));
    let field = world.terrain.clone().unwrap().build().unwrap();
    (world, field)
}

#[test]
fn a_prism_on_the_terrain_reaches_down_to_the_ground_under_it() {
    let (mut world, field) = slope();
    let k = 0.21255656167002213_f64;
    // 4 m along x from world x = 3 to 7, its base at the ground of its high end: the low end
    // stands 0.85 m over the ground.
    let on = prism_(
        &mut world,
        vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
        3.0,
        [5.0, 7.0 * k, 0.0],
        0.0,
        true,
        false,
    );
    let off = prism_(
        &mut world,
        vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
        3.0,
        [-5.0, -3.0 * k, 0.0],
        0.0,
        false,
        false,
    );
    for (id, on_it) in [(on, true), (off, false)] {
        let entity = world.entity(id).unwrap();
        let base = entity.position[1];
        let mut solids = Vec::new();
        solids_on(&world, entity, Some(&field), &mut solids);
        let solid = solids.first().unwrap();
        // 0.85 m lower at x = 3 (4 m of 12-degree slope); on its base, not at all.
        // (The field resamples the plane: to a micrometre.)
        let low = if on_it { base - 4.0 * k } else { base };
        assert!((solid.bottom - low).abs() < 1e-6, "{solid:?}");
        assert!((solid.top - (base + 3.0)).abs() < 1e-9, "{solid:?}");
        assert!(solid.standable);
        // Without the ground it stands on its base, whatever its `base` says.
        let mut solids = Vec::new();
        solids_on(&world, entity, None, &mut solids);
        assert_eq!(solids.first().unwrap().bottom, base);
        let mut same = Vec::new();
        solids_of(&world, entity, &mut same);
        assert_eq!(solids, same);
    }
}
