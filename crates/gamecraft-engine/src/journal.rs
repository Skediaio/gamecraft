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
//! 2026-12-26, and the materials the packs give (`materials`), since 2026-12-31. A run plays on
//! what the packs said when it began, whatever they say when it is replayed or its save is
//! loaded. The measured models and sockets are still the host's to hand again
//! ([`Journal::replay_in`]).
//!
//! What a run's scripts read of the player's records is part of the run too (2026-12-28,
//! `design/records.md`, *A save*): every read a trigger or a script makes (`record`,
//! `has_record`) is kept with the entry it was made in ([`JournalEntry::reads`], and
//! [`Journal::start_reads`] for those that waited for the start), and a replay answers the
//! scripts from those reads, never from the store.

use crate::error::CommandError;
use crate::session::Session;
use gamecraft_project::graphs::GraphOf;
use gamecraft_world::format::{Format, Read};
use gamecraft_world::statemachine::Machine;
use gamecraft_world::{Ammo, FromPacks, MarkingKind, Material, World};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

/// Most reads of records one journal keeps, those of its start and of its entries together
/// ([`MAX_JOURNAL_ENTRIES`] counts entries, not reads). A read is kept only when it says
/// something new, so a rule that reads the same record every tick for hours keeps one; what
/// reaches this is a record changed from outside the run again and again (a host's
/// `Session::set_records`, a menu's Load) or a script writing another value each tick. Past it
/// the journal is cut short as past its entries ([`CutShort::Reads`]): the run can no longer
/// be saved, and `journal.get` says why.
pub const MAX_JOURNAL_READS: usize = 100_000;

/// Whether a count of further reads is zero, so it is not written.
fn none(n: &u32) -> bool {
    *n == 0
}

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

/// Why a journal was cut short ([`Journal::truncated`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutShort {
    /// Past [`MAX_JOURNAL_ENTRIES`]: the commands sent from outside are no longer recorded.
    Entries,
    /// Past [`MAX_JOURNAL_READS`]: what the scripts read of records that said something new
    /// is no longer kept, and without it a replay goes another way.
    Reads,
}

/// With the per-entry hashes off ([`crate::Session::set_journal_hashes`]), the journal still
/// records a state hash on the first entry that ends past a multiple of this many ticks, and
/// one for the end when it is read, saved or stopped: a replay then still compares state.
pub const CHECKPOINT_TICKS: u64 = 600;

/// The play commands a journal records, besides every world command: those that change the
/// simulation's state (an input, a shot, a body moved, a seat taken or left, an order to
/// drive, a step).
pub const RECORDED_PLAY_COMMANDS: [&str; 38] = [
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
    "burst.set_off",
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
    "body.take",
    "body.release",
    "body.treat",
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

thread_local! {
    /// Entries of journals the walks over them looked at on this thread ([`entries_walked`]).
    static ENTRIES_WALKED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Counts `n` entries a walk over the entries of a journal looked at ([`entries_walked`]).
pub(crate) fn walked(n: usize) {
    ENTRIES_WALKED.with(|count| count.set(count.get().saturating_add(n as u64)));
}

/// How many entries of journals were walked over on this thread since it started: every
/// entry a walk in this crate looks at counts once, whether it counts the reads of a file
/// (`Journal::count_reads`), writes one ([`Journal::to_json`]), selects entries
/// ([`Journal::select`]), replays them (`Journal::replay_entries`) or checks the history a
/// save resumes from (`sim.load`). A measure for tests that assert a command costs work in
/// proportion to what it does and not to how long the run went on (AGENTS.md rule 18): the
/// count of reads is kept running ([`Journal::record_reads`]), so the 200,000th command of a
/// run walks none. It never affects a journal and is not part of any state.
pub fn entries_walked() -> u64 {
    ENTRIES_WALKED.with(std::cell::Cell::get)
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
    /// The records a script of the run read while the command ran, in the order it first
    /// read each new value of one ([`RecordRead`]); absent when it read none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<RecordRead>,
}

/// One read of a record by a script of the run (`record("name")` or `has_record("name")` in
/// a trigger or a script): what it read, `None` when there was no such record. Only the name
/// and the value are kept, and only of the records a script read: a record the run never
/// read is not in a journal or a save.
///
/// A read is kept only when it says something new: the first of a name in the run, and each
/// later one whose value differs from what the run last read or wrote of that name
/// ([`RecordGate::known`]). A read of the same value is not kept, only counted
/// ([`RecordRead::after`]): how many reads of the record came before this one in the entry
/// it was kept in, so the replay knows at which read the change applies, also when a host
/// changed the record from outside in the middle of an entry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordRead {
    /// The record's name.
    pub name: String,
    /// Its value as the script read it; `null` when there was no such record.
    pub value: Option<f64>,
    /// How many reads of the record this entry made before this one; absent when none.
    #[serde(default, skip_serializing_if = "none")]
    pub after: u32,
}

/// How a script's read of a record is answered while a command runs. One per session
/// ([`crate::session::Session::record_gate`]), shared with every host its expressions are
/// evaluated against, so that the reads of a command are kept in their order whoever
/// evaluated them.
#[derive(Debug, Default)]
pub(crate) struct RecordGate {
    /// The way of the command being run.
    pub how: How,
    /// The reads kept for the command being run, for its entry ([`How::Kept`]): those that
    /// said something new.
    pub kept: Vec<RecordRead>,
    /// How many reads of each record the command being run made so far ([`RecordRead::after`]).
    pub seen: BTreeMap<String, u32>,
    /// What the run last read or wrote of each record it read, `None` for one that was not
    /// there: what a read is compared with, and what a replay answers from. Kept over the
    /// entries of the run.
    pub known: BTreeMap<String, Option<f64>>,
    /// The first read of a replay that the run's reads did not answer, as a sentence; said
    /// with the divergence when one is found.
    pub hint: Option<String>,
}

/// The way of a command: what a read of a record goes.
#[derive(Debug, Default, PartialEq)]
pub(crate) enum How {
    /// Nothing is kept: no command that a journal records runs, or there is no journal to
    /// keep it in. A read is the store's and goes no further.
    #[default]
    Open,
    /// A run with a journal, inside a command it records: a read that says something new is
    /// kept for the entry ([`crate::session::Session::record`]), the others are counted.
    Kept,
    /// A replay: the reads the run kept while this entry ran. The next kept read of a record
    /// applies at the read the run kept it at ([`RecordRead::after`]); until then every read
    /// of it gets what the run last read of it. The store is not asked.
    Again {
        /// The run's reads of the entry.
        reads: Vec<RecordRead>,
        /// Per record, the index in `reads` of its next kept read, and how many reads of it
        /// the replay made so far in this entry.
        at: BTreeMap<String, (usize, u32)>,
        /// The tick the entry was recorded at, for the sentence.
        tick: u64,
    },
}

impl RecordGate {
    /// The gate for the entry of a replay: its reads, per record the first kept one.
    fn again(reads: Vec<RecordRead>, tick: u64) -> RecordGate {
        let mut at: BTreeMap<String, (usize, u32)> = BTreeMap::new();
        for (index, read) in reads.iter().enumerate() {
            at.entry(read.name.clone()).or_insert((index, 0));
        }
        RecordGate {
            how: How::Again { reads, at, tick },
            ..RecordGate::default()
        }
    }

    /// A script reads the record `name`; `store` is what the session's store says now. A
    /// run answers from the store and keeps the read when it says something new; a replay
    /// answers from what the run read, and notes a read the run did not make
    /// ([`RecordGate::hint`]).
    pub(crate) fn read(&mut self, name: &str, store: &BTreeMap<String, f64>) -> Option<f64> {
        match &mut self.how {
            How::Open => store.get(name).copied(),
            How::Kept => {
                let value = store.get(name).copied();
                let seen = self.seen.entry(name.to_owned()).or_default();
                if self.known.get(name) != Some(&value) {
                    // Something new: kept, with where in the entry it applies, and what the
                    // run last read of it.
                    self.kept.push(RecordRead {
                        name: name.to_owned(),
                        value,
                        after: *seen,
                    });
                    self.known.insert(name.to_owned(), value);
                }
                *seen = seen.saturating_add(1);
                value
            }
            How::Again { reads, at, tick } => {
                let (next, seen) = at.entry(name.to_owned()).or_insert((usize::MAX, 0));
                // The run's next kept read of it applies at the read it was kept at, or once
                // the replay read past it (it went another way, but the change is the run's).
                if let Some(read) = reads.get(*next)
                    && *seen >= read.after
                {
                    *next = reads
                        .iter()
                        .enumerate()
                        .skip(next.saturating_add(1))
                        .find(|(_, later)| later.name == name)
                        .map_or(usize::MAX, |(index, _)| index);
                    *seen = seen.saturating_add(1);
                    self.known.insert(name.to_owned(), read.value);
                    return read.value;
                }
                *seen = seen.saturating_add(1);
                let value = self.known.get(name).copied().flatten();
                if !self.known.contains_key(name) {
                    // The run never read it here: the replay went another way, or the run
                    // was written before reads were kept.
                    self.hint.get_or_insert_with(|| {
                        format!(
                            "the replay reads record `{name}` at tick {tick} where the save holds \
                             no read of it: either the replay went another way before, or the save \
                             was written before a journal kept what its scripts read, so it cannot \
                             be given what it read then"
                        )
                    });
                }
                value
            }
        }
    }

    /// A script of the run offered a value to the record `name`, and it is `now` now
    /// (`None`: taken away): what the run last read or wrote of it moves with it, so that a
    /// read after the write says nothing new, and a replay's next read of it gets `now`. Only
    /// for a write inside a recorded command ([`crate::session::Session::record_written`]).
    pub(crate) fn written(&mut self, name: &str, now: Option<f64>) {
        self.known.insert(name.to_owned(), now);
    }

    /// What is left of a replay's entry: the run kept a read of a record the replay never
    /// came to, as a sentence for the divergence.
    pub(crate) fn leftover(&self) -> Option<String> {
        let How::Again { reads, at, tick } = &self.how else {
            return None;
        };
        at.iter().find_map(|(name, (next, _))| {
            let read = reads.get(*next)?;
            Some(format!(
                "the run's scripts read record `{name}` as {} at tick {tick} where the replay \
                 read no further read of it",
                read.value.map_or("absent".to_owned(), |v| v.to_string())
            ))
        })
    }
}

/// The gate, locked; a poisoned lock still guards a whole gate, which is replaced whole and
/// never read half-way.
pub(crate) fn lock(gate: &Mutex<RecordGate>) -> MutexGuard<'_, RecordGate> {
    gate.lock().unwrap_or_else(|e| e.into_inner())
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
    /// The materials the host handed over ([`World::set_material_catalog`]): those the world's
    /// surfaces and what the entries place may be made of. Empty when the host handed none.
    pub materials: BTreeMap<String, Material>,
    /// The kinds of road marking the host handed over ([`World::set_marking_catalog`]): those a
    /// `road.add` of the entries may name. Empty when the host handed none.
    pub markings: Vec<MarkingKind>,
    /// The state machines of the packs the host handed over ([`Session::set_graphs`]): those
    /// the behaviours of the run decide with. Empty when the host handed none.
    pub graphs: Arc<Vec<GraphOf>>,
    /// The records the triggers and scripts that waited for the start read, in their order
    /// ([`RecordRead`]). Empty when none read one.
    pub start_reads: Vec<RecordRead>,
    /// How many reads of records this journal keeps, those of its start and of its entries
    /// together ([`MAX_JOURNAL_READS`]), kept running ([`Journal::record_reads`]): it is
    /// asked at every recorded command, and the journal of an hour holds 216,000 entries.
    pub(crate) reads_count: usize,
    /// The recorded commands, in order.
    pub entries: Vec<JournalEntry>,
    /// The tick and hash after the last entry (after `sim.start` when there is none).
    pub end: Option<JournalEnd>,
    /// Commands were left out because the journal was full ([`MAX_JOURNAL_ENTRIES`]).
    pub truncated: bool,
    /// Why ([`CutShort`]) when `truncated` is set.
    pub cut_short: Option<CutShort>,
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
    /// The packs' materials the host handed over; absent when the host handed none, as in a
    /// journal written before packs gave any.
    #[serde(default)]
    materials: BTreeMap<String, Material>,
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
    /// The records the triggers and scripts that waited for the start read; absent in a
    /// journal written before they were kept, and in one where none read a record.
    #[serde(default)]
    start_reads: Vec<RecordRead>,
    #[serde(default)]
    entries: Vec<JournalEntry>,
    #[serde(default, rename = "final")]
    end: Option<JournalEnd>,
    #[serde(default)]
    truncated: bool,
    /// Why it was cut short; absent in a file written before the reason was kept.
    #[serde(default)]
    cut_short: Option<CutShort>,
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
    /// The sentence of a run whose journal was cut short: that it cannot be saved or replayed
    /// to its end, and why ([`Journal::cut_short`]).
    pub fn cut_short_sentence(&self) -> String {
        match self.cut_short {
            Some(CutShort::Reads) => format!(
                "the journal was cut short past its reads of records ({MAX_JOURNAL_READS} kept \
                 ones; a rule that reads a record the run or a host changes again and again \
                 makes one a tick); this run cannot be saved"
            ),
            _ => "the journal was truncated; this run cannot be saved".to_owned(),
        }
    }

    /// An empty journal of a simulation started from `world`: it keeps the catalogs the host
    /// handed that world. The packs' graphs are no part of a world: [`Journal::graphs`].
    pub fn new(world: World) -> Journal {
        let ammo = world.ammo_catalog().values().cloned().collect();
        let presets = world.pack_effect_presets();
        let markings = pack_markings(&world);
        let materials = world.pack_materials().clone();
        Journal {
            started_from: None,
            world,
            ammo,
            presets,
            materials,
            markings,
            graphs: Arc::default(),
            start_reads: Vec::new(),
            reads_count: 0,
            entries: Vec::new(),
            end: None,
            truncated: false,
            cut_short: None,
            epoch: None,
        }
    }

    /// How many entries the run recorded through this journal: those of the epochs before it
    /// and its own.
    /// How many reads of records this journal keeps: those of its start and of its entries
    /// together ([`MAX_JOURNAL_READS`]). Kept running as entries and reads are added, so it
    /// costs the same at the 1,000th command as at the 200,000th ([`entries_walked`] counts
    /// what the commands walk); a file is counted once, as it is read.
    pub fn record_reads(&self) -> usize {
        self.reads_count
    }

    /// Counts the reads the file brought, once ([`Journal::record_reads`]).
    pub(crate) fn count_reads(&mut self) {
        walked(self.entries.len());
        self.reads_count = self.start_reads.len().saturating_add(
            self.entries
                .iter()
                .map(|entry| entry.reads.len())
                .sum::<usize>(),
        );
    }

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
            materials: self.materials.clone(),
            markings: self.markings.clone(),
            graphs: Arc::clone(&self.graphs),
            start_reads: Vec::new(),
            reads_count: 0,
            entries: Vec::new(),
            end: Some(end.clone()),
            truncated: false,
            cut_short: None,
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
    /// materials?: {...}, markings?: [...], graphs?: [...], entries: [...],
    /// final: {tick, hash}, truncated?}`, with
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
        if !self.materials.is_empty() {
            let materials = serde_json::to_string(&self.materials)
                .map_err(|e| format!("the journal's materials cannot be written: {e}"))?;
            out.push_str(&format!("\"materials\": {materials},\n"));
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
        if !self.start_reads.is_empty() {
            let reads = serde_json::to_string(&self.start_reads)
                .map_err(|e| format!("the journal's record reads cannot be written: {e}"))?;
            out.push_str(&format!("\"start_reads\": {reads},\n"));
        }
        out.push_str("\"entries\": [");
        walked(self.entries.len());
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
        if let Some(why) = self.cut_short {
            let why = serde_json::to_string(&why).unwrap_or_else(|_| "\"entries\"".to_owned());
            out.push_str(&format!(",\n\"cut_short\": {why}"));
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
        let mut journal = Journal::read_file(file)?;
        journal.count_reads();
        if journal.reads_count > MAX_JOURNAL_READS {
            return Err(format!(
                "the journal holds {} reads of records; at most {MAX_JOURNAL_READS} are allowed",
                journal.reads_count
            ));
        }
        Ok(journal)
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
        // The presets and the materials are the world's before it is checked: its effects and
        // its surfaces name them.
        let packs = FromPacks {
            presets: &file.presets,
            materials: Some(&file.materials),
        };
        let world = World::from_json_with(&world_text, packs)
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
            materials: file.materials,
            markings: file.markings,
            graphs: Arc::new(graphs),
            start_reads: file.start_reads,
            reads_count: 0,
            entries: file.entries,
            end: file.end,
            truncated: file.truncated,
            cut_short: file.cut_short,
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
        walked(self.entries.len());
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
    /// catalog, the effect presets, the kinds of road marking and the state machines. The
    /// materials `world` has already, as the journal's own ([`Journal::world`]) does: it could
    /// not be checked without them.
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
        // The scripts that wait for the start read what the run's read, in order
        // ([`How::Again`]); the entries' reads are handed over one entry at a time below.
        {
            let shared = session.record_gate();
            let mut gate = lock(&shared);
            let hint = std::mem::take(&mut gate.hint);
            *gate = RecordGate::again(self.start_reads.clone(), 0);
            gate.hint = hint;
        }
        session.run("sim.start", &json!({}))?;
        Ok(self.replay_entries(session, 0, to_tick))
    }

    pub(crate) fn replay_entries(
        &self,
        mut session: Session,
        skip: usize,
        to_tick: Option<u64>,
    ) -> Replay {
        let gate = session.record_gate();
        let mut divergence: Option<Divergence> = None;
        let (mut entries_run, mut hashes_checked) = (0usize, 0usize);
        for (index, entry) in self.entries.iter().enumerate().skip(skip) {
            walked(1);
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
            // What the run's scripts read while this entry ran: the replay's scripts read
            // the same, in order, and never the store.
            {
                let mut gate = lock(&gate);
                let hint = std::mem::take(&mut gate.hint);
                let known = std::mem::take(&mut gate.known);
                *gate = RecordGate::again(entry.reads.clone(), entry.tick);
                gate.hint = hint;
                gate.known = known;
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
            // A read the run made that the replay did not: the replay went another way. Said
            // with the divergence when one is found ([`Replay::divergence`]).
            let leftover = lock(&gate).leftover();
            if let Some(leftover) = leftover {
                lock(&gate).hint.get_or_insert(leftover);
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
        // A read of a record the replay could not answer as the run did goes with the
        // divergence, when there is one: alone it is none (a journal written before reads
        // were kept replays as it did, from no records at all).
        {
            let mut gate = lock(&gate);
            let hint = gate.hint.take();
            // The replayed session is a run's from now on, for whoever steps it on: its
            // scripts read the store again.
            gate.how = How::Open;
            if let Some(hint) = hint
                && let Some(found) = &mut divergence
            {
                found.message.push_str("; ");
                found.message.push_str(&hint);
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
        out.insert("cut_short".into(), json!(self.cut_short));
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

#[cfg(test)]
mod tests {
    use super::{How, RecordGate, RecordRead};
    use std::collections::BTreeMap;

    #[test]
    fn a_kept_change_applies_at_the_read_it_was_kept_at() {
        // A host changed the record inside one entry after the run's 30th read of it. The
        // run's reads: thirty of 100, then thirty of 55, in one entry; the entry keeps the
        // change with where it applies.
        let store = |v: f64| BTreeMap::from([("best_s".to_owned(), v)]);
        let mut run = RecordGate {
            how: How::Kept,
            ..RecordGate::default()
        };
        let mut made = Vec::new();
        for value in [100.0; 30].into_iter().chain([55.0; 30]) {
            run.read("best_s", &store(value));
            if run.kept.len() > made.len() {
                made.clone_from(&run.kept);
            }
        }
        assert_eq!(
            run.kept,
            vec![
                RecordRead {
                    name: "best_s".into(),
                    value: Some(100.0),
                    after: 0,
                },
                RecordRead {
                    name: "best_s".into(),
                    value: Some(55.0),
                    after: 30,
                },
            ]
        );
        // The replay, from no store at all, reads thirty 100 and then thirty 55.
        let mut again = RecordGate::again(run.kept.clone(), 0);
        let empty = BTreeMap::new();
        let read: Vec<Option<f64>> = (0..60).map(|_| again.read("best_s", &empty)).collect();
        assert_eq!(read[..30], [Some(100.0); 30]);
        assert_eq!(read[30..], [Some(55.0); 30]);
        assert!(again.hint.is_none(), "{:?}", again.hint);
        assert!(again.leftover().is_none(), "{:?}", again.leftover());
    }

    #[test]
    fn a_replay_that_reads_another_way_is_said() {
        // The replay reads a record the run kept nothing of: said once.
        let mut again = RecordGate::again(Vec::new(), 7);
        assert_eq!(again.read("gone", &BTreeMap::new()), None);
        let hint = again.hint.clone().expect("said");
        assert!(hint.contains("`gone`") && hint.contains("tick 7"), "{hint}");
        // The replay stops reading before the run's change: said at the end of the entry.
        let reads = vec![RecordRead {
            name: "best_s".into(),
            value: Some(5.0),
            after: 3,
        }];
        let mut again = RecordGate::again(reads, 9);
        again.known.insert("best_s".into(), Some(1.0));
        assert_eq!(again.read("best_s", &BTreeMap::new()), Some(1.0));
        let leftover = again.leftover().expect("left over");
        assert!(
            leftover.contains("`best_s`") && leftover.contains("tick 9"),
            "{leftover}"
        );
        // A replay that reads past where the change applied gets it anyway.
        let reads = vec![RecordRead {
            name: "best_s".into(),
            value: Some(5.0),
            after: 3,
        }];
        let mut again = RecordGate::again(reads, 9);
        again.known.insert("best_s".into(), Some(1.0));
        for _ in 0..5 {
            again.read("best_s", &BTreeMap::new());
        }
        assert_eq!(again.read("best_s", &BTreeMap::new()), Some(5.0));
        assert!(again.leftover().is_none());
    }

    #[test]
    fn a_run_s_own_write_says_nothing_new() {
        let store = |v: f64| BTreeMap::from([("best_s".to_owned(), v)]);
        let mut run = RecordGate {
            how: How::Kept,
            ..RecordGate::default()
        };
        run.read("best_s", &store(100.0));
        run.written("best_s", Some(80.0));
        run.read("best_s", &store(80.0));
        run.read("best_s", &store(80.0));
        assert_eq!(run.kept.len(), 1, "{:?}", run.kept);
        assert_eq!(run.seen.get("best_s"), Some(&3));
        // Taken away, and read as absent: the same to a script as what the write said, so
        // nothing new.
        run.written("best_s", None);
        assert_eq!(run.read("best_s", &BTreeMap::new()), None);
        assert_eq!(run.kept.len(), 1, "{:?}", run.kept);
        // Another value from outside the journal: kept, with where it applies in the entry.
        assert_eq!(run.read("best_s", &store(5.0)), Some(5.0));
        assert_eq!(run.kept.len(), 2, "{:?}", run.kept);
        assert_eq!(run.kept[1].value, Some(5.0));
        assert_eq!(run.kept[1].after, 4);
    }
}
