//! The pause menu's operations, on the host's side (`docs/design/ui.md`): what `ui.act` does
//! on the open menu, and the key pressed while a rebind waits.
//!
//! **Every change is the command an agent would send.** A profile is `hud.set`, a setting is
//! `ui.setting` and a rebind is `input.bind`, each run as sent ([`Host::execute`]): the host
//! owns the controls and the settings, so the engine could not bind a key or keep a setting
//! itself (a window keeps both where the user's files are, [`Host::save_user_settings`]). The answer is `ui.act`'s shape for the inventory
//! screen: what was sent, each command with its result or error, and what the menu shows
//! afterwards (`ui.state`'s answer, with the controls' rows).

use crate::host::Host;
use gamecraft_engine::controls::unknown_action;
use gamecraft_engine::pause::action_rows;
use gamecraft_project::pause_ui::{MixRow, PauseOp, PauseView, SCREEN};
use serde_json::{Value, json};

impl Host {
    /// What the pause menu shows now, with this host's controls: `ui.state`'s answer for it,
    /// open or not (closed, its rebind, refusal and scroll are at rest). What a picture of it
    /// draws (`view.render` with `ui: "pause"`) and what the window draws.
    pub fn pause_view(&self) -> PauseView {
        let actions = action_rows(&self.controls);
        let (profiles, current, default) = self.session().pause_profiles();
        let (rebinding, refusal, scroll) = self.session().pause_memory();
        let mixer = self
            .session()
            .pause_mixer()
            .into_iter()
            .map(|(bus, label, volume)| MixRow {
                bus: bus.to_owned(),
                label: label.to_owned(),
                volume,
            })
            .collect();
        PauseView {
            screen: SCREEN.into(),
            mixer,
            profiles,
            current,
            default,
            actions,
            rebinding,
            refusal,
            scroll,
            settings: self.session().settings_view(),
            texts: self.session().menu_texts(),
        }
    }

    /// The key `key` (`KeyG`, `MouseLeft`) pressed while the menu waits for one: `input.bind`
    /// of it to the action, replace on, and the wait is over; `None` when no rebind waits. The
    /// answer is the entry `ui.act` gives.
    pub fn press_for_rebind(&mut self, key: &str) -> Option<Value> {
        let action = self.session().pause_rebinding()?.to_string();
        Some(self.rebind(&action, key))
    }

    /// Rebinds `action` to `key` through `input.bind` (replace on): the entry of the answer
    /// and, on the menu, the refusal or its end.
    fn rebind(&mut self, action: &str, key: &str) -> Value {
        let (entry, error) = sent(
            self,
            "input.bind",
            json!({"action": action, "binding": key, "replace": true}),
        );
        self.session_mut().pause_arm(None);
        self.session_mut().pause_refusal(error);
        entry
    }
}

/// One command sent as an agent would send it: the entry of the answer and its error.
fn sent(host: &mut Host, command: &'static str, params: Value) -> (Value, Option<String>) {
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

/// `ui.act` on the open pause menu, with `params` checked against the command's spec: what
/// was sent and what the menu shows afterwards. An operation that cannot be asked (an op
/// that names no action) is an error naming the parameter; one that is refused (a profile
/// the world does not allow) is the menu's refusal.
pub(crate) fn act(host: &mut Host, params: &Value) -> Result<Value, String> {
    let map = params.as_object().cloned().unwrap_or_default();
    let op = PauseOp::from_params(&map)?;
    let mut sent_out = Vec::new();
    match op {
        PauseOp::Resume => {
            host.session_mut().ui_close();
        }
        PauseOp::Hud { profile } => {
            host.sync_hud_keys();
            let (entry, error) = sent(host, "hud.set", json!({"profile": profile}));
            sent_out.push(entry);
            host.session_mut().pause_refusal(error);
        }
        PauseOp::Language { lang } => {
            let (entry, error) = sent(host, "ui.setting", json!({"lang": lang}));
            sent_out.push(entry);
            host.session_mut().pause_refusal(error);
        }
        PauseOp::TextSize { ui_scale } => {
            let (entry, error) = sent(host, "ui.setting", json!({"ui_scale": ui_scale}));
            sent_out.push(entry);
            host.session_mut().pause_refusal(error);
        }
        PauseOp::Palette { palette } => {
            let (entry, error) = sent(host, "ui.setting", json!({"palette": palette}));
            sent_out.push(entry);
            host.session_mut().pause_refusal(error);
        }
        PauseOp::ReduceMotion { on } => {
            let (entry, error) = sent(host, "ui.setting", json!({"reduce_motion": on}));
            sent_out.push(entry);
            host.session_mut().pause_refusal(error);
        }
        PauseOp::Rebind { action, key: None } => {
            if host.controls().action(&action).is_none() {
                return Err(format!("`action`: {}", unknown_action(&action)));
            }
            let session = host.session_mut();
            session.pause_arm(Some(action));
            session.pause_refusal(None);
        }
        PauseOp::Rebind {
            action,
            key: Some(key),
        } => sent_out.push(host.rebind(&action, &key)),
        PauseOp::CancelRebind => host.session_mut().pause_arm(None),
        PauseOp::Scroll { by } => {
            let rows = action_rows(host.controls()).len();
            host.session_mut().pause_scroll(by, rows);
        }
        // The player's own volume of a bus: the session's mixer, never the world.
        PauseOp::Volume { bus, volume } => {
            let (entry, error) = sent(
                host,
                "audio.player.set",
                json!({"bus": bus, "volume": volume}),
            );
            sent_out.push(entry);
            host.session_mut().pause_refusal(error);
        }
        PauseOp::Quit => host.session_mut().pause_ask_quit(),
    }
    let rows = action_rows(host.controls());
    let mut out = if host.session().pause_open() {
        host.session().pause_json(Some(&rows))
    } else {
        json!({"open": false, "screen": Value::Null})
    };
    if let Value::Object(map) = &mut out {
        map.insert("sent".into(), Value::Array(sent_out));
    }
    Ok(out)
}
