//! Draws the inventory screen over the frame (`docs/design/ui.md`): what the screen shows
//! ([`gamecraft_project::inventory_ui::ScreenView`], worked out by the engine without pixels)
//! laid out by the pack's layout, so a window and a headless picture draw the same screen.
//!
//! [`place`] lays the screen out on a picture, pure and without egui: the two panes, the
//! slot boxes on the silhouette, the rows of the lists, the moves under way and the refusal
//! line, each a rectangle in pixels. How many rows a pane's list shows and how far it scrolls
//! are the engine's rules too (`gamecraft_project::inventory_ui::{rows_shown, scroll_max}`),
//! so a window, a headless picture and `ui.act` keep the same scroll (2026-12-08). A slot the
//! layout draws in a box is a list of its own, with a scroll of its own: the engine says what
//! the box shows ([`gamecraft_project::inventory_ui::SlotView::window`]) by the same rule
//! ([`box_rows`]), and the picture draws
//! the signs of what the box leaves out. The count entry of a split is placed on the band of
//! the moves under way.
//! [`paint`] draws exactly those rectangles with egui
//! ([`crate::ui`]), and the window hit-tests the same ones ([`Placed::hit`]) to turn a drag,
//! a double click or a key into an operation of the screen. Without a layout the panes are
//! plain lists.

use crate::hud::ImageLookup;
use crate::theme::Theme;
use crate::ui::{Face, font_id, note_glyphs};
use egui::{Color32, Pos2, Rect, Stroke, StrokeKind, Vec2};
use gamecraft_project::inventory_ui::{
    ItemView, Layout, PANES_Y, Pane, PaneKind, PaneView, ROW_OVER_CAPS, ScreenView, SlotTarget,
    TITLE_ROWS, box_rows, rows_shown, scroll_max,
};
use gamecraft_project::locale::Translate;
use gamecraft_project::palette::Chrome;
use std::sync::Arc;

/// The font's em size over the height of its capitals.
pub(crate) const EM_OVER_CAPS: f32 = 1.4;
/// The panes on the picture, shares of its width: own left, other right.
const OWN_X: [f32; 2] = [0.03, 0.49];
const OTHER_X: [f32; 2] = [0.51, 0.97];
/// The panes' top and bottom, the engine's shares of the picture's height ([`PANES_Y`], the
/// rule for the rows a list shows) in the renderer's arithmetic.
const PANES_Y_F32: [f32; 2] = [PANES_Y[0] as f32, PANES_Y[1] as f32];
/// The band of the moves under way under the panes, and the refusal's line under it.
const MOVING_Y: [f32; 2] = [0.815, 0.905];
const REFUSAL_Y: f32 = 0.935;
/// The list beside a pane's slot boxes starts at most this far into the pane (a share of its
/// width), so that it keeps some room.
const LIST_X_MAX: f32 = 0.6;
/// Most characters of a line; the rest is left out.
pub(crate) const MAX_CHARS: usize = 64;
/// Most characters of a sentence (a refusal names the command, the parameter and the nearest
/// value); the rest is left out.
pub(crate) const MAX_SENTENCE_CHARS: usize = 256;

/// A rectangle in pixels of the picture: its top left corner and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    /// Left, pixels.
    pub x: f32,
    /// Top, pixels.
    pub y: f32,
    /// Width, pixels.
    pub w: f32,
    /// Height, pixels.
    pub h: f32,
}

impl Area {
    /// Whether the point `[x, y]` is inside.
    pub fn contains(&self, at: [f32; 2]) -> bool {
        at[0] >= self.x && at[0] < self.x + self.w && at[1] >= self.y && at[1] < self.y + self.h
    }

    /// The centre, pixels.
    pub fn centre(&self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }

    pub(crate) fn rect(&self) -> Rect {
        Rect::from_min_size(Pos2::new(self.x, self.y), Vec2::new(self.w, self.h))
    }
}

/// What a placed row is.
#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    /// A slot's name: a drop on it puts the item in the slot.
    Slot(SlotTarget),
    /// An item, in a slot (`slot`) or on the ground (`None`).
    Item {
        /// The item.
        item: u64,
        /// The slot it is in.
        slot: Option<SlotTarget>,
    },
    /// The rows left out ("+N more").
    More(usize),
}

/// One row of a list, or an item in a slot box, placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Where.
    pub area: Area,
    /// The pane it is in.
    pub pane: Pane,
    /// What it is.
    pub kind: RowKind,
    /// How deep it is indented, in rows of the tree.
    pub depth: u32,
}

/// What the list of a pane shows: the row it is scrolled to (the first one drawn), how many
/// rows it has, and how many of them the pane holds ([`rows_shown`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ListWindow {
    /// The first row drawn, counting the list's rows from 0.
    pub first: usize,
    /// The rows of the list.
    pub total: usize,
    /// The rows the pane holds.
    pub fits: usize,
}

impl ListWindow {
    /// How far the list can be scrolled before its last row is the last one drawn: the
    /// engine's rule too ([`scroll_max`]), where the wheel and `ui.act` stop.
    pub fn max_scroll(&self) -> usize {
        scroll_max(self.total, self.fits)
    }
}

/// A slot box of a layout, placed on its pane, with what it shows of the slot's items.
#[derive(Clone, Debug, PartialEq)]
pub struct SlotBox {
    /// Where.
    pub area: Area,
    /// The pane.
    pub pane: Pane,
    /// The slot.
    pub target: SlotTarget,
    /// What the box shows of the slot's items: the first item drawn (the scroll of the box),
    /// how many the slot holds and how many rows the box has.
    pub window: ListWindow,
}

/// A button of the count entry of a split.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitHit {
    /// Its minus: the count goes down by one.
    Minus,
    /// Its plus: the count goes up by one.
    Plus,
    /// The button that makes the split.
    Confirm,
}

/// The count entry of a split, placed: its line on the band of the moves under way and its
/// three buttons at the right of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedSplit {
    /// The whole line.
    pub area: Area,
    /// The minus.
    pub minus: Area,
    /// The plus.
    pub plus: Area,
    /// The button that makes the split.
    pub confirm: Area,
}

/// The screen laid out on a picture: everything [`paint`] draws and [`Placed::hit`] finds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    /// The picture's size, pixels.
    pub size: [f32; 2],
    /// The height of the text's capitals, pixels.
    pub caps: f32,
    /// The panes: the whole pane and its content under the title.
    pub panes: Vec<(Pane, Area, Area)>,
    /// The slot boxes.
    pub boxes: Vec<SlotBox>,
    /// What the list of each pane shows, in the panes' order.
    pub lists: Vec<(Pane, ListWindow)>,
    /// The rows: slots' names, items, in the order drawn.
    pub rows: Vec<Row>,
    /// The rows of the moves under way.
    pub moving: Vec<Area>,
    /// The refusal's line.
    pub refusal: Area,
    /// The count entry of a split, while one is open.
    pub split: Option<PlacedSplit>,
}

/// What lies under a point of the picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hit {
    /// The pane.
    pub pane: Option<Pane>,
    /// The slot whose name, box or item row is there.
    pub slot: Option<SlotTarget>,
    /// The item.
    pub item: Option<u64>,
    /// A button of the count entry of a split.
    pub split: Option<SplitHit>,
}

impl Placed {
    /// What lies at `at` (pixels of the picture): the item row or box item, the slot it is in
    /// or whose name or box it is, and the pane.
    pub fn hit(&self, at: [f32; 2]) -> Hit {
        let mut hit = Hit {
            pane: self
                .panes
                .iter()
                .find(|(_, area, _)| area.contains(at))
                .map(|(pane, _, _)| *pane),
            ..Hit::default()
        };
        if let Some(row) = self.rows.iter().find(|r| r.area.contains(at)) {
            match &row.kind {
                RowKind::Slot(target) => hit.slot = Some(target.clone()),
                RowKind::Item { item, slot } => {
                    hit.item = Some(*item);
                    hit.slot = slot.clone();
                }
                RowKind::More(_) => {}
            }
        }
        if hit.slot.is_none()
            && let Some(b) = self.boxes.iter().find(|b| b.area.contains(at))
        {
            hit.slot = Some(b.target.clone());
        }
        if let Some(split) = self.split {
            hit.split = split
                .minus
                .contains(at)
                .then_some(SplitHit::Minus)
                .or_else(|| split.plus.contains(at).then_some(SplitHit::Plus))
                .or_else(|| split.confirm.contains(at).then_some(SplitHit::Confirm));
        }
        hit
    }

    /// The box of slot `slot` of `container`, if it is placed in one.
    pub fn box_of(&self, container: u64, slot: &str) -> Option<&SlotBox> {
        self.boxes
            .iter()
            .find(|b| b.target.container == container && b.target.slot == slot)
    }

    /// The area of the row of `item` (the first placed), for a test or a tool to point at.
    pub fn item_area(&self, item: u64) -> Option<Area> {
        self.rows
            .iter()
            .find(|r| matches!(&r.kind, RowKind::Item { item: i, .. } if *i == item))
            .map(|r| r.area)
    }

    /// The area of slot `slot` of `container`: its box, else its name's row.
    pub fn slot_area(&self, container: u64, slot: &str) -> Option<Area> {
        self.boxes
            .iter()
            .find(|b| b.target.container == container && b.target.slot == slot)
            .map(|b| b.area)
            .or_else(|| {
                self.rows
                    .iter()
                    .find(|r| {
                        matches!(&r.kind, RowKind::Slot(t)
                            if t.container == container && t.slot == slot)
                    })
                    .map(|r| r.area)
            })
    }

    /// What the list of `pane` shows.
    pub fn list(&self, pane: Pane) -> Option<ListWindow> {
        self.lists
            .iter()
            .find(|(p, _)| *p == pane)
            .map(|(_, window)| *window)
    }

    /// The content area of `pane` (under its title).
    pub fn pane_area(&self, pane: Pane) -> Option<Area> {
        self.panes
            .iter()
            .find(|(p, _, _)| *p == pane)
            .map(|(_, _, content)| *content)
    }
}

/// What to draw: the screen, its layout, and where the pointer is and what it drags.
#[derive(Clone, Debug, PartialEq)]
pub struct InventoryFrame {
    /// What the screen shows.
    pub view: Arc<ScreenView>,
    /// The pack's layout; `None` for plain lists.
    pub layout: Option<Arc<Layout>>,
    /// The pointer, pixels of the picture.
    pub pointer: Option<[f32; 2]>,
    /// The item being dragged.
    pub dragging: Option<u64>,
}

impl InventoryFrame {
    /// The layout, or plain lists.
    fn layout(&self) -> Layout {
        self.layout.as_deref().cloned().unwrap_or_default()
    }

    /// Every image to draw: the panes' backgrounds and the items' icons, each once.
    pub fn images(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(layout) = &self.layout {
            out.extend(layout.images().into_iter().map(str::to_string));
        }
        let mut add = |item: &ItemView| {
            if let Some(icon) = &item.icon
                && !out.contains(icon)
            {
                out.push(icon.clone());
            }
        };
        for pane in [&self.view.own, &self.view.other] {
            pane.ground.iter().for_each(&mut add);
            pane.slots
                .iter()
                .flat_map(|s| s.items.iter())
                .for_each(&mut add);
        }
        self.view.moving.iter().for_each(|m| add(&m.item));
        out
    }
}

fn area_of(size: [f32; 2], xs: [f32; 2], ys: [f32; 2]) -> Area {
    Area {
        x: xs[0] * size[0],
        y: ys[0] * size[1],
        w: (xs[1] - xs[0]) * size[0],
        h: (ys[1] - ys[0]) * size[1],
    }
}

/// Where a pane's list starts: the scroll, kept to the list by the engine's rule, and how many
/// rows the pane shows at once.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ListStart {
    /// The first row drawn, counting the list's rows from 0.
    scroll: usize,
    /// The rows the pane shows.
    fits: usize,
    /// The layout's text size and the player's: the rows of a slot box follow the engine's
    /// rule of them ([`box_rows`]).
    text: [f64; 2],
}

/// Lays the screen of `view` out on a picture of `size` pixels with `layout` (plain lists
/// without one); the text's size is the layout's, grown by the text size of `theme`.
pub fn place(view: &ScreenView, layout: Option<&Layout>, size: [f32; 2], theme: &Theme) -> Placed {
    let plain = Layout::default();
    let layout = layout.unwrap_or(&plain);
    let mut out = Placed {
        size,
        ..Placed::default()
    };
    if !(size[0] > 0.0 && size[1] > 0.0 && size[0].is_finite() && size[1].is_finite()) {
        return out;
    }
    let caps = (theme.scale(layout.text_size as f32) * size[1]).max(1.0);
    out.caps = caps;
    let row_h = caps * ROW_OVER_CAPS as f32;
    // The rows a pane's list shows at once are the engine's rule, from the layout's text and
    // the player's text size (the picture's size plays no part in it), and never more than the
    // pixels of the pane hold (a picture too small for its text).
    let fits = rows_shown(layout.text_size, f64::from(theme.ui_scale));
    // Each pane's scroll as the engine keeps it: a scroll a shrunken list left behind draws
    // the last rows that fit, as the engine's answer says.
    let kept = view.scroll_kept(view.scroll, Some(layout), f64::from(theme.ui_scale));
    for (pane, xs) in [(Pane::Own, OWN_X), (Pane::Other, OTHER_X)] {
        let whole = area_of(size, xs, PANES_Y_F32);
        let title_h = row_h * TITLE_ROWS as f32;
        let content = Area {
            x: whole.x,
            y: whole.y + title_h,
            w: whole.w,
            h: (whole.h - title_h).max(0.0),
        };
        out.panes.push((pane, whole, content));
        let room = (content.h / row_h).floor().max(0.0) as usize;
        place_pane(
            &mut out,
            view.pane(pane),
            pane,
            layout.pane(pane).slot_boxes.iter(),
            content,
            row_h,
            ListStart {
                scroll: kept.get(pane) as usize,
                fits: fits.min(room),
                text: [layout.text_size, f64::from(theme.ui_scale)],
            },
        );
    }
    let band = area_of(size, [OWN_X[0], OTHER_X[1]], MOVING_Y);
    // The count entry of a split takes the last row of the band of the moves under way: the
    // moves show in the rows above it, as many as are left (none when the band has but one).
    let rows_in_band = (band.h / row_h).floor().max(0.0) as usize;
    let last_row = Area {
        x: band.x,
        y: band.y + band.h - row_h,
        w: band.w,
        h: row_h,
    };
    let entry = view.split.is_some().then_some(last_row);
    let fits = entry
        .as_ref()
        .map_or(rows_in_band, |_| rows_in_band.saturating_sub(1));
    for i in 0..view.moving.len().min(fits) {
        out.moving.push(Area {
            x: band.x,
            y: band.y + row_h * i as f32,
            w: band.w,
            h: row_h,
        });
    }
    if let Some(line) = entry {
        let side = row_h * 0.8;
        let gap = caps * 0.3;
        let confirm = Area {
            x: line.x + line.w - caps * 5.0,
            y: line.y + (row_h - side) * 0.5,
            w: caps * 5.0,
            h: side,
        };
        let plus = Area {
            x: confirm.x - gap - side,
            w: side,
            ..confirm
        };
        let minus = Area {
            x: plus.x - gap - side,
            w: side,
            ..confirm
        };
        out.split = Some(PlacedSplit {
            area: line,
            minus,
            plus,
            confirm,
        });
    }
    out.refusal = Area {
        x: band.x,
        y: REFUSAL_Y * size[1] - row_h * 0.5,
        w: band.w,
        h: row_h,
    };
    out
}

fn place_pane<'a>(
    out: &mut Placed,
    view: &PaneView,
    pane: Pane,
    boxes: impl Iterator<Item = (&'a String, &'a [f64; 4])>,
    content: Area,
    row_h: f32,
    start: ListStart,
) {
    let ListStart { scroll, fits, text } = start;
    // The boxes of the slots of the pane's top container, on the background.
    let mut boxed: Vec<String> = Vec::new();
    let mut right = 0.0_f32;
    if view.kind == PaneKind::Container
        && let Some(entity) = view.entity
    {
        for (name, [x, y, w, h]) in boxes {
            let Some(slot) = view
                .slots
                .iter()
                .find(|s| s.depth == 0 && s.container == entity && &s.slot == name)
            else {
                continue;
            };
            let area = Area {
                x: content.x + *x as f32 * content.w,
                y: content.y + *y as f32 * content.h,
                w: *w as f32 * content.w,
                h: *h as f32 * content.h,
            };
            right = right.max((*x + *w) as f32);
            let target = SlotTarget {
                container: entity,
                slot: name.clone(),
            };
            // What the box shows of the slot's items: as many rows as the engine's rule gives
            // its height ([`box_rows`]), never more than its pixels hold and one at least (a
            // box lower than a row still shows one item row), from the item the engine's scroll
            // of the box names ([`gamecraft_project::inventory_ui::SlotView::window`]), kept
            // as the engine keeps it. A sign above and below the box says what is left out.
            let item_h = row_h.min(area.h);
            let pixel_room = if item_h > 0.0 {
                (area.h / item_h).floor().max(1.0) as usize
            } else {
                1
            };
            let fits = box_rows(*h, text[0], text[1]).min(pixel_room);
            let total = slot.items.len();
            let first = slot
                .window
                .map_or(0, |w| w.first)
                .min(scroll_max(total, fits));
            let end = first.saturating_add(fits).min(total);
            for (i, item) in slot.items.iter().enumerate().take(end).skip(first) {
                out.rows.push(Row {
                    area: Area {
                        x: area.x,
                        y: area.y + item_h * (i - first) as f32,
                        w: area.w,
                        h: item_h,
                    },
                    pane,
                    kind: RowKind::Item {
                        item: item.id,
                        slot: Some(target.clone()),
                    },
                    depth: 0,
                });
            }
            out.boxes.push(SlotBox {
                area,
                pane,
                target,
                window: ListWindow { first, total, fits },
            });
            boxed.push(name.clone());
        }
    }
    // The list: every slot not in a box, and the ground.
    let list_x = if boxed.is_empty() {
        content.x
    } else {
        content.x + content.w * (right + 0.03).min(LIST_X_MAX)
    };
    let list_w = (content.x + content.w - list_x).max(0.0);
    let mut rows: Vec<(RowKind, u32)> = Vec::new();
    for slot in &view.slots {
        // The slots in a box are drawn in it above; the engine counts the same rows
        // (`PaneView::list_rows`).
        if !view.in_list(slot, &boxed) {
            continue;
        }
        let target = SlotTarget {
            container: slot.container,
            slot: slot.slot.clone(),
        };
        rows.push((RowKind::Slot(target.clone()), slot.depth));
        for item in &slot.items {
            rows.push((
                RowKind::Item {
                    item: item.id,
                    slot: Some(target.clone()),
                },
                slot.depth + 1,
            ));
        }
    }
    for item in &view.ground {
        rows.push((
            RowKind::Item {
                item: item.id,
                slot: None,
            },
            0,
        ));
    }
    // The list is scrolled down `scroll` rows: row `scroll` is the first one drawn. When
    // more remain below the last row that fits, that row says how many.
    let total = rows.len();
    // The scroll ends where the last row is the last one drawn (`scroll_max`, the engine's
    // rule): a scroll past it (a list that shrank under it, a text that grew) draws the rows
    // that fit from there, as the engine keeps it.
    let first = scroll.min(scroll_max(total, fits));
    let end = first.saturating_add(fits).min(total);
    out.lists.push((pane, ListWindow { first, total, fits }));
    for (i, (kind, depth)) in rows.into_iter().enumerate().take(end).skip(first) {
        let kind = if i + 1 == first + fits && total > i + 1 {
            RowKind::More(total - i)
        } else {
            kind
        };
        out.rows.push(Row {
            area: Area {
                x: list_x,
                y: content.y + row_h * (i - first) as f32,
                w: list_w,
                h: row_h,
            },
            pane,
            kind,
            depth,
        });
    }
}

pub(crate) fn color32(color: [f64; 4], scale: f32) -> Color32 {
    let byte = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (color[3].clamp(0.0, 1.0) as f32 * scale.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(byte(color[0]), byte(color[1]), byte(color[2]), a)
}

fn clipped_to(text: &str, cap: usize) -> String {
    text.chars().take(cap).collect()
}

/// The text laid out on one line at capital height `caps`, at most [`MAX_CHARS`] characters.
pub(crate) fn galley_of(
    painter: &egui::Painter,
    text: &str,
    caps: f32,
    color: Color32,
) -> Arc<egui::Galley> {
    galley_capped(painter, text, caps, color, MAX_CHARS)
}

/// [`galley_of`] with its own cap on the characters.
/// A line of at most `cap` characters laid out by egui at capital height `caps`.
pub(crate) fn galley_capped(
    painter: &egui::Painter,
    text: &str,
    caps: f32,
    color: Color32,
    cap: usize,
) -> Arc<egui::Galley> {
    galley_in(painter, text, caps, color, cap, Face::Body)
}

/// [`galley_capped`] in the font of `face`, noting the characters the pack's font lacks
/// ([`crate::ui::note_glyphs`]).
fn galley_in(
    painter: &egui::Painter,
    text: &str,
    caps: f32,
    color: Color32,
    cap: usize,
    face: Face,
) -> Arc<egui::Galley> {
    let shown = clipped_to(text, cap);
    note_glyphs(painter, &shown, face);
    painter.layout_no_wrap(shown, font_id(face, caps), color)
}

/// Half a pixel of slack: a text laid out to the width it was measured at (a row's label in
/// the font that draws it) is not cut for a rounding of that sum.
const SLACK: f32 = 0.5;

/// A line too wide for `max_w`, cut after a whole glyph so that what stays and a trailing
/// "..." (one character) fit in `max_w`: never half a glyph. Nothing when not even the ellipsis
/// fits.
fn cut_with_ellipsis(
    painter: &egui::Painter,
    text: &str,
    caps: f32,
    color: Color32,
    max_w: f32,
) -> Arc<egui::Galley> {
    cut_capped(painter, text, caps, color, max_w, MAX_CHARS)
}

/// [`cut_with_ellipsis`] with its own cap on the characters.
pub(crate) fn cut_capped(
    painter: &egui::Painter,
    text: &str,
    caps: f32,
    color: Color32,
    max_w: f32,
    cap: usize,
) -> Arc<egui::Galley> {
    cut_in(painter, text, caps, color, max_w, cap, Face::Body)
}

/// [`cut_capped`] in the font of `face`.
fn cut_in(
    painter: &egui::Painter,
    text: &str,
    caps: f32,
    color: Color32,
    max_w: f32,
    cap: usize,
    face: Face,
) -> Arc<egui::Galley> {
    let ellipsis = galley_in(painter, "\u{2026}", caps, color, cap, face);
    let room = max_w - ellipsis.size().x;
    if room <= 0.0 {
        return galley_in(painter, "", caps, color, cap, face);
    }
    let whole = galley_in(painter, text, caps, color, cap, face);
    let mut kept = String::new();
    if let Some(row) = whole.rows.first() {
        for glyph in &row.glyphs {
            if glyph.pos.x + glyph.advance_width > room {
                break;
            }
            kept.push(glyph.chr);
        }
    }
    kept.push('\u{2026}');
    galley_in(painter, &kept, caps, color, cap, face)
}

/// A line of text at capital height `caps`, its left edge at `x`, centred on `mid_y`; at most
/// `max_w` wide (cut between glyphs, ending in an ellipsis; never shrunk).
pub(crate) fn text_at(
    painter: &egui::Painter,
    text: &str,
    (x, mid_y): (f32, f32),
    caps: f32,
    color: Color32,
    max_w: f32,
) -> f32 {
    text_capped(painter, text, (x, mid_y), caps, color, max_w, MAX_CHARS)
}

/// [`text_at`] in the font of the titles ([`Face::Title`]): a screen's title.
pub(crate) fn title_at(
    painter: &egui::Painter,
    text: &str,
    (x, mid_y): (f32, f32),
    caps: f32,
    color: Color32,
    max_w: f32,
) -> f32 {
    text_in(
        painter,
        text,
        (x, mid_y),
        caps,
        color,
        max_w,
        (MAX_CHARS, Face::Title),
    )
}

/// A text wrapped by egui within `max_w` from `(x, top)`, its lines as [`Measure`](crate::menu::Measure) counts them: never cut between glyphs, and clipped at the right edge when one word is wider than `max_w`. The whole text is laid out (the menu's words are bounded by their lines, [`crate::menu`]); the lines past `max_h` are clipped away, as a picture's are past the foot. The height drawn.
pub(crate) fn text_wrapped(
    painter: &egui::Painter,
    text: &str,
    (x, top): (f32, f32),
    caps: f32,
    color: Color32,
    max_w: f32,
    max_h: f32,
) -> f32 {
    text_wrapped_in(
        painter,
        text,
        (x, top),
        caps,
        color,
        (max_w, max_h),
        Face::Body,
    )
}

/// [`text_wrapped`] in the font of `face`: the whole text laid out, the lines past `max_h` clipped away.
pub(crate) fn text_wrapped_in(
    painter: &egui::Painter,
    text: &str,
    (x, top): (f32, f32),
    caps: f32,
    color: Color32,
    (max_w, max_h): (f32, f32),
    face: Face,
) -> f32 {
    if max_w <= 0.0 || max_h <= 0.0 || text.is_empty() {
        return 0.0;
    }
    note_glyphs(painter, text, face);
    let galley = painter.layout(text.to_owned(), font_id(face, caps), color, max_w);
    let height = galley.size().y.min(max_h);
    let clip = Rect::from_min_size(Pos2::new(x, top), Vec2::new(max_w, height));
    painter
        .with_clip_rect(clip.intersect(painter.clip_rect()))
        .galley(Pos2::new(x, top), galley, color);
    height
}

/// [`text_at`] for a sentence: [`MAX_SENTENCE_CHARS`] characters at most.
pub(crate) fn text_sentence(
    painter: &egui::Painter,
    text: &str,
    (x, mid_y): (f32, f32),
    caps: f32,
    color: Color32,
    max_w: f32,
) -> f32 {
    text_capped(
        painter,
        text,
        (x, mid_y),
        caps,
        color,
        max_w,
        MAX_SENTENCE_CHARS,
    )
}

pub(crate) fn text_capped(
    painter: &egui::Painter,
    text: &str,
    at: (f32, f32),
    caps: f32,
    color: Color32,
    max_w: f32,
    cap: usize,
) -> f32 {
    text_in(painter, text, at, caps, color, max_w, (cap, Face::Body))
}

/// [`text_at`] in the font of a face, with its own cap on the characters.
fn text_in(
    painter: &egui::Painter,
    text: &str,
    (x, mid_y): (f32, f32),
    caps: f32,
    color: Color32,
    max_w: f32,
    cap_face: (usize, Face),
) -> f32 {
    let (cap, face) = cap_face;
    if max_w <= 0.0 || text.is_empty() {
        return 0.0;
    }
    let galley = galley_in(painter, text, caps, color, cap, face);
    let galley = if galley.size().x > max_w + SLACK {
        cut_in(painter, text, caps, color, max_w, cap, face)
    } else {
        galley
    };
    let at = Pos2::new(x, mid_y - galley.size().y * 0.5);
    let width = galley.size().x;
    let clip = Rect::from_min_size(
        Pos2::new(x, mid_y - caps * 2.0),
        Vec2::new(max_w, caps * 4.0),
    );
    painter
        .with_clip_rect(clip.intersect(painter.clip_rect()))
        .galley(at, galley, color);
    width.min(max_w)
}

/// Text placed at its right edge `right`, centred on `mid_y`.
pub(crate) fn text_right(
    painter: &egui::Painter,
    text: &str,
    (right, mid_y): (f32, f32),
    caps: f32,
    color: Color32,
) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let galley = galley_in(painter, text, caps, color, MAX_CHARS, Face::Body);
    let width = galley.size().x;
    painter.galley(
        Pos2::new(right - width, mid_y - galley.size().y * 0.5),
        galley,
        color,
    );
    width
}

/// [`text_right`], cut with an ellipsis when wider than `max_w` (nothing when that is too
/// little for the ellipsis); the width drawn.
pub(crate) fn text_right_cut(
    painter: &egui::Painter,
    text: &str,
    (right, mid_y): (f32, f32),
    caps: f32,
    color: Color32,
    max_w: f32,
) -> f32 {
    if text.is_empty() || max_w <= 0.0 {
        return 0.0;
    }
    let galley = galley_of(painter, text, caps, color);
    let galley = if galley.size().x > max_w + SLACK {
        cut_with_ellipsis(painter, text, caps, color, max_w)
    } else {
        galley
    };
    let width = galley.size().x;
    painter.galley(
        Pos2::new(right - width, mid_y - galley.size().y * 0.5),
        galley,
        color,
    );
    width
}

/// The label of a slot: its weapon key, its name with spaces, and the item it belongs to.
pub fn slot_label(slot: &gamecraft_project::inventory_ui::SlotView) -> String {
    let name = slot.slot.replace('_', " ");
    let name = match slot.weapon_key {
        Some(k) => format!("[{k}] {name}"),
        None => name,
    };
    match &slot.of {
        Some(of) => format!("{of}: {name}"),
        None => name,
    }
}

/// A mass as the screen says it: `1.23 kg`, by key in the language `texts` gives.
pub fn mass_text(mass_kg: f64, texts: &dyn Translate) -> String {
    texts.text(
        "inventory.kilograms",
        &[(
            "mass",
            serde_json::Value::String(format!("{:.2}", mass_kg + 0.0)),
        )],
    )
}

/// What the right of an item's row says: a magazine's feel or rounds, then its mass.
pub fn item_detail(item: &ItemView, texts: &dyn Translate) -> String {
    let mut parts: Vec<String> = item_state(item).into_iter().collect();
    parts.push(mass_text(item.mass_kg, texts));
    parts.join("   ")
}

/// A magazine's rounds (where the profile shows them) or its weight by feel.
fn item_state(item: &ItemView) -> Option<String> {
    match (item.rounds, item.capacity) {
        (Some(r), Some(c)) => Some(format!("{r}/{c}")),
        _ => item.feel.clone(),
    }
}

/// The name an item's row says: its count of a stack, its name and whether it is in the hands,
/// in the language `texts` gives. A container shown folded says how much it holds beside it
/// ([`holds_text`]), not in its name.
pub fn item_label(item: &ItemView, texts: &dyn Translate) -> String {
    let mut out = String::new();
    if item.count > 1 {
        out.push_str(&texts.text(
            "inventory.times",
            &[("count", serde_json::Value::from(item.count))],
        ));
    }
    out.push_str(&item.name);
    if item.held {
        out.push_str(&texts.text("inventory.in_hands", &[]));
    }
    out
}

/// What a folded container's row says of what it holds: `7 items`, or `empty` (the plural
/// subset has no case for zero).
fn holds_text(holds: u32, texts: &dyn Translate) -> String {
    if holds == 0 {
        return texts.text("inventory.slot_empty", &[]);
    }
    texts.text(
        "inventory.holds",
        &[("count", serde_json::Value::from(holds))],
    )
}

/// The mark of a container that folds, at the left of its row: a small triangle that points
/// right while it is folded and down while its slots show under it. Centre `at`, half `size`.
fn fold_mark(painter: &egui::Painter, at: [f32; 2], size: f32, folded: bool, color: Color32) {
    // Down is the triangle's own; right is a quarter turn clockwise.
    triangle(
        painter,
        at,
        size,
        if folded {
            -std::f32::consts::TAU / 4.0
        } else {
            0.0
        },
        color,
    );
}

/// A small filled triangle, its own pointing down, turned by `rotation`. Centre `at`, half
/// `size`.
fn triangle(painter: &egui::Painter, at: [f32; 2], size: f32, rotation: f32, color: Color32) {
    let rect = Rect::from_center_size(Pos2::new(at[0], at[1]), Vec2::splat(size * 2.0));
    painter.add(egui::Shape::rotated_triangle(rect, rotation, color));
}

/// What a slot box leaves out of the slot's items: how many are above the first one drawn and
/// how many below the last one, each `Some` where there are any.
fn box_signs(window: ListWindow) -> (Option<usize>, Option<usize>) {
    (
        (window.first > 0).then_some(window.first),
        window
            .first
            .saturating_add(window.fits)
            .lt(&window.total)
            .then(|| window.total - window.first - window.fits),
    )
}

/// One sign of a slot box on its label's line, centred on `mid_y` and ending at `right`: a
/// small triangle, up for what is above the box's list and down for what is below, with its
/// count beside it. The width it takes.
fn box_sign(
    painter: &egui::Painter,
    count: usize,
    up: bool,
    (right, mid_y): (f32, f32),
    caps: f32,
    color: Color32,
) -> f32 {
    let side = caps * 0.7;
    let used = text_right(painter, &count.to_string(), (right, mid_y), caps, color);
    triangle(
        painter,
        [right - used - caps * 0.25 - side * 0.5, mid_y],
        side * 0.5,
        if up { std::f32::consts::PI } else { 0.0 },
        color,
    );
    used + caps * 0.25 + side
}

/// A button of the count entry of a split: a filled rounded box with its label centred.
fn button(
    painter: &egui::Painter,
    area: Area,
    label: &str,
    caps: f32,
    color: Color32,
    fill: Color32,
) {
    painter.rect_filled(area.rect(), 3.0, fill);
    let galley = galley_of(painter, label, caps, color);
    let size = galley.size();
    painter.galley(
        Pos2::new(
            area.x + (area.w - size.x) * 0.5,
            area.y + (area.h - size.y) * 0.5,
        ),
        galley,
        color,
    );
}

fn find_item(view: &ScreenView, id: u64) -> Option<&ItemView> {
    [&view.own, &view.other].into_iter().find_map(|pane| {
        pane.ground.iter().find(|i| i.id == id).or_else(|| {
            pane.slots
                .iter()
                .flat_map(|s| s.items.iter())
                .find(|i| i.id == id)
        })
    })
}

fn find_slot<'a>(
    view: &'a ScreenView,
    target: &SlotTarget,
) -> Option<&'a gamecraft_project::inventory_ui::SlotView> {
    [&view.own, &view.other].into_iter().find_map(|pane| {
        pane.slots
            .iter()
            .find(|s| s.container == target.container && s.slot == target.slot)
    })
}

/// Paints the screen of `frame` on `painter`, over a picture of `size` pixels, as [`place`]
/// lays it out. `image` gives the egui texture and pixel size of a pack image (the host loaded
/// the ones of [`InventoryFrame::images`] before); the sentences of what could not be drawn
/// come back (a pane's background; an item without its icon gets a plain square). The engine's
/// own words are by key in the language `texts` gives, the text's size and the menus' chrome
/// come from `theme`.
pub fn paint(
    painter: &egui::Painter,
    frame: &InventoryFrame,
    size: [f32; 2],
    image: &mut ImageLookup,
    theme: &Theme,
    texts: &dyn Translate,
) -> Vec<String> {
    let mut problems = Vec::new();
    let layout = frame.layout();
    let placed = place(&frame.view, frame.layout.as_deref(), size, theme);
    if placed.panes.is_empty() {
        return problems;
    }
    let colors = &layout.colors;
    let caps = placed.caps;
    let text = color32(theme.chrome(Chrome::Text, colors.text), 1.0);
    let dim = color32(theme.chrome(Chrome::Dim, colors.dim), 1.0);
    let highlight = color32(colors.highlight, 1.0);
    let full = Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0], size[1]));
    // The world dims behind the screen.
    painter.rect_filled(full, 0.0, Color32::from_black_alpha(90));
    let hovered = frame.pointer.map(|at| placed.hit(at));
    for (pane, whole, content) in &placed.panes {
        painter.rect_filled(whole.rect(), 4.0, color32(colors.panel, 1.0));
        if let Some(bg) = &layout.pane(*pane).background {
            match image(bg) {
                Some((id, _)) => {
                    painter.image(
                        id,
                        content.rect(),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                None => problems.push(format!(
                    "The inventory screen's background `{bg}` was not drawn: its file was not \
                     handed to the renderer."
                )),
            }
        }
        let view = frame.view.pane(*pane);
        let title = match (*pane, view.kind) {
            (Pane::Own, _) => view.title.clone(),
            (Pane::Other, PaneKind::Ground) => texts.text("inventory.ground", &[]),
            (Pane::Other, PaneKind::Container) => view.title.clone(),
        };
        let title_mid = whole.y + (content.y - whole.y) * 0.5;
        text_at(
            painter,
            &title,
            (whole.x + caps, title_mid),
            caps * 1.15,
            text,
            whole.w * 0.6,
        );
        text_right(
            painter,
            // `+ 0.0` turns a sum of nothing (-0.0) into 0.
            &mass_text(view.mass_kg, texts),
            (whole.x + whole.w - caps, title_mid),
            caps,
            dim,
        );
        painter.line_segment(
            [
                Pos2::new(whole.x + caps * 0.5, content.y),
                Pos2::new(whole.x + whole.w - caps * 0.5, content.y),
            ],
            Stroke::new(1.0, dim),
        );
        if *pane == Pane::Other && view.ground.is_empty() && view.slots.is_empty() {
            let emptiness = if view.kind == PaneKind::Ground {
                texts.text("inventory.nothing_within_reach", &[])
            } else {
                texts.text("inventory.empty", &[])
            };
            text_at(
                painter,
                &emptiness,
                (
                    content.x + caps,
                    content.y + caps * ROW_OVER_CAPS as f32 * 0.5,
                ),
                caps,
                dim,
                content.w,
            );
        }
    }
    // The slot boxes on the silhouettes.
    for b in &placed.boxes {
        let over = hovered
            .as_ref()
            .is_some_and(|h| h.slot.as_ref() == Some(&b.target) && h.item.is_none());
        painter.rect_filled(b.area.rect(), 3.0, color32(colors.slot, 0.75));
        painter.rect_stroke(
            b.area.rect(),
            3.0,
            Stroke::new(
                if over { 2.0 } else { 1.0 },
                if over { highlight } else { dim },
            ),
            StrokeKind::Inside,
        );
        // The slot's name just above its box, keeping clear of the signs of what the box
        // leaves out of its list, and its emptiness in it while it is empty.
        let slot = find_slot(&frame.view, &b.target);
        let label = slot.map_or(b.target.slot.replace('_', " "), slot_label);
        let (label_x, label_mid) = (b.area.x + caps * 0.2, b.area.y - caps * 0.75);
        let (above, below) = box_signs(b.window);
        let mut clear = 0.0_f32;
        if let Some(n) = below {
            clear += box_sign(
                painter,
                n,
                false,
                (b.area.x + b.area.w - caps * 0.2 - clear, label_mid),
                caps * 0.75,
                dim,
            );
        }
        if let Some(n) = above {
            clear += caps * 0.4;
            clear += box_sign(
                painter,
                n,
                true,
                (b.area.x + b.area.w - caps * 0.2 - clear, label_mid),
                caps * 0.75,
                dim,
            );
        }
        text_at(
            painter,
            &label,
            (label_x, label_mid),
            caps * 0.75,
            text,
            (b.area.w - clear).max(0.0),
        );
        if slot.is_none_or(|s| s.items.is_empty()) {
            text_at(
                painter,
                &texts.text("inventory.slot_empty", &[]),
                (b.area.x + caps * 0.4, b.area.y + b.area.h * 0.5),
                caps * 0.8,
                dim,
                b.area.w - caps * 0.8,
            );
        }
    }
    // The rows.
    let row_h = caps * ROW_OVER_CAPS as f32;
    for row in &placed.rows {
        let mid = row.area.y + row.area.h * 0.5;
        let indent = caps * 1.2 * row.depth as f32;
        let x = row.area.x + caps * 0.5 + indent;
        let right = row.area.x + row.area.w - caps * 0.5;
        match &row.kind {
            RowKind::Slot(target) => {
                let over = hovered
                    .as_ref()
                    .is_some_and(|h| h.slot.as_ref() == Some(target) && h.item.is_none());
                let bar = Rect::from_min_size(
                    Pos2::new(row.area.x + indent, row.area.y + row.area.h * 0.12),
                    Vec2::new(row.area.w - indent, row.area.h * 0.76),
                );
                painter.rect_filled(bar, 2.0, color32(colors.slot, 1.0));
                if over {
                    painter.rect_stroke(bar, 2.0, Stroke::new(2.0, highlight), StrokeKind::Inside);
                }
                if let Some(slot) = find_slot(&frame.view, target) {
                    // The row's state at its right, once: "empty" for a slot without items,
                    // else how full it is where it has a limit. The label keeps clear of it.
                    let state = if slot.items.is_empty() {
                        texts.text("inventory.slot_empty", &[]).to_owned()
                    } else if let Some(max) = slot.max_count {
                        format!("{}/{}", slot.items.len(), max)
                    } else {
                        String::new()
                    };
                    let state_galley = galley_of(painter, &state, caps * 0.8, dim);
                    let gap = if state.is_empty() { 0.0 } else { caps * 0.8 };
                    painter.galley(
                        Pos2::new(
                            right - state_galley.size().x,
                            mid - state_galley.size().y * 0.5,
                        ),
                        state_galley.clone(),
                        dim,
                    );
                    text_at(
                        painter,
                        &slot_label(slot),
                        (x, mid),
                        caps * 0.85,
                        dim,
                        (right - state_galley.size().x - gap - x).max(0.0),
                    );
                }
            }
            RowKind::Item { item, .. } => {
                let Some(shown) = find_item(&frame.view, *item) else {
                    continue;
                };
                let over = hovered.as_ref().is_some_and(|h| h.item == Some(*item));
                let dragged = frame.dragging == Some(*item);
                if over || dragged {
                    painter.rect_stroke(
                        row.area.rect().shrink(1.0),
                        2.0,
                        Stroke::new(1.5, highlight),
                        StrokeKind::Inside,
                    );
                }
                let side = (row.area.h * 0.8).min(row_h * 0.8);
                // A container that folds says which way at the left of its row, and its icon
                // stands clear of the mark.
                let x = if let Some(folded) = shown.folded {
                    fold_mark(
                        painter,
                        [x + caps * 0.55, mid],
                        caps * 0.42,
                        folded,
                        if over || dragged { highlight } else { dim },
                    );
                    x + caps * 1.2
                } else {
                    x
                };
                let icon = Rect::from_min_size(Pos2::new(x, mid - side * 0.5), Vec2::splat(side));
                draw_icon(
                    painter,
                    shown,
                    icon,
                    image,
                    dim,
                    if dragged { 0.4 } else { 1.0 },
                );
                let name_x = icon.max.x + caps * 0.5;
                // The name keeps at least half the row: a long detail drops the mass, then
                // keeps only the mass.
                let room = (right - name_x - caps) * 0.5;
                let color = if dragged { dim } else { text };
                let fits = |t: &str| {
                    galley_capped(painter, t, caps * 0.8, dim, MAX_CHARS)
                        .size()
                        .x
                        <= room
                };
                // A container shown folded says how much it holds before its mass, as a
                // magazine says its rounds; a row too narrow for both keeps the count.
                let detail = if shown.folded == Some(true) {
                    let holds = holds_text(shown.holds.unwrap_or(0), texts);
                    [format!("{holds}   {}", item_detail(shown, texts)), holds]
                        .into_iter()
                        .find(|t| fits(t))
                        .unwrap_or_default()
                } else {
                    [
                        item_detail(shown, texts),
                        item_state(shown).unwrap_or_default(),
                        mass_text(shown.mass_kg, texts),
                    ]
                    .into_iter()
                    .find(|t| !t.is_empty() && fits(t))
                    .unwrap_or_default()
                };
                let used = text_right(painter, &detail, (right, mid), caps * 0.8, dim);
                text_at(
                    painter,
                    &item_label(shown, texts),
                    (name_x, mid),
                    caps,
                    color,
                    (right - used - caps - name_x).max(0.0),
                );
            }
            RowKind::More(n) => {
                text_at(
                    painter,
                    &texts.text("inventory.more", &[("count", serde_json::Value::from(*n))]),
                    (x, mid),
                    caps * 0.85,
                    dim,
                    right - x,
                );
            }
        }
    }
    // The moves under way, with their progress.
    for (area, moving) in placed.moving.iter().zip(frame.view.moving.iter()) {
        let mid = area.y + area.h * 0.5;
        let bar_w = area.w * 0.25;
        let bar = Rect::from_min_size(
            Pos2::new(area.x + area.w - bar_w, mid - caps * 0.35),
            Vec2::new(bar_w, caps * 0.7),
        );
        painter.rect_filled(bar, 2.0, color32(colors.slot, 1.0));
        let share = moving.progress.clamp(0.0, 1.0) as f32;
        painter.rect_filled(
            Rect::from_min_size(bar.min, Vec2::new(bar_w * share, bar.height())),
            2.0,
            color32(colors.progress, 1.0),
        );
        let to = match (&moving.to_slot, moving.kind.as_str()) {
            (_, "drop") => texts.text("inventory.to_ground", &[]),
            (Some(slot), _) => texts.text(
                "inventory.to_slot",
                &[("slot", serde_json::Value::String(slot.replace('_', " ")))],
            ),
            (None, _) => String::new(),
        };
        text_at(
            painter,
            &texts.text(
                "inventory.moving",
                &[
                    ("item", serde_json::Value::String(moving.item.name.clone())),
                    ("to", serde_json::Value::String(to)),
                ],
            ),
            (area.x + caps * 0.5, mid),
            caps * 0.9,
            text,
            area.w - bar_w - caps * 1.5,
        );
    }
    // The count entry of a split: how many units it takes off which stack, and its buttons.
    if let (Some(split), Some(entry)) = (&frame.view.split, placed.split) {
        let stack = find_item(&frame.view, split.item)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let mid = entry.area.y + entry.area.h * 0.5;
        painter.rect_filled(entry.area.rect(), 3.0, color32(colors.panel, 1.0));
        text_at(
            painter,
            &texts.text(
                "inventory.split_entry",
                &[
                    ("count", serde_json::Value::from(split.count)),
                    ("of", serde_json::Value::from(split.of)),
                    ("item", serde_json::Value::String(stack)),
                ],
            ),
            (entry.area.x + caps * 0.5, mid),
            caps,
            text,
            (entry.minus.x - caps - entry.area.x).max(0.0),
        );
        let fill = color32(colors.slot, 1.0);
        button(painter, entry.minus, "-", caps * 0.9, text, fill);
        button(painter, entry.plus, "+", caps * 0.9, text, fill);
        button(
            painter,
            entry.confirm,
            &texts.text("inventory.split", &[]),
            caps * 0.9,
            text,
            color32(colors.highlight, 0.6),
        );
    }
    // The last refusal, cut with an ellipsis when it is wider than its band.
    if let Some(refusal) = &frame.view.refusal {
        let r = placed.refusal;
        let color = color32(colors.refusal, 1.0);
        let whole = galley_capped(painter, &refusal.text, caps, color, MAX_SENTENCE_CHARS);
        let galley = if whole.size().x > r.w {
            cut_capped(painter, &refusal.text, caps, color, r.w, MAX_SENTENCE_CHARS)
        } else {
            whole
        };
        let w = galley.size().x;
        let at = Pos2::new(r.x + (r.w - w) * 0.5, r.y + (r.h - galley.size().y) * 0.5);
        painter.rect_filled(
            Rect::from_min_size(at, Vec2::new(w, galley.size().y)).expand(caps * 0.4),
            3.0,
            Color32::from_black_alpha(170),
        );
        painter.galley(at, galley, color);
    }
    // What is dragged follows the pointer.
    if let (Some(id), Some(at)) = (frame.dragging, frame.pointer)
        && let Some(item) = find_item(&frame.view, id)
    {
        let side = row_h * 0.8;
        let icon = Rect::from_min_size(Pos2::new(at[0] + 6.0, at[1] + 6.0), Vec2::splat(side));
        draw_icon(painter, item, icon, image, dim, 1.0);
        text_at(
            painter,
            &item.name,
            (icon.max.x + caps * 0.4, icon.center().y),
            caps,
            highlight,
            size[0],
        );
    }
    problems
}

/// An item's icon in `rect`, or a plain square without one.
fn draw_icon(
    painter: &egui::Painter,
    item: &ItemView,
    rect: Rect,
    image: &mut ImageLookup,
    fallback: Color32,
    alpha: f32,
) {
    let tint = Color32::from_white_alpha((alpha.clamp(0.0, 1.0) * 255.0) as u8);
    match item.icon.as_deref().and_then(&mut *image) {
        Some((id, [w, h])) if w > 0.0 && h > 0.0 => {
            let fit = rect.width() / w.max(h);
            let size = Vec2::new(w * fit, h * fit);
            painter.image(
                id,
                Rect::from_center_size(rect.center(), size),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                tint,
            );
        }
        _ => {
            painter.rect_stroke(
                rect.shrink(rect.width() * 0.15),
                2.0,
                Stroke::new(1.0, fallback),
                StrokeKind::Inside,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;
    use gamecraft_project::inventory_ui::{MovingView, Scroll, SlotView};

    fn item(id: u64, name: &str) -> ItemView {
        ItemView {
            id,
            name: name.into(),
            count: 1,
            mass_kg: 1.0,
            ..ItemView::default()
        }
    }

    fn view() -> ScreenView {
        let slot = |container, name: &str, depth, items| SlotView {
            container,
            slot: name.into(),
            depth,
            items,
            ..SlotView::default()
        };
        ScreenView {
            screen: "inventory".into(),
            who: 1,
            own: PaneView {
                kind: PaneKind::Container,
                entity: Some(1),
                title: "Me".into(),
                slots: vec![
                    slot(1, "armour", 0, vec![item(10, "Vest")]),
                    slot(10, "mag_1", 1, vec![item(11, "Mag"), item(12, "Mag")]),
                    slot(1, "hands", 0, vec![]),
                ],
                ground: vec![],
                mass_kg: 3.0,
            },
            other: PaneView {
                kind: PaneKind::Ground,
                entity: None,
                title: "Ground".into(),
                slots: vec![],
                ground: vec![item(20, "Radio")],
                mass_kg: 1.0,
            },
            moving: vec![],
            refusal: None,
            time_s: 0.0,
            scroll: Scroll::default(),
            split: None,
        }
    }

    /// The layout of the engine's test of the scroll: the own pane's `pouches` slot, half the
    /// pane tall, in a box.
    fn box_layout() -> Layout {
        Layout {
            own: gamecraft_project::inventory_ui::PaneLayout {
                background: None,
                slot_boxes: [("pouches".to_string(), [0.05, 0.02, 0.30, 0.50])].into(),
            },
            ..Layout::default()
        }
    }

    /// A screen whose own pane holds 30 things (ids from 100) in its `pouches` slot, which the
    /// layout draws in a box, beside two plain slots of 12 things each (ids under 100), so the
    /// pane's own list has 26 rows and scrolls; `window` is what the engine says the box shows.
    fn box_view(window: Option<gamecraft_project::inventory_ui::SlotWindow>) -> ScreenView {
        let mut v = view();
        let plain = |name: &str, first: u64| SlotView {
            container: 1,
            slot: name.into(),
            depth: 0,
            items: (0..12).map(|i| item(first + i, "Thing")).collect(),
            ..SlotView::default()
        };
        v.own.slots = vec![
            SlotView {
                container: 1,
                slot: "pouches".into(),
                depth: 0,
                items: (0..30).map(|i| item(100 + i, "Thing")).collect(),
                window,
                ..SlotView::default()
            },
            plain("left", 50),
            plain("right", 70),
        ];
        v
    }

    #[test]
    fn a_slot_in_a_box_shows_the_rows_of_its_height_and_its_own_scroll() {
        let v = box_view(None);
        let layout = box_layout();
        let placed = place(&v, Some(&layout), [1280.0, 720.0], &Theme::default());
        // Half the pane tall: 9 rows of the 30 items, from the first.
        assert_eq!(
            placed.box_of(1, "pouches").unwrap().window,
            ListWindow {
                first: 0,
                total: 30,
                fits: 9
            }
        );
        let in_box: Vec<&Row> = placed
            .rows
            .iter()
            .filter(|r| matches!(&r.kind, RowKind::Item { item, .. } if *item >= 100))
            .collect();
        assert_eq!(in_box.len(), 9);
        assert!(matches!(in_box[0].kind, RowKind::Item { item: 100, .. }));
        let b = placed.box_of(1, "pouches").unwrap().area;
        assert!(
            in_box
                .iter()
                .all(|r| r.area.y + r.area.h <= b.y + b.h + 0.5)
        );
        // The rest is not drawn: nothing of it lies in the pane.
        assert!(placed.item_area(109).is_none());
        // The engine's scroll of the box: the twelfth item is the first one drawn, and the
        // pane's own list is not moved by it.
        let v = box_view(Some(gamecraft_project::inventory_ui::SlotWindow {
            first: 11,
            total: 30,
            fits: 9,
        }));
        let mut placed = place(&v, Some(&layout), [1280.0, 720.0], &Theme::default());
        assert_eq!(
            placed.box_of(1, "pouches").unwrap().window.first,
            11,
            "the engine's scroll"
        );
        assert!(placed.item_area(110).is_none());
        assert!(placed.item_area(111).is_some());
        assert_eq!(placed.list(Pane::Own).unwrap().first, 0);
        // The pane's scroll leaves the box alone.
        let mut v = box_view(None);
        v.scroll.own = 3;
        placed = place(&v, Some(&layout), [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.list(Pane::Own).unwrap().first, 3);
        assert_eq!(placed.box_of(1, "pouches").unwrap().window.first, 0);
        // A scroll past what the box has (its slot shrank, the text grew) is kept to the
        // engine's rule: the last item is in its last row.
        let v = box_view(Some(gamecraft_project::inventory_ui::SlotWindow {
            first: 40,
            total: 30,
            fits: 9,
        }));
        placed = place(&v, Some(&layout), [1280.0, 720.0], &Theme::default());
        assert_eq!(
            placed.box_of(1, "pouches").unwrap().window.first,
            21,
            "30 items, 9 rows: the last row is the last item"
        );
        assert!(placed.item_area(129).is_some());
        // The rows follow the layout's text and the player's, as the engine counts them
        // (`box_rows`), never the picture's size: at twice the text the box has 4 rows.
        let big = Theme {
            ui_scale: 2.0,
            ..Theme::default()
        };
        let v = box_view(None);
        placed = place(&v, Some(&layout), [1280.0, 720.0], &big);
        assert_eq!(placed.box_of(1, "pouches").unwrap().window.fits, 4);
        placed = place(&v, Some(&layout), [640.0, 360.0], &Theme::default());
        assert_eq!(placed.box_of(1, "pouches").unwrap().window.fits, 9);
        // Never more than the box's pixels hold, and one row at least in a box lower than a
        // row: that row is squeezed into the box.
        let layout = Layout {
            own: gamecraft_project::inventory_ui::PaneLayout {
                background: None,
                slot_boxes: [("pouches".to_string(), [0.05, 0.02, 0.30, 0.10])].into(),
            },
            ..Layout::default()
        };
        let v = box_view(None);
        placed = place(&v, Some(&layout), [1280.0, 720.0], &big);
        assert_eq!(placed.box_of(1, "pouches").unwrap().window.fits, 1);
        let layout = Layout {
            own: gamecraft_project::inventory_ui::PaneLayout {
                background: None,
                slot_boxes: [("pouches".to_string(), [0.05, 0.02, 0.30, 0.004])].into(),
            },
            ..Layout::default()
        };
        placed = place(&v, Some(&layout), [640.0, 360.0], &Theme::default());
        assert_eq!(placed.box_of(1, "pouches").unwrap().window.fits, 1);
        let b = placed.box_of(1, "pouches").unwrap().area;
        let row = placed.item_area(100).unwrap();
        assert!(row.h <= b.h + 0.01 && row.y >= b.y && row.y + row.h <= b.y + b.h + 0.01);
    }

    #[test]
    fn a_box_says_how_many_of_its_items_are_above_and_below() {
        let window = |first| gamecraft_project::inventory_ui::SlotWindow {
            first,
            total: 30,
            fits: 9,
        };
        let paint_it = |window| {
            let v = box_view(Some(window));
            let frame = InventoryFrame {
                view: Arc::new(v),
                layout: Some(Arc::new(box_layout())),
                pointer: None,
                dragging: None,
            };
            painted_texts(&frame, [1280.0, 720.0])
        };
        let said = |texts: &[(String, f32, f32)], t: &str| texts.iter().any(|(s, _, _)| s == t);
        // The start of the list: 21 below, nothing above.
        let texts = paint_it(window(0));
        assert!(said(&texts, "21"), "{texts:?}");
        // The middle: 11 above, 10 below.
        let texts = paint_it(window(11));
        assert!(said(&texts, "11") && said(&texts, "10"), "{texts:?}");
        // Its end: 21 above, nothing below.
        let texts = paint_it(window(21));
        assert!(said(&texts, "21"), "{texts:?}");
        assert!(!said(&texts, "10"), "{texts:?}");
        // A slot that fits its box says nothing of the kind, and keeps its name.
        let mut v = box_view(None);
        v.own.slots[0].items.truncate(3);
        let frame = InventoryFrame {
            view: Arc::new(v),
            layout: Some(Arc::new(box_layout())),
            pointer: None,
            dragging: None,
        };
        let texts = painted_texts(&frame, [1280.0, 720.0]);
        assert!(texts.iter().any(|(s, _, _)| s == "pouches"), "{texts:?}");
        assert!(
            ["21", "11", "10", "1", "2"]
                .iter()
                .all(|n| !said(&texts, n)),
            "{texts:?}"
        );
    }

    #[test]
    fn the_count_entry_of_a_split_is_on_the_band_of_the_moves_and_its_buttons_hit() {
        let mut v = view();
        v.own.slots[0].items[0].count = 60;
        v.split = Some(gamecraft_project::inventory_ui::SplitView {
            item: 10,
            count: 30,
            of: 60,
        });
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        let entry = placed.split.unwrap();
        // Minus, plus and the split itself from left to right, on one line inside the picture,
        // under the panes.
        assert!(entry.minus.x < entry.plus.x && entry.plus.x < entry.confirm.x);
        assert_eq!((entry.minus.y, entry.minus.h), (entry.plus.y, entry.plus.h));
        assert_eq!(entry.confirm.y, entry.minus.y);
        assert_eq!(
            entry.confirm.x + entry.confirm.w,
            entry.area.x + entry.area.w
        );
        assert!(
            entry.area.y
                >= placed.pane_area(Pane::Own).unwrap().y + placed.pane_area(Pane::Own).unwrap().h
        );
        assert!(entry.area.y + entry.area.h <= 720.0 + 0.5, "{entry:?}");
        assert_eq!(
            placed.hit(entry.minus.centre()).split,
            Some(SplitHit::Minus)
        );
        assert_eq!(placed.hit(entry.plus.centre()).split, Some(SplitHit::Plus));
        assert_eq!(
            placed.hit(entry.confirm.centre()).split,
            Some(SplitHit::Confirm)
        );
        assert_eq!(
            placed.hit(entry.area.centre()).split,
            None,
            "the line itself"
        );
        // The entry takes the last row of the band: one move under way shows above it, a
        // second waits; without the entry the band shows two.
        let move_ = |id: u64| MovingView {
            item: item(id, "Mag"),
            by: 1,
            kind: "move".into(),
            to_container: Some(1),
            to_slot: Some("hands".into()),
            done_at_s: 1.0,
            progress: 0.5,
        };
        v.moving = vec![move_(11), move_(12), move_(13)];
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.moving.len(), 1);
        let entry = placed.split.unwrap();
        assert!(placed.moving[0].y + placed.moving[0].h <= entry.area.y + 0.5);
        v.split = None;
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.moving.len(), 2);
        assert!(placed.split.is_none());
        // At twice the text the band has one row, and the entry has it: still on the picture.
        let big = Theme {
            ui_scale: 2.0,
            ..Theme::default()
        };
        v.split = Some(gamecraft_project::inventory_ui::SplitView {
            item: 10,
            count: 30,
            of: 60,
        });
        let placed = place(&v, None, [1280.0, 720.0], &big);
        assert!(placed.moving.is_empty());
        let entry = placed.split.unwrap();
        assert!(entry.area.y + entry.area.h <= 720.0 + 0.5, "{entry:?}");
        assert!(entry.minus.w > 0.0 && entry.confirm.w > 0.0);
        // Painted: what the split takes off which stack, and the three buttons.
        let frame = InventoryFrame {
            view: Arc::new(v),
            layout: None,
            pointer: None,
            dragging: None,
        };
        let texts = painted_texts(&frame, [1280.0, 720.0]);
        for wanted in ["Split 30 of 60: Vest", "-", "+", "Split"] {
            assert!(
                texts.iter().any(|(t, _, _)| t == wanted),
                "{wanted:?} is not in {texts:?}"
            );
        }
    }

    /// Paints `frame` headless with egui on a picture of `size`: every text it drew, with the
    /// width it takes and how far its glyphs reach.
    fn painted_texts(frame: &InventoryFrame, size: [f32; 2]) -> Vec<(String, f32, f32)> {
        let ctx = crate::ui::engine_context();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(size[0], size[1]))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let painter = ui.painter().clone();
            let _ = paint(
                &painter,
                frame,
                size,
                &mut |_| None,
                &Theme::default(),
                &gamecraft_project::locale::CatalogTexts::default(),
            );
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => {
                    let galley = &text.galley;
                    let reached = galley
                        .rows
                        .first()
                        .map_or(0.0, |r| r.visuals.mesh_bounds.max.x);
                    Some((galley.text().to_owned(), galley.size().x, reached))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn plain_lists_place_every_slot_and_item_and_hit_them() {
        let v = view();
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.panes.len(), 2);
        assert!(placed.boxes.is_empty());
        // 3 slot rows + 3 item rows in the own pane, 1 item row on the ground.
        assert_eq!(placed.rows.len(), 7);
        let radio = placed.item_area(20).unwrap();
        let hit = placed.hit(radio.centre());
        assert_eq!(hit.item, Some(20));
        assert_eq!(hit.pane, Some(Pane::Other));
        assert_eq!(hit.slot, None);
        let mag = placed.item_area(12).unwrap();
        let hit = placed.hit(mag.centre());
        assert_eq!(hit.item, Some(12));
        assert_eq!(hit.slot.unwrap().slot, "mag_1");
        let hands = placed.slot_area(1, "hands").unwrap();
        let hit = placed.hit(hands.centre());
        assert_eq!(hit.item, None);
        assert_eq!(hit.slot.unwrap().slot, "hands");
        // Nothing outside the panes.
        assert_eq!(placed.hit([2.0, 2.0]), Hit::default());
    }

    #[test]
    fn a_layout_puts_worn_slots_in_boxes_and_the_rest_beside() {
        let v = view();
        let layout = Layout {
            own: gamecraft_project::inventory_ui::PaneLayout {
                background: None,
                slot_boxes: [("armour".to_string(), [0.1, 0.2, 0.3, 0.2])].into(),
            },
            ..Layout::default()
        };
        let placed = place(&v, Some(&layout), [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.boxes.len(), 1);
        let b = placed.boxes[0].area;
        let content = placed.pane_area(Pane::Own).unwrap();
        assert!((b.x - (content.x + 0.1 * content.w)).abs() < 1e-3);
        assert!((b.w - 0.3 * content.w).abs() < 1e-3);
        // The vest is drawn in its box; the list starts right of the boxes.
        let vest = placed.item_area(10).unwrap();
        assert!(b.contains(vest.centre()));
        let mag_1 = placed.slot_area(10, "mag_1").unwrap();
        assert!(mag_1.x >= b.x + b.w);
        // A drop on the empty part of the box is a drop on the slot.
        let hit = placed.hit([b.x + b.w * 0.5, b.y + b.h - 2.0]);
        assert_eq!(hit.slot.unwrap().slot, "armour");
        assert_eq!(hit.item, None);
    }

    #[test]
    fn too_many_rows_end_in_a_count_and_nothing_overflows() {
        let mut v = view();
        v.other.ground = (0..200).map(|i| item(100 + i, "Thing")).collect();
        let placed = place(&v, None, [640.0, 360.0], &Theme::default());
        let content = placed.pane_area(Pane::Other).unwrap();
        let other: Vec<&Row> = placed
            .rows
            .iter()
            .filter(|r| r.pane == Pane::Other)
            .collect();
        assert!(other.len() < 200);
        assert!(matches!(other.last().unwrap().kind, RowKind::More(_)));
        assert!(
            other
                .iter()
                .all(|r| r.area.y + r.area.h <= content.y + content.h + 0.5)
        );
    }

    #[test]
    fn a_scrolled_list_starts_at_its_scrolled_row_and_says_what_is_left() {
        let mut v = view();
        v.other.ground = (0..200).map(|i| item(100 + i, "Thing")).collect();
        v.scroll.other = 5;
        let placed = place(&v, None, [640.0, 360.0], &Theme::default());
        let list = placed.list(Pane::Other).unwrap();
        assert_eq!((list.first, list.total), (5, 200));
        assert!(list.fits > 1 && list.fits < 200, "{list:?}");
        let own = placed.list(Pane::Own).unwrap();
        assert_eq!(
            own.first, 0,
            "the other pane's scroll leaves the own pane alone"
        );
        let other: Vec<&Row> = placed
            .rows
            .iter()
            .filter(|r| r.pane == Pane::Other)
            .collect();
        assert!(matches!(
            other.first().unwrap().kind,
            RowKind::Item { item: 105, .. }
        ));
        // The last row drawn counts what is still below it, itself included.
        let last = other.last().unwrap();
        assert!(
            matches!(last.kind, RowKind::More(n) if n == 200 - (5 + list.fits - 1)),
            "{last:?}"
        );
        // Nothing overflows the pane, and the rows start at its top.
        let content = placed.pane_area(Pane::Other).unwrap();
        assert!((other[0].area.y - content.y).abs() < 1e-3);
        assert!(
            other
                .iter()
                .all(|r| r.area.y + r.area.h <= content.y + content.h + 0.5)
        );
        assert_eq!(list.max_scroll(), 200 - list.fits);
        // Scrolled to its end, where the wheel and `ui.act` stop (the row that puts the last
        // row at the bottom of the pane): a page of rows, the last of the list among them,
        // and nothing more to come (2026-12-08).
        let mut v = view();
        v.other.ground = (0..30).map(|i| item(100 + i, "Thing")).collect();
        let list = place(&v, None, [1280.0, 720.0], &Theme::default())
            .list(Pane::Other)
            .unwrap();
        assert_eq!((list.total, list.fits, list.max_scroll()), (30, 19, 11));
        v.scroll.other = list.max_scroll() as u32;
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        let other: Vec<&Row> = placed
            .rows
            .iter()
            .filter(|r| r.pane == Pane::Other)
            .collect();
        assert_eq!(other.len(), 19, "a page of rows");
        assert!(matches!(other[0].kind, RowKind::Item { item: 111, .. }));
        assert!(matches!(
            other.last().unwrap().kind,
            RowKind::Item { item: 129, .. }
        ));
        assert!(
            !other.iter().any(|r| matches!(r.kind, RowKind::More(_))),
            "nothing is left below"
        );
        // A scroll past that end (a list that shrank under it, a text that grew) is kept to
        // it: the same last page, as the engine keeps the scroll it answers.
        v.scroll.other = 500;
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.list(Pane::Other).unwrap().first, 11);
        let other: Vec<&Row> = placed
            .rows
            .iter()
            .filter(|r| r.pane == Pane::Other)
            .collect();
        assert!(matches!(
            other.last().unwrap().kind,
            RowKind::Item { item: 129, .. }
        ));
    }

    #[test]
    fn the_rows_a_pane_shows_are_the_engine_s_rule_at_every_text_and_picture_size() {
        // `fits` comes from the layout's text and the player's text size (rows_shown), the
        // same number the engine clamps a scroll by; the rows it draws stay inside the pane
        // at every size of picture, text and scale.
        for size in [
            [64.0, 36.0],
            [640.0, 360.0],
            [1280.0, 720.0],
            [1920.0, 1080.0],
        ] {
            for text_size in [0.008, 0.012, 0.018, 0.025, 0.04, 0.06] {
                for scale in [0.75, 1.0, 1.25, 1.5, 2.0] {
                    let mut v = view();
                    v.own.ground.clear();
                    v.other.ground = (0..200).map(|i| item(100 + i, "Thing")).collect();
                    let layout = Layout {
                        text_size,
                        ..Layout::default()
                    };
                    let theme = Theme::new(Default::default(), scale);
                    let placed = place(&v, Some(&layout), size, &theme);
                    let list = placed.list(Pane::Other).unwrap();
                    let rule = gamecraft_project::inventory_ui::rows_shown(text_size, scale);
                    let content = placed.pane_area(Pane::Other).unwrap();
                    let room = ((content.h / (placed.caps * 2.0)).floor().max(0.0)) as usize;
                    assert!(
                        list.fits <= rule,
                        "{size:?} {text_size} {scale}: {} > {rule}",
                        list.fits
                    );
                    // Where the text is at least a pixel tall the pixels hold exactly the rule.
                    if text_size * scale * f64::from(size[1]) >= 1.0 {
                        assert_eq!(
                            (list.fits, room),
                            (rule, rule),
                            "{size:?} {text_size} {scale}"
                        );
                    }
                    assert_eq!(list.max_scroll(), 200 - list.fits);
                    assert_eq!(list.first, 0);
                }
            }
        }
        // At the defaults: 19 rows, as the picture has always shown at 1280 x 720.
        let v = view();
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.list(Pane::Own).unwrap().fits, 19);
        assert_eq!(
            placed.list(Pane::Own).unwrap().max_scroll(),
            placed.list(Pane::Own).unwrap().total.saturating_sub(19)
        );
    }

    #[test]
    fn a_long_name_in_a_narrow_row_ends_in_an_ellipsis_at_a_whole_glyph() {
        let mut v = view();
        // The longest name the screen draws (64 characters), in a narrow picture: it does not
        // fit the row.
        let name: String = std::iter::repeat_n("STANAG magazine, ", 5).collect();
        let name = name.chars().take(64).collect::<String>();
        v.other.ground = vec![item(20, &name)];
        let frame = InventoryFrame {
            view: Arc::new(v),
            layout: None,
            pointer: None,
            dragging: None,
        };
        let size = [300.0, 200.0];
        let placed = place(&frame.view, None, size, &Theme::default());
        let row = placed.item_area(20).unwrap();
        let texts = painted_texts(&frame, size);
        let drawn: Vec<&(String, f32, f32)> = texts
            .iter()
            .filter(|(t, _, _)| t.contains('\u{2026}'))
            .collect();
        assert_eq!(drawn.len(), 1, "{texts:?}");
        let (text, width, took) = drawn[0].clone();
        assert!(text.starts_with("STANAG magazine"), "{text}");
        assert!(text.ends_with('\u{2026}'), "{text}");
        assert!(text.len() < name.len(), "{text}");
        // The whole line fits the row's room, glyph for glyph: nothing is cut by the clip.
        assert!(width <= row.w + 0.5, "{text}: {width} > {}", row.w);
        assert!(
            took <= width + 0.01,
            "{text}: glyphs reach {took}, the line is {width}"
        );
        // A line that fits is left whole.
        let mut v = view();
        v.other.ground = vec![item(20, "Radio")];
        let frame = InventoryFrame {
            view: Arc::new(v),
            layout: None,
            pointer: None,
            dragging: None,
        };
        let texts = painted_texts(&frame, [1280.0, 720.0]);
        assert!(texts.iter().any(|(t, _, _)| t == "Radio"), "{texts:?}");
    }

    #[test]
    fn an_empty_slot_row_says_empty_once_and_its_label_keeps_clear_of_it() {
        let mut v = view();
        // A slot name as long as the screen draws, of wide letters: it does not fit beside
        // "empty".
        let long: String = std::iter::repeat_n("www ", 16).collect();
        let long = long.chars().take(64).collect::<String>();
        v.own.slots.push(SlotView {
            container: 1,
            slot: long.clone(),
            depth: 0,
            items: vec![],
            max_count: Some(2),
            ..SlotView::default()
        });
        let frame = InventoryFrame {
            view: Arc::new(v),
            layout: None,
            pointer: None,
            dragging: None,
        };
        let size = [640.0, 360.0];
        let placed = place(&frame.view, None, size, &Theme::default());
        let row = placed.slot_area(1, &long).unwrap();
        let texts = painted_texts(&frame, size);
        // "empty" is drawn once in the whole screen here (the other empty slot is `hands`).
        let empty: Vec<&(String, f32, f32)> =
            texts.iter().filter(|(t, _, _)| t == "empty").collect();
        assert_eq!(empty.len(), 2, "{texts:?}");
        // The long label is cut, ends in an ellipsis, and does not reach into the room
        // `empty` keeps at the right of the row: a gap of almost a character between them.
        let label: Vec<&(String, f32, f32)> = texts
            .iter()
            .filter(|(t, _, _)| t.starts_with("www"))
            .collect();
        assert_eq!(label.len(), 1, "{texts:?}");
        let (text, width, _) = label[0].clone();
        assert!(text.ends_with('\u{2026}'), "{text}");
        // Together they fit the row, with the gap (0.8 capitals) between them.
        let empty_w = empty[0].1;
        assert!(
            width + empty_w + 4.0 <= row.w + 0.5,
            "{text}: {width} + {empty_w} of {}",
            row.w
        );
    }

    #[test]
    fn a_picture_without_size_places_nothing() {
        let placed = place(&view(), None, [0.0, f32::NAN], &Theme::default());
        assert!(placed.panes.is_empty() && placed.rows.is_empty());
    }

    /// A screen whose own pane holds `plain` empty slots and, in its `kit` slot, a kit that
    /// holds seven items in one slot: folded (one row) or unfolded (its slot and items listed).
    fn kit_view(folded: Option<bool>, plain: usize) -> ScreenView {
        let empty = |container, name: String| SlotView {
            container,
            slot: name,
            depth: 0,
            items: vec![],
            ..SlotView::default()
        };
        let mut slots: Vec<SlotView> = (0..plain).map(|i| empty(1, format!("s{i}"))).collect();
        let mut kit = item(30, "Kit A");
        kit.folded = folded;
        kit.holds = Some(7);
        slots.push(SlotView {
            container: 1,
            slot: "kit".into(),
            depth: 0,
            items: vec![kit],
            ..SlotView::default()
        });
        if folded == Some(false) {
            slots.push(SlotView {
                container: 30,
                slot: "main".into(),
                depth: 1,
                of: Some("Kit A".into()),
                items: (0..7).map(|i| item(40 + i, "Bandage")).collect(),
                ..SlotView::default()
            });
        }
        let mut v = view();
        v.own.slots = slots;
        v.other.ground = (0..6).map(|i| item(20 + i, "Thing")).collect();
        v
    }

    #[test]
    fn a_folded_kit_is_one_row_and_an_unfolded_one_shows_its_seven_items() {
        // Folded: the kit's row only, and the layout's row budget counts it as one row.
        let v = kit_view(Some(true), 3);
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        let list = placed.list(Pane::Own).unwrap();
        assert_eq!(list.total, 5, "4 slots and the kit: {list:?}");
        assert!(placed.item_area(30).is_some());
        assert!(
            placed.item_area(40).is_none() && placed.slot_area(30, "main").is_none(),
            "nothing of what it holds is drawn"
        );
        assert!(
            placed
                .rows
                .iter()
                .all(|r| !matches!(r.kind, RowKind::More(_)))
        );
        // Unfolded: its slot and the seven items are rows, whole on screen at 1280 x 720.
        let v = kit_view(Some(false), 3);
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.list(Pane::Own).unwrap().total, 13);
        let content = placed.pane_area(Pane::Own).unwrap();
        for i in 0..7 {
            let row = placed
                .item_area(40 + i)
                .unwrap_or_else(|| panic!("item {i}"));
            assert!(row.y >= content.y && row.y + row.h <= content.y + content.h + 0.5);
        }
        assert!(placed.slot_area(30, "main").is_some());
        // A kit that is no container (nothing to fold) is listed without `folded`.
        let placed = place(&kit_view(None, 3), None, [1280.0, 720.0], &Theme::default());
        assert_eq!(placed.list(Pane::Own).unwrap().total, 5);
    }

    #[test]
    fn a_full_list_still_ends_in_a_count_with_a_folded_kit_and_scrolls_to_its_items() {
        // Seventeen slots and the kit: folded, 19 rows, the last one drawn whole at every
        // size (a row is a share of the picture's height).
        let v = kit_view(Some(true), 17);
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        let list = placed.list(Pane::Own).unwrap();
        assert_eq!((list.total, list.fits), (19, 19), "{list:?}");
        assert!(
            placed
                .rows
                .iter()
                .all(|r| !matches!(r.kind, RowKind::More(_)))
        );
        // Unfolded it has 27 rows: the screen is really full, and the last row says so.
        let mut v = kit_view(Some(false), 17);
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        let list = placed.list(Pane::Own).unwrap();
        assert_eq!((list.total, list.fits), (27, 19), "{list:?}");
        let own: Vec<&Row> = placed.rows.iter().filter(|r| r.pane == Pane::Own).collect();
        assert!(
            // The last row drawn counts what is below it, itself included.
            matches!(own.last().unwrap().kind, RowKind::More(9)),
            "{own:?}"
        );
        assert!(placed.item_area(40).is_none(), "below what fits");
        // The wheel brings the seven items into view; the scroll counts the unfolded rows.
        v.scroll.own = 8;
        let placed = place(&v, None, [1280.0, 720.0], &Theme::default());
        let list = placed.list(Pane::Own).unwrap();
        assert_eq!(list.max_scroll(), 8);
        for i in 0..7 {
            assert!(placed.item_area(40 + i).is_some(), "item {i}");
        }
        assert!(
            placed
                .rows
                .iter()
                .all(|r| !matches!(r.kind, RowKind::More(_)))
        );
    }

    #[test]
    fn a_folded_kit_says_how_much_it_holds_and_marks_which_way() {
        let frame = |folded: Option<bool>| {
            let v = kit_view(folded, 3);
            InventoryFrame {
                view: Arc::new(v),
                layout: None,
                pointer: None,
                dragging: None,
            }
        };
        let said =
            |texts: &[(String, f32, f32)], t: &str| texts.iter().filter(|(s, _, _)| s == t).count();
        let texts = painted_texts(&frame(Some(true)), [1280.0, 720.0]);
        assert_eq!(
            (said(&texts, "Kit A"), said(&texts, "7 items   1.00 kg")),
            (1, 1),
            "the name, and the count before its mass: {texts:?}"
        );
        assert!(
            texts.iter().all(|(t, _, _)| !t.contains('(')),
            "nothing is put into the name: {texts:?}"
        );
        let texts = painted_texts(&frame(Some(false)), [1280.0, 720.0]);
        assert_eq!(said(&texts, "Kit A"), 1, "{texts:?}");
        assert!(
            texts.iter().all(|(t, _, _)| !t.contains("items")),
            "unfolded, the count gives way to the rows: {texts:?}"
        );
        // Nothing to fold: no count, and the name is where any item's is.
        let texts = painted_texts(&frame(None), [1280.0, 720.0]);
        assert_eq!(said(&texts, "Kit A"), 1, "{texts:?}");
        assert!(texts.iter().all(|(t, _, _)| !t.contains("items")));
        // A tall, narrow picture makes the row too narrow for the count and the mass together:
        // the count stays, as any row keeps its detail, and the mass gives way.
        let mut dropped = 0;
        let mut first = Vec::new();
        for size in [
            [240.0, 400.0],
            [200.0, 400.0],
            [160.0, 400.0],
            [120.0, 400.0],
        ] {
            let texts = painted_texts(&frame(Some(true)), size);
            if first.is_empty() {
                first = texts.clone();
            }
            if said(&texts, "7 items") == 1 && said(&texts, "7 items   1.00 kg") == 0 {
                dropped += 1;
                assert_eq!(said(&texts, "Kit A"), 1, "{size:?}: {texts:?}");
                // The six rows of the ground list and the title of its pane.
                assert_eq!(said(&texts, "1.00 kg"), 7, "{size:?}: {texts:?}");
            }
        }
        assert!(
            dropped > 0,
            "no size drops the mass and keeps the count: {first:?}"
        );
        // An empty container says so where the count goes.
        let mut empty = kit_view(Some(true), 3);
        if let Some(kit_slot) = empty.own.slots.last_mut() {
            kit_slot.items[0].holds = Some(0);
        }
        let empty_kit = InventoryFrame {
            view: Arc::new(empty),
            layout: None,
            pointer: None,
            dragging: None,
        };
        let texts = painted_texts(&empty_kit, [1280.0, 720.0]);
        assert_eq!(
            said(&texts, "empty   1.00 kg"),
            1,
            "the kit's row: {texts:?}"
        );
        assert_eq!(said(&texts, "empty"), 3, "the three empty slots: {texts:?}");
        // The mark: a triangle at the row's left, pointing right when folded, down when not.
        let triangles = |frame: &InventoryFrame| {
            let ctx = crate::ui::engine_context();
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let painter = ui.painter().clone();
                let _ = paint(
                    &painter,
                    frame,
                    [1280.0, 720.0],
                    &mut |_| None,
                    &Theme::default(),
                    &gamecraft_project::locale::CatalogTexts::default(),
                );
            });
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Path(path) => {
                        (path.points.len() == 3).then(|| path.points.clone())
                    }
                    _ => None,
                })
                .collect::<Vec<Vec<Pos2>>>()
        };
        let kit_row = |frame: &InventoryFrame| {
            place(&frame.view, None, [1280.0, 720.0], &Theme::default())
                .item_area(30)
                .unwrap()
        };
        let (f, u, n) = (frame(Some(true)), frame(Some(false)), frame(None));
        let (tf, tu, tn) = (triangles(&f), triangles(&u), triangles(&n));
        assert_eq!((tf.len(), tu.len(), tn.len()), (1, 1, 0), "{tf:?} {tu:?}");
        // Two points on one vertical edge and the apex to its right: folded. Two on one
        // horizontal edge and the apex below: unfolded.
        let pointing = |t: &[Pos2]| {
            let x: Vec<f32> = t.iter().map(|p| p.x).collect();
            let y: Vec<f32> = t.iter().map(|p| p.y).collect();
            let same = |a: f32, b: f32| (a - b).abs() < 0.01;
            // A vertical edge at the left and the apex at the right: folded.
            if (same(x[0], x[1]) || same(x[1], x[2]) || same(x[0], x[2]))
                && x.iter().sum::<f32>() / 3.0 > x.iter().cloned().fold(f32::MAX, f32::min) + 0.1
            {
                "right"
            } else {
                assert!(
                    same(y[0], y[1]) || same(y[1], y[2]) || same(y[0], y[2]),
                    "{t:?}"
                );
                assert!(
                    y.iter().sum::<f32>() / 3.0 > y.iter().cloned().fold(f32::MAX, f32::min) + 0.1,
                    "the apex is below: {t:?}"
                );
                "down"
            }
        };
        assert_eq!(pointing(&tf[0]), "right", "{tf:?}");
        assert_eq!(pointing(&tu[0]), "down", "{tu:?}");
        // The mark is at the left of the kit's own row, inside it.
        let row = kit_row(&f);
        let cx = tf[0].iter().map(|p| p.x).sum::<f32>() / 3.0;
        let cy = tf[0].iter().map(|p| p.y).sum::<f32>() / 3.0;
        assert!(
            cx > row.x && cx < row.x + row.w * 0.2 && cy > row.y && cy < row.y + row.h,
            "{tf:?} in {row:?}"
        );
    }
}
