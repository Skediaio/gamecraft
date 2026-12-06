//! The footprint of a solid on the ground plane: a turned rectangle, a circle or a prism's
//! rings, and whether a column of the raster is inside it.

use gamecraft_world::prism;

/// The horizontal outline of a solid, in world axes.
#[derive(Clone, Debug, PartialEq)]
pub enum Footprint {
    /// A rectangle of half extents `hx` (along its own x) and `hz` (along its own z), centred
    /// on (`cx`, `cz`) and turned about +Y; `sin` and `cos` of the turn.
    Rect {
        /// World x of the centre.
        cx: f64,
        /// World z of the centre.
        cz: f64,
        /// Half extent along the rectangle's own x.
        hx: f64,
        /// Half extent along the rectangle's own z.
        hz: f64,
        /// Sine of the turn about +Y.
        sin: f64,
        /// Cosine of the turn about +Y.
        cos: f64,
    },
    /// An upright circle of radius `r` centred on (`cx`, `cz`).
    Circle {
        /// World x of the centre.
        cx: f64,
        /// World z of the centre.
        cz: f64,
        /// The radius.
        r: f64,
    },
    /// A prism standing upright: solid between its outline and its holes. The last footprint:
    /// the ones before keep their number, as a cache key writes it.
    Prism {
        /// The rings in world axes: the outline counter-clockwise as the algebra counts it,
        /// each hole clockwise, placed and turned as the entity is.
        rings: Vec<Vec<[f64; 2]>>,
        /// The smallest box around them, `(min [x, z], max [x, z])`.
        bounds: ([f64; 2], [f64; 2]),
    },
}

impl Footprint {
    /// The rings of a prism's footprint: the outline, then each hole.
    pub fn prism(rings: Vec<Vec<[f64; 2]>>) -> Footprint {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in rings.iter().flatten() {
            if p.iter().all(|v| v.is_finite()) {
                lo = [lo[0].min(p[0]), lo[1].min(p[1])];
                hi = [hi[0].max(p[0]), hi[1].max(p[1])];
            }
        }
        if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
            (lo, hi) = ([0.0; 2], [0.0; 2]);
        }
        Footprint::Prism {
            rings,
            bounds: (lo, hi),
        }
    }

    /// Whether the point (`x`, `z`) is inside or on the outline. A footprint with a number
    /// that is not finite, or a negative or zero extent, covers nothing.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        if let Footprint::Prism { rings, .. } = self {
            return prism::contains(rings, [x, z]);
        }
        match *self {
            Footprint::Rect {
                cx,
                cz,
                hx,
                hz,
                sin,
                cos,
            } => {
                if !(cx.is_finite() && cz.is_finite() && hx.is_finite() && hz.is_finite())
                    || hx < 0.0
                    || hz < 0.0
                {
                    return false;
                }
                // World offset to the rectangle's own frame: the inverse of its turn.
                let (dx, dz) = (x - cx, z - cz);
                let lx = dx * cos - dz * sin;
                let lz = dx * sin + dz * cos;
                lx.abs() <= hx && lz.abs() <= hz
            }
            Footprint::Circle { cx, cz, r } => {
                if !r.is_finite() || r < 0.0 {
                    return false;
                }
                let (dx, dz) = (x - cx, z - cz);
                dx * dx + dz * dz <= r * r
            }
            // Met above, by its rings.
            Footprint::Prism { .. } => false,
        }
    }

    /// Whether the footprint meets the axis-aligned square of half width `half` centred on
    /// (`x`, `z`): a column of the raster, for a solid too thin to hold the centre of any
    /// (a door's panel). Touching counts as meeting.
    pub fn meets_square(&self, x: f64, z: f64, half: f64) -> bool {
        if !(x.is_finite() && z.is_finite() && half.is_finite()) || half < 0.0 {
            return false;
        }
        match *self {
            Footprint::Rect {
                cx,
                cz,
                hx,
                hz,
                sin,
                cos,
            } => {
                if !(cx.is_finite() && cz.is_finite() && hx.is_finite() && hz.is_finite())
                    || hx < 0.0
                    || hz < 0.0
                {
                    return false;
                }
                let (dx, dz) = (cx - x, cz - z);
                // Separating axes: the world's, then the rectangle's own (turned by `sin` and
                // `cos` about +Y, as `contains` turns a point into its frame).
                let (abs_sin, abs_cos) = (sin.abs(), cos.abs());
                (dx.abs() <= hx * abs_cos + hz * abs_sin + half)
                    && (dz.abs() <= hx * abs_sin + hz * abs_cos + half)
                    && ((dx * cos + dz * sin).abs() <= hx + half * (abs_cos + abs_sin))
                    && ((-dx * sin + dz * cos).abs() <= hz + half * (abs_sin + abs_cos))
            }
            Footprint::Circle { cx, cz, r } => {
                if !r.is_finite() || r < 0.0 || !(cx.is_finite() && cz.is_finite()) {
                    return false;
                }
                // The nearest point of the square to the centre.
                let (nx, nz) = (cx.clamp(x - half, x + half), cz.clamp(z - half, z + half));
                let (ex, ez) = (cx - nx, cz - nz);
                ex * ex + ez * ez <= r * r
            }
            // A prism: the square's centre in the solid, or a wall through the square.
            Footprint::Prism { .. } => {
                if self.contains(x, z) {
                    return true;
                }
                let Footprint::Prism { rings, .. } = self else {
                    return false;
                };
                for ring in rings {
                    for (i, a) in ring.iter().enumerate() {
                        if let Some(b) = ring.get((i + 1) % ring.len().max(1))
                            && segment_meets_square(*a, *b, x, z, half)
                        {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }

    /// The smallest box around the footprint, `(min [x, z], max [x, z])`; infinite where the
    /// footprint is not usable.
    pub fn bounds(&self) -> ([f64; 2], [f64; 2]) {
        if let Footprint::Prism { bounds, .. } = self {
            return *bounds;
        }
        match *self {
            Footprint::Rect {
                cx,
                cz,
                hx,
                hz,
                sin,
                cos,
            } => {
                let ex = hx * cos.abs() + hz * sin.abs();
                let ez = hx * sin.abs() + hz * cos.abs();
                ([cx - ex, cz - ez], [cx + ex, cz + ez])
            }
            Footprint::Circle { cx, cz, r } => ([cx - r, cz - r], [cx + r, cz + r]),
            Footprint::Prism { .. } => ([0.0; 2], [0.0; 2]),
        }
    }
}

/// Whether the segment `a` to `b` (x, z) shares a point with the square of half width `half`
/// centred on (`x`, `z`), its edge included: the segment cut to the square's two strips.
fn segment_meets_square(a: [f64; 2], b: [f64; 2], x: f64, z: f64, half: f64) -> bool {
    if !a.iter().chain(&b).all(|v| v.is_finite()) {
        return false;
    }
    let (mut near, mut far) = (0.0f64, 1.0f64);
    for (from, to, centre) in [(a[0], b[0], x), (a[1], b[1], z)] {
        let d = to - from;
        if d == 0.0 {
            if (from - centre).abs() > half {
                return false;
            }
            continue;
        }
        let (low, high) = ((centre - half - from) / d, (centre + half - from) / d);
        near = near.max(low.min(high));
        far = far.min(low.max(high));
    }
    near <= far
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;

    #[test]
    fn a_turned_rectangle_contains_what_it_covers() {
        let rect = |yaw_deg: f64| Footprint::Rect {
            cx: 10.0,
            cz: -4.0,
            hx: 1.0,
            hz: 3.0,
            sin: gamecraft_math::deg_to_rad(yaw_deg).psin(),
            cos: gamecraft_math::deg_to_rad(yaw_deg).pcos(),
        };
        let r = rect(0.0);
        assert!(r.contains(10.0, -4.0) && r.contains(11.0, -1.0) && r.contains(9.0, -7.0));
        assert!(!r.contains(11.5, -4.0) && !r.contains(10.0, -0.5));
        // Turned 90 degrees the long side lies along x.
        let t = rect(90.0);
        assert!(t.contains(13.0, -4.0) && t.contains(7.0, -4.0));
        assert!(!t.contains(10.0, -1.0) && !t.contains(10.0, -7.0));
        let (lo, hi) = t.bounds();
        assert!((lo[0] - 7.0).abs() < 1e-9 && (hi[0] - 13.0).abs() < 1e-9);
        assert!((lo[1] - -5.0).abs() < 1e-9 && (hi[1] - -3.0).abs() < 1e-9);
        // Turned 45 degrees: a corner reaches further out than either half extent.
        let d = rect(45.0);
        let (_, hi) = d.bounds();
        assert!((hi[0] - (10.0 + 4.0 / 2f64.sqrt())).abs() < 1e-9);
    }

    #[test]
    fn unusable_footprints_cover_nothing() {
        let nan = Footprint::Circle {
            cx: f64::NAN,
            cz: 0.0,
            r: 1.0,
        };
        assert!(!nan.contains(0.0, 0.0));
        let neg = Footprint::Rect {
            cx: 0.0,
            cz: 0.0,
            hx: -1.0,
            hz: 1.0,
            sin: 0.0,
            cos: 1.0,
        };
        assert!(!neg.contains(0.0, 0.0));
        let c = Footprint::Circle {
            cx: 0.0,
            cz: 0.0,
            r: 2.0,
        };
        assert!(c.contains(2.0, 0.0) && c.contains(1.4, 1.4) && !c.contains(1.5, 1.5));
        assert_eq!(c.bounds(), ([-2.0, -2.0], [2.0, 2.0]));
    }
}
