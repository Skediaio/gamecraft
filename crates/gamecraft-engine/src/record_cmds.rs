//! Records: what a player's runs leave beside a world (`docs/design/records.md`): a best
//! time, a highest score, the last result, the number of runs. A record is a number with a
//! name and a rule that says when a new value replaces it: the lowest (`min`), the highest
//! (`max`) or the last (`set`). Records are the player's, beside the world: they are in no
//! document, in no state hash and in no journal, so a run that is replayed ends on the same
//! hash whatever was recorded meanwhile, and a second run of the same playthrough starts
//! from the same state. A host keeps them between sessions (`Session::records`,
//! `Session::set_records`) beside the saves of the world; an expression reads them
//! (`record("name")`, `has_record("name")`), and a HUD widget or a menu's text shows one
//! (`record.<name>`).

use crate::error::{CommandError, bad};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::limits::MAX_NAME_CHARS;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: set_spec,
        handler: Handler::Play(set),
    },
    Registration {
        spec: get_spec,
        handler: Handler::Query(get),
    },
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
    Registration {
        spec: remove_spec,
        handler: Handler::Play(remove),
    },
];

/// When a value becomes the record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// The lowest value is kept: a best time.
    Min,
    /// The highest value is kept: a score, a distance.
    Max,
    /// The last value is kept: the result of the last run. A value equal to the record
    /// changes nothing.
    Set,
}

impl Keep {
    /// The rule's name, as a parameter gives it.
    pub fn name(self) -> &'static str {
        match self {
            Keep::Min => "min",
            Keep::Max => "max",
            Keep::Set => "set",
        }
    }

    /// The rule a parameter names; `None` for any other word.
    pub fn named(name: &str) -> Option<Keep> {
        match name {
            "min" => Some(Keep::Min),
            "max" => Some(Keep::Max),
            "set" => Some(Keep::Set),
            _ => None,
        }
    }
}

/// The records of a session, by name, and how many times one changed: a host compares the
/// count to know whether to keep them ([`Session::records_revision`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Records {
    values: BTreeMap<String, f64>,
    revision: u64,
}

impl Records {
    /// The record `name`, `None` when there is none.
    pub(crate) fn get(&self, name: &str) -> Option<f64> {
        self.values.get(name).copied()
    }

    /// Whether `value` becomes the record under `keep`, given what the record was (`None`:
    /// there was none): the decision of a write ([`Records::set_over`]).
    fn takes(old: Option<f64>, value: f64, keep: Keep) -> bool {
        match old {
            None => true,
            Some(now) => match keep {
                Keep::Min => value < now,
                Keep::Max => value > now,
                Keep::Set => value != now,
            },
        }
    }

    /// Offers `value` to the record `name` under `keep`, decided by `old`, what a script of
    /// the run read the record was ([`crate::session::Session::record_before_write`]): the
    /// record's value after, and whether the offer became it. The store is only written: in
    /// a replay it may say another thing than `old`, and the write decides as the run did.
    pub(crate) fn set_over(
        &mut self,
        name: &str,
        old: Option<f64>,
        value: f64,
        keep: Keep,
    ) -> (f64, bool) {
        let kept = Self::takes(old, value, keep);
        let now = if kept {
            self.values.insert(name.to_owned(), value);
            self.revision = self.revision.saturating_add(1);
            value
        } else {
            old.unwrap_or(value)
        };
        (now, kept)
    }

    /// Takes the record `name` away; whether there was one in the store.
    pub(crate) fn remove(&mut self, name: &str) -> bool {
        let was = self.values.remove(name).is_some();
        if was {
            self.revision = self.revision.saturating_add(1);
        }
        was
    }

    /// How many times a record changed since the session began or a host handed records
    /// over.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// Takes what a host kept, in place of everything: a name that is no record's and a
    /// value that is not a finite number are dropped.
    pub(crate) fn replace(&mut self, values: BTreeMap<String, f64>) -> usize {
        let mut kept = BTreeMap::new();
        for (name, value) in values {
            if is_record_name(&name) && value.is_finite() {
                kept.insert(name, value);
            }
        }
        self.revision = self.revision.saturating_add(1);
        let count = kept.len();
        self.values = kept;
        count
    }

    /// Every record, by name.
    pub(crate) fn values(&self) -> &BTreeMap<String, f64> {
        &self.values
    }
}

/// Whether `name` can name a record: at most [`MAX_NAME_CHARS`] characters, not only
/// spaces, as the world names its variables (so `record.<name>` is a binding).
pub(crate) fn is_record_name(name: &str) -> bool {
    name.chars().count() <= MAX_NAME_CHARS && !name.trim().is_empty()
}

fn name_param() -> crate::spec::ParamSpec {
    param(
        "name",
        T::String,
        "The record's name, at most 200 characters: `best_dry_s`, `runs`. One that is not \
         there yet reads null and counts as absent.",
    )
    .required()
}

fn check_name(name: &str) -> Result<&str, CommandError> {
    if is_record_name(name) {
        Ok(name)
    } else {
        Err(bad(format!(
            "`name` is {:?}; it must name a record: 1 to {MAX_NAME_CHARS} characters, not only \
             spaces",
            crate::spec::excerpt(name)
        )))
    }
}

fn set_spec() -> CommandSpec {
    spec(
        "record.set",
        "Set Record",
        "Offers a number to a record of the player beside the world (`design/records.md`), \
         under its rule `keep`: `min` keeps the lowest (a best time), `max` the highest (a \
         score), `set` the last. The answer says whether the offer became the record: one \
         that does not beat a best changes nothing. Records are outside the document, the \
         state hash and the journal: a replay ends on the same hash whatever was recorded. A \
         host keeps them between sessions, beside the saves of the world. While nobody keeps \
         them they live as long as the session.",
        vec![
            name_param(),
            param("value", T::Number, "The number offered, finite.").required(),
            param("keep", T::String, "When the offer becomes the record.")
                .allowed(&["min", "max", "set"])
                .default(json!("set")),
        ],
        "{name, value, keep, kept}",
        json!({"name": "best_s", "value": 83.4, "keep": "min"}),
    )
    .play()
}

fn set(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let name = check_name(p.str("name")?.unwrap_or_default())?.to_owned();
    let value = p
        .f64("value")?
        .ok_or_else(|| bad("missing `value` (number)"))?;
    if !value.is_finite() {
        return Err(bad(format!(
            "`value` is {value}; it must be a finite number"
        )));
    }
    let keep = Keep::named(p.str("keep")?.unwrap_or("set"))
        .ok_or_else(|| bad("`keep` must be \"min\", \"max\" or \"set\""))?;
    // A write with `keep` reads the record to decide, and the answer is read by a script
    // too: the old value goes through the session's gate as a read, before the write, so a
    // replay decides from what the run read and not from its own store.
    let old = session.record_before_write(&name);
    let (now, kept) = session.records_mut().set_over(&name, old, value, keep);
    session.record_written(&name, Some(now));
    Ok(json!({"name": name, "value": now, "keep": keep.name(), "kept": kept}))
}

fn get_spec() -> CommandSpec {
    spec(
        "record.get",
        "Get Record",
        "One record of the player beside the world (`record.set`): its value, or null when \
         there is none. The document does not change.",
        vec![name_param()],
        "{name, value: number | null}",
        json!({"name": "best_s"}),
    )
    .query()
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let name = check_name(p.str("name")?.unwrap_or_default())?;
    let value = session.record_value(name).map_or(Value::Null, |v| json!(v));
    Ok(json!({"name": name, "value": value}))
}

fn list_spec() -> CommandSpec {
    spec(
        "record.list",
        "List Records",
        "Every record of the player beside the world (`record.set`), by name. The document \
         does not change.",
        vec![],
        "{records: {name: number}}",
        json!({}),
    )
    .query()
}

fn list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let records: serde_json::Map<String, Value> = session
        .records()
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    Ok(json!({"records": records}))
}

fn remove_spec() -> CommandSpec {
    spec(
        "record.remove",
        "Remove Record",
        "Takes a record of the player away (`record.set`), so the next offer under any rule \
         becomes it. Whether there was one. Records are outside the document, the state hash \
         and the journal.",
        vec![name_param()],
        "{name, removed}",
        json!({"name": "best_s"}),
    )
    .play()
}

fn remove(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let name = check_name(p.str("name")?.unwrap_or_default())?.to_owned();
    // Whether there was one is a read too ([`set`]).
    let was = session.record_before_write(&name).is_some();
    session.records_mut().remove(&name);
    session.record_written(&name, None);
    Ok(json!({"name": name, "removed": was}))
}

#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_keeps_by_its_rule_and_counts_its_changes() {
        let mut records = Records::default();
        assert_eq!(records.get("best_s"), None);
        // A write decides by what the run read the record was (`old`), and only writes.
        assert_eq!(
            records.set_over("best_s", None, 90.0, Keep::Min),
            (90.0, true)
        );
        assert_eq!(
            records.set_over("best_s", records.get("best_s"), 95.0, Keep::Min),
            (90.0, false)
        );
        assert_eq!(
            records.set_over("best_s", records.get("best_s"), 83.5, Keep::Min),
            (83.5, true)
        );
        assert_eq!(records.revision(), 2);
        assert_eq!(records.set_over("score", None, 3.0, Keep::Max), (3.0, true));
        assert_eq!(
            records.set_over("score", records.get("score"), 3.0, Keep::Max),
            (3.0, false)
        );
        assert_eq!(
            records.set_over("score", records.get("score"), 7.0, Keep::Max),
            (7.0, true)
        );
        assert_eq!(
            records.set_over("last_s", None, 90.0, Keep::Set),
            (90.0, true)
        );
        assert_eq!(
            records.set_over("last_s", records.get("last_s"), 90.0, Keep::Set),
            (90.0, false)
        );
        assert_eq!(
            records.set_over("last_s", records.get("last_s"), 91.0, Keep::Set),
            (91.0, true)
        );
        // A replay's store may say another thing than the run read: the write decides as
        // the run did, and the answer is the run's, not the store's.
        assert_eq!(records.get("best_s"), Some(83.5));
        assert_eq!(
            records.set_over("best_s", Some(80.0), 90.0, Keep::Min),
            (80.0, false)
        );
        assert_eq!(records.get("best_s"), Some(83.5));
        // Six offers became a record: two best, two scores, two lasts.
        assert_eq!(records.revision(), 6);
        assert!(records.remove("score"));
        assert!(!records.remove("score"));
        assert_eq!(records.revision(), 7);
        assert_eq!(records.get("score"), None);
        // What a host kept replaces everything; what is no record is dropped: a blank name
        // and a value that is not finite. A name with spaces in it is a record's, as the
        // world names its variables, so it stays.
        let kept = BTreeMap::from([
            ("best_s".to_owned(), 80.0),
            ("n a m e s".to_owned(), 1.0),
            (" ".to_owned(), 2.0),
            ("nan".to_owned(), f64::NAN),
        ]);
        assert_eq!(records.replace(kept), 2);
        assert_eq!(records.values().len(), 2);
        assert_eq!(records.get("best_s"), Some(80.0));
        assert_eq!(records.get("n a m e s"), Some(1.0));
        assert_eq!(records.get("last_s"), None);
    }

    #[test]
    fn a_record_name_is_a_variable_s() {
        assert!(is_record_name("best_dry_s"));
        assert!(is_record_name("x"));
        assert!(!is_record_name(""));
        assert!(!is_record_name("   "));
        assert!(!is_record_name(&"x".repeat(MAX_NAME_CHARS + 1)));
    }
}
