//! A ray beside a triangle mesh of 65,000 triangles looks at the triangles it leads through
//! and not at every one of the mesh.
//!
//! Every ray that met a `trimesh` collider placed the mesh again from the document and tested
//! every triangle: a round's ray on each of its eight substeps a tick, a line of sight, a
//! sound's way. What a ray looked at is counted (`gamecraft_sim::ray_meshes_placed`), and
//! this test holds the simulation to a count and not a time:
//!
//! - the tick a round flies beside two great walls tests a counted few triangles and places
//!   no mesh ([`a_round_beside_a_great_wall_looks_at_a_few_triangles`]).

use gamecraft_sim::Sim;
use gamecraft_sim::{ray_mesh_triangles_tested, ray_meshes_placed};

use crate::common;

/// Most triangles the rays of the tick a round flies beside two great walls may test. Before
/// 2026-12-27 every ray tested every triangle of every great mesh near it: 65,522 for the
/// one cast of this tick, eight casts of as many for a round that flew a whole tick along a
/// wall.
pub const RAY_MESH_LOOKED_A_ROUND_MAX: u64 = 256;

/// One round beside two great walls, in the tick it flies: the rays test at most
/// [`RAY_MESH_LOOKED_A_ROUND_MAX`] triangles and place no mesh.
#[test]
fn a_round_beside_a_great_wall_looks_at_a_few_triangles() {
    let (mut world, men) = common::corridors(1, 1);
    world.seed = 7;
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let (man, gun) = men[0];
    let (placed_before, tested_before) = (ray_meshes_placed(), ray_mesh_triangles_tested());
    let yaw_deg = sim.world().entity(man).map_or(0.0, |e| e.rotation_y_deg);
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
    sim.step(1);
    assert!(sim.fallen(man).is_some(), "the man went down");
    let placed = ray_meshes_placed() - placed_before;
    let tested = ray_mesh_triangles_tested() - tested_before;
    println!(
        "one round beside two great walls, the tick it flies: {placed} meshes placed again, \
         {tested} triangles tested"
    );
    assert!(
        tested <= RAY_MESH_LOOKED_A_ROUND_MAX,
        "the rays of the tick tested {tested} triangles of meshes, at most \
         {RAY_MESH_LOOKED_A_ROUND_MAX}"
    );
    assert_eq!(
        placed, 0,
        "a ray beside a model that stands still places no mesh"
    );
}
