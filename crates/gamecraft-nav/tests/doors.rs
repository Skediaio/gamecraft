//! Doors on the navigation mesh (`docs/design/navigation.md`, *Doors*): a door's panel,
//! thinner than a voxel, blocks the columns it crosses, so the only way through a doorway is
//! the door's link; a path takes that link when the door may be opened and goes round, or has
//! no way, when it may not.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_nav::path::{Found, PathResult, Place, TileSet, find_path_opening};
use gamecraft_nav::raster::TileInput;
use gamecraft_nav::tile::TileMesh;
use gamecraft_nav::{Agent, VOXEL_M, water_boxes};
use gamecraft_world::{
    Component, Door, EntityDraft, EntityId, HeightField, LinkKind, Shape, ShapeKind, Terrain,
    TerrainSource, World,
};

/// A flat world of `size_m` with its height field.
fn flat(size_m: f64) -> (World, HeightField) {
    let mut world = World::new("doors", 5);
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
fn box_(world: &mut World, name: &str, x: f64, y: f64, z: f64, size: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: [x, y, z],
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

/// A door named `name`: a panel 0.9 m wide, 2 m high and 4 cm thick, standing across x at
/// (`x`, `z`).
fn door(world: &mut World, name: &str, x: f64, z: f64, door: Door) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: [x, 0.0, z],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [0.9, 2.0, 0.04],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Door(door),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Every tile of 8 m of the terrain of `world` for `agent`, as a search reads, with `doors`
/// placed as links.
fn built(world: &World, field: &HeightField, agent: Agent, doors: &[EntityId]) -> TileSet {
    let key = agent.key().unwrap();
    let n = (8.0 / VOXEL_M).round() as u32;
    let candidates = world.entities().map(|e| e.id).collect::<Vec<_>>();
    let water = water_boxes(&gamecraft_world::water_areas(world));
    let half = (world.terrain.as_ref().unwrap().size_m / 2.0 / 8.0).ceil() as i64;
    let mut set = TileSet::new(8.0);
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
                links: &candidates,
                doors,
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

/// The path from `from` to `to` through the doors `opens` lets it open, or why there is none.
fn search(
    set: &mut TileSet,
    agent: Agent,
    from: Place,
    to: Place,
    opens: bool,
) -> Result<Found, String> {
    let key = agent.key().unwrap();
    match find_path_opening(set, key, from, to, 1.0, &|_| opens) {
        PathResult::Found(found) => Ok(found),
        PathResult::NotFound(miss) => Err(miss.reason),
    }
}

/// A wall across a world of 40 m with a doorway 0.9 m wide at the origin: two pieces 0.3 m
/// thick, and the door in the gap.
fn walled(component: Door) -> (World, HeightField, EntityId) {
    let (mut world, field) = flat(40.0);
    box_(&mut world, "WallL", -10.225, 0.0, 0.0, [19.55, 3.0, 0.3]);
    box_(&mut world, "WallR", 10.225, 0.0, 0.0, [19.55, 3.0, 0.3]);
    let id = door(&mut world, "Door", 0.0, 0.0, component);
    (world, field, id)
}

#[test]
fn a_door_panel_thinner_than_a_voxel_blocks_the_columns_it_crosses() {
    let (world, field, id) = walled(Door::new());
    // Without its link the panel is a barrier: no column's centre lies in 4 cm, and a way
    // would be planned straight through it.
    let mut set = built(&world, &field, Agent::new(), &[]);
    let why = search(
        &mut set,
        Agent::new(),
        place(0.0, 1.5),
        place(0.0, -1.5),
        true,
    )
    .err()
    .unwrap_or_default();
    assert!(
        !why.is_empty(),
        "a way was planned through the closed panel"
    );
    // With its link, the way is the door's.
    let mut set = built(&world, &field, Agent::new(), &[id]);
    let found = search(
        &mut set,
        Agent::new(),
        place(0.0, 1.5),
        place(0.0, -1.5),
        true,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(found.links.len(), 1, "{found:?}");
    assert_eq!(found.links[0].kind, LinkKind::Door);
    assert_eq!(found.links[0].entity, Some(id));
    assert!(found.length_m < 4.0, "{found:?}");
    // The link starts before the panel and lands behind it.
    let [before, behind] = [found.links[0].from.metres(), found.links[0].to.metres()];
    assert!(before[2] > 0.25 && before[2] < 1.5, "{before:?}");
    assert!(behind[2] < -0.25 && behind[2] > -1.5, "{behind:?}");
    // The door may not be opened: there is no way, as the wall spans the world.
    let mut set = built(&world, &field, Agent::new(), &[id]);
    assert!(
        search(
            &mut set,
            Agent::new(),
            place(0.0, 1.5),
            place(0.0, -1.5),
            false,
        )
        .is_err()
    );
}

#[test]
fn a_door_nobody_opens_is_planned_round_when_there_is_a_way() {
    // A wall of 8 m with the door in its middle: round it is longer than through it.
    let (mut world, field) = flat(40.0);
    box_(&mut world, "WallL", -2.225, 0.0, 0.0, [3.55, 3.0, 0.3]);
    box_(&mut world, "WallR", 2.225, 0.0, 0.0, [3.55, 3.0, 0.3]);
    let id = door(&mut world, "Door", 0.0, 0.0, Door::new());
    let mut set = built(&world, &field, Agent::new(), &[id]);
    // Asked east of the tile's border, where the link starts: from the border itself the
    // way is costed through the middles of the borders crossed, and the link's looks longer
    // than the way round.
    let round = search(
        &mut set,
        Agent::new(),
        place(0.5, 1.5),
        place(0.5, -1.5),
        false,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(round.links.is_empty(), "{round:?}");
    assert!(round.length_m > 8.0, "{round:?}");
    let through = search(
        &mut set,
        Agent::new(),
        place(0.5, 1.5),
        place(0.5, -1.5),
        true,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(through.links.len(), 1, "{through:?}");
    assert!(through.length_m < 4.0, "{through:?}");
    // Each direction is placed by the tile its start lies in: one link in the tile before
    // the door, one in the tile behind it.
    assert_eq!(set.meshes.get(&[0, 0]).unwrap().link_counts()[3], 1);
    assert_eq!(set.meshes.get(&[0, -1]).unwrap().link_counts()[3], 1);
    // And the way back is through it too.
    let back = search(
        &mut set,
        Agent::new(),
        place(0.5, -1.5),
        place(0.5, 1.5),
        true,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back.links.len(), 1, "{back:?}");
    assert_eq!(back.links[0].entity, Some(id));
    assert!(back.length_m < 4.0, "{back:?}");
}

/// The tiles `[0, -1]` and `[0, 0]` of a 64 m world of 32 m tiles, with every door on them.
fn tiles_of(world: &World, field: &HeightField) -> TileSet {
    let key = Agent::new().key().unwrap();
    let n = (32.0 / VOXEL_M).round() as u32;
    let candidates = world.entities().map(|e| e.id).collect::<Vec<_>>();
    let water = water_boxes(&gamecraft_world::water_areas(world));
    let doors: Vec<EntityId> = world
        .entities()
        .filter(|e| e.door().is_some())
        .map(|e| e.id)
        .collect();
    let mut set = TileSet::new(32.0);
    for tz in -1..1 {
        let mesh = TileMesh::build(&TileInput {
            tile: [0, tz],
            n,
            key,
            world,
            heights: Some(field),
            candidates: &candidates,
            water: &water,
            links: &candidates,
            doors: &doors,
        })
        .unwrap();
        set.meshes.insert([0, tz], mesh);
    }
    set
}

/// A wall across a world of 64 m with two doorways 0.9 m wide, 8 m apart and both east of
/// the border of the tiles, each with a door nobody has to open: one polygon on each side of
/// the wall, joined by two links.
#[test]
fn of_two_doors_in_one_wall_the_nearer_is_taken() {
    let (mut world, field) = flat(64.0);
    box_(&mut world, "WallA", -13.225, 0.0, 0.0, [37.55, 3.0, 0.3]);
    box_(&mut world, "WallB", 10.0, 0.0, 0.0, [7.1, 3.0, 0.3]);
    box_(&mut world, "WallC", 23.225, 0.0, 0.0, [17.55, 3.0, 0.3]);
    let west = door(&mut world, "West", 6.0, 0.0, Door::new());
    let east = door(&mut world, "East", 14.0, 0.0, Door::new());
    let mut set = tiles_of(&world, &field);
    // The links are as long as each other and land in the same polygon: the walk to the one
    // that is not 8 m off decides.
    let out = search(
        &mut set,
        Agent::new(),
        place(14.0, 1.5),
        place(14.0, -3.0),
        true,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out.links.len(), 1, "{out:?}");
    assert_eq!(out.links[0].entity, Some(east));
    assert!(out.length_m < 5.0, "{out:?}");
    let back = search(
        &mut set,
        Agent::new(),
        place(6.0, -1.5),
        place(6.0, 3.0),
        true,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back.links.len(), 1, "{back:?}");
    assert_eq!(back.links[0].entity, Some(west));
    assert!(back.length_m < 5.0, "{back:?}");
}
