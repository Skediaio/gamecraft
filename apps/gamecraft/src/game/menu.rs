//! The window's side of a menu (`docs/design/ui.md`): opening and closing it, the pointer on
//! it, and what a click, the wheel or a key on it asks for. Hooks of [`Game`]; what the menu
//! shows is the engine's and the host's (`gamecraft_engine::menu`, `gamecraft_automation`),
//! its file a pack's or the engine's (`menus/<id>.json`), its layout and drawing the
//! renderer's (`gamecraft_render::menu`).
//!
//! **The keys.** Escape opens the pause menu and closes whatever menu is open; the key that
//! opens the inventory screen closes the menu instead. While a rebind waits, the next key or
//! button pressed is bound to its action. While a text field of the menu is focused (a click
//! on its row) the keys are the field's: what they type goes into it, Backspace erases, Enter
//! and Escape leave it and keep the menu open, and the window's own actions wait; the mouse
//! stays the menu's. While a menu is open the pointer is free, the
//! character stands still and does not fire (the window sends no movement), and the simulation
//! runs on: the session has no pause, so a menu over a running world is what there is (the
//! window's own pause, `P`, is separate).
//!
//! **The mouse.** A click on a row sends the row's `ui.act` (what `ui.state` gives for it): a
//! button its own operation, a HUD profile or a language chooses it, the text size and the
//! colours step to the next choice, reduced motion turns on or off, a control makes the menu
//! wait for its key, a slider of the volumes sets it where the pointer is (and keeps setting
//! it while the button is held), Quit asks the window to close. The wheel scrolls the bindings
//! list, three rows a notch, and no further than its last row (and a column of settings too,
//! at a text size of 200 %, where they do not all fit). Every one of these is sent as `ui.act`
//! to the host: a profile is `hud.set`, a setting is `ui.setting`, a rebind is `input.bind` and
//! a volume is `audio.player.set`, as an agent would send them. The menu has no other door.
//!
//! **The start menu.** A window opens on the engine's `start` menu and the simulation waits
//! for Play ([`super::Start::menu`], `gamecraft --play` to start at once): Play is `resume`, which
//! closes the menu and starts the simulation; Escape and the keys of the other screens leave
//! the start menu where it is while nothing plays; Quit closes the window. F5 plays too. A
//! pack's own start menu closes by the condition it opens on once its Play's command changed
//! the world: the game begins when the menu is gone and nothing plays ([`Game::menu_act`]).
//!
//! **A button's move.** A `command` button whose `act` says `move: true` is the move of a
//! world played in turns (`docs/design/turns.md`): the host sends `sim.step {ticks: 1, move:
//! true}` after the command, even while a menu that pauses the game is open, so the rules of
//! the command run (one may end the screen) and the tick comes without a key. The window
//! keeps that tick as it keeps its own.

use super::Game;
use gamecraft_engine::controls::Input;
use gamecraft_project::menu::{ElementKind, MenuOp, PAUSE_ID};
use gamecraft_render::menu::{EguiMeasure, MenuFrame, Placed, place};
use serde_json::{Map, Value};
use std::sync::Arc;

/// How far one notch of the wheel scrolls the bindings list, in rows.
pub const WHEEL_ROWS: i64 = 3;

/// The engine's start menu (`docs/design/ui.md`, *The engine's menus*): a window opens on it
/// and the simulation waits for Play.
pub const START_ID: &str = "start";

/// The window's state of the menu: where the pointer is. Whether a menu is open, what it
/// shows and whether a rebind waits are the session's (`ui.open`, `ui.state`).
#[derive(Clone, Debug, Default)]
pub(super) struct Menu {
    /// The cursor, in the window's logical pixels, and the window's logical size.
    cursor: Option<([f64; 2], [f64; 2])>,
    /// The picture's size in pixels as the renderer last drew the menu.
    picture: [f64; 2],
    /// The slider whose button is held, and the volume last asked for it.
    dragging: Option<(String, f64)>,
    /// The renderer's fonts, with which the rows are measured for the hit test (the layout
    /// wraps a long label, so the window must measure as the picture does).
    measure: EguiMeasure,
}

impl Game {
    /// The fonts the menu's rows are measured with for the hit test: the renderer's context,
    /// with the interface's fonts (a pack's change the widths of the words).
    pub fn set_menu_measure(&mut self, measure: EguiMeasure) {
        self.menu.measure = measure;
    }

    /// What the menu's rows are measured with ([`Game::apply_fonts`]).
    pub fn menu_measure(&self) -> EguiMeasure {
        self.menu.measure.clone()
    }

    /// Whether a menu is open.
    pub fn menu_open(&self) -> bool {
        self.session().menu_open()
    }

    /// Whether the open menu makes the game wait: its file says `pause` (a game's own start,
    /// pause and game-over screens), and the window holds the simulation's ticks until it
    /// closes.
    pub fn menu_waits(&self) -> bool {
        self.menu_open() && self.session().menu_pauses()
    }

    /// Takes the request to play again from a document (`ui.act` with `restart`): `true` once
    /// for each; the window restarts as its own restart does.
    pub fn take_restart(&mut self) -> bool {
        self.session_mut().take_restart()
    }

    /// The action whose key the menu waits for, when a rebind is under way.
    pub fn menu_rebinding(&self) -> Option<String> {
        self.session().menu_rebinding().map(|s| s.to_string())
    }

    /// The text field of the open menu the window's keys go to, while one is focused: its
    /// item id; `None` when none is ([`Game::menu_field_key`], `ui.act` with `focus`).
    pub fn menu_focus(&self) -> Option<&str> {
        self.session().menu_focus_item()
    }

    /// Whether a text field of the menu is typed into: the keys are the field's, and the
    /// window's other actions wait (as they do for the game master's search).
    pub fn menu_typing(&self) -> bool {
        self.menu_focus().is_some()
    }

    /// A key or button while a text field of the menu is focused: whether the field took it.
    /// It takes every key and pad button, pressed or let go, but no mouse button (a click is
    /// the menu's: another field, a button) and no modifier key (the controls keep those
    /// held). On a press, Escape and Enter leave the field
    /// (`ui.act` with `focus`, no item: the menu stays open) and Backspace erases its last
    /// character (`ui.act` with `type`, the whole value); every other key types into it
    /// through [`Game::text`].
    pub(super) fn menu_field_key(&mut self, input: Input, pressed: bool) -> bool {
        let Some(item) = self.menu_focus().map(str::to_string) else {
            return false;
        };
        if input.name().starts_with("Mouse") {
            return false;
        }
        // A modifier key is the controls' to keep held (Shift for a capital): it types nothing
        // by itself, and a Shift still held once the field is left must be known held.
        if matches!(
            input,
            Input::ShiftLeft
                | Input::ShiftRight
                | Input::ControlLeft
                | Input::ControlRight
                | Input::AltLeft
                | Input::AltRight
        ) {
            return false;
        }
        if !pressed {
            return true;
        }
        match input {
            Input::Escape | Input::Enter | Input::NumpadEnter => {
                self.menu_op(&MenuOp::Focus { field: None }).ok();
            }
            Input::Backspace | Input::NumpadBackspace => {
                let value = self.session().menu_field_value(&item).unwrap_or_default();
                let shorter: String = value
                    .chars()
                    .take(value.chars().count().saturating_sub(1))
                    .collect();
                self.menu_op(&MenuOp::Type {
                    field: item,
                    value: shorter,
                })
                .ok();
            }
            _ => {}
        }
        true
    }

    /// Characters typed while a text field of the menu is focused: appended to its value
    /// within its `max_chars` (a control character is not text: a platform hands Enter and
    /// Tab over as text too), as `ui.act` with `type`, the whole value; whether the field took
    /// them. Nothing is sent and nothing is written to the world: the value is the session's.
    pub(super) fn menu_text(&mut self, text: &str) -> bool {
        let Some(item) = self.menu_focus().map(str::to_string) else {
            return false;
        };
        let typed: String = text.chars().filter(|c| !c.is_control()).collect();
        if typed.is_empty() {
            return true;
        }
        let session = self.session();
        let (Some(value), Some(cap)) = (
            session.menu_field_value(&item),
            session.menu_fields().and_then(|fields| {
                fields
                    .iter()
                    .find(|(id, _)| *id == item)
                    .map(|(_, cap)| *cap)
            }),
        ) else {
            return true;
        };
        let mut next = value.clone();
        for c in typed.chars() {
            if next.chars().count() >= cap {
                break;
            }
            next.push(c);
        }
        if next != value {
            self.menu_op(&MenuOp::Type {
                field: item,
                value: next,
            })
            .ok();
        }
        true
    }

    /// Whether the start menu is open over a game that does not play yet: the simulation
    /// waits for Play, and no other screen replaces it ([`Game::at_start_menu`]).
    pub(super) fn showing_start(&self) -> bool {
        !self.session().is_playing()
            && self
                .session()
                .open_menu()
                .is_some_and(|(menu, _)| menu == START_ID)
    }

    /// Shows the start menu where the simulation would start ([`Start::menu`]). Whether it
    /// opened: a project without a menu `start` cannot have it open, and starts at once.
    pub(super) fn show_start_menu(&mut self) -> bool {
        self.session_mut().ui_open_menu(START_ID, None).is_ok()
    }

    /// Hands the session the interface of a bundled game, read from beside its world file
    /// (`crate::bundled::interface`; `docs/design/hud.md`, *A bundle*): its HUD profiles with
    /// the one a window starts with, and its menus over the engine's own. A start menu that
    /// is open is opened again, since the game's own `start` may be the one to show; when it
    /// cannot be opened the one that was open stays.
    pub fn set_bundle_interface(
        &mut self,
        hud: gamecraft_project::hud::HudCatalog,
        menus: gamecraft_project::menu::Catalog,
    ) {
        let at_start = self.showing_start();
        self.session_mut().set_hud_catalog(hud);
        self.session_mut().set_menus(menus);
        if at_start {
            self.show_start_menu();
        }
    }

    /// Escape: closes the open menu, or opens the pause menu. The start menu stays while
    /// nothing plays: Play or Quit ends it.
    pub(super) fn menu_pressed(&mut self) {
        if self.showing_start() {
            return;
        }
        if self.menu_open() {
            self.menu_op(&MenuOp::Resume).ok();
            return;
        }
        self.session_mut().ui_open_menu(PAUSE_ID, None).ok();
    }

    /// The cursor moved: where it is, in the window's logical pixels and its size. On a
    /// slider whose button is held, the volume follows the pointer.
    pub(super) fn menu_cursor(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if x.is_finite() && y.is_finite() {
            self.menu.cursor = Some(([x, y], [width, height]));
        }
        self.menu_drag();
    }

    /// The slider that is held, if any, takes the volume at the pointer (a change of a
    /// hundredth at least).
    fn menu_drag(&mut self) {
        let Some((bus, last)) = self.menu.dragging.clone() else {
            return;
        };
        let Some(at) = self.menu_cursor_px() else {
            return;
        };
        let Some(volume) = self
            .menu_placed()
            .and_then(|placed| placed.slider_volume(&bus, [at[0] as f32, at[1] as f32]))
        else {
            return;
        };
        let volume = (volume * 100.0).round() / 100.0;
        if (volume - last).abs() < 0.005 {
            return;
        }
        self.menu.dragging = Some((bus.clone(), volume));
        self.menu_op(&MenuOp::Volume { bus, volume }).ok();
    }

    /// The key or button pressed while a rebind waits: bound to the waiting action, and taken
    /// (nothing else reads it). A release is nobody's.
    pub(super) fn menu_takes_key(&mut self, input: Input, pressed: bool) -> bool {
        if !pressed || self.menu_rebinding().is_none() {
            return false;
        }
        // Escape calls the rebind off and keeps the menu open; any other key or button is bound.
        if input == Input::Escape {
            self.menu_op(&MenuOp::CancelRebind).ok();
            return true;
        }
        self.menu_press(input);
        true
    }

    /// The key or button pressed while a rebind waits: bound to the waiting action as
    /// `input.bind` binds it, and the answer of `ui.act` (a key that is no input is refused
    /// there: the menu shows why). The window's controls follow the host's map. `None` when
    /// no rebind waits.
    pub fn menu_press(&mut self, input: Input) -> Option<Value> {
        let pressed = self.host.press_for_rebind(input.name())?;
        self.refresh_controls();
        self.player_stale = true;
        Some(pressed)
    }

    /// A mouse button while a menu is open: whether the menu took it (a click of the left
    /// button on a row is the row's operation).
    pub(super) fn menu_button(&mut self, input: Input, pressed: bool) -> bool {
        if !self.menu_open() {
            return false;
        }
        if input != Input::MouseLeft {
            return true;
        }
        if !pressed {
            // The slider is let go of.
            self.menu.dragging = None;
            return true;
        }
        if let Some(at) = self.menu_cursor_px() {
            self.menu_click(at).map(Result::ok);
        }
        true
    }

    /// A click of the left button at `at` (pixels of the picture) on the open menu: whether
    /// the menu took it, and the answer of the row's operation (`ui.act`'s). The operation is
    /// the row's own as `ui.state` gives it; a slider takes the volume at the pointer; the
    /// control whose rebind waits calls it off.
    pub fn menu_click(&mut self, at: [f64; 2]) -> Option<Result<Value, String>> {
        if !self.menu_open() {
            return None;
        }
        let placed = self.menu_placed()?;
        let view = self.host.menu_view()?;
        // Off every row the click is still the menu's: nothing happens, nobody else reads it.
        let hit = placed.hit([at[0] as f32, at[1] as f32]);
        let Some(hit) = hit else {
            return Some(Ok(Value::Null));
        };
        let drawn = placed.elements.get(hit.element)?;
        let row = drawn.rows.get(hit.row)?;
        let element = view.element(&drawn.id)?;
        let act = if element.kind == ElementKind::Slider {
            let bus = element.bus.clone()?;
            let volume = placed.slider_volume(&bus, [at[0] as f32, at[1] as f32])?;
            let volume = (volume * 100.0).round() / 100.0;
            self.menu.dragging = Some((bus.clone(), volume));
            MenuOp::Volume { bus, volume }.to_value()
        } else if element.kind == ElementKind::Bindings
            && self.menu_rebinding().as_deref() == Some(row.id.as_str())
        {
            // A control: the menu waits for its key; the same control again calls it off.
            MenuOp::CancelRebind.to_value()
        } else {
            element.rows.get(row.index)?.act.clone()?
        };
        let Some(act) = act.as_object().cloned() else {
            return Some(Ok(Value::Null));
        };
        Some(self.menu_act(&act))
    }

    /// Does `op` on the open menu, as `ui.act` to the host.
    pub fn menu_op(&mut self, op: &MenuOp) -> Result<Value, String> {
        match op.to_value() {
            Value::Object(act) => self.menu_act(&act),
            // Every operation is an object with its `op`: this arm is not reached.
            other => Err(format!("the operation is not an object: {other}")),
        }
    }

    /// Sends `act` as `ui.act` to the host: the host sends `hud.set`, `input.bind` and
    /// `audio.player.set` as an agent would, and the window's controls and volumes follow the
    /// host. The answer is the command's (what was sent, under `sent`); a refusal in it is the
    /// menu's to show, and anything else that goes wrong is told.
    fn menu_act(&mut self, act: &Map<String, Value>) -> Result<Value, String> {
        // A row's command may load a save (a Load button, a saved game of the list): the
        // presentation is the loaded world's, as after a quick load.
        let resume = self.session().resume_revision();
        let at_start = self.at_start_menu();
        // A button that opens or joins a session of peers starts the simulation when nothing
        // plays, as Play does: every peer starts from tick 0 of the same world, and the
        // engine refuses net.open and net.join while nothing plays.
        let started_for_peers = at_start && !self.session().is_playing() && opens_peers(act);
        if started_for_peers {
            self.start();
        }
        // A press of a declared action for the character this window plays: in its next
        // record, as a tap of the action's key is (the host's own `sim.input` would be
        // replaced by that record before the tick). For another character, or an action the
        // controls do not have, the host's, which names what is wrong.
        if let Some(answer) = self.press_on_menu(act) {
            return answer;
        }
        let was_serving = self.serving();
        let was_joined = self.net.joined();
        let was_peering = self.peering();
        let answer = self.host.execute("ui.act", &Value::Object(act.clone()));
        // What the network commands did to the window itself (`game/net.rs`), as a control
        // line's do: a peer steps for the others, whatever menu was open.
        self.net_command_ran(was_serving, was_joined, was_peering);
        // The session's button was refused (a name left empty, a relay nobody runs): the world
        // waits again as before the press, the start menu on its screen with the refusal.
        if started_for_peers && !self.peering() && refused(&answer) {
            self.unstart();
        }
        if self.session().resume_revision() != resume {
            self.present_loaded_game();
            self.sent = None;
        }
        if let Err(why) = &answer {
            self.told.push(format!("The menu: {why}"));
        }
        // Play on the start menu starts the simulation once the menu closed and nothing
        // plays: `resume` closes the engine's, and a pack's own start menu closes by the
        // condition it opens on once its Play's command changed the world (`var.set`), as
        // `game/menu.rs` of the engine says; until then nothing plays.
        if at_start && !self.menu_open() && !self.session().is_playing() {
            self.start();
        }
        // A button whose command is a move of a world played in turns (`move: true` in its
        // `act`): the host sent the step, so its tick is kept as the window keeps its own
        // (`Game::note_step`), and what it sounded and told is played and read now.
        let step = answer
            .as_ref()
            .ok()
            .and_then(|a| a.get("sent"))
            .and_then(Value::as_array)
            .and_then(|sent| {
                sent.iter()
                    .rev()
                    .find(|e| e["command"] == "sim.step" && e["ok"].as_bool() == Some(true))
            })
            .and_then(|e| e.get("result"))
            .cloned();
        if let Some(step) = step {
            self.note_step(&step);
            self.ticked();
            self.play_heard();
            self.read_notices();
        }
        self.refresh_controls();
        self.player_stale = true;
        answer
    }

    /// One notch of the wheel while a menu is open: the bindings list moves [`WHEEL_ROWS`]
    /// rows (up: towards its top), and no further than the row that puts its last row at the
    /// bottom of the list, or than the scroll that brings each column's last block into view
    /// where they do not all fit ([`Placed::scroll_max`]); one counter serves both. The
    /// pace's axis does not step meanwhile.
    pub(super) fn menu_wheel(&mut self, up: bool) {
        let Some(placed) = self.menu_placed() else {
            return;
        };
        let max = placed.scroll_max as i64;
        let scroll = i64::from(self.host.session().menu_scroll_pos());
        // Past what anything takes the scroll counts for nothing: it starts from there.
        let now = scroll.min(max);
        let to = if up {
            now - WHEEL_ROWS
        } else {
            now + WHEEL_ROWS
        }
        .clamp(0, max);
        if to != scroll {
            self.menu_op(&MenuOp::Scroll { by: to - scroll }).ok();
        }
    }

    /// The menu laid out on the picture of the size the renderer last drew; `None` while
    /// closed. The rows are measured with the renderer's fonts ([`EguiMeasure`]), so a row
    /// that wraps in the picture is hit where the picture has it.
    pub fn menu_placed(&self) -> Option<Placed> {
        if !self.menu_open() {
            return None;
        }
        let view = self.host.menu_view()?;
        let size = self.menu.picture;
        if !(size[0] > 0.0 && size[1] > 0.0) {
            return None;
        }
        Some(place(
            &view,
            [size[0] as f32, size[1] as f32],
            &self.theme(),
            &self.menu.measure,
        ))
    }

    /// What the renderer draws of the menu on a picture of `width` x `height` pixels, with the
    /// pointer; `None` while it is closed.
    pub fn menu_frame(&mut self, width: u32, height: u32) -> Option<MenuFrame> {
        self.menu.picture = [f64::from(width.max(1)), f64::from(height.max(1))];
        self.sync_saves();
        if !self.menu_open() {
            return None;
        }
        Some(MenuFrame {
            view: Arc::new(self.host.menu_view()?),
            pointer: self.menu_cursor_px().map(|p| [p[0] as f32, p[1] as f32]),
        })
    }

    /// Whether the menu asked the window to close (Quit), once.
    pub fn take_quit(&mut self) -> bool {
        self.session_mut().take_quit()
    }

    /// A `press` for this window's player (`game/menu.rs`): `Some` of the answer when the
    /// window takes it, `None` when it is the host's. The answer is `ui.act`'s shape.
    fn press_on_menu(&mut self, act: &Map<String, Value>) -> Option<Result<Value, String>> {
        if act.get("op").and_then(Value::as_str) != Some("press") {
            return None;
        }
        let action = act.get("action").and_then(Value::as_str)?;
        let player = self.player()?;
        match act.get("for") {
            None | Some(Value::Null) => {}
            Some(Value::Number(id)) if id.as_u64() == Some(player.0) => {}
            _ => return None,
        }
        self.host.controls().action(action)?;
        self.press_asked = Some((player, action.to_owned()));
        let mut out = self.menu_state();
        if let Value::Object(map) = &mut out {
            map.insert("sent".into(), Value::Array(Vec::new()));
            map.insert(
                "press".into(),
                serde_json::json!({"action": action, "for": player.0}),
            );
        }
        Some(Ok(out))
    }

    /// What the menu shows, for a test or a tool: `ui.state`'s answer.
    pub fn menu_state(&mut self) -> Value {
        self.sync_saves();
        self.host
            .execute("ui.state", &serde_json::json!({}))
            .unwrap_or(Value::Null)
    }

    /// The cursor in pixels of the picture.
    fn menu_cursor_px(&self) -> Option<[f64; 2]> {
        let (at, window) = self.menu.cursor?;
        if !(window[0] > 0.0 && window[1] > 0.0) {
            return None;
        }
        Some([
            at[0] * self.menu.picture[0] / window[0],
            at[1] * self.menu.picture[1] / window[1],
        ])
    }
}

/// Whether every command a menu operation sent was refused: `ui.act`'s answer is `Ok` with
/// what was sent under `sent`, a refusal in it as `ok: false` with its error ([`Game::menu_act`]).
fn refused(answer: &Result<Value, String>) -> bool {
    match answer {
        Err(_) => true,
        Ok(Value::Object(answer)) => answer
            .get("sent")
            .and_then(Value::as_array)
            .is_some_and(|sent| !sent.is_empty() && sent.iter().all(|one| one["ok"] != true)),
        Ok(_) => false,
    }
}

/// Whether a menu button's `act` opens or joins a session of peers: a command `net.open`, or
/// `net.join` with a seat or a peers count (a `net.join` with a `url` alone joins a server as a
/// client, which needs nothing playing here).
fn opens_peers(act: &Map<String, Value>) -> bool {
    if act.get("op").and_then(Value::as_str) != Some("command") {
        return false;
    }
    let params = act.get("params").and_then(Value::as_object);
    let has = |name: &str| params.is_some_and(|p| p.contains_key(name));
    match act.get("command").and_then(Value::as_str) {
        Some("net.open") => true,
        Some("net.join") => has("seat") || has("peers"),
        _ => false,
    }
}
