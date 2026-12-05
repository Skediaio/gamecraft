//! The window's side of the pause menu (`docs/design/ui.md`): opening and closing it, the
//! pointer on it, and what a click, the wheel or a key on it asks for. Hooks of [`Game`]; what
//! the menu shows is the engine's and the host's (`gamecraft_engine::pause`,
//! `gamecraft_automation`), its layout and drawing the renderer's (`gamecraft_render::pause`).
//!
//! **The keys.** Escape opens the menu and closes it; the key that opens the inventory screen
//! closes the menu instead. While a rebind waits, the next key or button pressed is bound to
//! its action. While the menu is open the pointer is free, the character stands still and does
//! not fire (the window sends no movement), and the simulation runs on: the session has no
//! pause, so a menu over a running world is what there is (the window's own pause, `P`, is
//! separate).
//!
//! **The mouse.** A click on Resume closes the menu, on a HUD profile chooses it, on a language
//! chooses it, on the text size and the colours steps to the next choice, on reduced motion
//! turns it on or off, on a control makes the menu wait for its key, on a slider of the
//! volumes sets it where the pointer is (and keeps setting it while the button is held), on
//! Quit asks the window to close. The wheel scrolls the controls list, three rows a notch, and
//! no further than its last row (and the settings column too, at a text size of 200 %, where
//! they do not all fit). Every one of these is a [`PauseOp`], sent as `ui.act` to the
//! host: a profile is `hud.set`, a setting is `ui.setting`, a rebind is `input.bind` and a
//! volume is `audio.player.set`, as an agent would send them. The menu has no other door.

use super::Game;
use gamecraft_engine::controls::Input;
use gamecraft_project::pause_ui::PauseOp;
use gamecraft_render::pause::{PauseFrame, Placed, Target, place};
use serde_json::Value;
use std::sync::Arc;

/// How far one notch of the wheel scrolls the controls list, in rows.
pub const WHEEL_ROWS: i64 = 3;

/// The choice after `current` in `choices`, round to the first: what a click on a row of one
/// setting steps to. A current that is not among them goes to the first.
pub fn next_choice(choices: &[f64], current: f64) -> f64 {
    choices
        .iter()
        .position(|c| (c - current).abs() < 1e-9)
        .and_then(|i| choices.get(i + 1))
        .or_else(|| choices.first())
        .copied()
        .unwrap_or(1.0)
}

/// The name after `current` in `names`, round to the first.
pub fn next_name(names: &[String], current: &str) -> String {
    names
        .iter()
        .position(|n| n == current)
        .and_then(|i| names.get(i + 1))
        .or_else(|| names.first())
        .cloned()
        .unwrap_or_else(|| current.to_string())
}

/// The window's state of the pause menu: where the pointer is. Whether the menu is open, what
/// it shows and whether a rebind waits are the session's (`ui.open`, `ui.state`).
#[derive(Clone, Debug, Default)]
pub(super) struct PauseMenu {
    /// The cursor, in the window's logical pixels, and the window's logical size.
    cursor: Option<([f64; 2], [f64; 2])>,
    /// The picture's size in pixels as the renderer last drew the menu.
    picture: [f64; 2],
    /// The slider whose button is held, and the volume last asked for it.
    dragging: Option<(String, f64)>,
}

impl Game {
    /// Whether the pause menu is open.
    pub fn pause_open(&self) -> bool {
        self.session().pause_open()
    }

    /// The action whose key the menu waits for, when a rebind is under way.
    pub fn pause_rebinding(&self) -> Option<String> {
        self.session().pause_rebinding().map(|s| s.to_string())
    }

    /// Escape: opens the menu, or closes it.
    pub(super) fn pause_pressed(&mut self) {
        if self.pause_open() {
            self.pause_op(&PauseOp::Resume).ok();
            return;
        }
        self.session_mut().ui_open_pause();
    }

    /// The cursor moved: where it is, in the window's logical pixels and its size. On a
    /// slider whose button is held, the volume follows the pointer.
    pub(super) fn pause_cursor(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if x.is_finite() && y.is_finite() {
            self.pause.cursor = Some(([x, y], [width, height]));
        }
        self.pause_drag();
    }

    /// The slider that is held, if any, takes the volume at the pointer (a change of a
    /// hundredth at least).
    fn pause_drag(&mut self) {
        let Some((bus, last)) = self.pause.dragging.clone() else {
            return;
        };
        let Some(at) = self.pause_cursor_px() else {
            return;
        };
        let Some(volume) = self
            .pause_placed()
            .and_then(|placed| placed.slider_volume(&bus, [at[0] as f32, at[1] as f32]))
        else {
            return;
        };
        let volume = (volume * 100.0).round() / 100.0;
        if (volume - last).abs() < 0.005 {
            return;
        }
        self.pause.dragging = Some((bus.clone(), volume));
        self.pause_op(&PauseOp::Volume { bus, volume }).ok();
    }

    /// The key or button pressed while a rebind waits: bound to the waiting action, and taken
    /// (nothing else reads it). A release is nobody's.
    pub(super) fn pause_takes_key(&mut self, input: Input, pressed: bool) -> bool {
        if !pressed || self.pause_rebinding().is_none() {
            return false;
        }
        // Escape calls the rebind off and keeps the menu open; any other key or button is bound.
        if input == Input::Escape {
            self.pause_op(&PauseOp::CancelRebind).ok();
            return true;
        }
        self.pause_press(input);
        true
    }

    /// The key or button pressed while a rebind waits: bound to the waiting action as
    /// `input.bind` binds it, and the answer of `ui.act` (a key that is no input is refused
    /// there: the menu shows why). The window's controls follow the host's map. `None` when
    /// no rebind waits.
    pub fn pause_press(&mut self, input: Input) -> Option<Value> {
        let pressed = self.host.press_for_rebind(input.name())?;
        self.refresh_controls();
        self.player_stale = true;
        Some(pressed)
    }

    /// A mouse button while the menu is open: whether the menu took it (a click of the left
    /// button on a row is the row's operation).
    pub(super) fn pause_button(&mut self, input: Input, pressed: bool) -> bool {
        if !self.pause_open() {
            return false;
        }
        if input != Input::MouseLeft {
            return true;
        }
        if !pressed {
            // The slider is let go of.
            self.pause.dragging = None;
            return true;
        }
        if let Some(at) = self.pause_cursor_px() {
            self.pause_click(at).map(Result::ok);
        }
        true
    }

    /// A click of the left button at `at` (pixels of the picture) on the open menu: whether
    /// the menu took it, and the answer of the row's operation (`ui.act`'s).
    pub fn pause_click(&mut self, at: [f64; 2]) -> Option<Result<Value, String>> {
        if !self.pause_open() {
            return None;
        }
        let placed = self.pause_placed()?;
        let settings = self.host.pause_view().settings;
        let op = match placed.hit([at[0] as f32, at[1] as f32]) {
            Some(Target::Resume) => PauseOp::Resume,
            Some(Target::Profile(id)) => PauseOp::Hud { profile: id },
            Some(Target::Language(lang)) => PauseOp::Language { lang },
            Some(Target::TextSize) => PauseOp::TextSize {
                ui_scale: next_choice(&settings.ui_scale_choices, settings.ui_scale),
            },
            Some(Target::Colours) => PauseOp::Palette {
                palette: next_name(&settings.palettes, &settings.palette),
            },
            Some(Target::ReduceMotion) => PauseOp::ReduceMotion {
                on: !settings.reduce_motion,
            },
            // A control: the menu waits for its key; the same control again calls it off.
            Some(Target::Action(id)) if self.pause_rebinding().as_deref() == Some(&id) => {
                PauseOp::CancelRebind
            }
            Some(Target::Action(id)) => PauseOp::Rebind {
                action: id,
                key: None,
            },
            Some(Target::Mixer(bus)) => {
                let volume = placed.slider_volume(&bus, [at[0] as f32, at[1] as f32])?;
                let volume = (volume * 100.0).round() / 100.0;
                self.pause.dragging = Some((bus.clone(), volume));
                PauseOp::Volume { bus, volume }
            }
            Some(Target::Quit) => PauseOp::Quit,
            None => return Some(Ok(Value::Null)),
        };
        Some(self.pause_op(&op))
    }

    /// Does `op` on the open menu, as `ui.act` to the host: the host sends `hud.set`,
    /// `input.bind` and `audio.player.set` as an agent would, and the window's controls and
    /// volumes follow the host. The
    /// answer is the command's (what was sent, under `sent`); a refusal in it is the menu's to
    /// show, and anything else that goes wrong is told.
    pub fn pause_op(&mut self, op: &PauseOp) -> Result<Value, String> {
        let answer = self.host.execute("ui.act", &op.to_value());
        if let Err(why) = &answer {
            self.told.push(format!("The menu: {why}"));
        }
        self.refresh_controls();
        self.player_stale = true;
        answer
    }

    /// One notch of the wheel while the menu is open: the controls list moves [`WHEEL_ROWS`]
    /// rows (up: towards its top), and no further than the row that puts its last row at the
    /// bottom of the list, or than the scroll that brings the settings column's last block
    /// into view where they do not all fit. The pace's axis does not step meanwhile.
    pub(super) fn pause_wheel(&mut self, up: bool) {
        let Some(placed) = self.pause_placed() else {
            return;
        };
        let window = placed.list;
        let max = window.max_scroll().max(placed.settings_list.max_scroll()) as i64;
        let now = window.first as i64;
        let to = if up {
            now - WHEEL_ROWS
        } else {
            now + WHEEL_ROWS
        }
        .clamp(0, max);
        if to != now {
            self.pause_op(&PauseOp::Scroll { by: to - now }).ok();
        }
    }

    /// The menu laid out on the picture as the renderer last drew it; `None` while closed.
    pub fn pause_placed(&self) -> Option<Placed> {
        if !self.pause_open() {
            return None;
        }
        let view = self.host.pause_view();
        let size = self.pause.picture;
        if !(size[0] > 0.0 && size[1] > 0.0) {
            return None;
        }
        Some(place(
            &view,
            [size[0] as f32, size[1] as f32],
            &self.theme(),
        ))
    }

    /// What the renderer draws of the menu on a picture of `width` x `height` pixels, with the
    /// pointer; `None` while it is closed.
    pub fn pause_frame(&mut self, width: u32, height: u32) -> Option<PauseFrame> {
        self.pause.picture = [f64::from(width.max(1)), f64::from(height.max(1))];
        if !self.pause_open() {
            return None;
        }
        Some(PauseFrame {
            view: Arc::new(self.host.pause_view()),
            pointer: self.pause_cursor_px().map(|p| [p[0] as f32, p[1] as f32]),
        })
    }

    /// Whether the menu asked the window to close (Quit), once.
    pub fn take_quit(&mut self) -> bool {
        self.session_mut().take_quit()
    }

    /// What the menu shows, for a test or a tool: `ui.state`'s answer.
    pub fn pause_state(&mut self) -> Value {
        self.host
            .execute("ui.state", &serde_json::json!({}))
            .unwrap_or(Value::Null)
    }

    /// The cursor in pixels of the picture.
    fn pause_cursor_px(&self) -> Option<[f64; 2]> {
        let (at, window) = self.pause.cursor?;
        if !(window[0] > 0.0 && window[1] > 0.0) {
            return None;
        }
        Some([
            at[0] * self.pause.picture[0] / window[0],
            at[1] * self.pause.picture[1] / window[1],
        ])
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn a_click_steps_through_the_choices_round_to_the_first() {
        let sizes = [0.75, 1.0, 1.25, 1.5, 2.0];
        assert_eq!(next_choice(&sizes, 1.0), 1.25);
        assert_eq!(next_choice(&sizes, 2.0), 0.75);
        assert_eq!(next_choice(&sizes, 1.1), 0.75, "a size that is not listed");
        let names = ["default", "high_contrast"].map(String::from).to_vec();
        assert_eq!(next_name(&names, "default"), "high_contrast");
        assert_eq!(next_name(&names, "high_contrast"), "default");
        assert_eq!(next_name(&[], "default"), "default");
    }
}
