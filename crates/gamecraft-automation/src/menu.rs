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
use gamecraft_project::menu::{MenuOp, MenuView, is_field_binding};
use gamecraft_world::EntityId;
use serde_json::{Map, Value, json};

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

    /// The key `key` (`KeyG`, `MouseLeft`) pressed while the menu waits for one: `input.bind`
    /// of it to the action, replace on, and the wait is over; `None` when no rebind waits. A
    /// key that another action has is refused with a sentence (the menu shows it) and the
    /// wait goes on for another key. The answer is the entry `ui.act` gives.
    pub fn press_for_rebind(&mut self, key: &str) -> Option<Value> {
        let action = self.session().menu_rebinding()?.to_string();
        Some(self.rebind(&action, key))
    }

    /// Plays again from the document (`ui.act` with `restart`): the simulation stops and
    /// starts again, each as an agent would send it; the entries of the answer. A host a
    /// window draws leaves the request for the window, which restarts with all it keeps of
    /// a game ([`Host::leaves_restart`]).
    pub fn restart(&mut self) -> Vec<Value> {
        self.session_mut().take_restart();
        let mut out = Vec::new();
        if self.session().is_playing() {
            out.push(sent(self, "sim.stop", json!({})).0);
        }
        out.push(sent(self, "sim.start", json!({})).0);
        out
    }

    /// Whether a window draws this host and takes the request to restart itself: then the
    /// menu's `restart` is left for it.
    pub fn leaves_restart(&self) -> bool {
        self.frame.is_some()
    }

    /// Rebinds `action` to `key` through `input.bind` (replace on): the entry of the answer
    /// and, on the menu, the refusal or its end. A conflict is refused before it is made
    /// ([`Host::conflict_of`]): nothing is bound, the menu shows why, and the wait goes on.
    fn rebind(&mut self, action: &str, key: &str) -> Value {
        let params = json!({"action": action, "binding": key, "replace": true});
        if let Some(error) = self.conflict_of(action, key) {
            self.session_mut().menu_refusal(Some(error.clone()));
            return json!({"command": "input.bind", "params": params, "ok": false, "error": error});
        }
        let (entry, error) = sent(self, "input.bind", params);
        self.session_mut().menu_arm(None);
        self.session_mut().menu_refusal(error);
        entry
    }

    /// Why `key` cannot go to `action` in the menu: another action has it (the same input
    /// and modifiers, a press both would take), as `input.conflicts` would report it once
    /// bound. `None` when the key is free, and when `key` is no binding the action takes
    /// (`input.bind` then says what is wrong with it).
    fn conflict_of(&self, action: &str, key: &str) -> Option<String> {
        let map = self.controls();
        let own = map.action(action)?;
        let binding = Binding::parse(&own.id, own.kind, &Value::String(key.to_string())).ok()?;
        let mut after = map.clone();
        after.bind(action, binding, true).ok()?;
        let mut others: Vec<String> = after
            .conflicts_of(action)
            .iter()
            .flat_map(|c| c.actions.iter())
            .map(|(id, _)| id.clone())
            .filter(|id| id != action)
            .collect();
        others.sort();
        others.dedup();
        let named: Vec<String> = others.iter().map(|id| format!("`{id}`")).collect();
        let (last, head) = named.split_last()?;
        let names = if head.is_empty() {
            last.clone()
        } else {
            format!("{} and {last}", head.join(", "))
        };
        let other = others.first()?.clone();
        Some(format!(
            "`{key}` is bound to {names}; both would act when it is pressed. Press another \
             key, or unbind it there first (input.unbind {{action: \"{other}\", binding: \"{key}\"}})"
        ))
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
        MenuOp::Type { .. } | MenuOp::Focus { .. } | MenuOp::Scroll { .. }
    ) {
        host.session_mut().menu_unfocus();
    }
    let mut sent_out = Vec::new();
    match op {
        MenuOp::Resume => {
            host.session_mut().ui_close();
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
        MenuOp::Rebind { action, key: None } => {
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
        } => sent_out.push(host.rebind(&action, &key)),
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
        // keeps of a game); a host no window draws does it at once.
        MenuOp::Restart => {
            host.session_mut().menu_ask_restart();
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
            let (entry, error) = sent(host, &command, params);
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
        MenuOp::Back => host.session_mut().menu_back(),
        // The text of a field, and the field the window's keys go to: the session's own,
        // nothing is sent (the error names the item and the fields there are).
        MenuOp::Type { field, value } => host.session_mut().menu_type(&field, &value)?,
        MenuOp::Focus { field: Some(field) } => host.session_mut().menu_focus(&field)?,
        MenuOp::Focus { field: None } => host.session_mut().menu_unfocus(),
    }
    // What the menu shows afterwards: the controls' rows and the saved games, as they are
    // now (a button may have saved or loaded).
    host.sync_menu_saves();
    let rows = host.session().menu_rows(host.controls());
    let mut out = if host.session().menu_open() {
        host.session().menu_json(Some(&rows))
    } else {
        json!({"open": false})
    };
    if let Value::Object(map) = &mut out {
        map.insert("sent".into(), Value::Array(sent_out));
    }
    Ok(out)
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
