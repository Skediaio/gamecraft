//! State machines as data, on the engine's side: the graphs the packs give, layered by id and
//! handed over by a host, beside the engine's own locomotion graph, and the commands
//! `graph.list`, `graph.get` and `graph.check` (`docs/design/state-machines.md`).
//!
//! Nothing here is in the world, the state hash or the journal: a graph is what a host runs a
//! picture on (the locomotion of a character's model), and one day a behaviour. A pack's graph
//! is checked when the project is opened (a broken one refuses the open, naming the file);
//! `graph.check` checks a document again, or one of the packs', and says what is wrong with it
//! in sentences that name the machine, the state and the field. A character's running states
//! are the renderer's to tell (`graph.state`, a host command).

use crate::error::{CommandError, bad, failed};
use crate::params::Params;
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_project::graphs::{GraphOf, LOCOMOTION_ID, builtin_locomotion};
use gamecraft_world::statemachine::{Finding, Machine};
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
    Registration {
        spec: check_spec,
        handler: Handler::Query(check),
    },
];

/// The graphs a host handed over: the packs', in load order, layered by id. The engine's own
/// `locomotion` is always there beside them. Outside the world, the state hash and the journal.
#[derive(Clone, Debug, Default)]
pub(crate) struct Setup {
    graphs: Vec<GraphOf>,
}

impl Session {
    /// Hands over the state machines of the open project
    /// ([`gamecraft_project::Project::graphs`]); the engine's own `locomotion` is always there
    /// beside them, unless a pack replaced it.
    pub fn set_graphs(&mut self, graphs: Vec<GraphOf>) {
        self.graphs.graphs = graphs;
    }

    /// Every graph there is: the packs' in load order, then the engine's own `locomotion`
    /// when no pack gave or replaced it.
    pub fn graph_all(&self) -> Vec<GraphOf> {
        let mut all = self.graphs.graphs.clone();
        if !all.iter().any(|g| g.id == LOCOMOTION_ID) {
            all.push(GraphOf {
                id: LOCOMOTION_ID.to_string(),
                pack: None,
                machine: builtin_locomotion(),
            });
        }
        all
    }

    /// The graph `id`, any there is; `None` with the ids there are, for the error.
    pub(crate) fn graph_named(&self, id: &str) -> Result<GraphOf, String> {
        self.graph_all()
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| format!("the graphs are {}", graph_ids(self)))
    }
}

/// The ids of every graph, comma-separated.
fn graph_ids(session: &Session) -> String {
    session
        .graph_all()
        .iter()
        .map(|g| g.id.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn list(session: &Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let graphs: Vec<Value> = session
        .graph_all()
        .iter()
        .map(|g| {
            json!({
                "id": g.id,
                "name": g.machine.name,
                "pack": g.pack,
                "summary": g.machine.summary,
                "states": g.machine.states.len(),
                "transitions": g.machine.transitions.len(),
                "parameters": g.machine.parameters.len(),
            })
        })
        .collect();
    Ok(json!({ "graphs": graphs }))
}

fn get(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    let id = p.str("id")?.unwrap_or(LOCOMOTION_ID);
    let graph = session
        .graph_named(id)
        .map_err(|e| failed(format!("`{id}`: {e}")))?;
    Ok(json!({
        "id": graph.id,
        "name": graph.machine.name,
        "pack": graph.pack,
        "machine": graph.machine.to_json(),
    }))
}

fn check(session: &Session, p: Params<'_>) -> Result<Value, CommandError> {
    if let Some(machine) = p.value("machine")
        && !p.is_null("machine")
    {
        let Value::Object(_) = machine else {
            return Err(bad("`machine` must be a state machine document: an object"));
        };
        if p.has("id") && !p.is_null("id") {
            return Err(bad(
                "give `machine` or `id`, not both: the document is checked as it is",
            ));
        }
        return Ok(checked(machine, "machine"));
    }
    let id = p.str("id")?.unwrap_or(LOCOMOTION_ID);
    let graph = session
        .graph_named(id)
        .map_err(|e| failed(format!("`{id}`: {e}")))?;
    Ok(checked(
        &graph.machine.to_json(),
        &format!("graphs/{id}.json"),
    ))
}

/// What is wrong with the document `value` and what is odd about it: `errors` one sentence
/// each (a document that cannot be read at all, or every problem of a machine that is not
/// valid), `warnings` for one that is.
fn checked(value: &Value, file: &str) -> Value {
    match Machine::unchecked(value, file) {
        Err(e) => json!({ "valid": false, "errors": [e], "warnings": [] }),
        Ok(machine) => match machine.check() {
            Ok(report) => json!({
                "valid": true,
                "errors": [],
                "warnings": report.warnings.iter().map(Finding::text).collect::<Vec<_>>(),
            }),
            Err(invalid) => json!({
                "valid": false,
                "errors": invalid.sentences(),
                "warnings": [],
            }),
        },
    }
}

fn list_spec() -> CommandSpec {
    spec(
        "graph.list",
        "List Graphs",
        "Lists the state machines there are: the packs' `graphs/<id>.json` files, layered by id \
         (a later pack's graph of the same id replaces an earlier one's), and the engine's own \
         `locomotion` unless a pack replaced it. A graph is data, outside the world, the state \
         hash and the journal: a character's model names one in \
         `asset.extras.gamecraft.locomotion_graph`, and the renderer runs its locomotion on it \
         (design/state-machines.md).",
        vec![],
        "{graphs: [{id, name, pack (null for the engine's own), summary, states, transitions, \
         parameters}]}",
        json!({}),
    )
}

fn get_spec() -> CommandSpec {
    spec(
        "graph.get",
        "Get Graph",
        "Gives a state machine as its document: `id` names one of `graph.list` (the engine's \
         own `locomotion` when left out). The document is what a pack writes, in a stable order: \
         to change the graph, copy it into `graphs/<id>.json` of a pack and edit it.",
        vec![param(
            "id",
            T::String,
            "The graph's id, the name of its file; `locomotion` when left out.",
        )],
        "{id, name, pack, machine: {gamecraft_graph, id, name, summary, fade_s, start, \
         parameters: [{name, kind, default, unit, doc}], states: [{id, clip, fallback, \
         last_resort, optional, rate, play, band, min_time_s, doc}], transitions: [{from, to, \
         when: [{param, op, value, was}], min_time_s, fade_s, priority, doc}]}}",
        json!({"id": "locomotion"}),
    )
}

fn check_spec() -> CommandSpec {
    spec(
        "graph.check",
        "Check Graph",
        "Checks a state machine and says what is wrong with it, one sentence each, naming the \
         machine, the state and the field: unknown states or parameters, a condition whose \
         value is of another kind than the parameter, a fade or a least time out of range, sizes \
         over the caps. A valid machine's warnings say what is odd: a state no transition \
         reaches, a cycle of transitions without conditions or a least time. Give `machine` (a \
         document as `graph.get` gives it) to check one of your own before it is written, or \
         `id` for one there is (the engine's own `locomotion` when left out). Nothing changes.",
        vec![
            param(
                "id",
                T::String,
                "The graph to check, one of `graph.list`; `locomotion` when `machine` and `id` \
                 are left out.",
            ),
            param(
                "machine",
                T::Object,
                "A state machine document to check as it is, instead of `id`.",
            ),
        ],
        "{valid, errors: [sentences], warnings: [sentences]}",
        json!({"id": "locomotion"}),
    )
}
