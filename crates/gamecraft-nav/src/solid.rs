//! The footprint of a solid on the ground plane: a turned rectangle or a circle, and whether a
//! column of the raster is inside it.

/// The horizontal outline of a solid, in world axes.
#[derive(Clone, Copy, Debug, PartialEq)]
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
}

impl Footprint {
    /// Whether the point (`x`, `z`) is inside or on the outline. A footprint with a number
    /// that is not finite, or a negative or zero extent, covers nothing.
    pub fn contains(self, x: f64, z: f64) -> bool {
        match self {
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
        }
    }

    /// The smallest box around the footprint, `(min [x, z], max [x, z])`; infinite where the
    /// footprint is not usable.
    pub fn bounds(self) -> ([f64; 2], [f64; 2]) {
        match self {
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
        }
    }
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
