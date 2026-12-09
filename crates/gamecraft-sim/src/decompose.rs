//! The convex parts of the collision meshes of a model asset for its models with the
//! `decomposed` collider: made once for an asset and a group of settings, from the triangles
//! the host handed over for the `trimesh` collider, through the physics adapter
//! ([`crate::physics::decompose`]).
//!
//! The parts are derived data (AGENTS.md, rule 2): the simulation makes them when a model of
//! the asset first takes the collider and hands them to the world
//! ([`gamecraft_world::World::set_model_decompositions`]); a document names only the
//! settings. A mesh that has no parts is said in a sentence that names it, and the model then
//! collides as the parts its other meshes have, or as its bounding box when there are none.

use crate::physics;
use gamecraft_world::{
    Decompose, MAX_MODEL_PARTS, ModelDecomposition, ModelHull, ModelHulls, ModelMesh,
};

/// The decomposition of the collision meshes `meshes` of an asset, made with `settings`:
/// every part of every mesh that has any, each with the name and the material of its mesh,
/// in the order of the meshes and, within a mesh, from its lowest corner; and why a mesh has
/// none.
pub(crate) fn decompose_meshes(meshes: &[ModelMesh], settings: Decompose) -> ModelDecomposition {
    let (resolution, max_parts) = settings.resolved();
    let mut hulls = Vec::new();
    let mut notes = Vec::new();
    let mut left_out = 0usize;
    for mesh in meshes {
        match physics::decompose(&mesh.mesh, settings) {
            Ok(parts) => {
                for hull in parts {
                    if hulls.len() < MAX_MODEL_PARTS {
                        hulls.push(ModelHull {
                            name: mesh.name.clone(),
                            material: mesh.material.clone(),
                            hull,
                        });
                    } else {
                        left_out += 1;
                    }
                }
            }
            Err(why) => notes.push(format!(
                "the mesh `{}` of its asset has no convex parts: {why}",
                mesh.name
            )),
        }
    }
    if left_out > 0 {
        notes.push(format!(
            "{left_out} convex parts more than the {MAX_MODEL_PARTS} a collider keeps; the parts at \
             the end are left out"
        ));
    }
    ModelDecomposition {
        resolution,
        max_parts,
        meshes: meshes.to_vec(),
        parts: ModelHulls { hulls, notes },
    }
}
