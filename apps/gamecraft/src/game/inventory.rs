//! The window's side of the inventory screen (`docs/design/ui.md`): opening and closing it,
//! the pointer on it, and what a drag, a double click or a key on it asks for. Hooks of
//! [`Game`]; what the screen shows and its operations are the engine's
//! (`gamecraft_engine::ui_cmds`), its layout and drawing the renderer's
//! (`gamecraft_render::inventory`).
//!
//! **The keys.** `inventory` (bound by a pack or the player) opens the screen with the ground
//! within reach as its other pane, and closes it; `interact` on a body or a crate with a
//! container opens it with that container; Escape closes it. While it is open the pointer is
//! free, the character stands still and does not fire (the window sends no movement), and the
//! simulation runs on. `inventory_take`, `inventory_take_all` and `inventory_drop` act on the
//! item under the pointer; `inventory_fold`, and the right button, unfold the container under
//! the pointer or fold it again (a container inside a container starts folded: one row with a
//! count of what it holds).
//!
//! **A long slot and a stack** (2026-12-08). A slot the layout draws in a box is a list of its
//! own: the wheel over the box scrolls it, and signs above and below it say what is left out.
//! `inventory_split`, or the left button with Shift held, on a stack opens the count entry of a
//! split (half the stack): its minus and plus, the wheel over it, move the count, its button,
//! the key again or Shift on the stack again make the split, Escape closes the entry first.
//!
//! **The mouse.** A drag of the left button takes an item: let go on a slot (its name, its box
//! or an item in it) it moves there, on the other pane anywhere else into the first slot that
//! takes it, outside both panes onto the ground. A double click sends it to the other pane. The
//! right button on a container that folds unfolds it, or folds it again. The wheel scrolls the
//! list of the pane under the pointer, three rows a notch, and no further than its last row.
//! Every one of these is a [`ScreenOp`], which the engine turns into the commands an agent
//! would send: the screen has no other door.

use super::Game;
use gamecraft_engine::controls::Input;
use gamecraft_project::inventory_ui::{Pane, ScreenOp};
use gamecraft_render::inventory::{InventoryFrame, ListWindow, Placed, SplitHit, place};
use serde_json::Value;
use std::sync::Arc;

/// How far the pointer moves, pixels of the picture, before a press becomes a drag.
const DRAG_PX: f64 = 4.0;
/// The most time between the two clicks of a double click, seconds of the window's clock.
const DOUBLE_CLICK_S: f64 = 0.4;
/// How far one notch of the wheel scrolls the list under the pointer, in rows.
pub const WHEEL_ROWS: i64 = 3;

/// An item taken with the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    item: u64,
    from_px: [f64; 2],
    moved: bool,
    /// Pressed on a stack with Shift held: let go without moving, it asks to split the stack.
    split: bool,
}

/// The window's state of the inventory screen: where the pointer is and what it holds. Whether
/// the screen is open is the session's (`ui.open`, `ui.close`).
#[derive(Clone, Debug, Default)]
pub(super) struct InventoryScreen {
    /// The cursor, in the window's logical pixels, and the window's logical size.
    cursor: Option<([f64; 2], [f64; 2])>,
    /// The picture's size in pixels as the renderer last drew the screen.
    picture: [f64; 2],
    drag: Option<Drag>,
    /// The last click: the item and when.
    click: Option<(u64, f64)>,
}

impl Game {
    /// Whether the inventory screen of the player is open.
    pub fn inventory_open(&self) -> bool {
        let player = self.player();
        self.session()
            .ui_open_for()
            .is_some_and(|(who, _)| player.is_some_and(|p| p == who))
    }

    /// The `inventory` key: opens the player's screen on the ground within reach, or closes it.
    pub(super) fn inventory_pressed(&mut self) {
        // The start menu stays (`game/menu.rs`).
        if self.start_menu_stays() {
            return;
        }
        if self.inventory_open() {
            self.inventory_close();
            return;
        }
        let Some(player) = self.player() else {
            return;
        };
        if let Err(why) = self.session_mut().ui_open(player, None) {
            self.told
                .push(format!("The inventory does not open: {why}"));
        }
        self.inventory = InventoryScreen {
            cursor: self.inventory.cursor,
            picture: self.inventory.picture,
            ..InventoryScreen::default()
        };
    }

    /// Closes the screen (the key again, Escape).
    pub(super) fn inventory_close(&mut self) {
        if self.inventory_open() {
            self.session_mut().ui_close();
        }
        self.inventory.drag = None;
    }

    /// Escape: the count entry of a split closes first; with none open, the screen does.
    pub(super) fn inventory_escape(&mut self) {
        if self.inventory_open()
            && self
                .session()
                .ui_view()
                .is_some_and(|view| view.split.is_some())
        {
            self.inventory_op(&ScreenOp::SplitCancel);
            return;
        }
        self.inventory_close();
    }

    /// What a tick's answer means for the screen: the player's `interact` with a container
    /// (a body that is down, a crate) opens the screen on it.
    pub(super) fn inventory_note(&mut self, answer: &Value) {
        let Some(player) = self.player() else {
            return;
        };
        let events = answer.get("events").and_then(Value::as_array);
        let target = events.into_iter().flatten().find_map(|e| {
            (e.get("event").and_then(Value::as_str) == Some("interact")
                && e.get("who").and_then(Value::as_u64) == Some(player.0))
            .then(|| e.get("target").and_then(Value::as_u64))
            .flatten()
        });
        let Some(target) = target.map(gamecraft_world::EntityId) else {
            return;
        };
        let has_container = self
            .session()
            .current_world()
            .entity(target)
            .is_some_and(|e| e.container().is_some());
        if !has_container {
            return;
        }
        // A container the player may not take from stays shut; nothing is said (the prompt
        // would not have shown).
        if self.session_mut().ui_open(player, Some(target)).is_ok() {
            self.inventory.drag = None;
        }
    }

    /// The cursor moved: where it is, in the window's logical pixels and its size.
    pub(super) fn inventory_cursor(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        self.inventory.cursor = Some(([x, y], [width, height]));
        let at = cursor_px(&self.inventory);
        if let (Some(drag), Some(at)) = (self.inventory.drag.as_mut(), at) {
            let (dx, dy) = (at[0] - drag.from_px[0], at[1] - drag.from_px[1]);
            if (dx * dx + dy * dy).sqrt() > DRAG_PX {
                drag.moved = true;
            }
        }
    }

    /// A mouse button while the screen is open: whether the screen took it. The left button
    /// takes an item; the right button, pressed on a container that folds, unfolds it or folds
    /// it again.
    pub(super) fn inventory_button(&mut self, input: Input, pressed: bool) -> bool {
        if !self.inventory_open() {
            return false;
        }
        if input == Input::MouseRight {
            // The screen's while it is the one on top: the map and the game master's camera
            // have the right button of their own when either is up.
            if pressed && !self.map_open() && self.gm_camera().is_none() {
                self.inventory_fold_under_pointer();
            }
            return true;
        }
        if input != Input::MouseLeft {
            return false;
        }
        let (Some(placed), Some(at)) = (self.inventory_placed(), cursor_px(&self.inventory)) else {
            return true;
        };
        let hit = placed.hit([at[0] as f32, at[1] as f32]);
        if pressed {
            // A button of the count entry of a split: its minus, its plus or the split itself.
            if let Some(button) = hit.split {
                self.inventory.drag = None;
                self.inventory_split_button(button);
                return true;
            }
            // A stack pressed with Shift held asks to split it when the pointer is let go
            // where it was pressed.
            let split = self.inventory_stack_under_pointer();
            let split = hit.item.is_some() && split == hit.item && self.shift_held();
            self.inventory.drag = hit.item.map(|item| Drag {
                item,
                from_px: at,
                moved: false,
                split,
            });
            return true;
        }
        let Some(drag) = self.inventory.drag.take() else {
            return true;
        };
        if !drag.moved {
            if drag.split {
                self.inventory.click = None;
                self.inventory_op(&ScreenOp::Split {
                    item: drag.item,
                    count: None,
                });
                return true;
            }
            // A click; the second on the same item soon after is a double click.
            // The shortest the time between the two can have been: a slow frame parts no
            // double click.
            let seen = self.controls.seen();
            let from_s = self.clock_s + seen.from_ms / 1000.0;
            let to_s = self.clock_s + seen.to_ms / 1000.0;
            match self.inventory.click {
                Some((item, at_s)) if item == drag.item && from_s - at_s <= DOUBLE_CLICK_S => {
                    self.inventory.click = None;
                    self.inventory_op(&ScreenOp::Activate { item: drag.item });
                }
                _ => self.inventory.click = Some((drag.item, to_s)),
            }
            return true;
        }
        let view = self.session().ui_view();
        let from = view.as_ref().and_then(|v| v.pane_of(drag.item));
        let op = match (hit.slot, hit.pane) {
            (Some(to), _) => Some(ScreenOp::Move {
                item: drag.item,
                to,
            }),
            (None, Some(pane)) if Some(pane) != from => Some(ScreenOp::ToPane {
                item: drag.item,
                pane,
            }),
            (None, Some(_)) => None,
            (None, None) => Some(ScreenOp::Drop { item: drag.item }),
        };
        if let Some(op) = op {
            self.inventory_op(&op);
        }
        true
    }

    /// The pointer was let go: what it dragged is put back.
    pub(super) fn inventory_release(&mut self) {
        self.inventory.drag = None;
    }

    /// The keys of the screen: take or drop the item under the pointer, take everything,
    /// unfold the container under the pointer (fold it again), or split the stack under it.
    pub(super) fn inventory_key(&mut self, op: InventoryKey) {
        if !self.inventory_open() {
            return;
        }
        if op == InventoryKey::Fold {
            self.inventory_fold_under_pointer();
            return;
        }
        if op == InventoryKey::Split {
            self.inventory_split();
            return;
        }
        let under = self
            .inventory_placed()
            .zip(cursor_px(&self.inventory))
            .and_then(|(placed, at)| placed.hit([at[0] as f32, at[1] as f32]).item);
        let op = match (op, under) {
            (InventoryKey::TakeAll, _) => ScreenOp::TakeAll,
            // Handled above.
            (InventoryKey::Fold, _) | (InventoryKey::Split, _) => return,
            (InventoryKey::Take, Some(item)) => ScreenOp::Take { item },
            (InventoryKey::Drop, Some(item)) => ScreenOp::Drop { item },
            (_, None) => return,
        };
        self.inventory_op(&op);
    }

    /// Unfolds the container under the pointer, or folds it again: only when the pointer is on
    /// an item the screen shows with something to fold (an engine error would say as much;
    /// here nothing happens, as for the other keys without an item under the pointer).
    fn inventory_fold_under_pointer(&mut self) {
        let Some(item) = self
            .inventory_placed()
            .zip(cursor_px(&self.inventory))
            .and_then(|(placed, at)| placed.hit([at[0] as f32, at[1] as f32]).item)
        else {
            return;
        };
        let folds = self
            .session()
            .ui_view()
            .and_then(|v| v.shown_item(item).map(|(_, shown)| shown.folded.is_some()))
            .unwrap_or(false);
        if folds {
            self.inventory_op(&ScreenOp::Fold { item });
        }
    }

    /// The stack under the pointer: an item the screen shows with two units or more in a
    /// slot, else `None`.
    fn inventory_stack_under_pointer(&self) -> Option<u64> {
        let placed = self.inventory_placed()?;
        let at = cursor_px(&self.inventory)?;
        let item = placed.hit([at[0] as f32, at[1] as f32]).item?;
        let stack = self
            .session()
            .ui_view()
            .and_then(|view| view.shown_item(item).map(|(_, shown)| shown.count >= 2))?;
        stack.then_some(item)
    }

    /// The `inventory_split` key: the stack under the pointer opens the count entry of a
    /// split; with the entry open, for that stack or with the pointer on no other stack, the
    /// split is made with the entry's count (the engine tells one from the other).
    fn inventory_split(&mut self) {
        let entry = self
            .session()
            .ui_view()
            .and_then(|view| view.split.map(|split| split.item));
        let Some(item) = self.inventory_stack_under_pointer().or(entry) else {
            return;
        };
        self.inventory_op(&ScreenOp::Split { item, count: None });
    }

    /// A button of the count entry of a split was pressed: its minus or its plus moves the
    /// count by one unit, and the split itself is made with the entry's count.
    fn inventory_split_button(&mut self, button: SplitHit) {
        let op = match button {
            SplitHit::Minus => ScreenOp::SplitCount { by: -1 },
            SplitHit::Plus => ScreenOp::SplitCount { by: 1 },
            SplitHit::Confirm => {
                let Some(item) = self
                    .session()
                    .ui_view()
                    .and_then(|view| view.split.map(|split| split.item))
                else {
                    return;
                };
                ScreenOp::Split { item, count: None }
            }
        };
        self.inventory_op(&op);
    }

    /// Whether a Shift key is held (either one).
    fn shift_held(&self) -> bool {
        self.key_held(Input::ShiftLeft) || self.key_held(Input::ShiftRight)
    }

    /// Does `op` on the open screen: the engine sends the commands. A refusal is shown on the
    /// screen; anything else that goes wrong is told.
    pub fn inventory_op(&mut self, op: &ScreenOp) {
        if let Err(why) = self.session_mut().ui_apply(op) {
            self.told.push(format!("The inventory: {why}"));
        }
        self.player_stale = true;
    }

    /// One notch of the wheel while the screen is open: the list of the pane under the pointer
    /// moves [`WHEEL_ROWS`] rows (up: towards its top), and no further than the row that puts
    /// its last row at the bottom of the pane. Over the box of a slot, that box's own list
    /// moves instead; over the count entry of a split, its count moves by one unit. The pace's
    /// axis does not step meanwhile.
    pub(super) fn inventory_wheel(&mut self, up: bool) {
        let Some(placed) = self.inventory_placed() else {
            return;
        };
        let Some(at) = cursor_px(&self.inventory) else {
            return;
        };
        let at = [at[0] as f32, at[1] as f32];
        // A slot box is a list of its own.
        if let Some(b) = placed.boxes.iter().find(|b| b.area.contains(at)) {
            self.inventory_scroll_box(b.pane, &b.target.slot, up, b.window);
            return;
        }
        if placed.split.is_some_and(|entry| entry.area.contains(at)) {
            self.inventory_op(&ScreenOp::SplitCount {
                by: if up { 1 } else { -1 },
            });
            return;
        }
        let Some(pane) = placed.hit(at).pane else {
            return;
        };
        let Some(window) = placed.list(pane) else {
            return;
        };
        let now = window.first as i64;
        let to = if up {
            now - WHEEL_ROWS
        } else {
            now + WHEEL_ROWS
        }
        .clamp(0, window.max_scroll() as i64);
        if to != now {
            self.inventory_op(&ScreenOp::Scroll {
                pane,
                by: to - now,
                slot: None,
            });
        }
    }

    /// One notch of the wheel over the box of slot `slot` of `pane`: its list moves
    /// [`WHEEL_ROWS`] rows from the item `window` shows first, no further than its last item.
    fn inventory_scroll_box(&mut self, pane: Pane, slot: &str, up: bool, window: ListWindow) {
        let now = window.first as i64;
        let to = if up {
            now - WHEEL_ROWS
        } else {
            now + WHEEL_ROWS
        }
        .clamp(0, window.max_scroll() as i64);
        if to != now {
            self.inventory_op(&ScreenOp::Scroll {
                pane,
                by: to - now,
                slot: Some(slot.to_string()),
            });
        }
    }

    /// The screen laid out on the picture as the renderer last drew it; `None` while closed.
    pub fn inventory_placed(&self) -> Option<Placed> {
        if !self.inventory_open() {
            return None;
        }
        let view = self.session().ui_view()?;
        let layout = self.session().inventory_layout();
        let size = self.inventory.picture;
        if !(size[0] > 0.0 && size[1] > 0.0) {
            return None;
        }
        Some(place(
            &view,
            layout.as_deref(),
            [size[0] as f32, size[1] as f32],
            &self.theme(),
        ))
    }

    /// What the renderer draws of the screen on a picture of `width` x `height` pixels, with the
    /// pointer and what it drags; `None` while it is closed.
    pub fn inventory_frame(&mut self, width: u32, height: u32) -> Option<InventoryFrame> {
        self.inventory.picture = [f64::from(width.max(1)), f64::from(height.max(1))];
        if !self.inventory_open() {
            self.inventory.drag = None;
            return None;
        }
        let view = self.session().ui_view()?;
        Some(InventoryFrame {
            view: Arc::new(view),
            layout: self.session().inventory_layout(),
            pointer: cursor_px(&self.inventory).map(|p| [p[0] as f32, p[1] as f32]),
            dragging: self.inventory.drag.filter(|d| d.moved).map(|d| d.item),
        })
    }

    /// The pane the item under the pointer is in, for a test or a tool.
    pub fn inventory_pane_under_pointer(&self) -> Option<Pane> {
        let placed = self.inventory_placed()?;
        let at = cursor_px(&self.inventory)?;
        placed.hit([at[0] as f32, at[1] as f32]).pane
    }
}

/// A key of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InventoryKey {
    Take,
    TakeAll,
    Drop,
    Fold,
    Split,
}

/// The cursor in pixels of the picture.
fn cursor_px(screen: &InventoryScreen) -> Option<[f64; 2]> {
    let (at, window) = screen.cursor?;
    if !(window[0] > 0.0 && window[1] > 0.0) {
        return None;
    }
    Some([
        at[0] * screen.picture[0] / window[0],
        at[1] * screen.picture[1] / window[1],
    ])
}
