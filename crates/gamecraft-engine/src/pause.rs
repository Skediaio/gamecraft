//! The pause menu, on the engine's side (`docs/design/ui.md`): whether it is open and what it
//! remembers (the action whose key is being pressed, the last refusal, how far its list is
//! scrolled), the HUD profiles it lists, and the rows a host lists the controls in
//! ([`action_rows`]). Its commands are `ui_cmds`'s (`ui.open` with `screen: "pause"`,
//! `ui.close`, `ui.state`); its operations are a host's (`ui.act`): a rebind is `input.bind`,
//! and the controls are the host's, not the document's.
//!
//! **The session has no pause.** The simulation runs on while the menu is open; a window that
//! has a pause of its own may use it meanwhile.

use crate::controls::{ActionMap, Binding, Listed, Source};
use crate::session::Session;
use gamecraft_project::pause_ui::{ActionRow, ProfileRow};
use serde_json::{Value, json};

/// Most rows the menu's list is scrolled past: one less than the longest list a host may
/// have; the list itself says how many it has.
pub const MAX_SCROLL_ROWS: u32 = 512;

/// The open pause menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Pause {
    /// The action whose key is being pressed, while a rebind is under way.
    pub(crate) rebinding: Option<String>,
    /// Why the last change was refused, until one goes through.
    pub(crate) refusal: Option<String>,
    /// How far the controls list is scrolled down, in rows.
    pub(crate) scroll: u32,
    /// Quit was asked and not yet taken ([`Session::take_quit`]).
    pub(crate) quit: bool,
}

impl Session {
    /// Whether the pause menu is open (`ui.open` with `screen: "pause"`). The session has no
    /// pause: the simulation runs on.
    pub fn pause_open(&self) -> bool {
        self.ui.pause.is_some()
    }

    /// Opens the pause menu: what `ui.open` does. The inventory screen closes: one screen at
    /// a time.
    pub fn ui_open_pause(&mut self) {
        self.ui_close_inventory();
        self.ui.closed = None;
        self.ui.pause = Some(Pause::default());
    }

    /// The action whose key the menu waits for; `None` when no rebind is under way.
    pub fn pause_rebinding(&self) -> Option<&str> {
        self.ui.pause.as_ref()?.rebinding.as_deref()
    }

    /// Arms the rebind of `action`: the next key pressed is bound to it. `None` calls a
    /// rebind off.
    pub fn pause_arm(&mut self, action: Option<String>) {
        if let Some(pause) = self.ui.pause.as_mut() {
            pause.rebinding = action;
        }
    }

    /// What the menu says of the last change that was refused, until one goes through.
    pub fn pause_refusal(&mut self, message: Option<String>) {
        if let Some(pause) = self.ui.pause.as_mut() {
            pause.refusal = message;
        }
    }

    /// Scrolls the controls list `by` rows down (negative: up), kept to the `rows` it has.
    pub fn pause_scroll(&mut self, by: i64, rows: usize) {
        let most = (rows.min(MAX_SCROLL_ROWS as usize) as u32).saturating_sub(1);
        if let Some(pause) = self.ui.pause.as_mut() {
            let to = i64::from(pause.scroll)
                .saturating_add(by)
                .clamp(0, i64::from(most));
            pause.scroll = u32::try_from(to).unwrap_or(0);
        }
    }

    /// What the open menu remembers: the action whose key is being pressed, the last refusal
    /// and how far its list is scrolled (all at rest when it is closed).
    pub fn pause_memory(&self) -> (Option<String>, Option<String>, u32) {
        self.ui.pause.as_ref().map_or((None, None, 0), |p| {
            (p.rebinding.clone(), p.refusal.clone(), p.scroll)
        })
    }

    /// Asks the game to quit (`ui.act` with `quit`): a window closes at its next frame.
    pub fn pause_ask_quit(&mut self) {
        if let Some(pause) = self.ui.pause.as_mut() {
            pause.quit = true;
        }
    }

    /// Takes the request to quit the game (`ui.act` with `quit`): `true` once for each.
    pub fn take_quit(&mut self) -> bool {
        self.ui
            .pause
            .as_mut()
            .is_some_and(|p| std::mem::take(&mut p.quit))
    }

    /// The HUD profiles the menu lists (the ones the world allows), their names in the
    /// language in use, the one in use and the default.
    pub fn pause_profiles(&self) -> (Vec<ProfileRow>, String, Option<String>) {
        let allowed = self.hud_allowed();
        let texts = self.texts();
        let profiles = self
            .hud_all()
            .iter()
            .filter(|e| allowed.contains(&e.profile.id))
            .map(|e| ProfileRow {
                id: e.profile.id.clone(),
                name: e.profile.display_name(&texts),
                pack: e.pack.clone(),
            })
            .collect();
        (profiles, self.hud_current_id(), self.hud.default.clone())
    }

    /// `ui.state`'s answer for the open pause menu. The controls' rows are a host's, which
    /// owns them: `None` leaves `actions` null.
    pub fn pause_json(&self, actions: Option<&[ActionRow]>) -> Value {
        let (profiles, current, default) = self.pause_profiles();
        let pause = self.ui.pause.as_ref();
        let mixer: Vec<Value> = self
            .pause_mixer()
            .into_iter()
            .map(|(bus, label, volume)| json!({"bus": bus, "label": label, "volume": volume}))
            .collect();
        let mut out = json!({
            "open": true,
            "screen": "pause",
            "mixer": mixer,
            "profiles": profiles,
            "current": current,
            "default": default,
            "actions": actions,
            "rebinding": pause.and_then(|p| p.rebinding.clone()),
            "refusal": pause.and_then(|p| p.refusal.clone()),
            "scroll": pause.map_or(0, |p| p.scroll),
            "quit": pause.is_some_and(|p| p.quit),
        });
        if let Value::Object(map) = &mut out {
            if let Ok(settings) = serde_json::to_value(self.settings_view()) {
                map.insert("settings".into(), settings);
            }
            map.insert("texts".into(), json!(self.menu_texts()));
        }
        out
    }
}

/// A binding as a person reads it: `W`, `Ctrl+W`, `MouseLeft`.
fn key_text(binding: &Binding) -> String {
    let mut parts: Vec<String> = binding
        .modifiers
        .names()
        .into_iter()
        .map(|name| {
            let mut chars = name.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    parts.push(binding.input.label());
    parts.join("+")
}

/// Every listed action as the menu shows it: by group, then name, each of its bindings once.
pub fn action_rows(map: &ActionMap) -> Vec<ActionRow> {
    map.listed()
        .iter()
        .map(
            |Listed {
                 action, bindings, ..
             }| ActionRow {
                id: action.id.to_string(),
                label: action.label.to_string(),
                group: action.group_name.to_string(),
                keys: keys_of(bindings),
            },
        )
        .collect()
}

/// The bindings' texts, each once, in their order.
fn keys_of(bindings: &[(Binding, Source)]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (binding, _) in bindings {
        let text = key_text(binding);
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;

    #[test]
    fn the_rows_come_by_group_and_name_with_each_binding_once() {
        let mut map = ActionMap::defaults();
        map.bind("fire", Binding::press(crate::controls::Input::KeyG), false)
            .unwrap();
        let rows = action_rows(&map);
        let fire = rows.iter().find(|r| r.id == "fire").unwrap();
        assert_eq!(fire.label, "Fire");
        assert!(fire.keys.contains(&"MouseLeft".to_string()), "{fire:?}");
        assert!(fire.keys.contains(&"G".to_string()), "{fire:?}");
        // In the order of the listing (the engine's groups, then by name), every action once.
        let listed: Vec<String> = map
            .listed()
            .iter()
            .map(|l| l.action.id.to_string())
            .collect();
        let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
        assert_eq!(ids, listed);
        let jump = rows.iter().find(|r| r.id == "jump").unwrap();
        assert_eq!(
            jump.keys.first(),
            Some(&"Space".to_string()),
            "a binding as a person reads it"
        );
    }
}
