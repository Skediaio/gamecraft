//! Kinds of road marking, on the engine's side: the kinds the packs give (`markings.json`),
//! layered by id over the engine's own, and the commands `marking.list` and `marking.get`.
//!
//! A kind is data a road's `markings` name by id (`road.add`, `road.set`): what the paint looks
//! like and where it runs. The paint itself is derived on the road by the renderer, never
//! stored (`docs/decisions.md`, 2026-12-06). The kinds are in the world, not in its document:
//! a host hands a project's catalog over ([`Session::set_marking_catalog`]), and neither
//! revision, state hash nor journal change by it.

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, nearest, param, spec};
use gamecraft_world::MarkingKind;
use serde_json::{Value, json};

/// The commands of this module.
pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: list_spec,
        handler: Handler::Query(list),
    },
    Registration {
        spec: get_spec,
        handler: Handler::Query(get),
    },
];

impl Session {
    /// Every kind of road marking there is: the packs' in load order, then the engine's own
    /// ([`default_marking_kinds`]) that no pack replaced.
    pub fn marking_all(&self) -> Vec<MarkingKind> {
        self.current_world().marking_kinds().cloned().collect()
    }

    /// The kind `id`, any there is; `Err` with the nearest one, for the error.
    pub(crate) fn marking_named(&self, id: &str) -> Result<MarkingKind, String> {
        let all = self.marking_all();
        if let Some(kind) = all.iter().find(|k| k.id == id) {
            return Ok(kind.clone());
        }
        let hint = nearest(id, all.iter().map(|k| k.id.as_str()))
            .map(|n| format!("; the nearest is {n:?}"))
            .unwrap_or_default();
        let ids: Vec<&str> = all.iter().map(|k| k.id.as_str()).collect();
        Err(format!(
            "no marking kind has that id{hint} (the kinds are {}; a pack's markings.json adds one)",
            ids.join(", ")
        ))
    }
}

/// A kind as the commands give it: every field, also one a pack's file leaves out because it
/// is the default, its name for people (`name`, the id when it has none), and where it comes
/// from.
fn shown(kind: &MarkingKind, pack_ids: &[String]) -> Value {
    let from = serde_json::to_value(kind.offset_from).unwrap_or(Value::Null);
    json!({
        "id": kind.id,
        "name": kind.label(),
        "source": if pack_ids.contains(&kind.id) { "pack" } else { "engine" },
        "pattern": kind.pattern.as_ref().map(|p| json!({"dash_m": p.dash_m, "gap_m": p.gap_m})),
        "width_m": kind.width_m,
        "offset_m": kind.offset_m,
        "offset_from": from,
        "color": kind.color,
        "image": kind.image,
        "length_m": kind.length_m,
        "wear": kind.wear,
        "stop_m": kind.stop_m,
    })
}

/// The ids a pack gave or replaced (the world's catalog), in its order.
fn pack_ids(session: &Session) -> Vec<String> {
    session.current_world().pack_marking_ids()
}

fn list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let pack_ids = pack_ids(session);
    let kinds: Vec<Value> = session
        .marking_all()
        .iter()
        .map(|k| shown(k, &pack_ids))
        .collect();
    Ok(json!({ "markings": kinds }))
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p
        .str("id")?
        .ok_or_else(|| bad("missing `id`: the id of a kind of road marking"))?;
    let kind = session
        .marking_named(id)
        .map_err(|e| failed(format!("`id` is {id:?}: {e}")))?;
    Ok(shown(&kind, &pack_ids(session)))
}

const FIELDS_RESULT: &str = "{markings: [{id, name, source (\"engine\" or \"pack\"), pattern: \
 {dash_m, gap_m} | null, width_m, offset_m, offset_from (\"centre\", \"left\" or \"right\"), \
 color: [r, g, b], image: asset path | null, length_m | null, wear: {strength, scale_m} | null, \
 stop_m}]}";

fn list_spec() -> CommandSpec {
    spec(
        "marking.list",
        "List Marking Kinds",
        "Lists the kinds of road marking a road's `markings` can name: the engine's own general \\
         ones (`centre`, `centre-dashed`, `lane-dashed`, `edge-left`, `edge-right`) and a \\
         pack's `markings.json`, which adds kinds and replaces an engine kind of the same id. A \\
         kind says what the paint looks like (a solid or dashed line of a width and colour, or \\
         an image of the pack's assets; wear) and where it runs by default (its offset from the \\
         centre line or an edge, how far it stops before a road lying on top). The paint is \\
         derived on the road: `road.add` and `road.set` name kinds by id, nothing of the paint \\
         is stored (design/projects.md, *Road markings*).",
        vec![],
        FIELDS_RESULT,
        json!({}),
    )
}

fn get_spec() -> CommandSpec {
    spec(
        "marking.get",
        "Get Marking Kind",
        "Gives one kind of road marking, as `marking.list` lists them; the error names the \\
         nearest kind when `id` is misspelt.",
        vec![param("id", T::String, "The kind's id, one of `marking.list`.").required()],
        "{id, name, source, pattern, width_m, offset_m, offset_from, color, image, length_m, \
         wear, stop_m}",
        json!({"id": "centre-dashed"}),
    )
}
