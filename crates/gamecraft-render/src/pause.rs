//! Draws the pause menu over the frame (`docs/design/ui.md`): what the menu shows
//! ([`gamecraft_project::pause_ui::PauseView`], worked out by the engine and the host without
//! pixels) laid out on the picture, so a window and a headless picture draw the same menu.
//!
//! [`place`] lays the menu out on a picture, pure and without egui: the panel, its title, and
//! three columns of rows, each a rectangle in pixels. The left: Resume, the HUD profiles and
//! the languages, as many rows as the text size leaves room for. The middle: the text size,
//! the colour palette and reduced motion (`docs/design/locale.md`), each one row a click
//! steps to the next choice of. The right: the controls list as far as it is scrolled, over
//! the line of the refusal and Quit. [`paint`] draws exactly those rectangles with egui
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
    /// The row of the text size.
    pub text_size: Area,
    /// The row of the colour palette.
    pub colours: Area,
    /// The row of reduced motion.
    pub reduce_motion: Area,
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
    pub text_size: f32,
    pub colours: f32,
    pub motion: f32,
    pub controls: f32,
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
        if self.text_size.contains(at) {
            return Some(Target::TextSize);
        }
        if self.colours.contains(at) {
            return Some(Target::Colours);
        }
        if self.reduce_motion.contains(at) {
            return Some(Target::ReduceMotion);
        }
        self.actions
            .iter()
            .find(|(_, area)| area.contains(at))
            .map(|(id, _)| Target::Action(id.clone()))
    }
}

/// One frame of the menu: what it shows and where the pointer is on the picture, if it is.
#[derive(Clone)]
pub struct PauseFrame {
    pub view: Arc<PauseView>,
    pub pointer: Option<[f32; 2]>,
}

/// Lays the menu out on a picture of `size` pixels: the panel, and under its title three
/// columns of rows as wide as each other, over a foot with the refusal line (across the
/// panel) and Quit. A list longer than its place starts at the menu's `scroll`. Every row is
/// one [`ROW_OVER_CAPS`] tall over the capitals, which grow with the text size of `theme`;
/// the lists of the left column show as many rows as that leaves room for above the foot,
/// the HUD profiles at most [`MAX_PROFILE_ROWS`] and the languages at most the system's and
/// [`MAX_LANGUAGE_ROWS`] others; with fewer than three rows left the profiles give way
/// entirely; nothing crosses into the foot.
pub fn place(view: &PauseView, size: [f32; 2], theme: &Theme) -> Placed {
    let caps = CAPS * theme.ui_scale.max(0.5) * size[1];
    let row_h = caps * ROW_OVER_CAPS;
    let heading_h = caps * HEADING_CAPS;
    let panel = Area {
        x: 0.12 * size[0],
        y: 0.06 * size[1],
        h: 0.88 * size[1],
        w: 0.76 * size[0],
    };
    let inset = caps * 0.8;
    let column_w = panel.w / 3.0;
    let column = |n: usize| Area {
        x: panel.x + column_w * n as f32 + inset * 0.5,
        y: panel.y,
        w: column_w - inset,
        h: panel.h,
    };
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

    // The middle column: the text size, the palette, reduced motion, one row each.
    let middle = column(1);
    let text_size_top = lists_top;
    let mut y = text_size_top + heading_h;
    let text_size = row(middle, y);
    y += row_h + caps * HEADING_GAP;
    let colours_top = y;
    y += heading_h;
    let colours = row(middle, y);
    y += row_h + caps * HEADING_GAP;
    let motion_top = y;
    y += heading_h;
    let reduce_motion = row(middle, y);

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
        text_size,
        colours,
        reduce_motion,
        list,
        actions,
        refusal,
        quit,
        headings: Headings {
            profiles: profiles_top,
            languages: languages_top,
            text_size: text_size_top,
            colours: colours_top,
            motion: motion_top,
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
    // the right, and the heading keeps clear of it.
    let heading = |label: &str, column: &Area, top: f32, note: &str| {
        let mid = top + caps * HEADING_CAPS * 0.5;
        let note_w = if note.is_empty() {
            0.0
        } else {
            text_right(painter, note, (column.x + column.w, mid), caps * 0.85, dim)
        };
        text_at(
            painter,
            label,
            (column.x, mid),
            caps * 0.85,
            dim,
            column.w - note_w - caps * 0.6,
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
    let column_of = |first: &Area| Area {
        x: first.x,
        y: placed.panel.y,
        w: first.w,
        h: placed.panel.h,
    };
    let left_column = column_of(&placed.resume);
    let middle_column = column_of(&placed.text_size);
    let right_column = column_of(&placed.quit);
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
    // The text size: a click steps to the next size.
    heading(
        view.text("menu.text_size"),
        &middle_column,
        headings.text_size,
        "",
    );
    let percent = format!("{:.0}", settings.ui_scale * 100.0);
    button(
        &view.text_with("menu.percent", "percent", &percent),
        &placed.text_size,
        false,
        text,
    );
    // The palette, with a swatch of what it makes of friend and foe; a click steps on.
    heading(
        view.text("menu.colours"),
        &middle_column,
        headings.colours,
        "",
    );
    let palette = Palette::parse(&settings.palette).unwrap_or_default();
    let colors = palette.colors();
    let swatch = caps * 0.5;
    let mut x = placed.colours.x + caps * 0.5;
    for role in SWATCH_ROLES {
        let [r, g, b, _] = colors.role(role, 1.0);
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(x, placed.colours.centre()[1] - swatch * 0.5),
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
            x: placed.colours.x + swatch * 2.6,
            w: placed.colours.w - swatch * 2.6,
            ..placed.colours
        },
        false,
        text,
    );
    // Reduced motion: on or off.
    heading(
        view.text("menu.reduce_motion"),
        &middle_column,
        headings.motion,
        "",
    );
    button(
        view.text(if settings.reduce_motion {
            "menu.on"
        } else {
            "menu.off"
        }),
        &placed.reduce_motion,
        false,
        text,
    );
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
    use gamecraft_project::pause_ui::{ActionRow, ProfileRow, SettingsView};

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
        let view = view();
        for size in [[1280.0, 720.0], [640.0, 360.0], [1920.0, 1080.0]] {
            for (theme, profiles, languages) in [
                (Theme::default(), 5, 5),
                (Theme::new(Palette::Default, 1.5), 3, 2),
                (Theme::new(Palette::Default, 2.0), 0, 3),
            ] {
                let placed = place(&view, size, &theme);
                assert_eq!(placed.profiles.len(), profiles, "{size:?} {theme:?}");
                assert_eq!(placed.languages.len(), languages, "{size:?} {theme:?}");
                assert!(placed.list.fits >= 2, "{size:?} {:?}", placed.list);
                let centre = |a: &Area| [a.x + a.w * 0.5, a.y + a.h * 0.5];
                let hits = [
                    (placed.resume, Target::Resume),
                    (placed.quit, Target::Quit),
                    (placed.text_size, Target::TextSize),
                    (placed.colours, Target::Colours),
                    (placed.reduce_motion, Target::ReduceMotion),
                ];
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
                // Nothing of the columns crosses into the foot: the last rows end above it.
                let foot = placed.refusal.y.min(placed.quit.y);
                for area in placed
                    .languages
                    .iter()
                    .map(|(_, area)| area)
                    .chain(placed.actions.iter().map(|(_, area)| area))
                {
                    assert!(
                        area.y + area.h <= foot + 0.01,
                        "{size:?} {theme:?} {area:?}"
                    );
                }
                assert!(placed.reduce_motion.y + placed.reduce_motion.h <= foot + 0.01);
                if let Some((_, last)) = placed.profiles.last() {
                    assert!(last.y + last.h <= foot + 0.01, "{size:?} {theme:?}");
                }
                // A heading's band lies between the row above and the row below it.
                assert!(placed.headings.text_size >= placed.resume.y - 0.01);
                assert!(placed.headings.colours >= placed.text_size.y + placed.text_size.h - 0.01);
                assert!(placed.headings.motion >= placed.colours.y + placed.colours.h - 0.01);
                assert_eq!(
                    placed.hit(centre(&placed.actions[0].1)),
                    Some(Target::Action("a2".into())),
                    "the list starts at the scroll"
                );
                assert_eq!(placed.hit([0.0, 0.0]), None, "outside the panel");
                // The columns do not overlap: the left ends before the middle begins.
                assert!(placed.resume.x + placed.resume.w <= placed.text_size.x + 0.01);
                assert!(placed.text_size.x + placed.text_size.w <= placed.quit.x + 0.01);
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
        view.texts = gamecraft_project::locale::Catalog::engine()
            .table("nl-BE")
            .unwrap_or_default();
        let nl = painted(&view);
        for word in [
            "Gepauzeerd",
            "Verder spelen",
            "Taal",
            "Tekstgrootte",
            "Kleuren",
            "Standaard",
            "Minder beweging",
            "Besturing",
            "Afsluiten",
        ] {
            assert!(nl.iter().any(|t| t == word), "{word}: {nl:?}");
        }
    }
}
