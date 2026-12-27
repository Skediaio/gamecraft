//! A menu's operations, on the host's side (`docs/design/ui.md`): what `ui.act` does on the
//! open menu, the key pressed while a rebind waits, and the view of a menu a picture draws.
//!
//! **Every change is the command an agent would send.** A profile is `hud.set`, a setting is
//! `ui.setting` and a rebind is `input.bind`, each run as sent ([`Host::execute`]): the host
//! owns the controls and the settings, so the engine could not bind a key or keep a setting
//! itself (a window keeps both where the user's files are, [`Host::save_user_settings`]). The answer is `ui.act`'s shape for the inventory
//! screen: what was sent, each command with its result or error, and what the menu shows
//! afterwards (`ui.state`'s answer, with the controls' rows).

use crate::commands::find_host_spec;
use crate::host::Host;
use gamecraft_engine::controls::{Binding, unknown_action};
use gamecraft_engine::spec::ParamType;
use gamecraft_project::menu::{
    ElementKind, HELP_ID, Menu, MenuOp, MenuView, Nav, Outcome, Target, is_field_binding,
};
use gamecraft_world::EntityId;
use serde_json::{Map, Value, json};
use std::sync::Arc;

impl Host {
    /// What the open menu shows now, with this host's controls; `None` when no menu is open.
    pub fn menu_view(&self) -> Option<MenuView> {
        let rows = self.session().menu_rows(self.controls());
        self.session().menu_view(Some(&rows))
    }

    /// What the menu `menu` at the screen `screen` (its first when `None`) shows with this
    /// host's controls, open or not (closed, its rebind, refusal and scroll are at rest):
    /// what a picture of it draws (`view.render` with `ui: "<menu>"`). The error names the
    /// menu or the screen and the nearest valid values.
    pub fn menu_view_of(&self, menu: &str, screen: Option<&str>) -> Result<MenuView, String> {
        let rows = self.session().menu_rows(self.controls());
        self.session().menu_view_of(menu, screen, Some(&rows))
    }

    /// [`Host::menu_view_of`] drawn in the state `preview` gives (`view.render`'s
    /// `menu_state`): a row selected, under the pointer, busy, a confirm open, an outcome
    /// under an item, a notice.
    pub fn menu_view_preview(
        &self,
        menu: &str,
        screen: Option<&str>,
        preview: &Preview,
    ) -> Result<MenuView, String> {
        let rows = self.session().menu_rows(self.controls());
        self.session()
            .menu_view_with(menu, screen, Some(&rows), &|values| preview.apply(values))
    }

    /// The key `key` (`KeyG`, `MouseLeft`) pressed while the menu waits for one: `input.bind`
    /// of it to the action with `replace: "device"`, a pick, which keeps the way and the side
    /// the action had and leaves the other devices alone
    /// (`gamecraft_engine::controls::ActionMap::pick`), and the wait is over; `None` when no
    /// rebind waits. For a
    /// key that another action has too the menu asks what to do ([`Host::rebind`]), and the
    /// answer is that question, `{asked: {action, key, name, with}}`; else it is the entry
    /// `ui.act` gives.
    pub fn press_for_rebind(&mut self, key: &str) -> Option<Value> {
        let action = self.session().menu_rebinding()?.to_string();
        let sent = self.rebind(&action, key, None);
        let asked = || json!({"asked": self.session().menu_clash()});
        Some(sent.into_iter().next().unwrap_or_else(asked))
    }

    /// Plays again from the document (`ui.act` with `restart`): the simulation stops and
    /// starts again, then the commands the request brought run on the new world, each as an
    /// agent would send it; the entries of the answer. The first one refused ends it, and is
    /// the refusal of the menu open then. A host a window draws leaves the request for the
    /// window, which restarts with all it keeps of a game ([`Host::leaves_restart`]).
    pub fn restart(&mut self) -> Vec<Value> {
        let then = self.session_mut().take_restart().unwrap_or_default();
        let mut out = Vec::new();
        if self.session().is_playing() {
            out.push(sent(self, "sim.stop", json!({})).0);
        }
        let (entry, mut error) = sent(self, "sim.start", json!({}));
        out.push(entry);
        for next in then {
            if error.is_some() {
                break;
            }
            let (entry, refused) = sent(self, &next.command, next.params);
            out.push(entry);
            error = refused;
        }
        if error.is_some() {
            self.session_mut().menu_refusal(error);
        }
        out
    }

    /// Adds to the engine's answer to `menu.check` what only a host knows: an action a
    /// `bindings` item names that the controls lack, and what does not fit
    /// on a picture of 1280x720 at the text size in use, when this host's pictures can measure
    /// ([`crate::Pictures::menu_problems`]).
    pub(crate) fn check_menu_pictures(&mut self, params: &Value, answer: &mut Value) {
        let session = self.session();
        let mut catalog = session.menus().clone();
        let menu = match (params.get("id").and_then(Value::as_str), params.get("menu")) {
            // One that could not be read is said already.
            (Some(id), _) if catalog.unread(id).is_none() => {
                catalog.get(id).map(|entry| Arc::clone(&entry.menu))
            }
            (None, Some(inline)) => {
                let menu = Menu::parse(&inline.to_string(), "`menu`")
                    .ok()
                    .map(Arc::new);
                if let Some(menu) = &menu {
                    catalog.add_pack("", std::slice::from_ref(menu));
                }
                menu
            }
            _ => None,
        };
        let Some(menu) = menu else {
            return;
        };
        let rows = session.menu_rows(self.controls());
        let known: Vec<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        let mut problems = menu.action_problems(&known);
        let views = session.menu_views(&menu, &catalog, Some(&rows));
        let ui_scale = session.settings().ui_scale;
        let fonts = self.menu_fonts();
        if let Some(pictures) = self.pictures.as_mut() {
            let fonts = [fonts.0.as_deref(), fonts.1.as_deref()];
            problems.extend(pictures.menu_problems(&views, ui_scale, fonts));
        }
        if problems.is_empty() {
            return;
        }
        if let Some(Value::Array(list)) = answer.get_mut("problems") {
            list.extend(problems.into_iter().map(Value::String));
        }
        if let Some(ok) = answer.get_mut("ok") {
            *ok = json!(false);
        }
    }

    /// The bytes of the open project's fonts, the body's and the titles'; `None` each when no
    /// pack names one or it cannot be read.
    #[cfg(not(target_arch = "wasm32"))]
    fn menu_fonts(&self) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        let Some((body, title)) = self.font_paths() else {
            return (None, None);
        };
        let read = |path: &str| {
            let folder = &self.assets.get(path)?.dir;
            std::fs::read(folder.join(gamecraft_project::ASSETS_DIR).join(path)).ok()
        };
        (read(&body), title.as_deref().and_then(read))
    }

    #[cfg(target_arch = "wasm32")]
    fn menu_fonts(&self) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        (None, None)
    }

    /// Whether a window draws this host and takes the request to restart itself: then the
    /// menu's `restart` is left for it.
    pub fn leaves_restart(&self) -> bool {
        self.frame.is_some()
    }

    /// Rebinds `action` to `key` through `input.bind` with `replace: "device"` (a pick: the
    /// binding names no trigger, so the action keeps the way and the side it had, and the other
    /// devices' bindings stand): what was sent and, on the menu, the
    /// refusal or its end. A key other actions have too, a press of which would act
    /// on both, is a pair a person may mean or not: `take` says whether it goes off the others
    /// (`input.unbind`, sent after the bind) or stays with both (the binding is `shared`), and
    /// `None` binds nothing yet and asks ([`gamecraft_project::menu::ConfirmView::clash`]).
    fn rebind(&mut self, action: &str, key: &str, take: Option<bool>) -> Vec<Value> {
        let ask = self.clash_of(action, key);
        if let (Some(ask), None) = (&ask, take) {
            self.ask_clash(ask.clone());
            return Vec::new();
        }
        // Kept with both, the key is the player's word that the other binding of it stays.
        let binding = match (&ask, take) {
            (Some(_), Some(false)) => json!({"input": key, "shared": true}),
            _ => json!(key),
        };
        let params = json!({"action": action, "binding": binding, "replace": "device"});
        let (entry, mut error) = sent(self, "input.bind", params);
        let mut out = vec![entry];
        if error.is_none() && take == Some(true) {
            for other in ask.into_iter().flat_map(|ask| ask.with) {
                let params = json!({"action": other, "binding": key});
                let (entry, refused) = sent(self, "input.unbind", params);
                out.push(entry);
                error = error.or(refused);
            }
        }
        self.session_mut().menu_arm(None);
        self.session_mut().menu_refusal(error);
        out
    }

    /// Opens the question of a key other actions have too, on the row of the action it was
    /// chosen for; who moves by the keys stands on the answer that changes nothing.
    fn ask_clash(&mut self, ask: gamecraft_project::menu::ClashAsk) {
        let target = self.menu_view().and_then(|view| {
            let lists = view.columns.iter().flatten().chain(&view.foot);
            let mut lists = lists.filter(|e| e.kind == ElementKind::Bindings);
            lists.find_map(|e| {
                Some(Target {
                    element: e.id.clone(),
                    row: e.rows.iter().position(|row| row.id == ask.action)?,
                })
            })
        });
        let act = MenuOp::Rebind {
            action: ask.action.clone(),
            key: Some(ask.key.clone()),
            take: Some(false),
        };
        let session = self.session_mut();
        session.menu_ask_clash(target.unwrap_or_default(), act.to_value(), ask);
        if session.menu_selected().is_some() {
            session.menu_select(Some(Target {
                element: "confirm_no".into(),
                row: 0,
            }));
        }
        session.menu_cue("open");
    }

    /// The other actions a press of `key` would act on once it is `action`'s, as
    /// `input.conflicts` would report them then. `None` when there is none, and when `key` is
    /// no binding the action takes (`input.bind` then says what is wrong with it).
    fn clash_of(&self, action: &str, key: &str) -> Option<gamecraft_project::menu::ClashAsk> {
        let map = self.controls();
        let own = map.action(action)?;
        let written = Value::String(key.to_string());
        let binding = Binding::parse(&own.id, own.kind, &written).ok()?;
        let mut after = map.clone();
        // As the pick would bind it, with both: a binding that would give way is asked about
        // too, and the way the action keeps decides whether a press acts on both.
        after.pick(action, binding.sharing(), &written).ok()?;
        let at = (own.id.to_string(), binding.input, binding.modifiers);
        Some(gamecraft_project::menu::ClashAsk {
            action: own.id.to_string(),
            key: key.to_string(),
            name: gamecraft_engine::menu::shown_key(&binding, &self.session().texts()),
            with: after.clashes().get(&at)?.clone(),
        })
    }
}

/// A state a menu is drawn in for a preview (`view.render`'s `menu_state`, 2026-12-22).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// The row the keys selected.
    pub selected: Option<Target>,
    /// The row under the pointer.
    pub hover: Option<Target>,
    /// The row held down.
    pub pressed: Option<Target>,
    /// The row whose operation runs.
    pub busy: Option<Target>,
    /// The row whose confirm dialog is open.
    pub confirm: Option<Target>,
    /// The line under an item.
    pub result: Option<Outcome>,
    /// A notice.
    pub notice: Option<gamecraft_project::menu::Notice>,
}

impl Preview {
    /// Reads `menu_state`: every field optional; an error names the field.
    pub fn read(value: Option<&Value>) -> Result<Preview, String> {
        let map = match value {
            None | Some(Value::Null) => return Ok(Preview::default()),
            Some(Value::Object(map)) => map,
            Some(other) => {
                return Err(format!(
                    "`menu_state` is {other}; it is an object {{selected, hover, pressed, busy, \
                     confirm, result, notice}}"
                ));
            }
        };
        const FIELDS: [&str; 7] = [
            "selected", "hover", "pressed", "busy", "confirm", "result", "notice",
        ];
        if let Some(unknown) = map.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!(
                "`menu_state.{unknown}` is not a field; the fields are {}",
                FIELDS.join(", ")
            ));
        }
        let target = |key: &str| -> Result<Option<Target>, String> {
            match map.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(element)) => Ok(Some(Target {
                    element: element.clone(),
                    row: 0,
                })),
                Some(Value::Object(t)) => {
                    let element = t
                        .get("element")
                        .and_then(Value::as_str)
                        .ok_or_else(|| format!("`menu_state.{key}.element` is needed"))?;
                    let row = match t.get("row") {
                        None => 0,
                        Some(v) => v.as_u64().filter(|n| *n < 4096).ok_or_else(|| {
                            format!("`menu_state.{key}.row` is {v}; it is a whole number from 0")
                        })? as usize,
                    };
                    Ok(Some(Target {
                        element: element.to_string(),
                        row,
                    }))
                }
                Some(other) => Err(format!(
                    "`menu_state.{key}` is {other}; it is an element's id or {{element, row}}"
                )),
            }
        };
        let words = |key: &str, v: &Map<String, Value>| -> Result<(String, bool), String> {
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("`menu_state.{key}.text` is needed"))?;
            let ok = v
                .get("ok")
                .and_then(Value::as_bool)
                .unwrap_or(key == "notice");
            Ok((text.chars().take(400).collect(), ok))
        };
        let result = match map.get("result") {
            None | Some(Value::Null) => None,
            Some(Value::Object(r)) => {
                let element = r
                    .get("element")
                    .and_then(Value::as_str)
                    .ok_or("`menu_state.result.element` is needed")?;
                let (text, ok) = words("result", r)?;
                Some(Outcome {
                    element: element.to_string(),
                    ok,
                    text,
                })
            }
            Some(other) => {
                return Err(format!(
                    "`menu_state.result` is {other}; it is {{element, ok, text}}"
                ));
            }
        };
        let notice = match map.get("notice") {
            None | Some(Value::Null) => None,
            Some(Value::Object(n)) => {
                let (text, ok) = words("notice", n)?;
                Some(gamecraft_project::menu::Notice { text, ok, seq: 1 })
            }
            Some(other) => {
                return Err(format!(
                    "`menu_state.notice` is {other}; it is {{text, ok}}"
                ));
            }
        };
        Ok(Preview {
            selected: target("selected")?,
            hover: target("hover")?,
            pressed: target("pressed")?,
            busy: target("busy")?,
            confirm: target("confirm")?,
            result,
            notice,
        })
    }

    /// Lays the preview's state over what the menu remembers.
    pub fn apply(&self, values: &mut gamecraft_project::menu::Values) {
        if self.selected.is_some() {
            values.selected = self.selected.clone();
            values.follow = true;
        }
        if self.hover.is_some() {
            values.hover = self.hover.clone();
        }
        if let Some(on) = self.selected.as_ref().or(self.hover.as_ref()) {
            values.attention = Some(on.clone());
        }
        if self.busy.is_some() {
            values.busy = self.busy.clone();
        }
        if self.confirm.is_some() {
            values.confirm = self.confirm.clone();
        }
        if let Some(result) = &self.result {
            values.result = Some(result.clone());
            if !result.ok {
                values.refusal = Some(result.text.clone());
            }
        }
        if self.notice.is_some() {
            values.notice = self.notice.clone();
        }
    }
}

/// One command sent as an agent would send it: the entry of the answer and its error.
fn sent(host: &mut Host, command: &str, params: Value) -> (Value, Option<String>) {
    match host.execute(command, &params) {
        Ok(result) => (
            json!({"command": command, "params": params, "ok": true, "result": result}),
            None,
        ),
        Err(error) => (
            json!({"command": command, "params": params, "ok": false, "error": error}),
            Some(error),
        ),
    }
}

/// The id of the menu a window opens a game on.
const START_MENU: &str = "start";

/// Whether a window draws this host and its game waits on the start menu, or on a menu opened
/// from it: nothing plays.
fn waits_at_start(host: &Host) -> bool {
    host.leaves_restart()
        && !host.session().is_playing()
        && host.session().menu_open_or_behind(START_MENU)
}

/// Whether `command` is one of the engine's that changes the world.
fn changes_world(host: &Host, command: &str) -> bool {
    host.session()
        .spec(command)
        .is_some_and(|spec| spec.scope == gamecraft_engine::Scope::World)
}

/// Whether a menu button's command opens or joins a session of peers: `net.open`, or
/// `net.join` with a seat or a peers count (with a `url` alone it joins a server as a client,
/// which needs nothing playing here).
pub fn opens_peers(command: &str, params: &Value) -> bool {
    match command {
        "net.open" => true,
        "net.join" => ["seat", "peers"].iter().any(|p| params.get(p).is_some()),
        _ => false,
    }
}

/// `ui.act` on the open menu, with `params` checked against the command's spec: what was
/// sent and what the menu shows afterwards. An operation that cannot be asked (an op that
/// names no action, a menu the project lacks) is an error naming the parameter; one that is
/// refused (a profile the world does not allow) is the menu's refusal.
pub(crate) fn act(host: &mut Host, params: &Value) -> Result<Value, String> {
    let map = params.as_object().cloned().unwrap_or_default();
    let op = MenuOp::from_params(&map)?;
    // Every operation on the menu but a text field's own (its text, its focus, a scroll)
    // leaves the field it was typing into: the window's keys go to the game again.
    if !matches!(
        op,
        MenuOp::Type { .. } | MenuOp::Focus { .. } | MenuOp::Scroll { .. } | MenuOp::Hover { .. }
    ) {
        host.session_mut().menu_unfocus();
    }
    let mut sent_out = Vec::new();
    match op {
        // The window's own operations on the menu (2026-12-22): a press of a row, the keys'
        // selection, the pointer, a confirm's answer and the run of what waits.
        MenuOp::Activate {
            element,
            row,
            defer,
        } => return activate(host, element, row, defer),
        MenuOp::Nav { dir } => sent_out.extend(nav(host, dir)?),
        MenuOp::Hover { element, row } => {
            let target = element.map(|element| Target { element, row });
            host.session_mut().menu_hover(target);
        }
        MenuOp::Confirm { yes, defer, take } => return answer_confirm(host, yes, defer, take),
        MenuOp::Tab { to } => {
            // A tab: another screen of the same menu, no step of `back`. Who moves by the keys
            // stands on its first row.
            if host.session().menu_confirming().is_some() {
                return Err(ANSWER_FIRST.to_string());
            }
            if let Some((busy, _)) = host.session().menu_busy() {
                return Err(still_running(&busy.element));
            }
            let by_keys = host.session().menu_selected().is_some();
            let before = host.session().open_menu().map(|(_, s)| s.to_string());
            host.session_mut().menu_tab(&to)?;
            let changed = host.session().open_menu().map(|(_, s)| s.to_string()) != before;
            if changed {
                host.session_mut().menu_cue("click");
                if by_keys {
                    let first = host
                        .menu_view()
                        .and_then(|v| Nav::Down.step(&v.targets(), None));
                    host.session_mut().menu_select(first);
                    host.session_mut().menu_follow();
                }
            }
        }
        MenuOp::Settle => {
            return match host.session_mut().menu_set_busy(None) {
                Some((target, act)) => run(host, &target, &act),
                None => Ok(state(host, Vec::new())),
            };
        }
        // Play of a start menu without a command: on a window's host the game begins, as
        // the window begins it.
        MenuOp::Resume => {
            let begins = waits_at_start(host)
                && host
                    .session()
                    .open_menu()
                    .is_some_and(|(menu, _)| menu == START_MENU);
            host.session_mut().ui_close();
            if begins {
                sent_out.push(sent(host, "sim.start", json!({})).0);
            }
        }
        MenuOp::Hud { profile } => {
            host.sync_hud_keys();
            let (entry, error) = sent(host, "hud.set", json!({"profile": profile}));
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::Language { lang } => {
            let (entry, error) = sent(host, "ui.setting", json!({"lang": lang}));
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::TextSize { ui_scale } => {
            let (entry, error) = sent(host, "ui.setting", json!({"ui_scale": ui_scale}));
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::Palette { palette } => {
            let (entry, error) = sent(host, "ui.setting", json!({"palette": palette}));
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::ReduceMotion { on } => {
            let (entry, error) = sent(host, "ui.setting", json!({"reduce_motion": on}));
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::Setting { setting, value } => {
            let (entry, error) = sent(host, "ui.setting", json!({(setting.name()): value}));
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::Rebind {
            action, key: None, ..
        } => {
            if host.controls().action(&action).is_none() {
                return Err(format!("`action`: {}", unknown_action(&action)));
            }
            let session = host.session_mut();
            session.menu_arm(Some(action));
            session.menu_refusal(None);
        }
        MenuOp::Rebind {
            action,
            key: Some(key),
            take,
        } => sent_out.extend(host.rebind(&action, &key, take)),
        MenuOp::CancelRebind => host.session_mut().menu_arm(None),
        // The scroll moves the bindings list, and since 2026-12-06 the rest of a menu that
        // does not fit (a column's blocks) with the same counter: it goes no further than the
        // list's rows, as it always did; without any actions (no list), far enough for the
        // blocks of a column.
        MenuOp::Scroll { by } => {
            let listed = host.session().menu_rows(host.controls()).len();
            host.session_mut()
                .menu_scroll(by, if listed == 0 { 128 } else { listed });
        }
        // The player's own volume of a bus: the session's mixer, never the world.
        MenuOp::Volume { bus, volume } => {
            let (entry, error) = sent(
                host,
                "audio.player.set",
                json!({"bus": bus, "volume": volume}),
            );
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::Quit => host.session_mut().menu_ask_quit(),
        // Play again: a window takes the request at its next frame (it restarts with all it
        // keeps of a game); a host no window draws does it at once. The commands for the new
        // world read the screen's text fields now: the menu is gone when they run.
        MenuOp::Restart { mut then } => {
            for (i, next) in then.iter_mut().enumerate() {
                if !changes_world(host, &next.command) {
                    return Err(format!(
                        "`then[{i}].command` is {:?}, which is no command that changes the world; \
                         a restart runs those on the new world, like \"var.set\"",
                        next.command
                    ));
                }
                next.params = field_binds(host, &next.command, &next.params)?;
            }
            host.session_mut().menu_ask_restart(then);
            if !host.leaves_restart() {
                sent_out.extend(host.restart());
            }
        }
        // A button of a menu: the menu it names takes this one's place, where `back` returns.
        MenuOp::Open { menu, screen } => {
            host.session_mut().ui_open_menu(&menu, screen.as_deref())?;
        }
        // A button of a pack's menu: the command as an agent would send it. A button whose
        // `act` says `move: true` makes a move of a world played in turns (`design/turns.md`):
        // once its command went through, the step a host sends for a move that is no player's
        // control follows, `sim.step {ticks: 1, move: true}`. It runs the rules of what the
        // command changed (so a rule may end the screen the button was on) and gives the tick.
        // A refused command is the menu's refusal and moves nothing; in a world that steps by
        // the clock the step is one tick, as any.
        MenuOp::Command {
            command,
            params,
            makes_move,
        } => {
            // A parameter bound to a text field of the screen (`{"bind": "field.<id>"}`)
            // reads its value: the number the command takes when it takes one.
            let params = field_binds(host, &command, &params)?;
            // On a window's start menu the game begins first, as a press in the window does.
            let begins = waits_at_start(host)
                && (changes_world(host, &command) || opens_peers(&command, &params));
            if begins {
                let (entry, error) = sent(host, "sim.start", json!({}));
                sent_out.push(entry);
                if error.is_some() {
                    host.session_mut().menu_refusal(error);
                    return Ok(state(host, sent_out));
                }
            }
            let (entry, error) = sent(host, &command, params);
            if begins && error.is_some() {
                // Refused: nothing plays, as before; only the refusal is the answer's.
                sent_out.clear();
                sent(host, "sim.stop", json!({}));
            }
            let went_through = error.is_none();
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
            if makes_move && went_through {
                let (entry, error) = sent(host, "sim.step", json!({"ticks": 1, "move": true}));
                sent_out.push(entry);
                host.session_mut().menu_refusal(error);
            }
        }
        // A declared action pressed for the character the button names (`for`: its id or
        // name), else the one this host plays: in its record as a tap of the action's key is
        // (`sim.input`, `actions` on), which a session of peers carries as every record does;
        // the window's next record turns it off. An action nobody declared is an error naming
        // it.
        MenuOp::Press { action, who } => {
            // An action the controls do not have cannot be pressed; `sim.input` itself checks
            // a name's shape only.
            if host.controls().action(&action).is_none() {
                return Err(format!("`action`: {}", unknown_action(&action)));
            }
            let bad = "`for` is {other}; it is the character's id or name, or null for the one \
                       the window plays";
            let who = match who {
                None => host.session().pressed_for(),
                Some(Value::Number(id)) => match id.as_u64() {
                    Some(id) => Some(EntityId(id)),
                    None => return Err(bad.replace("{other}", &id.to_string())),
                },
                Some(Value::String(name)) => match host.session().current_world().find(&name) {
                    Ok(id) => Some(id),
                    Err(why) => return Err(format!("`for`: {why}")),
                },
                Some(other) => return Err(bad.replace("{other}", &other.to_string())),
            };
            let Some(who) = who else {
                return Err("no character to press for: the world has none".to_owned());
            };
            let (entry, error) = sent(
                host,
                "sim.input",
                json!({"entity": who.0, "actions": {action: true}}),
            );
            sent_out.push(entry);
            host.session_mut().menu_refusal(error);
        }
        MenuOp::Back => {
            host.session_mut().menu_cue("back");
            host.session_mut().menu_back();
        }
        // The text of a field, and the field the window's keys go to: the session's own,
        // nothing is sent (the error names the item and the fields there are).
        MenuOp::Type { field, value } => host.session_mut().menu_type(&field, &value)?,
        MenuOp::Focus { field: Some(field) } => host.session_mut().menu_focus(&field)?,
        MenuOp::Focus { field: None } => host.session_mut().menu_unfocus(),
    }
    Ok(state(host, sent_out))
}

/// What the menu shows after an operation, with what was sent: `ui.act`'s answer. The
/// controls' rows and the saved games are as they are now (a button may have saved or loaded).
fn state(host: &mut Host, sent_out: Vec<Value>) -> Value {
    host.sync_menu_saves();
    let rows = host.session().menu_rows(host.controls());
    let mut out = if host.session().menu_open() {
        host.session().menu_json(Some(&rows))
    } else {
        json!({"open": false, "notice": host.session().menu_notice(), "cues": host.session().menu_cues()})
    };
    if let Value::Object(map) = &mut out {
        map.insert("sent".into(), Value::Array(sent_out));
    }
    out
}

/// Why a press waits while a confirm dialog is open.
const ANSWER_FIRST: &str = "a confirm dialog is open: answer it first (ui.act {op: \"confirm\", \
                            yes: true or false})";

/// Why a press waits while the operation of `element` does.
fn still_running(element: &str) -> String {
    format!(
        "`{element}` is still running: a menu takes one press at a time (ui.act {{op: \"settle\"}} \
         runs it)"
    )
}

/// The words of the engine's key `key` in the language in use, with `{name}` filled.
fn word(view: &MenuView, key: &str, name: &str, value: &str) -> String {
    view.text_with(key, name, value)
}

/// A press of a row (`ui.act` with `activate`): what a click, Enter or the pad's south button
/// does. The row is `element` and `row`, or the selected one. A press while another waits, or
/// while a confirm dialog is open, is an error that says so; a disabled row's press is
/// refused with a sentence under its item; a row that asks first opens its confirm; with
/// `defer` the operation waits, the row drawn busy, until `settle`; else it runs ([`run`]).
fn activate(
    host: &mut Host,
    element: Option<String>,
    row: usize,
    defer: bool,
) -> Result<Value, String> {
    let target = match element {
        Some(element) => Target { element, row },
        None => host.session().menu_selected().cloned().ok_or_else(|| {
            "`element` is needed: no row is selected (the keys select one: ui.act {op: \"nav\", \
             dir: \"down\"})"
                .to_string()
        })?,
    };
    // The buttons of an open confirm dialog, by the keys: its answer.
    if host.session().menu_confirming().is_some() {
        return match target.element.as_str() {
            "confirm_yes" => answer_confirm(host, true, defer, false),
            "confirm_only" => answer_confirm(host, true, defer, true),
            "confirm_no" => answer_confirm(host, false, defer, false),
            _ => Err(ANSWER_FIRST.to_string()),
        };
    }
    if let Some((busy, _)) = host.session().menu_busy() {
        return Err(still_running(&busy.element));
    }
    let view = host
        .menu_view()
        .ok_or_else(|| "no menu is open: ui.open one first".to_string())?;
    let Some(found) = view.element(&target.element) else {
        let ids: Vec<&str> = view
            .columns
            .iter()
            .flatten()
            .chain(&view.foot)
            .filter(|e| e.tone.is_none() && e.id != HELP_ID)
            .map(|e| e.id.as_str())
            .collect();
        return Err(format!(
            "`element` is {:?}; the elements of the screen {} are {}",
            target.element,
            view.screen,
            ids.join(", ")
        ));
    };
    host.session_mut().menu_cue("click");
    if found.disabled {
        let label = if found.text.is_empty() {
            found.id.clone()
        } else {
            found.text.clone()
        };
        // A setting that cannot be changed here has its reason under it already.
        let why = match &found.fixed {
            Some(reason) => format!("{label}: {reason}"),
            None => word(&view, "menu.disabled", "label", &label),
        };
        host.session_mut()
            .menu_set_result(found.fixed.is_none().then(|| Outcome {
                element: target.element.clone(),
                ok: false,
                text: why.clone(),
            }));
        host.session_mut().menu_refusal(Some(why));
        host.session_mut().menu_cue("error");
        return Ok(state(host, Vec::new()));
    }
    let act = match found.kind {
        ElementKind::Slider | ElementKind::Field => found
            .rows
            .first()
            .and_then(|r| r.act.clone())
            .or(found.act.clone()),
        _ => found.rows.get(target.row).and_then(|r| r.act.clone()),
    };
    let Some(act) = act else {
        return Err(format!(
            "`row` {} of `{}` does nothing when pressed; it has {} row(s){}",
            target.row,
            target.element,
            found.rows.len(),
            if found.rows.iter().any(|r| r.act.is_some()) {
                ", the ones ui.state gives an `act`"
            } else {
                ", none of which does anything"
            }
        ));
    };
    if found.confirms {
        // The keys go to the dialog: its safe answer first.
        if host.session().menu_selected().is_some() {
            host.session_mut().menu_select(Some(Target {
                element: "confirm_no".into(),
                row: 0,
            }));
        }
        host.session_mut().menu_set_confirm(Some((target, act)));
        host.session_mut().menu_cue("open");
        return Ok(state(host, Vec::new()));
    }
    if defer {
        host.session_mut().menu_set_busy(Some((target, act)));
        return Ok(state(host, Vec::new()));
    }
    run(host, &target, &act)
}

/// The answer to the open confirm dialog: yes runs what asked (with `defer` it waits, drawn
/// busy, as a press does), no closes the dialog. An error when none is open.
///
/// On the question of a key another action has too, yes keeps it with both, or with `take`
/// takes it off the other, and no waits for another key.
fn answer_confirm(host: &mut Host, yes: bool, defer: bool, take: bool) -> Result<Value, String> {
    let clash = host.session().menu_clash().cloned();
    if take && host.session().menu_confirming().is_some() && (clash.is_none() || !yes) {
        return Err(
            "`take` goes with `yes`, on the question of a key another action has too".to_string(),
        );
    }
    let Some((target, mut act)) = host.session_mut().menu_set_confirm(None) else {
        return Err("no confirm dialog is open; a row with a `confirm` opens one".to_string());
    };
    if take && let Value::Object(map) = &mut act {
        map.insert("take".into(), json!(true));
    }
    if !yes && let Some(clash) = clash {
        host.session_mut().menu_arm(Some(clash.action));
    }
    if host.session().menu_selected().is_some() {
        let on = (!target.element.is_empty()).then(|| target.clone());
        host.session_mut().menu_select(on);
    }
    if !yes {
        host.session_mut().menu_cue("back");
        return Ok(state(host, Vec::new()));
    }
    host.session_mut().menu_cue("confirm");
    if defer {
        host.session_mut().menu_set_busy(Some((target, act)));
        return Ok(state(host, Vec::new()));
    }
    run(host, &target, &act)
}

/// Runs the operation `act` of the row `target` as `ui.act` does, and says what came of it:
/// a refusal or an error is the line under the item (and the menu's refusal), a success of a
/// row with `done` a notice. The outcome is said only while the same screen is open (a
/// button that closed the menu or opened another has nothing to say there).
fn run(host: &mut Host, target: &Target, act: &Value) -> Result<Value, String> {
    let params = act.as_object().cloned().unwrap_or_default();
    if MenuOp::from_params(&params).is_ok_and(|op| op.is_window_s()) {
        return Err(format!(
            "the row `{}` sends {act}, an operation of the window, not of a row",
            target.element
        ));
    }
    let begun = host.menu_press_begin(target);
    let inner = crate::menu::act(host, act);
    let sent = host.menu_press_end(target, begun, &inner);
    Ok(state(host, sent))
}

/// What a press of a row remembers from before its operation ran: the menu and screen open
/// then, and the row's notice ([`Host::menu_press_begin`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PressBegun {
    before: Option<(String, String)>,
    done: Option<String>,
}

impl Host {
    /// Before the operation of the row `target` runs (a window runs it in its own way, with
    /// what a load or a session of peers needs): the outcome of the last press is cleared.
    pub fn menu_press_begin(&mut self, target: &Target) -> PressBegun {
        let before = self
            .session()
            .open_menu()
            .map(|(m, s)| (m.to_string(), s.to_string()));
        let done = self
            .menu_view()
            .and_then(|v| v.element(&target.element).and_then(|e| e.done.clone()));
        self.session_mut().menu_set_result(None);
        PressBegun { before, done }
    }

    /// After the operation of the row `target` ran with the answer `answer` (`ui.act`'s):
    /// a refusal or an error is the line under the item and the menu's refusal, while the
    /// same screen is open (a row that closed the menu or opened another has nothing to say
    /// there); a success of a row with `done` is a notice. What was sent, for the answer.
    pub fn menu_press_end(
        &mut self,
        target: &Target,
        begun: PressBegun,
        answer: &Result<Value, String>,
    ) -> Vec<Value> {
        press_end(self, target, begun, answer)
    }
}

fn press_end(
    host: &mut Host,
    target: &Target,
    begun: PressBegun,
    inner: &Result<Value, String>,
) -> Vec<Value> {
    let PressBegun { before, done } = begun;
    let (sent, error) = match inner {
        Ok(answer) => {
            let sent: Vec<Value> = answer
                .get("sent")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let error = sent
                .iter()
                .find(|e| e["ok"] == false)
                .and_then(|e| e.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string);
            (sent, error)
        }
        Err(error) => (
            vec![json!({"ok": false, "error": error})],
            Some(error.clone()),
        ),
    };
    let same = host
        .session()
        .open_menu()
        .map(|(m, s)| (m.to_string(), s.to_string()))
        == before;
    match error {
        Some(error) => {
            host.session_mut().menu_cue("error");
            if same {
                host.session_mut().menu_refusal(Some(error.clone()));
                host.session_mut().menu_set_result(Some(Outcome {
                    element: target.element.clone(),
                    ok: false,
                    text: error,
                }));
            }
        }
        None => {
            if let Some(text) = done {
                host.session_mut().menu_notify(text, true);
            }
        }
    }
    sent
}

/// The selection moved by the keys or the pad (`ui.act` with `nav`): over the rows of the
/// screen, or of the confirm dialog while it is open. On a slider `left` and `right` move
/// its volume a tenth instead (the entry of what was sent, as `volume` does).
fn nav(host: &mut Host, dir: Nav) -> Result<Vec<Value>, String> {
    let view = host
        .menu_view()
        .ok_or_else(|| "no menu is open: ui.open one first".to_string())?;
    let selected = host.session().menu_selected().cloned();
    if matches!(dir, Nav::Left | Nav::Right)
        && view.confirm.is_none()
        && let Some(t) = &selected
        && let Some(e) = view.element(&t.element)
        && e.kind == ElementKind::Slider
        && let Some(op) = e.slide_by(dir == Nav::Right)
    {
        let answer = act(host, &op.to_value())?;
        return Ok(answer
            .get("sent")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default());
    }
    let targets = match view.confirm_card() {
        Some(card) => card.targets(),
        None => view.targets(),
    };
    let to = dir.step(&targets, selected.as_ref());
    if to.is_some() && to != selected {
        host.session_mut().menu_cue("hover");
    }
    host.session_mut().menu_select(to);
    host.session_mut().menu_follow();
    Ok(Vec::new())
}

/// The parameters of a `command` button with every parameter bound to a text field of the
/// open screen (`{"bind": "field.<id>"}`, checked when the menu was read) replaced by the
/// field's value: its text, or the number the command's parameter takes when it takes one
/// (the spec of the command, the engine's or the host's). The error names the parameter when
/// the text is not the number it takes.
fn field_binds(host: &Host, command: &str, params: &Value) -> Result<Value, String> {
    let Value::Object(map) = params else {
        return Ok(params.clone());
    };
    let ty_of = |name: &str| {
        host.session()
            .spec(command)
            .cloned()
            .or_else(|| find_host_spec(command))
            .and_then(|spec| spec.params.into_iter().find(|p| p.name == name))
            .map(|p| p.ty)
    };
    let mut out: Map<String, Value> = map.clone();
    for (name, value) in map {
        // A parameter that is a bind and nothing else (`{"bind": "..."}`).
        let Some(bind) = value
            .as_object()
            .filter(|object| object.len() == 1)
            .and_then(|object| object.get("bind"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(item) = is_field_binding(bind) else {
            continue;
        };
        let text = host
            .session()
            .menu_field_value(item)
            .ok_or_else(|| format!("`{name}`: the open screen has no text field {item:?}"))?;
        let value = match ty_of(name) {
            Some(ParamType::Integer) => match text.trim().parse::<i64>() {
                Ok(n) => json!(n),
                Err(_) => {
                    return Err(format!(
                        "`{name}`: {text:?} in the text field {item:?} is not a whole number, which \
                         {command} takes for it"
                    ));
                }
            },
            Some(ParamType::Number) => {
                match (text.trim().parse::<i64>(), text.trim().parse::<f64>()) {
                    (Ok(n), _) => json!(n),
                    (Err(_), Ok(n)) if n.is_finite() => json!(n),
                    _ => {
                        return Err(format!(
                            "`{name}`: {text:?} in the text field {item:?} is not a number, which {command} takes \
                         for it"
                        ));
                    }
                }
            }
            _ => Value::String(text),
        };
        out.insert(name.clone(), value);
    }
    Ok(Value::Object(out))
}
