//! Menus, on the engine's side (`docs/design/ui.md`): which menu is open and what it
//! remembers (the action whose key is being pressed, the last refusal, how far its list is
//! scrolled), the view of a menu a host draws and `ui.state` answers, and the rows a host
//! lists the controls in ([`action_rows`]). The menus are the project's
//! (`gamecraft_project::menu`, `menus/<id>.json` over the engine's own), handed over by a
//! host with [`Session::set_menus`]. Their commands are `ui_cmds`'s (`ui.open` with a menu's
//! id, `ui.close`, `ui.state`) and `menu_cmds`'s; their operations are a host's (`ui.act`): a
//! rebind is `input.bind`, and the controls are the host's, not the document's.
//!
//! **The session has no pause.** The simulation runs on while a menu is open; a window that
//! has a pause of its own may use it meanwhile.

use crate::controls::{ActionMap, Binding, Listed, Owner, Source};
use crate::session::Session;
use gamecraft_project::menu::{ActionRow, Catalog, MixRow, ProfileRow, Values};
use serde_json::{Value, json};

/// Most rows a menu's list is scrolled past: one less than the longest list a host may
/// have; the list itself says how many it has.
pub const MAX_SCROLL_ROWS: u32 = 512;

/// Most menus `back` can return through: the stack of the menus each one replaced.
pub const MAX_MENU_STACK: usize = 4;

/// The key an engine action's label goes by in the language files: `action.<id>`
/// (`action.jump`).
pub const ACTION_KEY_PREFIX: &str = "action.";

/// The open menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct OpenMenu {
    /// The menu's id.
    pub(crate) id: String,
    /// The id of its screen shown.
    pub(crate) screen: String,
    /// The action whose key is being pressed, while a rebind is under way.
    pub(crate) rebinding: Option<String>,
    /// Why the last change was refused, until one goes through.
    pub(crate) refusal: Option<String>,
    /// How far the bindings list is scrolled down, in rows.
    pub(crate) scroll: u32,
    /// Quit was asked and not yet taken ([`Session::take_quit`]).
    pub(crate) quit: bool,
}

impl Session {
    /// Whether a menu is open (`ui.open` with its id). The session has no pause: the
    /// simulation runs on.
    pub fn menu_open(&self) -> bool {
        self.ui.menu.is_some()
    }

    /// The open menu's id and its screen's; `None` when no menu is open.
    pub fn open_menu(&self) -> Option<(&str, &str)> {
        self.ui
            .menu
            .as_ref()
            .map(|m| (m.id.as_str(), m.screen.as_str()))
    }

    /// Hands over the menus of the open project (`gamecraft_project::Project::menu_catalog`):
    /// the engine's own under the packs'. Until then the engine's own are open.
    pub fn set_menus(&mut self, catalog: Catalog) {
        self.menus = catalog;
    }

    /// The menus a `ui.open` may open.
    pub fn menus(&self) -> &Catalog {
        &self.menus
    }

    /// Opens the menu `menu` at the screen `screen` (its first when `None`): what `ui.open`
    /// does. The inventory screen closes: one screen at a time. The menu it replaces stays
    /// on the stack `back` returns through, unless it is the same screen. The error names
    /// the parameter and the nearest valid values.
    pub fn ui_open_menu(&mut self, menu: &str, screen: Option<&str>) -> Result<(), String> {
        self.show_menu(menu, screen, true)
    }

    /// [`Self::ui_open_menu`] without pushing the menu it replaces on the stack.
    fn show_menu(&mut self, menu: &str, screen: Option<&str>, push: bool) -> Result<(), String> {
        let Some(entry) = self.menus.get(menu) else {
            return Err(format!(
                "`menu` is {:?}; the menus are {}",
                crate::spec::excerpt(menu),
                self.menus.ids().join(", ")
            ));
        };
        let Some(screen) = entry.menu.screen(screen) else {
            return Err(format!(
                "`screen` is {:?}; the screens of the menu {} are {}",
                crate::spec::excerpt(screen.unwrap_or_default()),
                menu,
                entry.menu.screen_ids().join(", ")
            ));
        };
        let shown = screen.id.clone();
        if push
            && let Some(now) = &self.ui.menu
            && (now.id != menu || now.screen != screen.id)
            && self.ui.menu_stack.len() < MAX_MENU_STACK
        {
            self.ui
                .menu_stack
                .push((now.id.clone(), now.screen.clone()));
        }
        self.ui_close_inventory();
        self.ui.closed = None;
        self.ui.menu = Some(OpenMenu {
            id: menu.to_string(),
            screen: shown,
            ..OpenMenu::default()
        });
        Ok(())
    }

    /// Back to the menu this one was opened from, at the screen it showed; closes it when
    /// there was none (`ui.act` with `back`).
    pub fn menu_back(&mut self) {
        while let Some((menu, screen)) = self.ui.menu_stack.pop() {
            if self.show_menu(&menu, Some(&screen), false).is_ok() {
                return;
            }
        }
        self.ui_close();
    }

    /// The action whose key the menu waits for; `None` when no rebind is under way.
    pub fn menu_rebinding(&self) -> Option<&str> {
        self.ui.menu.as_ref()?.rebinding.as_deref()
    }

    /// Arms the rebind of `action`: the next key pressed is bound to it. `None` calls a
    /// rebind off.
    pub fn menu_arm(&mut self, action: Option<String>) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.rebinding = action;
        }
    }

    /// What the menu says of the last change that was refused, until one goes through.
    pub fn menu_refusal(&mut self, message: Option<String>) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.refusal = message;
        }
    }

    /// Scrolls the bindings list `by` rows down (negative: up), kept to the `rows` it has.
    pub fn menu_scroll(&mut self, by: i64, rows: usize) {
        let most = (rows.min(MAX_SCROLL_ROWS as usize) as u32).saturating_sub(1);
        if let Some(menu) = self.ui.menu.as_mut() {
            let to = i64::from(menu.scroll)
                .saturating_add(by)
                .clamp(0, i64::from(most));
            menu.scroll = u32::try_from(to).unwrap_or(0);
        }
    }

    /// What the open menu remembers: the action whose key is being pressed, the last refusal
    /// and how far its list is scrolled (all at rest when it is closed).
    pub fn menu_memory(&self) -> (Option<String>, Option<String>, u32) {
        self.ui.menu.as_ref().map_or((None, None, 0), |m| {
            (m.rebinding.clone(), m.refusal.clone(), m.scroll)
        })
    }

    /// Asks the game to quit (`ui.act` with `quit`): a window closes at its next frame.
    pub fn menu_ask_quit(&mut self) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.quit = true;
        }
    }

    /// Takes the request to quit the game (`ui.act` with `quit`): `true` once for each.
    pub fn take_quit(&mut self) -> bool {
        self.ui
            .menu
            .as_mut()
            .is_some_and(|m| std::mem::take(&mut m.quit))
    }

    /// The HUD profiles a menu lists (the ones the world allows), their names in the
    /// language in use, the one in use and the default.
    pub fn menu_profiles(&self) -> (Vec<ProfileRow>, String, Option<String>) {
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

    /// What the menus are worked out from: the profiles, the settings, the mixer, the
    /// engine's words for the menus and what the open menu remembers.
    pub fn menu_values(&self) -> Values {
        let (profiles, current, default) = self.menu_profiles();
        let mixer: Vec<MixRow> = self
            .menu_mixer()
            .into_iter()
            .map(|(bus, label, volume)| MixRow {
                bus: bus.to_string(),
                label,
                volume,
            })
            .collect();
        let (rebinding, refusal, scroll) = self.menu_memory();
        Values {
            profiles,
            current,
            default,
            settings: self.settings_view(),
            mixer,
            volumes: self.mixer.borrow().player_volumes(),
            words: self.menu_texts(),
            rebinding,
            refusal,
            scroll,
            quit: self.ui.menu.as_ref().is_some_and(|m| m.quit),
        }
    }

    /// What the open menu's screen shows; `None` when no menu is open. The controls' rows
    /// are a host's, which owns them: `None` leaves `actions` null.
    pub fn menu_view(
        &self,
        actions: Option<&[ActionRow]>,
    ) -> Option<gamecraft_project::menu::MenuView> {
        let (menu, screen) = self.open_menu()?;
        self.menu_view_of(menu, Some(screen), actions).ok()
    }

    /// What the screen `screen` of the menu `menu` shows (its first when `None`), open or
    /// not: with what the open menu remembers when it is that screen, else at rest. The
    /// error names the menu or the screen and the nearest valid values.
    pub fn menu_view_of(
        &self,
        menu: &str,
        screen: Option<&str>,
        actions: Option<&[ActionRow]>,
    ) -> Result<gamecraft_project::menu::MenuView, String> {
        let Some(entry) = self.menus.get(menu) else {
            return Err(format!(
                "`menu` is {:?}; the menus are {}",
                crate::spec::excerpt(menu),
                self.menus.ids().join(", ")
            ));
        };
        let Some(screen) = entry.menu.screen(screen) else {
            return Err(format!(
                "`screen` is {:?}; the screens of the menu {} are {}",
                crate::spec::excerpt(screen.unwrap_or_default()),
                menu,
                entry.menu.screen_ids().join(", ")
            ));
        };
        let mut values = self.menu_values();
        if !self
            .ui
            .menu
            .as_ref()
            .is_some_and(|m| m.id == menu && m.screen == screen.id)
        {
            values.rebinding = None;
            values.refusal = None;
            values.scroll = 0;
            values.quit = false;
        }
        let texts = self.texts();
        let mut view = entry.menu.view(screen, &values, actions, &texts);
        view.texts = values.words.clone();
        Ok(view)
    }

    /// `ui.state`'s answer for the open menu: its view, and `open` false when none is.
    pub fn menu_json(&self, actions: Option<&[ActionRow]>) -> Value {
        let Some(view) = self.menu_view(actions) else {
            return json!({"open": false});
        };
        let mut out = match serde_json::to_value(&view) {
            Ok(value @ Value::Object(_)) => value,
            // The view is plain data: this arm is not reached.
            _ => Value::Object(Default::default()),
        };
        if let Value::Object(map) = &mut out {
            map.insert("open".into(), json!(true));
        }
        out
    }

    /// The controls' rows for a menu, the engine's actions named by their key in the
    /// language in use and a pack's by their label.
    pub fn menu_rows(&self, map: &ActionMap) -> Vec<ActionRow> {
        action_rows(map, &|key, _| self.locale_text(key, &[]).0)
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

/// Every listed action as a menu shows it: by group, then name, each of its bindings once.
/// An engine action's label is its key's text (`action.jump`) as `label_of` gives it, with
/// the label of `ACTIONS` when the key is missing; a pack's action keeps its own label.
pub fn action_rows(map: &ActionMap, label_of: &dyn Fn(&str, &str) -> String) -> Vec<ActionRow> {
    map.listed()
        .iter()
        .map(
            |Listed {
                 action, bindings, ..
             }| {
                let label_key = (action.owner == Owner::Engine)
                    .then(|| format!("{ACTION_KEY_PREFIX}{}", action.id));
                let label = match &label_key {
                    Some(key) => label_of(key, &action.label),
                    None => action.label.to_string(),
                };
                ActionRow {
                    id: action.id.to_string(),
                    label,
                    label_key,
                    group: action.group_name.to_string(),
                    keys: keys_of(bindings),
                }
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
        let rows = action_rows(&map, &|_, label| label.to_string());
        let fire = rows.iter().find(|r| r.id == "fire").unwrap();
        assert_eq!(fire.label, "Fire");
        assert_eq!(fire.label_key.as_deref(), Some("action.fire"));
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

    #[test]
    fn an_engine_action_is_named_by_its_key_and_a_pack_s_by_its_label() {
        let mut map = ActionMap::defaults();
        let mut pack = crate::controls::Layer::default();
        pack.declare(
            crate::controls::Decl {
                name: "pack_action".into(),
                label: "Pack action".into(),
                group: "other".into(),
                kind: crate::controls::Kind::Button,
            },
            Vec::new(),
        );
        map.set_pack(pack);
        let rows = action_rows(&map, &|key, label| {
            assert!(key.starts_with(ACTION_KEY_PREFIX), "{key}");
            format!("<{key}> {label}")
        });
        let jump = rows.iter().find(|r| r.id == "jump").unwrap();
        assert_eq!(jump.label, "<action.jump> Jump");
        assert_eq!(jump.label_key.as_deref(), Some("action.jump"));
        let pack = rows.iter().find(|r| r.id == "pack_action").unwrap();
        assert_eq!(pack.label, "Pack action", "a pack's own label");
        assert_eq!(pack.label_key, None);
    }
}
