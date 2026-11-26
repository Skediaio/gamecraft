//! The sun's shadow filter: how the edge of a sun shadow is shaded, in live frames (over the
//! preset's own filter) and in a picture (over the highest quality's).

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
