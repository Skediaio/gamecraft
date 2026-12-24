//! The state machines a project gives: a pack's `graphs/<id>.json` files, layered by id, and
//! the engine's own locomotion graph (`docs/design/state-machines.md`).
//!
//! A graph file is a [`Machine`] (`gamecraft_world::statemachine`) whose `id` is the file's
//! name; a later pack's graph of the same id replaces an earlier one's, and
//! `{"id": "<id>", "removed": true}` removes it. The engine's own `locomotion` is a file of
//! the same format beside this module, included in the binary: what a pack ships to change
//! it is the same document, and an author can read it with `graph.get`.

use crate::ProjectError;
use crate::paths::is_plain_name;
use gamecraft_world::statemachine::Machine;
use serde_json::Value;
use std::sync::{Arc, OnceLock};

/// The folder of a pack's graphs.
pub const GRAPHS_DIR: &str = "graphs";
/// The id of the engine's own locomotion graph.
pub const LOCOMOTION_ID: &str = "locomotion";
/// Most graph files in one pack.
pub const MAX_GRAPHS: usize = 64;
/// Most bytes of a graph file the host reads.
pub const MAX_GRAPH_BYTES: usize = 1024 * 1024;

/// The built-in locomotion graph as a file: what a character's clips play for how the
/// simulation moves its body.
const LOCOMOTION_TEXT: &str = include_str!("locomotion.graph.json");
/// What stands in if that file were broken (a test keeps it from being): one state, nothing
/// to play, so a character is drawn in its stance pose.
const NOTHING_TEXT: &str = r#"{"gamecraft_graph":1,"id":"locomotion","name":"Locomotion","start":"idle","states":[{"id":"idle"}],"transitions":[]}"#;

/// A graph file of a pack: the machine, or a marker that removes the graph of an earlier pack.
#[derive(Clone, Debug, PartialEq)]
pub enum GraphEntry {
    /// The machine.
    Machine(Arc<Machine>),
    /// Removed.
    Removed,
}

/// A graph of a project as its packs leave it: the machine and the pack that gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphOf {
    /// Its id, the name of its file.
    pub id: String,
    /// The id of the pack whose file gave it (the last one, of those that have it); `None`
    /// for the engine's own.
    pub pack: Option<String>,
    /// The machine.
    pub machine: Arc<Machine>,
}

/// Parses the graph file `file` of the pack `location`, whose name says `id`.
pub(crate) fn graph_entry(text: &str, file: &str, id: &str) -> Result<GraphEntry, ProjectError> {
    let value: Value = serde_json::from_str(text)
        .map_err(|e| ProjectError::in_file(file, format!("not valid JSON: {e}")))?;
    if let Some(removed) = value.get("removed") {
        let only_id = value.as_object().is_some_and(|m| m.len() == 2)
            && value.get("id").and_then(Value::as_str) == Some(id);
        if removed != &Value::Bool(true) || !only_id {
            return Err(ProjectError::in_file(
                file,
                format!("a removal is exactly {{\"id\": \"{id}\", \"removed\": true}}"),
            ));
        }
        return Ok(GraphEntry::Removed);
    }
    let machine = Machine::parse(text, file).map_err(ProjectError::new)?;
    if machine.id != id {
        return Err(ProjectError::in_file(
            file,
            format!(
                "the machine's id is {:?}; a graph file is named after its id, so it must be \
                 {id:?} (or rename the file)",
                machine.id
            ),
        ));
    }
    Ok(GraphEntry::Machine(Arc::new(machine)))
}

/// Whether `name` can be the name of a graph file (`graphs/<name>.json`): a plain name.
pub fn is_graph_id(name: &str) -> bool {
    is_plain_name(name)
}

/// The path of a graph file, relative to its pack.
pub fn graph_path(id: &str) -> String {
    format!("{GRAPHS_DIR}/{id}.json")
}

/// The engine's own locomotion graph ([`LOCOMOTION_ID`]), parsed once. If the file beside
/// this module were broken (a test keeps it from being), a machine of one empty state stands
/// in: the renderer then draws characters in their stance pose, as for a file without
/// locomotion clips.
pub fn builtin_locomotion() -> Arc<Machine> {
    static MACHINE: OnceLock<Arc<Machine>> = OnceLock::new();
    Arc::clone(MACHINE.get_or_init(|| {
        Arc::new(
            Machine::parse(LOCOMOTION_TEXT, "the built-in locomotion graph").unwrap_or_else(|_| {
                Machine::parse(NOTHING_TEXT, "the empty graph").unwrap_or_else(|_| Machine {
                    gamecraft_graph: gamecraft_world::statemachine::GRAPH_FORMAT,
                    id: LOCOMOTION_ID.to_string(),
                    name: "Locomotion".to_string(),
                    summary: None,
                    fade_s: gamecraft_world::statemachine::DEFAULT_FADE_S,
                    start: "idle".to_string(),
                    parameters: Vec::new(),
                    states: vec![gamecraft_world::statemachine::StateDef {
                        id: "idle".to_string(),
                        clip: None,
                        fallback: Vec::new(),
                        last_resort: gamecraft_world::statemachine::LastResort::Stance,
                        optional: false,
                        rate: gamecraft_world::statemachine::Rate::Fixed(1.0),
                        play: gamecraft_world::statemachine::Play::Loop,
                        band: gamecraft_world::statemachine::Band::Stand,
                        min_time_s: gamecraft_world::statemachine::MinTime::Seconds(0.0),
                        doc: None,
                    }],
                    transitions: Vec::new(),
                })
            }),
        )
    }))
}

/// The built-in locomotion graph as text, for tests and for `graph.get`.
pub fn builtin_locomotion_text() -> &'static str {
    LOCOMOTION_TEXT
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in graph parses, is named as its file, and says what it should: the states
    /// of the locomotion, each with its chain, and transitions that reach every state.
    #[test]
    fn the_builtin_locomotion_parses() {
        let machine = builtin_locomotion();
        assert_ne!(machine.states.len(), 1, "the built-in graph parses");
        assert_eq!(machine.id, LOCOMOTION_ID);
        let ids: Vec<&str> = machine.states.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "idle",
                "walk",
                "run",
                "crouch_idle",
                "crouch_walk",
                "prone_idle",
                "crawl",
                "turn_l",
                "turn_r",
                "jump",
                "land",
                "sprint"
            ]
        );
        let names: Vec<&str> = machine.parameters.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "speed_mps",
                "move_dir_deg",
                "turn_rate_deg",
                "upright",
                "grounded",
                "run",
                "aiming"
            ]
        );
        let report = machine.check().expect("valid");
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(
            machine.fade_s,
            gamecraft_world::statemachine::DEFAULT_FADE_S
        );
        // Nothing names a machine or a person's account: no path of a home, a mount or a
        // server's folders, no address, no digits dotted like an IP. (A private name is not
        // listed here: this repository is public, so it would be named by the list itself.)
        let text = builtin_locomotion_text().to_lowercase();
        for odd in [
            "/home/", "/mnt/", "/root/", "/users/", "/srv/", "/media/", "~", "@", "://",
        ] {
            assert!(!text.contains(odd), "{odd}");
        }
        let bytes = text.as_bytes();
        assert!(
            !bytes.windows(5).any(|w| {
                w[0].is_ascii_digit()
                    && w[1] == b'.'
                    && w[2].is_ascii_digit()
                    && w[3] == b'.'
                    && w[4].is_ascii_digit()
            }),
            "digits dotted like an address"
        );
    }

    /// A graph file is named after its machine's id; a removal is exactly that; a broken file
    /// is an error that names the file.
    #[test]
    fn a_graph_file_is_named_after_its_id() {
        let ok = graph_entry(
            builtin_locomotion_text(),
            "pack/graphs/locomotion.json",
            "locomotion",
        );
        assert!(matches!(ok, Ok(GraphEntry::Machine(_))));
        let err =
            graph_entry(builtin_locomotion_text(), "pack/graphs/other.json", "other").unwrap_err();
        assert!(
            err.to_string()
                .contains("the machine's id is \"locomotion\""),
            "{err}"
        );
        let removed = graph_entry(
            r#"{"id": "locomotion", "removed": true}"#,
            "pack/graphs/locomotion.json",
            "locomotion",
        );
        assert_eq!(removed, Ok(GraphEntry::Removed));
        let err = graph_entry(r#"{"id": "x", "removed": true}"#, "f", "locomotion").unwrap_err();
        assert!(err.to_string().contains("a removal is exactly"), "{err}");
        let err = graph_entry("{", "f", "x").unwrap_err();
        assert!(err.to_string().contains("`f`: not valid JSON"), "{err}");
        let err = graph_entry("{}", "f", "x").unwrap_err();
        assert!(
            err.to_string()
                .contains("f: graph `?`: not a valid state machine"),
            "{err}"
        );
        assert!(is_graph_id("limp-2") && !is_graph_id("a/b") && !is_graph_id(""));
        assert_eq!(graph_path("locomotion"), "graphs/locomotion.json");
    }
}
