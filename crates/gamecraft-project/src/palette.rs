//! The colour palettes (`docs/design/locale.md`, *The palettes*): the semantic colours of the
//! HUD and the menus by **role** (friend, foe, warning, objective, health), the palette a
//! player chooses, and the numbers a test checks them by: a colour-blindness simulation and
//! the WCAG contrast.
//!
//! A HUD profile names a colour's role beside its raw colour; under a palette other than the
//! default the palette's colour for the role replaces the raw one, so a player who cannot tell
//! red from green still tells friend from foe. The palettes are chosen so that under each
//! simulated colour-blindness friend and foe, and warning and health, keep a contrast of at
//! least [`CONTRAST_MIN`] against each other (the test of this module checks it).

use crate::hud::Color;
use gamecraft_math::Portable;

/// The smallest contrast two roles keep against each other, as the WCAG defines it.
pub const CONTRAST_MIN: f64 = 3.0;

/// A role a colour of the HUD or the menus has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// A friend: an ally, a unit on the player's side.
    Friend,
    /// A foe.
    Foe,
    /// A warning: something low, empty or refused.
    Warning,
    /// An objective: a marker, a highlight, what the pointer is on.
    Objective,
    /// The player's health.
    Health,
}

impl Role {
    /// Every role, as a file names them.
    pub const NAMES: [&'static str; 5] = ["friend", "foe", "warning", "objective", "health"];

    /// The roles, as a file names them.
    pub const ALL: [Role; 5] = [
        Role::Friend,
        Role::Foe,
        Role::Warning,
        Role::Objective,
        Role::Health,
    ];

    /// The role of a name.
    pub fn parse(name: &str) -> Option<Role> {
        Some(match name {
            "friend" => Role::Friend,
            "foe" => Role::Foe,
            "warning" => Role::Warning,
            "objective" => Role::Objective,
            "health" => Role::Health,
            _ => return None,
        })
    }

    /// The role's name.
    pub fn name(self) -> &'static str {
        match self {
            Role::Friend => "friend",
            Role::Foe => "foe",
            Role::Warning => "warning",
            Role::Objective => "objective",
            Role::Health => "health",
        }
    }
}

/// A colour-blindness the palettes simulate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// No perception of red.
    Protanopia,
    /// No perception of green.
    Deuteranopia,
    /// No perception of blue.
    Tritanopia,
}

impl Kind {
    /// Every kind, as a palette names it.
    pub const NAMES: [&'static str; 3] = ["protanopia", "deuteranopia", "tritanopia"];

    /// The kind of a name.
    pub fn parse(name: &str) -> Option<Kind> {
        Some(match name {
            "protanopia" => Kind::Protanopia,
            "deuteranopia" => Kind::Deuteranopia,
            "tritanopia" => Kind::Tritanopia,
            _ => return None,
        })
    }

    /// The kind's name.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Protanopia => "protanopia",
            Kind::Deuteranopia => "deuteranopia",
            Kind::Tritanopia => "tritanopia",
        }
    }
}

/// The simulation matrices of Machado, Oliveira and Fernandes (2009) at severity 1.0
/// (dichromacy), in linear RGB, row-major: `[row][column]`. The rows each sum to 1, so white
/// stays white (`ATTRIBUTION.md`).
pub fn machado(kind: Kind) -> [[f64; 3]; 3] {
    match kind {
        Kind::Protanopia => [
            [0.152286, 1.052583, -0.204868],
            [0.114503, 0.786281, 0.099216],
            [-0.003882, -0.048116, 1.051998],
        ],
        Kind::Deuteranopia => [
            [0.367322, 0.860646, -0.227968],
            [0.280085, 0.672501, 0.047413],
            [-0.011820, 0.042940, 0.968881],
        ],
        Kind::Tritanopia => [
            [1.255528, -0.076749, -0.178779],
            [-0.078411, 0.930809, 0.147602],
            [0.004733, 0.691367, 0.303900],
        ],
    }
}

/// The citation of the matrices, as `ATTRIBUTION.md` gives it.
pub const MACHADO: &str = "Machado, Oliveira and Fernandes, A Physiologically-based Model for \
                           Simulation of Color Vision Deficiency, IEEE TVCG 15(6), 2009";

/// sRGB (0 to 1) to linear light, through the portable power (the same bits everywhere).
pub fn linear(c: f64) -> f64 {
    let c = if c.is_finite() {
        c.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).ppowf(2.4)
    }
}

/// The relative luminance of a colour in linear light (WCAG's weights).
pub fn luminance(rgb: [f64; 3]) -> f64 {
    let [r, g, b] = rgb;
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The WCAG contrast of two sRGB colours: 1 for the same colour, 21 for black and white.
pub fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let [ar, ag, ab] = a;
    let [br, bg, bb] = b;
    let (la, lb) = (
        luminance([linear(ar), linear(ag), linear(ab)]),
        luminance([linear(br), linear(bg), linear(bb)]),
    );
    let (hi, lo) = (la.max(lb), la.min(lb));
    (hi + 0.05) / (lo + 0.05)
}

/// What a person with `kind` sees of the sRGB colour `rgb`: the colour in linear light through
/// the simulation matrix, clamped to what a screen shows.
pub fn simulate(kind: Kind, rgb: [f64; 3]) -> [f64; 3] {
    let m = machado(kind);
    let [r, g, b] = rgb;
    let v = [linear(r), linear(g), linear(b)];
    let mut out = [0.0; 3];
    for (slot, row) in out.iter_mut().zip(m.iter()) {
        *slot = row
            .iter()
            .zip(v.iter())
            .map(|(m, v)| m * v)
            .sum::<f64>()
            .clamp(0.0, 1.0);
    }
    out
}

/// The colours of the roles and of the menus' chrome, sRGB 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    /// A friend.
    pub friend: [f64; 3],
    /// A foe.
    pub foe: [f64; 3],
    /// A warning.
    pub warning: [f64; 3],
    /// An objective.
    pub objective: [f64; 3],
    /// Health.
    pub health: [f64; 3],
    /// The words of the menus.
    pub text: [f64; 3],
    /// The secondary words of the menus.
    pub dim: [f64; 3],
    /// Behind the menus.
    pub panel: [f64; 4],
}

impl Colors {
    /// The colour of `role`, with the alpha `alpha`.
    pub fn role(&self, role: Role, alpha: f64) -> Color {
        let [r, g, b] = match role {
            Role::Friend => self.friend,
            Role::Foe => self.foe,
            Role::Warning => self.warning,
            Role::Objective => self.objective,
            Role::Health => self.health,
        };
        [r, g, b, alpha]
    }
}

/// A palette a player chooses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Palette {
    /// The colours as the pack gives them.
    #[default]
    Default,
    /// For a player who cannot tell green from red (green weak or absent).
    Deuteranopia,
    /// For a player who cannot tell red from green (red weak or absent).
    Protanopia,
    /// For a player who cannot tell blue from yellow.
    Tritanopia,
    /// Brighter words on darker panels, and the roles in their plainest colours.
    HighContrast,
}

impl Palette {
    /// Every palette, as a setting names them.
    pub const NAMES: [&'static str; 5] = [
        "default",
        "deuteranopia",
        "protanopia",
        "tritanopia",
        "high_contrast",
    ];

    /// Every palette, in the order a menu lists them.
    pub const ALL: [Palette; 5] = [
        Palette::Default,
        Palette::Deuteranopia,
        Palette::Protanopia,
        Palette::Tritanopia,
        Palette::HighContrast,
    ];

    /// The palette of a name.
    pub fn parse(name: &str) -> Option<Palette> {
        Some(match name {
            "default" => Palette::Default,
            "deuteranopia" => Palette::Deuteranopia,
            "protanopia" => Palette::Protanopia,
            "tritanopia" => Palette::Tritanopia,
            "high_contrast" => Palette::HighContrast,
            _ => return None,
        })
    }

    /// The palette's name.
    pub fn name(self) -> &'static str {
        match self {
            Palette::Default => "default",
            Palette::Deuteranopia => "deuteranopia",
            Palette::Protanopia => "protanopia",
            Palette::Tritanopia => "tritanopia",
            Palette::HighContrast => "high_contrast",
        }
    }

    /// The colour-blindness the palette is made for, if any.
    pub fn kind(self) -> Option<Kind> {
        match self {
            Palette::Default | Palette::HighContrast => None,
            Palette::Deuteranopia => Some(Kind::Deuteranopia),
            Palette::Protanopia => Some(Kind::Protanopia),
            Palette::Tritanopia => Some(Kind::Tritanopia),
        }
    }

    /// The key of the palette's name in the language files.
    pub fn key(self) -> String {
        format!("palette.{}", self.name())
    }

    /// The palette's colours. Under a palette other than the default they replace the raw
    /// colours of everything that names a role and the menus' chrome.
    pub fn colors(self) -> Colors {
        match self {
            Palette::Default => Colors {
                friend: [0.60, 1.00, 0.70],
                foe: [0.95, 0.05, 0.20],
                warning: [0.70, 0.40, 0.10],
                objective: [0.40, 0.70, 1.00],
                health: [0.70, 1.00, 0.40],
                text: [0.925, 0.910, 0.878],
                dim: [0.627, 0.620, 0.588],
                panel: [0.110, 0.118, 0.133, 0.925],
            },
            Palette::Deuteranopia => Colors {
                friend: [0.35, 0.50, 0.90],
                foe: [1.00, 1.00, 0.30],
                warning: [0.70, 0.30, 0.10],
                objective: [0.40, 0.70, 1.00],
                health: [0.40, 1.00, 1.00],
                text: [0.925, 0.910, 0.878],
                dim: [0.627, 0.620, 0.588],
                panel: [0.110, 0.118, 0.133, 0.925],
            },
            Palette::Protanopia => Colors {
                friend: [0.10, 0.45, 0.85],
                foe: [1.00, 1.00, 0.40],
                warning: [0.85, 0.45, 0.10],
                objective: [0.40, 0.70, 1.00],
                health: [0.40, 1.00, 1.00],
                text: [0.925, 0.910, 0.878],
                dim: [0.627, 0.620, 0.588],
                panel: [0.110, 0.118, 0.133, 0.925],
            },
            Palette::Tritanopia => Colors {
                friend: [0.70, 1.00, 0.40],
                foe: [0.75, 0.20, 0.80],
                warning: [0.70, 0.40, 0.00],
                objective: [1.00, 0.40, 1.00],
                health: [0.70, 1.00, 0.40],
                text: [0.925, 0.910, 0.878],
                dim: [0.627, 0.620, 0.588],
                panel: [0.110, 0.118, 0.133, 0.925],
            },
            Palette::HighContrast => Colors {
                friend: [0.70, 1.00, 0.40],
                foe: [1.00, 0.00, 0.10],
                warning: [0.95, 1.00, 0.00],
                objective: [0.40, 1.00, 1.00],
                health: [0.30, 0.60, 0.05],
                text: [1.00, 1.00, 1.00],
                dim: [0.90, 0.90, 0.90],
                panel: [0.02, 0.02, 0.03, 0.97],
            },
        }
    }

    /// The colour of `role` under the palette, with the alpha of `raw` (the colour the pack
    /// gave), where the palette replaces it; `raw` itself under the default palette.
    pub fn role_color(self, role: Role, raw: Color) -> Color {
        if self == Palette::Default {
            return raw;
        }
        let [r, g, b] = match role {
            Role::Friend => self.colors().friend,
            Role::Foe => self.colors().foe,
            Role::Warning => self.colors().warning,
            Role::Objective => self.colors().objective,
            Role::Health => self.colors().health,
        };
        [r, g, b, raw[3]]
    }

    /// The menu's chrome colour under the palette: `raw` (the pack's) under the default and
    /// the colour-blind palettes, which remap roles and not chrome; the high-contrast
    /// palette's with the alpha of `raw`.
    pub fn chrome(self, which: Chrome, raw: Color) -> Color {
        if self != Palette::HighContrast {
            return raw;
        }
        let colors = self.colors();
        let [r, g, b] = match which {
            Chrome::Text => colors.text,
            Chrome::Dim => colors.dim,
        };
        [r, g, b, raw[3]]
    }

    /// The menus' panel under the palette: the high-contrast palette's own (a pack cannot
    /// give it), else the default panel.
    pub fn panel(self) -> Color {
        if self == Palette::HighContrast {
            self.colors().panel
        } else {
            Palette::Default.colors().panel
        }
    }

    /// The contrast of the two roles under the palette, simulated for the palette's
    /// colour-blindness when it has one: what the test checks against [`CONTRAST_MIN`].
    pub fn role_contrast(self, a: Role, b: Role) -> f64 {
        let colors = self.colors();
        let (x, y) = (colors.role(a, 1.0), colors.role(b, 1.0));
        let (x, y) = (
            x[..3].try_into().unwrap_or([0.0; 3]),
            y[..3].try_into().unwrap_or([0.0; 3]),
        );
        match self.kind() {
            Some(kind) => contrast(simulate(kind, x), simulate(kind, y)),
            None => contrast(x, y),
        }
    }
}

/// A colour of the menus' chrome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chrome {
    /// The words.
    Text,
    /// The secondary words.
    Dim,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn the_matrices_keep_white_white_and_every_black_and_white_contrast_is_21() {
        for kind in [Kind::Protanopia, Kind::Deuteranopia, Kind::Tritanopia] {
            for row in machado(kind) {
                assert!(
                    (row.iter().sum::<f64>() - 1.0).abs() < 1e-5,
                    "{kind:?} {row:?}"
                );
            }
            let white = simulate(kind, [1.0, 1.0, 1.0]);
            for c in white {
                assert!((c - 1.0).abs() < 1e-5, "{kind:?} {white:?}");
            }
            assert_eq!(simulate(kind, [0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
        }
        assert!((contrast([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]) - 21.0).abs() < 1e-9);
        assert!((contrast([0.5, 0.5, 0.5], [0.5, 0.5, 0.5]) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn friend_and_foe_and_warning_and_health_keep_three_to_one_under_every_palette() {
        for palette in Palette::ALL {
            for (a, b) in [(Role::Friend, Role::Foe), (Role::Warning, Role::Health)] {
                let c = palette.role_contrast(a, b);
                assert!(
                    c >= CONTRAST_MIN,
                    "{:?}: {} and {} have a contrast of {c:.2}",
                    palette,
                    a.name(),
                    b.name()
                );
            }
            // Plainly too, whatever the palette simulates.
            let colors = palette.colors();
            let plain = contrast(colors.friend, colors.foe);
            assert!(plain >= CONTRAST_MIN, "{palette:?} plainly {plain:.2}");
        }
    }

    #[test]
    fn a_palette_names_itself_and_its_colours() {
        for palette in Palette::ALL {
            assert_eq!(Palette::parse(palette.name()), Some(palette));
            assert_eq!(palette.key(), format!("palette.{}", palette.name()));
        }
        assert_eq!(Palette::parse("nope"), None);
        assert_eq!(Role::parse("foe"), Some(Role::Foe));
        assert_eq!(Role::parse("Foe"), None);
        assert_eq!(Role::ALL.len(), Role::NAMES.len());
        // Under the default palette the pack's colour stays; under another the role's wins,
        // and the alpha is the pack's.
        let raw = [0.1, 0.2, 0.3, 0.5];
        assert_eq!(Palette::Default.role_color(Role::Foe, raw), raw);
        let remapped = Palette::Deuteranopia.role_color(Role::Foe, raw);
        assert_eq!(remapped, [1.0, 1.0, 0.30, 0.5]);
        assert_eq!(Palette::HighContrast.panel()[3], 0.97);
    }
}
