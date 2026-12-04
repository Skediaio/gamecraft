//! Draws the pause menu over the frame (`docs/design/ui.md`): what the menu shows
//! ([`gamecraft_project::pause_ui::PauseView`], worked out by the engine and the host without
//! pixels) laid out on the picture, so a window and a headless picture draw the same menu.
//!
//! [`place`] lays the menu out on a picture, pure and without egui: the panel, its rows (Resume,
//! each HUD profile, a slider per bus of the player's volumes, each action of the controls list
//! as far as it is scrolled, Quit) and the line of the refusal, each a rectangle in pixels. [`paint`] draws exactly those rectangles
//! with egui ([`crate::ui`]), and the window hit-tests the same ones ([`Placed::hit`]) to turn a
//! click or the wheel into an operation of the menu.

use crate::inventory::{Area, ListWindow, text_at, text_right};
use egui::Color32;
use gamecraft_project::pause_ui::PauseView;
use std::sync::Arc;

/// The height of the font's capitals over the height of the picture, and a row over it.
const CAPS: f32 = 0.024;
const ROW_OVER_CAPS: f32 = 1.9;
/// Profiles shown at most: the menu's list of them is not scrolled.
const MAX_PROFILE_ROWS: usize = 6;
/// A slider's cell, a row of the list high by this.
const MIXER_ROW: f32 = 1.45;

const PANEL: [u8; 4] = [28, 30, 34, 236];
const TEXT: [u8; 3] = [236, 232, 224];
const DIM: [u8; 3] = [160, 158, 150];
const HIGHLIGHT: [u8; 3] = [255, 214, 120];
const REFUSAL: [u8; 3] = [255, 150, 130];
const HOVER: [u8; 4] = [52, 56, 64, 220];
const WAITING: [u8; 4] = [90, 70, 30, 160];

/// The menu laid out on a picture: every row a rectangle in pixels, and what a point on the
/// picture is (nothing, a row).
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub size: [f32; 2],
    pub caps: f32,
    pub panel: Area,
    pub resume: Area,
    /// Each profile's row, by id, in the menu's order.
    pub profiles: Vec<(String, Area)>,
    /// Each slider's cell (the player's volume of a bus), by bus, in the menu's order: two
    /// a row, under the profiles.
    pub mixers: Vec<(String, Area)>,
    /// The controls list: how many rows it has, the first drawn, how many fit.
    pub list: ListWindow,
    /// The rows of the controls list that are drawn, by action id.
    pub actions: Vec<(String, Area)>,
    pub refusal: Area,
    pub quit: Area,
}

/// What a point of the picture is on the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Resume,
    Profile(String),
    /// The slider of a bus: where the pointer is on it is the volume.
    Mixer(String),
    Action(String),
    Quit,
}

/// Where the knob of a slider in `area` travels: from `x0` (silence) to `x1` (full), after
/// its label at the left and before its value at the right.
pub fn slider_track(area: &Area, caps: f32) -> (f32, f32) {
    (area.x + caps * 5.9, area.x + area.w - caps * 3.5)
}

impl Placed {
    /// The row a point of the picture is on, if any.
    pub fn hit(&self, at: [f32; 2]) -> Option<Target> {
        if !self.panel.contains(at) {
            return None;
        }
        if self.resume.contains(at) {
            return Some(Target::Resume);
        }
        if self.quit.contains(at) {
            return Some(Target::Quit);
        }
        if let Some((id, _)) = self.profiles.iter().find(|(_, area)| area.contains(at)) {
            return Some(Target::Profile(id.clone()));
        }
        if let Some((bus, _)) = self.mixers.iter().find(|(_, area)| area.contains(at)) {
            return Some(Target::Mixer(bus.clone()));
        }
        self.actions
            .iter()
            .find(|(_, area)| area.contains(at))
            .map(|(id, _)| Target::Action(id.clone()))
    }

    /// The volume, 0 to 1, that the point `at` of the picture sets on the slider of `bus`:
    /// `None` off its row. The window asks the menu for it as the pointer moves on the row.
    pub fn slider_volume(&self, bus: &str, at: [f32; 2]) -> Option<f64> {
        let (_, area) = self.mixers.iter().find(|(b, _)| b == bus)?;
        if !area.contains(at) {
            return None;
        }
        let (x0, x1) = slider_track(area, self.caps);
        let u = ((at[0] - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        Some(f64::from(if u.is_finite() { u } else { 0.0 }))
    }
}

/// One frame of the menu: what it shows and where the pointer is on the picture, if it is.
#[derive(Clone)]
pub struct PauseFrame {
    pub view: Arc<PauseView>,
    pub pointer: Option<[f32; 2]>,
}

/// Lays the menu out on a picture of `size` pixels: the panel in the middle, under its title
/// Resume, the HUD profiles, the controls list as far as it is scrolled, and over Quit the
/// line of the refusal. A list longer than its place starts at the menu's `scroll`.
pub fn place(view: &PauseView, size: [f32; 2]) -> Placed {
    let caps = CAPS * size[1];
    let row_h = caps * ROW_OVER_CAPS;
    let panel = Area {
        x: 0.28 * size[0],
        y: 0.08 * size[1],
        w: 0.44 * size[0],
        h: 0.84 * size[1],
    };
    let inset = caps * 0.8;
    let row = |top: f32| Area {
        x: panel.x + inset * 0.5,
        y: top,
        w: panel.w - inset,
        h: row_h,
    };
    let mut y = panel.y + row_h * 1.9;
    let resume = row(y);
    y += row_h * 1.6;
    let profiles = view
        .profiles
        .iter()
        .take(MAX_PROFILE_ROWS)
        .map(|profile| {
            let area = row(y);
            y += row_h;
            (profile.id.clone(), area)
        })
        .collect();
    y += row_h * 0.55;
    // The sliders two a row, each half the panel's width, a shorter row.
    let half = (panel.w - inset) / 2.0;
    let mixer_h = row_h * MIXER_ROW;
    let mixers = view
        .mixer
        .iter()
        .enumerate()
        .map(|(i, mix)| {
            let area = Area {
                x: panel.x + inset * 0.5 + half * (i % 2) as f32,
                y: y + mixer_h * (i / 2) as f32,
                w: half,
                h: mixer_h,
            };
            (mix.bus.clone(), area)
        })
        .collect();
    y += mixer_h * (view.mixer.len().div_ceil(2)) as f32;
    y += row_h * 0.55;
    // The list ends where the refusal line begins, over Quit at the panel's bottom.
    let quit = row(panel.y + panel.h - row_h - caps * 0.5);
    let refusal = row(quit.y - row_h * 0.95);
    let fits = (((refusal.y - caps * 0.4) - y) / row_h).floor().max(1.0) as usize;
    let list = ListWindow {
        first: (view.scroll as usize).min(view.actions.len().saturating_sub(fits)),
        total: view.actions.len(),
        fits,
    };
    let actions = view
        .actions
        .iter()
        .skip(list.first)
        .take(list.fits)
        .enumerate()
        .map(|(i, action)| {
            let area = row(y + row_h * i as f32);
            (action.id.clone(), area)
        })
        .collect();
    Placed {
        size,
        caps,
        panel,
        resume,
        profiles,
        mixers,
        list,
        actions,
        refusal,
        quit,
    }
}

/// Whether the pointer is on a rectangle.
fn hovered(pointer: Option<[f32; 2]>, area: &Area) -> bool {
    pointer.is_some_and(|at| area.contains(at))
}

const REFUSAL_COLOR: Color32 = Color32::from_rgb(REFUSAL[0], REFUSAL[1], REFUSAL[2]);

/// An sRGB colour with its alpha, as egui takes it.
fn rgba([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Draws the menu on the picture: the rest of the picture dimmed, the panel and its rows.
pub fn paint(painter: &egui::Painter, frame: &PauseFrame, size: [f32; 2]) {
    if !(size[0].is_finite() && size[1].is_finite()) || size[0] <= 0.0 || size[1] <= 0.0 {
        return;
    }
    let view = &frame.view;
    let placed = place(view, size);
    let caps = placed.caps;
    let row_h = caps * ROW_OVER_CAPS;
    let text = Color32::from_rgb(TEXT[0], TEXT[1], TEXT[2]);
    let dim = Color32::from_rgb(DIM[0], DIM[1], DIM[2]);
    let highlight = Color32::from_rgb(HIGHLIGHT[0], HIGHLIGHT[1], HIGHLIGHT[2]);
    let round = caps * 0.35;
    let edge = egui::Stroke::new(1.0, dim.gamma_multiply(0.6));
    painter.rect_filled(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1])),
        0.0,
        Color32::from_black_alpha(90),
    );
    painter.rect_filled(placed.panel.rect(), round, rgba(PANEL));
    painter.rect_stroke(placed.panel.rect(), round, edge, egui::StrokeKind::Inside);
    let left = placed.panel.x + caps * 0.8;
    let right = placed.panel.x + placed.panel.w - caps * 0.8;
    // The title.
    text_at(
        painter,
        "Paused",
        (left, placed.panel.y + row_h * 0.85),
        caps * 1.5,
        text,
        placed.panel.w,
    );
    // A row that takes a click: lit while the pointer is on it, and while it waits for a key.
    let button = |label: &str, area: &Area, waiting: bool| {
        if hovered(frame.pointer, area) {
            painter.rect_filled(area.rect(), round, rgba(HOVER));
        }
        if waiting {
            painter.rect_filled(area.rect(), round, rgba(WAITING));
        }
        painter.rect_stroke(
            area.rect(),
            round,
            egui::Stroke::new(1.0, dim.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
        if !label.is_empty() {
            text_at(
                painter,
                label,
                (area.x + caps * 0.6, area.centre()[1]),
                caps,
                text,
                area.w,
            );
        }
    };
    let heading = |label: &str, mid: f32, note: &str| {
        text_at(
            painter,
            label,
            (left, mid),
            caps * 0.85,
            dim,
            placed.panel.w * 0.6,
        );
        if !note.is_empty() {
            text_right(painter, note, (right, mid), caps * 0.85, dim);
        }
    };
    button("Resume", &placed.resume, false);
    // The HUD profiles: the one in use marked.
    let profiles_mid = placed
        .profiles
        .first()
        .map_or(placed.resume.y + row_h * 2.2, |(_, area)| {
            area.y - row_h * 0.4
        });
    heading("HUD profile", profiles_mid, "");
    for ((id, area), profile) in placed.profiles.iter().zip(&view.profiles) {
        if hovered(frame.pointer, area) {
            painter.rect_filled(area.rect(), round, rgba(HOVER));
        }
        let centre = [area.x + caps * 0.7, area.centre()[1]];
        let chosen = *id == view.current;
        painter.circle(
            egui::pos2(centre[0], centre[1]),
            caps * 0.3,
            if chosen {
                highlight
            } else {
                Color32::TRANSPARENT
            },
            egui::Stroke::new(1.0, if chosen { highlight } else { dim }),
        );
        text_at(
            painter,
            &profile.name,
            (area.x + caps * 1.6, area.centre()[1]),
            caps,
            if chosen { highlight } else { text },
            area.w - caps * 1.6,
        );
    }
    // The player's volumes: a slider per bus, two a row, its label at the left and its value
    // at the right, the knob where the volume is.
    let mixers_mid = placed
        .mixers
        .first()
        .map_or(profiles_mid + row_h * 0.8, |(_, area)| area.y - row_h * 0.4);
    heading("Volume", mixers_mid, "");
    for ((_, area), row) in placed.mixers.iter().zip(&view.mixer) {
        if hovered(frame.pointer, area) {
            painter.rect_filled(area.rect(), round, rgba(HOVER));
        }
        let mid = area.centre()[1];
        text_at(
            painter,
            &row.label,
            (area.x + caps * 0.6, mid),
            caps * 0.85,
            text,
            caps * 5.0,
        );
        let volume = if row.volume.is_finite() {
            row.volume.clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let (x0, x1) = slider_track(area, caps);
        let thickness = caps * 0.14;
        let track = |from: f32, to: f32, color: Color32| {
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(from, mid - thickness),
                    egui::pos2(to, mid + thickness),
                ),
                thickness,
                color,
            );
        };
        track(x0, x1, dim.gamma_multiply(0.5));
        let knob = x0 + (x1 - x0) * volume;
        if volume > 0.0 {
            track(x0, knob, highlight);
        }
        painter.circle(
            egui::pos2(knob, mid),
            caps * 0.38,
            highlight,
            egui::Stroke::new(1.0, highlight.gamma_multiply(0.7)),
        );
        text_right(
            painter,
            &format!("{}%", (f64::from(volume) * 100.0).round() as u32),
            (area.x + area.w - caps * 0.3, mid),
            caps * 0.75,
            dim,
        );
    }
    // The controls, as far as the list is scrolled; the action whose key is being pressed
    // waits in its row.
    let actions_mid = placed
        .actions
        .first()
        .map_or(mixers_mid + row_h * 0.8, |(_, area)| area.y - row_h * 0.4);
    let total = placed.list.total;
    let note = if total == 0 {
        String::from("no controls")
    } else {
        format!(
            "{}-{} of {total}",
            placed.list.first + 1,
            (placed.list.first + placed.list.fits).min(total)
        )
    };
    heading("Controls", actions_mid, &note);
    for (id, area) in &placed.actions {
        let Some(action) = view.actions.iter().find(|a| &a.id == id) else {
            continue;
        };
        let waiting = view.rebinding.as_deref() == Some(id.as_str());
        let keys = if action.keys.is_empty() {
            String::from("not bound")
        } else {
            action.keys.join(" / ")
        };
        button("", area, waiting);
        let mid = area.centre()[1];
        let keys_w = text_right(
            painter,
            if waiting { "press a key" } else { &keys },
            (area.x + area.w - caps * 0.6, mid),
            caps,
            if waiting { highlight } else { dim },
        );
        text_at(
            painter,
            &action.label,
            (area.x + caps * 0.6, mid),
            caps,
            text,
            area.w - keys_w - caps * 1.6,
        );
    }
    // The refusal, in its own words, cut to the line.
    if let Some(refusal) = &view.refusal {
        text_at(
            painter,
            refusal,
            (placed.refusal.x, placed.refusal.centre()[1]),
            caps * 0.85,
            REFUSAL_COLOR,
            placed.refusal.w,
        );
    }
    button("Quit", &placed.quit, false);
}
