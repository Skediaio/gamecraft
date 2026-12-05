//! Off-mesh links on the navigation mesh (`docs/design/navigation.md`, *Off-mesh links*): the
//! jumps down the raster finds at ledges, the ladders and vaults `nav_link` components place,
//! what the search does with them, and what it refuses.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_nav::path::{Found, PathResult, Place, TileSet, find_path};
use gamecraft_nav::raster::TileInput;
use gamecraft_nav::tile::TileMesh;
use gamecraft_nav::{Agent, Can, VOXEL_M, water_boxes};
use gamecraft_world::{
    Component, EntityDraft, EntityId, HeightField, LinkKind, NavLink, Shape, ShapeKind, Terrain,
    TerrainSource, World,
};

/// A flat world of `size_m` with its height field.
fn flat(size_m: f64) -> (World, HeightField) {
    let mut world = World::new("links", 1);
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

/// A `nav_link` of `kind` from `from` to `to`, on an entity at the origin.
fn link(world: &mut World, name: &str, kind: LinkKind, from: [f64; 3], to: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            components: vec![Component::NavLink(NavLink::between(kind, from, to))],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Every tile of 8 m of the terrain of `world` for `agent`, as a search reads.
fn build(world: &World, field: &HeightField, agent: Agent) -> TileSet {
    built(world, field, agent, 8.0)
}

/// Every tile of `tile_m` of the terrain of `world` for `agent`, as a search reads.
fn built(world: &World, field: &HeightField, agent: Agent, tile_m: f64) -> TileSet {
    let key = agent.key().unwrap();
    let n = (tile_m / VOXEL_M).round() as u32;
    let candidates = world.entities().map(|e| e.id).collect::<Vec<_>>();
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
                links: &candidates,
                doors: &[],
            })
            .unwrap();
            set.meshes.insert([tx, tz], mesh);
        }
    }
    set
}

fn place(x: f64, y: f64, z: f64) -> Place {
    Place {
        x: gamecraft_nav::to_fixed(x).unwrap(),
        z: gamecraft_nav::to_fixed(z).unwrap(),
        near_h: Some(gamecraft_nav::quantise_mm(y).unwrap()),
    }
}

fn path(set: &mut TileSet, agent: Agent, from: Place, to: Place) -> Found {
    let key = agent.key().unwrap();
    match find_path(set, key, from, to, 1.0) {
        PathResult::Found(found) => found,
        PathResult::NotFound(miss) => panic!("no path: {}", miss.reason),
    }
}

fn no_path(set: &mut TileSet, agent: Agent, from: Place, to: Place) -> String {
    let key = agent.key().unwrap();
    match find_path(set, key, from, to, 1.0) {
        PathResult::Found(found) => panic!("a path: {:?}", found.points),
        PathResult::NotFound(miss) => miss.reason,
    }
}

/// The corners of a path in metres.
fn corners(found: &Found) -> Vec<[f64; 3]> {
    found.points.iter().map(|p| p.metres()).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// An agent that walks and crosses `can`, and jumps down at most `drop` metres.
fn agent(can: Can, drop: f64) -> Agent {
    Agent {
        can,
        max_drop_m: drop,
        ..Agent::new()
    }
}

/// The world of the ledge: a platform 1.5 m high, 4 by 5 m, on flat ground, centred at
/// (0, 5.5); its top at 1.5 m, its sides too high to step down for an agent that drops less.
fn ledge() -> (World, HeightField) {
    let (mut world, field) = flat(40.0);
    box_(&mut world, "Platform", 0.0, 0.0, 5.5, [4.0, 1.5, 5.0]);
    (world, field)
}

#[test]
fn a_ledge_gives_a_jump_down_that_an_agent_takes_or_does_not() {
    let (world, field) = ledge();
    // The default character drops at most 2 m: the platform's edge is a link down.
    let set = build(&world, &field, Agent::new());
    let tile = set.meshes.get(&[0, 0]).unwrap();
    let drops: Vec<_> = tile
        .offmesh
        .iter()
        .filter(|l| l.kind == LinkKind::Drop)
        .collect();
    assert!(!drops.is_empty(), "no drop found at the ledge");
    assert_eq!(tile.rejected.len(), 0);
    for l in &drops {
        // From the top (1.5 m) to the ground, one way, found by the raster: no entity.
        assert_eq!(l.entity, None);
        assert!((l.p.h - 1500).abs() <= 25, "{}", l.p.h);
        assert!(l.q.h.abs() <= 25, "{}", l.q.h);
        // The landing is beyond the platform's side (x in [-2, 2], z in [3, 8]), on the
        // ground beside it; it is a cell of this tile when it lies in it (the tile is the
        // square from 0 to 8 m), else it is found in the tile beside it on the way.
        let (p, q) = (l.p.metres(), l.q.metres());
        let inside = (0.0..8.0).contains(&q[0]) && (0.0..8.0).contains(&q[2]);
        assert_eq!(l.to.is_some(), inside, "{q:?}");
        assert!(
            p[0] >= -2.0 && p[0] <= 2.0 && p[2] >= 3.0 && p[2] <= 8.0,
            "{p:?}"
        );
        assert!(
            q[0] < -2.0 || q[0] > 2.0 || q[2] < 3.0 || q[2] > 8.0,
            "{q:?}"
        );
    }
    // Some land on this tile (the east and north sides), some in the tiles beside it.
    assert!(drops.iter().any(|l| l.to.is_some()) && drops.iter().any(|l| l.to.is_none()));
    assert_eq!(tile.link_counts()[0], drops.len());
    let mut set = build(&world, &field, Agent::new());
    let down = path(
        &mut set,
        Agent::new(),
        place(0.0, 1.5, 5.5),
        place(0.0, 0.0, -4.0),
    );
    let pts = corners(&down);
    assert_eq!(down.links.len(), 1, "{pts:?}");
    let link = &down.links[0];
    assert_eq!(link.kind, LinkKind::Drop);
    assert_eq!(link.entity, None);
    // Both points of the link are corners, one after the other: the start on the platform,
    // the landing on the ground, and the path goes on from there.
    let (a, b) = (pts[link.at], pts[link.at + 1]);
    assert!(near(a[1], 1.5) && near(b[1], 0.0), "{a:?} {b:?}");
    assert!(
        a[0] >= -2.0 && a[0] <= 2.0 && a[2] >= 3.0 && a[2] <= 8.0,
        "{a:?}"
    );
    assert!(
        b[0] < -2.0 || b[0] > 2.0 || b[2] < 3.0 || b[2] > 8.0,
        "{b:?}"
    );
    assert!(pts.last().unwrap()[1] == 0.0);
    // A short way: off the platform and on, not round anything.
    assert!(down.length_m < 13.0, "{}", down.length_m);
    // The same with 16 m tiles: the north side of the platform lies well inside the tile.
    let mut set = built(&world, &field, Agent::new(), 16.0);
    let north = path(
        &mut set,
        Agent::new(),
        place(0.0, 1.5, 5.5),
        place(0.0, 0.0, -4.0),
    );
    assert_eq!(north.links.len(), 1, "{:?}", corners(&north));
    let pts = corners(&north);
    let l = &north.links[0];
    assert!(
        pts[l.at][2] < 4.0 && pts[l.at + 1][2] < 3.0,
        "off the north side: {pts:?}"
    );
    assert!(north.length_m < 13.0, "{}", north.length_m);
    // Every side of the platform is a ledge: over its tiles, jumps go off north, south,
    // east and west (the west half of the top is the tile [-1, 0]'s).
    let mut sides = std::collections::BTreeSet::new();
    let drops: Vec<_> = set
        .meshes
        .values()
        .flat_map(|m| m.offmesh.iter().filter(|l| l.kind == LinkKind::Drop))
        .collect();
    for l in drops {
        let (p, q) = (l.p.metres(), l.q.metres());
        let (dx, dz) = (q[0] - p[0], q[2] - p[2]);
        sides.insert(if dx.abs() > dz.abs() {
            if dx > 0.0 { "east" } else { "west" }
        } else if dz > 0.0 {
            "south"
        } else {
            "north"
        });
    }
    assert_eq!(
        sides.into_iter().collect::<Vec<_>>(),
        vec!["east", "north", "south", "west"]
    );

    // An agent that drops at most 1 m does not take the 1.5 m ledge: no way off the platform.
    let short = agent(Can::DROP, 1.0);
    let mut set = build(&world, &field, short);
    assert!(set.meshes.get(&[0, 0]).unwrap().offmesh.is_empty());
    let why = no_path(&mut set, short, place(0.0, 1.5, 5.5), place(0.0, 0.0, -4.0));
    assert!(!why.is_empty(), "{why}");
    // On the platform itself it still walks.
    let _ = path(&mut set, short, place(0.0, 1.5, 4.0), place(0.0, 1.5, 7.0));
}

#[test]
fn a_ladder_link_is_placed_where_it_starts_and_lands_and_is_climbed_both_ways() {
    let (mut world, field) = ledge();
    // A ladder from the ground east of the platform (its side at x = 2) onto its top.
    link(
        &mut world,
        "Ladder",
        LinkKind::Ladder,
        [2.5, 0.0, 5.5],
        [1.0, 1.5, 5.5],
    );
    let climber = agent(Can::NONE.with(LinkKind::Ladder, true), 0.5);
    let mut set = build(&world, &field, climber);
    let tile = set.meshes.get(&[0, 0]).unwrap();
    let ladders: Vec<_> = tile
        .offmesh
        .iter()
        .filter(|l| l.kind == LinkKind::Ladder)
        .collect();
    // Both ways: up and down.
    assert_eq!(ladders.len(), 2, "{:?}", tile.offmesh);
    assert!(
        ladders
            .iter()
            .all(|l| l.entity.is_some() && l.to.is_some() && tile.rejected.is_empty())
    );
    assert_eq!(tile.link_counts(), [0, 2, 0, 0]);

    // Up: from the ground east to the top, the ladder is taken (the sides are too high to
    // climb, and too high to drop for this agent).
    let up = path(
        &mut set,
        climber,
        place(6.0, 0.0, 5.5),
        place(0.0, 1.5, 6.5),
    );
    assert_eq!(up.links.len(), 1, "{:?}", corners(&up));
    assert_eq!(up.links[0].kind, LinkKind::Ladder);
    let pts = corners(&up);
    let l = &up.links[0];
    assert!(
        (pts[l.at][0] - 2.5).abs() <= 0.126 && pts[l.at][1] == 0.0,
        "{:?}",
        pts[l.at]
    );
    assert!((pts[l.at + 1][0] - 1.0).abs() <= 0.126 && near(pts[l.at + 1][1], 1.5));

    // Down: from the top to the ground west (no drop for this agent): the ladder back.
    let down = path(
        &mut set,
        climber,
        place(0.0, 1.5, 5.5),
        place(-6.0, 0.0, 5.5),
    );
    assert_eq!(down.links.len(), 1, "{:?}", corners(&down));
    assert_eq!(down.links[0].kind, LinkKind::Ladder);

    // A character that cannot climb does not take it: no way off the platform for this one,
    // though the ladders are on its tile all the same (placed for every agent).
    let walker = agent(Can::NONE, 0.5);
    let mut set = build(&world, &field, walker);
    assert!(
        set.meshes
            .get(&[0, 0])
            .unwrap()
            .offmesh
            .iter()
            .all(|l| l.kind == LinkKind::Ladder)
    );
    no_path(
        &mut set,
        walker,
        place(0.0, 1.5, 5.5),
        place(-6.0, 0.0, 5.5),
    );
    // The default character drops off the platform rather than climb: its tile has the
    // drops at the ledge (and the ladders too, placed for every agent: the search decides).
    let mut set = build(&world, &field, Agent::new());
    let tile = set.meshes.get(&[0, 0]).unwrap();
    assert!(tile.offmesh.iter().any(|l| l.kind == LinkKind::Drop));
    let off = path(
        &mut set,
        Agent::new(),
        place(0.0, 1.5, 5.5),
        place(-6.0, 0.0, 5.5),
    );
    assert_eq!(off.links.len(), 1);
    assert_eq!(off.links[0].kind, LinkKind::Drop);
}

#[test]
fn a_link_that_cannot_be_placed_is_rejected_with_its_reason() {
    let (mut world, field) = flat(40.0);
    // A start in the air, 3 m up, far from any walkable ground at that height.
    link(
        &mut world,
        "Floating",
        LinkKind::Vault,
        [-20.0, 3.0, 0.0],
        [20.0, 0.0, 0.0],
    );
    // A vault over a wall that is not there is placed all the same: the mesh places points,
    // the simulation finds the obstacle (or not: the walk is blocked then).
    link(
        &mut world,
        "OverNothing",
        LinkKind::Vault,
        [1.0, 0.0, 2.0],
        [3.0, 0.0, 2.0],
    );
    let vaulter = agent(Can::NONE.with(LinkKind::Vault, true), 0.5);
    let set = build(&world, &field, vaulter);
    let tile = set.meshes.get(&[0, 0]).unwrap();
    assert_eq!(tile.offmesh.len(), 2, "over nothing, both ways");
    assert!(tile.offmesh.iter().all(|l| l.kind == LinkKind::Vault));
    // The floating one: its start is 3 m above the ground, which is within 1 m sideways but
    // not within 1 m of its height: rejected, with the reason. Its other direction starts on
    // the ground (placed there, to land in this tile: dead on the way, as the search finds).
    let tile = set.meshes.get(&[-3, 0]).unwrap();
    assert_eq!(tile.rejected.len(), 1, "{:?}", tile.rejected);
    assert!(
        tile.rejected
            .iter()
            .all(|r| r.reason.contains("its start") && r.reason.contains("not on walkable ground"))
    );
    assert!(tile.offmesh.is_empty());
    assert_eq!(set.meshes.get(&[2, 0]).unwrap().offmesh.len(), 1);
}

#[test]
fn a_vault_over_a_wall_is_taken_by_an_agent_that_can_vault() {
    let (mut world, field) = flat(40.0);
    box_(&mut world, "Wall", 0.0, 0.0, 0.0, [0.5, 1.2, 6.0]);
    link(
        &mut world,
        "Vault",
        LinkKind::Vault,
        [-1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
    );
    let vaulter = agent(Can::NONE.with(LinkKind::Vault, true), 0.01);
    let mut set = build(&world, &field, vaulter);
    let over = path(
        &mut set,
        vaulter,
        place(-4.0, 0.0, 0.0),
        place(4.0, 0.0, 0.0),
    );
    assert_eq!(over.links.len(), 1, "{:?}", corners(&over));
    assert_eq!(over.links[0].kind, LinkKind::Vault);
    assert!(
        over.length_m < 11.0,
        "{} {:?}",
        over.length_m,
        corners(&over)
    );
    // One way only, as declared? both_ways defaults to true: the way back vaults too.
    let back = path(
        &mut set,
        vaulter,
        place(4.0, 0.0, 0.0),
        place(-4.0, 0.0, 0.0),
    );
    assert_eq!(back.links.len(), 1);

    // A character that cannot vault goes round the wall.
    let walker = agent(Can::NONE, 0.01);
    let mut set = build(&world, &field, walker);
    let round = path(
        &mut set,
        walker,
        place(-4.0, 0.0, 0.0),
        place(4.0, 0.0, 0.0),
    );
    assert!(round.links.is_empty());
    assert!(
        round.length_m > over.length_m + 2.0,
        "{} {}",
        round.length_m,
        over.length_m
    );
}

#[test]
fn a_link_over_a_tile_border_lands_in_the_tile_of_its_end() {
    let (mut world, field) = flat(40.0);
    // A platform on the second tile east (x from 8 to 12), 1.5 m high.
    box_(&mut world, "Platform", 10.0, 0.0, 0.0, [4.0, 1.5, 4.0]);
    link(
        &mut world,
        "Ladder",
        LinkKind::Ladder,
        [7.5, 0.0, 0.0],
        [9.0, 1.5, 0.0],
    );
    let climber = agent(Can::NONE.with(LinkKind::Ladder, true), 0.5);
    let mut set = build(&world, &field, climber);
    // The link is placed on the tile of its start [0, 0], and its landing lies in [1, 0]
    // (not a rectangle of the start tile: found there on the way). The way back is placed
    // on [1, 0] and lands in [0, 0].
    let start = set.meshes.get(&[0, 0]).unwrap();
    assert_eq!(start.offmesh.len(), 1, "{:?}", start.offmesh);
    assert!(start.offmesh[0].to.is_none());
    let top = set.meshes.get(&[1, 0]).unwrap();
    assert_eq!(top.offmesh.len(), 1, "{:?}", top.offmesh);
    assert!(top.offmesh[0].to.is_none());
    assert!(start.rejected.is_empty() && top.rejected.is_empty());
    let up = path(
        &mut set,
        climber,
        place(4.0, 0.0, 0.0),
        place(11.0, 1.5, 0.0),
    );
    assert_eq!(up.links.len(), 1, "{:?}", corners(&up));
    let pts = corners(&up);
    assert!(near(pts[up.links[0].at + 1][1], 1.5));
    // The bytes of both tiles carry what they need: built twice, the same.
    let mut again = build(&world, &field, climber);
    for tile in [[0, 0], [1, 0]] {
        let (a, b) = (
            set.meshes.get(&tile).unwrap(),
            again.meshes.get_mut(&tile).unwrap(),
        );
        assert_eq!(a.hash(), b.hash());
    }
}

#[test]
fn a_link_whose_end_is_not_on_the_ground_is_rejected() {
    let (mut world, field) = flat(40.0);
    // A ladder onto a platform that is not there: its end is 5 m up over flat ground (both
    // points in the first tile).
    link(
        &mut world,
        "Ladder",
        LinkKind::Ladder,
        [1.0, 0.0, 2.0],
        [3.0, 5.0, 2.0],
    );
    let climber = agent(Can::NONE.with(LinkKind::Ladder, true), 0.01);
    let set = build(&world, &field, climber);
    // Neither direction places: one's start is the other's end.
    let tile = set.meshes.get(&[0, 0]).unwrap();
    assert_eq!(tile.rejected.len(), 2, "{:?}", tile.rejected);
    let starts = tile
        .rejected
        .iter()
        .filter(|r| r.reason.contains("its start"))
        .count();
    let ends = tile
        .rejected
        .iter()
        .filter(|r| r.reason.contains("its end"))
        .count();
    assert_eq!((starts, ends), (1, 1), "{:?}", tile.rejected);
    assert!(tile.offmesh.is_empty());
    assert_eq!(tile.link_counts(), [0, 0, 0, 0]);
}
