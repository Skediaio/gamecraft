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
//! has a pause of its own may use it meanwhile, and does so for a menu whose file says
//! `pause` ([`Session::menu_pauses`]): a game's own start, pause and game-over screens.
//! A menu whose file says `opens` shows itself while its condition over the world's variables
//! holds ([`Session::sync_menus`]): a game-over screen a pack's script brings up.

use crate::controls::{ActionMap, Binding, Listed, Owner, Source};
use crate::session::Session;
use gamecraft_project::menu::{ActionRow, Catalog, Kind, MixRow, ProfileRow, SaveRow, Values};
use gamecraft_world::{CameraLook, Condition, WorldCamera};
use serde_json::{Value, json};
use std::collections::BTreeMap;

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
    /// Restart was asked and not yet taken ([`Session::take_restart`]).
    pub(crate) restart: bool,
    /// What was set or typed into the text fields of the screen shown, by item id
    /// ([`Session::menu_type`]; 2026-12-20): the session's, never the world's, the state hash
    /// or the journal, and gone when the menu closes or shows another screen.
    pub(crate) fields: BTreeMap<String, String>,
    /// The text field the window's keys go to, while one is focused ([`Session::menu_focus`]).
    pub(crate) focus: Option<String>,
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
        // Another file may have other fields: what was typed into theirs is not kept.
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.fields.clear();
            menu.focus = None;
        }
        self.menus = catalog;
    }

    /// Hands over the saved games of the host's slots, newest first, for the `saves` items of
    /// its menus (the host lists them where it keeps a game's saves,
    /// `gamecraft_automation::Host::menu_view`; `sim.saves` answers the same). A host hands
    /// them over again whenever they may have changed.
    pub fn set_menu_saves(&mut self, saves: Vec<SaveRow>) {
        self.ui.menu_saves = saves;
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

    /// Scrolls the menu `by` rows down (negative: up): the bindings list, and what else of
    /// the menu does not fit (a column's blocks; `gamecraft_render::menu`), kept to the `rows`
    /// it may have at most (a host passes the longest list it keeps).
    /// The menu's scroll as it is: 0 while no menu is open. One counter serves the bindings
    /// list and the columns that move by blocks ([`Self::menu_scroll`]).
    pub fn menu_scroll_pos(&self) -> u32 {
        self.ui.menu.as_ref().map_or(0, |menu| menu.scroll)
    }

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

    /// Asks the game to play again from the document (`ui.act` with `restart`): a window
    /// restarts the simulation at its next frame, as its own restart does; a host that no
    /// window draws restarts it at once ([`Self::take_restart`]).
    pub fn menu_ask_restart(&mut self) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.restart = true;
        }
    }

    /// Takes the request to restart the game (`ui.act` with `restart`): `true` once for each.
    pub fn take_restart(&mut self) -> bool {
        self.ui
            .menu
            .as_mut()
            .is_some_and(|m| std::mem::take(&mut m.restart))
    }

    /// The text fields of the open menu's screen: each item's id with the most characters it
    /// takes (`max_chars`), in a column or in the foot, as `ui.state` lists them; `None` when
    /// no menu is open. A window caps what it types with it before it sends `type`.
    pub fn menu_fields(&self) -> Option<Vec<(&str, usize)>> {
        let (menu, screen) = self.open_menu()?;
        let entry = self.menus.get(menu)?;
        let screen = entry.menu.screen(Some(screen))?;
        Some(
            screen
                .columns
                .iter()
                .flat_map(|c| c.items.iter())
                .chain(screen.foot.items.iter())
                .filter_map(|item| match &item.kind {
                    Kind::Field { max_chars, .. } => Some((item.id.as_str(), *max_chars)),
                    _ => None,
                })
                .collect(),
        )
    }

    /// The sentence that names the text fields of the open menu's screen, for an error.
    fn fields_sentence(&self) -> String {
        let fields: Vec<&str> = self
            .menu_fields()
            .unwrap_or_default()
            .iter()
            .map(|(id, _)| *id)
            .collect();
        if fields.is_empty() {
            "the screen has no text field".to_string()
        } else {
            format!("the text fields of the screen are {}", fields.join(", "))
        }
    }

    /// Sets the text of the text field `field` of the open menu's screen to `value`, the whole
    /// of it: what `ui.act` with `type` does, as the window sends it for each character typed
    /// and an agent for a field ([`gamecraft_project::menu::MenuOp::Type`]). A control character
    /// and a value past the field's `max_chars` are refused; the error names the parameter and
    /// the field. Nothing is sent and nothing is written to the world: the value is the
    /// session's, and a `command` button reads it (`{"bind": "field.<item>"}`).
    pub fn menu_type(&mut self, item: &str, value: &str) -> Result<(), String> {
        let fields = self
            .menu_fields()
            .ok_or_else(|| "`ui.act` with `type`: no menu is open".to_string())?;
        let (_, max_chars) = *fields.iter().find(|(id, _)| *id == item).ok_or_else(|| {
            format!(
                "`field` is {}; {}",
                crate::spec::excerpt(item),
                self.fields_sentence()
            )
        })?;
        if let Some(c) = value.chars().find(|c| c.is_control()) {
            return Err(format!(
                "`value` has a control character (U+{:04X}); a text field takes text in one line",
                c as u32
            ));
        }
        let chars = value.chars().count();
        if chars > max_chars {
            return Err(format!(
                "`value` is {chars} characters; the text field {item:?} takes at most {max_chars}"
            ));
        }
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.fields.insert(item.to_string(), value.to_string());
        }
        Ok(())
    }

    /// Types into the text field `field` of the open menu's screen: the window's keys go to it
    /// until [`Self::menu_unfocus`]. What `ui.act` with `focus` does, as a click on its row;
    /// the error names the item and the fields there are.
    pub fn menu_focus(&mut self, item: &str) -> Result<(), String> {
        let known = self
            .menu_fields()
            .ok_or_else(|| "`ui.act` with `focus`: no menu is open".to_string())?
            .iter()
            .any(|(id, _)| *id == item);
        if !known {
            return Err(format!(
                "`field` is {}; {}",
                crate::spec::excerpt(item),
                self.fields_sentence()
            ));
        }
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.focus = Some(item.to_string());
        }
        Ok(())
    }

    /// Leaves the text field: the window's keys go to the game again (`ui.act` with `focus`
    /// and no item: Enter or Escape). Every other operation on the menu does the same.
    pub fn menu_unfocus(&mut self) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.focus = None;
        }
    }

    /// The text field the window's keys go to, while one is focused: its item id; `None`
    /// when no menu is open or none is.
    pub fn menu_focus_item(&self) -> Option<&str> {
        self.ui.menu.as_ref()?.focus.as_deref()
    }

    /// The text of the text field `item` of the open menu's screen: what was set or typed
    /// ([`Self::menu_type`]), else its default from the file; `None` when no menu is open or
    /// the screen has no such field. What a `command` button's `{"bind": "field.<item>"}`
    /// reads.
    pub fn menu_field_value(&self, item: &str) -> Option<String> {
        let open = self.ui.menu.as_ref()?;
        if let Some(value) = open.fields.get(item) {
            return Some(value.clone());
        }
        let entry = self.menus.get(&open.id)?;
        let screen = entry.menu.screen(Some(&open.screen))?;
        screen
            .columns
            .iter()
            .flat_map(|c| c.items.iter())
            .chain(screen.foot.items.iter())
            .find_map(|item_of| match &item_of.kind {
                Kind::Field { value, .. } if item_of.id == item => Some(value.clone()),
                _ => None,
            })
    }

    /// Whether the open menu makes the game wait: its file says `pause`, and a window that
    /// steps the simulation itself holds its ticks until the menu closes. The session has no
    /// pause of its own: a host that is asked for a tick gets one.
    pub fn menu_pauses(&self) -> bool {
        self.ui
            .menu
            .as_ref()
            .and_then(|m| self.menus.get(&m.id))
            .is_some_and(|e| e.menu.pause)
    }

    /// Whether `condition`, as a trigger reads it, holds for the world now (a comparison or
    /// an objective from the document, an expression against the running world). The error is
    /// the sentence of `what`. A menu's `opens` is read through this.
    pub fn condition_holds(&self, what: &str, condition: &Condition) -> Result<bool, String> {
        crate::expr::holds(
            self,
            self.current_world(),
            &mut None,
            what,
            condition,
            None,
            None,
        )
    }

    /// Brings the menus a condition opens ([`Catalog::opening`]) in line with the world: the
    /// first whose condition holds is opened when no menu is open, and the open menu is
    /// closed when its condition no longer holds (a start screen the game left, a game-over
    /// screen played away from). A condition that fails to read holds nothing. Whether a
    /// menu opened or closed: a host calls it each time the world may have changed, before
    /// it steps or draws.
    pub fn sync_menus(&mut self) -> bool {
        let mut changed = false;
        if let Some(menu) = self.ui.menu.clone() {
            let opens = self
                .menus
                .get(&menu.id)
                .and_then(|e| e.menu.opens.as_ref())
                .cloned();
            if let Some(opens) = opens {
                let what = format!("the {} menu's `opens`", menu.id);
                if !self.condition_holds(&what, &opens).unwrap_or(false) {
                    self.ui_close();
                    changed = true;
                }
            }
        }
        if self.ui.menu.is_none() {
            let open = self
                .menus
                .opening()
                .find(|menu| {
                    let what = format!("the {} menu's `opens`", menu.id);
                    menu.opens
                        .as_ref()
                        .is_some_and(|opens| self.condition_holds(&what, opens).unwrap_or(false))
                })
                .map(|menu| menu.id.clone());
            if let Some(id) = open
                && self.show_menu(&id, None, false).is_ok()
            {
                changed = true;
            }
        }
        changed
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
            records: self.records.values().clone(),
            words: self.menu_texts(),
            rebinding,
            refusal,
            scroll,
            quit: self.ui.menu.as_ref().is_some_and(|m| m.quit),
            restart: self.ui.menu.as_ref().is_some_and(|m| m.restart),
            vars: self
                .current_world()
                .vars
                .iter()
                .map(|(name, value)| (name.clone(), value.to_json()))
                .collect(),
            saves: self.ui.menu_saves.clone(),
            fields: self
                .ui
                .menu
                .as_ref()
                .map(|m| m.fields.clone())
                .unwrap_or_default(),
            focus: self.ui.menu.as_ref().and_then(|m| m.focus.clone()),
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
            values.fields.clear();
            values.focus = None;
        }
        let texts = self.texts();
        // An item's `when` reads the world as a menu's `opens` does; one that does not hold
        // is not shown (a result's line for a win, or for a draw).
        let holds = |condition: &gamecraft_world::Condition| {
            let what = format!("the {} menu's item's `when`", entry.menu.id);
            self.condition_holds(&what, condition).unwrap_or(false)
        };
        let mut view = entry
            .menu
            .view_when(screen, &values, actions, &texts, &holds);
        view.texts = values.words.clone();
        view.pause = entry.menu.pause;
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
    /// language in use and a pack's by their label, less the look the camera of the world
    /// does not take (`docs/design/camera.md`, *Look*): a game's list is what the game uses
    /// (`docs/decisions.md`, 2026-12-05), and since 2026-12-06 the camera says whether the
    /// look is used, where a pack used to unbind it. `look_x` and `free_look` are left out
    /// when the camera takes no heading, `look_y` when it takes no tilt.
    pub fn menu_rows(&self, map: &ActionMap) -> Vec<ActionRow> {
        let look = self
            .current_world()
            .view
            .camera
            .as_ref()
            .map_or(CameraLook::Free, WorldCamera::look);
        let mut rows = action_rows(map, &|key, _| self.locale_text(key, &[]).0);
        if look != CameraLook::Free {
            rows.retain(|row| match row.id.as_str() {
                "look_x" | "free_look" => look.takes_yaw(),
                "look_y" => look.takes_pitch(),
                _ => true,
            });
        }
        rows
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
