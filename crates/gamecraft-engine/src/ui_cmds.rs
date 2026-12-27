//! The window's screens, on the engine's side (`docs/design/ui.md`): the inventory screen that
//! is open, for whom and with what as its other pane, the pack's layout of it, what it shows
//! ([`ScreenView`], worked out from the world), and the operations a person makes on it
//! ([`ScreenOp`]), with the commands `ui.open`, `ui.close`, `ui.state` and `ui.act`.
//!
//! The menus ([`crate::menu`]) share these commands: `ui.open` opens one by its id (the
//! pause menu also as `screen: "pause"`, as before), `ui.close` closes it, `ui.state` says
//! what it shows, and its operations (`ui.act`) are a host's, since a rebind is `input.bind`
//! and the controls are the host's.
//!
//! **The screen has no door of its own into the world.** Every operation becomes the
//! `inventory.move`, `inventory.pickup` or `inventory.drop` with `who` = the player that an
//! agent would send, run as if sent from outside ([`Session::run_as_sent`]): the journal holds
//! the same entries, entry for entry, and the state hash moves as it would.
//!
//! **The screen is the window's, not the world's.** Whether it is open, its last refusal and
//! the progress it shows live in the session beside the HUD's choice of profile; nothing of it
//! is in the world, the state hash or the journal, and the simulation runs on while it is open
//! (the window sends the player's movement as zero and no fire meanwhile). After every tick the
//! screen closes when the player is down or gone, or when the other container went out of the
//! player's reach, was removed or stopped being lootable to it.
//!
//! **A pane's scroll is kept to its own list** (2026-12-08): to the rows a picture draws (a
//! slot the layout draws in a box is not in the list) and to the rows the pane shows at once,
//! one rule for `ui.act`, the window's wheel and the picture
//! ([`gamecraft_project::inventory_ui::scroll_max`]). The scroll the session keeps may run
//! past a list that shrank under it; what it answers, what it reports and what a picture draws
//! is the scroll as kept ([`ScreenView::scroll_kept`]).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_project::inventory_ui::{
    BoxScroll, DEFAULT_TEXT_SIZE, ItemView, Layout, MovingView, Pane, PaneKind, PaneView, REASONS,
    RefusalView, ScreenOp, ScreenView, Scroll, SlotTarget, SlotView, SlotWindow, rows_shown,
    scroll_max,
};
use gamecraft_project::locale::Translate;
use gamecraft_project::menu::ActionRow;
use gamecraft_project::settings::DEFAULT_UI_SCALE;
use gamecraft_sim::{DT, Event, EventKind};
use gamecraft_world::inventory::NESTING_MAX;
use gamecraft_world::{Entity, EntityId, MassNotes, World};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: open_spec,
        handler: Handler::Play(open),
    },
    Registration {
        spec: close_spec,
        handler: Handler::Play(close),
    },
    Registration {
        spec: state_spec,
        handler: Handler::Query(state),
    },
    Registration {
        spec: act_spec,
        handler: Handler::Play(act),
    },
];

/// Most items `take_all` moves in one go (the queue of a character holds 8 under way; the
/// rest are refused `busy`, and the screen shows the last refusal).
pub const TAKE_ALL_MAX: usize = 64;

/// The open inventory screen.
#[derive(Clone, Debug)]
struct Open {
    /// The player.
    who: EntityId,
    /// The container of the other pane; `None`: the ground within reach.
    other: Option<EntityId>,
    /// The last refusal, shown until the next operation that goes through.
    refusal: Option<RefusalView>,
    /// When each move under way of the player was first seen, ticks: its progress.
    started: BTreeMap<EntityId, u64>,
    /// How far each pane's list is scrolled down, in rows.
    scroll: Scroll,
    /// How far the box of each slot the layout draws in a box is scrolled down, in rows
    /// (2026-12-08).
    boxes: BoxScroll,
    /// The count entry of a split while one is open (2026-12-08).
    split: Option<SplitEntry>,
    /// The containers whose fold was toggled from how their item starts ([`ItemView::folded`];
    /// `item.starts_folded`, else folded): by id, until the screen closes or the item is gone.
    toggled: BTreeSet<EntityId>,
}

/// The count entry of a split: the stack and how many units the split takes off it. Half the
/// stack when the entry opens; its plus and minus move it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SplitEntry {
    /// The stack.
    item: EntityId,
    /// The units the split takes.
    count: u32,
}

/// The window's screens: the layout of the inventory screen and the one open. Outside the
/// world, the hash and the journal.
#[derive(Clone, Debug, Default)]
pub(crate) struct Screen {
    layout: Option<Arc<Layout>>,
    open: Option<Open>,
    /// Why the last screen closed by itself (`out_of_reach`, `down`, `gone`, `not_lootable`),
    /// until the next opens.
    pub(crate) closed: Option<String>,
    /// The open menu ([`crate::menu`]); one screen at a time.
    pub(crate) menu: Option<crate::menu::OpenMenu>,
    /// The menus the open one replaced, newest last, for `back` ([`Session::menu_back`]).
    pub(crate) menu_stack: Vec<(String, String)>,
    /// The saved games of the host's slots a `saves` item of a menu lists
    /// ([`Session::set_menu_saves`]): a host's, read where it keeps them.
    pub(crate) menu_saves: Vec<gamecraft_project::menu::SaveRow>,
    /// The last notice of a menu (a toast), kept while menus open and close
    /// ([`Session::menu_notify`]; 2026-12-22).
    pub(crate) menu_notice: Option<gamecraft_project::menu::Notice>,
    /// The events of the menus that play a sound and were not taken yet, by cue name
    /// (`click`, `hover`, ...), oldest first ([`Session::take_menu_cues`]).
    pub(crate) menu_cues: Vec<String>,
}

impl Session {
    /// Hands over the layout of the inventory screen of the open project
    /// ([`gamecraft_project::Project::inventory_layout`]); `None` draws plain lists.
    pub fn set_inventory_layout(&mut self, layout: Option<Arc<Layout>>) {
        self.ui.layout = layout;
    }

    /// The layout of the inventory screen, when a pack has one.
    pub fn inventory_layout(&self) -> Option<Arc<Layout>> {
        self.ui.layout.clone()
    }

    /// The player and the other container of the open inventory screen; `None` when it is
    /// closed.
    pub fn ui_open_for(&self) -> Option<(EntityId, Option<EntityId>)> {
        self.ui.open.as_ref().map(|o| (o.who, o.other))
    }

    /// Why the last inventory screen closed by itself, until another opens.
    pub fn ui_closed_because(&self) -> Option<&str> {
        self.ui.closed.as_deref()
    }

    /// Opens the inventory screen of `who` with `other` as the other pane (`None`: the ground
    /// within reach): what `ui.open` does. Refused with a sentence naming the parameter.
    pub fn ui_open(&mut self, who: EntityId, other: Option<EntityId>) -> Result<(), String> {
        check_open(self.current_world(), who, other)?;
        self.ui.open = Some(Open {
            who,
            other,
            refusal: None,
            started: BTreeMap::new(),
            scroll: Scroll::default(),
            boxes: BoxScroll::new(),
            split: None,
            toggled: BTreeSet::new(),
        });
        self.ui.closed = None;
        self.ui.menu = None;
        self.ui.menu_stack.clear();
        self.ui_note_moves();
        Ok(())
    }

    /// Closes the inventory screen alone, if it is open; whether it was.
    pub(crate) fn ui_close_inventory(&mut self) -> bool {
        self.ui.open.take().is_some()
    }

    /// Closes the open screen, the inventory screen or the menu; whether one was open.
    pub fn ui_close(&mut self) -> bool {
        let inventory = self.ui.open.take().is_some();
        let menu = self.ui.menu.take().is_some();
        self.ui.menu_stack.clear();
        inventory || menu
    }

    /// What the open inventory screen shows now; `None` when it is closed. With what is the
    /// window's beside the world's: the last refusal, the count entry of a split, each box's
    /// list from its scroll and each pane's scroll kept to its list.
    pub fn ui_view(&self) -> Option<ScreenView> {
        let open = self.ui.open.as_ref()?;
        let mut view = screen_view(
            self,
            open.who,
            open.other,
            &open.started,
            &open.toggled,
            open.scroll,
        )
        .ok()?;
        view.refusal = open.refusal.clone();
        view.split = open
            .split
            .and_then(|entry| view.split_kept(entry.item.0, entry.count));
        view.show_windows(self.ui.layout.as_deref(), &open.boxes, self.ui_scale());
        view.scroll = self.ui_scroll_kept(&view, view.scroll);
        Some(view)
    }

    /// The list the box of slot `slot` of the top container of `pane` shows, for a slot the
    /// layout draws in a box ([`SlotView::window`]); `None` for any other.
    pub fn ui_box_window(&self, pane: Pane, slot: &str) -> Option<SlotWindow> {
        let view = self.ui_view()?;
        let shown = view.pane(pane);
        shown
            .slots
            .iter()
            .find(|s| s.depth == 0 && shown.entity == Some(s.container) && s.slot == slot)
            .and_then(|s| s.window)
    }

    /// What the inventory screen of `who` with `other` would show now, open or not: what a
    /// picture of it draws (`view.render {ui}`). The open screen's refusal shows when it is
    /// that screen.
    pub fn ui_view_for(
        &self,
        who: EntityId,
        other: Option<EntityId>,
    ) -> Result<ScreenView, String> {
        check_open(self.current_world(), who, other)?;
        let open = self
            .ui
            .open
            .as_ref()
            .filter(|o| o.who == who && o.other == other);
        let empty = BTreeMap::new();
        let none = BTreeSet::new();
        let unscrolled = BoxScroll::new();
        let scroll = open.map_or_else(Scroll::default, |o| o.scroll);
        let mut view = screen_view(
            self,
            who,
            other,
            open.map_or(&empty, |o| &o.started),
            open.map_or(&none, |o| &o.toggled),
            scroll,
        )?;
        view.refusal = open.and_then(|o| o.refusal.clone());
        view.split = open
            .and_then(|o| o.split)
            .and_then(|entry| view.split_kept(entry.item.0, entry.count));
        view.show_windows(
            self.ui.layout.as_deref(),
            open.map_or(&unscrolled, |o| &o.boxes),
            self.ui_scale(),
        );
        view.scroll = self.ui_scroll_kept(&view, view.scroll);
        Ok(view)
    }

    /// The images the inventory screen may show, paths inside `assets/`: the layout's and the
    /// item icons of the world's prefabs, without a walk of the world. What a host hands the
    /// renderer; an entity's own icon is handed over with the entity (the host's walk of what
    /// changed).
    pub fn ui_images(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .ui
            .layout
            .as_ref()
            .map(|l| l.images().into_iter().map(str::to_string).collect())
            .unwrap_or_default();
        let world = self.current_world();
        let icons = world.prefabs.iter().filter_map(|p| {
            p.components.iter().find_map(|c| match c {
                gamecraft_world::Component::Item(i) => i.icon.clone(),
                _ => None,
            })
        });
        for icon in icons {
            if !out.contains(&icon) {
                out.push(icon);
            }
        }
        out
    }

    /// Does what a person asks of the open inventory screen: the commands an agent would send
    /// for it (`inventory.move`, `inventory.pickup`, `inventory.drop` with `who` = the player),
    /// each recorded in the journal as if sent. Answers each command with its params and its
    /// result or error; a refusal is kept and shown until an operation goes through. A scroll
    /// moves the list of a pane or of a slot's box, a fold unfolds a container or folds it
    /// again, and the count entry of a split opens, changes and closes: all of them are the
    /// window's state and send nothing. An error for a closed screen or an item the
    /// screen does not show.
    pub fn ui_apply(&mut self, op: &ScreenOp) -> Result<Vec<Value>, String> {
        let Some(open) = self.ui.open.clone() else {
            return Err("no screen is open; open the inventory screen with ui.open".into());
        };
        match op {
            ScreenOp::Scroll {
                pane,
                by,
                slot: None,
            } => {
                self.ui_scroll(*pane, *by);
                return Ok(Vec::new());
            }
            ScreenOp::Scroll {
                pane,
                by,
                slot: Some(slot),
            } => {
                self.ui_scroll_box(*pane, slot, *by)?;
                return Ok(Vec::new());
            }
            ScreenOp::Fold { item } => {
                self.ui_fold(*item)?;
                return Ok(Vec::new());
            }
            ScreenOp::SplitCount { by } => {
                self.ui_split_count(*by)?;
                return Ok(Vec::new());
            }
            ScreenOp::SplitCancel => {
                self.ui_split_close();
                return Ok(Vec::new());
            }
            _ => {}
        }
        // A press on a stack without a count opens the count entry, or confirms it when the
        // entry is open for that stack: the split is made with the entry's count.
        let with_entry;
        let op = if let ScreenOp::Split { item, count: None } = op {
            let Some(count) = self.ui_split_entry(*item)? else {
                return Ok(Vec::new());
            };
            with_entry = ScreenOp::Split {
                item: *item,
                count: Some(count),
            };
            &with_entry
        } else {
            op
        };
        let view = screen_view(
            self,
            open.who,
            open.other,
            &open.started,
            &open.toggled,
            open.scroll,
        )?;
        let sends = plan(self.current_world(), &view, &open, op)?;
        // The count entry closes when anything goes through the screen.
        self.ui_split_close();
        let mut out = Vec::new();
        for (command, params) in sends {
            let outcome = self.run_as_sent(command, &params);
            let mut entry = Map::new();
            entry.insert("command".into(), json!(command));
            entry.insert("params".into(), params.clone());
            match outcome {
                Ok(result) => {
                    entry.insert("ok".into(), json!(true));
                    entry.insert("result".into(), result);
                    if let Some(o) = self.ui.open.as_mut() {
                        o.refusal = None;
                    }
                }
                Err(e) => {
                    entry.insert("ok".into(), json!(false));
                    entry.insert("error".into(), json!(e.to_string()));
                    let refusal = self.refusal_of(&e, params.get("item").and_then(Value::as_u64));
                    if let Some(o) = self.ui.open.as_mut() {
                        o.refusal = Some(refusal);
                    }
                }
            }
            out.push(Value::Object(entry));
        }
        self.ui_note_moves();
        Ok(out)
    }

    /// Moves the list of `pane` `by` rows down (negative: up): row `scroll` of the list is the
    /// first one a picture draws. Kept to the pane's own list and to the rows the pane shows
    /// at once ([`Self::ui_scroll_max`]), from the scroll as it is kept ([`Self::ui_view`]):
    /// its last row can be the last one drawn and never further; a list with fewer rows than
    /// the pane shows leaves the rest of the pane blank and does not scroll.
    fn ui_scroll(&mut self, pane: Pane, by: i64) {
        let Some(view) = self.ui_view() else {
            return;
        };
        let most = i64::try_from(self.ui_scroll_max(&view, pane)).unwrap_or(i64::MAX);
        let to = i64::from(view.scroll.get(pane))
            .saturating_add(by)
            .clamp(0, most);
        if let Some(open) = self.ui.open.as_mut() {
            open.scroll.set(pane, u32::try_from(to).unwrap_or(0));
        }
    }

    /// Moves the list of the box of slot `slot` of the top container of `pane` `by` rows down
    /// (negative: up): item `scroll` of the slot is the first one the box draws. Kept to what
    /// the slot holds beyond the rows its box shows
    /// ([`gamecraft_project::inventory_ui::scroll_max`]), from the scroll as it is kept. An
    /// error naming `slot` for a slot the pane does not have at its top or that the layout
    /// does not draw in a box: the rows of such a slot are the pane's list, which scrolls
    /// without `slot`.
    fn ui_scroll_box(&mut self, pane: Pane, slot: &str, by: i64) -> Result<(), String> {
        let view = self.ui_view().ok_or_else(|| {
            "the screen shows nothing now, since its player is gone; ui.close, then ui.open again"
                .to_string()
        })?;
        let shown = view.pane(pane);
        let found = shown
            .slots
            .iter()
            .find(|s| s.depth == 0 && shown.entity == Some(s.container) && s.slot == slot);
        let Some(found) = found else {
            return Err(format!(
                "`slot`: the {} pane has no slot named {slot:?} at its top; ui.state lists its \
                 slots",
                pane.name()
            ));
        };
        let Some(window) = found.window else {
            return Err(if self.ui.layout.is_none() {
                format!(
                    "`slot`: no pack layout draws a slot in a box; the {} pane's list scrolls \
                     without `slot`",
                    pane.name()
                )
            } else {
                format!(
                    "`slot`: slot {slot:?} of the {} pane is not drawn in a box; its rows are the \
                     pane's list, which scrolls without `slot` (ui.state marks a slot in a box \
                     with `window`)",
                    pane.name()
                )
            });
        };
        let most = i64::try_from(window.max_scroll()).unwrap_or(i64::MAX);
        let to = i64::try_from(window.first)
            .unwrap_or(i64::MAX)
            .saturating_add(by)
            .clamp(0, most);
        if let Some(open) = self.ui.open.as_mut() {
            open.boxes.insert(
                SlotTarget {
                    container: found.container,
                    slot: found.slot.clone(),
                },
                u32::try_from(to).unwrap_or(0),
            );
        }
        Ok(())
    }

    /// A press on the stack `item` without a count: `Ok(None)` when the count entry opened
    /// for it, with half the stack; `Ok(Some(count))` when the entry was open for that stack
    /// already, which the press confirms with its count. An error naming `item` for what is
    /// not on the screen or is no stack.
    fn ui_split_entry(&mut self, item: u64) -> Result<Option<u32>, String> {
        let view = self.ui_view().ok_or_else(|| {
            "the screen shows nothing now, since its player is gone; ui.close, then ui.open again"
                .to_string()
        })?;
        let (_, shown) = view.shown_item(item).ok_or_else(|| {
            format!("`item`: item {item} is not on the screen; ui.state lists what it shows")
        })?;
        if shown.count < 2 {
            return Err(format!(
                "`item`: item {item} ({}) is one unit, not a stack: there is nothing to split",
                shown.name
            ));
        }
        let entry = self.ui.open.as_ref().and_then(|o| o.split);
        if let Some(entry) = entry.filter(|e| e.item.0 == item) {
            // The stack may have shrunk since the entry opened: the count as it is kept.
            return Ok(Some(
                view.split_kept(item, entry.count)
                    .map_or(shown.count / 2, |kept| kept.count),
            ));
        }
        if let Some(open) = self.ui.open.as_mut() {
            open.split = Some(SplitEntry {
                item: EntityId(item),
                count: shown.count / 2,
            });
        }
        Ok(None)
    }

    /// The plus or the minus of the count entry: its count moves `by` units, kept from 1 to
    /// one less than the stack's units. An error naming `by` when no entry is open or its
    /// stack is no longer on the screen.
    fn ui_split_count(&mut self, by: i64) -> Result<(), String> {
        let entry = self.ui.open.as_ref().and_then(|o| o.split).ok_or_else(|| {
            "`by`: no count entry is open; ui.act {op: \"split\", item} opens one for a \
                 stack"
                .to_string()
        })?;
        let view = self.ui_view().ok_or_else(|| {
            "the screen shows nothing now, since its player is gone; ui.close, then ui.open again"
                .to_string()
        })?;
        let kept = view.split_kept(entry.item.0, entry.count).ok_or_else(|| {
            format!(
                "`by`: the stack of the count entry (item {}) is no longer on the screen, or \
                 has one unit left; the entry closed",
                entry.item.0
            )
        })?;
        let to = i64::from(kept.count)
            .saturating_add(by)
            .clamp(1, i64::from(kept.of - 1));
        if let Some(open) = self.ui.open.as_mut() {
            open.split = Some(SplitEntry {
                item: entry.item,
                count: u32::try_from(to).unwrap_or(1),
            });
        }
        Ok(())
    }

    /// Closes the count entry of a split, when one is open.
    fn ui_split_close(&mut self) {
        if let Some(open) = self.ui.open.as_mut() {
            open.split = None;
        }
    }

    /// How far the list of `pane` of the screen `view` can be scrolled, in rows: by the rows
    /// of its own list as a picture counts them (the slots the layout draws in boxes are not
    /// in it) and by the rows the pane shows at once
    /// ([`gamecraft_project::inventory_ui::scroll_max`]).
    fn ui_scroll_max(&self, view: &ScreenView, pane: Pane) -> usize {
        scroll_max(
            view.list_rows(pane, self.ui.layout.as_deref()),
            self.ui_rows_shown(),
        )
    }

    /// How many rows of its list a pane shows at once, with the layout's text size and the
    /// player's ([`rows_shown`]): the same for a window, a headless picture and the engine.
    fn ui_rows_shown(&self) -> usize {
        rows_shown(
            self.ui
                .layout
                .as_ref()
                .map_or(DEFAULT_TEXT_SIZE, |l| l.text_size),
            self.ui_scale(),
        )
    }

    /// `scroll` with each pane kept to its own list ([`ScreenView::scroll_kept`]).
    fn ui_scroll_kept(&self, view: &ScreenView, scroll: Scroll) -> Scroll {
        view.scroll_kept(scroll, self.ui.layout.as_deref(), self.ui_scale())
    }

    /// The player's text size (1: the pack's own sizes); 1 when it is no number.
    fn ui_scale(&self) -> f64 {
        let scale = self.settings().ui_scale;
        if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            DEFAULT_UI_SCALE
        }
    }

    /// Folds or unfolds the container item `item` of the open screen: whether its slots show
    /// under its row is toggled from how it starts (`item.starts_folded`, else folded). The
    /// window's state, per item id: nothing goes to the world, the hash or the journal. An
    /// error naming `item` for one the screen does not show, or that has nothing to fold.
    fn ui_fold(&mut self, item: u64) -> Result<(), String> {
        let Some(open) = self.ui.open.clone() else {
            return Err("no screen is open; open the inventory screen with ui.open".into());
        };
        let view = screen_view(
            self,
            open.who,
            open.other,
            &open.started,
            &open.toggled,
            open.scroll,
        )?;
        let (_, shown) = view.shown_item(item).ok_or_else(|| {
            format!("`item`: item {item} is not on the screen; ui.state lists what it shows")
        })?;
        if shown.folded.is_none() {
            return Err(format!(
                "`item`: item {item} ({}) is not a container shown inside a container; there is \
                 nothing to fold (ui.state marks what folds with `folded`)",
                shown.name
            ));
        }
        let id = EntityId(item);
        if let Some(open) = self.ui.open.as_mut() {
            // A set that toggles: in it, or out of it.
            if !open.toggled.insert(id) {
                open.toggled.remove(&id);
            }
        }
        Ok(())
    }

    /// The containers the open screen shows folded, by id, in the order shown: what `ui.act`
    /// answers beside a fold.
    pub fn ui_folded(&self) -> Vec<u64> {
        self.ui_view().map_or_else(Vec::new, |v| v.folded_ids())
    }

    /// A refusal as the screen shows it: the reason when the error names one, the layout's
    /// words for it, else the engine's sentence.
    fn refusal_of(&self, e: &CommandError, item: Option<u64>) -> RefusalView {
        let message = e.to_string();
        let reason = match e {
            CommandError::Refused(m) => m
                .split(": ")
                .next()
                .filter(|r| REASONS.contains(r))
                .map(str::to_string),
            _ => None,
        };
        refusal_view(
            self.ui.layout.as_deref(),
            reason,
            message,
            item,
            &self.texts(),
        )
    }

    /// Remembers when the player's moves under way were first seen, for their progress, and
    /// forgets the ones that landed.
    fn ui_note_moves(&mut self) {
        let now = self.live().map_or(0, gamecraft_sim::Sim::tick);
        let Some(who) = self.ui.open.as_ref().map(|o| o.who) else {
            return;
        };
        let items: Vec<EntityId> = self
            .current_world()
            .transfers_of(who)
            .iter()
            .map(|t| t.item)
            .collect();
        // A container that is gone or no longer one is forgotten; its fold is nobody's.
        let toggled: Vec<EntityId> = self
            .ui
            .open
            .as_ref()
            .map_or_else(Vec::new, |o| o.toggled.iter().copied().collect());
        let kept: BTreeSet<EntityId> = toggled
            .into_iter()
            .filter(|id| {
                self.current_world()
                    .entity(*id)
                    .is_some_and(|e| e.container().is_some())
            })
            .collect();
        if let Some(open) = self.ui.open.as_mut() {
            open.started.retain(|item, _| items.contains(item));
            for item in items {
                open.started.entry(item).or_insert(now);
            }
            open.toggled = kept;
        }
    }
}

fn refusal_view(
    layout: Option<&Layout>,
    reason: Option<String>,
    message: String,
    item: Option<u64>,
    texts: &dyn Translate,
) -> RefusalView {
    let text = match layout {
        Some(l) => l.refusal_text(reason.as_deref(), &message, texts),
        None => message.clone(),
    };
    RefusalView {
        reason,
        text,
        message,
        item,
    }
}

/// What a tick's events mean for the open screen: a move of the player that failed when it
/// landed is the refusal shown; then the screen closes when its other went out of reach.
pub(crate) fn note(session: &mut Session, events: &[Event]) {
    let Some(who) = session.ui.open.as_ref().map(|o| o.who) else {
        return;
    };
    for event in events {
        if let EventKind::InventoryFailed {
            who: w,
            item,
            reason,
            message,
        } = &event.kind
            && *w == who
        {
            let refusal = refusal_view(
                session.ui.layout.as_deref(),
                Some(reason.clone()),
                format!("{reason}: {message}"),
                Some(item.0),
                &session.texts(),
            );
            if let Some(open) = session.ui.open.as_mut() {
                open.refusal = Some(refusal);
            }
        }
    }
    session.ui_note_moves();
    let Some(open) = session.ui.open.as_ref() else {
        return;
    };
    if let Err(why) = still_open(session.current_world(), open.who, open.other) {
        session.ui.open = None;
        session.ui.closed = Some(why.to_string());
    }
}

/// Whether the screen of `who` with `other` stays open: the reason it closes, if not.
fn still_open(world: &World, who: EntityId, other: Option<EntityId>) -> Result<(), &'static str> {
    let Some(player) = world.entity(who) else {
        return Err("gone");
    };
    if player.is_down() {
        return Err("down");
    }
    if let Some(other) = other {
        if world.entity(other).is_none() {
            return Err("gone");
        }
        if let Err(e) = world.access_check(who, other) {
            let text = e.to_string();
            return Err(if text.starts_with("out_of_reach") {
                "out_of_reach"
            } else if text.starts_with("not_lootable") {
                "not_lootable"
            } else if text.starts_with("down") {
                "down"
            } else {
                "not_lootable"
            });
        }
    }
    Ok(())
}

/// Whether the inventory screen of `who` with `other` can open: a character with a container
/// that is not down, and another container it may reach and take from.
fn check_open(world: &World, who: EntityId, other: Option<EntityId>) -> Result<(), String> {
    let player = world
        .entity(who)
        .ok_or_else(|| format!("`for`: no entity has the id {who}"))?;
    if player.character().is_none() {
        return Err(format!("`for`: entity {who} is no character"));
    }
    if player.container().is_none() {
        return Err(format!(
            "`for`: character {who} has no `container` component, so it has no inventory to \
             show"
        ));
    }
    if player.is_down() {
        return Err(format!(
            "`for`: character {who} is down and acts on nothing"
        ));
    }
    if let Some(other) = other {
        if other == who {
            return Err("`other` is the player itself; leave it out for the ground".into());
        }
        let entity = world
            .entity(other)
            .ok_or_else(|| format!("`other`: no entity has the id {other}"))?;
        if entity.container().is_none() {
            return Err(format!(
                "`other`: entity {other} has no `container` component; leave `other` out to \
                 show the ground within reach"
            ));
        }
        world
            .access_check(who, other)
            .map_err(|e| format!("`other`: {e}"))?;
    }
    Ok(())
}

/// The name of an entity for people: its own, else its prefab's id, else its id.
fn name_of(e: &Entity) -> String {
    if !e.name.trim().is_empty() {
        e.name.clone()
    } else if let Some(prefab) = &e.prefab {
        prefab.clone()
    } else {
        format!("entity {}", e.id.0)
    }
}

/// What the screen shows of the items, given the HUD profile's words for a magazine's feel and
/// whether it shows rounds.
struct Show<'a> {
    world: &'a World,
    profile: Option<Arc<gamecraft_project::hud::Profile>>,
    texts: &'a dyn Translate,
    notes: MassNotes,
    /// The containers whose fold was toggled from how their item starts.
    toggled: &'a BTreeSet<EntityId>,
}

impl Show<'_> {
    fn item(&mut self, id: EntityId, held: bool) -> Option<ItemView> {
        let e = self.world.entity(id)?;
        let item = e.item();
        let mut view = ItemView {
            id: id.0,
            name: name_of(e),
            prefab: e.prefab.clone(),
            icon: item.and_then(|i| i.icon.clone()),
            count: item.map_or(1, |i| i.count),
            mass_kg: self.world.carried_mass_kg(id, &mut self.notes),
            held,
            ..ItemView::default()
        };
        if let Some(magazine) = e.magazine() {
            let rounds = u32::try_from(magazine.round_count()).unwrap_or(u32::MAX);
            let share = if magazine.capacity > 0 {
                (f64::from(rounds) / f64::from(magazine.capacity)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            if let Some(profile) = &self.profile {
                view.feel = profile.magazine_feel(share, self.texts);
                if profile.inventory_rounds {
                    view.rounds = Some(rounds);
                    view.capacity = Some(magazine.capacity);
                }
            }
        }
        Some(view)
    }

    /// The slots of `holder` and, after each, the slots of the container items in it, in tree
    /// order. Hidden slots (a weapon's well) are left out; items under way are not listed. A
    /// container item inside a container is **folded** unless a press unfolded it (or its item
    /// says it starts unfolded): its row says so with a count of what it holds, and its slots are
    /// not listed until it is ([`Session::ui_fold`]).
    fn slots(&mut self, holder: &Entity, depth: u32, of: Option<String>, out: &mut Vec<SlotView>) {
        let Some(container) = holder.container() else {
            return;
        };
        for slot in container.slots.iter().filter(|s| !s.hidden) {
            let held = container.held.as_deref() == Some(slot.name.as_str());
            let mut items: Vec<ItemView> = slot
                .items
                .iter()
                .filter(|id| !self.world.is_moving(**id))
                .filter_map(|id| self.item(*id, held))
                .collect();
            // What folds: a container item with a slot to show, not at the nesting limit.
            let room = (depth as usize) + 1 < NESTING_MAX;
            let mut unfolds: Vec<EntityId> = Vec::new();
            for shown in &mut items {
                let Some(inner) = self.world.entity(EntityId(shown.id)) else {
                    continue;
                };
                let Some(own) = inner.container() else {
                    continue;
                };
                let slots: Vec<&gamecraft_world::Slot> =
                    own.slots.iter().filter(|s| !s.hidden).collect();
                if slots.is_empty() || !room {
                    continue;
                }
                let holds: usize = slots
                    .iter()
                    .map(|s| {
                        s.items
                            .iter()
                            .filter(|id| !self.world.is_moving(**id))
                            .count()
                    })
                    .sum();
                let folded = inner
                    .item()
                    .is_none_or(gamecraft_world::inventory::Item::folds_at_start)
                    != self.toggled.contains(&EntityId(shown.id));
                shown.folded = Some(folded);
                shown.holds = Some(u32::try_from(holds).unwrap_or(u32::MAX));
                if !folded {
                    unfolds.push(EntityId(shown.id));
                }
            }
            out.push(SlotView {
                container: holder.id.0,
                slot: slot.name.clone(),
                depth,
                of: of.clone(),
                worn: slot.worn,
                weapon_key: slot.weapon_key,
                items,
                max_count: slot.max_count,
                window: None,
            });
            for id in unfolds {
                if let Some(inner) = self.world.entity(id)
                    && inner.container().is_some()
                {
                    self.slots(inner, depth + 1, Some(name_of(inner)), out);
                }
            }
        }
    }

    fn container_pane(&mut self, holder: &Entity) -> PaneView {
        let mut slots = Vec::new();
        self.slots(holder, 0, None, &mut slots);
        PaneView {
            kind: PaneKind::Container,
            entity: Some(holder.id.0),
            title: name_of(holder),
            slots,
            ground: Vec::new(),
            mass_kg: self.world.carried_mass_kg(holder.id, &mut self.notes),
        }
    }
}

/// What the inventory screen of `who` with `other` shows now.
fn screen_view(
    session: &Session,
    who: EntityId,
    other: Option<EntityId>,
    started: &BTreeMap<EntityId, u64>,
    toggled: &BTreeSet<EntityId>,
    scroll: Scroll,
) -> Result<ScreenView, String> {
    let world = session.current_world();
    let player = world
        .entity(who)
        .ok_or_else(|| format!("no entity has the id {who}"))?;
    let profile = session.hud_profile(&session.hud_current_id());
    let texts = session.texts();
    let mut show = Show {
        world,
        profile,
        texts: &texts,
        notes: MassNotes::default(),
        toggled,
    };
    let own = show.container_pane(player);
    let other = match other.and_then(|id| world.entity(id)) {
        Some(holder) => show.container_pane(holder),
        None => {
            let reach = World::reach_m_of(player);
            let found = world
                .find_in_reach(who, reach)
                .map(|f| f.ground)
                .unwrap_or_default();
            let ground: Vec<ItemView> = found
                .into_iter()
                .filter(|id| !world.is_moving(*id))
                .filter_map(|id| show.item(id, false))
                .collect();
            let mass_kg = ground.iter().map(|i| i.mass_kg).sum();
            PaneView {
                kind: PaneKind::Ground,
                entity: None,
                title: "Ground".into(),
                slots: Vec::new(),
                ground,
                mass_kg,
            }
        }
    };
    let now = session.live().map_or(0, gamecraft_sim::Sim::tick);
    let moving = world
        .transfers_of(who)
        .iter()
        .filter_map(|t| {
            let item = show.item(t.item, false)?;
            let start = started.get(&t.item).copied().unwrap_or(now).min(now);
            let span = t.done_tick.saturating_sub(start);
            let progress = if span == 0 {
                1.0
            } else {
                (now.saturating_sub(start) as f64 / span as f64).clamp(0.0, 1.0)
            };
            Some(MovingView {
                item,
                by: who.0,
                kind: t.kind.name().to_string(),
                to_container: t.to.as_ref().map(|to| to.container.0),
                to_slot: t.to.as_ref().map(|to| to.slot.clone()),
                done_at_s: t.done_tick as f64 * DT,
                progress,
            })
        })
        .collect();
    Ok(ScreenView {
        screen: "inventory".into(),
        who: who.0,
        own,
        other,
        moving,
        refusal: None,
        time_s: session.live().map_or(0.0, gamecraft_sim::Sim::time_s),
        scroll,
        split: None,
    })
}

/// The slot an operation drops `item` on among `names` of the container tree rooted at
/// `container` (the own pane's `pickup_order`: its own slots first, then those of what it
/// wears, [`World::slots_named_in_tree`]; the other pane's own slots): the first that takes
/// `item` now; else the first of them (its refusal then says why); `None` for none.
fn slot_for(
    world: &World,
    item: EntityId,
    container: EntityId,
    names: &[String],
) -> Option<(EntityId, String)> {
    let units = world
        .entity(item)
        .and_then(Entity::item)
        .map_or(1, |i| i.count);
    let candidates: Vec<(EntityId, String)> = names
        .iter()
        .flat_map(|name| world.slots_named_in_tree(container, name))
        .filter_map(|(holder, at)| {
            let slot = world
                .entity(holder)
                .and_then(Entity::container)
                .and_then(|c| c.slots.get(at))?
                .name
                .clone();
            Some((holder, slot))
        })
        .collect();
    let first = candidates.first().cloned();
    world
        .first_stowable(item, units, &candidates)
        .ok()
        .or(first)
}

/// The commands an operation comes to: `(command, params)`, in order; nothing for one that
/// asks for what is so already (an own item dragged onto the own pane).
fn plan(
    world: &World,
    view: &ScreenView,
    open: &Open,
    op: &ScreenOp,
) -> Result<Vec<(&'static str, Value)>, String> {
    let who = open.who.0;
    let shown = |item: u64| -> Result<Pane, String> {
        view.pane_of(item).ok_or_else(|| {
            format!("`item`: item {item} is not on the screen; ui.state lists what it shows")
        })
    };
    let to_pane = |item: u64, pane: Pane| -> Result<Vec<(&'static str, Value)>, String> {
        let from = shown(item)?;
        let id = EntityId(item);
        let on_ground = world.inside(id).is_none();
        match pane {
            Pane::Own => {
                if from == Pane::Own {
                    return Ok(Vec::new());
                }
                if on_ground {
                    return Ok(vec![(
                        "inventory.pickup",
                        json!({"who": who, "item": item}),
                    )]);
                }
                let container = world
                    .entity(open.who)
                    .and_then(Entity::container)
                    .ok_or("the player has no container")?;
                let names: Vec<String> = if container.pickup_order.is_empty() {
                    container
                        .slots
                        .iter()
                        .filter(|s| !s.hidden)
                        .map(|s| s.name.clone())
                        .collect()
                } else {
                    container.pickup_order.clone()
                };
                let (holder, slot) = slot_for(world, id, open.who, &names)
                    .ok_or("the player's container has no slots to take it")?;
                Ok(vec![(
                    "inventory.move",
                    json!({"who": who, "item": item, "to": {"container": holder.0, "slot": slot}}),
                )])
            }
            Pane::Other => {
                if from == Pane::Other {
                    return Ok(Vec::new());
                }
                match open.other {
                    None => Ok(vec![("inventory.drop", json!({"who": who, "item": item}))]),
                    Some(other) => {
                        let names: Vec<String> = world
                            .entity(other)
                            .and_then(Entity::container)
                            .map(|c| {
                                c.slots
                                    .iter()
                                    .filter(|s| !s.hidden)
                                    .map(|s| s.name.clone())
                                    .collect()
                            })
                            .unwrap_or_default();
                        let (holder, slot) = slot_for(world, id, other, &names)
                            .ok_or("the other container has no slots to put it in")?;
                        Ok(vec![(
                            "inventory.move",
                            json!({"who": who, "item": item,
                                   "to": {"container": holder.0, "slot": slot}}),
                        )])
                    }
                }
            }
        }
    };
    match op {
        ScreenOp::Move { item, to } => {
            shown(*item)?;
            let target = json!({"container": to.container, "slot": to.slot});
            if world.inside(EntityId(*item)).is_none() {
                Ok(vec![(
                    "inventory.pickup",
                    json!({"who": who, "item": item, "to": target}),
                )])
            } else {
                Ok(vec![(
                    "inventory.move",
                    json!({"who": who, "item": item, "to": target}),
                )])
            }
        }
        ScreenOp::ToPane { item, pane } => to_pane(*item, *pane),
        ScreenOp::Activate { item } => {
            let other_side = match shown(*item)? {
                Pane::Own => Pane::Other,
                Pane::Other => Pane::Own,
            };
            to_pane(*item, other_side)
        }
        ScreenOp::Take { item } => to_pane(*item, Pane::Own),
        ScreenOp::TakeAll => {
            let mut out = Vec::new();
            for item in view.takeable().into_iter().take(TAKE_ALL_MAX) {
                out.extend(to_pane(item, Pane::Own)?);
            }
            Ok(out)
        }
        // Handled before anything is planned (`Session::ui_apply`): nothing is sent.
        ScreenOp::Scroll { .. }
        | ScreenOp::Fold { .. }
        | ScreenOp::Split { count: None, .. }
        | ScreenOp::SplitCount { .. }
        | ScreenOp::SplitCancel => Ok(Vec::new()),
        ScreenOp::Split {
            item,
            count: Some(count),
        } => {
            shown(*item)?;
            if world.inside(EntityId(*item)).is_none() {
                return Err(format!(
                    "`item`: item {item} is on the ground; a split takes units off a stack in a \
                     slot (inventory.move with `to` takes part of a stack from the ground)"
                ));
            }
            Ok(vec![(
                "inventory.move",
                json!({"who": who, "item": item, "count": count}),
            )])
        }
        ScreenOp::Drop { item } => {
            shown(*item)?;
            if world.inside(EntityId(*item)).is_none() {
                return Ok(Vec::new());
            }
            Ok(vec![("inventory.drop", json!({"who": who, "item": item}))])
        }
    }
}

/// `ui.state`'s answer.
fn state_json(session: &Session) -> Value {
    state_json_with(session, None)
}

/// `ui.state`'s answer with the controls' rows a host owns ([`Session::ui_state_json`]).
fn state_json_with(session: &Session, actions: Option<&[ActionRow]>) -> Value {
    let mut out = screen_json(session, actions);
    if let (Value::Object(screen), Value::Object(locale)) = (&mut out, session.ui_texts()) {
        for (key, value) in locale {
            // The pause menu's settings are the richer view (the languages, the choices).
            if key == "settings" && screen.contains_key("settings") {
                continue;
            }
            screen.insert(key, value);
        }
    }
    out
}

/// The open screen, before the language's part is added.
fn screen_json(session: &Session, actions: Option<&[ActionRow]>) -> Value {
    if session.menu_open() {
        return session.menu_json(actions);
    }
    let layout = session.ui.layout.is_some();
    match session.ui.open.as_ref() {
        Some(open) => {
            let mut out = Map::new();
            out.insert("open".into(), json!(true));
            out.insert("screen".into(), json!("inventory"));
            out.insert("for".into(), json!(open.who.0));
            out.insert("other".into(), json!(open.other.map(|o| o.0)));
            out.insert("layout".into(), json!(layout));
            match session.ui_view() {
                Some(view) => {
                    out.insert(
                        "panes".into(),
                        json!({"own": view.own, "other": view.other}),
                    );
                    out.insert("moving".into(), json!(view.moving));
                    out.insert("refusal".into(), json!(view.refusal));
                    out.insert(
                        "scroll".into(),
                        json!({"own": view.scroll.own, "other": view.scroll.other}),
                    );
                    out.insert("folded".into(), json!(view.folded_ids()));
                    out.insert("split".into(), json!(view.split));
                    out.insert("time_s".into(), json!(view.time_s));
                }
                None => {
                    out.insert("panes".into(), Value::Null);
                }
            }
            Value::Object(out)
        }
        None => json!({
            "open": false,
            "screen": Value::Null,
            "menu": Value::Null,
            "layout": layout,
            "closed": session.ui.closed,
            "notice": session.ui.menu_notice,
            "cues": session.ui.menu_cues,
        }),
    }
}

fn open_spec() -> CommandSpec {
    spec(
        "ui.open",
        "Open Screen",
        "Opens one of the window's screens. \"inventory\": the inventory screen for a character: \
         the own pane is its container tree (worn slots, what they hold, weapon slots, the held \
         one marked), the other pane the container given in `other` (a body, a crate) or, \
         without it, the items lying on the ground within its reach; it closes by itself after \
         a tick in which the character is down or gone, or the other went out of reach, was \
         removed or is no longer lootable (ui.state's `closed` says why); refused, naming the \
         parameter, for a character without a container or down, and for another container out \
         of reach or not lootable. A menu: `menu` is its id as `menu.list` gives them (the \
         engine's `pause`, `settings` and `start`, a pack's own), at its screen `screen` (its \
         first when left out); it shows what its file says (ui.state) and a host takes its \
         operations (ui.act). As before, `screen: \"pause\"` alone opens the pause menu. A \
         screen is the window's, not the world's: not in the state hash or the journal, and \
         the simulation runs on while it is open (the session has no pause; a window may pause \
         its own). One screen at a time: opening one closes the other; the menu a menu replaces \
         is where its `back` returns to.",
        vec![
            param(
                "screen",
                T::String,
                "The screen to open: \"inventory\"; or, without `menu`, a menu's id (the same as \
                 `menu`); or, with `menu`, one of its screens (ui.state's `screens`).",
            ),
            param(
                "menu",
                T::String,
                "The menu to open, by its id as `menu.list` gives them. Left out: `screen` names \
                 the screen or the menu.",
            ),
            param(
                "for",
                T::Entity,
                "The character whose screen it is: its id or name. Default: the first character \
                 of the world, as the window follows it.",
            ),
            param(
                "other",
                T::Entity,
                "The container of the other pane: its id or name, within the character's reach \
                 and lootable to it. Left out: the ground within reach.",
            ),
        ],
        "ui.state's answer",
        json!({"menu": "pause"}),
    )
    .play()
}

/// Opens the menu `menu` at the screen `screen` as `ui.open` asks; `named` is the parameter
/// the menu's id came from.
fn open_menu(
    session: &mut Session,
    menu: &str,
    screen: Option<&str>,
    named: &str,
    p: &Params<'_>,
) -> Result<Value, CommandError> {
    if p.has("for") || p.has("other") {
        return Err(bad("`for` and `other` go with `screen`: \"inventory\""));
    }
    session.ui_open_menu(menu, screen).map_err(|m| {
        let mut m = m.replacen("`menu` is", &format!("`{named}` is"), 1);
        // `screen` has a value of its own the sentence should not hide.
        if named == "screen" && m.starts_with("`screen` is") {
            m.push_str("; or \"inventory\", the inventory screen");
        }
        bad(m)
    })?;
    Ok(state_json(session))
}

fn open(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let screen = p.str("screen")?;
    let menu = p.str("menu")?;
    match (screen, menu) {
        (None, None) => {
            return Err(bad(
                "missing `screen`: \"inventory\", or a menu's id (`menu.list` gives them)",
            ));
        }
        (None, Some(menu)) => return open_menu(session, menu, None, "menu", &p),
        // `screen` alone is the pause menu's old door, and any menu's now.
        (Some(screen), None) if screen != "inventory" => {
            return open_menu(session, screen, None, "screen", &p);
        }
        (Some(screen), Some(menu)) => {
            return open_menu(session, menu, Some(screen), "screen", &p);
        }
        (Some(_), None) => {}
    }
    let world = session.current_world();
    let who = match p.entity_named("for", world)? {
        Some(id) => id,
        None => session
            .hud_default_player()
            .ok_or_else(|| failed("`for`: the world has no character to open the screen of"))?,
    };
    let other = p.entity_named("other", session.current_world())?;
    session.ui_open(who, other).map_err(failed)?;
    Ok(state_json(session))
}

fn close_spec() -> CommandSpec {
    spec(
        "ui.close",
        "Close Screen",
        "Closes the window's open screen (the inventory screen or a menu), as its key or \
         Escape does. Nothing in the world changes; moves the inventory screen started go on.",
        vec![],
        "{open: false, was_open}",
        json!({}),
    )
    .play()
}

fn close(session: &mut Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let was = session.ui_close();
    Ok(json!({"open": false, "was_open": was}))
}

fn state_spec() -> CommandSpec {
    spec(
        "ui.state",
        "Screen State",
        "What the window's open screen shows now, without pixels. A menu (`menu`, at its \
         screen `screen`, titled `title`): its columns of elements and the foot's (`columns`, \
         `foot`), each element with its id, its kind, its heading, its rows and the `ui.act` \
         each row sends (`act`); beside them the HUD profiles the world allows (`profiles`), \
         the one in use (`current`), the default, every action of the controls with what is \
         bound to it as a person reads it (`actions`, by group and name; null from the engine \
         alone, for the controls are a host's), the sliders (`mixer`), the action whose key is \
         being pressed (`rebinding`), the last refusal, how far the list is scrolled (`scroll`) \
         and whether Quit was asked. The inventory screen: its \
         character and other container, its two panes (each slot in tree order with its \
         container, name, depth, the item it belongs to, whether worn, its weapon key and the \
         items in it; the ground pane's items), each item with its id, name, icon, count, mass \
         and a magazine's weight by feel in the words of the HUD profile in use (its rounds \
         only where the profile sets `inventory_rounds`), whether a container shown inside a \
         container is folded (`folded`: its slots are not listed until a press unfolds it; null \
         for an item with nothing to fold) and how many items it then holds (`holds`), the \
         player's moves under way with \
         their progress, the last refusal with the pack's words for its reason, how far \
         each pane's list is scrolled down (`scroll`, in rows), for a slot the layout draws \
         in a box what its box shows (`window`: the first item drawn, how many it holds and \
         how many rows the box has), the count entry of a split while one is open (`split`: the \
         stack, the units the split takes and the stack's units) and the containers shown folded \
         (`folded`, by id). What the \
         renderer draws is exactly this. In every state: the language in use and how it was \
         chosen (`lang`, `source`), the player's settings (`settings`: lang, ui_scale, palette, \
         reduce_motion; docs/design/locale.md), the engine's own words for the screens in that \
         language by key (`texts`: the menus', the palettes' and the actions' names) and the \
         layout's refusals by reason (`refusals`). Closed: `open` false and, when it closed by \
         itself, why (`out_of_reach`, `down`, `gone`, `not_lootable`).",
        vec![],
        "{open, screen (inventory | a screen's id)}, a menu {menu, screen, screens: [id], title, \
         columns: \
         [[{id, kind (button | choice | slider | bindings | text), setting, bus, heading, text, \
         value, range: {least, most, step, now}, shown, fixed (why a setting cannot be changed \
         here), space, rows: [{id, text, keys: [text], chosen, act}], act, max_rows, min_rows}]], \
         foot: [the same], foot_refusal, profiles: [{id, name, pack}], current, default, actions: \
         [{id, label, label_key, group, keys: [text], names: [text as a menu shows it], axis}] | null, mixer: [{bus, label, volume}], \
         rebinding, refusal, scroll, quit, restart, pause (the game waits while this menu is \
         open: its file says so)}; the inventory screen {for, other, layout (whether a pack lays it \
         out), panes: {own, other: \
         {kind (container | ground), entity, title, slots: [{container, slot, depth, of, worn, \
         weapon_key, items: [{id, name, prefab, icon, count, mass_kg, feel, rounds, capacity, \
         held, folded, holds}], max_count, window: {first, total, fits}}], ground: [items], mass_kg}}, \
         moving: [{item, by, kind, to_container, to_slot, done_at_s, progress}], refusal: {reason, text, message, item} | \
         null, scroll: {own, other}, folded: [id], split: {item, count, of} | null, time_s}, or closed {open: false, screen: null, menu: null, \
         layout, closed}; always {lang, source, settings: {lang, ui_scale, palette, reduce_motion, and ui.setting's others by name, null \
         for one not chosen}, \
         texts: {key: text}, refusals: {reason: text}}",
        json!({}),
    )
    .query()
}

fn state(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    Ok(state_json(session))
}

impl Session {
    /// `ui.state`'s answer for a menu with the controls' rows a host owns (`actions`); what
    /// the engine answers when they are left out.
    pub fn ui_state_json(&self, actions: Option<&[ActionRow]>) -> Value {
        state_json_with(self, actions)
    }
}

fn act_spec() -> CommandSpec {
    spec(
        "ui.act",
        "Act On Screen",
        "Does on the open screen what a click or a key does in the window. On the inventory \
         screen: `move` (an item dragged onto a slot), `to_pane` (onto a pane: the first slot \
         that takes it, the own container's `pickup_order` first, or the ground for a ground \
         pane), `activate` (a double click: to the other pane), `take` (into the own pane), \
         `take_all` (everything of the other pane, one move each), `drop` (onto the ground), \
         `scroll` (the list of `pane` moves `by` rows down, negative up; kept to that pane's \
         own list and the rows the pane shows at once, so its last row is the last one drawn: \
         a list that fits does not scroll; with `slot`, the box of that slot moves instead, kept \
         to the slot's items in the same way), `fold` (the \
         container `item` shows its slots under its row, or folds them into it again: a \
         container shown inside a container starts folded, one row with a count of what it \
         holds, unless its item sets `starts_folded: false`), and `split` (the stack `item` \
         gives `count` units off into a new item beside it, in its own slot; without `count` the \
         count entry opens for the stack at half of it, and a second press on the stack, or on \
         the entry's button, makes the split with the entry's count: `split_count` with `by` \
         moves that count, `split_cancel` closes the entry); scroll, fold, the entry's plus and \
         minus and its closing are the window's \
         state and send nothing; each other operation \
         becomes the inventory.move, inventory.pickup or inventory.drop with `who` = the \
         screen's character that an agent would send, recorded in the journal as sent; \
         the screen has no other door. A refusal is kept as the screen's (ui.state's `refusal`). \
         On the pause menu (a host's): `resume` closes it; `hud` with `profile` is hud.set; \
         `language` with `lang` (a language tag such as `nl-BE`, or null for the system's), \
         `text_size` with `ui_scale`, `palette` with `palette` and `reduce_motion` with `on` \
         are ui.setting; `rebind` with `action` makes the menu wait for the key pressed, and \
         with `key` too (`KeyG`, `MouseLeft`) is input.bind with replace \"device\", a pick: the \
         binding keeps the way and the side the action had and the other devices' bindings \
         stand; `cancel_rebind`; \
         `setting` with `setting` (fov, mouse_sensitivity, vsync, ...) and `value` (null for the \
         default) is ui.setting too, a number put on its slider's steps; \
         `scroll` moves the controls list `by` rows; `volume` sets the player's own volume of a \
         `bus` (0 to 1, as the sliders do); `quit` asks the window to close; `restart` asks \
         the game to play again from the document (the simulation stops and starts again; a \
         window does so at its next frame, a host without one at once), and with `then` runs \
         those commands on the new world before anything of it is shown; `open` with `menu` \
         (a menu's id) and `screen` (one of its screens) opens it in place of this one, as its \
         button does; `command` with `command` and `params` sends a command as an agent would \
         (what a button of a pack's menu does), and with `move` true sends `sim.step {ticks: 1, \
         move: true}` after it when it went through: the move of the button in a world played in \
         turns (design/turns.md), which also runs the rules of what the command changed; \
         `back` returns to the menu this one was opened \
         from, or closes it; `press` with `action` (a declared action's name) presses it for \
         `for` (a character's id or name; left out, the character the window plays): in its \
         input record, `actions` on (`sim.input`), as a tap of the action's key is, which a \
         session of peers carries as every record does, and the window's next record turns off. \
         `type` with `field` (a text field of the menu, as ui.state lists it) and `value` sets the \
         field's whole text, as the window sends it for each character typed within the field's \
         `max_chars`; `focus` with `field` makes the window's keys go to that field (a click on \
         its row), and with no item leaves it (Enter, Escape), as any other operation does. The \
         value is the session's, outside the world and the journal: ui.state shows it, and a \
         `command` button reads it as `{\"bind\": \"field.<item>\"}`. Nothing is sent. \
         A menu's feedback (design/ui.md, Feedback): `activate` with `element` (a row's \
         element, as ui.state lists it; left out, the `selected` row) and `row` presses that \
         row as a click does: a disabled row is refused under it, a row with a `confirm` opens \
         its dialog (ui.state's `confirm`), and with `defer` true the row is kept `busy` and \
         runs at the next `settle`, as the window draws it busy for a frame. `nav` with `dir` \
         (up, down, left, right, next, prev) moves the `selected` row as the keys and the \
         pad's cross do (left and right move a selected slider by a step); `hover` with \
         `element` and `row` is the pointer's row (left out, none); `confirm` with `yes` \
         answers the open dialog, with `defer` as for activate. `tab` opens another tab of a \
         menu that has them (ui.state's `tabs`): the one of `screen`, or with `dir` next or prev \
         the one beside it, round at the ends; it is no step of `back`, which leaves the menu \
         from any tab. A failed press is said under \
         its row (ui.state's `result`), a press of a row with `done` shows a `notice`, and \
         `cues` lists the sound cues to play (ui.click, ui.hover, …, which a pack binds). \
         Each change is the command, answered under `sent`.",
        vec![
            param(
                "op",
                T::String,
                "What to do: on the inventory screen move, to_pane, activate, take, take_all, \
                 drop, scroll, fold, split, split_count or split_cancel; on a menu resume, hud, \
                 language, text_size, palette, reduce_motion, rebind, cancel_rebind, scroll, \
                 volume, quit, restart, open, command, back, press, type, focus, activate, \
                 nav, hover, confirm, settle, tab or setting.",
            )
            .required()
            .allowed(&[
                "move",
                "to_pane",
                "activate",
                "take",
                "take_all",
                "drop",
                "scroll",
                "fold",
                "split",
                "split_count",
                "split_cancel",
                "resume",
                "hud",
                "language",
                "text_size",
                "palette",
                "reduce_motion",
                "rebind",
                "cancel_rebind",
                "scroll",
                "volume",
                "quit",
                "restart",
                "open",
                "command",
                "back",
                "press",
                "type",
                "focus",
                "nav",
                "hover",
                "confirm",
                "settle",
                "tab",
                "setting",
            ]),
            param(
                "setting",
                T::String,
                "For setting: the setting's name, as ui.setting takes it (fov, vsync, ...).",
            ),
            param(
                "item",
                T::Entity,
                "The item: its id as ui.state lists it, or its name. For fold: a container \
                 shown inside a container (ui.state marks it with `folded`). For split: a stack \
                 with two units or more in a slot.",
            ),
            param(
                "to",
                T::Object,
                "For move: the slot, {\"container\": id or name, \"slot\": name}.",
            ),
            param(
                "profile",
                T::String,
                "For hud: the id of a profile ui.state lists.",
            ),
            param(
                "lang",
                T::Any,
                "For language: the language to use, a tag such as \"nl-BE\", or null for the \
                 system's (ui.setting's `lang`).",
            ),
            param(
                "ui_scale",
                T::Number,
                "For text_size: the size of the interface's text, 0.75 to 2 (ui.setting's).",
            ),
            param(
                "palette",
                T::String,
                "For palette: one of ui.state's `palettes` (ui.setting's `palette`).",
            ),
            param(
                "on",
                T::Boolean,
                "For reduce_motion: whether to reduce motion (ui.setting's `reduce_motion`).",
            ),
            param(
                "action",
                T::String,
                "For rebind: the action's id as ui.state lists it. For press: a declared \
                 action's name, as a pack's controls file declares it (design/controls.md, A \
                 pack's own actions).",
            ),
            param(
                "for",
                T::Entity,
                "For press: the character the action is pressed for; left out, the character \
                 the window plays (a session of peers': its own; else the first character of \
                 the world).",
            ),
            param(
                "key",
                T::String,
                "For rebind: the input to bind, as input.bind takes it (`KeyG`). Left out, the \
                 menu waits for the key pressed.",
            ),
            param(
                "pane",
                T::String,
                "For to_pane and scroll: \"own\" or \"other\".",
            )
            .allowed(&["own", "other"]),
            param(
                "by",
                T::Integer,
                "For scroll: the rows to move the list down by, a whole number; negative moves \
                 it up. For split_count: the units to add to the count of the entry; negative \
                 takes off it.",
            ),
            param(
                "bus",
                T::String,
                "For volume: the bus whose slider moved, as ui.state's mixer lists it.",
            ),
            param(
                "volume",
                T::Number,
                "For volume: the player's own volume of the bus, 0 (silence) to 1.",
            ),
            param(
                "menu",
                T::String,
                "For open: the menu to open, its id as ui.state's `menu` and menu.list give them.",
            ),
            param(
                "screen",
                T::String,
                "For open: one of the menu's screens (ui.state's `screens`); left out, the first. \
                 For tab: the tab to open, its screen as ui.state's `tabs` give it.",
            ),
            param(
                "command",
                T::String,
                "For command: the command's id, as it is sent to the engine (`view.set`).",
            ),
            param(
                "params",
                T::Object,
                "For command: its parameters, as an agent sends them.",
            ),
            param(
                "move",
                T::Boolean,
                "For command: true makes the button's command a move of a world played in turns \
                 (design/turns.md): after the command went through, `sim.step {ticks: 1, move: \
                 true}` is sent as an agent would, so the rules of what it changed run and the \
                 tick comes without a player's control. Default false.",
            )
            .default(json!(false)),
            param(
                "slot",
                T::String,
                "For scroll: a slot of the pane's top container that the layout draws in a box \
                 (ui.state marks it with `window`); its box scrolls, not the pane's list.",
            ),
            param(
                "then",
                T::Array,
                "For restart: the commands to run on the new world, in their order, each \
                 {\"command\": id, \"params\": {...}}, at most 8, each one that changes the world \
                 (`var.set`). They run before anything of the new world is shown, so a start \
                 menu that opens on a variable they set is not seen. The first one refused ends \
                 it.",
            ),
            param(
                "count",
                T::Integer,
                "For split: how many units to take off the stack `item`. Left out, the count \
                 entry opens for the stack (half of it), or confirms when it is open for it.",
            ),
            param(
                "value",
                T::Any,
                "For setting: the setting's value, or null for its default. For type: the text field `field`'s whole text, in one line (no control \
                 character) and at most the field's `max_chars` characters, as ui.state gives \
                 them. An empty string empties the field.",
            ),
            param(
                "field",
                T::String,
                "For type and focus: a text field of the open menu, its id as ui.state lists \
                 it (`item` is an entity of the world, an inventory screen's item). For focus, \
                 left out leaves the field.",
            ),
            param(
                "element",
                T::String,
                "For activate and hover on a menu: the element of the row, its id as ui.state \
                 lists it. Left out, activate presses the selected row and hover clears.",
            ),
            param(
                "row",
                T::Integer,
                "For activate and hover on a menu: the row of the element, from 0 (a saves \
                 list's slot, a choice's option).",
            )
            .default(json!(0)),
            param(
                "defer",
                T::Boolean,
                "For activate and confirm on a menu: keep the row busy and run it at the next \
                 `settle`, as the window does.",
            )
            .default(json!(false)),
            param(
                "dir",
                T::String,
                "For nav: where the selection moves. For tab: next or prev, the tab beside the \
                 open one.",
            )
            .allowed(&["up", "down", "left", "right", "next", "prev"]),
            param(
                "yes",
                T::Boolean,
                "For confirm: true runs the row that asked, false calls it off. On the question \
                 of a key another action has too (ui.state's `confirm.clash`): true keeps it \
                 with both, false binds nothing and waits for another key.",
            ),
            param(
                "take",
                T::Boolean,
                "For rebind with a key another action has too, a press of which would act on \
                 both: true takes the key off the other action (input.unbind), false keeps it \
                 with both; left out, the menu asks. For confirm of that question, with `yes`: \
                 true takes it off the other.",
            ),
        ],
        "{sent: [{command, params, ok, result | error}], refusal: {reason, text, message, item} \
         | null, scroll: {own, other}, folded: [id], window: {pane, slot, first, total, fits} | \
         null, split: {item, count, of} | null}; on a menu {sent, rebinding, refusal, scroll, \
         selected, hover, busy, confirm, result, notice, cues}",
        json!({"op": "take_all"}),
    )
    .play()
}

fn act(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    if session.menu_open() {
        return Err(failed(
            "the menu's operations are a host's: send ui.act to a window, gamecraft-cli or the \
             MCP server, which owns the controls (a rebind is input.bind)",
        ));
    }
    // Names stand for ids: the item and the target container.
    let mut map = p.map_of().cloned().unwrap_or_default();
    if let Some(item) = p.entity_named("item", session.current_world())? {
        map.insert("item".into(), json!(item.0));
    }
    if let Some(Value::Object(to)) = map.get("to").cloned() {
        let inner = Params::new(Some(&to));
        let container =
            inner
                .entity("container", session.current_world())
                .map_err(|e| match e {
                    CommandError::Failed(m) => failed(format!("`to.container`: {m}")),
                    other => other,
                })?;
        if let Some(id) = container {
            let mut to = to.clone();
            to.insert("container".into(), json!(id.0));
            map.insert("to".into(), Value::Object(to));
        }
    }
    let op = ScreenOp::from_params(&map).map_err(bad)?;
    let sent = session.ui_apply(&op).map_err(failed)?;
    let refusal = session.ui.open.as_ref().and_then(|o| o.refusal.clone());
    let folded = session.ui_folded();
    // The scroll as kept to each pane's list (one that shrank under it): what `ui.state` says.
    let scroll = session.ui_view().map_or_else(
        || {
            session
                .ui
                .open
                .as_ref()
                .map_or_else(Scroll::default, |o| o.scroll)
        },
        |v| v.scroll,
    );
    // The scroll of a box as kept to its slot, and the count entry: what `ui.state` says.
    let window = match &op {
        ScreenOp::Scroll {
            pane,
            slot: Some(slot),
            ..
        } => session
            .ui_box_window(*pane, slot)
            .map(|w| json!({"pane": pane.name(), "slot": slot, "first": w.first, "total": w.total, "fits": w.fits})),
        _ => None,
    };
    let split = session.ui_view().and_then(|v| v.split);
    Ok(json!({"sent": sent, "refusal": refusal, "folded": folded,
              "scroll": {"own": scroll.own, "other": scroll.other},
              "window": window, "split": split}))
}
