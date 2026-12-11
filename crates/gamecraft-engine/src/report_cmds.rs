//! What was seen, in words (`docs/design/ai.md`, *Teams*, *Reporting what was seen*): the
//! simulation's `report` event says who sees which enemy, how many and where; this module
//! gives it its words, by key, and lists the reports of a run.
//!
//! - [`words`]: the key and arguments of a report's words, the point of the compass it names
//!   and the place. The session adds them to the event as `sim.step` lists it (`direction`,
//!   `key`, `args` and `text` in the language in use), and a trigger on a `report` event
//!   relays them with `{"command": "message.show", "params": {"text": "$report"}}`
//!   (`crate::triggers`). The words themselves are the language files' (`report.sighting.*`
//!   and `report.sighting_at.*`, `docs/design/locale.md`): the engine holds no English.
//! - `ai.reports`: the reports of the run, in order, for a character, for a team or for all.

use crate::error::{CommandError, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use crate::triggers::{Happening, Keyed};
use gamecraft_sim::EventKind;
use gamecraft_sim::reports::{direction, distance_arg};
use gamecraft_world::World;
use serde_json::{Map, Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[Registration {
    spec: reports_spec,
    handler: Handler::Query(reports),
}];

/// Most reports kept for `ai.reports`, the oldest first to go: a firefight of hours would
/// grow the list for ever.
pub(crate) const REPORTS_KEPT: usize = 64;

/// The key of a report's words in the language files, for an enemy in the open, before the
/// point of the compass (`report.sighting.north`).
pub(crate) const KEY: &str = "report.sighting";
/// The same for an enemy in a named place (`report.sighting_at.north`).
pub(crate) const KEY_AT: &str = "report.sighting_at";

/// A report's words: by key, with the point of the compass and the place they name.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Words {
    pub(crate) keyed: Keyed,
    pub(crate) direction: &'static str,
    /// `{entity, name}` of the named zone the enemy stands in; `None` in the open.
    pub(crate) place: Option<Value>,
}

impl Words {
    /// The arguments as a text is resolved with (`gamecraft_project::locale::Translate`).
    pub(crate) fn args(&self) -> Vec<(&str, Value)> {
        self.keyed
            .args
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect()
    }

    /// The arguments as an answer lists them.
    pub(crate) fn args_json(&self) -> Value {
        Value::Object(
            self.keyed
                .args
                .iter()
                .cloned()
                .collect::<Map<String, Value>>(),
        )
    }
}

/// The words of a `report` event ([`EventKind::Report`]), or `None` for any other event:
/// the reporter by name (its id when nameless), how many enemies it sees, the distance to
/// the enemy rounded to ten metres, the point of the compass and, when the enemy stands in
/// a named zone, its name.
pub(crate) fn words(world: &World, happening: &Happening) -> Option<Words> {
    let Happening::Sim(EventKind::Report {
        entity,
        count,
        bearing_deg,
        distance_m,
        place,
        ..
    }) = happening
    else {
        return None;
    };
    let who = match world.entity(*entity) {
        Some(e) if !e.name.is_empty() => e.name.clone(),
        _ => entity.0.to_string(),
    };
    let zone = place
        .and_then(|id| world.entity(id))
        .filter(|z| !z.name.trim().is_empty());
    let direction = direction(*bearing_deg);
    let mut keyed = Keyed {
        key: format!("{KEY}.{direction}"),
        args: vec![
            ("who".to_string(), json!(who)),
            ("count".to_string(), json!(count)),
            ("distance".to_string(), json!(distance_arg(*distance_m))),
        ],
    };
    let place = zone.map(|z| {
        keyed.key = format!("{KEY_AT}.{direction}");
        keyed.args.push(("place".to_string(), json!(z.name)));
        json!({"entity": z.id.0, "name": z.name})
    });
    Some(Words {
        keyed,
        direction,
        place,
    })
}

/// `event` with the words of a report added: `direction`, `place` (`{entity, name}` or
/// null), `key`, `args` and `text` in the language in use. Any other event is given back as
/// it is.
pub(crate) fn with_words(
    event: Value,
    words: Option<&Words>,
    texts: &dyn gamecraft_project::locale::Translate,
) -> Value {
    match (words, event) {
        (Some(words), Value::Object(mut map)) => {
            map.insert("direction".into(), json!(words.direction));
            map.insert("place".into(), words.place.clone().unwrap_or(Value::Null));
            map.insert("key".into(), json!(words.keyed.key));
            map.insert("args".into(), words.args_json());
            map.insert(
                "text".into(),
                json!(texts.text(&words.keyed.key, &words.args())),
            );
            Value::Object(map)
        }
        (_, event) => event,
    }
}

/// The report `kept` ([`PlayLog::reports`]) as `ai.reports` lists it: its `text` resolved
/// anew, in the language in use.
///
/// [`PlayLog::reports`]: crate::triggers::PlayLog::reports
pub(crate) fn listed(kept: &Value, texts: &dyn gamecraft_project::locale::Translate) -> Value {
    let mut out = kept.clone();
    let key = kept.get("key").and_then(Value::as_str);
    let args: Vec<(String, Value)> = kept
        .get("args")
        .and_then(Value::as_object)
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    if let (Some(key), Value::Object(map)) = (key, &mut out) {
        let args: Vec<(&str, Value)> = args
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        map.insert("text".into(), json!(texts.text(key, &args)));
    }
    out
}

fn reports_spec() -> CommandSpec {
    spec(
        "ai.reports",
        "List Reports",
        "The reports of the run, in order: what the members of teams and the behaviours on \
         their own said they saw (`report` events, design/ai.md, *Reporting what was seen*), \
         each with who reported, the enemy and where it saw it, how many enemies it saw, the \
         bearing and the distance from the reporter, the named zone the enemy stood in \
         (`place`, null in the open) and its words by key (`direction`, `key`, `args`) with \
         `text` in the language in use. Kept while the session plays, outside the world and \
         the state hash: the last 64, the oldest go first. Empty before anything was \
         reported.",
        vec![param(
            "entity",
            T::Entity,
            "Only the reports of this character, or of the team it names (the team's entity): \
             its id or name. Left out: every report.",
        )],
        "{reports: [{tick, event, team?, entity, enemy, position, count, bearing_deg, \
         distance_m, place, direction, key, args, text}]}",
        json!({"entity": "Scout"}),
    )
    .query()
}

fn reports(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let world = session.current_world();
    let only = match p.entity_named("entity", world)? {
        Some(id) => Some(
            world
                .entity(id)
                .ok_or_else(|| failed(format!("no entity {id}")))?,
        ),
        None => None,
    };
    let texts = session.texts();
    let out: Vec<Value> = session
        .play()
        .reports
        .iter()
        .filter(|r| {
            only.is_none_or(|e| {
                r.get("entity").and_then(Value::as_u64) == Some(e.id.0)
                    || r.get("team").and_then(Value::as_u64) == Some(e.id.0)
            })
        })
        .map(|r| listed(r, &texts))
        .collect();
    Ok(json!({"reports": out}))
}
