//! What the scenario tells the player: new messages and objective changes, as lines for the
//! console, and the current message for the window's title. A real heads-up display is M10.
//!
//! The lines' own words are by key (`notice.message`, `notice.objective_done`, ...,
//! `docs/design/locale.md`), in the language in use; a message's text is the engine's, by key
//! where the scenario gave one.
//!
//! The window is the screen of the player it follows: it tells only the messages addressed to
//! that player ([`shown_to`]): to it, to a tag it has, or to everyone. The messages for others
//! stay in the journal and in `gm.overview`.

use gamecraft_project::locale::{Catalog, Fallback, Translate};
use gamecraft_world::{EntityId, Objective, ObjectiveStatus};
use serde_json::Value;
use std::collections::BTreeMap;

/// The messages showing and the objectives' statuses already told.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notices {
    messages: Vec<String>,
    objectives: BTreeMap<String, ObjectiveStatus>,
}

/// Puts the `messages` of a `sim.state` answer in the language of this window: a message the
/// server sent by key (its `key` with its `args`, as a notice carries them) is translated here,
/// whatever language the server's words are in: a server opened without the game's pack shows
/// the key itself, and one opened in another language its own words. A key no language of this
/// window has keeps the server's words, as a message without a key does. Changed in place.
pub fn in_own_language(messages: &mut Value, catalog: &Catalog, lang: &str) {
    let Some(list) = messages.as_array_mut() else {
        return;
    };
    for message in list.iter_mut() {
        let Some(key) = message.get("key").and_then(Value::as_str) else {
            continue;
        };
        let args = message.get("args").cloned().unwrap_or(Value::Null);
        let (own, found) = catalog.text(lang, key, &|name| args.get(name).cloned());
        if found == Fallback::Key {
            continue;
        }
        if let Some(map) = message.as_object_mut() {
            map.insert("text".to_string(), Value::String(own));
        }
    }
}

/// Whether the player `viewer` sees the message `m` of a `sim.state` answer: one for everyone
/// (its `to` is null), or one whose `recipients` (the characters it reaches now, as the
/// engine lists them) count `viewer`: it was sent to that character, or to a tag it has now.
/// Without a player (a world without a character) only the messages for everyone are shown.
pub fn shown_to(m: &Value, viewer: Option<EntityId>) -> bool {
    if m.get("to") == Some(&Value::Null) {
        return true;
    }
    viewer.is_some_and(|id| {
        m.get("recipients")
            .and_then(Value::as_array)
            .is_some_and(|reached| reached.iter().any(|v| v.as_u64() == Some(id.0)))
    })
}

impl Notices {
    /// Compares the answer of `sim.state` (its `messages`) and the running world's objectives
    /// with what was told before; returns a line for each new message and each objective that
    /// appeared or changed status. Hidden objectives are not told, and of the messages only
    /// those the player `viewer` sees are ([`shown_to`]).
    pub fn update(
        &mut self,
        state: &Value,
        objectives: &[Objective],
        viewer: Option<EntityId>,
        texts: &dyn Translate,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let showing: Vec<String> = state
            .get("messages")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter(|m| shown_to(m, viewer))
                    .filter_map(|m| m.get("text").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        for text in &showing {
            if !self.messages.contains(text) {
                lines.push(texts.text("notice.message", &[("text", Value::String(text.clone()))]));
            }
        }
        self.messages = showing;
        for o in objectives.iter().filter(|o| !o.hidden) {
            let told = self.objectives.insert(o.id.clone(), o.status);
            if told == Some(o.status) {
                continue;
            }
            let key = match o.status {
                ObjectiveStatus::Open => "notice.objective",
                ObjectiveStatus::Done => "notice.objective_done",
                ObjectiveStatus::Failed => "notice.objective_failed",
            };
            lines.push(texts.text(key, &[("title", Value::String(o.title.clone()))]));
        }
        lines
    }

    /// The newest message showing, of those for the player.
    pub fn message(&self) -> Option<&str> {
        self.messages.last().map(String::as_str)
    }

    /// Forgets everything told (a restart tells the objectives again).
    pub fn clear(&mut self) {
        *self = Notices::default();
    }
}
