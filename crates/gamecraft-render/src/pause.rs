//! Draws the pause menu over the frame (`docs/design/ui.md`): what the menu shows
//! ([`gamecraft_project::pause_ui::PauseView`], worked out by the engine and the host without
//! pixels) laid out on the picture, so a window and a headless picture draw the same menu.
//!
//! [`place`] lays the menu out on a picture, pure and without egui: the panel, its title, and
//! three columns of rows, each a rectangle in pixels. The left: Resume, the HUD profiles and
//! the languages, as many rows as the text size leaves room for. The middle: blocks with a
//! heading each, the text size, the colour palette and reduced motion (`docs/design/locale.md`)
//! as one row a click steps to the next choice of, then the player's volumes (`design/sound.md`)
//! as a slider a bus. The right: the controls list as far as it is scrolled, over the line of
//! the refusal and Quit. [`paint`] draws exactly those rectangles with egui
//! ([`crate::ui`]) in the language `texts` of the view gives and under the [`Theme`], and the
//! window hit-tests the same ones ([`Placed::hit`]) to turn a click or the wheel into an
//! operation of the menu.

use crate::inventory::{Area, ListWindow, text_at, text_right, text_right_cut, text_sentence};
use crate::theme::Theme;
use egui::Color32;
use gamecraft_project::Palette;
use gamecraft_project::palette::{Chrome, Role};
use gamecraft_project::pause_ui::{
    MAX_LANGUAGE_ROWS, MAX_PROFILE_ROWS, PauseView, languages_shown,
};
use std::sync::Arc;

/// The height of the font's capitals over the height of the picture, and a row over it.
const CAPS: f32 = 0.024;
const ROW_OVER_CAPS: f32 = 1.9;
/// The gaps, in capitals: the band over the lists under the title, a heading (its words are
/// 0.85 tall) and the gap before one, under Resume, between a column's last row and the
/// foot, and between the refusal line and Quit.
const TITLE_BAND: f32 = 3.0;
const HEADING_CAPS: f32 = 1.05;
/// A heading's words (and the note beside them), over the capitals.
const HEADING_NOTE: f32 = 0.7;
const HEADING_GAP: f32 = 0.35;
const RESUME_GAP: f32 = 0.8;
const BOTTOM_MARGIN: f32 = 0.4;
const FOOT_GAP: f32 = 0.25;
/// Profiles are given up to three rows while the columns hold fewer than ten, five from
/// then on; the languages have the rest.
const WIDE_LISTS: usize = 10;
/// The rows the left column keeps for Resume, the gap under it and its two headings.
const RESERVED: usize = 3;
/// The share of a controls row its keys may take; the label has the rest.
const KEYS_SHARE: f32 = 0.62;
/// A slider's label, in capitals, at the left of its row, and its value at the right; the
/// track is between them. The words grow with the capitals, so the rooms need not: the
/// longest label of the engine's languages ("Hoofdvolume") and "100%" fit in them.
const SLIDER_LABEL: f32 = 8.1;
const SLIDER_VALUE: f32 = 3.4;
/// A slider's row over the capitals: shorter than a row, so the four of them fit under the
/// other settings at every text size of the menu but 200 %.
const SLIDER_ROW_OVER_CAPS: f32 = 1.35;
/// In a column narrower than this many capitals (200 %, or a tall narrow window) the label
/// and the value go on one line and the track on the next, across the column.
const SLIDER_TWO_LINE_UNDER: f32 = 13.0;
const SLIDER_TWO_LINE_OVER_CAPS: f32 = 2.2;
/// The settings column's blocks, from the top.
const SETTINGS: [Setting; 4] = [
    Setting::TextSize,
    Setting::Colours,
    Setting::ReduceMotion,
    Setting::Volume,
];

const TEXT: [f64; 4] = [0.925, 0.91, 0.878, 1.0];
const DIM: [f64; 4] = [0.627, 0.62, 0.588, 1.0];
const HIGHLIGHT: [u8; 3] = [255, 214, 120];
const REFUSAL: [u8; 3] = [255, 150, 130];
const HOVER: [u8; 4] = [52, 56, 64, 220];
const WAITING: [u8; 4] = [90, 70, 30, 160];
/// The swatch of a palette: its friend's and its foe's colour beside its name, so a player
/// sees what a palette does before choosing it.
const SWATCH_ROLES: [Role; 2] = [Role::Friend, Role::Foe];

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
    /// Each language's row: `None` for the system's language, else the tag.
    pub languages: Vec<(Option<String>, Area)>,
    /// The settings column's blocks that are drawn, from the first the scroll leaves
    /// ([`SettingBlock`]).
    pub settings: Vec<SettingBlock>,
    /// The settings column's blocks: how many there are, the first drawn, how many fit.
    pub settings_list: ListWindow,
    /// The controls list: how many rows it has, the first drawn, how many fit.
    pub list: ListWindow,
    /// The rows of the controls list that are drawn, by action id.
    pub actions: Vec<(String, Area)>,
    pub refusal: Area,
    pub quit: Area,
    /// Where each heading is written (its top, in pixels).
    pub headings: Headings,
}

/// The tops of the menu's headings, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Headings {
    pub profiles: f32,
    pub languages: f32,
    pub controls: f32,
}

/// A block of the settings column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    /// The text size: a click steps to the next size.
    TextSize,
    /// The colour palette: a click steps to the next palette.
    Colours,
    /// Reduced motion: a click turns it on or off.
    ReduceMotion,
    /// The player's volumes: a slider a bus (`design/sound.md`).
    Volume,
}

/// A block of the settings column as it is drawn: its kind, the top of its heading and its
/// rows (one for the first three; one per bus for the volumes, each named by its bus).
#[derive(Clone, Debug, PartialEq)]
pub struct SettingBlock {
    pub kind: Setting,
    /// The top of the heading's band, in pixels.
    pub heading_top: f32,
    /// The rows: a bus for each slider of the volumes, else one row without a name.
    pub rows: Vec<(String, Area)>,
}

/// What a point of the picture is on the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Resume,
    Profile(String),
    /// A language, `None` for the system's.
    Language(Option<String>),
    /// The text size: a click steps to the next size.
    TextSize,
    /// The colour palette: a click steps to the next palette.
    Colours,
    /// Reduced motion: a click turns it on or off.
    ReduceMotion,
    /// The slider of a bus: where the pointer is on it is the volume.
    Mixer(String),
    Action(String),
    Quit,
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
        if let Some((lang, _)) = self.languages.iter().find(|(_, area)| area.contains(at)) {
            return Some(Target::Language(lang.clone()));
        }
        for block in &self.settings {
            for (name, area) in &block.rows {
                if !area.contains(at) {
                    continue;
                }
                return Some(match block.kind {
                    Setting::TextSize => Target::TextSize,
                    Setting::Colours => Target::Colours,
                    Setting::ReduceMotion => Target::ReduceMotion,
                    Setting::Volume => Target::Mixer(name.clone()),
                });
            }
        }
        self.actions
            .iter()
            .find(|(_, area)| area.contains(at))
            .map(|(id, _)| Target::Action(id.clone()))
    }

    /// The volume, 0 to 1, that the point `at` of the picture sets on the slider of `bus`:
    /// `None` off its row or when the slider is not drawn. The window asks the menu for it as
    /// the pointer moves on the row.
    pub fn slider_volume(&self, bus: &str, at: [f32; 2]) -> Option<f64> {
        let block = self.settings_block(Setting::Volume)?;
        let (_, area) = block.rows.iter().find(|(b, _)| b == bus)?;
        if !area.contains(at) {
            return None;
        }
        let (x0, x1) = slider_track(area, self.caps);
        let u = ((at[0] - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        Some(f64::from(if u.is_finite() { u } else { 0.0 }))
    }

    /// The block of the settings column of a kind, when it is drawn.
    pub fn settings_block(&self, kind: Setting) -> Option<&SettingBlock> {
        self.settings.iter().find(|b| b.kind == kind)
    }
}

/// Whether a slider in `area` is drawn on two lines: the label and the value on the first,
/// the track across the second (a column narrower than [`SLIDER_TWO_LINE_UNDER`] capitals).
pub fn two_line(area: &Area, caps: f32) -> bool {
    area.w < caps * SLIDER_TWO_LINE_UNDER
}

/// Where the knob of a slider in `area` travels: from `x0` (silence) to `x1` (full), after
/// its label at the left and before its value at the right, or across the column on its
/// second line ([`two_line`]).
pub fn slider_track(area: &Area, caps: f32) -> (f32, f32) {
    if two_line(area, caps) {
        (area.x + caps * 0.6, area.x + area.w - caps * 0.6)
    } else {
        (
            area.x + caps * SLIDER_LABEL,
            area.x + area.w - caps * SLIDER_VALUE,
        )
    }
}

/// One frame of the menu: what it shows and where the pointer is on the picture, if it is.
#[derive(Clone)]
pub struct PauseFrame {
    pub view: Arc<PauseView>,
    pub pointer: Option<[f32; 2]>,
}

/// Where each of the panel's three columns begins and how wide it is, as a share of the
/// panel: the left and the right (Resume, the profiles, the languages; the controls) 30 %
/// each, the settings in the middle 40 %, for their rows carry a label and a value or a
/// control side by side.
const COLUMNS: [[f32; 2]; 3] = [[0.0, 0.3], [0.3, 0.4], [0.7, 0.3]];

/// One of the three columns of the panel, with the caps' inset.
fn column(panel: &Area, caps: f32, n: usize) -> Area {
    let inset = caps * 0.8;
    let Some([from, share]) = COLUMNS.get(n).copied() else {
        return Area {
            x: panel.x,
            y: panel.y,
            w: 0.0,
            h: panel.h,
        };
    };
    Area {
        x: panel.x + panel.w * from + inset * 0.5,
        y: panel.y,
        w: panel.w * share - inset,
        h: panel.h,
    }
}

/// Lays the menu out on a picture of `size` pixels: the panel (8 % in from each side), and
/// under its title three columns of rows ([`COLUMNS`]), over a foot with the refusal line (across the
/// panel) and Quit. A list longer than its place starts at the menu's `scroll`. Every row is
/// one [`ROW_OVER_CAPS`] tall over the capitals, which grow with the text size of `theme`;
/// the lists of the left column show as many rows as that leaves room for above the foot,
/// the HUD profiles at most [`MAX_PROFILE_ROWS`] and the languages at most the system's and
/// [`MAX_LANGUAGE_ROWS`] others; with fewer than three rows left the profiles give way
/// entirely; nothing crosses into the foot. The settings column's blocks all fit at every text
/// size of the menu but 200 %; there the menu's `scroll` moves them too (the wheel is over the
/// menu): from the top while it is 0, else the first block from which all the rest fit, so
/// the volumes are reached at every size.
pub fn place(view: &PauseView, size: [f32; 2], theme: &Theme) -> Placed {
    let caps = CAPS * theme.ui_scale.max(0.5) * size[1];
    let row_h = caps * ROW_OVER_CAPS;
    let heading_h = caps * HEADING_CAPS;
    let panel = Area {
        x: 0.08 * size[0],
        y: 0.06 * size[1],
        h: 0.88 * size[1],
        w: 0.84 * size[0],
    };
    let inset = caps * 0.8;
    let column = |n: usize| column(&panel, caps, n);
    let row = |column: Area, top: f32| Area {
        x: column.x,
        y: top,
        w: column.w,
        h: row_h,
    };
    // The foot: Quit at the bottom of the right column, the refusal line across the panel
    // over it (nothing when there is no refusal).
    let quit = row(column(2), panel.y + panel.h - row_h - caps * BOTTOM_MARGIN);
    let refusal = if view.refusal.is_some() {
        row(
            Area {
                x: panel.x + inset * 0.5,
                w: panel.w - inset,
                ..panel
            },
            quit.y - row_h - caps * FOOT_GAP,
        )
    } else {
        Area { h: 0.0, ..quit }
    };
    let foot_top = refusal.y - caps * BOTTOM_MARGIN;
    let lists_top = panel.y + caps * TITLE_BAND;
    // The rows the columns have room for above the foot.
    let rows = (((foot_top - lists_top) / row_h) + 0.001).floor().max(0.0) as usize;

    // The left column: Resume, the HUD profiles, the languages. Resume, the gap under it
    // and the two headings with the gaps before them take [`RESERVED`] rows; the rest are
    // the lists'. With fewer than three rows for the lists the profiles give way entirely
    // (their heading would hang over nothing) and the languages start under Resume.
    let left = column(0);
    let resume = row(left, lists_top);
    let profiles_top = resume.y + row_h + caps * RESUME_GAP;
    let list_rows = rows.saturating_sub(RESERVED);
    let (mut y, profiles, profile_rows) = if list_rows >= 3 {
        let profile_rows = MAX_PROFILE_ROWS
            .min(list_rows - 2)
            .min(if rows >= WIDE_LISTS { 5 } else { 3 });
        let mut y = profiles_top + heading_h;
        let profiles = view
            .profiles
            .iter()
            .take(profile_rows)
            .map(|profile| {
                let area = row(left, y);
                y += row_h;
                (profile.id.clone(), area)
            })
            .collect();
        y += caps * HEADING_GAP;
        (y, profiles, profile_rows)
    } else {
        (profiles_top, Vec::new(), 0)
    };
    let languages_top = y;
    y += heading_h;
    let language_rows = (1 + MAX_LANGUAGE_ROWS)
        .min(if list_rows >= 3 {
            list_rows - profile_rows
        } else {
            rows.saturating_sub(2)
        })
        .max(1);
    let languages = languages_shown(
        &view.settings.languages,
        view.settings.lang.as_ref(),
        language_rows,
    )
    .into_iter()
    .map(|lang| {
        let area = row(left, y);
        y += row_h;
        (lang, area)
    })
    .collect();

    // The middle column: the settings, a block with a heading each; the volumes have a
    // short slider a bus. They all fit at every text size of the menu but 200 %; when they
    // do not, the menu's scroll moves them too: from the top while it is 0, else the first
    // block from which all the rest fit (so the last, the volumes, is reached).
    let middle = column(1);
    let gap = caps * HEADING_GAP;
    let slider_h = caps
        * if two_line(&middle, caps) {
            SLIDER_TWO_LINE_OVER_CAPS
        } else {
            SLIDER_ROW_OVER_CAPS
        };
    let block_height = |kind: Setting| match kind {
        Setting::Volume => heading_h + slider_h * view.mixer.len().max(1) as f32,
        _ => heading_h + row_h,
    };
    let avail = foot_top - lists_top;
    let total = SETTINGS.len();
    let fits_from = |from: usize| -> bool {
        let height: f32 = SETTINGS.iter().skip(from).map(|k| block_height(*k)).sum();
        height + gap * (total - from).saturating_sub(1) as f32 <= avail + 0.01
    };
    let first = if fits_from(0) || view.scroll == 0 {
        0
    } else {
        let f = (view.scroll as usize).min(total - 1);
        if fits_from(f) {
            f
        } else {
            (f..total)
                .rev()
                .find(|&j| fits_from(j))
                .unwrap_or(total - 1)
        }
    };
    // How many blocks fit from the top: past that the scroll moves the column (its last
    // block is reached with one notch, whatever the scroll then is).
    let mut fits_top = 0;
    let mut used = 0.0;
    for kind in SETTINGS {
        if used + block_height(kind) > avail + 0.01 {
            break;
        }
        used += block_height(kind) + gap;
        fits_top += 1;
    }
    let mut settings = Vec::new();
    let mut y = lists_top;
    for kind in SETTINGS.iter().skip(first) {
        if y + block_height(*kind) > foot_top + 0.01 {
            break;
        }
        let heading_top = y;
        y += heading_h;
        let rows = match kind {
            Setting::Volume => view
                .mixer
                .iter()
                .map(|mix| {
                    let area = Area {
                        h: slider_h,
                        ..row(middle, y)
                    };
                    y += slider_h;
                    (mix.bus.clone(), area)
                })
                .collect(),
            _ => {
                let area = row(middle, y);
                y += row_h;
                vec![(String::new(), area)]
            }
        };
        settings.push(SettingBlock {
            kind: *kind,
            heading_top,
            rows,
        });
        y += gap;
    }
    let settings_list = ListWindow {
        first,
        total,
        fits: fits_top,
    };

    // The right column: the controls list, as far as it is scrolled, down to the foot.
    let right = column(2);
    let controls_top = lists_top;
    let y = controls_top + heading_h;
    let fits = ((((refusal.y - caps * BOTTOM_MARGIN) - y) / row_h) + 0.001)
        .floor()
        .max(1.0) as usize;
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
            let area = row(right, y + row_h * i as f32);
            (action.id.clone(), area)
        })
        .collect();
    Placed {
        size,
        caps,
        panel,
        resume,
        profiles,
        languages,
        settings,
        settings_list,
        list,
        actions,
        refusal,
        quit,
        headings: Headings {
            profiles: profiles_top,
            languages: languages_top,
            controls: controls_top,
        },
    }
}

/// Whether the pointer is on a rectangle.
fn hovered(pointer: Option<[f32; 2]>, area: &Area) -> bool {
    pointer.is_some_and(|at| area.contains(at))
}

/// An sRGB colour with its alpha, as egui takes it.
fn rgba([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// An sRGB colour with its alpha (0 to 1) as egui takes it.
fn color32([r, g, b, a]: [f64; 4]) -> Color32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(r), byte(g), byte(b), byte(a))
}

/// A slider of the player's volumes: its label at the left, the track with the knob where the
/// volume is, the volume as a percentage at the right; on two lines where the column is
/// narrow ([`two_line`]): the words above, the track across below.
#[allow(clippy::too_many_arguments)]
fn slider(
    painter: &egui::Painter,
    area: &Area,
    label: &str,
    volume: f64,
    caps: f32,
    inks: (Color32, Color32, Color32),
) {
    let (text, dim, highlight) = inks;
    let volume = if volume.is_finite() {
        volume.clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let (x0, x1) = slider_track(area, caps);
    let percent = format!("{}%", (f64::from(volume) * 100.0).round() as u32);
    // The line the track is on, and the one the words are on.
    let (words_y, track_y, words_right) = if two_line(area, caps) {
        (
            area.y + caps * 0.6,
            area.y + caps * 1.6,
            area.x + area.w - caps * 0.3,
        )
    } else {
        (
            area.centre()[1],
            area.centre()[1],
            area.x + area.w - caps * 0.3,
        )
    };
    text_at(
        painter,
        label,
        (area.x + caps * 0.6, words_y),
        caps * 0.85,
        text,
        if two_line(area, caps) {
            area.w - caps * 3.2
        } else {
            caps * (SLIDER_LABEL - 0.7)
        },
    );
    text_right(painter, &percent, (words_right, words_y), caps * 0.8, dim);
    let thickness = caps * 0.14;
    let track = |from: f32, to: f32, color: Color32| {
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(from, track_y - thickness),
                egui::pos2(to, track_y + thickness),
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
        egui::pos2(knob, track_y),
        caps * 0.38,
        highlight,
        egui::Stroke::new(1.0, highlight.gamma_multiply(0.7)),
    );
}

/// Draws the menu on the picture: the rest of the picture dimmed, the panel and its rows.
pub fn paint(painter: &egui::Painter, frame: &PauseFrame, size: [f32; 2], theme: &Theme) {
    if !(size[0].is_finite() && size[1].is_finite()) || size[0] <= 0.0 || size[1] <= 0.0 {
        return;
    }
    let view = &frame.view;
    let placed = place(view, size, theme);
    let caps = placed.caps;
    let row_h = caps * ROW_OVER_CAPS;
    let text = color32(theme.chrome(Chrome::Text, TEXT));
    let dim = color32(theme.chrome(Chrome::Dim, DIM));
    let highlight = Color32::from_rgb(HIGHLIGHT[0], HIGHLIGHT[1], HIGHLIGHT[2]);
    let round = caps * 0.35;
    let edge = egui::Stroke::new(1.0, dim.gamma_multiply(0.6));
    painter.rect_filled(
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size[0], size[1])),
        0.0,
        Color32::from_black_alpha(90),
    );
    painter.rect_filled(placed.panel.rect(), round, color32(theme.panel()));
    painter.rect_stroke(placed.panel.rect(), round, edge, egui::StrokeKind::Inside);
    let left = placed.panel.x + caps * 0.8;
    // The title.
    text_at(
        painter,
        view.text("menu.paused"),
        (left, placed.panel.y + row_h * 0.85),
        caps * 1.5,
        text,
        placed.panel.w,
    );
    // A row that takes a click: lit while the pointer is on it, and while it waits for a key.
    let button = |label: &str, area: &Area, waiting: bool, ink: Color32| {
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
                ink,
                area.w,
            );
        }
    };
    // A heading's words are the middle of its band; a note ("1-14 of 66") ends the band at
    // the right, and the heading keeps clear of it. Both are small, so that at every text
    // size up to 150 % the words of the longest heading and its note fit side by side.
    let heading = |label: &str, column: &Area, top: f32, note: &str| {
        let mid = top + caps * HEADING_CAPS * 0.5;
        let note_w = if note.is_empty() {
            0.0
        } else {
            text_right(
                painter,
                note,
                (column.x + column.w, mid),
                caps * HEADING_NOTE,
                dim,
            )
        };
        text_at(
            painter,
            label,
            (column.x, mid),
            caps * HEADING_NOTE,
            dim,
            column.w - note_w - caps * 0.5,
        );
    };
    // A chosen row: a lit dot before its words, the words in the highlight.
    let chosen_row = |area: &Area, chosen: bool, label: &str| {
        if hovered(frame.pointer, area) {
            painter.rect_filled(area.rect(), round, rgba(HOVER));
        }
        let centre = [area.x + caps * 0.7, area.centre()[1]];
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
            label,
            (area.x + caps * 1.6, area.centre()[1]),
            caps,
            if chosen { highlight } else { text },
            area.w - caps * 1.6,
        );
    };
    let left_column = column(&placed.panel, caps, 0);
    let middle_column = column(&placed.panel, caps, 1);
    let right_column = column(&placed.panel, caps, 2);
    let headings = placed.headings;
    button(view.text("menu.resume"), &placed.resume, false, text);
    // The HUD profiles: the one in use marked.
    heading(
        view.text("menu.hud_profile"),
        &left_column,
        headings.profiles,
        "",
    );
    for ((id, area), profile) in placed.profiles.iter().zip(&view.profiles) {
        chosen_row(area, *id == view.current, &profile.name);
    }
    // The languages: the system's, then the ones the packs give; the one in use marked.
    heading(
        view.text("menu.language"),
        &left_column,
        headings.languages,
        "",
    );
    let settings = &view.settings;
    for (lang, area) in &placed.languages {
        let chosen = settings.lang.as_deref() == lang.as_deref();
        let label = lang
            .clone()
            .unwrap_or_else(|| view.text("menu.system").to_string());
        chosen_row(area, chosen, &label);
    }
    // The settings, each block with its heading: the text size, the colours, reduced motion,
    // one row a click steps to the next choice of; then the volumes, a slider a bus, its label
    // by key in the language in use, its knob where the volume is.
    for block in &placed.settings {
        match block.kind {
            Setting::TextSize => {
                heading(
                    view.text("menu.text_size"),
                    &middle_column,
                    block.heading_top,
                    "",
                );
                if let Some((_, area)) = block.rows.first() {
                    let percent = format!("{:.0}", settings.ui_scale * 100.0);
                    button(
                        &view.text_with("menu.percent", "percent", &percent),
                        area,
                        false,
                        text,
                    );
                }
            }
            Setting::Colours => {
                // The palette, with a swatch of what it makes of friend and foe; a click
                // steps on.
                heading(
                    view.text("menu.colours"),
                    &middle_column,
                    block.heading_top,
                    "",
                );
                let Some(&(_, area)) = block.rows.first() else {
                    continue;
                };
                let palette = Palette::parse(&settings.palette).unwrap_or_default();
                let colors = palette.colors();
                let swatch = caps * 0.5;
                let mut x = area.x + caps * 0.5;
                for role in SWATCH_ROLES {
                    let [r, g, b, _] = colors.role(role, 1.0);
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(x, area.centre()[1] - swatch * 0.5),
                            egui::vec2(swatch, swatch),
                        ),
                        swatch * 0.2,
                        color32([r, g, b, 1.0]),
                    );
                    x += swatch * 1.1;
                }
                button(
                    view.text(&format!("palette.{}", palette.name())),
                    &Area {
                        x: area.x + swatch * 2.6,
                        w: area.w - swatch * 2.6,
                        ..area
                    },
                    false,
                    text,
                );
            }
            Setting::ReduceMotion => {
                heading(
                    view.text("menu.reduce_motion"),
                    &middle_column,
                    block.heading_top,
                    "",
                );
                button(
                    view.text(if settings.reduce_motion {
                        "menu.on"
                    } else {
                        "menu.off"
                    }),
                    block.rows.first().map_or(&placed.quit, |(_, area)| area),
                    false,
                    text,
                );
            }
            Setting::Volume => {
                heading(
                    view.text("menu.volume"),
                    &middle_column,
                    block.heading_top,
                    "",
                );
                for ((_, area), mix) in block.rows.iter().zip(&view.mixer) {
                    slider(
                        painter,
                        area,
                        &mix.label,
                        mix.volume,
                        caps,
                        (text, dim, highlight),
                    );
                }
            }
        }
    }
    // The controls, as far as the list is scrolled; the action whose key is being pressed
    // waits in its row.
    let total = placed.list.total;
    let note = if total == 0 {
        view.text("menu.no_controls").to_string()
    } else {
        view.text_with(
            "menu.showing",
            "first",
            &(placed.list.first + 1).to_string(),
        )
        .replace(
            "{last}",
            &(placed.list.first + placed.list.fits)
                .min(total)
                .to_string(),
        )
        .replace("{total}", &total.to_string())
    };
    heading(
        view.text("menu.controls"),
        &right_column,
        headings.controls,
        &note,
    );
    for (id, area) in &placed.actions {
        let Some(action) = view.actions.iter().find(|a| &a.id == id) else {
            continue;
        };
        let waiting = view.rebinding.as_deref() == Some(id.as_str());
        let keys = if action.keys.is_empty() {
            view.text("menu.not_bound").to_string()
        } else {
            action.keys.join(" / ")
        };
        button("", area, waiting, text);
        let mid = area.centre()[1];
        // The keys have most of the row; a longer list is cut, and never runs over its label.
        let keys_w = text_right_cut(
            painter,
            if waiting {
                view.text("menu.press_key")
            } else {
                &keys
            },
            (area.x + area.w - caps * 0.6, mid),
            caps,
            if waiting { highlight } else { dim },
            area.w * KEYS_SHARE,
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
        text_sentence(
            painter,
            refusal,
            (placed.refusal.x, placed.refusal.centre()[1]),
            caps * 0.85,
            Color32::from_rgb(REFUSAL[0], REFUSAL[1], REFUSAL[2]),
            placed.refusal.w,
        );
    }
    button(view.text("menu.quit"), &placed.quit, false, text);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use gamecraft_project::pause_ui::{ActionRow, MixRow, ProfileRow, SettingsView};

    /// The engine's words of a language.
    fn words(lang: &str) -> gamecraft_project::locale::Table {
        gamecraft_project::locale::Catalog::engine()
            .table(lang)
            .unwrap_or_default()
    }

    fn view() -> PauseView {
        PauseView {
            screen: "pause".into(),
            profiles: (0..7)
                .map(|i| ProfileRow {
                    id: format!("p{i}"),
                    name: format!("Profile {i}"),
                    pack: None,
                })
                .collect(),
            current: "p1".into(),
            default: None,
            actions: (0..30)
                .map(|i| ActionRow {
                    id: format!("a{i}"),
                    label: format!("Action {i}"),
                    group: "g".into(),
                    keys: vec!["F".into()],
                })
                .collect(),
            rebinding: None,
            refusal: Some("refused".into()),
            mixer: gamecraft_project::pause_ui::MIXER
                .iter()
                .enumerate()
                .map(|(i, (bus, _))| MixRow {
                    bus: (*bus).into(),
                    label: words("en")
                        .get(&format!("menu.volume.{bus}"))
                        .cloned()
                        .unwrap_or_default(),
                    volume: 0.25 * i as f64,
                })
                .collect(),
            scroll: 2,
            settings: SettingsView {
                lang: Some("nl-BE".into()),
                lang_in_use: "nl-BE".into(),
                languages: vec!["de".into(), "en".into(), "fr".into(), "nl-BE".into()],
                ui_scale: 1.0,
                ui_scale_choices: vec![1.0],
                palette: "default".into(),
                palettes: Palette::ALL.iter().map(|p| p.name().to_string()).collect(),
                reduce_motion: false,
            },
            texts: gamecraft_project::locale::Catalog::engine()
                .table("en")
                .unwrap_or_default(),
        }
    }

    #[test]
    fn every_row_is_hit_and_the_columns_stay_inside_the_panel() {
        let mut view = view();
        for size in [[1280.0, 720.0], [640.0, 360.0], [1920.0, 1080.0]] {
            for (theme, profiles, languages, settings_drawn) in [
                (Theme::default(), 5, 5, 4),
                (Theme::new(Palette::Default, 1.5), 3, 2, 4),
                // At 200 % the scroll is 2: the settings column shows the block the scroll
                // reaches, the volumes on two lines (all four do not fit).
                (Theme::new(Palette::Default, 2.0), 0, 3, 1),
            ] {
                let placed = place(&view, size, &theme);
                assert_eq!(placed.profiles.len(), profiles, "{size:?} {theme:?}");
                assert_eq!(placed.languages.len(), languages, "{size:?} {theme:?}");
                assert!(placed.list.fits >= 2, "{size:?} {:?}", placed.list);
                let centre = |a: &Area| [a.x + a.w * 0.5, a.y + a.h * 0.5];
                let hits = [(placed.resume, Target::Resume), (placed.quit, Target::Quit)];
                for (area, expect) in hits {
                    assert!(
                        area.x >= placed.panel.x
                            && area.x + area.w <= placed.panel.x + placed.panel.w + 0.01
                    );
                    assert!(
                        area.y >= placed.panel.y
                            && area.y + area.h <= placed.panel.y + placed.panel.h + 0.01,
                        "{size:?} {area:?}"
                    );
                    assert_eq!(placed.hit(centre(&area)), Some(expect));
                }
                if let Some((id, area)) = placed.profiles.first() {
                    assert_eq!(placed.hit(centre(area)), Some(Target::Profile(id.clone())));
                }
                // The system's language first, then the chosen one when it would fall off.
                assert_eq!(
                    placed.hit(centre(&placed.languages[0].1)),
                    Some(Target::Language(None))
                );
                let tags: Vec<Option<String>> =
                    placed.languages.iter().map(|(l, _)| l.clone()).collect();
                assert!(tags.contains(&Some("nl-BE".into())), "{tags:?}");
                // The settings column: its blocks as the scroll and the size leave room.
                assert_eq!(placed.settings.len(), settings_drawn, "{size:?} {theme:?}");
                assert_eq!(placed.settings_list.total, 4);
                for block in &placed.settings {
                    let expect = match block.kind {
                        Setting::TextSize => Target::TextSize,
                        Setting::Colours => Target::Colours,
                        Setting::ReduceMotion => Target::ReduceMotion,
                        Setting::Volume => Target::Mixer("master".into()),
                    };
                    assert_eq!(
                        placed.hit(centre(&block.rows[0].1)),
                        Some(expect),
                        "{block:?}"
                    );
                }
                if let Some(volume) = placed.settings_block(Setting::Volume) {
                    assert_eq!(volume.rows.len(), 4);
                    for (bus, area) in &volume.rows {
                        let (x0, x1) = slider_track(area, placed.caps);
                        let mid = area.centre()[1];
                        assert_eq!(placed.slider_volume(bus, [x0, mid]), Some(0.0));
                        assert_eq!(
                            placed.slider_volume(bus, [x1, mid]),
                            Some(1.0),
                            "{size:?} {theme:?} {bus} {area:?} {x0} {x1} {mid}"
                        );
                        let half = placed.slider_volume(bus, [(x0 + x1) * 0.5, mid]).unwrap();
                        assert!((half - 0.5).abs() < 0.01, "{half}");
                        assert_eq!(
                            placed.hit([(x0 + x1) * 0.5, mid]),
                            Some(Target::Mixer(bus.clone()))
                        );
                    }
                    assert_eq!(placed.slider_volume("nope", [0.0, 0.0]), None);
                    assert_eq!(
                        placed.slider_volume("master", [0.0, 0.0]),
                        None,
                        "off the slider"
                    );
                }
                // Nothing of the columns crosses into the foot: the last rows end above it.
                let foot = placed.refusal.y.min(placed.quit.y);
                for area in placed
                    .languages
                    .iter()
                    .map(|(_, area)| area)
                    .chain(placed.actions.iter().map(|(_, area)| area))
                    .chain(
                        placed
                            .settings
                            .iter()
                            .flat_map(|b| b.rows.iter().map(|(_, a)| a)),
                    )
                {
                    assert!(
                        area.y + area.h <= foot + 0.01,
                        "{size:?} {theme:?} {area:?}"
                    );
                }
                if let Some((_, last)) = placed.profiles.last() {
                    assert!(last.y + last.h <= foot + 0.01, "{size:?} {theme:?}");
                }
                // The first block starts level with Resume; a heading's band after it lies
                // between the row above and the row below it.
                let mut below = placed
                    .settings
                    .first()
                    .map_or(placed.resume.y, |block| block.heading_top);
                for block in &placed.settings {
                    assert!(
                        block.heading_top >= below - 0.01,
                        "{size:?} {theme:?} {block:?}"
                    );
                    below = block.rows.last().map_or(below, |(_, a)| a.y + a.h);
                }
                assert_eq!(
                    placed.hit(centre(&placed.actions[0].1)),
                    Some(Target::Action("a2".into())),
                    "the list starts at the scroll"
                );
                assert_eq!(placed.hit([0.0, 0.0]), None, "outside the panel");
                // The columns do not overlap: the left ends before the middle begins, the
                // middle before the right.
                let middle = column(&placed.panel, placed.caps, 1);
                assert!(placed.resume.x + placed.resume.w <= middle.x + 0.01);
                assert!(middle.x + middle.w <= placed.quit.x + 0.01);
                // The refusal line sits just over Quit (it may touch its top edge), under the list.
                assert!(
                    placed.refusal.y + placed.refusal.h <= placed.quit.y + placed.resume.h * 0.06
                );
                if let Some((_, last)) = placed.actions.last() {
                    assert!(
                        last.y + last.h <= placed.refusal.y + 0.01,
                        "{size:?} {last:?}"
                    );
                }
            }
        }
        // At 200 % without a scroll the three settings show and the volumes do not; one notch
        // of the wheel brings the volumes alone, each on two lines.
        view.scroll = 0;
        let big = Theme::new(Palette::Default, 2.0);
        let placed = place(&view, [1280.0, 720.0], &big);
        let kinds: Vec<Setting> = placed.settings.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            [Setting::TextSize, Setting::Colours, Setting::ReduceMotion]
        );
        assert!(placed.settings_block(Setting::Volume).is_none());
        view.scroll = 1;
        let placed = place(&view, [1280.0, 720.0], &big);
        let kinds: Vec<Setting> = placed.settings.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [Setting::Volume], "the last block is reached");
        let volume = placed.settings_block(Setting::Volume).unwrap();
        assert_eq!(volume.rows.len(), 4);
        for (_, area) in &volume.rows {
            assert!(two_line(area, placed.caps), "{area:?}");
            assert!((area.h - placed.caps * SLIDER_TWO_LINE_OVER_CAPS).abs() < 0.01);
        }
        // At every size up to 150 % the wheel leaves the settings column alone.
        view.scroll = 40;
        for scale in [0.75, 1.0, 1.25, 1.5] {
            let placed = place(&view, [1280.0, 720.0], &Theme::new(Palette::Default, scale));
            assert_eq!(placed.settings.len(), 4, "{scale}");
            assert_eq!(placed.settings_list.first, 0, "{scale}");
        }
    }

    #[test]
    fn the_words_come_by_key_in_the_language_of_the_view() {
        let mut view = view();
        let theme = Theme::default();
        let ctx = egui::Context::default();
        let size = [1280.0, 720.0];
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(size[0], size[1]),
            )),
            ..Default::default()
        };
        let painted = |view: &PauseView| {
            let frame = PauseFrame {
                view: Arc::new(view.clone()),
                pointer: None,
            };
            let mut output = ctx.run_ui(input.clone(), |ui| {
                paint(&ui.painter().clone(), &frame, size, &theme);
            });
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect::<Vec<String>>()
        };
        let en = painted(&view);
        for word in [
            "Paused",
            "Resume",
            "HUD profile",
            "Language",
            "Text size",
            "Colours",
            "Default",
            "Reduce motion",
            "off",
            "Sound",
            "Master",
            "Music",
            "Effects",
            "Interface",
            "0%",
            "25%",
            "Controls",
            "Quit",
            "100 %",
            "nl-BE",
        ] {
            assert!(en.iter().any(|t| t == word), "{word}: {en:?}");
        }
        assert!(
            en.iter()
                .any(|t| t.starts_with("3-") && t.ends_with(" of 30")),
            "{en:?}"
        );
        view.texts = words("nl-BE");
        view.mixer = gamecraft_project::pause_ui::MIXER
            .iter()
            .enumerate()
            .map(|(i, (bus, _))| MixRow {
                bus: (*bus).into(),
                label: words("nl-BE")
                    .get(&format!("menu.volume.{bus}"))
                    .cloned()
                    .unwrap_or_default(),
                volume: 0.25 * i as f64,
            })
            .collect();
        let nl = painted(&view);
        for word in [
            "Gepauzeerd",
            "Verder spelen",
            "Taal",
            "Tekstgrootte",
            "Kleuren",
            "Standaard",
            "Minder beweging",
            "Geluid",
            "Hoofdvolume",
            "Muziek",
            "Effecten",
            "Interface",
            "0%",
            "75%",
            "Besturing",
            "Afsluiten",
        ] {
            assert!(nl.iter().any(|t| t == word), "{word}: {nl:?}");
        }
        // The same words at 150 % and at 200 %, where the sliders take two lines: no label
        // or value is cut.
        for scale in [1.5, 2.0] {
            let theme = Theme::new(Palette::Default, scale);
            let mut big = view.clone();
            big.scroll = u32::MAX;
            let frame = PauseFrame {
                view: Arc::new(big),
                pointer: None,
            };
            let mut output = ctx.run_ui(input.clone(), |ui| {
                paint(&ui.painter().clone(), &frame, size, &theme);
            });
            output.textures_delta.clear();
            let texts: Vec<String> = std::mem::take(&mut output.shapes)
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            for word in [
                "Hoofdvolume",
                "Muziek",
                "Effecten",
                "Interface",
                "0%",
                "75%",
            ] {
                assert!(texts.iter().any(|t| t == word), "{scale} {word}: {texts:?}");
            }
            if scale < 2.0 {
                // At 150 % nothing of the menu is cut; at 200 % the headings of the lists
                // are, for their notes take the column's width.
                assert!(texts.iter().all(|t| !t.contains('…')), "{scale}: {texts:?}");
            }
        }
    }
}
