//! How the interface looks beyond what the packs give: the colour palette and the size of
//! the text (`docs/design/locale.md`). Both are the player's settings, which a host hands the
//! renderer ([`crate::WorldRenderer::set_ui`]); a picture and a window draw the same with them.
//!
//! A widget whose colour names a **role** (friend, foe, warning, objective, health) takes the
//! palette's colour for it under every palette but the default; the pack's own colours stay
//! under the default. The menus' chrome (their words, their dim words, their panel) takes the
//! high-contrast palette's under that palette, and the pack's under the others. The text size
//! multiplies every text's size.

use gamecraft_project::Palette;
use gamecraft_project::hud::Color;
use gamecraft_project::palette::{Chrome, Role};

/// The palette and the text size in use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// The palette.
    pub palette: Palette,
    /// The size of the text, 0.75 to 2.0; 1.0 the pack's own sizes.
    pub ui_scale: f32,
}

impl Default for Theme {
    /// The default palette and the pack's own sizes.
    fn default() -> Theme {
        Theme {
            palette: Palette::Default,
            ui_scale: 1.0,
        }
    }
}

impl Theme {
    /// A theme; a text size that is not finite or not from 0.75 to 2 is 1.
    pub fn new(palette: Palette, ui_scale: f64) -> Theme {
        let ui_scale = if ui_scale.is_finite()
            && (gamecraft_project::UI_SCALE_RANGE[0]..=gamecraft_project::UI_SCALE_RANGE[1])
                .contains(&ui_scale)
        {
            ui_scale as f32
        } else {
            1.0
        };
        Theme { palette, ui_scale }
    }

    /// A widget's colour: under a palette other than the default, the role's colour where the
    /// widget names a role (with the pack's alpha); the pack's own otherwise.
    pub fn color(&self, role: Option<Role>, color: Color) -> Color {
        match role {
            Some(role) => self.palette.role_color(role, color),
            None => color,
        }
    }

    /// A colour of the menus' chrome: the pack's under the default and the colour-blind
    /// palettes (they remap roles, not chrome), the palette's own under high contrast.
    pub fn chrome(&self, which: Chrome, color: Color) -> Color {
        self.palette.chrome(which, color)
    }

    /// The colour behind the menus.
    pub fn panel(&self) -> Color {
        self.palette.panel()
    }

    /// A text's size, scaled.
    pub fn scale(&self, size: f32) -> f32 {
        size * self.ui_scale
    }
}
