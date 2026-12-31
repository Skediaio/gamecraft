//! Running a scenario's triggers while playing (`docs/design/scenarios.md`, *Running*).
//!
//! The simulation detects `enter`, `leave`, `interact`, `time`, `timer`, `hit`, `down`,
//! `heard` and `vault` events during a tick; the
//! session adds `start` (on `sim.start`) and `var` (a variable changed). After each tick the
//! session hands every event, in order, to [`happen`]: each enabled trigger of the running
//! world that waits for it, whose references match and whose condition holds, runs its
//! commands in order as one all-or-nothing transaction on the running world: world commands,
//! `message.show`, `timer.start` and `timer.stop`, the music, a sound a command starts
//! (`sound.emit`) and the effect commands (`effect.emit`, `effect.burst`, `effect.stop`,
//! `effect.clear`). A trigger with
//! `once` is disabled when it has run successfully. Variables changed by a trigger's commands
//! are `var` events run in the same pass, depth first, at most [`MAX_TRIGGER_DEPTH`] deep.
//! A failing trigger leaves the world as it was before it and is reported, never fatal.
//!
//! The `if` of a trigger, and the parameters of its commands where a number, a boolean or a
//! text is expected, may be the text of an expression (`crate::expr`,
//! `docs/design/scenarios.md`, *Expressions*): it is evaluated when the event happens,
//! against the running world, through one evaluator made the first time a pass needs one.
//!
//! The `text` of a `message.show` inside a trigger is filled in when the step runs:
//! `{var:<name>}` becomes the variable's value (a text without quotes), `{who}` and
//! `{target}` the names of the event's entities (their id when nameless). A placeholder
//! without a value (an unknown variable, `{who}` of an event without one) stays as written
//! and is reported once per trigger and placeholder in the trigger errors; the trigger still
//! runs. Other braces are plain text. A step's parameter that is exactly `$who` or `$target`
//! is that entity's id, and the `text` of a `message.show` that is exactly `$report`, in a
//! trigger on a `report` event, is the report's words by key ([`crate::report_cmds`]).

use crate::error::CommandError;
use crate::expr::{Evaluator, MAX_EXPR_OPERATIONS, ScriptError};
use crate::session::Session;
use crate::spec::Scope;
use gamecraft_project::locale::Translate;
use gamecraft_project::palette::Role;
use gamecraft_sim::{Event, EventKind, Sim, SoundKind, TreatKind};
use gamecraft_world::{EntityId, EntityRef, ScriptWhen, Step, Trigger, VarValue, When, World};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Deepest chain of triggers fired by the commands of triggers.
pub(crate) const MAX_TRIGGER_DEPTH: usize = 32;
/// Most Rhai operations spent by all scripts during one simulation tick.
pub(crate) const MAX_SCRIPT_OPERATIONS_PER_TICK: u64 = 4 * MAX_EXPR_OPERATIONS;
/// Trigger errors kept for `sim.state`.
pub(crate) const MAX_TRIGGER_ERRORS: usize = 20;
/// Most events, and most fired triggers, one `sim.step` or `sim.start` answer lists; the
/// rest are counted.
pub(crate) const MAX_REPORTED: usize = 1000;
/// Events kept for `gm.overview`.
pub(crate) const MAX_RECENT_EVENTS: usize = 50;
/// Most messages showing at once; the oldest goes first.
pub(crate) const MAX_MESSAGES: usize = 100;
/// The command a trigger may run besides world commands, to talk to the players.
pub(crate) const MESSAGE_COMMAND: &str = "message.show";
/// The commands a trigger may run besides world commands: a message, starting or stopping
/// a timer, and playing or stopping the music (not simulation state: a game master starts the
/// alarm music, AGENTS.md rule 6); what seats a character in a vehicle, takes it out again,
/// orders a driver to drive, or mends a vehicle's hit zones (simulation state, as a world
/// command is); what offers a value to a record of the player's runs or takes one away
/// (`record_cmds.rs`: outside the world, the hash and the journal, since 2026-12-07); and what
/// puts a body somewhere else between two ticks, at rest or not: the reset of a car that
/// rolled (`body.teleport`, since 2026-12-07); and what puts a vehicle's parking brake on or
/// lets it go (`vehicle.park`, since 2026-12-22: a machine that works standing is parked as
/// its driver sits down); and what sets a vehicle that lies over back on its wheels
/// (`vehicle.right`, since 2026-12-24); and what makes a character apply a treatment to a zone
/// of a body between two ticks (`body.treat`, since 2026-12-30: a key treats through an action
/// and a trigger on it, `docs/design/ballistics.md`, *Treatment by one key*; the simulation
/// chooses the zone and the item, on every peer alike); and what sets off a burst
/// (`burst.set_off`, since 2026-12-31: a trap, a barrel that is shot).
pub(crate) const TRIGGER_PLAY_COMMANDS: [&str; 23] = [
    "message.show",
    "timer.start",
    "timer.stop",
    "anim.play",
    "anim.stop",
    "music.play",
    "music.stop",
    "sound.emit",
    "burst.set_off",
    "effect.emit",
    "effect.burst",
    "effect.stop",
    "effect.clear",
    "vehicle.enter",
    "vehicle.exit",
    "vehicle.repair",
    "vehicle.park",
    "vehicle.right",
    "ai.drive",
    "record.set",
    "record.remove",
    "body.teleport",
    "body.treat",
];

/// Whether a command of any scope may run inside a trigger's `do`.
pub(crate) fn runs_in_a_trigger(command: &str) -> bool {
    TRIGGER_PLAY_COMMANDS.contains(&command)
}

/// The commands a rule may run besides world commands, as a list for a refusal.
pub(crate) fn rule_commands() -> String {
    let mut names: Vec<String> = TRIGGER_PLAY_COMMANDS
        .iter()
        .map(|command| format!("`{command}`"))
        .collect();
    let last = names.pop().unwrap_or_default();
    if names.is_empty() {
        last
    } else {
        format!("{} or {last}", names.join(", "))
    }
}
/// The placeholder for the entity that caused the event.
pub(crate) const WHO: &str = "$who";
/// The placeholder for the entity the event was about.
pub(crate) const TARGET: &str = "$target";
/// The key of the entity in a parameter that names a slot, `{container, slot}`.
const CONTAINER: &str = "container";

/// The container of a parameter that names a slot, `{container, slot}` (`into` of an
/// `inventory.spawn`, `to` of an `inventory.move`): the one place below the top level where
/// [`WHO`] and [`TARGET`] stand for an entity. `None` for any other value.
pub(crate) fn slot_container(value: &Value) -> Option<&Value> {
    let slot = value.as_object()?;
    slot.keys()
        .all(|key| matches!(key.as_str(), CONTAINER | "slot"))
        .then(|| slot.get(CONTAINER))
        .flatten()
}
/// The placeholder for the words of a `report` event, by key: the whole `text` of a
/// `message.show` in a trigger on that event ([`crate::report_cmds`]).
pub(crate) const REPORT: &str = "$report";

/// Who a message is for (`message.show`'s `to`).
#[derive(Clone, Debug, PartialEq)]
pub enum Recipient {
    /// One character.
    Entity(EntityId),
    /// Every character with this tag (without the `tag:` prefix), as the tags are when read.
    Tag(String),
}

impl Recipient {
    /// Whether a message to this recipient is for `entity`.
    pub(crate) fn includes(&self, world: &World, entity: EntityId) -> bool {
        match self {
            Recipient::Entity(id) => *id == entity,
            Recipient::Tag(tag) => world.entity(entity).is_some_and(|e| e.has_tag(tag)),
        }
    }

    /// The characters it reaches now, in id order. `candidates` are the ids of the world's
    /// characters, in id order (the simulation's bodies), so no entity is searched for.
    pub(crate) fn characters(
        &self,
        world: &World,
        candidates: impl Iterator<Item = EntityId>,
    ) -> Vec<u64> {
        candidates
            .filter_map(|id| world.entity(id))
            .filter(|e| e.character().is_some() && self.includes(world, e.id))
            .map(|e| e.id.0)
            .collect()
    }
}

/// A line shown to the players.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Message {
    /// Which message this is since the session began, from 1: never given again, also not
    /// after a `sim.start` or a `sim.load`. What a host keeps to be given only those shown
    /// since it last looked ([`Session::messages_since`]).
    pub(crate) seq: u64,
    /// The words as shown when the message was shown; a message by key resolves them anew in
    /// the language in use whenever it is listed.
    pub(crate) text: String,
    /// The key and arguments the words came from (`message.show` with a text by key,
    /// `docs/design/locale.md`).
    pub(crate) by_key: Option<Keyed>,
    /// Who it is for; everyone when `None`.
    pub(crate) to: Option<Recipient>,
    /// What it is for, which colours it on the HUD (`message.show`'s `role`); `None`: the HUD's
    /// own colour.
    pub(crate) role: Option<Role>,
    pub(crate) shown_at_s: f64,
    pub(crate) until_s: f64,
    /// Shown while the tick is below this.
    pub(crate) until_tick: u64,
}

/// A message's text by key: the key and its arguments, as `message.show` gave them.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyed {
    /// The key in the language files (`notice.message`).
    pub key: String,
    /// The arguments the text names, each a short value.
    pub args: Vec<(String, Value)>,
}

impl Message {
    /// The words in the language `texts` gives: the message's own, or its key's.
    pub(crate) fn words(&self, texts: &dyn Translate) -> String {
        match &self.by_key {
            None => self.text.clone(),
            Some(keyed) => {
                let args: Vec<(&str, Value)> = keyed
                    .args
                    .iter()
                    .map(|(n, v)| (n.as_str(), v.clone()))
                    .collect();
                texts.text(&keyed.key, &args)
            }
        }
    }

    /// `{text, key?, args?, to, role?, recipients, shown_at_s, until_s}`: `to` is an id,
    /// `"tag:<tag>"` or null (everyone); `role` the role it was shown with, when it named one;
    /// `recipients` the characters of `world` it reaches, null for everyone. `characters` are
    /// the ids of the world's characters, in id order. `text` is in the language `texts`
    /// gives.
    pub(crate) fn to_json(
        &self,
        world: &World,
        characters: impl Iterator<Item = EntityId>,
        texts: &dyn Translate,
    ) -> Value {
        let (to, recipients) = match &self.to {
            None => (Value::Null, Value::Null),
            Some(r) => (
                match r {
                    Recipient::Entity(id) => json!(id.0),
                    Recipient::Tag(tag) => json!(format!("tag:{tag}")),
                },
                json!(r.characters(world, characters)),
            ),
        };
        let mut out = json!({
            "text": self.words(texts),
            "to": to,
            "recipients": recipients,
            "shown_at_s": self.shown_at_s,
            "until_s": self.until_s,
        });
        if let (Some(keyed), Value::Object(map)) = (&self.by_key, &mut out) {
            let args: Map<String, Value> = keyed.args.iter().cloned().collect();
            map.insert("key".into(), json!(keyed.key));
            map.insert("args".into(), Value::Object(args));
        }
        // The role, when the message named one: an answer without it stays as it was.
        if let (Some(role), Value::Object(map)) = (self.role, &mut out) {
            map.insert("role".into(), json!(role.name()));
        }
        out
    }

    /// Whether `entity` sees this message.
    pub(crate) fn is_for(&self, world: &World, entity: EntityId) -> bool {
        self.to.as_ref().is_none_or(|r| r.includes(world, entity))
    }

    /// This message as a host that shows it to players elsewhere reads it
    /// ([`ShownMessage`]): the words in the language `texts` gives, and the characters of
    /// `world` it reaches now, among `characters` (its characters' ids, in id order).
    pub(crate) fn shown(
        &self,
        world: &World,
        characters: &[EntityId],
        texts: &dyn Translate,
    ) -> ShownMessage {
        ShownMessage {
            seq: self.seq,
            text: self.words(texts),
            by_key: self.by_key.clone(),
            to: self.to.clone(),
            recipients: self.to.as_ref().map(|to| {
                to.characters(world, characters.iter().copied())
                    .into_iter()
                    .map(EntityId)
                    .collect()
            }),
            role: self.role,
            shown_at_s: self.shown_at_s,
            until_s: self.until_s,
            until_tick: self.until_tick,
        }
    }
}

/// A message shown to the players, as the host that carries it to players elsewhere reads
/// it (a network server: `gamecraft-net`). It is the session's presentation, like the
/// message itself: never in the world, the state hash or the journal.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownMessage {
    /// Which message this is since the session began, from 1: never given again, also not
    /// after a `sim.start` or a `sim.load`. A host that asks [`Session::messages_since`] keeps
    /// the newest it was given.
    pub seq: u64,
    /// The words, in the language in use when the host reads them.
    pub text: String,
    /// The key and arguments the words came from, for a message by key: a host shows them in
    /// its players' own languages.
    pub by_key: Option<Keyed>,
    /// Who it is for; everyone when `None`.
    pub to: Option<Recipient>,
    /// The characters of the running world it reaches now, in id order; `None` for everyone.
    pub recipients: Option<Vec<EntityId>>,
    /// What it is for, which colours it on the HUD (`message.show`'s `role`); `None`: the
    /// HUD's own colour.
    pub role: Option<Role>,
    /// When it was shown, seconds of the simulation.
    pub shown_at_s: f64,
    /// Until when, seconds of the simulation.
    pub until_s: f64,
    /// Shown while the simulation's tick is below this.
    pub until_tick: u64,
}

/// The events and fired triggers of one `sim.step` or `sim.start`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Report {
    pub(crate) events: Vec<Value>,
    pub(crate) fired: Vec<Value>,
    pub(crate) events_omitted: u64,
    pub(crate) fired_omitted: u64,
}

impl Report {
    /// Adds `events` and `fired` (and their omitted counts when any) to an answer.
    pub(crate) fn into_answer(self, answer: &mut Map<String, Value>) {
        answer.insert("events".into(), Value::Array(self.events));
        answer.insert("fired".into(), Value::Array(self.fired));
        if self.events_omitted > 0 {
            answer.insert("events_omitted".into(), json!(self.events_omitted));
        }
        if self.fired_omitted > 0 {
            answer.insert("fired_omitted".into(), json!(self.fired_omitted));
        }
    }
}

/// What the scenario keeps while playing, outside the world.
#[derive(Clone, Debug, Default)]
pub(crate) struct PlayLog {
    /// The packs' state machines this run decides with: those there were when it began, a
    /// loaded save's own, or what a host handed over since ([`crate::Session::set_graphs`]).
    /// The run's rather than the session's, so that a save plays on as it was played.
    pub(crate) graphs: std::sync::Arc<Vec<gamecraft_project::graphs::GraphOf>>,
    /// The effects playing ([`crate::effects`]).
    pub(crate) effects: crate::effects::EffectRing,
    /// Whether the running world changed since the standing emitters were last read.
    pub(crate) standing_dirty: bool,
    /// The entities with a standing emitter, kept level with the running world.
    pub(crate) standing: crate::effects::Standing,
    /// Messages showing.
    pub(crate) messages: Vec<Message>,
    /// The tick and operations spent by scripts in that tick.
    pub(crate) script_operations: Option<(u64, u64)>,
    /// The last [`MAX_TRIGGER_ERRORS`] failures, identified by trigger or script id.
    pub(crate) errors: VecDeque<Value>,
    /// How often each trigger ran successfully.
    pub(crate) fired_counts: BTreeMap<String, u64>,
    /// Variables changed by commands since their `var` events last ran.
    pub(crate) pending_vars: Vec<String>,
    /// (trigger, placeholder) of the message placeholders without a value reported so far.
    pub(crate) reported_placeholders: BTreeSet<(String, String)>,
    /// The answer being collected.
    pub(crate) report: Report,
    /// The last [`MAX_RECENT_EVENTS`] events, oldest first, for `gm.overview`.
    pub(crate) recent: VecDeque<Value>,
    /// The holes and dust where rounds hit or went through ([`crate::MarkRing`]): a picture's,
    /// never hashed.
    pub(crate) marks: crate::marks::MarkRing,
    /// How each character's body stood before the tick being stepped, for the marks a round
    /// leaves on a body that drops within that tick (`play_cmds::note_postures`). Scratch:
    /// refilled before every tick, never hashed.
    pub(crate) postures: Vec<(EntityId, gamecraft_sim::Posture)>,
    /// What the HUD's bindings remember of the last seconds: shots, hits, checks. Never
    /// hashed.
    pub(crate) hud: crate::hud_cmds::Memory,
    /// What the launchers did in the last [`SHOTS_KEPT_S`] of steps, oldest first
    /// ([`Self::note_shots`]): what a host without a window plays in its pictures
    /// ([`crate::Session::shots`]). Never hashed.
    pub(crate) shots: Vec<gamecraft_sim::Shots>,
    /// The `burst` events of the last tick any came in ([`crate::Session::bursts`]): what a
    /// server tells its clients. Never hashed.
    pub(crate) bursts: Vec<Event>,
    /// Those of them the window has not taken yet, in order and each once
    /// ([`crate::Session::take_shots`]): the window plays a shot as it comes, and takes it
    /// from the same list a picture is taken from. Let go of with the rest. Never hashed.
    pub(crate) shots_fresh: Vec<gamecraft_sim::Shots>,
    /// How each character moved, tick by tick, for the gait of a host without a window
    /// ([`crate::Session::gaits`]). Never hashed.
    pub(crate) gaits: crate::gait::Gaits,
    /// The last [`crate::report_cmds::REPORTS_KEPT`] `report` events, oldest first, as they
    /// were raised with their words by key and without a `text` (resolved when listed, in the
    /// language in use: `ai.reports`). Never hashed.
    pub(crate) reports: Vec<Value>,
    /// How many rules in a row led to the command that runs now: 0 outside a rule
    /// ([`crate::arrivals`]).
    pub(crate) rule_depth: usize,
}

/// How long the launchers' shots are kept for a picture: the kick of a shot is over in half a
/// second and the lever's clip in a quarter, and a picture is taken within that of the steps
/// it draws. As long as the window keeps its own.
pub(crate) const SHOTS_KEPT_S: f64 = 1.0;
/// Most shots kept, over every launcher: the oldest go for newer ones beyond this, so the
/// cost stays bounded whatever a firefight costs the simulation (256 is sixteen times the
/// flashes a picture shows at the same time, `gamecraft_render::MAX_FLASHES`).
pub(crate) const SHOTS_MAX: usize = 256;

impl PlayLog {
    /// A log nothing played in yet: the standing emitters of the world are not read.
    pub(crate) fn new() -> Self {
        Self {
            standing_dirty: true,
            ..Self::default()
        }
    }

    /// Keeps what the launchers did in a tick ([`gamecraft_sim::Sim::take_fired`]) for the
    /// pictures of a host without a window and for the window ([`Self::take_shots`]), and
    /// lets go of what is [`SHOTS_KEPT_S`] old or, beyond [`SHOTS_MAX`], oldest.
    pub(crate) fn note_shots(&mut self, fired: &[gamecraft_sim::Shots], now_s: f64) {
        self.shots.extend(fired.iter().cloned());
        self.shots_fresh.extend(fired.iter().cloned());
        let kept =
            |s: &gamecraft_sim::Shots| now_s - s.tick as f64 * gamecraft_sim::DT < SHOTS_KEPT_S;
        self.shots.retain(kept);
        self.shots_fresh.retain(kept);
        if self.shots.len() > SHOTS_MAX {
            let _ = self.shots.drain(..self.shots.len() - SHOTS_MAX);
        }
    }

    /// Keeps the `burst` events of a tick in the place of those before, when it had any.
    pub(crate) fn note_bursts(&mut self, events: &[Event]) {
        let mut went_off = events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Burst { .. }))
            .peekable();
        if went_off.peek().is_some() {
            self.bursts = went_off.cloned().collect();
        }
    }

    /// What the launchers did in the ticks stepped since the last call, in order and each
    /// once: the window's ([`crate::Session::take_shots`]).
    pub(crate) fn take_shots(&mut self) -> Vec<gamecraft_sim::Shots> {
        std::mem::take(&mut self.shots_fresh)
    }
}

/// Something triggers wait for.
#[derive(Clone, Debug, PartialEq)]
// `EventKind` is one wide value by design: it is handed on by value, never queued, and its
// `heard` event carries all a listener is told. That it is far wider than the others is no
// reason to box every event a trigger sees.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Happening {
    /// An event of the simulation.
    Sim(EventKind),
    /// A variable changed.
    Var(String),
    /// The simulation started.
    Start,
    /// A periodic script is due at the end of this tick.
    Tick,
}

impl Happening {
    fn name(&self) -> &'static str {
        match self {
            Happening::Sim(kind) => kind.name(),
            Happening::Var(_) => "var",
            Happening::Start => "start",
            Happening::Tick => "tick",
        }
    }

    fn to_json(&self, tick: u64) -> Value {
        match self {
            Happening::Sim(kind) => serde_json::to_value(Event {
                tick,
                kind: kind.clone(),
            })
            .unwrap_or(Value::Null),
            Happening::Var(name) => json!({"tick": tick, "event": "var", "name": name}),
            Happening::Start => json!({"tick": tick, "event": "start"}),
            Happening::Tick => json!({"tick": tick, "event": "tick"}),
        }
    }

    /// Whether a trigger's `when` is of this kind (references are matched later).
    fn same_kind(&self, when: &When) -> bool {
        match (self, when) {
            (Happening::Sim(EventKind::Enter { .. }), When::Enter { .. })
            | (Happening::Sim(EventKind::Leave { .. }), When::Leave { .. })
            | (Happening::Sim(EventKind::Interact { .. }), When::Interact { .. })
            | (Happening::Sim(EventKind::Entered { .. }), When::Entered { .. })
            | (Happening::Sim(EventKind::Exited { .. }), When::Exited { .. })
            | (Happening::Sim(EventKind::VehicleHit { .. }), When::VehicleHit { .. })
            | (Happening::Sim(EventKind::VehicleDisabled { .. }), When::VehicleDisabled { .. })
            | (Happening::Sim(EventKind::VehicleTyreFlat { .. }), When::VehicleTyreFlat { .. })
            | (Happening::Sim(EventKind::PlantFelled { .. }), When::PlantFelled { .. })
            | (Happening::Sim(EventKind::TrunkLanded { .. }), When::TrunkLanded { .. })
            | (Happening::Sim(EventKind::CameToFloor { .. }), When::CameToFloor { .. })
            | (Happening::Sim(EventKind::Spawned { .. }), When::Spawned { .. })
            | (Happening::Sim(EventKind::EntityBroken { .. }), When::EntityBroken { .. })
            | (Happening::Sim(EventKind::Burst { .. }), When::Burst { .. })
            | (Happening::Sim(EventKind::Hit { .. }), When::Hit { .. })
            | (Happening::Sim(EventKind::Down { .. }), When::Down { .. })
            | (Happening::Sim(EventKind::Died { .. }), When::Died { .. })
            | (Happening::Sim(EventKind::Revived { .. }), When::Revived { .. })
            | (Happening::Sim(EventKind::LimbLost { .. }), When::LimbLost { .. })
            | (Happening::Sim(EventKind::Reperfused { .. }), When::Reperfused { .. })
            | (Happening::Sim(EventKind::Heard { .. }), When::Heard { .. })
            | (Happening::Sim(EventKind::NavHeld { .. }), When::NavHeld { .. })
            | (Happening::Sim(EventKind::Contact { .. }), When::Contact { .. })
            | (Happening::Sim(EventKind::ContactLost { .. }), When::ContactLost { .. })
            | (Happening::Sim(EventKind::Report { .. }), When::Report { .. })
            | (Happening::Sim(EventKind::Penetrate { .. }), When::Penetrate { .. })
            | (Happening::Sim(EventKind::Ricochet { .. }), When::Ricochet { .. })
            | (Happening::Sim(EventKind::Fragment { .. }), When::Fragment { .. })
            | (Happening::Sim(EventKind::PlateFailed { .. }), When::PlateFailed { .. })
            | (Happening::Sim(EventKind::Spall { .. }), When::Spall { .. })
            | (Happening::Sim(EventKind::Splash { .. }), When::Splash { .. })
            | (Happening::Sim(EventKind::Fall { .. }), When::Fall { .. })
            | (Happening::Sim(EventKind::Dived { .. }), When::Dived { .. })
            | (Happening::Sim(EventKind::Surfaced { .. }), When::Surfaced { .. })
            | (Happening::Sim(EventKind::CameToRest { .. }), When::CameToRest { .. })
            | (Happening::Sim(EventKind::Vault { .. }), When::Vault { .. })
            | (Happening::Sim(EventKind::PickedUp { .. }), When::PickedUp { .. })
            | (Happening::Sim(EventKind::PutDown { .. }), When::PutDown { .. })
            | (Happening::Sim(EventKind::Thrown { .. }), When::Thrown { .. })
            | (Happening::Sim(EventKind::BodyTaken { .. }), When::BodyTaken { .. })
            | (Happening::Sim(EventKind::BodyReleased { .. }), When::BodyReleased { .. })
            | (Happening::Sim(EventKind::Wounded { .. }), When::Wounded { .. })
            | (Happening::Sim(EventKind::Bleeding { .. }), When::Bleeding { .. })
            | (Happening::Sim(EventKind::Treated { .. }), When::Treated { .. })
            | (
                Happening::Sim(EventKind::TreatmentInterrupted { .. }),
                When::TreatmentInterrupted { .. },
            )
            | (Happening::Sim(EventKind::Treating { .. }), When::Treating { .. })
            | (Happening::Sim(EventKind::TreatmentDropped { .. }), When::TreatmentDropped { .. })
            | (Happening::Sim(EventKind::Lamp { .. }), When::Lamp { .. })
            | (Happening::Sim(EventKind::Weapon { .. }), When::Weapon { .. })
            | (Happening::Sim(EventKind::ItemMoved { .. }), When::ItemMoved { .. })
            | (Happening::Sim(EventKind::ItemPicked { .. }), When::ItemPicked { .. })
            | (Happening::Sim(EventKind::DoorOpened { .. }), When::DoorOpened { .. })
            | (Happening::Sim(EventKind::DoorClosed { .. }), When::DoorClosed { .. })
            | (Happening::Sim(EventKind::DoorUnlocked { .. }), When::DoorUnlocked { .. })
            | (Happening::Sim(EventKind::TaskStarted { .. }), When::TaskStarted { .. })
            | (Happening::Sim(EventKind::TaskDone { .. }), When::TaskDone { .. })
            | (
                Happening::Sim(EventKind::DoorLockedRefused { .. }),
                When::DoorLockedRefused { .. },
            )
            | (Happening::Sim(EventKind::ItemDropped { .. }), When::ItemDropped { .. })
            | (Happening::Sim(EventKind::ItemThrown { .. }), When::ItemThrown { .. })
            | (Happening::Sim(EventKind::ItemLanded { .. }), When::ItemLanded { .. })
            | (Happening::Sim(EventKind::InventoryFailed { .. }), When::InventoryFailed { .. })
            | (Happening::Start, When::Start) => true,
            (Happening::Sim(EventKind::Action { name, .. }), When::Action { name: n, .. }) => {
                name == n
            }
            (Happening::Sim(EventKind::Timer { timer }), When::Timer { timer: t }) => timer == t,
            (
                Happening::Sim(EventKind::ClipEnded { clip, reason, .. }),
                When::ClipEnded {
                    clip: wanted,
                    reason: how,
                    ..
                },
            ) => {
                wanted.as_deref().is_none_or(|w| w == clip)
                    && how.as_deref().is_none_or(|w| w == reason.name())
            }
            (Happening::Sim(EventKind::Time { at_s }), When::Time { at_s: t }) => at_s == t,
            (Happening::Var(name), When::Var { name: n }) => name == n,
            _ => false,
        }
    }
}

/// The names of the variables that differ between `before` and `after`, in name order.
pub(crate) fn changed_vars(
    before: &BTreeMap<String, VarValue>,
    after: &BTreeMap<String, VarValue>,
) -> Vec<String> {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .cloned()
        .collect()
}

/// Starts collecting the answer of a `sim.step` or `sim.start`.
pub(crate) fn begin_report(session: &mut Session) {
    session.play_mut().report = Report::default();
}

/// Hands out the collected answer.
pub(crate) fn take_report(session: &mut Session) -> Report {
    std::mem::take(&mut session.play_mut().report)
}

/// Runs the `var` events of variables changed by commands since the last step, at `tick`.
/// From outside any command they are refused, as [`happen`] is.
pub(crate) fn run_pending(session: &mut Session, tick: u64) -> Result<(), CommandError> {
    let names = std::mem::take(&mut session.play_mut().pending_vars);
    let mut seen = BTreeSet::new();
    for name in names {
        if seen.insert(name.clone()) {
            happen(session, tick, Happening::Var(name))?;
        }
    }
    Ok(())
}

/// Records `happening` in the answer and runs the triggers that wait for it. Every trigger and
/// every script of the engine fires through here: from outside any command, at the host's
/// level, it is refused before anything runs ([`Session::require_nested`]).
pub(crate) fn happen(
    session: &mut Session,
    tick: u64,
    happening: Happening,
) -> Result<(), CommandError> {
    session.require_nested("triggers fired")?;
    // What a rule placed is answered as deep as that rule was, though a tick lies between: a
    // rule that places things whenever things are placed ends where every chain of rules does.
    let depth = match &happening {
        Happening::Sim(EventKind::Spawned { depth, .. }) => *depth,
        _ => 0,
    };
    let mut chain = Vec::new();
    run_triggers(session, tick, &happening, depth, &mut chain);
    Ok(())
}

/// Fires one tick event when there are scripts due after this tick.
pub(crate) fn ticking(session: &mut Session, tick: u64) -> Result<(), CommandError> {
    if session.live().is_some_and(|sim| {
        sim.world()
            .scripts
            .iter()
            .any(|script| script_due(&script.when, &Happening::Tick, tick))
    }) {
        happen(session, tick, Happening::Tick)?;
    }
    Ok(())
}

fn script_due(when: &ScriptWhen, event: &Happening, tick: u64) -> bool {
    match when {
        ScriptWhen::Tick { period_ticks, .. } => {
            matches!(event, Happening::Tick)
                && tick != 0
                && *period_ticks != 0
                && tick.is_multiple_of(*period_ticks)
        }
        ScriptWhen::Scenario(when) => event.same_kind(when),
    }
}

pub(crate) fn script_operations(play: &PlayLog, tick: u64) -> u64 {
    play.script_operations
        .filter(|(at, _)| *at == tick)
        .map_or(0, |(_, spent)| spent)
}

/// Forgets messages whose time is over.
pub(crate) fn expire_messages(session: &mut Session, tick: u64) {
    session.play_mut().messages.retain(|m| m.until_tick > tick);
}

/// The event as an answer lists it: a `report` with its words, by key and in the language
/// in use ([`crate::report_cmds::words`]).
fn event_json(session: &Session, tick: u64, happening: &Happening) -> Value {
    let event = happening.to_json(tick);
    let words = crate::report_cmds::words(session.current_world(), happening);
    crate::report_cmds::with_words(event, words.as_ref(), &session.texts())
}

pub(crate) fn record_event(session: &mut Session, tick: u64, happening: &Happening) {
    let event = event_json(session, tick, happening);
    if matches!(happening, Happening::Sim(EventKind::Report { .. })) {
        // Kept for `ai.reports` without the words of the moment: they are resolved anew, in
        // the language in use when listed.
        let mut kept = event.clone();
        if let Value::Object(map) = &mut kept {
            map.remove("text");
        }
        let play = session.play_mut();
        play.reports.push(kept);
        let over = play
            .reports
            .len()
            .saturating_sub(crate::report_cmds::REPORTS_KEPT);
        if over > 0 {
            let _ = play.reports.drain(..over);
        }
    }
    push_event(session.play_mut(), event);
}

fn push_event(play: &mut PlayLog, event: Value) {
    play.recent.push_back(event.clone());
    while play.recent.len() > MAX_RECENT_EVENTS {
        play.recent.pop_front();
    }
    let report = &mut play.report;
    if report.events.len() < MAX_REPORTED {
        report.events.push(event);
    } else {
        report.events_omitted = report.events_omitted.saturating_add(1);
    }
}

/// Keeps a trigger error for `sim.state`, the last [`MAX_TRIGGER_ERRORS`] of them.
fn record_error(play: &mut PlayLog, trigger: &str, tick: u64, error: &str) {
    push_error(
        play,
        json!({"trigger": trigger, "tick": tick, "error": error}),
    );
}

fn push_error(play: &mut PlayLog, error: Value) {
    play.errors.push_back(error);
    while play.errors.len() > MAX_TRIGGER_ERRORS {
        play.errors.pop_front();
    }
}

fn record_fired(
    session: &mut Session,
    trigger: &str,
    tick: u64,
    happening: &Happening,
    outcome: Result<(), String>,
) {
    let play = session.play_mut();
    let mut fired = json!({
        "trigger": trigger,
        "tick": tick,
        "event": happening.name(),
        "ok": outcome.is_ok(),
    });
    match outcome {
        Ok(()) => {
            let count = play.fired_counts.entry(trigger.to_string()).or_insert(0);
            *count = count.saturating_add(1);
        }
        Err(error) => {
            if let Value::Object(m) = &mut fired {
                m.insert("error".into(), json!(error));
            }
            record_error(play, trigger, tick, &error);
        }
    }
    push_fired(play, fired);
}

fn push_fired(play: &mut PlayLog, fired: Value) {
    let report = &mut play.report;
    if report.fired.len() < MAX_REPORTED {
        report.fired.push(fired);
    } else {
        report.fired_omitted = report.fired_omitted.saturating_add(1);
    }
}

/// The triggers of `world` that wait for such a `happening`, in the order they run.
pub(crate) fn waiting_triggers(world: &World, happening: &Happening) -> Vec<String> {
    world
        .triggers
        .iter()
        .filter(|t| t.enabled && happening.same_kind(&t.when))
        .map(|t| t.id.clone())
        .collect()
}

fn run_triggers(
    session: &mut Session,
    tick: u64,
    happening: &Happening,
    depth: usize,
    chain: &mut Vec<String>,
) {
    record_event(session, tick, happening);
    let Some(sim) = session.live() else {
        return;
    };
    let ids = waiting_triggers(sim.world(), happening);

    // The words of a `report` event, for a step's `$report`; none for any other event.
    let report = crate::report_cmds::words(session.current_world(), happening);
    // Made when the first expression of this pass needs one.
    let mut evaluator: Option<Evaluator> = None;
    for id in ids {
        if session.live().is_none() {
            return;
        }
        let pass = Pass {
            tick,
            happening,
            depth,
            report: report.as_ref().map(|words| &words.keyed),
        };
        if let Some(mut firing) = Firing::begin(session, &mut evaluator, &pass, &id, chain) {
            while !firing.step(session, &mut evaluator, &pass) {}
            firing.end(session, &pass, chain);
        }
    }
    run_scripts(session, tick, happening, depth, chain);
}

fn run_scripts(
    session: &mut Session,
    tick: u64,
    happening: &Happening,
    depth: usize,
    chain: &mut Vec<String>,
) {
    let Some(sim) = session.live() else {
        return;
    };
    for id in due_scripts(sim.world(), happening, tick) {
        run_script(session, tick, happening, depth, chain, id);
    }
}

/// The scripts of `world` that wait for `happening` at `tick`, in the order they run.
pub(crate) fn due_scripts(world: &World, happening: &Happening, tick: u64) -> Vec<String> {
    let mut ids: Vec<_> = world
        .scripts
        .iter()
        .filter(|script| script_due(&script.when, happening, tick))
        .map(|script| script.id.clone())
        .collect();
    ids.sort();
    ids
}

/// Runs the script `id` for `happening`, and the triggers its changes fire.
pub(crate) fn run_script(
    session: &mut Session,
    tick: u64,
    happening: &Happening,
    depth: usize,
    chain: &mut Vec<String>,
    id: String,
) {
    // Earlier actions may remove a script or replace it with a different rule.
    let Some(world) = session.live().map(Sim::world) else {
        return;
    };
    let Some(script) = world
        .scripts
        .iter()
        .find(|script| script.id == id && script_due(&script.when, happening, tick))
    else {
        return;
    };
    let parties = match &script.when {
        ScriptWhen::Scenario(when) => matches(world, when, happening),
        ScriptWhen::Tick { .. } => Ok(Some((None, None))),
    };
    let (who, target) = match parties {
        Ok(Some(pair)) => pair,
        Ok(None) => return,
        Err(error) => {
            record_script(
                session,
                &id,
                tick,
                happening,
                Err(ScriptError::Runtime(error)),
                false,
            );
            return;
        }
    };
    if depth >= MAX_TRIGGER_DEPTH {
        let error = format!(
            "rules fired by rules nest at most {MAX_TRIGGER_DEPTH} deep; the chain is {}",
            chain.join(" > ")
        );
        record_script(
            session,
            &id,
            tick,
            happening,
            Err(ScriptError::Runtime(error)),
            false,
        );
        return;
    }
    let used = script_operations(session.play(), tick);
    let remaining = MAX_SCRIPT_OPERATIONS_PER_TICK.saturating_sub(used);
    let event = event_json(session, tick, happening);
    let run = crate::expr::evaluate_script(session, &script.source, event, who, target, remaining);
    session.play_mut().script_operations = Some((tick, used.saturating_add(run.spent)));
    let outcome = run.result.and_then(|steps| {
        if steps.is_empty() {
            return Ok(Vec::new());
        }
        action_transaction(session, |session| run_script_steps(session, &steps, depth))
            .map_err(ScriptError::Runtime)
    });
    match outcome {
        Ok(changed) => {
            record_script(session, &id, tick, happening, Ok(()), run.asked_turn);
            chain.push(id);
            for name in changed {
                run_triggers(session, tick, &Happening::Var(name), depth + 1, chain);
            }
            chain.pop();
            // A script that ran whole and asked for a turn (`request_turn()`) makes a move
            // of the world's own: in a world that steps on its input the next step gives
            // the tick (`Sim::note_move`, `docs/design/turns.md`). Deterministic, as the
            // script is, so a replay asks at the same tick.
            if run.asked_turn
                && let Some(sim) = session.live_mut()
            {
                sim.note_move();
            }
        }
        Err(error) => record_script(session, &id, tick, happening, Err(error), false),
    }
}

fn record_script(
    session: &mut Session,
    id: &str,
    tick: u64,
    happening: &Happening,
    outcome: Result<(), ScriptError>,
    asked_turn: bool,
) {
    let play = session.play_mut();
    let mut fired = json!({
        "script": id,
        "tick": tick,
        "event": happening.name(),
        "ok": outcome.is_ok(),
    });
    // The script asked for a turn: said under `turn`, so a host sees why a tick came.
    if asked_turn && let Value::Object(map) = &mut fired {
        map.insert("turn".into(), json!(true));
    }
    if let Err(error) = outcome {
        let why = match error {
            ScriptError::Budget(why) => {
                push_event(
                    play,
                    json!({
                        "event": "script_budget_exceeded",
                        "script": id,
                        "tick": tick,
                        "error": why,
                    }),
                );
                why
            }
            ScriptError::Runtime(why) => why,
        };
        push_error(play, json!({"script": id, "tick": tick, "error": why}));
        if let Value::Object(map) = &mut fired {
            map.insert("error".into(), json!(why));
        }
    }
    push_fired(play, fired);
}

fn run_script_steps(session: &mut Session, steps: &[Step], depth: usize) -> Result<(), String> {
    for (index, step) in steps.iter().enumerate() {
        let command = crate::spec::excerpt(&step.command);
        match session.spec(&step.command).map(|spec| spec.scope) {
            None => return Err(format!("step {}: unknown command `{command}`", index + 1)),
            Some(Scope::World) => {}
            Some(_) if runs_in_a_trigger(&step.command) => {}
            Some(_) => {
                return Err(format!(
                    "step {}: a script cannot run `{command}`; a rule runs world commands, {}",
                    index + 1,
                    rule_commands()
                ));
            }
        }
        session
            .run_as_rule(depth, &step.command, &step.params)
            .map_err(|why| format!("step {}: {why}", index + 1))?;
    }
    Ok(())
}

/// The entity `reference` names in `world`, as `when.<field> "<reference>": <why>` when none.
fn resolve(world: &World, reference: &EntityRef, field: &str) -> Result<EntityId, String> {
    world
        .find(&reference.0)
        .map_err(|e| format!("when.{field} \"{}\": {e}", reference.0))
}

/// Whether `entity` passes a filter of the trigger's `field` (`who`, `zone`, `target`): an
/// entity reference or `tag:<tag>`. No filter passes everything; a filter does not pass an
/// event without that entity (a hit on the terrain has no target).
fn passes(
    world: &World,
    entity: Option<EntityId>,
    filter: Option<&EntityRef>,
    field: &str,
) -> Result<bool, String> {
    let Some(filter) = filter else {
        return Ok(true);
    };
    let Some(entity) = entity else {
        return Ok(false);
    };
    match filter.tag() {
        Some(tag) => Ok(world.entity(entity).is_some_and(|e| e.has_tag(tag))),
        None => Ok(resolve(world, filter, field)? == entity),
    }
}

/// Whether the `target` filter of a trigger on `entity_broken` names what broke, `target`:
/// the entity is gone from the world when the event comes, so its id or the `name` the event
/// keeps says it, as `World::find` reads a reference: a whole number is an id, anything else
/// a name. A `tag:` filter never passes: the entity's tags went with it. Never an error: an
/// id or name that is not this entity's is no match, not a dangling reference.
/// What a bleeding or a treatment event says of a zone and a kind: its zone, and its kind
/// (`None` for a bleeding). `None` for any other event.
fn zone_and_kind(kind: &EventKind) -> Option<(&str, Option<TreatKind>)> {
    match kind {
        EventKind::Bleeding { zone, .. } => Some((zone.as_str(), None)),
        EventKind::Treating { zone, kind, .. }
        | EventKind::Treated { zone, kind, .. }
        | EventKind::TreatmentDropped { zone, kind, .. }
        | EventKind::TreatmentInterrupted { zone, kind, .. } => Some((zone.as_str(), Some(*kind))),
        _ => None,
    }
}

/// What a trigger's `when` filters a bleeding or a treatment event by: the zone and the kind
/// it waits for, either left out. `None` for any other event.
fn wanted_zone_and_kind(when: &When) -> Option<(Option<&str>, Option<TreatKind>)> {
    match when {
        When::Bleeding { zone, .. } => Some((zone.as_deref(), None)),
        When::Treated { zone, kind, .. }
        | When::Treating { zone, kind, .. }
        | When::TreatmentInterrupted { zone, kind, .. }
        | When::TreatmentDropped { zone, kind, .. } => Some((zone.as_deref(), *kind)),
        _ => None,
    }
}

fn names_the_broken(
    filter: Option<&EntityRef>,
    target: EntityId,
    name: &str,
) -> Result<bool, String> {
    let Some(filter) = filter else {
        return Ok(true);
    };
    if filter.tag().is_some() {
        return Ok(false);
    }
    let wanted = filter.0.trim();
    if let Ok(id) = wanted.parse::<u64>() {
        return Ok(id == target.0);
    }
    Ok(wanted.to_lowercase() == name.trim().to_lowercase())
}

/// Whether the item `item` passes an `item` filter of a trigger: as any entity filter, and a
/// `prefab:<id>` filter matches the items made from that prefab; a `tag:<tag>` filter matches
/// an item's own tags (what the slots accept by) as well as an entity tag.
fn passes_item(world: &World, item: EntityId, filter: Option<&EntityRef>) -> Result<bool, String> {
    let Some(f) = filter else {
        return Ok(true);
    };
    let Some(entity) = world.entity(item) else {
        return Ok(false);
    };
    if let Some(prefab) = f.prefab() {
        return Ok(entity.prefab.as_deref() == Some(prefab));
    }
    if let Some(tag) = f.tag()
        && entity.item().is_some_and(|i| i.has_tag(tag))
    {
        return Ok(true);
    }
    passes(world, Some(item), filter, "item")
}

/// The entity that caused an event (`$who`) and the one it was about (`$target`).
type Parties = (Option<EntityId>, Option<EntityId>);

/// `Some((who, target))` when `when` matches `happening`; an error when a reference of the
/// trigger names no entity.
fn matches(world: &World, when: &When, happening: &Happening) -> Result<Option<Parties>, String> {
    let Happening::Sim(kind) = happening else {
        return Ok(Some((None, None)));
    };
    let (who, subject) = (kind.who(), kind.target());
    if matches!(
        (when, kind),
        (When::Heard { .. }, EventKind::Heard { who: None, .. })
    ) {
        // The host's ear (sim.listen) is no character of the scenario: a `heard` trigger
        // waits for one of those.
        return Ok(None);
    }
    // A `heard` trigger waits for one kind of sound only, when it says which: a voice of a
    // mate and not his every step (`docs/design/sound.md`, *A voice*).
    if let (When::Heard { kind: wanted, .. }, EventKind::Heard { kind: said, .. }) = (when, kind)
        && wanted
            .as_deref()
            .is_some_and(|wanted| Some(wanted) != said.map(SoundKind::name))
    {
        return Ok(None);
    }
    // A splash waits for how fast it went in: a landing at a few metres a second, a round at
    // hundreds.
    if let (
        When::Splash {
            min_speed_mps,
            max_speed_mps,
            ..
        },
        EventKind::Splash { speed_mps, .. },
    ) = (when, kind)
        && (min_speed_mps.is_some_and(|min| *speed_mps < min)
            || max_speed_mps.is_some_and(|max| *speed_mps > max))
    {
        return Ok(None);
    }
    // A bleeding waits for its zone, and the events of a treatment for a zone and a kind
    // (`docs/design/ballistics.md`, *Treatment by one key*): a dressing on a leg, a revive.
    if let (Some((wanted_zone, wanted_kind)), Some((said_zone, said_kind))) =
        (wanted_zone_and_kind(when), zone_and_kind(kind))
        && (wanted_zone.is_some_and(|zone| zone != said_zone)
            || wanted_kind.is_some_and(|kind| Some(kind) != said_kind))
    {
        return Ok(None);
    }
    // A `weapon` event waits for its slots: out of the one and into the other.
    if let (When::Weapon { from, to, .. }, EventKind::Weapon { from: f, to: t, .. }) = (when, kind)
        && (from.as_ref().is_some_and(|wanted| wanted != f)
            || to.as_ref().is_some_and(|wanted| wanted != t))
    {
        return Ok(None);
    }
    // The item events wait for an item (by id, name, tag or `prefab:<id>`), a character, the
    // container an item went into, and the reason of a failure.
    match (when, kind) {
        (
            When::ItemMoved {
                item: want,
                who: by,
                to,
            },
            EventKind::ItemMoved {
                who: actor,
                item,
                to: place,
                ..
            },
        )
        | (
            When::ItemPicked {
                item: want,
                who: by,
                to,
            },
            EventKind::ItemPicked {
                who: actor,
                item,
                to: place,
            },
        ) => {
            return Ok((passes_item(world, *item, want.as_ref())?
                && passes(world, Some(*actor), by.as_ref(), "who")?
                && passes(world, Some(place.container), to.as_ref(), "to")?)
            .then_some((Some(*actor), Some(*item))));
        }
        (
            When::ItemDropped {
                item: want,
                who: by,
            },
            EventKind::ItemDropped {
                who: actor, item, ..
            },
        ) => {
            return Ok((passes_item(world, *item, want.as_ref())?
                && passes(world, Some(*actor), by.as_ref(), "who")?)
            .then_some((Some(*actor), Some(*item))));
        }
        (
            When::ItemThrown {
                item: want,
                who: by,
            },
            EventKind::ItemThrown {
                who: actor, item, ..
            },
        ) => {
            return Ok((passes_item(world, *item, want.as_ref())?
                && passes(world, Some(*actor), by.as_ref(), "who")?)
            .then_some((Some(*actor), Some(*item))));
        }
        (
            When::ItemLanded {
                item: want,
                who: by,
            },
            EventKind::ItemLanded {
                who: actor, item, ..
            },
        ) => {
            return Ok((passes_item(world, *item, want.as_ref())?
                && passes(world, *actor, by.as_ref(), "who")?)
            .then_some((*actor, Some(*item))));
        }
        (
            When::InventoryFailed {
                item: want,
                who: by,
                reason: wanted,
            },
            EventKind::InventoryFailed {
                who: actor,
                item,
                reason,
                ..
            },
        ) => {
            return Ok((wanted.as_ref().is_none_or(|w| w == reason)
                && passes_item(world, *item, want.as_ref())?
                && passes(world, Some(*actor), by.as_ref(), "who")?)
            .then_some((Some(*actor), Some(*item))));
        }
        // The item that went off is gone too: the event keeps its name and its prefab.
        (
            When::Burst {
                who: by,
                item: want,
                target: struck,
            },
            EventKind::Burst {
                who: actor,
                item,
                item_name,
                item_prefab,
                target,
                ..
            },
        ) => {
            let of_item = match (want, item) {
                (None, _) => true,
                (Some(_), None) => false,
                (Some(want), Some(item)) => match want.prefab() {
                    Some(prefab) => item_prefab.as_deref() == Some(prefab),
                    None => {
                        names_the_broken(Some(want), *item, item_name.as_deref().unwrap_or(""))?
                    }
                },
            };
            return Ok((of_item
                && passes(world, *target, struck.as_ref(), "target")?
                && passes(world, *actor, by.as_ref(), "who")?)
            .then_some((*actor, *target)));
        }
        // What broke is gone from the world when the event comes: its id or the name the event
        // keeps says it, not a lookup (a tag went with the entity).
        (
            When::EntityBroken {
                target: want,
                who: by,
            },
            EventKind::EntityBroken {
                target,
                name,
                who: actor,
                ..
            },
        ) => {
            return Ok((names_the_broken(want.as_ref(), *target, name)?
                && passes(world, *actor, by.as_ref(), "who")?)
            .then_some((*actor, Some(*target))));
        }
        (When::Spawned { tag, prefab, who }, EventKind::Spawned { .. }) => {
            let wanted = crate::arrivals::wanted(world, subject, tag.as_deref(), prefab.as_deref());
            return Ok((wanted && passes(world, kind.who(), who.as_ref(), "who")?)
                .then_some((kind.who(), subject)));
        }
        _ => {}
    }
    // An `action` or `lamp` event waits for its turn: on, off, or both.
    let turn = |event: bool| match when {
        When::Action {
            on: Some(wanted), ..
        }
        | When::Lamp {
            on: Some(wanted), ..
        } => event == *wanted,
        _ => true,
    };
    let (wanted, filter, field) = match when {
        When::Enter { zone, who } | When::Leave { zone, who } => (Some(zone), who.as_ref(), "zone"),
        When::Lamp { target, who, .. } => (target.as_ref(), who.as_ref(), "target"),
        When::Action { who, .. }
        | When::Weapon { who, .. }
        | When::ClipEnded { who, .. }
        | When::Fall { who }
        | When::CameToRest { who } => (None, who.as_ref(), "who"),
        // About a character, a vehicle or a felled plant, with nobody acting.
        When::LimbLost { target }
        | When::VehicleTyreFlat { target }
        | When::TrunkLanded { target }
        | When::CameToFloor { target } => (target.as_ref(), None, "target"),
        When::Interact { target, who }
        | When::Reperfused { who, target }
        | When::Entered { who, target }
        | When::Exited { who, target }
        | When::VehicleHit { who, target }
        | When::VehicleDisabled { who, target }
        | When::PlantFelled { who, target }
        | When::Hit { who, target }
        | When::Down { who, target }
        | When::Died { who, target }
        | When::Revived { who, target }
        | When::Heard { who, target, .. }
        | When::NavHeld { who, target }
        | When::Contact { who, target }
        | When::ContactLost { who, target }
        | When::Report { who, target }
        | When::Penetrate { who, target }
        | When::Ricochet { who, target }
        | When::Fragment { who, target }
        | When::PlateFailed { who, target }
        | When::Spall { who, target }
        | When::Dived { who, target }
        | When::Surfaced { who, target }
        | When::Splash { who, target, .. }
        | When::Vault { who, target }
        | When::PickedUp { who, target }
        | When::PutDown { who, target }
        | When::Thrown { who, target }
        | When::BodyTaken { who, target }
        | When::BodyReleased { who, target }
        | When::DoorOpened { who, target }
        | When::DoorClosed { who, target }
        | When::DoorUnlocked { who, target }
        | When::DoorLockedRefused { who, target }
        | When::TaskStarted { who, target }
        | When::TaskDone { who, target }
        | When::Wounded { who, target }
        | When::Bleeding { who, target, .. }
        | When::Treated { who, target, .. }
        | When::Treating { who, target, .. }
        | When::TreatmentInterrupted { who, target, .. }
        | When::TreatmentDropped { who, target, .. } => (target.as_ref(), who.as_ref(), "target"),
        _ => return Ok(Some((who, subject))),
    };
    let turned = match kind {
        EventKind::Action { on, .. } | EventKind::Lamp { on, .. } => Some(*on),
        _ => None,
    };
    if turned.is_some_and(|on| !turn(on))
        || !passes(world, subject, wanted, field)?
        || !passes(world, who, filter, "who")?
    {
        return Ok(None);
    }
    Ok(Some((who, subject)))
}

/// `params` with every top-level parameter that is exactly `$who` or `$target` replaced by
/// that entity's id (as a string, which every entity parameter takes), and one that is
/// exactly `$report` by the report's words as a text by key (`{key, args}`, which the `text`
/// of a `message.show` takes). The container of a slot may be `$who` or `$target` too
/// ([`slot_container`]).
fn substitute(
    params: &Value,
    who: Option<EntityId>,
    target: Option<EntityId>,
    event: &str,
    report: Option<&Keyed>,
) -> Result<Value, String> {
    let Value::Object(map) = params else {
        return Ok(params.clone());
    };
    // The entity a value that is exactly `$who` or `$target` stands for.
    let party = |value: &Value| {
        let (name, party) = match value.as_str() {
            Some(WHO) => (WHO, who),
            Some(TARGET) => (TARGET, target),
            _ => return Ok(None),
        };
        party
            .map(|id| Some(json!(id.0.to_string())))
            .ok_or_else(|| format!("`{name}` has no value for a `{event}` event"))
    };
    let mut out = Map::new();
    for (key, value) in map {
        if let Some(id) = party(value)? {
            out.insert(key.clone(), id);
            continue;
        }
        if let Some(container) = slot_container(value)
            && let Some(id) = party(container)?
        {
            let mut slot = value.clone();
            if let Some(object) = slot.as_object_mut() {
                object.insert(CONTAINER.to_owned(), id);
            }
            out.insert(key.clone(), slot);
            continue;
        }
        let replaced = match value.as_str() {
            Some(REPORT) => {
                let report = report
                    .ok_or_else(|| format!("`{REPORT}` has no value for a `{event}` event"))?;
                let args: Map<String, Value> = report
                    .args
                    .iter()
                    .cloned()
                    .collect::<BTreeMap<_, _>>()
                    .into_iter()
                    .collect();
                json!({"key": report.key, "args": Value::Object(args)})
            }
            _ => value.clone(),
        };
        out.insert(key.clone(), replaced);
    }
    Ok(Value::Object(out))
}

/// What a trigger or a script changed is one transaction on the running world: what it finds
/// is kept here, to put back should one of its commands fail.
#[derive(Clone)]
struct Before {
    /// On the heap: triggers nest [`MAX_TRIGGER_DEPTH`] deep on one stack.
    live: Option<Box<Sim>>,
    messages: Vec<Message>,
    pending: Vec<String>,
}

impl Before {
    fn keep(session: &mut Session) -> Before {
        Before {
            live: session.live().cloned().map(Box::new),
            messages: session.play().messages.clone(),
            pending: std::mem::take(&mut session.play_mut().pending_vars),
        }
    }

    /// The transaction ended with `outcome`. On success the names of the variables it
    /// changed, each once; on failure the world is as before and the error is the one given.
    fn end(
        self,
        session: &mut Session,
        outcome: Result<(), String>,
    ) -> Result<Vec<String>, String> {
        let changed = std::mem::replace(&mut session.play_mut().pending_vars, self.pending);
        match outcome {
            Ok(()) => {
                let mut seen = BTreeSet::new();
                Ok(changed
                    .into_iter()
                    .filter(|name| seen.insert(name.clone()))
                    .collect())
            }
            Err(why) => {
                session.restore_live(self.live.map(|live| *live));
                session.play_mut().messages = self.messages;
                Err(why)
            }
        }
    }
}

fn action_transaction(
    session: &mut Session,
    actions: impl FnOnce(&mut Session) -> Result<(), String>,
) -> Result<Vec<String>, String> {
    let before = Before::keep(session);
    let outcome = actions(session);
    before.end(session, outcome)
}

/// What the triggers of one pass are fired for.
pub(crate) struct Pass<'a> {
    pub(crate) tick: u64,
    pub(crate) happening: &'a Happening,
    /// How deep the pass is nested in the triggers that fired it.
    pub(crate) depth: usize,
    /// The words of a `report` event, for a step's `$report`; `None` for any other event.
    pub(crate) report: Option<&'a Keyed>,
}

/// A trigger that fires, one command at a time: whoever fires it may let go of the thread
/// between two of them, as the start of a run does ([`crate::starting`]), and it comes to the
/// same.
#[derive(Clone)]
pub(crate) struct Firing {
    trigger: Trigger,
    who: Option<EntityId>,
    target: Option<EntityId>,
    before: Before,
    /// How many of its commands ran.
    ran: usize,
    /// What became of them, once the last ran or one failed.
    outcome: Option<Result<(), String>>,
}

impl Firing {
    /// The trigger `id` begins to fire; `None` when it does not (it is gone or turned off, the
    /// event is not its own, its condition does not hold), with what went wrong recorded.
    pub(crate) fn begin(
        session: &mut Session,
        evaluator: &mut Option<Evaluator>,
        pass: &Pass<'_>,
        id: &str,
        chain: &[String],
    ) -> Option<Box<Firing>> {
        let (tick, happening) = (pass.tick, pass.happening);
        // Read again: an earlier trigger may have changed, disabled or removed this one.
        let world = session.live().map(Sim::world)?;
        let trigger = world.trigger(id).filter(|t| t.enabled).cloned()?;
        let (who, target) = match matches(world, &trigger.when, happening) {
            Ok(pair) => pair?,
            Err(why) => {
                record_fired(session, id, tick, happening, Err(why));
                return None;
            }
        };
        if let Some(condition) = &trigger.condition {
            match crate::expr::holds(session, world, evaluator, id, condition, who, target) {
                Ok(true) => {}
                Ok(false) => return None,
                Err(why) => {
                    record_fired(session, id, tick, happening, Err(why));
                    return None;
                }
            }
        }
        if pass.depth >= MAX_TRIGGER_DEPTH {
            let mut names = chain.to_vec();
            names.push(id.to_string());
            let why = format!(
                "not run: triggers fired by triggers nest at most {MAX_TRIGGER_DEPTH} deep; \
                 the chain is {}",
                names.join(" > ")
            );
            record_fired(session, id, tick, happening, Err(why));
            return None;
        }
        Some(Box::new(Firing {
            trigger,
            who,
            target,
            before: Before::keep(session),
            ran: 0,
            outcome: None,
        }))
    }

    /// Runs its next command; whether it was the last (or one failed): then [`Self::end`].
    pub(crate) fn step(
        &mut self,
        session: &mut Session,
        evaluator: &mut Option<Evaluator>,
        pass: &Pass<'_>,
    ) -> bool {
        if self.outcome.is_some() {
            return true;
        }
        if let Some(step) = self.trigger.actions.get(self.ran) {
            let at = format!(
                "step {} (`{}`)",
                self.ran + 1,
                crate::spec::excerpt(&step.command)
            );
            if let Err(why) = self.run_step(session, evaluator, pass, step, &at) {
                self.outcome = Some(Err(why));
                return true;
            }
            self.ran += 1;
        }
        if self.ran < self.trigger.actions.len() {
            return false;
        }
        self.outcome = Some(if self.trigger.once {
            disable(session, &self.trigger.id)
        } else {
            Ok(())
        });
        true
    }

    /// Everything ran: what became of it is recorded, and the triggers that wait for the
    /// variables it changed run, nested.
    pub(crate) fn end(
        self: Box<Self>,
        session: &mut Session,
        pass: &Pass<'_>,
        chain: &mut Vec<String>,
    ) {
        let Firing {
            trigger: Trigger { id, .. },
            before,
            outcome,
            ..
        } = *self;
        let (tick, happening) = (pass.tick, pass.happening);
        match before.end(session, outcome.unwrap_or(Ok(()))) {
            Ok(changed) => {
                record_fired(session, &id, tick, happening, Ok(()));
                chain.push(id);
                for name in changed {
                    run_triggers(session, tick, &Happening::Var(name), pass.depth + 1, chain);
                }
                chain.pop();
            }
            Err(why) => record_fired(session, &id, tick, happening, Err(why)),
        }
    }

    /// Runs one command of the trigger; the error names it (`at`).
    fn run_step(
        &self,
        session: &mut Session,
        evaluator: &mut Option<Evaluator>,
        pass: &Pass<'_>,
        step: &Step,
        at: &str,
    ) -> Result<(), String> {
        let (trigger, who, target) = (&self.trigger, self.who, self.target);
        let event = trigger.when.event();
        let scope = session.spec(&step.command).map(|s| s.scope);
        // The spec is needed whole only when a parameter is an expression.
        let has_expression = step
            .params
            .as_object()
            .is_some_and(|m| m.values().any(crate::expr::is_expression));
        match scope {
            None => {
                return Err(format!("{at}: unknown command"));
            }
            Some(Scope::World) => {}
            Some(_) if runs_in_a_trigger(&step.command) => {}
            Some(other) => {
                return Err(format!(
                    "{at}: a {} command; a trigger runs world commands, {MESSAGE_COMMAND} and \
                     the timer commands",
                    other.name()
                ));
            }
        }
        let mut params = substitute(&step.params, who, target, event, pass.report)
            .map_err(|why| format!("{at}: {why}"))?;
        let spec = has_expression
            .then(|| session.spec(&step.command).cloned())
            .flatten();
        if let Some(spec) = &spec {
            let where_ = format!("trigger `{}`, {at}", trigger.id);
            params =
                crate::expr::fill_params(session, evaluator, &where_, spec, params, who, target)?;
        }
        if step.command == MESSAGE_COMMAND {
            params = fill_message(session, &trigger.id, pass.tick, params, who, target);
        }
        session
            .run_as_rule(pass.depth, &step.command, &params)
            .map_err(|e| format!("{at}: {e}"))?;
        Ok(())
    }
}

/// Turns off the `once` trigger `id`, which ran.
fn disable(session: &mut Session, id: &str) -> Result<(), String> {
    let Some(sim) = session.live_mut() else {
        return Ok(());
    };
    let mut world = sim.world().clone();
    if let Some(t) = world.triggers.iter_mut().find(|t| t.id == id) {
        t.enabled = false;
        sim.replace_world(world)
            .map_err(|e| format!("disabling the trigger after it ran: {e}"))?;
    }
    Ok(())
}

/// The start of a variable placeholder in a message.
const VAR_PLACEHOLDER: &str = "{var:";

/// The name of an entity for a message: its name, or its id when it has none.
fn entity_name(world: &World, id: EntityId) -> String {
    match world.entity(id) {
        Some(e) if !e.name.is_empty() => e.name.clone(),
        _ => id.0.to_string(),
    }
}

/// `text` with its placeholders filled in from `world` and the event's entities, and the
/// placeholders that have no value (see the module docs).
fn fill_text(
    text: &str,
    world: &World,
    who: Option<EntityId>,
    target: Option<EntityId>,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut missing = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let (before, from_brace) = rest.split_at(open);
        out.push_str(before);
        let Some(close) = from_brace.find('}') else {
            out.push_str(from_brace);
            return (out, missing);
        };
        let (placeholder, after) = from_brace.split_at(close + 1);
        let value = match placeholder {
            "{who}" => Some(who.map(|id| entity_name(world, id))),
            "{target}" => Some(target.map(|id| entity_name(world, id))),
            _ => placeholder
                .strip_prefix(VAR_PLACEHOLDER)
                .and_then(|p| p.strip_suffix('}'))
                .map(|name| {
                    world.vars.get(name).map(|v| match v {
                        VarValue::Text(t) => t.clone(),
                        other => other.to_string(),
                    })
                }),
        };
        match value {
            Some(Some(filled)) => out.push_str(&filled),
            Some(None) => {
                missing.push(placeholder.to_string());
                out.push_str(placeholder);
            }
            None => {
                // Not a placeholder: keep the brace and read on after it.
                out.push('{');
                rest = from_brace.get(1..).unwrap_or("");
                continue;
            }
        }
        rest = after;
    }
    out.push_str(rest);
    (out, missing)
}

/// The parameters of a `message.show` step with its `text` filled in; the placeholders
/// without a value are reported once per trigger.
fn fill_message(
    session: &mut Session,
    trigger: &str,
    tick: u64,
    params: Value,
    who: Option<EntityId>,
    target: Option<EntityId>,
) -> Value {
    let Value::Object(mut map) = params else {
        return params;
    };
    let Some(text) = map.get("text").and_then(Value::as_str) else {
        return Value::Object(map);
    };
    let Some(world) = session.live().map(Sim::world) else {
        return Value::Object(map);
    };
    let (filled, missing) = fill_text(text, world, who, target);
    map.insert("text".into(), Value::String(filled));
    let play = session.play_mut();
    for placeholder in missing {
        if play
            .reported_placeholders
            .insert((trigger.to_string(), placeholder.clone()))
        {
            let error = format!(
                "message.show: `{placeholder}` has no value here (no such variable, or no \
                 such entity for this event); it is shown as written"
            );
            record_error(play, trigger, tick, &error);
        }
    }
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session that plays the example world.
    fn playing() -> Session {
        let mut session = Session::new(crate::example_world());
        session.run("sim.start", &Value::Null).unwrap();
        session
    }

    /// Triggers fire inside a command (2026-12-21, the audit of every path that steps a tick):
    /// from outside one they are refused before anything fires, with a sentence that names the
    /// path and the depth. Fired from there, a session of peers would refuse what they run and
    /// the journal would keep it as sent from outside. An error in every build, not an
    /// assertion: nothing in the engine panics (`AGENTS.md`).
    #[test]
    fn triggers_that_fire_outside_a_command_are_refused() {
        let mut session = playing();
        let before = session.play().fired_counts.clone();
        let recent = session.play().recent.clone();
        let err = happen(&mut session, 0, Happening::Start)
            .expect_err("triggers do not fire from outside any command");
        assert_eq!(
            err.to_string(),
            "triggers fired from outside any command (depth 0): nest the call in a command \
             (`Session::nested`), as a step's handler and a late join's replay are"
        );
        assert_eq!(session.play().fired_counts, before, "nothing fired");
        assert_eq!(session.play().recent, recent, "no event was recorded");
    }

    /// Nested in a command ([`Session::nested`]) they fire as they do in a tick: the example's
    /// `oak-found` marks its objective done.
    #[test]
    fn triggers_nested_in_a_command_fire_as_in_a_tick() {
        let mut session = playing();
        session.nested(|session| {
            session
                .run("var.set", &json!({"name": "score", "value": 3}))
                .unwrap();
            happen(session, 0, Happening::Var("score".to_owned())).unwrap();
        });
        assert_eq!(session.play().fired_counts.get("oak-found"), Some(&1));
    }
}
