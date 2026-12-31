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
//! the world. Such a command is for the game that begins: the simulation starts first and the
//! command changes the running world (2026-12-24), so the rules that wait for what it changed
//! run, and the document is not touched ([`Game::menu_act`]).
//!
//! **A button's move.** A `command` button whose `act` says `move: true` is the move of a
//! world played in turns (`docs/design/turns.md`): the host sends `sim.step {ticks: 1, move:
//! true}` after the command, even while a menu that pauses the game is open, so the rules of
//! the command run (one may end the screen) and the tick comes without a key. The window
//! keeps that tick as it keeps its own.

use super::Game;
use gamecraft_engine::controls::{Input, Modifiers};
use gamecraft_project::menu::{
    ElementKind, MenuCommand, MenuOp, MenuView, Nav, PAUSE_ID, TabTo, Target,
};
use gamecraft_render::menu::{EguiMeasure, FrameLook, MenuFrame, Placed, TabHit, place};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// Most sound cues the window remembers having played, for a test or a tool.
const MAX_PLAYED_CUES: usize = 32;

/// The commands a menu's row may run that load a world or a session: the window says a load
/// begins before it runs one ([`Game::loading_begins`]).
const LOADING_COMMANDS: [&str; 5] = [
    "sim.load",
    "file.open",
    "net.join",
    "net.open",
    "project.open",
];

/// How far one notch of the wheel scrolls the bindings list, in rows.
pub const WHEEL_ROWS: i64 = 3;

/// How often the menu files of the open packs are looked at for a change, in seconds
/// (`docs/design/ui.md`, *See what you write*; 2026-12-23).
#[cfg(not(target_arch = "wasm32"))]
const MENU_FILES_S: f64 = 0.5;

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
    dragging: Option<(String, MenuOp)>,
    /// The renderer's fonts, with which the rows are measured for the hit test (the layout
    /// wraps a long label, so the window must measure as the picture does).
    measure: EguiMeasure,
    /// The row the left button is held down on, drawn pressed (2026-12-22).
    pressed: Option<Target>,
    /// The row last said to be under the pointer (`ui.act` with `hover`).
    hovered: Option<Target>,
    /// A frame drew the row whose operation waits: the next frame runs it ([`Game::menu_settle`]).
    busy_drawn: bool,
    /// The menu and screen shown, and the window's clock when it was first shown: the fade.
    shown: Option<(String, String)>,
    shown_at: f64,
    /// The loading screen was drawn over it ([`Game::menu_under_screen`]).
    under_screen: bool,
    /// The number of the notice shown, and the clock when it was first shown.
    notice: (u64, f64),
    /// The clock when the menu files were last looked at ([`Host::poll_menu_files`]).
    ///
    /// [`Host::poll_menu_files`]: gamecraft_automation::Host::poll_menu_files
    #[cfg(not(target_arch = "wasm32"))]
    files_at: f64,
    /// The cues of sound the menus played (their pack's event names), newest last.
    played: Vec<String>,
    /// What the last load a menu began says it loads ([`Game::loading_begins`]).
    loading: Option<String>,
    /// How many loads the menus began that were not refused: the view shows its loading
    /// screen when it goes up ([`Game::menu_loads`]).
    loads: u64,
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

    /// Whether the page's line of keys at its foot shows: not over a menu, whose Back and Quit
    /// stand there, nor while the game starts.
    pub fn keys_line_shows(&self) -> bool {
        !self.menu_open() && !self.beginning()
    }

    /// Whether the open menu makes the game wait: its file says `pause` (a game's own start,
    /// pause and game-over screens), and the window holds the simulation's ticks until it
    /// closes. The start menu always does, and so does a menu opened from it.
    pub fn menu_waits(&self) -> bool {
        self.menu_open()
            && (self.session().menu_pauses() || self.session().menu_open_or_behind(START_ID))
    }

    /// Takes the request to play again from a document (`ui.act` with `restart`), once for
    /// each: the commands for the new world. The window restarts with [`Game::restart_then`].
    pub fn take_restart(&mut self) -> Option<Vec<MenuCommand>> {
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
    /// Tab over as text too, [`crate::keys::typed`]), as `ui.act` with `type`, the whole
    /// value; whether the field took them. Nothing is sent and nothing is written to the
    /// world: the value is the session's.
    pub(super) fn menu_text(&mut self, text: &str) -> bool {
        let Some(item) = self.menu_focus().map(str::to_string) else {
            return false;
        };
        let typed: String = crate::keys::typed(text).collect();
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

    /// Whether the start menu stays where Escape, the inventory's key and the map's would
    /// replace it: while nothing plays, and over a running world (a `restart` that asks again)
    /// when it opened by its own condition, which only its rows end.
    pub(super) fn start_menu_stays(&self) -> bool {
        let session = self.session();
        self.showing_start()
            || (!self.net.busy()
                && session
                    .open_menu()
                    .is_some_and(|(menu, _)| menu == START_ID)
                && session
                    .menus()
                    .get(START_ID)
                    .is_some_and(|entry| entry.menu.opens.is_some()))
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

    /// Escape: closes the open menu, or opens the pause menu. The start menu stays
    /// ([`Game::start_menu_stays`]): Play or Quit ends it.
    pub(super) fn menu_pressed(&mut self) {
        // An open confirm dialog is called off first (2026-12-22).
        if self.session().menu_confirming().is_some() {
            self.menu_op(&MenuOp::Confirm {
                yes: false,
                defer: false,
                take: false,
            })
            .ok();
            return;
        }
        // A menu opened from another goes back to it, as Back does.
        if self.menu_open() && self.session().menu_can_go_back() {
            self.menu_op(&MenuOp::Back).ok();
            return;
        }
        if self.start_menu_stays() {
            return;
        }
        if self.menu_open() {
            self.menu_op(&MenuOp::Resume).ok();
            return;
        }
        self.session_mut().ui_open_menu(PAUSE_ID, None).ok();
    }

    /// A key or a pad button while a menu is open and no field nor rebind takes it: the
    /// arrows and the pad's cross move the selection (Tab and Shift+Tab in reading order),
    /// Enter, Space and the pad's south button press the selected row, the pad's east button
    /// goes back as Escape does. Whether the menu took it; a release is never taken (a key
    /// held when the menu opened must be let go of where it was pressed).
    pub fn menu_nav_key(&mut self, input: Input, pressed: bool) -> bool {
        if !self.menu_open() || self.menu_rebinding().is_some() || self.menu_typing() {
            return false;
        }
        let shift = self.key_held(Input::ShiftLeft) || self.key_held(Input::ShiftRight);
        let dir = match input {
            Input::ArrowUp | Input::PadDpadUp => Some(Nav::Up),
            Input::ArrowDown | Input::PadDpadDown => Some(Nav::Down),
            Input::ArrowLeft | Input::PadDpadLeft => Some(Nav::Left),
            Input::ArrowRight | Input::PadDpadRight => Some(Nav::Right),
            Input::Tab if shift => Some(Nav::Prev),
            Input::Tab => Some(Nav::Next),
            _ => None,
        };
        let press = matches!(
            input,
            Input::Enter | Input::NumpadEnter | Input::Space | Input::PadSouth
        );
        let back = input == Input::PadEast;
        if dir.is_none() && !press && !back {
            return false;
        }
        if !pressed {
            return false;
        }
        if let Some(dir) = dir {
            self.menu_op(&MenuOp::Nav { dir }).ok();
        } else if back {
            self.menu_pressed();
        } else if self.session().menu_selected().is_some() {
            self.menu_op(&MenuOp::Activate {
                element: None,
                row: 0,
                defer: true,
            })
            .ok();
        } else {
            // Nothing selected yet: the first press of Enter selects the first row.
            self.menu_op(&MenuOp::Nav { dir: Nav::Down }).ok();
        }
        true
    }

    /// A key or a pad button bound to a menu's tabs (`menu_tab_prev`, `menu_tab_next`: Q, E,
    /// Page Up, Page Down and the pad's shoulders by default) while the open screen is a tab
    /// and no field, rebind nor confirm dialog takes it: the tab beside the open one. Whether
    /// the menu took it; a release is never taken.
    pub(super) fn menu_tab_key(&mut self, input: Input, pressed: bool) -> bool {
        if !pressed
            || !self.session().menu_on_tab()
            || self.menu_rebinding().is_some()
            || self.menu_typing()
            || self.session().menu_confirming().is_some()
        {
            return false;
        }
        let down = |keys: [Input; 2]| keys.into_iter().any(|key| self.key_held(key));
        let held = Modifiers {
            ctrl: down([Input::ControlLeft, Input::ControlRight]),
            shift: down([Input::ShiftLeft, Input::ShiftRight]),
            alt: down([Input::AltLeft, Input::AltRight]),
        };
        let to = [
            ("menu_tab_prev", TabTo::Prev),
            ("menu_tab_next", TabTo::Next),
        ]
        .into_iter()
        .find(|(action, _)| self.host.controls().is_press_of(action, input, held))
        .map(|(_, to)| to);
        let Some(to) = to else {
            return false;
        };
        self.menu_op(&MenuOp::Tab { to }).ok();
        true
    }

    /// The cursor moved: where it is, in the window's logical pixels and its size. On a
    /// slider whose button is held, the volume follows the pointer.
    pub(super) fn menu_cursor(&mut self, x: f64, y: f64, width: f64, height: f64) {
        if x.is_finite() && y.is_finite() {
            self.menu.cursor = Some(([x, y], [width, height]));
        }
        self.menu_drag();
        self.menu_hover();
    }

    /// The row under the pointer, said to the host when it changed (`ui.act` with `hover`):
    /// its hover sound plays once.
    fn menu_hover(&mut self) {
        if !self.menu_open() {
            return;
        }
        let under = self.menu_cursor_px().and_then(|at| self.menu_target_at(at));
        if under == self.menu.hovered {
            return;
        }
        self.menu.hovered = under.clone();
        let (element, row) = under.map_or((None, 0), |t| (Some(t.element), t.row));
        self.menu_op(&MenuOp::Hover { element, row }).ok();
    }

    /// The row at `at` (pixels of the picture) of what takes the pointer: the confirm dialog
    /// while one is open, else the menu.
    fn menu_target_at(&self, at: [f64; 2]) -> Option<Target> {
        let view = self.menu_hit_view()?;
        let placed = self.place_view(&view)?;
        let hit = placed.hit([at[0] as f32, at[1] as f32])?;
        let drawn = placed.elements.get(hit.element)?;
        let row = drawn.rows.get(hit.row)?;
        Some(Target {
            element: drawn.id.clone(),
            row: row.index,
        })
    }

    /// The view the pointer acts on: the confirm dialog while one is open, else the menu's.
    fn menu_hit_view(&self) -> Option<MenuView> {
        let view = self.host.menu_view()?;
        Some(view.confirm_card().unwrap_or(view))
    }

    /// The slider that is held, if any, takes the volume or the value at the pointer (a change
    /// of a step at least).
    fn menu_drag(&mut self) {
        let Some((held, last)) = self.menu.dragging.clone() else {
            return;
        };
        let Some(at) = self.menu_cursor_px() else {
            return;
        };
        let Some(op) = self.menu_hit_view().and_then(|view| {
            let share = self
                .place_view(&view)?
                .slider_volume(&held, [at[0] as f32, at[1] as f32])?;
            view.columns
                .iter()
                .flatten()
                .chain(&view.foot)
                .find(|e| {
                    e.kind == ElementKind::Slider && e.rows.first().is_some_and(|r| r.id == held)
                })?
                .slide_to(share)
        }) else {
            return;
        };
        if op == last {
            return;
        }
        self.menu.dragging = Some((held, op.clone()));
        self.menu_op(&op).ok();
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

    /// No row is pressed and no slider is dragged: the button that held them is let go, as it
    /// is when the window loses the keyboard or the pointer ([`Game::release_keys`],
    /// [`Game::release_mouse`]), so none is drawn pressed for a button that is up.
    pub(super) fn menu_release(&mut self) {
        self.menu.dragging = None;
        self.menu.pressed = None;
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
            self.menu_release();
            return true;
        }
        if let Some(at) = self.menu_cursor_px() {
            self.menu.pressed = self.menu_target_at(at);
            // The row's operation waits a frame, drawn busy, and runs at the next.
            self.menu_click_at(at, true).map(Result::ok);
        }
        true
    }

    /// A click of the left button at `at` (pixels of the picture) on the open menu: whether
    /// the menu took it, and the answer of the row's operation (`ui.act`'s). The operation is
    /// the row's own as `ui.state` gives it; a slider takes the volume at the pointer; the
    /// control whose rebind waits calls it off.
    pub fn menu_click(&mut self, at: [f64; 2]) -> Option<Result<Value, String>> {
        self.menu_click_at(at, false)
    }

    /// [`Game::menu_click`]; with `wait` a row's operation waits, drawn busy, until the next
    /// frame runs it ([`Game::menu_frame_begin`]), as a click of the window's pointer does;
    /// without, it runs at once (a tool, a test), by the same path.
    fn menu_click_at(&mut self, at: [f64; 2], wait: bool) -> Option<Result<Value, String>> {
        if !self.menu_open() {
            return None;
        }
        let view = self.menu_hit_view()?;
        let placed = self.place_view(&view)?;
        // The row of tabs: the tab clicked, or the one beside the open one for an arrow.
        if let Some(tab) = placed.tab_at([at[0] as f32, at[1] as f32]) {
            let to = match tab {
                TabHit::Before => TabTo::Prev,
                TabHit::After => TabTo::Next,
                TabHit::Tab(i) => TabTo::Screen(view.tabs.get(i)?.screen.clone()),
            };
            return Some(self.menu_op(&MenuOp::Tab { to }));
        }
        // Off every row the click is still the menu's: nothing happens, nobody else reads it.
        let hit = placed.hit([at[0] as f32, at[1] as f32]);
        let Some(hit) = hit else {
            return Some(Ok(Value::Null));
        };
        let drawn = placed.elements.get(hit.element)?;
        let row = drawn.rows.get(hit.row)?;
        let element = view.element(&drawn.id)?;
        // The confirm dialog's answer: yes waits a frame, drawn busy, as a press does.
        if view.is_question() {
            let take = drawn.id == "confirm_only";
            let yes = take || drawn.id == "confirm_yes";
            let answer = self.menu_op(&MenuOp::Confirm {
                yes,
                defer: yes,
                take,
            });
            return Some(if wait {
                answer
            } else {
                self.menu_settle().unwrap_or(answer)
            });
        }
        let act = if element.disabled && element.kind == ElementKind::Slider {
            // One that cannot be moved here: the press says why.
            MenuOp::Activate {
                element: Some(drawn.id.clone()),
                row: row.index,
                defer: true,
            }
            .to_value()
        } else if element.kind == ElementKind::Slider {
            let share = placed.slider_volume(&row.id, [at[0] as f32, at[1] as f32])?;
            let op = element.slide_to(share)?;
            self.menu.dragging = Some((row.id.clone(), op.clone()));
            op.to_value()
        } else if element.kind == ElementKind::Bindings
            && self.menu_rebinding().as_deref() == Some(row.id.as_str())
        {
            // A control: the menu waits for its key; the same control again calls it off.
            MenuOp::CancelRebind.to_value()
        } else if element.kind == ElementKind::Bindings || element.kind == ElementKind::Field {
            element.rows.get(row.index)?.act.clone()?
        } else {
            // A press of a row (2026-12-22): the host opens its confirm, refuses it while it is
            // disabled, or marks it busy; the window runs it at its next frame, once the busy
            // row was drawn ([`Game::menu_settle`]).
            element.rows.get(row.index)?.act.as_ref()?;
            MenuOp::Activate {
                element: Some(drawn.id.clone()),
                row: row.index,
                defer: true,
            }
            .to_value()
        };
        let Some(act) = act.as_object().cloned() else {
            return Some(Ok(Value::Null));
        };
        let answer = self.menu_act(&act);
        if wait {
            return Some(answer);
        }
        // At once: what waits runs now, by the path the next frame would take.
        Some(self.menu_settle().unwrap_or(answer))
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
        // A row of the start menu, or of a menu opened from it, that changes the world chooses
        // for the game that begins: the simulation starts first and the running world is
        // changed, as on a host without a window. On the document the change would be the
        // developer's (it would outlive the game, and a `restart` would not ask again), and no
        // rule waits for a change of the document. A row that loads a world is none of these.
        let started_to_choose = !self.session().is_playing()
            && self.session().menu_open_or_behind(START_ID)
            && self.changes_world(act);
        // `resume` on the start menu is its Play: the menu closes and the game begins.
        let plays = at_start
            && !self.session().is_playing()
            && act.get("op").and_then(Value::as_str) == Some("resume");
        if plays || started_to_choose && self.slices {
            if plays {
                self.session_mut().ui_close();
                self.begin_start(None);
                self.refresh_controls();
                self.player_stale = true;
            } else {
                // The row runs once the start is over (`game/starting.rs`).
                self.begin_start(Some(act));
            }
            let mut answer = self.menu_state();
            if let Value::Object(map) = &mut answer {
                map.insert("sent".into(), json!([]));
            }
            return Ok(answer);
        }
        if started_for_peers || started_to_choose {
            let failed = self.start();
            if started_to_choose && let Some(why) = failed {
                self.session_mut().menu_refusal(Some(why.clone()));
                return Err(why);
            }
        }
        // A button that opens or joins a session of peers while the world played ticks on its
        // own (the menu opened over a game after net.leave, or a session that ended) starts
        // the world over from tick 0 first, as [`Game::join_peers`] does: every peer starts
        // from tick 0 of the same world, and the engine refuses net.open and net.join at
        // another tick. Until 2026-12-28 such a button was refused after a game, "the
        // simulation is at tick N".
        if opens_peers(act) {
            let played = self.session().live().map_or(0, |sim| sim.tick());
            if played > 0 {
                let stopped = self.session_mut().run("sim.stop", &json!({})).map_err(|e| {
                    format!(
                        "the world played {played} ticks and cannot start over to join the \
                                 session of peers: {e}"
                    )
                });
                match stopped {
                    Ok(_) => {
                        if let Some(why) = self.start() {
                            return Err(why);
                        }
                        self.told.push(format!(
                            "The world played {played} ticks on its own; it starts over from tick 0 to \
                             join the session of peers"
                        ));
                    }
                    Err(why) => {
                        self.session_mut().menu_refusal(Some(why.clone()));
                        return Err(why);
                    }
                }
            }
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
        let waited = !self.session().is_playing();
        let answer = self.host.execute("ui.act", &Value::Object(act.clone()));
        // A press the host ran itself began the game (`activate` without `defer`).
        if waited && self.session().is_playing() && self.session().resume_revision() == resume {
            self.started();
        }
        // What the network commands did to the window itself (`game/net.rs`), as a control
        // line's do: a peer steps for the others, whatever menu was open; and a join made
        // while the world waited is remembered, so leaving it brings the window back there.
        self.net_command_ran(was_serving, was_joined, was_peering, waited);
        // The session's button was refused (a name left empty, a relay nobody runs): the world
        // waits again as before the press, the start menu on its screen with the refusal.
        // So it does when the row's change was refused.
        if (started_for_peers && !self.peering() || started_to_choose) && refused(&answer) {
            self.unstart();
        }
        if self.session().resume_revision() != resume {
            self.present_loaded_game();
            self.sent = None;
        }
        if let Err(why) = &answer {
            self.told.push(format!("The menu: {why}"));
        }
        // The start menu closed and nothing plays: the game begins.
        if at_start && !self.menu_open() && !self.session().is_playing() {
            self.begin_start(None);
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

    /// The row `act` of the start menu, now that the simulation started for it: ended again
    /// when the row is refused.
    pub(super) fn menu_act_started(&mut self, act: &Map<String, Value>) -> Result<Value, String> {
        let answer = self.menu_act(act);
        if refused(&answer) {
            self.unstart();
        }
        answer
    }

    /// Whether a menu button's `act` is a command that changes the world.
    fn changes_world(&self, act: &Map<String, Value>) -> bool {
        act.get("op").and_then(Value::as_str) == Some("command")
            && act
                .get("command")
                .and_then(Value::as_str)
                .and_then(|command| self.session().spec(command))
                .is_some_and(|spec| spec.scope == gamecraft_engine::Scope::World)
    }

    /// One notch of the wheel while a menu is open: the bindings list moves [`WHEEL_ROWS`]
    /// rows (up: towards its top), and no further than the row that puts its last row at the
    /// bottom of the list, or than the scroll that brings each column's last block into view
    /// where they do not all fit ([`Placed::scroll_max`]); one counter serves both. A
    /// column of more than two pages moves by one block ([`Placed::blockwise`]). The
    /// pace's axis does not step meanwhile.
    pub(super) fn menu_wheel(&mut self, up: bool) {
        let Some(placed) = self.menu_placed() else {
            return;
        };
        let max = placed.scroll_max as i64;
        let kept = i64::from(self.host.session().menu_scroll_pos());
        // From where it is drawn, which may be further to show the selected row. Past what
        // anything takes the scroll counts for nothing: it starts from there.
        let now = i64::from(placed.scroll).min(max);
        let step = if placed.blockwise { 1 } else { WHEEL_ROWS };
        let to = if up { now - step } else { now + step }.clamp(0, max);
        if to != kept || to != now {
            self.menu_op(&MenuOp::Scroll { by: to - kept }).ok();
        }
    }

    /// The menu laid out on the picture of the size the renderer last drew; `None` while
    /// closed. The rows are measured with the renderer's fonts ([`EguiMeasure`]), so a row
    /// that wraps in the picture is hit where the picture has it.
    pub fn menu_placed(&self) -> Option<Placed> {
        if !self.menu_open() {
            return None;
        }
        // While a confirm dialog is open it is what takes the pointer.
        let view = self.menu_hit_view()?;
        self.place_view(&view)
    }

    /// `view` laid out on the picture of the size the renderer last drew.
    fn place_view(&self, view: &MenuView) -> Option<Placed> {
        let size = self.menu.picture;
        if !(size[0] > 0.0 && size[1] > 0.0) {
            return None;
        }
        Some(place(
            view,
            [size[0] as f32, size[1] as f32],
            &self.theme(),
            &self.menu.measure,
        ))
    }

    /// The frame shows the loading screen: the menu that comes from under it is whole at once.
    /// Its fade would show the world without it.
    pub(crate) fn menu_under_screen(&mut self) {
        self.menu.under_screen = true;
    }

    /// What the renderer draws of the menu on a picture of `width` x `height` pixels, with the
    /// pointer; `None` while it is closed.
    pub fn menu_frame(&mut self, width: u32, height: u32) -> Option<MenuFrame> {
        self.menu.picture = [f64::from(width.max(1)), f64::from(height.max(1))];
        self.sync_saves();
        if !self.menu_open() {
            return None;
        }
        let mut view = self.host.menu_view()?;
        // Scrolled to the row the keys selected, the menu stays there for the next step.
        if view.follow
            && let Some(placed) = self.place_view(&view)
        {
            self.session_mut().menu_followed(placed.scroll);
            view.scroll = placed.scroll;
        }
        // A screen fades in over the style's `fade_s` from when it was first shown, unless
        // motion is reduced; the notice shows for the style's `notice_s` from when it came.
        let now = self.clock_s;
        let shown = (view.menu.clone(), view.screen.clone());
        if self.menu.shown.as_ref() != Some(&shown) {
            self.menu.shown = Some(shown);
            self.menu.shown_at = now;
        }
        let fade = view.style.fade();
        if std::mem::take(&mut self.menu.under_screen) {
            self.menu.shown_at = self.menu.shown_at.min(now - fade);
        }
        let opacity = if self.session().settings().reduce_motion || fade <= 0.0 {
            1.0
        } else {
            ((now - self.menu.shown_at) / fade).clamp(0.0, 1.0) as f32
        };
        let notice = view.notice.as_ref().is_some_and(|n| {
            if n.seq != self.menu.notice.0 {
                self.menu.notice = (n.seq, now);
            }
            now - self.menu.notice.1 < view.style.notice()
        });
        // The busy row is drawn now: the next frame runs what waits.
        self.menu.busy_drawn = view.busy.is_some();
        Some(MenuFrame {
            view: Arc::new(view),
            pointer: self.menu_cursor_px().map(|p| [p[0] as f32, p[1] as f32]),
            look: FrameLook {
                pressed: self.menu.pressed.clone(),
                time_s: now - self.menu.shown_at,
                opacity,
                notice,
            },
        })
    }

    /// At the start of a frame: runs the operation that waits once a frame drew its row busy
    /// ([`Game::menu_settle`]), and plays the sounds the menus' events asked for.
    pub(super) fn menu_frame_begin(&mut self) {
        if self.menu.busy_drawn {
            self.menu.busy_drawn = false;
            self.menu_settle();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if (self.clock_s - self.menu.files_at).abs() >= MENU_FILES_S {
            self.menu.files_at = self.clock_s;
            self.host.poll_menu_files();
        }
        self.play_menu_cues();
    }

    /// Runs the operation of the row that waits (`ui.act` with `activate` and `defer`), as
    /// the window runs any row's (with all a session of peers, a load or a start needs), and
    /// says what came of it under the row ([`gamecraft_automation::Host::menu_press_end`]).
    /// A row whose command loads a world or a session says first that a load begins
    /// ([`Game::loading_begins`]).
    pub fn menu_settle(&mut self) -> Option<Result<Value, String>> {
        let (target, act) = self.session_mut().menu_set_busy(None)?;
        let Value::Object(map) = &act else {
            return None;
        };
        let loading = loads(map);
        if let Some(what) = &loading {
            self.loading_begins(what);
        }
        let begun = self.host.menu_press_begin(&target);
        let answer = self.menu_act(map);
        if loading.is_some() && refused(&answer) {
            // Nothing loads: no loading screen, and the menu says why under its row.
            self.menu.loads = self.menu.loads.saturating_sub(1);
        }
        // A row that waits for the start is not over ([`Game::press_waits`]).
        if let Some(begun) = self.press_waits(&target, begun) {
            self.host.menu_press_end(&target, begun, &answer);
        }
        Some(answer)
    }

    /// A row of a menu is about to load a world or a session (a saved game, a file, a session
    /// of peers): the one entry point of the loading screen, which the view's next frame shows
    /// ([`crate::view::GameView::load_step`]), also in the place of a world that is shown
    /// already. `what` names it as the command does (`sim.load {"slot":"2"}`), kept for a test
    /// or a tool ([`Game::menu_loading`]).
    pub fn loading_begins(&mut self, what: &str) {
        self.menu.loading = Some(what.to_string());
        self.menu.loads = self.menu.loads.saturating_add(1);
    }

    /// How many loads the menus began ([`Game::loading_begins`]) that were not refused.
    pub(crate) fn menu_loads(&self) -> u64 {
        self.menu.loads
    }

    /// What the last load a menu began said it loads.
    pub fn menu_loading(&self) -> Option<&str> {
        self.menu.loading.as_deref()
    }

    /// Plays the sounds the menus' events asked for since the last frame: each cue as the
    /// style of the open menu binds it (`ui.<cue>` by default), when the pack has that sound
    /// event (the engine ships none).
    fn play_menu_cues(&mut self) {
        let cues = self.session_mut().take_menu_cues();
        if cues.is_empty() {
            return;
        }
        let style = self.session().menu_style();
        for cue in cues {
            let name = style.sound_of(&cue);
            if self.audio.play_ui(&name) {
                if self.menu.played.len() >= MAX_PLAYED_CUES {
                    self.menu.played.remove(0);
                }
                self.menu.played.push(name);
            }
        }
    }

    /// The pack's sound events the menus played, newest last (at most 32), for a test.
    pub fn menu_sounds_played(&self) -> &[String] {
        &self.menu.played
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

/// What a row's operation loads, when it is a command that loads a world or a session:
/// its id with its parameters (`sim.load {"slot":"2"}`).
fn loads(act: &Map<String, Value>) -> Option<String> {
    if act.get("op").and_then(Value::as_str) != Some("command") {
        return None;
    }
    let command = act.get("command").and_then(Value::as_str)?;
    LOADING_COMMANDS
        .contains(&command)
        .then(|| format!("{command} {}", act.get("params").unwrap_or(&json!({}))))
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

/// Whether a menu button's `act` opens or joins a session of peers
/// ([`gamecraft_automation::opens_peers`]).
fn opens_peers(act: &Map<String, Value>) -> bool {
    act.get("op").and_then(Value::as_str) == Some("command")
        && act
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|command| {
                gamecraft_automation::opens_peers(
                    command,
                    act.get("params").unwrap_or(&Value::Null),
                )
            })
}
