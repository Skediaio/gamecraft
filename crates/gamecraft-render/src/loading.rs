//! Draws a loading screen (`docs/design/hud.md`, *Loading screens*): its background (a colour,
//! and an image that covers the picture), the HUD widgets of its file with what each shows
//! (worked out by `gamecraft_project::loading` without pixels, drawn by [`crate::hud::paint`]),
//! and, when loading failed, the engine's panel with the sentence and a Back button. A window
//! and a picture draw the same screen; the window hit-tests the button where
//! [`back_button`] places it.

use crate::hud::{HudFrame, ImageLookup};
use crate::inventory::{color32, text_wrapped};
use crate::theme::Theme;
use egui::{Color32, CornerRadius, Pos2, Rect, Stroke, StrokeKind, Vec2};
use gamecraft_project::loading::LoadingScreen;
use std::sync::Arc;

/// What to draw: the screen, what its widgets show, and the failure, if loading failed.
#[derive(Clone, Debug)]
pub struct LoadingFrame {
    /// The screen.
    pub screen: Arc<LoadingScreen>,
    /// What each of its widgets shows ([`LoadingScreen::shown`]).
    pub hud: HudFrame,
    /// Why loading failed, a sentence; `None` while it has not.
    pub error: Option<String>,
    /// The words of the Back button, in the language in use.
    pub back: String,
}

impl LoadingFrame {
    /// The frame of `screen` for `progress` under `title`, in the language `texts` gives.
    pub fn of(
        screen: Arc<LoadingScreen>,
        progress: &gamecraft_project::loading::Progress,
        title: &str,
        texts: &dyn gamecraft_project::locale::Translate,
    ) -> LoadingFrame {
        let shown = screen.shown(progress, title, texts);
        LoadingFrame {
            hud: HudFrame {
                profile: screen.widgets.clone(),
                shown,
            },
            error: progress.error.clone(),
            back: texts.text(gamecraft_project::loading::BACK_KEY, &[]),
            screen,
        }
    }

    /// Every image it draws: the background's and the widgets'.
    pub fn images(&self) -> Vec<String> {
        self.screen.images()
    }
}

/// The failure panel's width, as a share of the picture's width, and its words' capitals, as
/// a share of its height.
const PANEL_W: f32 = 0.6;
const PANEL_CAPS: f32 = 0.024;
/// How small a long sentence is written for the panel to hold it, as a share of that.
const LEAST_CAPS: f32 = 0.6;
/// The Back button: its size and its words' capitals, as shares of the picture's height.
const BACK_W: f32 = 0.22;
const BACK_H: f32 = 0.07;
const BACK_CAPS: f32 = 0.026;
/// The panel's padding and the gap over the button, in capitals.
const PAD_CAPS: f32 = 1.2;

/// Where the Back button of a failed loading stands on a picture of `size` pixels:
/// `[x0, y0, x1, y1]`. Pure, so the window hit-tests what the picture draws.
pub fn back_button(size: [f32; 2], theme: &Theme) -> [f32; 4] {
    let [w, h] = size;
    let bw = BACK_W * h * theme.scale(1.0);
    let bh = BACK_H * h * theme.scale(1.0);
    let x0 = (w - bw) / 2.0;
    let y0 = h * 0.62;
    [x0, y0, x0 + bw, y0 + bh]
}

/// Whether the point `at` (pixels) is on the Back button of a picture of `size`.
pub fn on_back(at: [f32; 2], size: [f32; 2], theme: &Theme) -> bool {
    let [x0, y0, x1, y1] = back_button(size, theme);
    at[0] >= x0 && at[0] <= x1 && at[1] >= y0 && at[1] <= y1
}

/// The capitals in which `text`, wrapped, fits a box of `width` by `height`: `caps`, else
/// smaller, down to [`LEAST_CAPS`] of it.
fn fitting(painter: &egui::Painter, text: &str, caps: f32, (width, height): (f32, f32)) -> f32 {
    let mut fits = caps;
    while fits * 0.92 >= caps * LEAST_CAPS {
        let font = crate::ui::font_id(crate::ui::Face::Body, fits);
        let laid = painter.layout(text.to_owned(), font, Color32::WHITE, width);
        if laid.size().y <= height {
            break;
        }
        fits *= 0.92;
    }
    fits
}

/// Paints `frame` on `painter` over a picture of `size` pixels, under the palette and the text
/// size of `theme`. `image` gives a pack image's egui texture and size; the sentences of what
/// could not be drawn come back.
pub fn paint(
    painter: &egui::Painter,
    frame: &LoadingFrame,
    size: [f32; 2],
    image: &mut ImageLookup,
    theme: &Theme,
) -> Vec<String> {
    let mut problems = Vec::new();
    let [w, h] = size;
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
        return problems;
    }
    let whole = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h));
    painter.rect_filled(whole, 0.0, color32(frame.screen.background.color, 1.0));
    if let Some(path) = &frame.screen.background.image {
        match image(path) {
            Some((texture, [iw, ih])) if iw > 0.0 && ih > 0.0 => {
                // Cover: the image fills the picture, cut where its shape differs.
                let scale = (w / iw).max(h / ih);
                let drawn = Vec2::new(iw * scale, ih * scale);
                let rect = Rect::from_center_size(whole.center(), drawn);
                painter.image(
                    texture,
                    rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            _ => problems.push(format!(
                "The loading screen's background `{path}` was not drawn: its file was not \
                 handed to the renderer."
            )),
        }
    }
    problems.extend(crate::hud::paint(painter, &frame.hud, size, image, theme));
    if let Some(error) = &frame.error {
        let caps = PANEL_CAPS * h * theme.scale(1.0);
        let pad = PAD_CAPS * caps;
        let pw = (PANEL_W * w).max(caps * 10.0);
        let x0 = (w - pw) / 2.0;
        let [bx0, by0, bx1, by1] = back_button(size, theme);
        // Below the title, which stays readable above the panel.
        let top = h * 0.46;
        let panel = Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x0 + pw, by1 + pad));
        painter.rect_filled(panel, CornerRadius::same(4), Color32::from_black_alpha(200));
        let warning = theme.color(
            Some(gamecraft_project::Role::Warning),
            [0.95, 0.6, 0.2, 1.0],
        );
        painter.rect_stroke(
            panel,
            CornerRadius::same(4),
            Stroke::new(2.0, color32(warning, 1.0)),
            StrokeKind::Inside,
        );
        let room = (pw - 2.0 * pad, (by0 - pad - (top + pad)).max(caps));
        text_wrapped(
            painter,
            error,
            (x0 + pad, top + pad),
            fitting(painter, error, caps, room),
            Color32::from_gray(235),
            room.0,
            room.1,
        );
        let button = Rect::from_min_max(Pos2::new(bx0, by0), Pos2::new(bx1, by1));
        painter.rect_filled(button, CornerRadius::same(4), Color32::from_gray(60));
        painter.rect_stroke(
            button,
            CornerRadius::same(4),
            Stroke::new(1.5, Color32::from_gray(200)),
            StrokeKind::Inside,
        );
        let back_caps = BACK_CAPS * h * theme.scale(1.0);
        painter.text(
            button.center(),
            egui::Align2::CENTER_CENTER,
            &frame.back,
            crate::ui::font_id(crate::ui::Face::Body, back_caps),
            Color32::from_gray(240),
        );
    }
    problems
}
