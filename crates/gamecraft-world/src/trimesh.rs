//! A triangle mesh as a model's `trimesh` collider meets the world: positions and three
//! indices per triangle ([`TriMesh`]), in the asset's own axes as the host measures it from
//! the file, and on the world axes as the simulation places it for an entity.
//!
//! What the host builds from a model's collision meshes for the `trimesh` collider
//! ([`crate::ModelCollider`]): derived data, rebuilt from the file whenever it is read and
//! never written into a document (AGENTS.md rule 2). A ruin, an arch, a cave mouth or an
//! L-shaped wall is met at its own triangles: by a character's circle, by a ray, by a
//! projectile and by a body that lands on it. A trimesh has no inside for a rigid body to
//! be, so it is a fixed collider only.
//!
//! **Never panics on what a file holds.** A mesh is used only when it is valid
//! ([`TriMesh::is_valid`]): every position finite, every triangle naming three vertices that
//! exist, and no more triangles than [`MAX_MESH_TRIANGLES`]; [`TriMesh::triangles`] gives a
//! triangle only when its three corners are there, whatever the mesh.

use crate::model::ModelBounds;
use gamecraft_math::Orientation;
use serde::{Deserialize, Serialize};

/// Most triangles one collision mesh has for the `trimesh` collider: what a character's
/// circle, a ray and a body test against in that mesh. A mesh with more is left out of the
/// collider, and the model collides as its box, said why.
pub const MAX_MESH_TRIANGLES: usize = 65_536;

/// Most triangles all the collision meshes of one asset have together for the `trimesh`
/// collider: beyond, the rest of its meshes are left out.
pub const MAX_MODEL_TRIANGLES: usize = 262_144;

/// A triangle mesh: vertex positions and three indices per triangle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TriMesh {
    /// Vertex positions, metres.
    pub positions: Vec<[f64; 3]>,
    /// Three indices per triangle.
    pub indices: Vec<u32>,
}

impl TriMesh {
    /// The mesh of `positions` joined by `indices`, three per triangle.
    pub fn new(positions: Vec<[f64; 3]>, indices: Vec<u32>) -> TriMesh {
        TriMesh { positions, indices }
    }

    /// How many triangles the mesh holds (a trailing index or two name none).
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// The corners of the vertex `index`, when it exists.
    fn point(&self, index: u32) -> Option<[f64; 3]> {
        self.positions.get(index as usize).copied()
    }

    /// Its triangles, each the three corners of one: only those whose corners all exist.
    pub fn triangles(&self) -> impl Iterator<Item = [[f64; 3]; 3]> + '_ {
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|[a, b, c]| Some([self.point(*a)?, self.point(*b)?, self.point(*c)?]))
    }

    /// Whether the mesh can be met: at least one triangle and no trailing index, no more
    /// triangles than [`MAX_MESH_TRIANGLES`], every position finite and every index naming a
    /// vertex that exists.
    pub fn is_valid(&self) -> bool {
        self.triangle_count() >= 1
            && self.indices.len().is_multiple_of(3)
            && self.triangle_count() <= MAX_MESH_TRIANGLES
            && self.positions.iter().flatten().all(|v| v.is_finite())
            && self
                .indices
                .iter()
                .all(|i| (*i as usize) < self.positions.len())
    }

    /// The smallest box around its positions, in its own axes.
    pub fn bounds(&self) -> Option<ModelBounds> {
        let first = *self.positions.first()?;
        let mut min = first;
        let mut max = first;
        for point in &self.positions {
            for k in 0..3 {
                if let (Some(low), Some(high), Some(&value)) =
                    (min.get_mut(k), max.get_mut(k), point.get(k))
                {
                    *low = low.min(value);
                    *high = high.max(value);
                }
            }
        }
        Some(ModelBounds { min, max })
    }

    /// The mesh with every position times `scale` along its own axes, then turned by `turn`
    /// about the origin and moved by `position`: the same mesh as another set of axes sees
    /// it. `None` when a position is not finite afterwards.
    pub fn placed(
        &self,
        scale: [f64; 3],
        turn: &Orientation,
        position: [f64; 3],
    ) -> Option<TriMesh> {
        let mut positions = Vec::with_capacity(self.positions.len());
        for point in &self.positions {
            let scaled = [
                point[0] * scale[0],
                point[1] * scale[1],
                point[2] * scale[2],
            ];
            let turned = turn.turn(scaled);
            let moved = [
                turned[0] + position[0],
                turned[1] + position[1],
                turned[2] + position[2],
            ];
            if moved.iter().any(|v| !v.is_finite()) {
                return None;
            }
            positions.push(moved);
        }
        Some(TriMesh {
            positions,
            indices: self.indices.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square 2 m by 2 m in the ground plane: four corners, two triangles.
    fn square() -> TriMesh {
        TriMesh::new(
            vec![
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 0.0, 2.0],
                [0.0, 0.0, 2.0],
            ],
            vec![0, 1, 2, 0, 2, 3],
        )
    }

    #[test]
    fn a_mesh_counts_and_gives_its_triangles() {
        let mesh = square();
        assert_eq!(mesh.triangle_count(), 2);
        let triangles: Vec<_> = mesh.triangles().collect();
        assert_eq!(triangles.len(), 2);
        assert_eq!(
            triangles[0],
            [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 0.0, 2.0]]
        );
        assert!(mesh.is_valid());
        let b = mesh.bounds().unwrap();
        assert_eq!(b.min, [0.0, 0.0, 0.0]);
        assert_eq!(b.max, [2.0, 0.0, 2.0]);
    }

    #[test]
    fn what_is_not_a_mesh_is_not_valid_and_gives_no_triangle() {
        assert!(!TriMesh::default().is_valid());
        // No triangle at all, a trailing index, a vertex that is not there, a number that is
        // not finite.
        let mut mesh = square();
        mesh.indices.push(1);
        assert!(!mesh.is_valid());
        assert_eq!(mesh.triangle_count(), 2);
        mesh.indices = vec![0, 1, 9];
        assert!(!mesh.is_valid());
        assert_eq!(mesh.triangles().next(), None);
        mesh.indices = vec![0, 1, 2];
        mesh.positions[1] = [f64::NAN, 0.0, 0.0];
        assert!(!mesh.is_valid());
        // More triangles than a collision mesh may hold.
        mesh.positions[1] = [2.0, 0.0, 0.0];
        mesh.indices = (0..MAX_MESH_TRIANGLES + 1)
            .flat_map(|_| [0, 1, 2])
            .collect();
        assert!(!mesh.is_valid());
        mesh.indices.truncate(3 * MAX_MESH_TRIANGLES);
        assert!(mesh.is_valid());
    }

    #[test]
    fn a_mesh_is_placed_scaled_and_turned_like_a_hull() {
        let mesh = square()
            .placed([2.0; 3], &Orientation::yaw(90.0), [10.0, 5.0, -3.0])
            .unwrap();
        let b = mesh.bounds().unwrap();
        // Turned a quarter round y, the square's x runs along -z and its z along +x; twice
        // as large, moved to the entity.
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-9);
        assert!(near(b.min, [10.0, 5.0, -7.0]), "{:?}", b.min);
        assert!(near(b.max, [14.0, 5.0, -3.0]), "{:?}", b.max);
        assert_eq!(mesh.indices, square().indices);
        // A scale that is not a number gives no mesh.
        assert!(
            square()
                .placed([f64::NAN; 3], &Orientation::default(), [0.0; 3])
                .is_none()
        );
    }
}
