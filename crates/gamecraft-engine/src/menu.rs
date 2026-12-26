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

use crate::controls::{self, ActionMap, Binding, Input, InputKind, Listed, Owner, Source, Trigger};
use crate::session::Session;
use gamecraft_project::locale::Translate;
use gamecraft_project::menu::{
    ActionRow, AxisNames, Catalog, ClashAsk, KeyClash, Kind, MenuCommand, MixRow, Notice, Outcome,
    ProfileRow, SaveRow, TabTo, Target, Values,
};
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
    /// Restart was asked and not yet taken ([`Session::take_restart`]), with the commands to
    /// run on the new world.
    pub(crate) restart: Option<Vec<MenuCommand>>,
    /// What was set or typed into the text fields of the screen shown, by item id
    /// ([`Session::menu_type`]; 2026-12-20): the session's, never the world's, the state hash
    /// or the journal, and gone when the menu closes or shows another screen.
    pub(crate) fields: BTreeMap<String, String>,
    /// The text field the window's keys go to, while one is focused ([`Session::menu_focus`]).
    pub(crate) focus: Option<String>,
    /// The row the keys or the pad have selected (2026-12-22).
    pub(crate) selected: Option<Target>,
    /// The keys or the pad moved the selection last, not the scroll
    /// ([`Session::menu_follow`]).
    pub(crate) follow: bool,
    /// The row under the pointer, as the window last said.
    pub(crate) hover: Option<Target>,
    /// The row a person is on: the last one selected or under the pointer, whichever came
    /// last. Its help is the one shown.
    pub(crate) attention: Option<Target>,
    /// The row whose operation waits to run, with that operation (`ui.act` with `defer`).
    pub(crate) busy: Option<(Target, Value)>,
    /// The row whose confirm dialog is open, with the operation its yes runs.
    pub(crate) confirm: Option<(Target, Value)>,
    /// The key that dialog asks about, when it is one another action has (2026-12-24).
    pub(crate) clash: Option<ClashAsk>,
    /// What came of the last press of a row.
    pub(crate) result: Option<Outcome>,
}

/// Most sound cues kept for a window to take: older ones are dropped.
pub const MAX_MENU_CUES: usize = 16;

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
        // The open menu may have another file, or none: at a screen it still has, else at its
        // first; a menu that is gone closes.
        if let Some(open) = self.ui.menu.as_mut() {
            match self.menus.get(&open.id).map(|entry| &entry.menu) {
                Some(menu) if menu.screen(Some(&open.screen)).is_some() => {}
                Some(menu) if menu.screen(None).is_some() => {
                    let first = menu.screen(None).map(|s| s.id.clone()).unwrap_or_default();
                    *open = OpenMenu {
                        id: open.id.clone(),
                        screen: first,
                        ..OpenMenu::default()
                    };
                }
                _ => self.ui.menu = None,
            }
        }
    }

    /// Every image the menus draw, open or not, each once
    /// ([`gamecraft_project::menu::Catalog::images`]): what a host hands its renderer.
    pub fn menu_images(&self) -> Vec<String> {
        self.menus.images().into_keys().collect()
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
                "`menu` is {:?}; {}",
                crate::spec::excerpt(menu),
                self.menus.missing(menu)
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
        let menus = &entry.menu;
        if push
            && let Some(now) = &self.ui.menu
            && (now.id != menu || now.screen != screen.id)
            // From tab to tab is no step of `back`, whoever asks for it.
            && !(now.id == menu && menus.is_tab(&now.screen) && menus.is_tab(&screen.id))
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

    /// The place of the open menu's stack `back` returns to: the last menu replaced; from a
    /// tab, the last of another menu, for the tabs are left as one (2026-12-23).
    fn back_at(&self) -> Option<usize> {
        let on_a_tab = self.open_tab().is_some();
        let open = self.ui.menu.as_ref().map(|m| m.id.as_str());
        self.ui
            .menu_stack
            .iter()
            .rposition(|(menu, _)| !on_a_tab || Some(menu.as_str()) != open)
    }

    /// The open menu's file and the place of the open screen among its tabs; `None` when no
    /// menu is open or its screen is no tab.
    fn open_tab(&self) -> Option<(std::sync::Arc<gamecraft_project::menu::Menu>, usize)> {
        let open = self.ui.menu.as_ref()?;
        let menu = self.menus.get(&open.id)?.menu.clone();
        let at = menu
            .tab_screens()
            .iter()
            .position(|s| s.id == open.screen)?;
        Some((menu, at))
    }

    /// Whether the menu `id` is open, or among those the open one was opened from (where
    /// `back` returns).
    pub fn menu_open_or_behind(&self, id: &str) -> bool {
        self.ui
            .menu
            .as_ref()
            .is_some_and(|open| open.id == id || self.ui.menu_stack.iter().any(|(m, _)| m == id))
    }

    /// Whether the open screen is one of its menu's tabs.
    pub fn menu_on_tab(&self) -> bool {
        self.open_tab().is_some()
    }

    /// Opens another tab of the open menu (`ui.act` with `tab`): no step of `back`. The row
    /// the keys had selected gives way to none (a host selects the first of the new tab).
    /// The error names the tabs there are.
    pub fn menu_tab(&mut self, to: &TabTo) -> Result<(), String> {
        let Some((menu, at)) = self.open_tab() else {
            return Err(match self.open_menu() {
                Some((menu, screen)) => {
                    format!("the screen {screen} of the menu {menu} has no tabs")
                }
                None => "no menu is open: ui.open one first".to_string(),
            });
        };
        let tabs = menu.tab_screens();
        let n = tabs.len().max(1);
        let next = match to {
            TabTo::Next => tabs.get((at + 1) % n),
            TabTo::Prev => tabs.get((at + n - 1) % n),
            TabTo::Screen(id) => tabs.iter().find(|s| s.id == *id),
        };
        let Some(next) = next else {
            let ids: Vec<&str> = tabs.iter().map(|s| s.id.as_str()).collect();
            return Err(format!(
                "`screen` is not a tab of the menu {}; its tabs are {}",
                menu.id,
                ids.join(", ")
            ));
        };
        if tabs.get(at).is_some_and(|now| now.id == next.id) {
            return Ok(());
        }
        let (menu, screen) = (menu.id.clone(), next.id.clone());
        self.show_menu(&menu, Some(&screen), false)
    }

    /// Back to the menu this one was opened from, at the screen it showed; closes it when
    /// there was none (`ui.act` with `back`). From a tab it leaves the menu, whichever tabs
    /// were looked at.
    pub fn menu_back(&mut self) {
        match self.back_at() {
            Some(at) => self.ui.menu_stack.truncate(at + 1),
            None => self.ui.menu_stack.clear(),
        }
        while let Some((menu, screen)) = self.ui.menu_stack.pop() {
            if self.show_menu(&menu, Some(&screen), false).is_ok() {
                return;
            }
        }
        self.ui_close();
    }

    /// Whether `back` returns to a menu this one was opened from (else it closes the menu).
    pub fn menu_can_go_back(&self) -> bool {
        self.back_at().is_some()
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

    /// The menu's scroll as it is: 0 while no menu is open. One counter serves the bindings
    /// list and the columns that move by blocks ([`Self::menu_scroll`]).
    pub fn menu_scroll_pos(&self) -> u32 {
        self.ui.menu.as_ref().map_or(0, |menu| menu.scroll)
    }

    /// Scrolls the menu `by` rows down (negative: up): the bindings list, and what else of
    /// the menu does not fit (a column's blocks; `gamecraft_render::menu`), kept to the `rows`
    /// it may have at most (a host passes the longest list it keeps). The menu stays where it
    /// is scrolled to, whatever is selected.
    pub fn menu_scroll(&mut self, by: i64, rows: usize) {
        let most = (rows.min(MAX_SCROLL_ROWS as usize) as u32).saturating_sub(1);
        if let Some(menu) = self.ui.menu.as_mut() {
            let to = i64::from(menu.scroll)
                .saturating_add(by)
                .clamp(0, i64::from(most));
            menu.scroll = u32::try_from(to).unwrap_or(0);
            menu.follow = false;
        }
    }

    /// The keys or the pad moved the selection: the menu is laid out scrolled as far as shows
    /// the selected row, until it is scrolled by hand ([`Self::menu_scroll`]).
    pub fn menu_follow(&mut self) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.follow = true;
        }
    }

    /// The scroll the menu was laid out at to show the selected row, as a window that drew it
    /// says: the next step starts from there.
    pub fn menu_followed(&mut self, scroll: u32) {
        if let Some(menu) = self.ui.menu.as_mut().filter(|menu| menu.follow) {
            menu.scroll = scroll.min(MAX_SCROLL_ROWS);
        }
    }

    /// What the open menu remembers: the action whose key is being pressed, the last refusal
    /// and how far its list is scrolled (all at rest when it is closed).
    pub fn menu_memory(&self) -> (Option<String>, Option<String>, u32) {
        self.ui.menu.as_ref().map_or((None, None, 0), |m| {
            (m.rebinding.clone(), m.refusal.clone(), m.scroll)
        })
    }

    /// The row the keys or the pad have selected; `None` when none is or no menu is open.
    pub fn menu_selected(&self) -> Option<&Target> {
        self.ui.menu.as_ref()?.selected.as_ref()
    }

    /// Selects a row of the open menu (`None`: none), as the keys and the pad move it.
    pub fn menu_select(&mut self, target: Option<Target>) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.attention = target.clone().or_else(|| menu.hover.clone());
            menu.selected = target;
        }
    }

    /// The row under the pointer, as the window last said.
    pub fn menu_hovered(&self) -> Option<&Target> {
        self.ui.menu.as_ref()?.hover.as_ref()
    }

    /// The row under the pointer (`None`: none); whether it changed. A row newly under the
    /// pointer plays the menu's `hover` cue.
    pub fn menu_hover(&mut self, target: Option<Target>) -> bool {
        let Some(menu) = self.ui.menu.as_mut() else {
            return false;
        };
        if menu.hover == target {
            return false;
        }
        let cue = target.is_some();
        menu.attention = target.clone().or_else(|| menu.selected.clone());
        menu.hover = target;
        if cue {
            self.menu_cue("hover");
        }
        true
    }

    /// The row whose operation waits to run, and that operation; `None` when none waits.
    pub fn menu_busy(&self) -> Option<&(Target, Value)> {
        self.ui.menu.as_ref()?.busy.as_ref()
    }

    /// Makes `act` of the row `target` wait to run (drawn busy), or takes what waits
    /// (`None`); what waited.
    pub fn menu_set_busy(&mut self, busy: Option<(Target, Value)>) -> Option<(Target, Value)> {
        let menu = self.ui.menu.as_mut()?;
        std::mem::replace(&mut menu.busy, busy)
    }

    /// The row whose confirm dialog is open, and the operation its yes runs.
    pub fn menu_confirming(&self) -> Option<&(Target, Value)> {
        self.ui.menu.as_ref()?.confirm.as_ref()
    }

    /// Opens the confirm dialog of `target` with the operation its yes runs, or closes it
    /// (`None`); what was open.
    pub fn menu_set_confirm(
        &mut self,
        confirm: Option<(Target, Value)>,
    ) -> Option<(Target, Value)> {
        let menu = self.ui.menu.as_mut()?;
        menu.clash = None;
        std::mem::replace(&mut menu.confirm, confirm)
    }

    /// Asks what to do with a key other actions have too: the confirm dialog of the row
    /// `target`, whose yes runs `act`. The menu waits for no key meanwhile.
    pub fn menu_ask_clash(&mut self, target: Target, act: Value, ask: ClashAsk) {
        self.menu_set_confirm(Some((target, act)));
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.clash = Some(ask);
            menu.rebinding = None;
            menu.refusal = None;
        }
    }

    /// The key the open confirm dialog asks about, when it is one another action has.
    pub fn menu_clash(&self) -> Option<&ClashAsk> {
        self.ui.menu.as_ref()?.clash.as_ref()
    }

    /// What came of the last press of a row (`None`: nothing to say).
    pub fn menu_set_result(&mut self, result: Option<Outcome>) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.result = result;
        }
    }

    /// Shows a notice (a toast): numbered one past the last, kept until the next; it plays
    /// the `notice` cue.
    pub fn menu_notify(&mut self, text: String, ok: bool) {
        let seq = self.ui.menu_notice.as_ref().map_or(1, |n| n.seq + 1);
        self.ui.menu_notice = Some(Notice { text, ok, seq });
        self.menu_cue("notice");
    }

    /// The last notice.
    pub fn menu_notice(&self) -> Option<&Notice> {
        self.ui.menu_notice.as_ref()
    }

    /// An event of a menu that plays a sound (`click`, `hover`, `back`, `confirm`, `error`,
    /// `open`, `notice`): kept for the window to take, at most [`MAX_MENU_CUES`].
    pub fn menu_cue(&mut self, cue: &str) {
        if self.ui.menu_cues.len() >= MAX_MENU_CUES {
            self.ui.menu_cues.remove(0);
        }
        self.ui.menu_cues.push(cue.to_string());
    }

    /// The cues not taken yet, oldest first; they are taken.
    pub fn take_menu_cues(&mut self) -> Vec<String> {
        std::mem::take(&mut self.ui.menu_cues)
    }

    /// The cues not taken yet, as `ui.state` lists them.
    pub fn menu_cues(&self) -> &[String] {
        &self.ui.menu_cues
    }

    /// The style of the open menu's screen ([`Catalog::style_of`]); the engine's look when no
    /// menu is open.
    pub fn menu_style(&self) -> gamecraft_project::menu_style::Style {
        match self.open_menu() {
            Some((menu, screen)) => self.menus.style_of(menu, Some(screen)),
            None => Default::default(),
        }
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
    /// window draws restarts it at once ([`Self::take_restart`]). The commands of `then` are
    /// for the new world, before anything of it is shown.
    pub fn menu_ask_restart(&mut self, then: Vec<MenuCommand>) {
        if let Some(menu) = self.ui.menu.as_mut() {
            menu.restart = Some(then);
        }
    }

    /// Takes the request to restart the game (`ui.act` with `restart`), once for each: the
    /// commands to run on the new world, in their order.
    pub fn take_restart(&mut self) -> Option<Vec<MenuCommand>> {
        self.ui.menu.as_mut()?.restart.take()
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
            restart: self.ui.menu.as_ref().is_some_and(|m| m.restart.is_some()),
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
            selected: self.ui.menu.as_ref().and_then(|m| m.selected.clone()),
            follow: self.ui.menu.as_ref().is_some_and(|m| m.follow),
            hover: self.ui.menu.as_ref().and_then(|m| m.hover.clone()),
            attention: self.ui.menu.as_ref().and_then(|m| m.attention.clone()),
            file_problem: self.menus.shown_problem.clone(),
            busy: self
                .ui
                .menu
                .as_ref()
                .and_then(|m| m.busy.as_ref().map(|(t, _)| t.clone())),
            confirm: self
                .ui
                .menu
                .as_ref()
                .and_then(|m| m.confirm.as_ref().map(|(t, _)| t.clone())),
            clash: self.menu_clash().cloned(),
            result: self.ui.menu.as_ref().and_then(|m| m.result.clone()),
            notice: self.ui.menu_notice.clone(),
            style: Default::default(),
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
        self.menu_view_with(menu, screen, actions, &|_| {})
    }

    /// [`Self::menu_view_of`] with what the menu remembers changed by `adjust` before the view
    /// is worked out: a preview of a menu in a state (a row selected, one busy, a confirm
    /// open), as `view.render`'s `menu_state` draws it (2026-12-22).
    pub fn menu_view_with(
        &self,
        menu: &str,
        screen: Option<&str>,
        actions: Option<&[ActionRow]>,
        adjust: &dyn Fn(&mut Values),
    ) -> Result<gamecraft_project::menu::MenuView, String> {
        let Some(entry) = self.menus.get(menu) else {
            return Err(format!(
                "`menu` is {:?}; {}",
                crate::spec::excerpt(menu),
                self.menus.missing(menu)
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
        Ok(self.view_of_menu(&entry.menu, &self.menus, screen, actions, adjust))
    }

    /// What every screen of `menu` shows at rest, with the styles of `catalog`: a menu of the
    /// project or one a file is about to hold (`menu.check`).
    pub fn menu_views(
        &self,
        menu: &gamecraft_project::menu::Menu,
        catalog: &Catalog,
        actions: Option<&[ActionRow]>,
    ) -> Vec<gamecraft_project::menu::MenuView> {
        menu.screens
            .iter()
            .map(|screen| {
                self.view_of_menu(menu, catalog, screen, actions, &|values| {
                    values.scroll = 0;
                    values.follow = false;
                    values.refusal = None;
                    values.confirm = None;
                    values.clash = None;
                    values.file_problem = None;
                })
            })
            .collect()
    }

    fn view_of_menu(
        &self,
        menu: &gamecraft_project::menu::Menu,
        catalog: &Catalog,
        screen: &gamecraft_project::menu::Screen,
        actions: Option<&[ActionRow]>,
        adjust: &dyn Fn(&mut Values),
    ) -> gamecraft_project::menu::MenuView {
        let mut values = self.menu_values();
        if !self
            .ui
            .menu
            .as_ref()
            .is_some_and(|m| m.id == menu.id && m.screen == screen.id)
        {
            values.rebinding = None;
            values.refusal = None;
            values.scroll = 0;
            values.quit = false;
            values.fields.clear();
            values.focus = None;
            values.selected = None;
            values.follow = false;
            values.hover = None;
            values.attention = None;
            values.busy = None;
            values.confirm = None;
            values.clash = None;
            values.result = None;
        }
        values.style = catalog.style_of(&menu.id, Some(&screen.id));
        adjust(&mut values);
        let texts = self.texts();
        // An item's `when` reads the world as a menu's `opens` does; one that does not hold
        // is not shown (a result's line for a win, or for a draw).
        let holds = |condition: &gamecraft_world::Condition| {
            let what = format!("the {} menu's item's `when`", menu.id);
            self.condition_holds(&what, condition).unwrap_or(false)
        };
        let mut view = menu.view_when(screen, &values, actions, &texts, &holds);
        view.texts = values.words.clone();
        view.pause = menu.pause;
        view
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
            map.insert("cues".into(), json!(self.ui.menu_cues));
        }
        out
    }

    /// The controls' rows for a menu, the engine's actions named by their key in the
    /// language in use and a pack's by their label, less the look the camera of the world
    /// does not take (`docs/design/camera.md`, *Look*): a game's list is what the game uses
    /// (`docs/decisions.md`, 2026-12-05), and since 2026-12-06 the camera says whether the
    /// look is used, where a pack used to unbind it. `look_x` and `free_look` are left out
    /// when the camera takes no heading, `look_y` when it takes no tilt. The two actions of a
    /// menu's tabs are left out while no menu of the project has any (2026-12-23).
    pub fn menu_rows(&self, map: &ActionMap) -> Vec<ActionRow> {
        let look = self
            .current_world()
            .view
            .camera
            .as_ref()
            .map_or(CameraLook::Free, WorldCamera::look);
        let mut rows = action_rows(map, &|key, _| self.locale_text(key, &[]).0, &self.texts());
        // An action of a pack has its words in the pack's languages, when it gives them.
        for row in rows.iter_mut().filter(|row| row.label_key.is_none()) {
            let key = format!("{ACTION_KEY_PREFIX}{}", row.id);
            if let Some(label) = self.locale_text_if_any(&key) {
                row.label = label;
            }
        }
        // The keys of the tabs are listed by a game that has a menu with tabs.
        if !self.menus.has_tabs() {
            rows.retain(|row| !crate::controls::is_menu_action(&row.id));
        }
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
/// `texts` has the words of the keys, as a menu shows them ([`shown_key`]).
pub fn action_rows(
    map: &ActionMap,
    label_of: &dyn Fn(&str, &str) -> String,
    texts: &dyn Translate,
) -> Vec<ActionRow> {
    let clashes = map.clashes();
    map.listed()
        .iter()
        .map(
            |Listed {
                 action,
                 bindings,
                 gave_way,
                 ..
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
                    keys: each_once(bindings.iter().map(|(b, _)| key_text(b))),
                    names: each_once(bindings.iter().map(|(b, _)| shown_key(b, texts))),
                    clashes: bindings
                        .iter()
                        .filter_map(|(b, _)| {
                            let at = (action.id.to_string(), b.input, b.modifiers);
                            Some(KeyClash {
                                key: shown_key(b, texts),
                                with: clashes.get(&at)?.clone(),
                            })
                        })
                        .collect(),
                    gave_way: gave_way
                        .iter()
                        .map(|gone| KeyClash {
                            key: shown_key(&gone.binding, texts),
                            with: gone.to.clone(),
                        })
                        .collect(),
                    axis: (action.kind == controls::Kind::Axis)
                        .then(|| axis_names(bindings, texts)),
                }
            },
        )
        .collect()
}

/// The texts, each once, in their order.
fn each_once(texts: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for text in texts {
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out
}

/// The name of an input as a person reads it on the device, in the language of `texts`
/// (`key.ShiftLeft`: Left Shift): a letter, a digit and a function key as they are, and one
/// the language has no word for by its own name in words (`KanaMode`: Kana mode).
fn input_name(input: Input, texts: &dyn Translate) -> String {
    let label = input.label();
    let name = input.name();
    let is_function = name
        .strip_prefix('F')
        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
    if label.chars().count() == 1 || is_function {
        return label;
    }
    let key = format!("key.{name}");
    let text = texts.text(&key, &[]);
    if text != key {
        return text;
    }
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && (c.is_uppercase() || c.is_ascii_digit()) {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A binding as a menu shows it: its modifiers and its input by name (`Ctrl + F`), and what a
/// press is when it is not a plain one, in words (`tap C`, `hold C`).
pub fn shown_key(binding: &Binding, texts: &dyn Translate) -> String {
    let mut parts: Vec<String> = binding
        .modifiers
        .names()
        .into_iter()
        .map(|name| texts.text(&format!("key.modifier.{name}"), &[]))
        .collect();
    parts.push(input_name(binding.input, texts));
    let key = parts.join(" + ");
    let words = match binding.trigger {
        Trigger::Tap | Trigger::Click => "key.tap",
        Trigger::Hold | Trigger::LongPress => "key.hold",
        Trigger::DoubleTap => "key.twice",
        Trigger::Press | Trigger::Release | Trigger::Toggle => return key,
    };
    texts.text(words, &[("key", json!(key))])
}

/// An axis's keys by the side they push to, and what is the whole axis (a stick, the mouse).
fn axis_names(bindings: &[(Binding, Source)], texts: &dyn Translate) -> AxisNames {
    let of = |keep: &dyn Fn(&Binding) -> bool| {
        each_once(
            bindings
                .iter()
                .map(|(b, _)| b)
                .filter(|b| keep(b))
                .map(|b| shown_key(b, texts)),
        )
    };
    let is_whole = |b: &Binding| matches!(b.input.kind(), InputKind::Stick | InputKind::Motion);
    AxisNames {
        plus: of(&|b| !is_whole(b) && b.scale >= 0.0),
        minus: of(&|b| !is_whole(b) && b.scale < 0.0),
        whole: of(&is_whole),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
    use super::*;

    fn english() -> gamecraft_project::CatalogTexts {
        gamecraft_project::CatalogTexts {
            catalog: gamecraft_project::Catalog::engine(),
            lang: "en".into(),
        }
    }

    /// A key has the name a person reads on it, by language; the way of a press is in words;
    /// an axis says which keys push which way.
    #[test]
    fn keys_have_names_a_person_reads() {
        let map = ActionMap::defaults();
        let rows = |lang: &str| {
            let texts = gamecraft_project::CatalogTexts {
                lang: lang.into(),
                ..english()
            };
            action_rows(&map, &|_, label| label.to_string(), &texts)
        };
        let english = rows("en");
        let of = |rows: &[ActionRow], id: &str| rows.iter().find(|r| r.id == id).cloned().unwrap();
        let forward = of(&english, "move_forward").axis.unwrap();
        assert_eq!(forward.plus.first().map(String::as_str), Some("W"));
        assert_eq!(forward.minus.first().map(String::as_str), Some("S"));
        assert_eq!(forward.whole, ["Left stick"]);
        assert_eq!(of(&english, "jump").axis, None);
        assert!(of(&english, "jump").names.contains(&"Space".to_string()));
        assert!(
            of(&rows("nl-BE"), "jump")
                .names
                .contains(&"Spatie".to_string())
        );
        // The two catalogs name every input the engine has.
        for lang in ["en", "nl-BE"] {
            let texts = gamecraft_project::CatalogTexts {
                lang: lang.into(),
                ..self::english()
            };
            for input in Input::ALL {
                let name = input_name(*input, &texts);
                assert!(
                    !name.is_empty() && !name.contains("key.") && !name.contains("Pad D"),
                    "{lang} {}: {name}",
                    input.name()
                );
            }
        }
    }

    #[test]
    fn the_rows_come_by_group_and_name_with_each_binding_once() {
        let mut map = ActionMap::defaults();
        map.bind("fire", Binding::press(crate::controls::Input::KeyG), false)
            .unwrap();
        let rows = action_rows(&map, &|_, label| label.to_string(), &english());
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
        let rows = action_rows(
            &map,
            &|key, label| {
                assert!(key.starts_with(ACTION_KEY_PREFIX), "{key}");
                format!("<{key}> {label}")
            },
            &english(),
        );
        let jump = rows.iter().find(|r| r.id == "jump").unwrap();
        assert_eq!(jump.label, "<action.jump> Jump");
        assert_eq!(jump.label_key.as_deref(), Some("action.jump"));
        let pack = rows.iter().find(|r| r.id == "pack_action").unwrap();
        assert_eq!(pack.label, "Pack action", "a pack's own label");
        assert_eq!(pack.label_key, None);
    }
}
