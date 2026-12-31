//! Save and resume a simulation at a journal boundary.

use crate::error::{CommandError, bad, failed};
use crate::journal::{Journal, JournalEnd, JournalStart, Replay, hash_text, records};
use crate::params::Params;
use crate::save::{SAVE_FORMAT, Save};
use crate::session::{Handler, Registration, Session};
use crate::spec::{CommandSpec, ParamType as T, param, spec};
use gamecraft_world::Measure;
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) const SPECS: &[Registration] = &[
    Registration {
        spec: save_spec,
        handler: Handler::Play(save),
    },
    Registration {
        spec: load_spec,
        handler: Handler::Play(load),
    },
];

/// Upper bound on the work claimed by a checkpoint's command history (ten hours at 60 Hz).
const MAX_RESTORE_TICKS: u64 = 10 * 60 * 60 * gamecraft_sim::TICK_HZ as u64;

fn save_spec() -> CommandSpec {
    spec(
        "sim.save",
        "Save play",
        "Returns a checkpoint of the running simulation at the current tick, including the \
         world, inputs and journal. The host can write it to a file.",
        vec![],
        "{gamecraft_save, world, tick, time_s, inputs, hash, journal}",
        json!({}),
    )
    .play()
}

fn load_spec() -> CommandSpec {
    let world = json!({
        "gamecraft": 1, "name": "Example", "seed": 0, "terrain": null,
        "next_entity_id": 1, "entities": [],
        "environment": {
            "cloud_cover": 0.3, "day_of_year": 172, "latitude_deg": 50.85,
            "mist": 0.0, "rain": 0.0, "time_of_day_h": 14.0,
            "wind_direction_deg": 250.0, "wind_speed_mps": 3.0
        }
    });
    let hash = "c814bfcf6a67a838";
    spec(
        "sim.load",
        "Resume play",
        "Loads the JSON object returned by sim.save and resumes play at its tick. \
         The host can read it from a path. A rejected checkpoint leaves the session unchanged.",
        vec![
            param(
                "save",
                T::Object,
                "The complete checkpoint returned by sim.save.",
            )
            .required(),
        ],
        "{tick, hash}",
        json!({"save": {
            "gamecraft_save": SAVE_FORMAT, "world": world, "tick": 0,
            "time_s": 0.0, "inputs": {}, "hash": hash,
            "journal": {"gamecraft_journal": 1, "world": world, "entries": [],
                        "final": {"tick": 0, "hash": hash}},
        }}),
    )
    .play()
}

fn save(session: &mut Session, _p: Params<'_>) -> Result<Value, CommandError> {
    let sim = session
        .live()
        .ok_or_else(|| failed("start playing before saving"))?;
    let journal = session
        .journal()
        .ok_or_else(|| failed("the simulation has no journal"))?;
    if journal.truncated {
        return Err(failed(journal.cut_short_sentence()));
    }
    if let Some(epoch) = &journal.epoch {
        return Err(failed(format!(
            "this run's journal is epoch {} (from tick {}): a save holds the history from tick \
             0, and the epochs before it were written away; replay the epochs in order instead \
             (`gamecraft-cli replay EPOCH0 EPOCH1 ...`)",
            epoch.index, epoch.start.tick
        )));
    }
    if !sim.world().ammo_catalog().values().eq(&journal.ammo) {
        return Err(failed(
            "the host changed the ammunition catalog after play started",
        ));
    }
    if *sim.world().pack_materials() != journal.materials {
        return Err(failed(
            "the host changed the packs' materials after play started",
        ));
    }
    if session.play().graphs != journal.graphs {
        return Err(failed(
            "the host changed the packs' graphs after play started, so this run cannot be played \
             again from its start; a run begun now can be saved",
        ));
    }
    if sim.tick() > MAX_RESTORE_TICKS {
        return Err(failed(format!(
            "a checkpoint can cover up to {MAX_RESTORE_TICKS} ticks"
        )));
    }
    let end = JournalEnd {
        tick: sim.tick(),
        hash: hash_text(sim.state_hash()),
    };
    let mut prefix = journal.clone();
    prefix.started_from = None;
    let text = prefix.to_json_with_end(Some(&end)).map_err(failed)?;
    let history = serde_json::from_str(&text).map_err(failed)?;
    serde_json::to_value(Save::of(sim, history).map_err(failed)?).map_err(failed)
}

fn load(session: &mut Session, p: Params<'_>) -> Result<Value, CommandError> {
    let value = p.value("save").ok_or_else(|| bad("missing `save`"))?;
    let (checkpoint, mut journal, restored) = reconstruct(session, value)?;
    journal.started_from = Some(boundary(&checkpoint, &journal));
    session.resume_live(restored, journal);
    Ok(json!({"tick": checkpoint.tick, "hash": checkpoint.hash}))
}

fn invalid(why: impl std::fmt::Display) -> CommandError {
    bad(format!("invalid `save`: {why}"))
}

fn boundary(checkpoint: &Save, prefix: &Journal) -> JournalStart {
    JournalStart {
        entries: prefix.entries.len(),
        state: JournalEnd {
            tick: checkpoint.tick,
            hash: checkpoint.hash.clone(),
        },
    }
}

fn reconstruct(session: &Session, value: &Value) -> Result<(Save, Journal, Session), CommandError> {
    let host = session.document();
    // The format version first ([`crate::save::SAVE_FILE_FORMAT`]): a save of a newer engine
    // is refused by the framework's sentence, before anything else of it is read.
    let checkpoint = Save::read(value).map_err(invalid)?;
    let mut prefix = Journal::from_json(&checkpoint.journal.to_string()).map_err(invalid)?;
    if checkpoint.tick > MAX_RESTORE_TICKS || prefix.truncated || prefix.started_from.is_some() {
        return Err(invalid(
            "the journal must contain the complete history within the tick limit",
        ));
    }
    if prefix.end.as_ref() != Some(&boundary(&checkpoint, &prefix).state) {
        return Err(invalid(
            "tick or hash does not match the journal's final state",
        ));
    }

    let mut world = prefix.world.clone();
    // What the host measured of the model assets, as the host's world has it: the pieces
    // themselves, not a copy of every triangle.
    for what in [
        Measure::Bounds,
        Measure::Parts,
        Measure::Hulls,
        Measure::Meshes,
        Measure::Decompositions,
        Measure::Defaults,
        Measure::Sockets,
        Measure::Holds,
        Measure::Nodes,
        Measure::Clips,
    ] {
        world.share_measured(what, host.measured());
    }
    // A save of before markings were kept: the kinds there are now.
    if prefix.markings.is_empty() {
        prefix.markings = crate::journal::pack_markings(host);
    }
    if let Some(tiles) = host.heightmap()
        && world
            .terrain
            .as_ref()
            .is_some_and(|terrain| terrain.source.kind() == "heightmap")
    {
        world.set_heightmap(tiles.clone()).map_err(invalid)?;
    }

    let play = |prefix: &Journal| -> Result<Replay, CommandError> {
        let mut again = prefix.session_of(world.clone());
        again.keep_gaits(session.keeps_gaits());
        validate_history(&again, prefix, checkpoint.tick)?;
        again.set_journal_hashes(false);
        prefix.replay_in(again, None).map_err(invalid)
    };
    // A save without graphs was written before they were kept, or by a run that had none: with
    // those there are now, so that the run goes on with them, and else without any.
    let guessed = prefix.graphs.is_empty() && !session.pack_graphs().is_empty();
    if guessed {
        prefix.graphs = session.pack_graphs();
    }
    let mut played = play(&prefix);
    if guessed && !matches!(&played, Ok(replay) if replay.divergence.is_none()) {
        prefix.graphs = Arc::default();
        played = play(&prefix);
    }
    let replay = played?;
    if let Some(divergence) = &replay.divergence
        && guessed
    {
        return Err(invalid(format!(
            "it does not hold the packs' graphs (an older engine wrote it) and plays as it did \
             neither with those there are now, which may have changed since, nor without: {}",
            divergence.message
        )));
    }
    if let Some(divergence) = replay.divergence {
        return Err(invalid(divergence.message));
    }
    let sim = replay
        .session
        .live()
        .ok_or_else(|| invalid("replay did not start playing"))?;
    let actual = Save::of(sim, Value::Null).map_err(invalid)?;
    if actual.world != checkpoint.world {
        return Err(invalid("world does not match the replayed state"));
    }
    if actual.time_s.to_bits() != checkpoint.time_s.to_bits() || actual.inputs != checkpoint.inputs
    {
        return Err(invalid("clock or inputs do not match the replayed state"));
    }
    Ok((checkpoint, prefix, replay.session))
}

fn validate_history(
    session: &Session,
    prefix: &Journal,
    end_tick: u64,
) -> Result<(), CommandError> {
    let mut tick = 0;
    for (index, entry) in prefix.entries.iter().enumerate() {
        crate::journal::walked(1);
        let Some(spec) = session.spec(&entry.command) else {
            return Err(invalid(format!(
                "journal entry {index} has an unknown command"
            )));
        };
        if !records(&entry.command, spec.scope) {
            return Err(invalid(format!(
                "journal entry {index} cannot run `{}`",
                entry.command
            )));
        }
        let params = spec.check(&entry.params).map_err(invalid)?;
        if entry.tick != tick {
            return Err(invalid(format!(
                "journal entry {index} has the wrong starting tick"
            )));
        }
        if entry.command == "sim.step" {
            let before = tick;
            tick += u64::from(crate::play_cmds::step_ticks(Params::new(params)).map_err(invalid)?);
            // In a world that steps on its input a step may give no tick, when no input
            // record changed: it ends where it began (`docs/design/turns.md`).
            if entry.end_tick == Some(before) && session.current_world().view.turn_based {
                tick = before;
            }
            if tick > end_tick || entry.end_tick != Some(tick) {
                return Err(invalid(format!(
                    "journal entry {index} has the wrong ending tick"
                )));
            }
        }
        // An undo takes a turn-based world back exactly the turns it names
        // (`docs/design/turns.md`): the ticks it steps back are the ones it gave back.
        if entry.command == "sim.undo" {
            let turns = Params::new(params)
                .u64("turns")
                .map_err(invalid)?
                .unwrap_or(1);
            tick = tick.checked_sub(turns).ok_or_else(|| {
                invalid(format!(
                    "journal entry {index} undoes {turns} turns the run never stepped"
                ))
            })?;
        }
    }
    if tick != end_tick {
        return Err(invalid("journal does not reach the checkpoint tick"));
    }
    Ok(())
}

impl Journal {
    /// Reconstructs a checkpoint and checks only the journal entries after its boundary.
    pub fn replay_from(&self, save: &Value, to_tick: Option<u64>) -> Result<Replay, CommandError> {
        self.replay_from_in(Session::new(self.world.clone()), save, to_tick)
    }

    /// Like [Self::replay_from], using the host session's measured assets and heightmap samples.
    pub fn replay_from_in(
        &self,
        host: Session,
        save: &Value,
        to_tick: Option<u64>,
    ) -> Result<Replay, CommandError> {
        let (checkpoint, prefix, mut session) = reconstruct(&host, save)?;
        let mark = boundary(&checkpoint, &prefix);
        if to_tick.is_some_and(|tick| tick < checkpoint.tick) {
            return Err(invalid("requested replay tick precedes the checkpoint"));
        }
        if self.world.to_json().map_err(invalid)? != prefix.world.to_json().map_err(invalid)?
            || self.ammo != prefix.ammo
            || (!self.graphs.is_empty() && self.graphs != prefix.graphs)
            || self.entries.get(..mark.entries) != Some(prefix.entries.as_slice())
        {
            // The cards are compared by what each says, not by the text of its `meta`
            // (`AmmoMeta`): a save is a JSON value, which does not keep the text.
            return Err(invalid(format!(
                "it is no checkpoint of this journal: its world, its ammunition catalog, \
                 its graphs or its first {} entries are not those of this journal; replay the journal the save was \
                 made from",
                mark.entries
            )));
        }
        session.set_journal_hashes(host.journal_hashes());
        let mut history = prefix;
        history.started_from = Some(mark.clone());
        session.set_resumed_journal(history);
        Ok(self.replay_entries(session, mark.entries, to_tick))
    }
}
