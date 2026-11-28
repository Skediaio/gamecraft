//! The scene of the physics spike (`spikes/physics/src/scene.rs`, `docs/design/physics.md`),
//! as the physics scenario of `gamecraft-wasmcheck` builds it: pure data in f64.
//!
//! Built with sums, products and square roots only, never with a sine or a cosine, so the
//! input is the same bits on every target: a difference between two runs then says something
//! about the solver, not about the scene. The numbers are the spike's, unchanged, so the
//! scenario repeats its run (its checkpoint hashes are in the spike's logs of 2026-11-28).

/// The seed of the scene.
const SEED: u64 = 0x6a09_e667_f3bc_c909;
/// The ground is a square of this half-width, in cells of [`GROUND_CELL_M`].
const GROUND_HALF_M: f64 = 64.0;
/// One ground cell: two triangles.
const GROUND_CELL_M: f64 = 2.0;
/// The lattice of the value noise under the ground.
const LATTICE_M: f64 = 8.0;
/// The ground rises and falls by this many metres.
const AMPLITUDE_M: f64 = 1.2;
/// Boxes fall in columns this far apart.
const SPACING_M: f64 = 1.7;
/// Layers of boxes; at least 1000 bodies fall in five, fewer in two.
const LAYERS: u32 = 2;
/// `cos(15 degrees)`, the nearest f64: with the square root of `1 - cos^2` it turns a slab by
/// 30 degrees without a sine.
const COS_15_DEG: f64 = 0.965_925_826_289_068_3;

/// A triangle mesh: positions and triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    /// The vertices, metres.
    pub vertices: Vec<[f64; 3]>,
    /// The triangles, counter-clockwise seen from above.
    pub triangles: Vec<[u32; 3]>,
}

/// A static box: a slab on edge or a block.
#[derive(Clone, Debug, PartialEq)]
pub struct Obstacle {
    /// The centre.
    pub position: [f64; 3],
    /// The half extents.
    pub half: [f64; 3],
    /// The unit rotation, `(x, y, z, w)`.
    pub rotation: [f64; 4],
    /// Coulomb friction.
    pub friction: f64,
}

/// A dynamic box.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxSpec {
    /// The centre.
    pub position: [f64; 3],
    /// The half extents.
    pub half: [f64; 3],
    /// The unit rotation, `(x, y, z, w)`.
    pub rotation: [f64; 4],
    /// The linear velocity, metres per second.
    pub linvel: [f64; 3],
    /// The angular velocity, radians per second.
    pub angvel: [f64; 3],
    /// Coulomb friction.
    pub friction: f64,
    /// Restitution.
    pub restitution: f64,
}

/// The scene: a bumpy ground, two obstacles, boxes in columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// The ground.
    pub ground: Mesh,
    /// A slab tilted by 30 degrees and a block.
    pub obstacles: Vec<Obstacle>,
    /// The dynamic boxes, in the order they are created.
    pub boxes: Vec<BoxSpec>,
}

/// splitmix64: integer arithmetic only, so the scene is the same bits everywhere.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[0, 1)`: 53 bits of the next word over 2^53.
    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    fn between(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

/// One lattice value of the ground's value noise, in `[-1, 1)`.
fn lattice_height(i: i64, j: i64) -> f64 {
    let mixed = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as u64)
            .wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
            .rotate_left(23);
    (mixed >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0) * 2.0 - 1.0
}

/// The smooth step, `t^2 (3 - 2 t)`.
fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

/// The height of the ground at `x`, `z`: value noise over a lattice of [`LATTICE_M`], smooth
/// step interpolation, amplitude [`AMPLITUDE_M`].
pub fn ground_height(x: f64, z: f64) -> f64 {
    let (gx, gz) = (x / LATTICE_M, z / LATTICE_M);
    let (fx, fz) = (gx.floor(), gz.floor());
    let (tx, tz) = (smooth(gx - fx), smooth(gz - fz));
    let (i, j) = (fx as i64, fz as i64);
    let h00 = lattice_height(i, j);
    let h10 = lattice_height(i + 1, j);
    let h01 = lattice_height(i, j + 1);
    let h11 = lattice_height(i + 1, j + 1);
    let a = h00 + (h10 - h00) * tx;
    let b = h01 + (h11 - h01) * tx;
    AMPLITUDE_M * (a + (b - a) * tz)
}

/// The ground: a grid of [`GROUND_CELL_M`] over the square of [`GROUND_HALF_M`], two triangles
/// per cell with the same diagonal, the whole moved by `origin_m` along +X and +Z.
fn ground_mesh(origin_m: f64) -> Mesh {
    let cells = ((GROUND_HALF_M * 2.0) / GROUND_CELL_M) as u32;
    let mut vertices = Vec::new();
    for j in 0..=cells {
        for i in 0..=cells {
            let (lx, lz) = (
                -GROUND_HALF_M + f64::from(i) * GROUND_CELL_M,
                -GROUND_HALF_M + f64::from(j) * GROUND_CELL_M,
            );
            vertices.push([lx + origin_m, ground_height(lx, lz), lz + origin_m]);
        }
    }
    let mut triangles = Vec::new();
    for j in 0..cells {
        for i in 0..cells {
            let a = j * (cells + 1) + i;
            let b = a + 1;
            let c = a + cells + 1;
            let d = c + 1;
            // Both counter-clockwise seen from above, so the normals point up.
            triangles.push([a, c, b]);
            triangles.push([b, c, d]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}

/// A unit rotation from four draws, or the identity for a vanishing one.
fn random_rotation(rng: &mut Rng) -> [f64; 4] {
    let q = [
        rng.between(-1.0, 1.0),
        rng.between(-1.0, 1.0),
        rng.between(-1.0, 1.0),
        rng.between(-1.0, 1.0),
    ];
    let length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if length > 1.0e-3 {
        [q[0] / length, q[1] / length, q[2] / length, q[3] / length]
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

/// The scene of `bodies` boxes: the ground, a slab tilted by 30 degrees, a block, and the boxes
/// in columns of [`SPACING_M`], two or five high, starting 2 m up. `origin_m` moves everything
/// along +X and +Z: at 8192 an f32 position is a millimetre exact, at 0 a hundredth of one.
pub fn scene(bodies: u32, origin_m: f64) -> Scene {
    let w = COS_15_DEG;
    let tilt_x = (1.0 - w * w).sqrt();
    let mut rng = Rng(SEED);
    let layers = if bodies >= 1000 { LAYERS + 3 } else { LAYERS };
    // The side of a square grid that holds a layer: the smallest integer whose square is at
    // least the layer's count.
    let side = ((f64::from(bodies.div_ceil(layers))).sqrt().ceil() as u32).max(1);
    let mut boxes = Vec::new();
    for k in 0..bodies {
        let (i, j, layer) = (k % side, (k / side) % side, k / (side * side));
        let x = (f64::from(i) - f64::from(side - 1) * 0.5) * SPACING_M + rng.between(-0.15, 0.15);
        let z = (f64::from(j) - f64::from(side - 1) * 0.5) * SPACING_M + rng.between(-0.15, 0.15);
        let y = 2.0 + f64::from(layer) * 2.5 + rng.between(0.0, 0.5);
        boxes.push(BoxSpec {
            position: [x + origin_m, y, z + origin_m],
            half: [
                rng.between(0.25, 0.5),
                rng.between(0.25, 0.5),
                rng.between(0.25, 0.5),
            ],
            rotation: random_rotation(&mut rng),
            linvel: [
                rng.between(-1.5, 1.5),
                rng.between(-1.0, 0.5),
                rng.between(-1.5, 1.5),
            ],
            angvel: [
                rng.between(-3.0, 3.0),
                rng.between(-3.0, 3.0),
                rng.between(-3.0, 3.0),
            ],
            friction: rng.between(0.5, 0.9),
            restitution: rng.between(0.0, 0.3),
        });
    }
    Scene {
        ground: ground_mesh(origin_m),
        obstacles: vec![
            Obstacle {
                position: [-3.0 + origin_m, 1.4, -3.0 + origin_m],
                half: [2.5, 0.15, 2.5],
                rotation: [tilt_x, 0.0, 0.0, w],
                friction: 0.8,
            },
            Obstacle {
                position: [3.5 + origin_m, 1.2, 3.5 + origin_m],
                half: [1.0, 1.0, 1.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                friction: 0.8,
            },
        ],
        boxes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_noise_and_the_seed_are_stable() {
        // Pinned, so that a change of the seed or the noise is seen.
        let mut rng = Rng(SEED);
        let draws: Vec<f64> = (0..4).map(|_| rng.unit()).collect();
        let expected: [f64; 4] = [
            0.389_889_130_873_631_86,
            0.859_486_025_781_075_1,
            0.031_834_033_544_820_62,
            0.236_891_465_191_028_33,
        ];
        for (draw, expected) in draws.iter().zip(expected) {
            assert_eq!(draw.to_bits(), expected.to_bits());
        }
        // The lattice value at the origin is -1 and the interpolation starts there.
        assert_eq!(ground_height(0.0, 0.0), -AMPLITUDE_M);
        assert_eq!(ground_height(3.3, -7.1).to_bits(), 0x3FE0_F688_0C9E_3998);
    }

    #[test]
    fn the_standard_scene_is_the_spikes() {
        // The shape of the scene the spike ran: 200 boxes in two layers of ten by ten, on a
        // ground of 8,192 triangles over 4,225 vertices, beside two obstacles.
        let scene = scene(200, 0.0);
        assert_eq!(scene.boxes.len(), 200);
        assert_eq!(scene.ground.triangles.len(), 8_192);
        assert_eq!(scene.ground.vertices.len(), 65 * 65);
        assert_eq!(scene.obstacles.len(), 2);
        // Every box's rotation is a unit quaternion, as the adapter requires.
        for spec in &scene.boxes {
            let q = spec.rotation;
            let norm = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
            assert!((norm - 1.0).abs() < 1.0e-12, "{norm}");
        }
    }
}
