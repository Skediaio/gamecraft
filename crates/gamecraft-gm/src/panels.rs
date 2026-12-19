//! The controls of the left panels (`docs/design/game-master-ui.md`, §4): what the left
//! button holds on a slider or a dial and sends when it lets go, what a click on a segment or
//! a button sends, a field being typed into while the mode's own keys are silent, and the
//! scroll of a panel whose rows do not all fit. The rows say what each control is and sends
//! ([`crate::attributes::Control`]); the renderer's geometry says where its parts lie
//! ([`gamecraft_render::panel`]), so the mode, which has no painter, presses and releases
//! what the painter drew, to the pixel.

use crate::attributes::{Act, Control, Number, Setter};
use crate::controls::Command;
use crate::screen::fit;
use crate::{Ctx, Gm, clean_size};
use gamecraft_project::locale::Translate;
use gamecraft_render::panel::{self, PanelFrame, PanelRow, PanelRowKind};

/// What the left button holds on a control of a panel, from its press to its release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    /// The slider of the row: a number's own, or the one beside a dial (`beside`).
    Slider { row: usize, beside: bool },
    /// The dial of the row.
    Dial { row: usize },
    /// The `+` box of a step (`more`) or its `−`.
    Step { row: usize, more: bool },
}

impl Press {
    /// The row it is on.
    pub(crate) fn row(&self) -> usize {
        match self {
            Press::Slider { row, .. } | Press::Dial { row } | Press::Step { row, .. } => *row,
        }
    }
}

/// A field being typed into.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Editing {
    /// The row of the panel.
    pub(crate) row: usize,
    /// Its text as it stands.
    pub(crate) text: String,
    /// Where it is typed into: a number of characters from its start.
    pub(crate) caret: usize,
    /// What it sends when it is left.
    pub(crate) setter: Setter,
    /// What it was, to send nothing when it is the same.
    pub(crate) was: String,
}

/// Most characters a field holds.
pub(crate) const FIELD_MAX: usize = 64;
/// Rows one notch of the wheel scrolls a panel by.
const WHEEL_ROWS: usize = 3;

/// Where the `caret`th character of `text` starts, in bytes (its end past the last one).
fn char_at(text: &str, caret: usize) -> usize {
    text.char_indices()
        .nth(caret)
        .map_or(text.len(), |(at, _)| at)
}

/// The row of `frame` under `at`: any row, a readout too (it takes the ring, not a click).
fn row_under(frame: &PanelFrame, at: [f32; 2]) -> Option<PanelRow> {
    frame
        .panels
        .iter()
        .rev()
        .find(|p| p.area.contains(at))?
        .rows
        .iter()
        .find(|row| row.area.contains(at))
        .cloned()
}

/// The caps of the panel that holds the row of `id`.
fn caps_of(frame: &PanelFrame, id: &str) -> f32 {
    frame
        .panels
        .iter()
        .find(|p| p.rows.iter().any(|row| row.id == id))
        .map_or(0.0, |p| p.caps)
}

/// The index of a row of the inspector, the world panel or the sides panel in its id
/// (`row:<n>`).
pub(crate) fn row_index(row: &PanelRow) -> Option<usize> {
    let (kind, id) = row.id.split_once(':')?;
    (kind == "row").then(|| id.parse().ok()).flatten()
}

impl Gm {
    /// A character typed while a field is open goes where the caret is (most [`FIELD_MAX`]
    /// characters; nothing that is not printed). Whether it was the field's.
    pub(crate) fn edit_text(&mut self, text: &str) -> bool {
        let Some(editing) = self.screen.editing.as_mut() else {
            return false;
        };
        for c in text.chars().filter(|c| !c.is_control()) {
            if editing.text.chars().count() >= FIELD_MAX {
                break;
            }
            let at = char_at(&editing.text, editing.caret);
            editing.text.insert(at, c);
            editing.caret += 1;
        }
        true
    }

    /// The field of the row opens under the ring, its text as it was and the caret at its end.
    fn edit_begin(&mut self, ctx: &Ctx<'_>, row: usize) {
        let texts = ctx.session.texts();
        let rows = self.panel_controls(ctx.session.current_world(), &texts);
        let Some(Control::Field { text, setter }) = rows.get(row).and_then(|r| r.control.as_ref())
        else {
            return;
        };
        self.screen.press = None;
        self.screen.editing = Some(Editing {
            row,
            caret: text.chars().count(),
            text: text.clone(),
            setter: setter.clone(),
            was: text.clone(),
        });
    }

    /// The field closes: its text is sent when it is a change, as one command the journal
    /// holds. With `next` the ring moves on (Tab).
    fn edit_commit(&mut self, ctx: &mut Ctx<'_>, next: bool) {
        let Some(editing) = self.screen.editing.take() else {
            return;
        };
        let (label, rows) = {
            let texts = ctx.session.texts();
            let rows = self.panel_controls(ctx.session.current_world(), &texts);
            (
                rows.get(editing.row)
                    .map(|row| row.label.clone())
                    .unwrap_or_default(),
                rows.len(),
            )
        };
        if let Some(Act { command, params }) = editing.setter.text(&editing.text, &editing.was) {
            self.send(&command, params, ctx, || label);
            self.read_world(ctx);
            self.read_panel(ctx);
        }
        if next {
            self.choose_row((editing.row + 1).min(rows.saturating_sub(1)));
        }
    }

    /// A key while a field is typed into. Enter and Tab leave it (Tab moves the ring on),
    /// the arrows move the caret, Backspace and Delete take a character, and every other
    /// key of the mode is the field's silence (the window's Esc leaves it as it was). F10
    /// is let through and leaves the field as it was. Whether the key was the field's.
    fn edit_key(&mut self, command: Command, ctx: &mut Ctx<'_>) -> bool {
        match command {
            Command::Toggle => {
                self.screen.editing = None;
                false
            }
            Command::Confirm => {
                self.edit_commit(ctx, false);
                true
            }
            Command::Place => {
                self.edit_commit(ctx, true);
                true
            }
            _ => {
                let Some(editing) = self.screen.editing.as_mut() else {
                    return true;
                };
                let chars = editing.text.chars().count();
                match command {
                    Command::Erase if editing.caret > 0 => {
                        let from = char_at(&editing.text, editing.caret - 1);
                        let to = char_at(&editing.text, editing.caret);
                        editing.text.replace_range(from..to, "");
                        editing.caret -= 1;
                    }
                    Command::Delete if editing.caret < chars => {
                        let from = char_at(&editing.text, editing.caret);
                        let to = char_at(&editing.text, editing.caret + 1);
                        editing.text.replace_range(from..to, "");
                    }
                    Command::Less => editing.caret = editing.caret.saturating_sub(1),
                    Command::More => editing.caret = (editing.caret + 1).min(chars),
                    _ => {}
                }
                true
            }
        }
    }

    /// A key the panels take before the mode's own do: one typed into a field, Enter that
    /// opens a field, and the arrows that scroll the keys panel. Whether it was the panels'.
    pub(crate) fn panel_command(&mut self, command: Command, ctx: &mut Ctx<'_>) -> bool {
        if self.screen.editing.is_some() {
            return self.edit_key(command, ctx);
        }
        // While a prefab is being placed the catalog stands in for the left panel and its
        // search takes the keys (card 5): Enter is nobody's to open a field with, and the
        // arrows step no row behind the catalog.
        if self.placing.is_some() {
            return false;
        }
        // Enter on a field opens it (a patrol under way keeps Enter for itself).
        if command == Command::Confirm && self.patrol.is_none() {
            let texts = ctx.session.texts();
            let rows = self.panel_controls(ctx.session.current_world(), &texts);
            let field = matches!(
                rows.get(self.chosen_row()).and_then(|r| r.control.as_ref()),
                Some(Control::Field { .. })
            );
            if field {
                let row = self.chosen_row();
                self.edit_begin(ctx, row);
                return true;
            }
        }
        // The arrows step the row the ring is on, as its keys always did: a slider or a dial
        // by its step, a tenth of it with Shift (a segment to its neighbour, a button not).
        if matches!(command, Command::Less | Command::More)
            && self.panel() != crate::Panel::Closed
            && !self.screen.help
        {
            self.panel_step(command == Command::More, ctx);
            return true;
        }
        if self.screen.help && matches!(command, Command::ListUp | Command::ListDown) {
            let down = command == Command::ListDown;
            self.screen.scroll = if down {
                self.screen.scroll.saturating_add(1)
            } else {
                self.screen.scroll.saturating_sub(1)
            };
            return true;
        }
        false
    }

    /// The left button went down over one of the screen's panels: the ring comes to the row,
    /// a slider or a dial is held (it sends when let go), and a field opens.
    pub(crate) fn panel_press(&mut self, ctx: &Ctx<'_>) {
        let Some(frame) = self.panel_here(ctx) else {
            return;
        };
        let Some([x, y]) = self.pointer else {
            return;
        };
        let at = [x as f32, y as f32];
        let Some(row) = row_under(&frame, at) else {
            return;
        };
        let Some(index) = row_index(&row) else {
            return;
        };
        self.choose_row(index);
        let caps = caps_of(&frame, &row.id);
        let PanelRowKind::Control { control, .. } = &row.kind else {
            return;
        };
        match control {
            panel::Control::Slider { .. } => {
                self.screen.press = Some(Press::Slider {
                    row: index,
                    beside: false,
                });
            }
            panel::Control::Dial { .. } => {
                let (track, dial) = panel::dial_parts(
                    &self.screen.measure,
                    &row.area,
                    caps,
                    &row.text,
                    &row.detail,
                );
                if dial.contains(at) {
                    self.screen.press = Some(Press::Dial { row: index });
                } else if track.contains(at) {
                    self.screen.press = Some(Press::Slider {
                        row: index,
                        beside: true,
                    });
                }
            }
            panel::Control::Step => {
                let (less, more) = panel::step_boxes(
                    &self.screen.measure,
                    &row.area,
                    caps,
                    &row.text,
                    &row.detail,
                );
                if less.contains(at) {
                    self.screen.press = Some(Press::Step {
                        row: index,
                        more: false,
                    });
                } else if more.contains(at) {
                    self.screen.press = Some(Press::Step {
                        row: index,
                        more: true,
                    });
                }
            }
            panel::Control::Field { .. } => self.edit_begin(ctx, index),
            _ => {}
        }
    }

    /// The left button came up over one of the screen's panels: what was held sends its
    /// value where it was let go, once; a click that landed on a segment or a button sends
    /// its command; a field the pointer left sends its text. Whether the release was the
    /// panels' (the world is not clicked then).
    pub(crate) fn panel_release(&mut self, ctx: &mut Ctx<'_>) -> bool {
        let held = self.screen.press.take();
        let frame = self.panel_here(ctx);
        let at = self.pointer.map(|[x, y]| [x as f32, y as f32]);
        let under = frame
            .as_ref()
            .zip(at)
            .and_then(|(frame, at)| row_under(frame, at));
        // A field is open and the pointer is elsewhere: it is left, its text stands.
        let on_field = under.as_ref().is_some_and(|row| {
            matches!(
                &row.kind,
                PanelRowKind::Control {
                    control: panel::Control::Field { .. },
                    ..
                }
            )
        });
        if self.screen.editing.is_some() && !on_field {
            self.edit_commit(ctx, false);
        }
        let (Some(frame), Some(at)) = (frame, at) else {
            return held.is_some();
        };
        if let Some(press) = held {
            let Some(row) = frame.row(&format!("row:{}", press.row())).cloned() else {
                return true;
            };
            let caps = caps_of(&frame, &row.id);
            let sends: Vec<(Number, f64)> = {
                let texts = ctx.session.texts();
                let typed = self.panel_controls(ctx.session.current_world(), &texts);
                match (
                    press,
                    typed.get(press.row()).and_then(|r| r.control.as_ref()),
                ) {
                    (Press::Slider { beside: false, .. }, Some(Control::Slider(number))) => {
                        let track = panel::track(
                            &self.screen.measure,
                            &row.area,
                            caps,
                            &row.text,
                            &row.detail,
                        );
                        vec![(
                            number.clone(),
                            number.at_share(panel::share_at(&track, at[0])),
                        )]
                    }
                    (Press::Step { more, .. }, Some(Control::Step(number))) => {
                        let way = if more { 1 } else { -1 };
                        vec![(number.clone(), number.stepped(way, self.shift()))]
                    }
                    (Press::Dial { .. }, Some(Control::Dial { turn, .. })) => {
                        let (_, dial) = panel::dial_parts(
                            &self.screen.measure,
                            &row.area,
                            caps,
                            &row.text,
                            &row.detail,
                        );
                        let deg = panel::bearing_at(&dial, at).unwrap_or(turn.now as f32);
                        vec![(turn.clone(), turn.kept(f64::from(deg)))]
                    }
                    (Press::Slider { beside: true, .. }, Some(Control::Dial { speed, .. })) => {
                        let (track, _) = panel::dial_parts(
                            &self.screen.measure,
                            &row.area,
                            caps,
                            &row.text,
                            &row.detail,
                        );
                        vec![(
                            speed.as_ref().clone(),
                            speed.at_share(panel::share_at(&track, at[0])),
                        )]
                    }
                    _ => Vec::new(),
                }
            };
            let label = row.text.clone();
            for (number, value) in sends {
                self.send_number(&number, value, &label, ctx);
            }
            return true;
        }
        // A click (nothing was held) on a segment or a button: its command; any other row
        // of the panels takes the ring only.
        let Some(row) = under else {
            return false;
        };
        let Some(index) = row_index(&row) else {
            return false;
        };
        self.choose_row(index);
        let PanelRowKind::Control { control, .. } = &row.kind else {
            return true;
        };
        let caps = caps_of(&frame, &row.id);
        // A side selects the characters of it that are up; nothing is sent.
        if let (panel::Control::Side { .. }, Some(Control::Side { side, .. })) = (
            control,
            self.panel_controls(ctx.session.current_world(), &ctx.session.texts())
                .get(index)
                .and_then(|r| r.control.as_ref()),
        ) {
            self.select_side(side.clone(), ctx);
            return true;
        }
        let acts: Vec<Act> = {
            let texts = ctx.session.texts();
            let typed = self.panel_controls(ctx.session.current_world(), &texts);
            let chosen = typed.get(index).and_then(|r| r.control.as_ref());
            match (control, chosen) {
                // A segment of a segmented control, or a chip of a relation row: the choice
                // under the pointer.
                (_, Some(Control::Segmented { choices, .. })) => control
                    .segments_in(
                        &self.screen.measure,
                        &row.area,
                        caps,
                        &row.text,
                        &row.detail,
                    )
                    .iter()
                    .position(|area| area.contains(at))
                    .and_then(|at| choices.get(at))
                    .map(|choice| choice.acts.clone())
                    .unwrap_or_default(),
                (panel::Control::Button, Some(Control::Button { act })) => vec![act.clone()],
                // The × of a waiting order takes it off.
                (panel::Control::Cross, Some(Control::Cross { act })) => vec![act.clone()],
                _ => Vec::new(),
            }
        };
        let label = row.text.clone();
        let sent = !acts.is_empty();
        for Act { command, params } in acts {
            self.send(&command, params, ctx, || label.clone());
        }
        if sent {
            // What the rows say changed: it is read again at once.
            self.read_world(ctx);
            self.read_panel(ctx);
        }
        true
    }

    /// The left or the right arrow on the row the ring is on (`more`: the right): a slider's
    /// or a dial's number a step (a tenth with Shift), another row the command its keys
    /// always sent; a row without one says so.
    fn panel_step(&mut self, more: bool, ctx: &mut Ctx<'_>) {
        let fine = self.shift();
        let (act, label) = {
            let texts = ctx.session.texts();
            let typed = self.panel_controls(ctx.session.current_world(), &texts);
            let last = typed.len().saturating_sub(1);
            match typed.get(self.chosen_row().min(last)) {
                Some(row) => {
                    let way = if more { 1 } else { -1 };
                    let act = match row.control.as_ref() {
                        Some(Control::Slider(number))
                        | Some(Control::Dial { turn: number, .. }) => {
                            number.act(number.stepped(way, fine))
                        }
                        _ if fine => None,
                        _ => {
                            if more {
                                row.more.clone()
                            } else {
                                row.less.clone()
                            }
                        }
                    };
                    (act, row.label.clone())
                }
                None => return,
            }
        };
        match act {
            Some(Act { command, params }) => {
                self.send(&command, params, ctx, || label);
                // What the rows say is read again at once.
                self.read_world(ctx);
                self.read_panel(ctx);
            }
            None => self.tell(format!("Game master: `{label}` has no such change.")),
        }
    }

    /// A number's command for `value`, when it is a change, told with the row's `label`.
    fn send_number(&mut self, number: &Number, value: f64, label: &str, ctx: &mut Ctx<'_>) {
        if let Some(Act { command, params }) = number.act(value) {
            self.send(&command, params, ctx, || label.to_owned());
            self.read_world(ctx);
            self.read_panel(ctx);
        }
    }

    /// One notch of the wheel over the left panel scrolls it when its rows do not all fit:
    /// the keys panel, and any other as well (an inspector with a queue is taller than its
    /// room). The keys panel has no ring; in another panel the ring comes to the first row the
    /// notch scrolls in, or to the last one shown, so that the keys keep acting on a row that
    /// is seen. Whether it was the panel's.
    pub(crate) fn panel_wheel(&mut self, up: bool, ctx: &Ctx<'_>) -> bool {
        let Some(frame) = self.panel_here(ctx) else {
            return false;
        };
        let Some([x, y]) = self.pointer else {
            return false;
        };
        let at = [x as f32, y as f32];
        let over_left = |p: &panel::Panel| {
            p.area.contains(at)
                && p.rows
                    .iter()
                    .any(|row| row_index(row).is_some() || row.id.starts_with("key:"))
        };
        if !frame.panels.iter().any(over_left) {
            return false;
        }
        let Some(size) = clean_size(self.size[0], self.size[1]) else {
            return false;
        };
        let texts = ctx.session.texts();
        let world = ctx.session.current_world();
        let max_rows_h = self.left_room(size, &texts);
        let Some(unplaced) = self.left_unplaced(world, size, &texts) else {
            return false;
        };
        let rows = unplaced.rows.len();
        if rows <= fit(&unplaced.heights, 0, max_rows_h).0 {
            return false;
        }
        let scroll = self.screen.scroll;
        let scroll = if up {
            scroll.saturating_sub(WHEEL_ROWS)
        } else {
            scroll.saturating_add(WHEEL_ROWS)
        }
        .min(rows - 1);
        self.screen.scroll = scroll;
        if !self.screen.help {
            // The ring stays on a shown row: the first the notch scrolled in when it was
            // above them, the last shown when it was under them.
            let (count, _) = fit(&unplaced.heights, scroll, max_rows_h);
            let last_shown = (scroll + count.max(1)).saturating_sub(1).min(rows - 1);
            let chosen = self.chosen_row().min(rows - 1);
            self.choose_row(if chosen < scroll {
                scroll
            } else if chosen > last_shown {
                last_shown
            } else {
                chosen
            });
        }
        self.keep_in_view(world, &texts);
        true
    }

    /// The scroll of the left panel after an event: a panel just opened (or the keys panel)
    /// starts at its first row and lets a field go, the row the ring is on is shown, and the
    /// last page is full.
    pub(crate) fn keep_in_view(&mut self, world: &gamecraft_world::World, texts: &dyn Translate) {
        let seen = (self.panel(), self.screen.help);
        if self.screen.panel_seen != Some(seen) {
            self.screen.panel_seen = Some(seen);
            self.screen.scroll = 0;
            self.screen.editing = None;
            self.screen.press = None;
        }
        let Some(size) = clean_size(self.size[0], self.size[1]) else {
            return;
        };
        let max_rows_h = self.left_room(size, texts);
        let Some(unplaced) = self.left_unplaced(world, size, texts) else {
            self.screen.scroll = 0;
            return;
        };
        let rows = unplaced.rows.len();
        let (fit_all, _) = fit(&unplaced.heights, 0, max_rows_h);
        if rows <= fit_all {
            self.screen.scroll = 0;
            return;
        }
        let last = rows - 1;
        let mut scroll = self.screen.scroll.min(last);
        if !self.screen.help {
            // The ring's row is shown: never above the first shown, and down row by row
            // until it is among those that fit (at most a row each time).
            let chosen = self.chosen_row().min(last);
            scroll = scroll.min(chosen);
            for _ in 0..rows {
                let (count, _) = fit(&unplaced.heights, scroll, max_rows_h);
                if scroll + count > chosen {
                    break;
                }
                scroll = (scroll + 1).min(last);
            }
        }
        // Up again while the rows above all still fit: the last page is full.
        for _ in 0..rows {
            if scroll == 0 {
                break;
            }
            let (count, _) = fit(&unplaced.heights, scroll - 1, max_rows_h);
            if scroll - 1 + count >= rows {
                scroll -= 1;
            } else {
                break;
            }
        }
        self.screen.scroll = scroll;
    }

    /// How the typed row is drawn while the pointer holds its control, and what it says
    /// then: the value where the pointer is. `None` when the row is not the one held.
    pub(crate) fn held(
        &self,
        row: &PanelRow,
        control: Option<&Control>,
        caps: f32,
        texts: &dyn Translate,
        at: [f32; 2],
    ) -> Option<(String, panel::Control)> {
        let press = self.screen.press?;
        if row_index(row) != Some(press.row()) {
            return None;
        }
        match (press, control) {
            (Press::Slider { beside: false, .. }, Some(Control::Slider(number))) => {
                let track = panel::track(
                    &self.screen.measure,
                    &row.area,
                    caps,
                    &row.text,
                    &row.detail,
                );
                let value = number.at_share(panel::share_at(&track, at[0]));
                Some((
                    number.said(value, texts),
                    panel::Control::Slider {
                        share: number.share(value),
                        drag: true,
                    },
                ))
            }
            (Press::Slider { beside: true, .. }, Some(Control::Dial { turn, speed })) => {
                let (track, _) = panel::dial_parts(
                    &self.screen.measure,
                    &row.area,
                    caps,
                    &row.text,
                    &row.detail,
                );
                let value = speed.at_share(panel::share_at(&track, at[0]));
                Some((
                    speed.said(value, texts),
                    panel::Control::Dial {
                        deg: turn.now as f32,
                        drag: false,
                        share: speed.share(value),
                        sliding: true,
                    },
                ))
            }
            (Press::Dial { .. }, Some(Control::Dial { turn, speed })) => {
                let (_, dial) = panel::dial_parts(
                    &self.screen.measure,
                    &row.area,
                    caps,
                    &row.text,
                    &row.detail,
                );
                let deg = panel::bearing_at(&dial, at).unwrap_or(turn.now as f32);
                let value = turn.kept(f64::from(deg));
                Some((
                    turn.said(value, texts),
                    panel::Control::Dial {
                        deg: value as f32,
                        drag: true,
                        share: speed.share(speed.now),
                        sliding: false,
                    },
                ))
            }
            _ => None,
        }
    }
}
