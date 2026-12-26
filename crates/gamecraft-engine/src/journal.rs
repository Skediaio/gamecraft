//! The journal: a directed play session recorded with its ticks, so it replays to the same
//! state hash and can be bisected (`docs/design/journal.md`).
//!
//! While a simulation runs, the session records every command sent to it from outside that
//! changes the running world or the simulation: world commands, `sim.input`, `sim.fire`,
//! `sim.release`, `message.show`, `timer.start`, `timer.stop`, the three play commands of
//! the rigid bodies (`body.set_velocity`, `body.impulse`, `body.teleport`) and `sim.step`
//! ([`records`]),
//! each with the tick at which it
//! took effect and the state hash after it; a `sim.step` also keeps the tick it ended on.
//! Queries are not recorded, and neither are the commands of triggers: they follow from the
//! rest. The journal starts with `sim.start`, embedding the document the simulation started
//! from, and stays readable after `sim.stop` until the next `sim.start`.
//!
//! [`Journal::replay`] runs a journal again from its embedded world and compares the hash
//! after every entry: the first entry whose hash differs names the tick where the replay
//! diverges. [`Journal::to_json`] and [`Journal::from_json`] read and write the journal file
//! format, version [`JOURNAL_FORMAT`]: one JSON document, with the world, the ammunition
//! catalog and each entry on a line of their own so a person can read and edit it.
//!
//! The journal embeds what the simulation reads that the world's text does not hold, as far
//! as a shot needs it: the ammunition catalog the host handed over ([`World::set_ammo_catalog`]),
//! whose cards the rounds of a launcher's magazine fly with (`design/ballistics.md`, *The round
//! in the shot*). It is taken when the journal starts, written as `ammo` when there is one (a
//! journal of a host that handed none is written as before) and handed to the bare session of
//! [`Journal::replay`], so a shot from a magazine that names catalog rounds replays from the
//! file (2026-12-04, request 41 of the game built on the engine). The effect presets the packs
//! give are kept the same way (`presets`, since 2026-12-07), so an `effect.emit` or
//! `effect.burst` that names one replays too; and so are the state machines a behaviour may
//! decide with (`graphs`) and the kinds of road marking a road may name (`markings`), since
//! 2026-12-26. A run plays on what the packs said when it began, whatever they say when it is
//! replayed or its save is loaded. The measured models and
//! sockets are still the host's to hand again ([`Journal::replay_in`]).

use crate::error::CommandError;
use crate::session::Session;
use gamecraft_project::graphs::GraphOf;
use gamecraft_world::format::{Format, Read};
use gamecraft_world::statemachine::Machine;
use gamecraft_world::{Ammo, MarkingKind, World};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// The version of the journal file format this engine reads and writes (`gamecraft_journal`).
pub const JOURNAL_FORMAT: u32 = 1;

/// The journal file format: its version key, the version this engine writes ([`JOURNAL_FORMAT`])
/// and the steps from older versions. Every file ever written is version 1, so there are no
/// steps; a file without the key is version 1 too (`docs/design/formats.md`).
pub const JOURNAL_FILE_FORMAT: Format = Format {
    kind: "a journal",
    key: "gamecraft_journal",
    current: JOURNAL_FORMAT,
    steps: &[],
};

/// Most entries one journal keeps; later commands are not recorded and the journal is marked
/// truncated (it can no longer replay to the end).
pub const MAX_JOURNAL_ENTRIES: usize = 1_000_000;

/// With the per-entry hashes off ([`crate::Session::set_journal_hashes`]), the journal still
/// records a state hash on the first entry that ends past a multiple of this many ticks, and
/// one for the end when it is read, saved or stopped: a replay then still compares state.
pub const CHECKPOINT_TICKS: u64 = 600;

/// The play commands a journal records, besides every world command: those that change the
/// simulation's state (an input, a shot, a body moved, a seat taken or left, an order to
/// drive, a step).
pub const RECORDED_PLAY_COMMANDS: [&str; 34] = [
    "sim.input",
    "sim.fire",
    "sim.release",
    "sim.listen",
    "launcher.part",
    "launcher.charge",
    "message.show",
    "timer.start",
    "timer.stop",
    "anim.play",
    "anim.stop",
    "sound.emit",
    "effect.emit",
    "effect.burst",
    "effect.stop",
    "effect.clear",
    "body.set_velocity",
    "body.impulse",
    "body.teleport",
    "projectile.place",
    "body.pick_up",
    "body.put_down",
    "body.throw",
    "plate.set_wear",
    "plate.replace",
    "sim.step",
    "sim.undo",
    "vehicle.enter",
    "vehicle.exit",
    "vehicle.repair",
    "vehicle.park",
    "vehicle.right",
    "vehicle.aim",
    "ai.drive",
];

/// Whether a successful run of `command` (of scope `scope`) while playing is recorded.
pub fn records(command: &str, scope: crate::Scope) -> bool {
    scope == crate::Scope::World || RECORDED_PLAY_COMMANDS.contains(&command)
}

/// One recorded command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalEntry {
    /// The tick at which it took effect (for `sim.step`, the tick it started from).
    pub tick: u64,
    /// The command id.
    pub command: String,
    /// Its parameters, as sent.
    #[serde(default)]
    pub params: Value,
    /// For `sim.step`: the tick it ended on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_tick: Option<u64>,
    /// The state hash after it, as 16 hex digits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// Where a journal ends: the tick and state hash of the simulation after its last entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalEnd {
    /// The tick.
    pub tick: u64,
    /// The state hash, as 16 hex digits.
    pub hash: String,
}

/// A directed play session: the world it started from and the commands sent to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Journal {
    /// Checkpoint from which recording was resumed, when there is one.
    pub started_from: Option<JournalStart>,
    /// The document the simulation started from.
    pub world: World,
    /// The ammunition catalog the host handed the simulation ([`World::set_ammo_catalog`]), by
    /// id: the cards the shots of the entries fly with. Empty when the host handed none.
    pub ammo: Vec<Ammo>,
    /// The effect presets the host handed over ([`World::set_effect_presets`]): those the
    /// `effect.emit` and `effect.burst` of the entries may name. Empty when the host handed
    /// none.
    pub presets: Vec<gamecraft_world::EffectPreset>,
    /// The kinds of road marking the host handed over ([`World::set_marking_catalog`]): those a
    /// `road.add` of the entries may name. Empty when the host handed none.
    pub markings: Vec<MarkingKind>,
    /// The state machines of the packs the host handed over ([`Session::set_graphs`]): those
    /// the behaviours of the run decide with. Empty when the host handed none.
    pub graphs: Arc<Vec<GraphOf>>,
    /// The recorded commands, in order.
    pub entries: Vec<JournalEntry>,
    /// The tick and hash after the last entry (after `sim.start` when there is none).
    pub end: Option<JournalEnd>,
    /// Commands were left out because the journal was full ([`MAX_JOURNAL_ENTRIES`]).
    pub truncated: bool,
    /// Where this journal stands in a run cut into epochs ([`Session::begin_epoch`]); `None`
    /// for the first, or only, journal of a run.
    pub epoch: Option<JournalEpoch>,
}

/// Where a journal stands in a run cut into epochs (`docs/design/journal.md`, *Epochs*): a
/// server that plays for hours starts a new journal now and then, so that none grows past
/// [`MAX_JOURNAL_ENTRIES`] and each can be written away and dropped. The epochs of a run replay
/// one after the other ([`Journal::replay_epochs`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalEpoch {
    /// Its number: 0 is the journal `sim.start` began.
    pub index: u64,
    /// How many entries the epochs before it recorded.
    pub first_entry: u64,
    /// The tick and state hash the epoch before it ended on, where this one starts.
    pub start: JournalEnd,
}

/// The exact command boundary of the save from which recording resumed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JournalStart {
    /// Number of entries covered by the save, including commands at its tick.
    pub entries: usize,
    /// Simulation state at the boundary.
    pub state: JournalEnd,
}

/// A state machine of the packs in the file: the id a behaviour names it by, the pack that gave
/// it, and its document, read as a pack's file is ([`Machine::from_value`]).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GraphFile {
    id: String,
    #[serde(default)]
    pack: Option<String>,
    machine: Value,
}

/// The file layout.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalFile {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_journal: Option<Value>,
    #[serde(default)]
    started_from: Option<JournalStart>,
    world: Value,
    /// The effect presets the host handed over; absent when the host handed none.
    #[serde(default)]
    presets: Vec<gamecraft_world::EffectPreset>,
    /// The ammunition catalog the host handed the simulation; absent in a journal written
    /// before it was embedded, and in one of a host that handed no catalog.
    #[serde(default)]
    ammo: Vec<Ammo>,
    /// The kinds of road marking and the state machines the host handed over; absent in a
    /// journal written before they were embedded, and in one of a host that handed none.
    #[serde(default)]
    markings: Vec<MarkingKind>,
    #[serde(default)]
    graphs: Vec<GraphFile>,
    #[serde(default)]
    entries: Vec<JournalEntry>,
    #[serde(default, rename = "final")]
    end: Option<JournalEnd>,
    #[serde(default)]
    truncated: bool,
    #[serde(default)]
    epoch: Option<JournalEpoch>,
}

/// Reads only the format version of a journal, ignoring everything else, so a file of another
/// version is refused as such rather than as a list of unknown fields.
#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_journal: Option<Value>,
}

/// The version of a journal, read before anything else of it ([`JOURNAL_FILE_FORMAT`]):
/// `version` is what its `gamecraft_journal` holds, `None` when the file has no such key
/// (version 1).
fn read_version(version: Option<&Value>) -> Result<Read, String> {
    JOURNAL_FILE_FORMAT
        .check(version)
        .map_err(|e| e.to_string())
}

/// The first place where a replay differs from its journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// The index of the entry, from 0; `None` for the journal's final state.
    pub entry: Option<usize>,
    /// The tick where the hash first differs (or where the replay went another way).
    pub tick: u64,
    /// A sentence that says what differs.
    pub message: String,
}

/// What [`Journal::replay`] did.
pub struct Replay {
    /// The session after the replay, still playing: ask it `sim.state`.
    pub session: Session,
    /// The tick the replay stopped at.
    pub tick: u64,
    /// The state hash there, 16 hex digits.
    pub hash: String,
    /// How many entries ran.
    pub entries_run: usize,
    /// How many recorded hashes were compared (and matched up to the divergence).
    pub hashes_checked: usize,
    /// The first difference, `None` when the replay matches its journal (up to `to_tick`).
    pub divergence: Option<Divergence>,
}

/// A state hash as written in journals and answers.
pub(crate) fn hash_text(hash: u64) -> String {
    format!("{hash:016x}")
}

impl Journal {
    /// An empty journal of a simulation started from `world`: it keeps the catalogs the host
    /// handed that world. The packs' graphs are no part of a world: [`Journal::graphs`].
    pub fn new(world: World) -> Journal {
        let ammo = world.ammo_catalog().values().cloned().collect();
        let presets = world.pack_effect_presets();
        let markings = pack_markings(&world);
        Journal {
            started_from: None,
            world,
            ammo,
            presets,
            markings,
            graphs: Arc::default(),
            entries: Vec::new(),
            end: None,
            truncated: false,
            epoch: None,
        }
    }

    /// How many entries the run recorded through this journal: those of the epochs before it
    /// and its own.
    pub fn total_entries(&self) -> u64 {
        self.epoch
            .as_ref()
            .map_or(0, |epoch| epoch.first_entry)
            .saturating_add(self.entries.len() as u64)
    }

    /// The journal that follows this one in a run cut into epochs, starting at `end` (where
    /// this one ends): the same world and catalogs, no entries. `None` when this one was cut
    /// short (truncated): it does not end where the run stands.
    pub fn next_epoch(&self, end: JournalEnd) -> Option<Journal> {
        if self.truncated {
            return None;
        }
        Some(Journal {
            started_from: None,
            world: self.world.clone(),
            ammo: self.ammo.clone(),
            presets: self.presets.clone(),
            markings: self.markings.clone(),
            graphs: Arc::clone(&self.graphs),
            entries: Vec::new(),
            end: Some(end.clone()),
            truncated: false,
            epoch: Some(JournalEpoch {
                index: self.epoch.as_ref().map_or(0, |e| e.index).saturating_add(1),
                first_entry: self.total_entries(),
                start: end,
            }),
        })
    }

    /// Replays the epochs of one run in order ([`Session::begin_epoch`]): the first from its
    /// world, each next one from where the one before it ended, which must be the tick and
    /// hash it says it starts on. The epochs must follow each other (numbers, entry counts and
    /// worlds); the first difference is the [`Replay::divergence`], as for one journal. The
    /// replaying session starts a new epoch at each boundary too, so its own journal stays
    /// short.
    pub fn replay_epochs(epochs: &[Journal]) -> Result<Replay, CommandError> {
        let first = epochs
            .first()
            .ok_or_else(|| crate::error::bad("give at least one epoch to replay"))?;
        Journal::replay_epochs_in(first.session_of(first.world.clone()), epochs)
    }

    /// [`Journal::replay_epochs`] in `session`, set up as for [`Journal::replay_in`].
    pub fn replay_epochs_in(session: Session, epochs: &[Journal]) -> Result<Replay, CommandError> {
        let bad = |why: String| crate::error::bad(format!("the epochs do not follow: {why}"));
        let first = epochs
            .first()
            .ok_or_else(|| crate::error::bad("give at least one epoch to replay"))?;
        if first.epoch.as_ref().is_some_and(|e| e.index != 0) {
            return Err(bad(
                "the first journal is not epoch 0 of its run; give the epochs from the first"
                    .into(),
            ));
        }
        let world = first
            .world
            .to_json()
            .map_err(|e| crate::error::bad(e.to_string()))?;
        let mut replay = first.replay_in(session, None)?;
        let (mut entries_run, mut hashes_checked) = (replay.entries_run, replay.hashes_checked);
        for (pair, next) in epochs.windows(2).zip(1u64..) {
            let [before, journal] = pair else {
                continue;
            };
            let Some(epoch) = &journal.epoch else {
                return Err(bad(format!("journal {next} is no later epoch of a run")));
            };
            if epoch.index != next || epoch.first_entry != before.total_entries() {
                return Err(bad(format!(
                    "journal {next} is epoch {} after {} entries; epoch {next} after {} was \
                     expected",
                    epoch.index,
                    epoch.first_entry,
                    before.total_entries()
                )));
            }
            if journal
                .world
                .to_json()
                .map_err(|e| crate::error::bad(e.to_string()))?
                != world
            {
                return Err(bad(format!("epoch {next} is of another world")));
            }
            if replay.divergence.is_none()
                && (replay.tick != epoch.start.tick || replay.hash != epoch.start.hash)
            {
                replay.divergence = Some(Divergence {
                    entry: None,
                    tick: replay.tick,
                    message: format!(
                        "epoch {next} starts at tick {} with hash {}; the replay of the epochs \
                         before it ends at tick {} with hash {}",
                        epoch.start.tick, epoch.start.hash, replay.tick, replay.hash
                    ),
                });
            }
            let mut session = replay.session;
            let _ = session.begin_epoch();
            let earlier = replay.divergence;
            replay = journal.replay_entries(session, 0, None);
            entries_run += replay.entries_run;
            hashes_checked += replay.hashes_checked;
            if earlier.is_some() {
                replay.divergence = earlier;
            }
        }
        replay.entries_run = entries_run;
        replay.hashes_checked = hashes_checked;
        Ok(replay)
    }

    /// The journal as JSON: `{gamecraft_journal: 1, world: {...}, ammo?: [...], presets?: [...],
    /// markings?: [...], graphs?: [...], entries: [...], final: {tick, hash}, truncated?}`, with
    /// the world, the catalogs and every entry on a line of their own; a catalog only when the
    /// host handed one.
    pub fn to_json(&self) -> Result<String, String> {
        self.to_json_with_end(self.end.as_ref())
    }

    /// [`Journal::to_json`] with `end` as the `final` state (a session without per-entry
    /// hashes works it out when the journal is written: [`Session::journal_end`]).
    pub fn to_json_with_end(&self, end: Option<&JournalEnd>) -> Result<String, String> {
        let world = self
            .world
            .to_json()
            .map_err(|e| format!("the journal's world cannot be written: {e}"))?;
        let world: Value = serde_json::from_str(&world)
            .map_err(|e| format!("the journal's world cannot be written: {e}"))?;
        let line = |v: &Value| serde_json::to_string(v).map_err(|e| e.to_string());
        let mut out = String::new();
        out.push_str(&format!("{{\"gamecraft_journal\": {JOURNAL_FORMAT},\n"));
        out.push_str(&format!("\"world\": {},\n", line(&world)?));
        if !self.ammo.is_empty() {
            // Written as the pack's `ammo.json` is read, not through a `Value`: a round's
            // `meta` is kept as it stands.
            let ammo = serde_json::to_string(&self.ammo)
                .map_err(|e| format!("the journal's ammunition cannot be written: {e}"))?;
            out.push_str(&format!("\"ammo\": {ammo},\n"));
        }
        if !self.presets.is_empty() {
            let presets = serde_json::to_string(&self.presets)
                .map_err(|e| format!("the journal's effect presets cannot be written: {e}"))?;
            out.push_str(&format!("\"presets\": {presets},\n"));
        }
        if !self.markings.is_empty() {
            let markings = serde_json::to_string(&self.markings)
                .map_err(|e| format!("the journal's markings cannot be written: {e}"))?;
            out.push_str(&format!("\"markings\": {markings},\n"));
        }
        if !self.graphs.is_empty() {
            let graphs: Vec<Value> = self
                .graphs
                .iter()
                .map(|g| {
                    let mut graph = json!({"id": g.id, "machine": g.machine.to_json()});
                    if let (Some(pack), Some(fields)) = (&g.pack, graph.as_object_mut()) {
                        fields.insert("pack".into(), json!(pack));
                    }
                    graph
                })
                .collect();
            out.push_str(&format!("\"graphs\": {},\n", line(&Value::Array(graphs))?));
        }
        out.push_str("\"entries\": [");
        for (i, entry) in self.entries.iter().enumerate() {
            let v = serde_json::to_value(entry).map_err(|e| e.to_string())?;
            out.push_str(if i == 0 { "\n" } else { ",\n" });
            out.push_str(&line(&v)?);
        }
        out.push_str("\n],\n");
        let end = serde_json::to_value(end).map_err(|e| e.to_string())?;
        out.push_str(&format!("\"final\": {}", line(&end)?));
        if let Some(start) = &self.started_from {
            let start = serde_json::to_string(start).map_err(|e| e.to_string())?;
            out.push_str(&format!(",\n\"started_from\": {start}"));
        }
        if self.truncated {
            out.push_str(",\n\"truncated\": true");
        }
        if let Some(epoch) = &self.epoch {
            let epoch = serde_json::to_string(epoch).map_err(|e| e.to_string())?;
            out.push_str(&format!(",\n\"epoch\": {epoch}"));
        }
        out.push_str("\n}\n");
        Ok(out)
    }

    /// Reads a journal written by [`Journal::to_json`] (or by hand): its format version first,
    /// then the fields, unknown ones refused, and the embedded world with all its checks.
    ///
    /// The version comes first ([`JOURNAL_FILE_FORMAT`]), so a journal of another version is
    /// refused as such, never as an unknown field; one without the key is version 1. A
    /// well-formed journal is read in one pass, which matters for a file of a million entries;
    /// one the typed reader cannot read is refused by its version first when that is what is
    /// wrong with it ([`Journal::refused`]), else by its own sentence.
    pub fn from_json(text: &str) -> Result<Journal, String> {
        let file: JournalFile = match serde_json::from_str(text) {
            Ok(file) => file,
            Err(e) => return Journal::refused(text, e),
        };
        if let Read::Older(from) = read_version(file.gamecraft_journal.as_ref())? {
            return Journal::brought_up(text, from);
        }
        Journal::read_file(file)
    }

    /// The journal of a file the typed reader holds: the embedded world is read with all its
    /// checks.
    fn read_file(file: JournalFile) -> Result<Journal, String> {
        if file.entries.len() > MAX_JOURNAL_ENTRIES {
            return Err(format!(
                "the journal holds {} entries; at most {MAX_JOURNAL_ENTRIES} are allowed",
                file.entries.len()
            ));
        }
        let world_text = serde_json::to_string(&file.world)
            .map_err(|e| format!("the journal's world is not valid: {e}"))?;
        // The presets are the world's before it is checked: an effect in it names them.
        let world = World::from_json_with(&world_text, &file.presets)
            .map_err(|e| format!("the journal's world is not valid: {e}"))?;
        if file
            .started_from
            .as_ref()
            .is_some_and(|start| start.entries > file.entries.len())
        {
            return Err("the journal's started_from is beyond its last entry".into());
        }
        let mut graphs = Vec::with_capacity(file.graphs.len());
        for (index, graph) in file.graphs.into_iter().enumerate() {
            let at = format!("the journal's graphs[{index}]");
            graphs.push(GraphOf {
                id: graph.id,
                pack: graph.pack,
                machine: Arc::new(Machine::from_value(&graph.machine, &at)?),
            });
        }
        Ok(Journal {
            started_from: file.started_from,
            world,
            ammo: file.ammo,
            presets: file.presets,
            markings: file.markings,
            graphs: Arc::new(graphs),
            entries: file.entries,
            end: file.end,
            truncated: file.truncated,
            epoch: file.epoch,
        })
    }

    /// Why a journal the typed reader cannot read is refused: its format version, when that is
    /// what is wrong with it (a newer file, a value that is not a version; an older one is
    /// brought up), else the reader's own sentence, as it always was.
    fn refused(text: &str, error: serde_json::Error) -> Result<Journal, String> {
        if let Ok(probe) = serde_json::from_str::<VersionProbe>(text)
            && let Read::Older(from) = read_version(probe.gamecraft_journal.as_ref())?
        {
            return Journal::brought_up(text, from);
        }
        Err(format!("the journal is not valid: {error}"))
    }

    /// A journal of an older format version, brought up on read: the whole file as a value,
    /// the format's steps ([`JOURNAL_FILE_FORMAT`]), then read as the current version. No
    /// version older than the one this engine writes exists, so no file takes this path today.
    fn brought_up(text: &str, from: u32) -> Result<Journal, String> {
        let invalid = |why: String| format!("the journal is not valid: {why}");
        let value: Value = serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
        let Value::Object(mut map) = value else {
            return Err(invalid("a journal is a JSON object".into()));
        };
        JOURNAL_FILE_FORMAT
            .migrate(&mut map, from)
            .map_err(|e| e.to_string())?;
        let file: JournalFile =
            serde_json::from_value(Value::Object(map)).map_err(|e| invalid(e.to_string()))?;
        Journal::read_file(file)
    }

    /// The entries whose tick is within `from_tick..=to_tick`, with their index, at most
    /// `limit`; and how many matched in all.
    pub fn select(
        &self,
        from_tick: Option<u64>,
        to_tick: Option<u64>,
        limit: usize,
    ) -> (Vec<Value>, usize) {
        let matching = self.entries.iter().enumerate().filter(|(_, e)| {
            from_tick.is_none_or(|t| e.tick >= t) && to_tick.is_none_or(|t| e.tick <= t)
        });
        let mut total = 0usize;
        let mut out = Vec::new();
        for (index, entry) in matching {
            total += 1;
            if out.len() < limit
                && let Ok(Value::Object(mut map)) = serde_json::to_value(entry)
            {
                map.insert("index".into(), json!(index));
                out.push(Value::Object(map));
            }
        }
        (out, total)
    }

    /// Runs the journal again: a new session on the embedded world, `sim.start`, then every
    /// entry in order, comparing the tick it was recorded at and the state hash after it.
    ///
    /// With `to_tick` the replay stops when the simulation reaches that tick, before the
    /// commands recorded at it (a `sim.step` that crosses it is cut short), and the final
    /// state is not compared. The first difference is kept in [`Replay::divergence`]; the
    /// replay goes on after it, so the session ends where the journal ends. An error only
    /// when the simulation cannot start at all.
    ///
    /// The bare session gets what the journal keeps of the packs handed over first
    /// ([`Journal::session_of`]), so the shots fly their recorded rounds, an effect and a road
    /// name what they named, and a behaviour decides with the graph it had.
    pub fn replay(&self, to_tick: Option<u64>) -> Result<Replay, CommandError> {
        self.replay_in(self.session_of(self.world.clone()), to_tick)
    }

    /// A new session on `world`, handed what the journal keeps of the packs: the ammunition
    /// catalog, the effect presets, the kinds of road marking and the state machines.
    pub(crate) fn session_of(&self, world: World) -> Session {
        let mut session = Session::new(world);
        session.set_ammo_catalog(self.ammo.clone());
        session.set_effect_presets(self.presets.clone());
        session.set_marking_catalog(self.markings.clone());
        session.set_graphs(self.graphs.to_vec());
        session
    }

    /// [`Self::replay`] in `session`: a new one the host set up on the journal's world with
    /// what it hands a simulation and a journal does not embed (the measured models and
    /// sockets: `Session::set_model_nodes`). The catalog is left as the host set it: one that
    /// hands none can give the journal's own with `Session::set_ammo_catalog`. The simulation
    /// is started in it here; the session is given back in the [`Replay`], still playing.
    pub fn replay_in(
        &self,
        mut session: Session,
        to_tick: Option<u64>,
    ) -> Result<Replay, CommandError> {
        session.run("sim.start", &json!({}))?;
        Ok(self.replay_entries(session, 0, to_tick))
    }

    pub(crate) fn replay_entries(
        &self,
        mut session: Session,
        skip: usize,
        to_tick: Option<u64>,
    ) -> Replay {
        let mut divergence: Option<Divergence> = None;
        let (mut entries_run, mut hashes_checked) = (0usize, 0usize);
        for (index, entry) in self.entries.iter().enumerate().skip(skip) {
            let tick = current_tick(&session);
            if let Some(limit) = to_tick
                && (tick >= limit || entry.tick >= limit)
            {
                break;
            }
            if entry.tick != tick {
                note(
                    &mut divergence,
                    Divergence {
                        entry: Some(index),
                        tick,
                        message: format!(
                            "entry {index} (`{}`) was recorded at tick {}, but the replay reached it \
                         at tick {tick}",
                            crate::spec::excerpt(&entry.command),
                            entry.tick
                        ),
                    },
                );
            }
            let mut params = entry.params.clone();
            let mut cut = false;
            if let (Some(limit), Some(end)) = (to_tick, entry.end_tick)
                && entry.command == "sim.step"
                && end > limit
            {
                params = json!({"ticks": limit.saturating_sub(tick)});
                cut = true;
            }
            entries_run += 1;
            let result = if entry.command == "sim.load" {
                Err(crate::error::bad("sim.load cannot be a journal entry"))
            } else {
                session.run(&entry.command, &params)
            };
            if let Err(e) = result {
                note(
                    &mut divergence,
                    Divergence {
                        entry: Some(index),
                        tick,
                        message: format!(
                            "entry {index} (`{}` at tick {}) failed in the replay: {e}",
                            crate::spec::excerpt(&entry.command),
                            entry.tick
                        ),
                    },
                );
                continue;
            }
            if cut {
                break;
            }
            let after = current_tick(&session);
            if let Some(end) = entry.end_tick
                && end != after
            {
                note(
                    &mut divergence,
                    Divergence {
                        entry: Some(index),
                        tick: after,
                        message: format!(
                            "entry {index} (`{}` from tick {}) ended at tick {after}; it was \
                         recorded ending at tick {end}",
                            crate::spec::excerpt(&entry.command),
                            entry.tick
                        ),
                    },
                );
            }
            if let Some(recorded) = &entry.hash {
                let replayed = current_hash(&session);
                if *recorded == replayed {
                    if divergence.is_none() {
                        hashes_checked += 1;
                    }
                } else {
                    note(
                        &mut divergence,
                        Divergence {
                            entry: Some(index),
                            tick: after,
                            message: format!(
                                "the state hash diverges at tick {after}: after entry {index} (`{}` \
                             at tick {}{}) the journal has {recorded}, the replay {replayed}",
                                crate::spec::excerpt(&entry.command),
                                entry.tick,
                                entry
                                    .end_tick
                                    .map(|e| format!(" to tick {e}"))
                                    .unwrap_or_default()
                            ),
                        },
                    );
                }
            }
        }
        let tick = current_tick(&session);
        let hash = current_hash(&session);
        if to_tick.is_none()
            && let Some(end) = &self.end
        {
            if end.tick != tick || end.hash != hash {
                note(
                    &mut divergence,
                    Divergence {
                        entry: None,
                        tick,
                        message: format!(
                            "the replay ends at tick {tick} with hash {hash}; the journal ends at \
                         tick {} with hash {}",
                            end.tick, end.hash
                        ),
                    },
                );
            } else if divergence.is_none() {
                hashes_checked += 1;
            }
        }
        Replay {
            session,
            tick,
            hash,
            entries_run,
            hashes_checked,
            divergence,
        }
    }

    /// The journal as the answer of `journal.get`: a page of entries and the summary.
    pub(crate) fn summary(
        &self,
        recording: bool,
        end: Option<&JournalEnd>,
        entries: Vec<Value>,
        total: usize,
    ) -> Value {
        let mut out = Map::new();
        out.insert("recording".into(), json!(recording));
        out.insert("world".into(), json!(self.world.name));
        out.insert("entry_count".into(), json!(self.entries.len()));
        out.insert("matched".into(), json!(total));
        out.insert("entries".into(), Value::Array(entries));
        out.insert(
            "final".into(),
            serde_json::to_value(end).unwrap_or(Value::Null),
        );
        out.insert("truncated".into(), json!(self.truncated));
        out.insert("started_from".into(), json!(self.started_from));
        Value::Object(out)
    }
}

/// The kinds of road marking the packs gave `world` ([`World::set_marking_catalog`]).
pub(crate) fn pack_markings(world: &World) -> Vec<MarkingKind> {
    let ids = world.pack_marking_ids();
    let kinds = ids.iter().filter_map(|id| world.marking_kind(id));
    kinds.cloned().collect()
}

/// Keeps `d` when no difference was found before.
fn note(slot: &mut Option<Divergence>, d: Divergence) {
    if slot.is_none() {
        *slot = Some(d);
    }
}

fn current_tick(session: &Session) -> u64 {
    session.live().map_or(0, gamecraft_sim::Sim::tick)
}

fn current_hash(session: &Session) -> String {
    session
        .live()
        .map_or_else(String::new, |sim| hash_text(sim.state_hash()))
}
