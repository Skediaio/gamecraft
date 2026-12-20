//! The terrain collider of a change of the ground, counted (AGENTS.md rule 18): on a 400 x 400 m
//! site at 2 m cells, Spoilbank's size, the collider is made again from every sample for a dig
//! of radius 2 m. The library's height field cannot be changed in place and its internal edges
//! are fixed within one shape only, so a collider per tile is open (`docs/design/soil.md`,
//! *What is not here yet*); this count is what that item has to bring down.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::Sim;
use gamecraft_world::{
    Amount, Body, Component, EntityDraft, Footprint, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};

/// The samples of a side of the site: 400 m at 2 m cells.
const SAMPLES: u64 = 201;

fn site() -> World {
    let mut world = World::new("site", 1);
    world.terrain = Some(Terrain::new(
        400.0,
        2.0,
        TerrainSource::Flat { height_m: 0.0 },
    ));
    world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [30.0, 0.5, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.0; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

#[test]
fn a_dig_on_a_400_m_site_makes_the_collider_from_every_sample_again() {
    let mut world = site();
    let mut sim = Sim::new(world.clone()).unwrap();
    // The crate made the collider of the whole field.
    assert_eq!(sim.terrain_samples_built(), SAMPLES * SAMPLES);
    let taken = world
        .soil_take(
            &Footprint::Disc {
                center: [0.0, 0.0],
                radius_m: 2.0,
                falloff: 0.0,
            },
            Amount::Depth(1.0),
            None,
        )
        .unwrap();
    assert_eq!(
        taken.samples, 5,
        "a disc of 2 m at 2 m cells: the centre and its four neighbours"
    );
    // What the simulation does at the take-over: the height field rebuilt in the tiles over
    // the five samples, one of the four the site has (`Ground::tiles`).
    let after = world;
    let ground = after
        .rebuild_ground(sim.world(), &sim.ground().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        ground.tiles.len(),
        1,
        "the tile over the bite, and no other"
    );
    let tile_samples = 129 * 129;
    sim.replace_world(after).unwrap();
    let again = sim.terrain_samples_built() - SAMPLES * SAMPLES;
    println!(
        "a dig of radius 2 m on a 400 m site: {tile_samples} height samples of the field rebuilt \
         in 1 tile, {again} samples of the collider"
    );
    assert_eq!(
        again,
        SAMPLES * SAMPLES,
        "the collider is made again from every sample: per tile is open"
    );
    // A change that does not move the ground makes no collider.
    sim.replace_world(sim.world().clone()).unwrap();
    assert_eq!(sim.terrain_samples_built(), 2 * SAMPLES * SAMPLES);
}
