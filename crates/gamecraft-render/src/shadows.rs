//! The sun's shadow filter: how the edge of a sun shadow is shaded, in live frames (over the
//! preset's own filter) and in a picture (over the highest quality's).

use glam::{Mat4, Vec3};
use visioncraft_render as vc;

/// The penumbra's radius of the 16-tap filters when none is given, metres in the world
/// (VisionCraft's default).
pub const DEFAULT_RADIUS_M: f64 = 0.03;
/// The largest penumbra of percentage-closer soft shadows when none is given, metres.
pub const DEFAULT_PCSS_MAX_RADIUS_M: f64 = 0.15;

/// Which comparison taps shade the sun's shadows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShadowFilterKind {
    /// One comparison tap: the sharpest edge.
    Hard,
    /// Percentage-closer filtering, a fixed 2x2 grid a few shadow texels wide.
    Pcf4,
    /// Percentage-closer filtering, a fixed 3x3 grid a few shadow texels wide.
    Pcf9,
    /// Percentage-closer filtering, 16 taps in a disk spread over a radius in the world, the
    /// same penumbra in every cascade.
    Pcf16,
    /// Percentage-closer soft shadows: the same 16 taps over a penumbra that grows with the
    /// distance between a receiver and its occluder, sharp where a caster meets its shadow.
    Pcss,
}

/// How the sun's shadows are filtered, over a preset's own filter: the kind and, for the
/// 16-tap filters, the penumbra's radius in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowFilter {
    /// Which taps.
    pub kind: ShadowFilterKind,
    /// The penumbra's radius in the world, metres, 0 to 1: `pcf16`'s disk, `pcss`'s largest.
    /// `None` for the others, and VisionCraft's default for these when left out.
    pub radius_m: Option<f64>,
}

impl ShadowFilter {
    /// Every kind, as the command surface names them.
    pub const ALL: [ShadowFilterKind; 5] = [
        ShadowFilterKind::Hard,
        ShadowFilterKind::Pcf4,
        ShadowFilterKind::Pcf9,
        ShadowFilterKind::Pcf16,
        ShadowFilterKind::Pcss,
    ];

    /// Its name, as `view.render`'s `shadow_filter` and `--shadow-filter` take it.
    pub fn name(self) -> &'static str {
        self.kind.name()
    }

    /// The filter named `name` with `radius_m` (metres, 0 to 1; the default when `None`). The
    /// error names the parameter and what is allowed: an unknown name, a radius out of range,
    /// or a radius for a filter that spreads over none.
    pub fn parse(name: &str, radius_m: Option<f64>) -> Result<ShadowFilter, String> {
        let names: Vec<&str> = Self::ALL.iter().map(|k| k.name()).collect();
        let kind = Self::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| {
                format!(
                    "`shadow_filter` `{name}` is not known; use one of {}",
                    names.join(", ")
                )
            })?;
        let radius_m = match radius_m {
            Some(r) if !(0.0..=1.0).contains(&r) => {
                return Err(format!(
                    "`shadow_radius_m` {r} is outside 0 to 1 metres; use for example 0.1"
                ));
            }
            Some(_) if !kind.takes_radius() => {
                return Err(format!(
                    "`shadow_radius_m` goes with a 16-tap filter: `shadow_filter` pcf16 or pcss \
                     ({} spreads over no radius); leave it out, or name one of those",
                    kind.name()
                ));
            }
            // The 16-tap filters spread over VisionCraft's default radius when none is given,
            // so the answer can say which radius a picture used.
            _ if kind.takes_radius() => Some(radius_m.unwrap_or(match kind {
                ShadowFilterKind::Pcss => DEFAULT_PCSS_MAX_RADIUS_M,
                _ => DEFAULT_RADIUS_M,
            })),
            _ => None,
        };
        Ok(ShadowFilter { kind, radius_m })
    }

    /// The renderer's filter.
    pub(crate) fn vc(self) -> vc::ShadowFilter {
        let radius = |default: f64| self.radius_m.unwrap_or(default) as f32;
        match self.kind {
            ShadowFilterKind::Hard => vc::ShadowFilter::Hard,
            // The 4- and 9-tap grids are texel-sized and ignore the radius.
            ShadowFilterKind::Pcf4 => vc::ShadowFilter::Pcf {
                taps: 4,
                radius_m: radius(DEFAULT_RADIUS_M),
            },
            ShadowFilterKind::Pcf9 => vc::ShadowFilter::Pcf {
                taps: 9,
                radius_m: radius(DEFAULT_RADIUS_M),
            },
            ShadowFilterKind::Pcf16 => vc::ShadowFilter::Pcf {
                taps: 16,
                radius_m: radius(DEFAULT_RADIUS_M),
            },
            ShadowFilterKind::Pcss => vc::ShadowFilter::Pcss {
                max_radius_m: radius(DEFAULT_PCSS_MAX_RADIUS_M),
            },
        }
    }
}

impl ShadowFilterKind {
    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            ShadowFilterKind::Hard => "hard",
            ShadowFilterKind::Pcf4 => "pcf4",
            ShadowFilterKind::Pcf9 => "pcf9",
            ShadowFilterKind::Pcf16 => "pcf16",
            ShadowFilterKind::Pcss => "pcss",
        }
    }

    /// Whether the filter spreads over a radius (`pcf16`, `pcss`).
    pub fn takes_radius(self) -> bool {
        matches!(self, ShadowFilterKind::Pcf16 | ShadowFilterKind::Pcss)
    }
}

/// The sun's shadow cascades of a frame, as VisionCraft splits them: the far view depth of
/// each cascade, how many there are, and what the frame divides the distances of the far
/// levels by (1 for a picture, the live quality's share for a live frame).
///
/// A far level (the merged meshes of a cell, or of a block beyond the horizon) is drawn only
/// where its cell's own items have ended, so it needs no shadow in the cascades that end
/// before its take-over distance: VisionCraft draws it into the cascades from
/// [`Self::first_for`] on only. The splits follow the shadow distance, which follows what the
/// camera looks at, and the camera's near plane: made again for every frame, and compared with
/// the last, so the far items are told again only when one of them moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cascades {
    /// Far view depth of each cascade, metres; the entries past `count` are not read.
    splits: [f32; vc::shadow::MAX_CASCADES],
    count: usize,
    lod_scale: f32,
    /// The view depth of what is a metre from the eye, at the least: in a corner of the view. A
    /// cell takes over by its distance, and a cascade ends by its depth.
    corner: f32,
}

impl Cascades {
    /// The cascades of a frame through `proj` (their splits depend on its near plane) with
    /// shadows reaching `distance` metres, `count` of them, at a frame that divides the far
    /// levels' distances by `lod_scale`. The same arithmetic as VisionCraft's `shadow::compute`.
    pub(crate) fn of(proj: Mat4, distance: f32, count: u32, lod_scale: f32) -> Cascades {
        if vc::shadow::is_orthographic(proj) {
            // VisionCraft fits one cascade to the visible volume. A far-level item can
            // take over anywhere within that volume when the view is wide enough.
            return Cascades {
                splits: [f32::INFINITY; vc::shadow::MAX_CASCADES],
                count: 1,
                lod_scale,
                corner: 1.0,
            };
        }
        let across = [proj.x_axis.x, proj.y_axis.y].map(|v| 1.0 / v.abs().max(1e-6));
        let corner = Vec3::new(across[0], across[1], 1.0).length().recip();
        let (near, far) = vc::shadow::near_far(proj);
        let far = far.min(distance).max(near * 2.0);
        Cascades {
            splits: vc::shadow::split_distances(near, far, count.max(1) as usize),
            count: count.clamp(1, vc::shadow::MAX_CASCADES as u32) as usize,
            lod_scale,
            corner,
        }
    }

    /// The first cascade a far level that takes over at `near_m` casts into: the first whose
    /// far split is at or beyond the distance at which the level can first be shown (its
    /// take-over distance less the renderer's metre of hysteresis, as the frame scales it).
    /// `0` is every cascade; the count of cascades, none at all. A level first shown at 40
    /// percent of its distance (a live frame at low quality) casts where it is drawn.
    pub(crate) fn first_for(&self, near_m: f64) -> u8 {
        let from = ((near_m as f32 - crate::culling::HYSTERESIS_M) * self.lod_scale).max(0.0);
        let shown = self.splits.iter().take(self.count);
        u8::try_from(shown.filter(|&&s| s < from).count()).unwrap_or(u8::MAX)
    }

    /// [`Self::first_for`] the level of a cell. Nothing else casts for its cell from its
    /// take-over on (its own items end by the same switch), so the distance counts as the
    /// depth it has in a corner of the view.
    pub(crate) fn first_for_cell(&self, near_m: f64) -> u8 {
        self.first_for(near_m * f64::from(self.corner))
    }
}

#[cfg(test)]
mod tests {
    use super::{Cascades, vc};

    fn cascades(splits: [f32; 4], count: usize, lod_scale: f32) -> Cascades {
        Cascades {
            splits,
            count,
            lod_scale,
            corner: 1.0,
        }
    }

    /// A cell 300 m away is in no cascade that ends under 300 m; a block's (2 km) is beyond
    /// every cascade of a shadow distance under 2 km; and the last cascade is kept when its
    /// split lies at the take-over.
    #[test]
    fn a_far_level_casts_from_the_first_cascade_beyond_its_take_over() {
        let far = cascades([162.0, 362.0, 836.0, 3000.0], 4, 1.0);
        assert_eq!(far.first_for(300.0), 1, "cascades 0 ends under 300 m");
        assert_eq!(far.first_for(2000.0), 3);
        assert_eq!(far.first_for(363.0), 1, "only the first ends under 362 m");
        assert_eq!(far.first_for(5000.0), 4, "past the last: no shadow at all");
        assert_eq!(far.first_for(100.0), 0);
        // The metre of hysteresis: a level shown from a metre before its take-over casts
        // into a cascade that ends within that metre beyond it.
        assert_eq!(far.first_for(163.0), 0, "162 is within a metre of 163");
        // With two cascades only the second is kept for a cell.
        assert_eq!(
            cascades([162.0, 3000.0, 0.0, 0.0], 2, 1.0).first_for(300.0),
            1
        );
        assert_eq!(
            cascades([362.0, 3000.0, 0.0, 0.0], 2, 1.0).first_for(300.0),
            0
        );
        // A live frame at low quality shows a far level from 40 percent of its distance.
        assert_eq!(
            cascades([162.0, 362.0, 836.0, 3000.0], 4, 0.4).first_for(300.0),
            0
        );
        assert_eq!(
            cascades([162.0, 362.0, 836.0, 3000.0], 4, 0.5).first_for(300.0),
            0
        );
        assert_eq!(
            cascades([100.0, 130.0, 836.0, 3000.0], 4, 0.5).first_for(300.0),
            2
        );
    }

    /// The splits are VisionCraft's, for the same projection and distance: the last one ends
    /// at the shadow distance, the first is the shortest.
    #[test]
    fn the_splits_are_visioncrafts() {
        let proj = glam::DMat4::perspective_rh(1.0, 16.0 / 9.0, 2.0, 20_000.0).as_mat4();
        let c = Cascades::of(proj, 3000.0, 4, 1.0);
        assert_eq!(c.count, 4);
        assert!((c.splits[3] - 3000.0).abs() < 1.0, "{:?}", c.splits);
        assert!(
            c.splits[0] < c.splits[1] && c.splits[1] < c.splits[2],
            "{:?}",
            c.splits
        );
        assert_eq!(
            c,
            Cascades {
                splits: vc::shadow::split_distances(2.0, 3000.0, 4),
                count: 4,
                lod_scale: 1.0,
                corner: c.corner,
            }
        );
        // What is 100 m from the eye in a corner of this view is less deep in it.
        let half = 0.5f32.tan();
        let depth = 1.0 / (1.0 + half * half * (1.0 + (16.0f32 / 9.0).powi(2))).sqrt();
        assert!((c.corner - depth).abs() < 1e-4, "{} {depth}", c.corner);
        // A cell is told from there, a block from its distance.
        let half = Cascades {
            corner: 0.5,
            ..cascades([162.0, 362.0, 836.0, 3000.0], 4, 1.0)
        };
        assert_eq!((half.first_for_cell(300.0), half.first_for(300.0)), (0, 1));
        // An orthographic camera has one scene-fitted cascade for all visible levels.
        let ortho = glam::DMat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.1, 10.0).as_mat4();
        let _ = Cascades::of(ortho, 80.0, 0, 1.0).first_for(300.0);
        let _ = Cascades::of(proj, f32::NAN, 9, 1.0).first_for(f64::NAN);
    }
}
