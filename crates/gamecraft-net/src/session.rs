//! The session over the replication core: seats, the handshake, the reliable channel, the
//! document stream and the inputs by tick (`docs/design/networking.md`, step 2).
//!
//! [`NetServer`] is the server's side. The host hands it every packet of every connection
//! ([`NetServer::receive`]), takes what it asks of the session ([`NetServer::take_events`]:
//! a seat joined or went absent, a client sent a command) and the inputs of each tick
//! ([`NetServer::take_inputs`]), runs them on its own `Session`, and after every tick asks it
//! for the packets to send ([`NetServer::send`]). After a command changed the world the host
//! tells it ([`NetServer::sync_document`]), so the edit goes out in journal order.
//!
//! [`NetClient`] is a client's side: it says hello until it is seated, keeps the document it
//! was given (the static world, edited as the server's is, and the records of the moving
//! entities that are relevant to it), sends its inputs with those the server has not yet
//! acknowledged, and its requests over the reliable channel.
//!
//! Neither has a clock, a socket or a session of the engine: time is the tick the caller
//! hands in, packets are bytes, and the world is a [`World`] the caller reads. The host owns
//! the rest, so the whole of a server and its clients over a loopback is a pure function of
//! its seeds.
//!
//! **What travels as the document.** The server describes the *result* of each journaled
//! command, not the command: the records of the entities that do not move and changed, and
//! the environment. A client holds only part of the world, so running the command again on
//! its copy could come out otherwise (an entity placed on a ground it holds, a reference to an
//! entity it does not); a record is exact. Entities that move (characters and bodies, and what
//! hangs on them) are not announced to everyone: each client gets their records when they
//! become relevant to it and is told when they leave, without their pose, which the replicas
//! carry.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use gamecraft_project::cells::Cell;
use gamecraft_project::streaming::{
    DEFAULT_BAND_M, DEFAULT_RADIUS_M, MAX_BAND_M, MAX_RADIUS_M, Residency, StreamingSettings,
};
use gamecraft_sim::Sim;
use gamecraft_sim::collapse::{FallStage, Fallen};
use gamecraft_sim::physics::Velocity;
use gamecraft_world::{Entity, EntityId, SoilLayer, SoilSample, Terrain, TerrainSource, World};
use serde_json::{Map, Value, json};

use crate::client::Client;
use crate::control::{
    Check, Clock, Hello, MAX_EVENT_DATA_BYTES, MAX_EVENT_REACH_M, MAX_EVENTS_PER_PACKET,
    MAX_UNITS_PER_PACKET, NetEvent, Refusal, Role, SessionPacket, Welcome,
};
use crate::echo::Echo;
use crate::fall::{FALL_TICK_SLACK, FallWord};
use crate::interest::CHECK_MISSES_TO_REPAIR;
use crate::knowledge::{Knowledge, KnowledgeIndex};
use crate::lagcomp::{DEFAULT_MAX_REWIND_TICKS, HISTORY_TICKS, PoseHistory};
use crate::message::{
    DocEdit, Message, Notice, ResidentCells, ScenarioState, SeatChange, SoilEdit, TerrainChange,
};
use crate::packet::{
    TYPE_ECHO, TYPE_HELLO, TYPE_INPUT, TYPE_REFUSE, TYPE_SESSION, TYPE_STATE, TYPE_WELCOME,
    packet_type,
};
use crate::patience::Patience;
use crate::predict::{Exact, exact_states};
use crate::reliable::{Inbox, Outbox};
use crate::replica::Replica;
use crate::replica::{cms_to_mps, mm_to_m, turn_to_deg};
use crate::resident::{Standing, check_agreement, resident_cells, standing_cell};
use crate::server::{ClientId, MAX_OWNED, PeerStats, Server, ServerConfig};
use crate::view::{Around, INTERP_TICKS, Pose, Timeline};

/// How many owner states a client keeps for its host at most: a host that never takes them
/// does not make the client grow.
const OWNER_STATES_KEPT: usize = 64;
use crate::{MAX_CLIENTS, MAX_INPUTS_PER_PACKET, MAX_PACKET_BYTES, NetError};

/// How often a client says hello until it is answered, ticks.
pub const HELLO_EVERY_TICKS: u64 = 30;

/// How often a client sends an acknowledgement when it has no input to send, ticks.
pub const ACK_EVERY_TICKS: u64 = 3;

/// The most document edits a client keeps in its log ([`NetClient::edits`]).
pub const MAX_EDIT_LOG: usize = 4096;

/// How many input packets a client remembers the newest tick of, for the acknowledgement.
const SENT_INPUTS_KEPT: usize = 1024;

/// The most records in one message of the reliable channel: a cell with many entities (plants
/// are entities) travels in several messages, each far under the channel's caps
/// (`reliable::MAX_MESSAGE_BYTES`, and the units a sender may run ahead).
const RECORDS_PER_MESSAGE: usize = 256;

/// The most falls in one message of the reliable channel ([`RECORDS_PER_MESSAGE`]).
const FALLS_PER_MESSAGE: usize = 64;

/// How many hellos a connection may have refused before it is let go: a token that is no
/// seat's, a full server, a world that differs. Five is enough to correct a typo in a name,
/// and few enough that nobody tries tokens by the handful on one connection (the tokens come
/// from the system's randomness since 2026-12-28, so there is nothing to find anyway).
pub const MAX_REFUSED_HELLOS: u32 = 5;

/// How the session runs. Every number is data (AGENTS.md rule 8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionConfig {
    /// The fingerprint of the project the server opened: a client with another is refused.
    pub fingerprint: u64,
    /// The engine version the server runs: a client with another is refused.
    pub engine: String,
    /// The seed of the tokens, for tests only: `Some(seed)` draws them from the engine's
    /// seeded generator (the same tokens twice); `None`, the default, from the system's
    /// randomness (`token.rs`), which a host gets unless it gives a source. The generator runs
    /// backwards, so a seed is no secret: never `Some` in a host.
    pub seed: Option<u64>,
    /// A seat not heard from for this many ticks goes absent. 1 to 2,160,000 (ten hours at
    /// sixty ticks); default 600, ten seconds.
    pub timeout_ticks: u64,
    /// How far ahead of the server's tick a client's inputs should be buffered, ticks: the
    /// clock tells the client how far they are. 0 to 60; default 2.
    pub input_target_ticks: u64,
    /// An input for a tick further ahead than this is dropped, ticks. 1 to 600; default 120.
    pub max_input_ahead_ticks: u64,
    /// A unit of the reliable channel not acknowledged within this many ticks is sent again.
    /// 1 to 600; default 12, a fifth of a second.
    pub resend_ticks: u64,
    /// What the ticks change of the environment (a clock that runs) goes out at most this
    /// often, ticks; a command's change goes out at once. 1 to 36,000; default 60.
    pub environment_every_ticks: u64,
    /// What the ticks change of the soil layer (a dig, a dump, a rut that is written) goes
    /// out at most this often, ticks; a command's change goes out at once. 1 to 36,000;
    /// default 15, four times a second.
    pub soil_every_ticks: u64,
    /// The most bytes of a session packet. 64 to the packet cap; default 1200.
    pub session_budget_bytes: usize,
    /// The most seats connected at once. 1 to 1024; default 128.
    pub max_seats: usize,
    /// Whether a client may take a game master's seat by asking in its hello. Default false:
    /// a game master is made by the host (`net.role`), and a hello that asks is refused.
    pub open_game_master: bool,
    /// What becomes of the characters of a seat that goes absent ([`AbsentRule`]). Default
    /// `neutral`.
    pub absent: AbsentRule,
    /// How long an absent seat waits for its client to return with its token, ticks; then it
    /// is given up and its token no longer returns it. 1 to 2,160,000; default 18,000, five
    /// minutes.
    pub absent_keep_ticks: u64,
    /// How often the server checks the interest hash of each client, ticks
    /// ([`crate::interest`]). 1 to 36,000; default 120, two seconds.
    pub check_ticks: u64,
    /// The longest a shot is rewound, ticks ([`crate::lagcomp`]): a shot whose client showed
    /// an older tick is not rewound. 0 turns lag compensation off; at most 59 (the history
    /// kept); default 24, 400 ms.
    pub max_rewind_ticks: u64,
    /// How far a shot is heard, as an event, metres. 1 to 20,000; default 2000.
    pub shot_reach_m: u64,
}

/// The sound level under which an event of a sound no longer reaches anyone, decibels: a quiet
/// open field.
pub const AMBIENT_DB: f64 = 30.0;

/// How far a sound of `level_db` at one metre reaches, metres: where it falls to
/// [`AMBIENT_DB`] by the inverse square of the distance, at most the farthest an event reaches.
pub fn audible_reach_m(level_db: f64) -> f64 {
    if !level_db.is_finite() {
        return 0.0;
    }
    // 10 to the power x is e to the x ln 10.
    let x = (level_db - AMBIENT_DB) / 20.0 * std::f64::consts::LN_10;
    gamecraft_math::Portable::pexp(x).clamp(0.0, MAX_EVENT_REACH_M)
}

/// The most events waiting for the next packets; more are dropped and counted.
pub const MAX_PENDING_EVENTS: usize = 1024;

/// The most events a client keeps for its host.
const EVENTS_KEPT: usize = 256;

/// The most notices a client keeps showing and a server keeps for seats that join: as many
/// as the session keeps messages (`gamecraft_engine` keeps a hundred); the oldest goes.
pub const MAX_NOTICES_KEPT: usize = 100;

/// The most notices a client keeps for a host that never takes them.
const NOTICES_FRESH_KEPT: usize = 256;

/// How far the server's clock must go back for a client to take it for a new run, whose
/// notices start over: a packet overtaken on the way is a few ticks late, never two seconds.
pub const RUN_RESTART_TICKS: u64 = 120;

/// What becomes of the characters a seat plays when its client drops
/// (`docs/design/networking.md`, *Joining late, dropping, coming back*). The server applies it
/// in [`NetServer::run_requests`], as journaled commands of its session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AbsentRule {
    /// A neutral input once (no walking, no running, no firing, no aiming): the character
    /// stands where it stood.
    #[default]
    Neutral,
    /// Nothing: the last input holds.
    Hold,
    /// The character goes back to its behaviour (`sim.release`).
    Release,
    /// The character is taken out of the world (`entity.remove`); a client that returns is
    /// given a free character.
    Remove,
}

impl AbsentRule {
    /// Every rule, in the order of its names.
    pub const ALL: [AbsentRule; 4] = [
        AbsentRule::Neutral,
        AbsentRule::Hold,
        AbsentRule::Release,
        AbsentRule::Remove,
    ];

    /// The rule's name.
    pub fn name(self) -> &'static str {
        match self {
            AbsentRule::Neutral => "neutral",
            AbsentRule::Hold => "hold",
            AbsentRule::Release => "release",
            AbsentRule::Remove => "remove",
        }
    }

    /// The rule of a name; an unknown one is an error that lists them.
    pub fn parse(name: &str) -> Result<AbsentRule, NetError> {
        AbsentRule::ALL
            .into_iter()
            .find(|rule| rule.name() == name)
            .ok_or_else(|| {
                config_error(
                    "absent",
                    format!("`{name}`; it is one of neutral, hold, release and remove"),
                )
            })
    }

    /// The commands the rule runs for an absent seat's characters, in order.
    pub fn commands(self, owned: &[EntityId]) -> Vec<(&'static str, Value)> {
        owned
            .iter()
            .filter_map(|id| match self {
                AbsentRule::Neutral => Some((
                    "sim.input",
                    json!({
                        "entity": id.0, "forward": 0.0, "right": 0.0, "run": false,
                        "fire": false, "aiming": false, "jump": false,
                    }),
                )),
                AbsentRule::Hold => None,
                AbsentRule::Release => Some(("sim.release", json!({"entity": id.0}))),
                AbsentRule::Remove => Some(("entity.remove", json!({"id": id.0}))),
            })
            .collect()
    }
}

impl Default for SessionConfig {
    fn default() -> SessionConfig {
        SessionConfig {
            fingerprint: 0,
            engine: String::new(),
            seed: None,
            timeout_ticks: 600,
            input_target_ticks: 2,
            max_input_ahead_ticks: 120,
            resend_ticks: 12,
            environment_every_ticks: 60,
            soil_every_ticks: 15,
            session_budget_bytes: 1200,
            max_seats: 128,
            open_game_master: false,
            absent: AbsentRule::Neutral,
            absent_keep_ticks: 18_000,
            check_ticks: 120,
            max_rewind_ticks: DEFAULT_MAX_REWIND_TICKS,
            shot_reach_m: 2000,
        }
    }
}

/// An error for a field of the configuration.
fn config_error(field: &'static str, detail: String) -> NetError {
    NetError::Config { field, detail }
}

impl SessionConfig {
    /// Whether every field is within what it may be; the error names the field.
    pub fn validate(&self) -> Result<(), NetError> {
        let ranges: [(&'static str, u64, u64, u64); 10] = [
            (
                "max_rewind_ticks",
                self.max_rewind_ticks,
                0,
                HISTORY_TICKS as u64 - 1,
            ),
            ("shot_reach_m", self.shot_reach_m, 1, 20_000),
            ("absent_keep_ticks", self.absent_keep_ticks, 1, 2_160_000),
            ("check_ticks", self.check_ticks, 1, 36_000),
            ("timeout_ticks", self.timeout_ticks, 1, 2_160_000),
            ("input_target_ticks", self.input_target_ticks, 0, 60),
            ("max_input_ahead_ticks", self.max_input_ahead_ticks, 1, 600),
            ("resend_ticks", self.resend_ticks, 1, 600),
            (
                "environment_every_ticks",
                self.environment_every_ticks,
                1,
                36_000,
            ),
            ("soil_every_ticks", self.soil_every_ticks, 1, 36_000),
        ];
        for (field, value, least, most) in ranges {
            if !(least..=most).contains(&value) {
                return Err(config_error(
                    field,
                    format!("{value}; it is a number of ticks from {least} to {most}"),
                ));
            }
        }
        if !(64..=MAX_PACKET_BYTES).contains(&self.session_budget_bytes) {
            return Err(config_error(
                "session_budget_bytes",
                format!(
                    "{}; a session packet has 64 to {MAX_PACKET_BYTES} bytes (1200 fits a \
                     datagram on most paths)",
                    self.session_budget_bytes
                ),
            ));
        }
        if !(1..=MAX_CLIENTS).contains(&self.max_seats) {
            return Err(config_error(
                "max_seats",
                format!("{}; a server has 1 to {MAX_CLIENTS} seats", self.max_seats),
            ));
        }
        if self.engine.len() > crate::control::MAX_TEXT_BYTES {
            return Err(config_error(
                "engine",
                format!(
                    "{} bytes; an engine version has at most {}",
                    self.engine.len(),
                    crate::control::MAX_TEXT_BYTES
                ),
            ));
        }
        Ok(())
    }
}

/// Whether a seat is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatState {
    /// Its client is connected and heard from.
    Connected,
    /// Its client left or was not heard from for `timeout_ticks`; the seat waits with its
    /// token.
    Absent,
}

impl SeatState {
    /// The state's name, as `net.state` writes it.
    pub fn name(self) -> &'static str {
        match self {
            SeatState::Connected => "connected",
            SeatState::Absent => "absent",
        }
    }
}

/// What the server counted for one seat (AGENTS.md rules 4 and 18).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SeatStats {
    /// Inputs taken into the buffer, each tick once.
    pub inputs_buffered: u64,
    /// Inputs applied in their tick.
    pub inputs_applied: u64,
    /// Ticks after the seat's first input whose input had not arrived when the tick came.
    pub inputs_missing: u64,
    /// Inputs for a tick too far ahead, dropped.
    pub inputs_too_far: u64,
    /// Requests received.
    pub requests: u64,
    /// Requests refused by the command's right (`rights`).
    pub refused_requests: u64,
    /// Edits of the document sent.
    pub doc_edits: u64,
    /// Records of moving entities sent.
    pub records_sent: u64,
    /// Moving entities the client was told to drop.
    pub records_dropped: u64,
    /// Falls the seat was told ([`crate::fall`]): once at the fall, and once more when the
    /// body came to rest.
    pub falls_sent: u64,
    /// Falls the seat was told are over: the character is up again, gone, or out of its sight.
    pub falls_dropped: u64,
    /// Their bytes, as the words were written.
    pub fall_bytes: u64,
    /// Session packets sent.
    pub session_packets: u64,
    /// Their bytes.
    pub session_bytes: u64,
    /// Packets that were not packets of this protocol, or not one a client sends.
    pub bad_packets: u64,
    /// Messages of the reliable channel that were malformed or not a client's.
    pub bad_messages: u64,
    /// Interest checks sent ([`crate::interest`]).
    pub checks_sent: u64,
    /// Answers whose hash was the server's.
    pub checks_matched: u64,
    /// Answers whose hash differed.
    pub checks_differed: u64,
    /// Checks whose answer never came: lost on the way, or later than the next check (one is
    /// sent every `check_ticks` for the one before it that still waited,
    /// [`SeatStats::checks_sent`]), or the seat left while it waited. Until 2026-12-27 these
    /// were in no count, and nothing said the seat's interest was not compared for them.
    pub checks_unanswered: u64,
    /// Times every entity was sent whole again because checks in a row differed.
    pub repairs: u64,
    /// Events sent to the seat.
    pub events_sent: u64,
    /// Notices sent to the seat: messages shown (`message.show`) it was there for and, when it
    /// joined, those still showing.
    pub notices_sent: u64,
    /// Roles the host gave the seat, the one it asked for aside.
    pub role_changes: u64,
    /// Readings refused because they named, or were about, a moving entity the seat does not
    /// hold ([`crate::Knowledge`]).
    pub refused_unknown: u64,
    /// Replies cut down to what the seat holds.
    pub censored_replies: u64,
    /// Rows, references, counts and sentences left out of the seat's replies.
    pub hidden: u64,
    /// Replies too big for the channel, answered with a sentence instead.
    pub oversized_replies: u64,
    /// Cells that came into the seat's resident set (`crate::resident`).
    pub cells_entered: u64,
    /// Cells that left it.
    pub cells_left: u64,
    /// Records of entities that do not move, sent as a cell of the seat's resident set came in.
    pub static_records_sent: u64,
    /// Records of entities that do not move, dropped as their cell left.
    pub static_records_dropped: u64,
    /// Edits of the document that carried a change of the soil layer, and the soils table
    /// when it changed: a dig, a dump, a rut written, what a cell that came in holds.
    pub soil_edits: u64,
    /// Soil samples they named, set and gone.
    pub soil_samples_sent: u64,
    /// Their bytes, as the soil and the soils of those edits were written.
    pub soil_bytes: u64,
    /// Edits of the document that carried a change of the terrain, and the strokes they
    /// named: a bump a game master raised, a stroke undone, the terrain at a join.
    pub terrain_edits: u64,
    /// Strokes they named, over those edits.
    pub terrain_strokes_sent: u64,
    /// Their bytes, as the terrain of those edits was written.
    pub terrain_bytes: u64,
}

/// What the server counted besides its seats.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionStats {
    /// Hellos refused.
    pub refused: u64,
    /// Bad packets of connections without a seat.
    pub bad_packets: u64,
    /// Edits of the document made.
    pub doc_edits: u64,
    /// Absent seats given up after `absent_keep_ticks`.
    pub seats_given_up: u64,
    /// Commands of the absent rule run.
    pub absent_commands: u64,
    /// Events raised ([`NetServer::emit`]).
    pub events: u64,
    /// Events dropped: too many waiting, or too many for one packet.
    pub events_dropped: u64,
    /// Shots rewound that met a character as their shooter saw it, and were carried to it.
    pub rewinds_hit: u64,
    /// Shots rewound that met nobody: they fly on as ordinary rounds.
    pub rewinds_missed: u64,
    /// Shots whose client showed a tick older than the cap allows: not rewound.
    pub rewinds_refused: u64,
    /// Messages shown that the host noted ([`NetServer::note_messages`]).
    pub notices: u64,
    /// Messages shown that could not be written for the seats.
    pub notices_dropped: u64,
    /// Roles the host gave ([`NetServer::set_role`]).
    pub role_changes: u64,
    /// Changes of the soil layer and of the soils table sent, to a seat ([`SeatStats`]).
    pub soil_edits: u64,
    /// Soil samples they named, over every seat.
    pub soil_samples_sent: u64,
    /// Changes of the terrain sent, over every seat ([`SeatStats`]), and the strokes they
    /// named.
    pub terrain_edits: u64,
    /// Strokes they named, over every seat.
    pub terrain_strokes_sent: u64,
    /// Changes of the terrain not sent: the server's terrain became one the clients cannot
    /// hold, a heightmap whose samples they were not given (`terrain.bake` in a served
    /// world). The clients keep the ground they were last given.
    pub terrain_edits_unsent: u64,
}

/// One seat of the server.
#[derive(Clone, Debug)]
struct Seat {
    name: String,
    role: Role,
    token: u64,
    target: String,
    conn: Option<ClientId>,
    owned: Vec<EntityId>,
    state: SeatState,
    joined_at: u64,
    last_heard: u64,
    outbox: Outbox,
    inbox: Inbox,
    /// Units arrived since the last acknowledgement was sent.
    ack_due: bool,
    /// The inputs waiting for their tick.
    inputs: BTreeMap<u64, Vec<u8>>,
    /// The newest tick an input was buffered for.
    newest_input: Option<u64>,
    /// The first tick an input was buffered for: a tick before it has no input to miss.
    first_input: Option<u64>,
    /// The record of each moving entity the client holds, as it was sent.
    records: BTreeMap<EntityId, Entity>,
    /// The fall of each character it holds that the client was told, as it was sent: nothing
    /// for one whose fall it was told is over, and for one it was told nothing of.
    falls: BTreeMap<EntityId, FallWord>,
    /// The seat's resident cells, by the streamer's rule round its view points
    /// ([`crate::resident`]): `None` while it looked at nothing, when it holds everything.
    residency: Option<Residency>,
    /// The entities that do not move whose records the client holds, each with the cell it
    /// stood in when it was sent.
    statics: BTreeMap<EntityId, Cell>,
    /// The interest check sent last and not yet answered.
    check: Option<Check>,
    /// Checks in a row whose answer differed.
    check_misses: u32,
    /// The seat's round trip, measured with echoes.
    echo: Echo,
    stats: SeatStats,
}

/// What happened that the host must act on.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A client took a seat, or returned to one with its token.
    Joined {
        /// The seat.
        seat: u32,
        /// Its role.
        role: Role,
        /// The entities it plays.
        owned: Vec<EntityId>,
    },
    /// A client sent a command for the server's session.
    Request {
        /// The seat that sent it.
        seat: u32,
        /// Its role.
        role: Role,
        /// The client's number for it; the reply names it ([`NetServer::reply`]).
        id: u64,
        /// The command id.
        method: String,
        /// Its parameters.
        params: Value,
    },
    /// A seat's client left or was not heard from: its characters no longer get its input,
    /// and the absent rule ([`AbsentRule`]) is applied to them.
    Absent {
        /// The seat.
        seat: u32,
        /// The entities it played.
        owned: Vec<EntityId>,
    },
    /// An absent seat waited `absent_keep_ticks` and was given up: its token no longer
    /// returns it.
    Gone {
        /// The seat.
        seat: u32,
        /// The entities it played.
        owned: Vec<EntityId>,
    },
}

/// The entities that move, and what hangs on them: every entity with a `character` or a
/// `body` component, and everything below one. Their records travel with their replicas.
pub fn moving(world: &World) -> BTreeSet<EntityId> {
    let mut children: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    let mut roots = Vec::new();
    for entity in world.entities() {
        if let Some(parent) = entity.parent {
            children.entry(parent).or_default().push(entity.id);
        }
        if entity.character().is_some() || entity.body().is_some() {
            roots.push(entity.id);
        }
    }
    family(&children, roots)
}

/// `roots` and everything below them in `children`.
pub(crate) fn family(
    children: &BTreeMap<EntityId, Vec<EntityId>>,
    roots: impl IntoIterator<Item = EntityId>,
) -> BTreeSet<EntityId> {
    let mut out = BTreeSet::new();
    let mut stack: Vec<EntityId> = roots.into_iter().collect();
    while let Some(id) = stack.pop() {
        if out.insert(id)
            && let Some(kids) = children.get(&id)
        {
            stack.extend(kids.iter().copied());
        }
    }
    out
}

/// The record of a moving entity as it travels: without its pose, which the replicas carry.
pub fn record(entity: &Entity) -> Entity {
    let mut record = entity.clone();
    record.position = [0.0; 3];
    record.rotation_y_deg = 0.0;
    record.pitch_deg = 0.0;
    record.roll_deg = 0.0;
    record
}

/// What a link counted, both ways (`net.profile`): `{packets: {sent, received}, bytes: {sent,
/// received}}` from the flat counters `packets_sent`, `bytes_sent`, `packets_received` and
/// `bytes_received`; a client keeps them under `replication` of its `net.state`.
pub fn counted(counters: &Value) -> Value {
    let flat = match counters.get("replication") {
        Some(replication) => replication,
        None => counters,
    };
    let of = |name: &str| flat.get(name).cloned().unwrap_or(Value::Null);
    json!({
        "packets": { "sent": of("packets_sent"), "received": of("packets_received") },
        "bytes": { "sent": of("bytes_sent"), "received": of("bytes_received") },
    })
}

/// How many entries the session's journal has recorded in all its epochs: where the document
/// stream stands.
pub fn total_journal(session: &gamecraft_engine::Session) -> u64 {
    session
        .journal()
        .map_or(0, gamecraft_engine::journal::Journal::total_entries)
}

/// Adds to a counter without ever wrapping.
fn count(slot: &mut u64, n: u64) {
    *slot = slot.saturating_add(n);
}

/// What moved in the soil layer from `before` to `now`, in one walk of both in the order of
/// their samples: a sample of both that differs, or only of `now`, is set as it is now; one
/// only of `before` is gone ([`SoilEdit`]). A layer that appeared or left is every sample.
fn soil_diff(before: Option<&SoilLayer>, now: Option<&SoilLayer>) -> SoilEdit {
    let empty = SoilLayer::default();
    let before = before.unwrap_or(&empty);
    let now = now.unwrap_or(&empty);
    let mut edit = SoilEdit::default();
    let mut now = now.iter();
    let mut before = before.iter();
    let (mut x, mut y) = (now.next(), before.next());
    while x.is_some() || y.is_some() {
        match (x, y) {
            (Some(a), Some(b)) => match a.at.cmp(&b.at) {
                std::cmp::Ordering::Less => {
                    edit.set.push(a.clone());
                    x = now.next();
                }
                std::cmp::Ordering::Greater => {
                    edit.gone.push(b.at);
                    y = before.next();
                }
                std::cmp::Ordering::Equal => {
                    if a != b {
                        edit.set.push(a.clone());
                    }
                    x = now.next();
                    y = before.next();
                }
            },
            (Some(a), None) => {
                edit.set.push(a.clone());
                x = now.next();
            }
            (None, Some(b)) => {
                edit.gone.push(b.at);
                y = before.next();
            }
            (None, None) => break,
        }
    }
    edit
}

/// How many bytes an edit's soil takes as it travels; 0 when it carries none.
fn soil_bytes(soil: Option<&SoilEdit>) -> Result<u64, NetError> {
    let Some(edit) = soil else {
        return Ok(0);
    };
    let json = edit.to_json()?;
    serde_json::to_string(&json)
        .map(|text| text.len() as u64)
        .map_err(|e| NetError::Malformed {
            what: "soil",
            detail: format!("the soil layer cannot be written: {e}"),
        })
}

/// How many bytes an edit's terrain takes as it travels; 0 when it carries none.
fn terrain_bytes(terrain: Option<&TerrainChange>) -> Result<u64, NetError> {
    let Some(change) = terrain else {
        return Ok(0);
    };
    let json = change.to_json()?;
    serde_json::to_string(&json)
        .map(|text| text.len() as u64)
        .map_err(|e| NetError::Malformed {
            what: "terrain",
            detail: format!("the terrain cannot be written: {e}"),
        })
}

/// The server's side of a session.
#[derive(Clone, Debug)]
pub struct NetServer {
    config: SessionConfig,
    replication: Server,
    seats: BTreeMap<u32, Seat>,
    /// The characters the host plays itself ([`NetServer::set_host_characters`]): a seat is
    /// never given one.
    kept: BTreeSet<EntityId>,
    /// Every open connection, with its seat once it has one.
    conns: BTreeMap<ClientId, Option<u32>>,
    next_seat: u32,
    /// Where the tokens of the seats come from ([`crate::token`]): the system's randomness
    /// unless the configuration names a seed (tests only), or the host gives a source
    /// ([`NetServer::with_tokens`]).
    tokens: crate::token::Tokens,
    /// The document a client starts from: what the fingerprint promises.
    base: World,
    /// The document as the stream last described it.
    shown: World,
    /// The terrain as the stream last described it: what a change of it is a difference
    /// from. The document is the recipe, so the strokes travel, never the ground.
    terrain_shown: Option<Terrain>,
    /// The server's terrain the clients could not be given, the last one: it is counted once,
    /// and sent when it moves to one they can hold.
    terrain_refused: Option<Terrain>,
    /// How many entries the journal had at the last edit.
    journal: u64,
    last_environment_check: u64,
    /// The tick the soil layer was last looked at ([`SessionConfig::soil_every_ticks`]).
    last_soil_flush: u64,
    /// The next tick whose inputs are taken: an input for an earlier one is too late.
    next_input_tick: u64,
    events: Vec<Event>,
    /// Welcomes and refusals, sent with the next packets.
    direct: Vec<(ClientId, Vec<u8>)>,
    /// The seats let go since the host's last look, each with the connection it had and why:
    /// the host closes that socket, so the client learns it ([`NetServer::take_let_go`]).
    /// Before, the server forgot the connection and left the socket open, and a client blocked
    /// in a long frame went on sending into nothing.
    let_go: Vec<(ClientId, String)>,
    /// How many hellos each connection had refused since it connected: a hello that is not
    /// taken (a token that is no seat's, a full server, a world that differs) is answered
    /// with its sentence, and the connection stays for a better one; after
    /// [`MAX_REFUSED_HELLOS`] the connection is let go ([`Self::take_let_go`]), so nobody
    /// tries tokens by the handful. Until 2026-12-28 nothing counted them.
    refused_hellos: BTreeMap<ClientId, u32>,
    /// The exact states of the characters seats play, with the tick they are of
    /// ([`NetServer::note_owners`]).
    owner_states: BTreeMap<EntityId, (u64, Exact)>,
    /// What every fallen body's record says, as the last step left it ([`NetServer::note_falls`]).
    falls: BTreeMap<EntityId, FallWord>,
    /// Events waiting for the next session packets ([`NetServer::emit`]).
    pending_events: Vec<NetEvent>,
    /// The newest message of the session the host noted ([`NetServer::note_messages`]).
    message_seq: u64,
    /// The notices still showing, newest last: what a seat that joins now is sent, as a
    /// player who is there sees what still shows.
    showing: Vec<Notice>,
    /// Where the characters stood, for lag compensation.
    history: PoseHistory,
    /// Shots asked for by inputs that said which tick their client showed: seat, entity, the
    /// tick the input is for, the tick shown.
    fires: Vec<(u32, EntityId, u64, u64)>,
    /// The rule of the seats' resident cells: the streamer's settings, `radius_m`, `band_m`
    /// and `cell_m` ([`NetServer::with_residency`]).
    residency: StreamingSettings,
    /// The same settings, checked, as an unplaced residency each seat starts from.
    unplaced: Residency,
    /// The entities that do not move by the cell they stand in, as the document the stream
    /// last described it ([`Standing`]).
    standing: Standing,
    /// The same, of the document every client opened ([`NetServer::base`]): what a client
    /// keeps of it at its join, by its resident cells.
    standing_base: Standing,
    /// The absent rule and keep followed now: the world's `network` rules where it gives
    /// them, else the configuration's ([`NetServer::follow`]).
    absent: (AbsentRule, u64),
    stats: SessionStats,
}

/// What a client is told of a burst; `None` for any other event. It is of no entity, so the one
/// who threw is told as well (a seat's own entity's events are not sent to it, and nobody draws
/// a burst before the server says it): whose doing it was is the `who` of its data. A name is
/// cut to 64 characters, and left out when the whole would pass [`MAX_EVENT_DATA_BYTES`].
fn burst_said(now: u64, kind: &gamecraft_sim::EventKind, least_m: f64) -> Option<NetEvent> {
    let gamecraft_sim::EventKind::Burst {
        by,
        who,
        point,
        item_prefab,
        round,
        surface,
        effect,
        level_db,
        sound_event,
        ..
    } = kind
    else {
        return None;
    };
    let mut data = Map::new();
    data.insert("by".into(), json!(by.name()));
    if let Some(who) = who {
        data.insert("who".into(), json!(who.0));
    }
    if let Some(level_db) = level_db {
        data.insert("level_db".into(), json!(level_db));
    }
    for (name, said) in [
        ("effect", effect),
        ("event", sound_event),
        ("surface", surface),
        ("round", round),
        ("prefab", item_prefab),
    ] {
        if let Some(said) = said {
            let cut: String = said.chars().take(64).collect();
            data.insert(name.into(), json!(cut));
            if Value::Object(data.clone()).to_string().len() > MAX_EVENT_DATA_BYTES {
                data.remove(name);
            }
        }
    }
    Some(NetEvent {
        tick: now,
        kind: "burst".to_string(),
        entity: None,
        at: *point,
        reach_m: level_db.map_or(least_m, |db| audible_reach_m(db).max(least_m)),
        data: Value::Object(data),
    })
}

impl NetServer {
    /// A server of the document `world` (the one the project opens to, which every client
    /// opens too), replicating with `replication`. An invalid configuration is an error that
    /// names its field.
    pub fn new(
        config: SessionConfig,
        replication: ServerConfig,
        world: &World,
    ) -> Result<NetServer, NetError> {
        config.validate()?;
        // The seats' resident cells are at least as wide as the relevancy, so that a mover
        // a seat is shown stands on ground it holds (`crate::resident`): the streamer's
        // defaults, widened to `enter_m` and `leave_m` when those reach further.
        let radius_m = DEFAULT_RADIUS_M.max(replication.enter_m).min(MAX_RADIUS_M);
        let band_m = DEFAULT_BAND_M
            .max(replication.leave_m - radius_m)
            .min(MAX_BAND_M);
        let residency = StreamingSettings {
            radius_m,
            band_m,
            ..StreamingSettings::default()
        };
        let unplaced = Self::checked(residency)?;
        check_agreement(&replication, &residency)?;
        let mut tokens = crate::token::Tokens::system();
        if let Some(seed) = config.seed {
            tokens = crate::token::Tokens::seeded_for_tests(seed);
        }
        let movers = moving(world);
        let standing = Standing::of(world, &movers, residency.cell_m);
        Ok(NetServer {
            absent: (config.absent, config.absent_keep_ticks),
            config,
            replication: Server::new(replication)?,
            seats: BTreeMap::new(),
            kept: BTreeSet::new(),
            conns: BTreeMap::new(),
            next_seat: 1,
            tokens,
            base: world.clone(),
            shown: world.clone(),
            terrain_shown: world.terrain.clone(),
            terrain_refused: None,
            journal: 0,
            last_environment_check: 0,
            last_soil_flush: 0,
            owner_states: BTreeMap::new(),
            falls: BTreeMap::new(),
            pending_events: Vec::new(),
            message_seq: 0,
            showing: Vec::new(),
            history: PoseHistory::new(),
            fires: Vec::new(),
            residency,
            unplaced,
            standing_base: standing.clone(),
            standing,
            next_input_tick: 0,
            events: Vec::new(),
            let_go: Vec::new(),
            refused_hellos: BTreeMap::new(),
            direct: Vec::new(),
            stats: SessionStats::default(),
        })
    }

    /// The configuration.
    /// The seats let go since the last call, each with the connection it had and why: the
    /// host closes those sockets, saying it (as [`Serving`](crate::Serving) does), so that a
    /// client learns it was let go and returns with its token instead of sending into a
    /// connection nobody reads.
    pub fn take_let_go(&mut self) -> Vec<(ClientId, String)> {
        std::mem::take(&mut self.let_go)
    }

    pub fn config(&self) -> &SessionConfig {
        &self.config
    }

    /// Where the tokens of the seats come from: a `u64` that is never 0, one draw a token.
    /// A host that gives nothing gets the system's randomness ([`crate::token`]).
    pub fn with_tokens(&mut self, source: crate::token::TokenSource) {
        self.tokens = crate::token::Tokens::from(source);
    }

    /// The rule of the seats' resident cells (`docs/design/streaming.md`, *A client's
    /// resident set*): the streamer's settings. `radius_m`, `band_m` and `cell_m` decide
    /// which cells' records a seat is sent; the frame budgets are not used here, nothing is
    /// drawn. A server made with [`NetServer::new`] starts from the streamer's defaults,
    /// widened to the replication's `enter_m` and `leave_m` when those reach further.
    pub fn residency(&self) -> &StreamingSettings {
        &self.residency
    }

    /// The same server, keeping its seats the records of the cells round their views by
    /// `settings`. The settings are checked, and so is their agreement with the replication's
    /// relevancy ([`crate::resident`]): `enter_m` within `radius_m` and `leave_m` within
    /// `radius_m + band_m`, else a relevant mover would stand in a cell its client does not
    /// hold; the error names both and what to use.
    pub fn with_residency(mut self, settings: StreamingSettings) -> Result<NetServer, NetError> {
        self.unplaced = Self::checked(settings)?;
        check_agreement(self.replication.config(), &settings)?;
        self.standing = Standing::of(&self.shown, &moving(&self.shown), settings.cell_m);
        self.standing_base = Standing::of(&self.base, &moving(&self.base), settings.cell_m);
        self.residency = settings;
        Ok(self)
    }

    /// The settings checked, as a residency that was given no view yet.
    fn checked(settings: StreamingSettings) -> Result<Residency, NetError> {
        Residency::new(settings)
            .map_err(|e| NetError::Session(format!("the resident cells' settings: {e}")))
    }

    /// The replication core, for its counts and relevant sets.
    pub fn replication(&self) -> &Server {
        &self.replication
    }

    /// A connection opened; its first packet must be a hello.
    pub fn connect(&mut self, conn: ClientId) -> Result<(), NetError> {
        if self.conns.contains_key(&conn) {
            return Err(NetError::ClientExists(conn.0));
        }
        if self.conns.len() >= MAX_CLIENTS {
            return Err(NetError::TooLarge {
                what: "the number of connections",
                size: self.conns.len().saturating_add(1),
                max: MAX_CLIENTS,
            });
        }
        self.conns.insert(conn, None);
        self.refused_hellos.remove(&conn);
        Ok(())
    }

    /// A connection closed: its seat goes absent.
    pub fn disconnect(&mut self, conn: ClientId) -> Result<(), NetError> {
        match self.conns.remove(&conn) {
            Some(Some(seat)) => {
                self.make_absent(seat);
                Ok(())
            }
            Some(None) => Ok(()),
            None => Err(NetError::UnknownClient(conn.0)),
        }
    }

    /// The seat goes absent: its connection and everything the replication knew of it go.
    fn make_absent(&mut self, seat_id: u32) {
        self.make_absent_because(seat_id, None);
    }

    /// [`NetServer::make_absent`], and with `why` the seat's connection is the host's to
    /// close, saying it: the seat was let go, not lost.
    fn make_absent_because(&mut self, seat_id: u32, why: Option<&str>) {
        let Some(seat) = self.seats.get_mut(&seat_id) else {
            return;
        };
        if seat.state == SeatState::Absent {
            return;
        }
        seat.state = SeatState::Absent;
        seat.inputs.clear();
        // What it was told of the falls goes with the records: a client that returns starts
        // afresh and is told again, or it would never hear of the bodies that lie.
        seat.records.clear();
        seat.falls.clear();
        // A client that returns is sent the document afresh: its cells are placed again then.
        seat.statics.clear();
        seat.residency = None;
        if let Some(conn) = seat.conn.take() {
            // The replication forgets the client whole, so a client that never acknowledged
            // leaves nothing behind (its list of entities to tell it left among them).
            let _ = self.replication.remove_client(conn);
            self.conns.remove(&conn);
            if let Some(why) = why {
                self.let_go.push((conn, why.to_string()));
            }
        }
        self.events.push(Event::Absent {
            seat: seat_id,
            owned: seat.owned.clone(),
        });
    }

    /// Counts a bad packet against the seat, or the server when there is none.
    fn bad(&mut self, seat: Option<u32>) {
        match seat.and_then(|seat| self.seats.get_mut(&seat)) {
            Some(seat) => count(&mut seat.stats.bad_packets, 1),
            None => count(&mut self.stats.bad_packets, 1),
        }
    }

    /// Takes a packet of the connection `conn` at tick `now`; `world` is the server's running
    /// world, from which a new player is given a character. Any bytes whatever give `Ok` or an
    /// error, and an error changes nothing but the counts of bad packets.
    pub fn receive(
        &mut self,
        now: u64,
        conn: ClientId,
        bytes: &[u8],
        world: &World,
    ) -> Result<(), NetError> {
        let Some(slot) = self.conns.get(&conn).copied() else {
            count(&mut self.stats.bad_packets, 1);
            return Err(NetError::UnknownClient(conn.0));
        };
        let kind = match packet_type(bytes) {
            Ok(kind) => kind,
            Err(error) => {
                self.bad(slot);
                return Err(error);
            }
        };
        let result = match (kind, slot) {
            (TYPE_HELLO, _) => match Hello::decode(bytes) {
                Ok(hello) => self.hello(now, conn, slot, hello, world),
                Err(error) => Err(error),
            },
            (TYPE_INPUT, Some(seat)) => self.input(now, seat, conn, bytes),
            (TYPE_SESSION, Some(seat)) => self.session_packet(now, seat, bytes),
            (TYPE_ECHO, seat) => {
                // An echo is answered with the next packet; an answer to this side's own
                // request measures the seat's round trip.
                let mut unseated = Echo::default();
                let echo = match seat.and_then(|id| self.seats.get_mut(&id)) {
                    Some(seat) => &mut seat.echo,
                    None => &mut unseated,
                };
                echo.arrived(bytes, now);
                if let Some(answer) = echo.take_answer(now) {
                    self.direct.push((conn, answer));
                }
                Ok(())
            }
            (_, None) => Err(NetError::Malformed {
                what: "packet type",
                detail: format!(
                    "{kind} before a hello; a connection opens with a hello (4) and waits for \
                     the welcome"
                ),
            }),
            _ => Err(NetError::Malformed {
                what: "packet type",
                detail: format!(
                    "{kind} is not a packet a client sends; a client sends input (2), session \
                     (3), hello (4) and echo (7) packets"
                ),
            }),
        };
        if result.is_err() {
            self.bad(slot);
        }
        result
    }

    /// Refuses a hello with `reason`; the connection stays for a better hello, until it had
    /// [`MAX_REFUSED_HELLOS`] refused: then it is let go too, and the host closes its socket.
    fn refuse(&mut self, conn: ClientId, reason: String) {
        count(&mut self.stats.refused, 1);
        let refused = self.refused_hellos.entry(conn).or_default();
        *refused = refused.saturating_add(1);
        let refused = *refused;
        self.direct.push((conn, Refusal { reason }.encode()));
        if refused >= MAX_REFUSED_HELLOS {
            let _ = self.refused_hellos.remove(&conn);
            self.conns.remove(&conn);
            self.let_go.push((
                conn,
                format!(
                    "{MAX_REFUSED_HELLOS} hellos were refused on this connection; it is closed"
                ),
            ));
        }
    }

    /// The first entity in id order with a `character` component, standing on its own, that
    /// no seat plays and the host does not keep.
    fn claim(&self, world: &World) -> Option<EntityId> {
        let mut taken: BTreeSet<EntityId> = self
            .seats
            .values()
            .flat_map(|seat| seat.owned.iter().copied())
            .collect();
        taken.extend(self.kept.iter().copied());
        world
            .entities()
            .filter(|entity| entity.character().is_some() && entity.parent.is_none())
            .map(|entity| entity.id)
            .find(|id| !taken.contains(id))
    }

    fn hello(
        &mut self,
        now: u64,
        conn: ClientId,
        slot: Option<u32>,
        hello: Hello,
        world: &World,
    ) -> Result<(), NetError> {
        // A hello repeated after the welcome was lost: the same welcome again.
        if let Some(seat) = slot {
            return self.welcome(now, conn, seat);
        }
        if hello.engine != self.config.engine {
            self.refuse(
                conn,
                format!(
                    "the server runs engine {} and this client engine {}: run the same \
                     engine version on both",
                    self.config.engine, hello.engine
                ),
            );
            return Ok(());
        }
        if hello.fingerprint != self.config.fingerprint {
            self.refuse(
                conn,
                format!(
                    "the server's project has the fingerprint {:016x} and this client's \
                     {:016x}: open the same game, with the same packs, on both",
                    self.config.fingerprint, hello.fingerprint
                ),
            );
            return Ok(());
        }
        let connected = self
            .seats
            .values()
            .filter(|seat| seat.state == SeatState::Connected)
            .count();
        if connected >= self.config.max_seats {
            self.refuse(
                conn,
                format!(
                    "the server is full: {connected} seats of {} are taken; try again later",
                    self.config.max_seats
                ),
            );
            return Ok(());
        }
        if hello.token == 0 && hello.role == Role::GameMaster && !self.config.open_game_master {
            self.refuse(
                conn,
                "this server seats no game master who asks: join as a player or a spectator \
                 and ask the host for `net.role` with role `game_master`"
                    .to_string(),
            );
            return Ok(());
        }
        let seat_id = if hello.token != 0 {
            let found = self
                .seats
                .iter()
                .find(|(_, seat)| seat.token == hello.token && seat.state == SeatState::Absent)
                .map(|(id, _)| *id);
            let Some(seat_id) = found else {
                self.refuse(
                    conn,
                    "no absent seat has this token; leave the token out to take a new seat"
                        .to_string(),
                );
                return Ok(());
            };
            // A character the absent rule took out (or a master removed) is played no more;
            // a player left with none is given a free one, if there is one.
            let claim = self.claim(world);
            if let Some(seat) = self.seats.get_mut(&seat_id) {
                seat.owned.retain(|id| world.entity(*id).is_some());
                if seat.owned.is_empty()
                    && seat.role == Role::Player
                    && let Some(id) = claim
                {
                    seat.owned.push(id);
                }
            }
            seat_id
        } else {
            let owned = match hello.role {
                Role::Player => match self.claim(world) {
                    Some(id) => vec![id],
                    None => {
                        self.refuse(
                            conn,
                            "no character is free to play: join as a spectator, or ask a game \
                             master to add one"
                                .to_string(),
                        );
                        return Ok(());
                    }
                },
                Role::Spectator | Role::GameMaster => Vec::new(),
            };
            if self.seats.len() >= MAX_CLIENTS {
                // The absent seat that waited longest makes room.
                let oldest = self
                    .seats
                    .iter()
                    .filter(|(_, seat)| seat.state == SeatState::Absent)
                    .min_by_key(|(_, seat)| seat.last_heard)
                    .map(|(id, _)| *id);
                match oldest {
                    Some(id) => {
                        self.seats.remove(&id);
                    }
                    None => {
                        self.refuse(conn, "the server has no seat left".to_string());
                        return Ok(());
                    }
                }
            }
            let seat_id = self.next_seat;
            if seat_id == u32::MAX {
                self.refuse(conn, "the server has numbered all its seats".to_string());
                return Ok(());
            }
            self.next_seat = seat_id.saturating_add(1);
            let token = self.tokens.draw();
            self.seats.insert(
                seat_id,
                Seat {
                    name: hello.name.clone(),
                    role: hello.role,
                    token,
                    target: hello.target.clone(),
                    conn: None,
                    owned,
                    state: SeatState::Absent,
                    joined_at: now,
                    last_heard: now,
                    outbox: Outbox::new(),
                    inbox: Inbox::new(),
                    ack_due: false,
                    inputs: BTreeMap::new(),
                    newest_input: None,
                    first_input: None,
                    records: BTreeMap::new(),
                    falls: BTreeMap::new(),
                    residency: None,
                    statics: BTreeMap::new(),
                    check: None,
                    check_misses: 0,
                    echo: Echo::default(),
                    stats: SeatStats::default(),
                },
            );
            seat_id
        };
        // The seat's resident cells: round the characters it plays, as the world has them
        // now (the replication looks from their replicas from its next packet). A seat that
        // plays nothing looked at nothing yet, and holds everything (`crate::resident`).
        let views: Vec<[f64; 3]> = self
            .seats
            .get(&seat_id)
            .map(|seat| {
                seat.owned
                    .iter()
                    .filter_map(|id| world.entity(*id))
                    .map(|entity| entity.position)
                    .collect()
            })
            .unwrap_or_default();
        let mut residency = None;
        if !views.is_empty() {
            let mut placed = self.unplaced.clone();
            placed.update(&views);
            residency = Some(placed);
        }
        let statics: BTreeMap<EntityId, Cell> = residency
            .as_ref()
            .map(|placed| {
                placed
                    .resident()
                    .iter()
                    .flat_map(|cell| {
                        self.standing
                            .in_cell(*cell)
                            .iter()
                            .map(move |id| (*id, *cell))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (join, join_soil, join_terrain) = self.join_edit(residency.as_ref(), &statics)?;
        // The cells come first, so the client makes its document a view of them before the
        // edit tells it what differs within them.
        let cells = residency
            .as_ref()
            .map(|placed| Message::Resident(resident_cells(placed, true)).encode())
            .transpose()?;
        // The messages still showing, as a player who is there sees them: after the document
        // the seat is sent those it is for.
        let still: Vec<(Vec<u8>, Notice)> = self
            .showing
            .iter()
            .filter(|notice| notice.until_tick > now)
            .filter_map(|notice| {
                let bytes = Message::Notice(Box::new(notice.clone())).encode().ok()?;
                Some((bytes, notice.clone()))
            })
            .collect();
        let Some(seat) = self.seats.get_mut(&seat_id) else {
            return Err(NetError::UnknownClient(seat_id));
        };
        self.replication.add_client(conn, &seat.owned)?;
        seat.conn = Some(conn);
        seat.state = SeatState::Connected;
        seat.last_heard = now;
        seat.name = hello.name;
        seat.target = hello.target;
        // A returning client starts afresh: a new channel, and nothing held, the falls it was
        // told included.
        seat.outbox = Outbox::new();
        seat.inbox = Inbox::new();
        seat.records.clear();
        seat.falls.clear();
        seat.residency = residency;
        seat.statics = statics;
        // The cells it starts with came in, as later ones do.
        if let Some(placed) = &seat.residency {
            count(
                &mut seat.stats.cells_entered,
                placed.resident().len() as u64,
            );
        }
        seat.inputs.clear();
        seat.newest_input = None;
        seat.first_input = None;
        // A check that waited when the seat left is answered no more: counted, as one whose
        // answer was lost.
        if seat.check.is_some() {
            count(&mut seat.stats.checks_unanswered, 1);
        }
        seat.check = None;
        seat.check_misses = 0;
        if let Some(bytes) = &cells {
            seat.outbox.push(bytes)?;
        }
        seat.outbox.push(&join)?;
        count(&mut seat.stats.doc_edits, 1);
        // The soil it starts with is what moved since the document was opened, within its
        // cells: counted as the stream's soil is.
        if !join_soil.is_empty() {
            let samples = join_soil.len() as u64;
            let bytes = soil_bytes(Some(&join_soil))?;
            count(&mut seat.stats.soil_edits, 1);
            count(&mut seat.stats.soil_samples_sent, samples);
            count(&mut seat.stats.soil_bytes, bytes);
            count(&mut self.stats.soil_edits, 1);
            count(&mut self.stats.soil_samples_sent, samples);
        }
        // The terrain it starts with is the server's, whole: counted as the stream's is.
        if let Some(terrain) = &join_terrain {
            let strokes = terrain.strokes() as u64;
            let bytes = terrain_bytes(Some(terrain))?;
            count(&mut seat.stats.terrain_edits, 1);
            count(&mut seat.stats.terrain_strokes_sent, strokes);
            count(&mut seat.stats.terrain_bytes, bytes);
            count(&mut self.stats.terrain_edits, 1);
            count(&mut self.stats.terrain_strokes_sent, strokes);
        }
        for (bytes, notice) in &still {
            if notice_is_for(seat, notice) {
                seat.outbox.push(bytes)?;
                count(&mut seat.stats.notices_sent, 1);
            }
        }
        let (role, owned) = (seat.role, seat.owned.clone());
        self.conns.insert(conn, Some(seat_id));
        self.events.push(Event::Joined {
            seat: seat_id,
            role,
            owned,
        });
        self.welcome(now, conn, seat_id)
    }

    /// Queues the welcome of `seat` for `conn`.
    fn welcome(&mut self, now: u64, conn: ClientId, seat_id: u32) -> Result<(), NetError> {
        let Some(seat) = self.seats.get(&seat_id) else {
            return Err(NetError::UnknownClient(seat_id));
        };
        let welcome = Welcome {
            seat: seat_id,
            token: seat.token,
            tick: now,
            send_every_ticks: self.replication.config().send_every_ticks,
            role: seat.role,
            owned: seat.owned.clone(),
        };
        self.direct.push((conn, welcome.encode()?));
        Ok(())
    }

    /// The first edit a joining client gets: what the document the stream shows differs by
    /// from the one both opened, for the entities that do not move, the moving entities of
    /// the opened document to drop (they come with their replicas, when relevant), the soils
    /// the world knows, the soil layer's samples that moved since, and the terrain when its
    /// strokes or its recipe differ from the opened document's. Nothing is replayed: the
    /// cost is the difference, not the hours played. The edit's bytes, the soil it told, and
    /// the terrain.
    ///
    /// For a seat with resident cells (`placed`, and `statics`, what it will hold) the edit
    /// is cut to them: the client keeps of the document it opened what stands in those cells
    /// (`crate::resident::standing_cell`), so the edit drops the movers among those, brings
    /// the records of the cells as the server has them now where the client's own copy is
    /// not that, and drops what the client kept and is gone or moved out of the cells since.
    fn join_edit(
        &self,
        placed: Option<&Residency>,
        statics: &BTreeMap<EntityId, Cell>,
    ) -> Result<(Vec<u8>, SoilEdit, Option<TerrainChange>), NetError> {
        // What moves now comes with their replicas; what stopped moving since the document was
        // opened is a record of its cell, and differs from the client's own copy.
        let movers = moving(&self.shown);
        let mut ids: BTreeSet<EntityId> = self.base.entities().map(|e| e.id).collect();
        ids.extend(self.shown.entities().map(|e| e.id));
        let mut entities: Vec<(EntityId, Option<Entity>)> = Vec::new();
        match placed {
            // A seat that looked at nothing holds the whole document, as before.
            None => {
                entities.extend(
                    movers
                        .iter()
                        .filter(|id| self.base.entity(**id).is_some())
                        .map(|id| (*id, None)),
                );
                for id in ids {
                    if movers.contains(&id) {
                        continue;
                    }
                    let now = self.shown.entity(id);
                    if now != self.base.entity(id) {
                        entities.push((id, now.cloned()));
                    }
                }
            }
            Some(placed) => {
                let cell_m = placed.settings().cell_m;
                // What the client keeps of the document it opened once it made it a view: the
                // entities standing (by their root) in a resident cell.
                let keeps =
                    |entity: &Entity| placed.contains(standing_cell(&self.base, entity, cell_m));
                entities.extend(
                    movers
                        .iter()
                        .filter(|id| self.base.entity(**id).is_some_and(keeps))
                        .map(|id| (*id, None)),
                );
                for id in ids {
                    if movers.contains(&id) {
                        continue;
                    }
                    let own = self.base.entity(id).filter(|entity| keeps(entity));
                    match statics.get(&id) {
                        // In a resident cell now: the server's record where the client's own is
                        // not already that.
                        Some(_) => {
                            if own != self.shown.entity(id) {
                                entities.push((id, self.shown.entity(id).cloned()));
                            }
                        }
                        // Out of every resident cell now: a record the client kept goes.
                        None => {
                            if own.is_some() {
                                entities.push((id, None));
                            }
                        }
                    }
                }
            }
        }
        entities.sort_by_key(|(id, _)| *id);
        let environment = (self.shown.environment != self.base.environment)
            .then(|| self.shown.environment.clone());
        let scenario = (!ScenarioState::of(&self.shown).held_by(&self.base))
            .then(|| ScenarioState::of(&self.shown));
        // The soil: what moved since the document was opened, the samples that stand in the
        // seat's cells where it has some.
        let soils = (self.shown.soils != self.base.soils).then(|| self.shown.soils.clone());
        let moved = soil_diff(self.base.soil.as_ref(), self.shown.soil.as_ref());
        let soil = match placed {
            None => moved,
            Some(placed) => moved.in_cells(placed.resident(), placed.settings().cell_m, &|at| {
                self.shown.soil_sample_at(at)
            }),
        };
        let soil = (!soil.is_empty()).then_some(soil);
        let told = soil.clone().unwrap_or_default();
        // The terrain: whole when it differs from the opened document's, strokes and recipe.
        // The strokes are few, and a client that returns with its token may hold more of them
        // than the document it opened had: whole, whatever it holds comes to the server's.
        let terrain =
            TerrainChange::between(self.base.terrain.as_ref(), self.terrain_shown.as_ref()).map(
                |change| match &self.terrain_shown {
                    Some(now) => TerrainChange::whole(now),
                    None => change,
                },
            );
        let bytes = Message::Document(Box::new(DocEdit {
            journal: self.journal,
            command: None,
            next_entity_id: self.shown.next_entity_id().0,
            entities,
            environment,
            scenario,
            soils,
            soil,
            terrain: terrain.clone(),
        }))
        .encode()?;
        Ok((bytes, told, terrain))
    }

    /// What changed of the terrain from the one the clients hold to the server's, as it
    /// travels: `None` when nothing did, and when the server's terrain is one the clients
    /// cannot hold, a heightmap whose samples they were not given. That one is counted once
    /// and the clients keep the ground they have; when the server's terrain moves on to one
    /// they can hold, the difference from what they hold goes out.
    fn terrain_change(&mut self, now: Option<&Terrain>) -> Option<TerrainChange> {
        if let Some(now) = now
            && self.terrain_refused.as_ref() == Some(now)
        {
            return None;
        }
        let change = TerrainChange::between(self.terrain_shown.as_ref(), now)?;
        if now.is_some_and(|terrain| !self.terrain_sendable(terrain)) {
            count(&mut self.stats.terrain_edits_unsent, 1);
            self.terrain_refused = now.cloned();
            return None;
        }
        self.terrain_refused = None;
        self.terrain_shown = now.cloned();
        Some(change)
    }

    /// Whether the clients can hold `terrain`: its recipe is the document's, and a heightmap
    /// it names is the one they opened the document with. The samples of a heightmap are the
    /// host's (`Heightmap`), never a message's.
    fn terrain_sendable(&self, terrain: &Terrain) -> bool {
        !terrain.needs_samples()
            && match (
                &terrain.source,
                self.base.terrain.as_ref().map(|base| &base.source),
            ) {
                (
                    TerrainSource::Heightmap { content, .. },
                    Some(TerrainSource::Heightmap { content: known, .. }),
                ) => content == known,
                (TerrainSource::Heightmap { .. }, _) => false,
                _ => true,
            }
    }

    fn input(
        &mut self,
        now: u64,
        seat_id: u32,
        conn: ClientId,
        bytes: &[u8],
    ) -> Result<(), NetError> {
        let received = self.replication.receive(conn, bytes)?;
        let Some(seat) = self.seats.get_mut(&seat_id) else {
            return Err(NetError::UnknownClient(seat_id));
        };
        seat.last_heard = now;
        let Some(input) = received else {
            return Ok(());
        };
        let horizon = now.saturating_add(self.config.max_input_ahead_ticks);
        let mut bad = None;
        for (tick, record) in input.by_tick() {
            if tick < self.next_input_tick || seat.inputs.contains_key(&tick) {
                // Applied already, or buffered: a repeat that covered a loss that did not
                // happen.
                continue;
            }
            if tick > horizon {
                count(&mut seat.stats.inputs_too_far, 1);
                continue;
            }
            if let Err(error) = crate::input::decode(record) {
                bad.get_or_insert(error);
                continue;
            }
            seat.inputs.insert(tick, record.to_vec());
            count(&mut seat.stats.inputs_buffered, 1);
            seat.newest_input = Some(seat.newest_input.map_or(tick, |newest| newest.max(tick)));
            seat.first_input = Some(seat.first_input.map_or(tick, |first| first.min(tick)));
        }
        match bad {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn session_packet(&mut self, now: u64, seat_id: u32, bytes: &[u8]) -> Result<(), NetError> {
        let packet = SessionPacket::decode(bytes)?;
        if packet.clock.is_some() || !packet.owners.is_empty() {
            return Err(NetError::Malformed {
                what: "session flags",
                detail: "a client sends no clock and no owner state; the server's tick and \
                         states are the server's"
                    .to_string(),
            });
        }
        let Some(seat) = self.seats.get_mut(&seat_id) else {
            return Err(NetError::UnknownClient(seat_id));
        };
        seat.last_heard = now;
        if let (Some(answer), Some(asked)) = (packet.check, seat.check)
            && answer.through == asked.through
        {
            seat.check = None;
            if answer == asked {
                count(&mut seat.stats.checks_matched, 1);
                seat.check_misses = 0;
            } else {
                count(&mut seat.stats.checks_differed, 1);
                seat.check_misses = seat.check_misses.saturating_add(1);
                if seat.check_misses >= CHECK_MISSES_TO_REPAIR
                    && let Some(conn) = seat.conn
                    && self.replication.resend_whole(conn).is_ok()
                {
                    count(&mut seat.stats.repairs, 1);
                    seat.check_misses = 0;
                }
            }
        }
        seat.outbox.acknowledge(packet.ack);
        if !packet.units.is_empty() {
            seat.ack_due = true;
        }
        let mut first_error = None;
        for unit in packet.units {
            let messages = match seat.inbox.receive(unit) {
                Ok(messages) => messages,
                Err(error) => {
                    count(&mut seat.stats.bad_messages, 1);
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            for bytes in messages {
                match Message::decode(&bytes) {
                    Ok(Message::Request { id, method, params }) => {
                        count(&mut seat.stats.requests, 1);
                        self.events.push(Event::Request {
                            seat: seat_id,
                            role: seat.role,
                            id,
                            method,
                            params,
                        });
                    }
                    Ok(_) => {
                        count(&mut seat.stats.bad_messages, 1);
                        first_error.get_or_insert(NetError::Malformed {
                            what: "reliable message",
                            detail: "a client sends requests only".to_string(),
                        });
                    }
                    Err(error) => {
                        count(&mut seat.stats.bad_messages, 1);
                        first_error.get_or_insert(error);
                    }
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// What happened since the last call, in order.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// The inputs for tick `tick`, to be applied before the simulation steps into it: per
    /// connected seat that plays, the input its client sent for that tick as the parameters
    /// of `sim.input` without the `entity` (the seat's first entity, given with it). A seat
    /// whose input for the tick has not arrived is counted (`inputs_missing`), and its
    /// character keeps its last input. An input arriving for this tick later is too late.
    pub fn take_inputs(&mut self, tick: u64) -> Vec<(u32, EntityId, Map<String, Value>)> {
        self.next_input_tick = self.next_input_tick.max(tick.saturating_add(1));
        let mut out = Vec::new();
        for (seat_id, seat) in &mut self.seats {
            if seat.state != SeatState::Connected {
                continue;
            }
            let later = seat.inputs.split_off(&tick);
            seat.inputs = later;
            let Some(entity) = seat.owned.first().copied() else {
                seat.inputs.clear();
                continue;
            };
            match seat.inputs.remove(&tick) {
                Some(bytes) => match crate::input::decode(&bytes) {
                    Ok(mut input) => {
                        count(&mut seat.stats.inputs_applied, 1);
                        // The tick the client showed is the session's, for lag compensation;
                        // the engine's `sim.input` does not take it.
                        let view = input.remove("view_tick").and_then(|v| v.as_u64());
                        if let Some(view) = view
                            && input.get("fire") == Some(&Value::Bool(true))
                            && self.fires.len() < MAX_INPUTS_PER_PACKET * MAX_CLIENTS
                        {
                            self.fires.push((*seat_id, entity, tick, view));
                        }
                        out.push((*seat_id, entity, input));
                    }
                    Err(_) => count(&mut seat.stats.bad_packets, 1),
                },
                None => {
                    if seat.first_input.is_some_and(|first| tick > first) {
                        count(&mut seat.stats.inputs_missing, 1);
                    }
                }
            }
        }
        out
    }

    /// Answers the request `id` of `seat` with the command's result.
    pub fn reply(
        &mut self,
        seat: u32,
        id: u64,
        result: Result<Value, String>,
    ) -> Result<(), NetError> {
        let bytes = Message::Reply { id, result }.encode()?;
        let seat = self
            .seats
            .get_mut(&seat)
            .ok_or(NetError::UnknownClient(seat))?;
        if seat.state == SeatState::Connected {
            seat.outbox.push(&bytes)?;
        }
        Ok(())
    }

    /// Tells every client what changed of the document since the last edit: call it after
    /// each command that changed the running world, with its id and the number of entries of
    /// the journal after it, so the edits go out in journal order; [`NetServer::send`] calls
    /// it with no command for what the ticks changed. The environment a tick changed goes out
    /// at most every `environment_every_ticks`.
    pub fn sync_document(
        &mut self,
        now: u64,
        world: &World,
        command: Option<&str>,
        journal: u64,
    ) -> Result<(), NetError> {
        self.journal = self.journal.max(journal);
        let check_environment = command.is_some()
            || now.saturating_sub(self.last_environment_check)
                >= self.config.environment_every_ticks;
        // The soil goes out at a command's edit at once (a game master's `soil.take`, an
        // undo), and otherwise at most every `soil_every_ticks`: a dig moves some twenty
        // samples a tick, and a watcher's ground keeps up at four times a second.
        let check_soil = command.is_some()
            || now.saturating_sub(self.last_soil_flush) >= self.config.soil_every_ticks;
        let soils = check_soil
            .then(|| (world.soils != self.shown.soils).then(|| world.soils.clone()))
            .flatten();
        let soil = check_soil
            .then(|| soil_diff(self.shown.soil.as_ref(), world.soil.as_ref()))
            .filter(|edit| !edit.is_empty());
        // The terrain is looked at every time: a stroke is rare and small, and one may come
        // of a rule of the world inside a tick (a trigger's `terrain.sculpt`), where no
        // command tells of it.
        let terrain = self.terrain_change(world.terrain.as_ref());
        let now_movers = moving(world);
        let candidates: Vec<EntityId> = match world.changes_since(&self.shown) {
            Some(changes) => changes.touched(),
            None => {
                let mut ids: BTreeSet<EntityId> = world.entities().map(|e| e.id).collect();
                ids.extend(self.shown.entities().map(|e| e.id));
                ids.into_iter().collect()
            }
        };
        let cell_m = self.residency.cell_m;
        let mut entities = Vec::new();
        // Entities that stood in a cell and move now: out of the index of the standing, and
        // dropped by every seat that held their record (they come back by relevancy).
        let mut crossed: Vec<EntityId> = Vec::new();
        for id in candidates {
            if now_movers.contains(&id) {
                if self.standing.cell_of(id).is_some() {
                    self.standing.remove(id);
                    crossed.push(id);
                }
                // What sits in the slots of a mover is indexed again with it: it goes with
                // the mover, as long as the mover is touched.
                self.standing.reindex(world, id, true, cell_m);
                continue;
            }
            // What does not move now is a record of its cell, also what stopped moving: it
            // is indexed again, with what sits in its slots, and sent whole where the seat
            // held a mover's record of it.
            self.standing.reindex(world, id, false, cell_m);
            let now_entity = world.entity(id);
            if now_entity != self.shown.entity(id) {
                entities.push((id, now_entity.cloned()));
            }
        }
        entities.extend(crossed.iter().map(|id| (*id, None)));
        let environment = if check_environment {
            self.last_environment_check = now;
            (world.environment != self.shown.environment).then(|| world.environment.clone())
        } else {
            None
        };
        let next_changed = world.next_entity_id() != self.shown.next_entity_id();
        // The scenario's variables and objectives are looked at every time: a round's end or
        // a score is what a player waits for.
        let scenario =
            (!ScenarioState::of(&self.shown).held_by(world)).then(|| ScenarioState::of(world));
        // The shown world is the server's now, but for an environment and a soil layer that
        // were not looked at.
        let kept_environment = self.shown.environment.clone();
        let kept_soil = self.shown.soil.clone();
        let kept_soils = self.shown.soils.clone();
        self.shown = world.clone();
        if !check_environment {
            self.shown.environment = kept_environment;
        }
        if check_soil {
            self.last_soil_flush = now;
        } else {
            // Not looked at: the stream still describes the soil it described.
            self.shown.soil = kept_soil;
            self.shown.soils = kept_soils;
        }
        if entities.is_empty()
            && environment.is_none()
            && scenario.is_none()
            && !next_changed
            && soils.is_none()
            && soil.is_none()
            && terrain.is_none()
        {
            return Ok(());
        }
        count(&mut self.stats.doc_edits, 1);
        let soil_samples = soil.as_ref().map_or(0, |edit| edit.len() as u64);
        let has_soils = soils.is_some();
        if soils.is_some() || soil.is_some() {
            count(&mut self.stats.soil_edits, 1);
            count(&mut self.stats.soil_samples_sent, soil_samples);
        }
        let terrain_strokes = terrain.as_ref().map_or(0, |change| change.strokes() as u64);
        let has_terrain = terrain.is_some();
        if has_terrain {
            count(&mut self.stats.terrain_edits, 1);
            count(&mut self.stats.terrain_strokes_sent, terrain_strokes);
        }
        let (journal, command, next_entity_id) = (
            self.journal,
            command.map(str::to_string),
            world.next_entity_id().0,
        );
        let edit = move |entities: Vec<(EntityId, Option<Entity>)>,
                         soil: Option<SoilEdit>,
                         terrain: Option<TerrainChange>| {
            Message::Document(Box::new(DocEdit {
                journal,
                command: command.clone(),
                next_entity_id,
                entities,
                environment: environment.clone(),
                scenario: scenario.clone(),
                soils: soils.clone(),
                soil,
                terrain,
            }))
            .encode()
        };
        // A seat that looked at nothing gets the whole edit; one with resident cells gets
        // what changed within them, and a drop for what it held and left them.
        let whole = self
            .seats
            .values()
            .any(|seat| seat.state == SeatState::Connected && seat.residency.is_none());
        let whole_soil_bytes = soil_bytes(soil.as_ref())?;
        let whole_terrain_bytes = terrain_bytes(terrain.as_ref())?;
        let common = if whole {
            Some(edit(entities.clone(), soil.clone(), terrain.clone())?)
        } else {
            None
        };
        let mut overflowing = Vec::new();
        for (seat_id, seat) in &mut self.seats {
            if seat.state != SeatState::Connected {
                continue;
            }
            let pushed = match &seat.residency {
                None => match &common {
                    Some(bytes) => {
                        let pushed = seat.outbox.push(bytes);
                        if pushed.is_ok() {
                            count(
                                &mut seat.stats.soil_edits,
                                u64::from(has_soils || soil.is_some()),
                            );
                            count(&mut seat.stats.soil_samples_sent, soil_samples);
                            count(&mut seat.stats.soil_bytes, whole_soil_bytes);
                            count(&mut seat.stats.terrain_edits, u64::from(has_terrain));
                            count(&mut seat.stats.terrain_strokes_sent, terrain_strokes);
                            count(&mut seat.stats.terrain_bytes, whole_terrain_bytes);
                        }
                        pushed
                    }
                    None => continue,
                },
                Some(placed) => {
                    let mut list = Vec::new();
                    for (id, entity) in &entities {
                        match entity {
                            None => {
                                if seat.statics.remove(id).is_some() {
                                    list.push((*id, None));
                                    count(&mut seat.stats.static_records_dropped, 1);
                                }
                            }
                            Some(entity) => {
                                let cell = standing_cell(world, entity, cell_m);
                                if seat.residency.as_ref().is_some_and(|r| r.contains(cell)) {
                                    seat.statics.insert(*id, cell);
                                    list.push((*id, Some(entity.clone())));
                                    count(&mut seat.stats.static_records_sent, 1);
                                } else if seat.statics.remove(id).is_some() {
                                    list.push((*id, None));
                                    count(&mut seat.stats.static_records_dropped, 1);
                                }
                            }
                        }
                    }
                    // The soil that stands in its cells: a sample outside them is not
                    // its ground.
                    let cut = soil
                        .as_ref()
                        .map(|edit| {
                            edit.clone().in_cells(
                                placed.resident(),
                                placed.settings().cell_m,
                                &|at| world.soil_sample_at(at),
                            )
                        })
                        .filter(|edit| !edit.is_empty());
                    let cut_bytes = soil_bytes(cut.as_ref())?;
                    let bytes = edit(list, cut.clone(), terrain.clone())?;
                    let pushed = seat.outbox.push(&bytes);
                    if pushed.is_ok() {
                        count(
                            &mut seat.stats.soil_edits,
                            u64::from(has_soils || cut.is_some()),
                        );
                        count(
                            &mut seat.stats.soil_samples_sent,
                            cut.as_ref().map_or(0, |edit| edit.len() as u64),
                        );
                        count(&mut seat.stats.soil_bytes, cut_bytes);
                        // The terrain is whole for every seat: its strokes are few, and the
                        // ground is rebuilt wherever a seat looks.
                        count(&mut seat.stats.terrain_edits, u64::from(has_terrain));
                        count(&mut seat.stats.terrain_strokes_sent, terrain_strokes);
                        count(&mut seat.stats.terrain_bytes, whole_terrain_bytes);
                    }
                    pushed
                }
            };
            match pushed {
                Ok(()) => count(&mut seat.stats.doc_edits, 1),
                Err(_) => overflowing.push(*seat_id),
            }
        }
        // A client that cannot keep up with the document is let go; it returns with its token
        // and is sent the document afresh.
        for seat in overflowing {
            self.make_absent_because(
                seat,
                Some("the server let this seat go: it could not keep up with the document"),
            );
        }
        Ok(())
    }

    /// The records each client should hold, sent when they come and dropped when they go:
    /// those of the moving entities relevant to it and what hangs on them, and, for a seat
    /// with view points, those of the entities that do not move and stand in the cells that
    /// came into its resident set or left it (`crate::resident`). The resident cells are
    /// updated first, from the view points the replication used for this packet, so the
    /// records of the cells and of the movers follow one rule; a seat is told its cells
    /// whenever they change.
    fn sync_records(&mut self, world: &World) {
        let mut children: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        for entity in world.entities() {
            if let Some(parent) = entity.parent {
                children.entry(parent).or_default().push(entity.id);
            }
        }
        let mut stripped: BTreeMap<EntityId, Option<Entity>> = BTreeMap::new();
        let mut overflowing = Vec::new();
        let cell_m = self.residency.cell_m;
        for (seat_id, seat) in &mut self.seats {
            let Some(conn) = seat.conn else {
                continue;
            };
            let Ok(relevant) = self.replication.relevant(conn) else {
                continue;
            };
            let views = self.replication.view_points(conn);
            let mut changes: BTreeMap<EntityId, Option<Entity>> = BTreeMap::new();
            // (1) The resident cells, by the views the replication just used. A seat that
            //     looked at nothing held everything: its first views make its document a view.
            let mut cells: Option<ResidentCells> = None;
            // The cells that came in: their soil follows the records.
            let mut entered: Vec<Cell> = Vec::new();
            if !views.is_empty() {
                if seat.residency.is_none() {
                    let mut placed = self.unplaced.clone();
                    placed.update(&views);
                    seat.statics = placed
                        .resident()
                        .iter()
                        .flat_map(|cell| {
                            self.standing
                                .in_cell(*cell)
                                .iter()
                                .map(move |id| (*id, *cell))
                        })
                        .collect();
                    cells = Some(resident_cells(&placed, true));
                    count(
                        &mut seat.stats.cells_entered,
                        placed.resident().len() as u64,
                    );
                    entered = placed.resident().iter().copied().collect();
                    seat.residency = Some(placed);
                } else if let Some(placed) = seat.residency.as_mut()
                    && placed.update(&views)
                {
                    count(&mut seat.stats.cells_entered, placed.entered().len() as u64);
                    count(&mut seat.stats.cells_left, placed.left().len() as u64);
                    entered = placed.entered().to_vec();
                    cells = Some(resident_cells(placed, false));
                }
            }
            if let Some(placed) = seat.residency.as_ref() {
                // The records of the cells that came in.
                for cell in placed.entered() {
                    for id in self.standing.in_cell(*cell) {
                        if !seat.statics.contains_key(id)
                            && let Some(entity) = world.entity(*id)
                        {
                            changes.insert(*id, Some(entity.clone()));
                            count(&mut seat.stats.static_records_sent, 1);
                        }
                    }
                }
                // Those of the cells that left: each goes as a drop.
                let mut gone = Vec::new();
                for cell in placed.left() {
                    for (id, stood) in &seat.statics {
                        if *stood == *cell {
                            gone.push(*id);
                        }
                    }
                }
                for id in gone {
                    changes.insert(id, None);
                    count(&mut seat.stats.static_records_dropped, 1);
                }
            }
            // (2) The entities that move.
            let wanted = family(&children, relevant);
            for id in &wanted {
                let now = stripped
                    .entry(*id)
                    .or_insert_with(|| world.entity(*id).map(record));
                let Some(now) = now.as_ref() else {
                    continue;
                };
                if seat.records.get(id) != Some(now) {
                    seat.records.insert(*id, now.clone());
                    changes.insert(*id, Some(now.clone()));
                    count(&mut seat.stats.records_sent, 1);
                }
            }
            let gone_movers: Vec<EntityId> = seat
                .records
                .keys()
                .filter(|id| !wanted.contains(*id) || world.entity(**id).is_none())
                .copied()
                .collect();
            if !gone_movers.is_empty() {
                // One that stopped moving is not dropped over the record of its cell: the
                // edit brought it as it is, to the seats that keep it.
                let movers = moving(world);
                for id in gone_movers {
                    seat.records.remove(&id);
                    if world.entity(id).is_some_and(|e| !movers.contains(&e.id)) {
                        continue;
                    }
                    changes.insert(id, None);
                    count(&mut seat.stats.records_dropped, 1);
                }
            }
            // (3) What the seat holds of the entities that do not move, as it was told.
            for (id, entity) in &changes {
                match entity {
                    None => {
                        seat.statics.remove(id);
                    }
                    Some(entity) => {
                        if !wanted.contains(id) {
                            seat.statics
                                .insert(*id, standing_cell(world, entity, cell_m));
                        }
                    }
                }
            }
            if changes.is_empty() && cells.is_none() {
                continue;
            }
            let mut pushed = Ok(());
            if let Some(cells) = cells {
                pushed = Message::Resident(cells)
                    .encode()
                    .and_then(|bytes| seat.outbox.push(&bytes));
            }
            // The soil of the cells that came in, as the layer is now: the client keeps of
            // the layer what stands in its cells, and these it did not hold.
            if pushed.is_ok()
                && !entered.is_empty()
                && let Some(layer) = world.soil.as_ref()
            {
                let edit = SoilEdit {
                    set: layer
                        .iter()
                        .filter(|sample| {
                            world
                                .soil_sample_at(sample.at)
                                .is_some_and(|[x, z]| entered.contains(&Cell::of(x, z, cell_m)))
                        })
                        .cloned()
                        .collect(),
                    gone: Vec::new(),
                };
                if !edit.is_empty() {
                    let samples = edit.len() as u64;
                    let message = soil_bytes(Some(&edit)).and_then(|soil_bytes| {
                        Message::Document(Box::new(DocEdit {
                            journal: self.journal,
                            command: None,
                            next_entity_id: self.shown.next_entity_id().0,
                            entities: Vec::new(),
                            environment: None,
                            scenario: None,
                            soils: None,
                            soil: Some(edit),
                            terrain: None,
                        }))
                        .encode()
                        .map(|bytes| (bytes, soil_bytes))
                    });
                    match message {
                        Ok((bytes, soil_bytes)) => {
                            pushed = seat.outbox.push(&bytes);
                            if pushed.is_ok() {
                                count(&mut seat.stats.soil_edits, 1);
                                count(&mut seat.stats.soil_samples_sent, samples);
                                count(&mut seat.stats.soil_bytes, soil_bytes);
                                count(&mut self.stats.soil_edits, 1);
                                count(&mut self.stats.soil_samples_sent, samples);
                            }
                        }
                        Err(error) => pushed = Err(error),
                    }
                }
            }
            let list: Vec<(EntityId, Option<Entity>)> = changes.into_iter().collect();
            for chunk in list.chunks(RECORDS_PER_MESSAGE) {
                if pushed.is_err() {
                    break;
                }
                pushed = Message::Records(chunk.to_vec())
                    .encode()
                    .and_then(|bytes| seat.outbox.push(&bytes));
            }
            if pushed.is_err() {
                overflowing.push(*seat_id);
            }
        }
        for seat in overflowing {
            self.make_absent_because(
                seat,
                Some("the server let this seat go: it could not keep up with its records"),
            );
        }
    }

    /// Takes the absent rule and keep of `world`'s `network` rules (`network.set`), each one
    /// it gives; one it leaves out, or one this build does not know, is the configuration's.
    /// A game master changes them while the world is played.
    pub fn follow(&mut self, world: &World) {
        let network = world.network.as_ref();
        let rule = network
            .and_then(|n| n.absent.as_deref())
            .and_then(|name| AbsentRule::parse(name).ok())
            .unwrap_or(self.config.absent);
        let keep = network
            .and_then(|n| n.absent_keep_s)
            .filter(|s| s.is_finite() && *s > 0.0)
            .map(|s| (s / gamecraft_sim::DT).round().clamp(1.0, 2_160_000.0) as u64)
            .unwrap_or(self.config.absent_keep_ticks);
        self.absent = (rule, keep);
    }

    /// Called after every tick with the running world and its replicas
    /// ([`capture`](crate::capture)): the packets to send, each with its connection. Seats
    /// not heard from for `timeout_ticks` go absent first. On the replication's ticks (every
    /// `send_every_ticks`) the state packets go out, with the edits the ticks made and the
    /// records of what became relevant; on every tick the reliable channel sends what is due.
    pub fn send(
        &mut self,
        now: u64,
        world: &World,
        replicas: &BTreeMap<EntityId, Replica>,
    ) -> Vec<(ClientId, Vec<u8>)> {
        let timeout = self.config.timeout_ticks;
        let silent: Vec<u32> = self
            .seats
            .iter()
            .filter(|(_, seat)| {
                seat.state == SeatState::Connected && now.saturating_sub(seat.last_heard) > timeout
            })
            .map(|(id, _)| *id)
            .collect();
        for seat in silent {
            self.make_absent_because(
                seat,
                Some(&format!(
                    "the server let this seat go: it was not heard from for {timeout} ticks"
                )),
            );
        }
        self.follow(world);
        let keep = self.absent.1;
        let given_up: Vec<u32> = self
            .seats
            .iter()
            .filter(|(_, seat)| {
                seat.state == SeatState::Absent && now.saturating_sub(seat.last_heard) > keep
            })
            .map(|(id, _)| *id)
            .collect();
        for seat_id in given_up {
            if let Some(seat) = self.seats.remove(&seat_id) {
                count(&mut self.stats.seats_given_up, 1);
                self.events.push(Event::Gone {
                    seat: seat_id,
                    owned: seat.owned,
                });
            }
        }
        self.history.record(now, replicas);
        self.showing.retain(|notice| notice.until_tick > now);
        let mut out = std::mem::take(&mut self.direct);
        let checking = now.checked_rem(self.config.check_ticks) == Some(0);
        let events = std::mem::take(&mut self.pending_events);
        let every = u64::from(self.replication.config().send_every_ticks);
        let cadence = now.checked_rem(every) == Some(0);
        if cadence {
            let journal = self.journal;
            // Only a message too large for the channel fails here, and then the edit is
            // dropped; the next one carries the state of then.
            out.extend(self.replication.send(now, replicas));
            let _ = self.sync_document(now, world, None, journal);
            self.sync_records(world);
            self.sync_falls();
        }
        let resend = self.config.resend_ticks;
        let budget = self.config.session_budget_bytes;
        for seat in self.seats.values_mut() {
            let Some(conn) = seat.conn else {
                continue;
            };
            // The seat's round trip, measured with an echo now and then.
            out.extend(seat.echo.take_answer(now).map(|echo| (conn, echo)));
            if let Some(echo) = seat.echo.request(now) {
                out.push((conn, echo));
            }
            let units = seat.outbox.due(now, resend, budget, MAX_UNITS_PER_PACKET);
            // Nothing to check before the client acknowledged a state packet.
            let check = if checking {
                self.replication
                    .interest(conn)
                    .ok()
                    .filter(|check| check.through > 0)
            } else {
                None
            };
            // The events within reach of the seat's view points, but for its own: its client
            // shows what its own characters do at once.
            let views = self.replication.view_points(conn);
            let mut near: Vec<NetEvent> = events
                .iter()
                .filter(|event| {
                    event.entity.is_none_or(|id| !seat.owned.contains(&id))
                        && views.iter().any(|view| {
                            let d2: f64 = view
                                .iter()
                                .zip(event.at.iter())
                                .map(|(a, b)| (a - b) * (a - b))
                                .sum();
                            d2 <= event.reach_m * event.reach_m
                        })
                })
                .cloned()
                .collect();
            if near.len() > MAX_EVENTS_PER_PACKET {
                count(
                    &mut self.stats.events_dropped,
                    (near.len() - MAX_EVENTS_PER_PACKET) as u64,
                );
                near.truncate(MAX_EVENTS_PER_PACKET);
            }
            if units.is_empty() && !seat.ack_due && !cadence && check.is_none() && near.is_empty() {
                continue;
            }
            count(&mut seat.stats.events_sent, near.len() as u64);
            if let Some(check) = check {
                // A check still waiting is replaced: its answer was lost, and it is counted.
                if seat.check.is_some() {
                    count(&mut seat.stats.checks_unanswered, 1);
                }
                seat.check = Some(check);
                count(&mut seat.stats.checks_sent, 1);
            }
            let depth = seat.newest_input.map_or(0, |newest| {
                let d = i128::from(newest) - i128::from(now);
                i64::try_from(d).unwrap_or(if d < 0 { i64::MIN } else { i64::MAX })
            });
            let owners = if cadence {
                seat.owned
                    .iter()
                    .filter_map(|id| {
                        let (tick, exact) = self.owner_states.get(id)?;
                        Some((*id, *tick, *exact))
                    })
                    .take(MAX_OWNED)
                    .collect()
            } else {
                Vec::new()
            };
            let packet = SessionPacket {
                ack: seat.inbox.through(),
                clock: Some(Clock { tick: now, depth }),
                owners,
                check,
                events: near,
                units,
            };
            let Ok(bytes) = packet.encode() else {
                continue;
            };
            seat.ack_due = false;
            count(&mut seat.stats.session_packets, 1);
            count(&mut seat.stats.session_bytes, bytes.len() as u64);
            out.push((conn, bytes));
        }
        out
    }

    /// Runs what the seats asked for at tick `now` on the server's `session` and answers
    /// them, and hands back the other events (joined, absent) in order. The requests run in
    /// seat order, each seat's in the order it sent them, so commands of several game masters
    /// in one tick make one journal order. Each is checked against its command's right first
    /// ([`crate::rights::check`]): a refusal is the reply, and nothing runs. `net.view` is the
    /// session's own: a game master's or a spectator's view points ([`Server::set_view_points`]).
    /// What a command changed goes out in journal order ([`NetServer::sync_document`]).
    pub fn run_requests(
        &mut self,
        now: u64,
        session: &mut gamecraft_engine::Session,
    ) -> Vec<Event> {
        let mut others = Vec::new();
        let mut requests = Vec::new();
        for event in std::mem::take(&mut self.events) {
            match event {
                Event::Request {
                    seat,
                    id,
                    method,
                    params,
                    ..
                } => requests.push((seat, id, method, params)),
                Event::Absent { seat, owned } => {
                    // The absent rule, as the server's own commands: journaled like a
                    // master's, so the clients see their result.
                    self.follow(session.current_world());
                    for (method, params) in self.absent.0.commands(&owned) {
                        if session.run(method, &params).is_ok() {
                            count(&mut self.stats.absent_commands, 1);
                            let journal = total_journal(session);
                            let _ = self.sync_document(
                                now,
                                session.current_world(),
                                Some(method),
                                journal,
                            );
                        }
                    }
                    others.push(Event::Absent { seat, owned });
                }
                other => others.push(other),
            }
        }
        // A stable sort: each seat's requests stay in the order they arrived.
        requests.sort_by_key(|(seat, ..)| *seat);
        // What of the world decides what a seat holds, read for the first reading of a player
        // and again after a command that may have changed the world (`crate::Knowledge`).
        let mut index: Option<KnowledgeIndex> = None;
        for (seat_id, id, method, params) in requests {
            let Some(seat) = self.seats.get(&seat_id) else {
                continue;
            };
            let (role, owned) = (seat.role, seat.owned.clone());
            if crate::rights::SESSION_COMMANDS.contains(&method.as_str()) {
                let result = self.session_command(seat_id, role, &method, &params);
                self.answer(seat_id, id, &method, result);
                continue;
            }
            if let Err(refusal) =
                crate::rights::check(seat_id, role, &owned, &method, &params, session)
            {
                if let Some(seat) = self.seats.get_mut(&seat_id) {
                    count(&mut seat.stats.refused_requests, 1);
                }
                self.answer(seat_id, id, &method, Err(refusal));
                continue;
            }
            // A player is answered only of what its client holds (`crate::Knowledge`): a
            // reading that names what it does not hold is refused, and its reply is cut down.
            let reads = session
                .spec(&method)
                .is_some_and(|spec| spec.right() == gamecraft_engine::Right::Anyone);
            let knowledge = if reads {
                let index =
                    index.get_or_insert_with(|| KnowledgeIndex::of(session.current_world()));
                self.knowledge(seat_id, index)
            } else {
                None
            };
            if let Some(known) = &knowledge
                && let Err(refusal) = known.check_params(&method, seat_id, &params, session)
            {
                if let Some(seat) = self.seats.get_mut(&seat_id) {
                    count(&mut seat.stats.refused_unknown, 1);
                }
                self.answer(seat_id, id, &method, Err(refusal));
                continue;
            }
            let result = session.run(&method, &params).map_err(|e| e.to_string());
            let ok = result.is_ok();
            if ok && method == "sound.emit" {
                self.emit_sound(now, session, &params);
            }
            let result = match (result, knowledge) {
                (Ok(reply), Some(known)) => {
                    let mut hidden = 0u64;
                    match known.censor(&method, seat_id, reply, &params, session, &mut hidden) {
                        Ok(cut) => {
                            if let Some(seat) = self.seats.get_mut(&seat_id)
                                && hidden > 0
                            {
                                count(&mut seat.stats.censored_replies, 1);
                                count(&mut seat.stats.hidden, hidden);
                            }
                            Ok(cut)
                        }
                        Err(refusal) => {
                            if let Some(seat) = self.seats.get_mut(&seat_id) {
                                count(&mut seat.stats.refused_unknown, 1);
                            }
                            Err(refusal)
                        }
                    }
                }
                (other, _) => other,
            };
            self.answer(seat_id, id, &method, result);
            if ok {
                // A command that is no reading may have changed what moves and what hangs on
                // what: the next reading reads the world again.
                if !reads {
                    index = None;
                }
                let journal = total_journal(session);
                let _ = self.sync_document(now, session.current_world(), Some(&method), journal);
            }
        }
        others
    }

    /// Answers the request `id` of `seat_id` with a command's result. A reply too big for
    /// the channel (a reading that lists more than one message holds) is answered with a
    /// sentence that says so instead of not at all: on a reply that never comes an agent
    /// waits forever.
    fn answer(&mut self, seat_id: u32, id: u64, method: &str, result: Result<Value, String>) {
        let Err(error) = self.reply(seat_id, id, result) else {
            return;
        };
        if matches!(error, NetError::UnknownClient(_)) {
            return;
        }
        if let Some(seat) = self.seats.get_mut(&seat_id) {
            count(&mut seat.stats.oversized_replies, 1);
        }
        let sentence = format!(
            "{method}: its reply cannot be sent over this connection ({error}); ask for less: \
             a smaller `limit`, a shorter range or a coarser step"
        );
        let _ = self.reply(seat_id, id, Err(sentence));
    }

    /// What the seat `seat_id` does not hold of the moving entities ([`Knowledge::of`], by
    /// the `index` of the world): `None` for a seat answered from the whole world (a game
    /// master, a spectator, a seat without a connection). What a player holds is what its
    /// client holds: the entities relevant to it as of its last packet, its own, and what
    /// hangs on them.
    fn knowledge(&self, seat_id: u32, index: &KnowledgeIndex) -> Option<Knowledge> {
        let seat = self.seats.get(&seat_id)?;
        if seat.role != Role::Player {
            return None;
        }
        let conn = seat.conn?;
        let relevant = self.replication.relevant(conn).ok()?;
        let enter_m = self.replication.config().enter_m;
        Some(Knowledge::of(index, &relevant, &seat.owned, enter_m))
    }

    /// A command a seat sent to the network session itself.
    fn session_command(
        &mut self,
        seat_id: u32,
        role: Role,
        method: &str,
        params: &Value,
    ) -> Result<Value, String> {
        // `net.view` is the only one (`rights::SESSION_COMMANDS`).
        if role == Role::Player {
            return Err(format!(
                "{method}: refused for seat {seat_id}: a player sees from its characters; view \
                 points of a free camera are a game master's or a spectator's"
            ));
        }
        let points = crate::rights::view_points(method, params)?;
        let conn = self
            .seats
            .get(&seat_id)
            .and_then(|seat| seat.conn)
            .ok_or_else(|| format!("{method}: seat {seat_id} is not connected"))?;
        self.replication
            .set_view_points(conn, &points)
            .map_err(|e| format!("{method}: {e}"))?;
        Ok(json!({ "seat": seat_id, "points": points }))
    }

    /// The characters the host plays itself, as a window that serves its world does with
    /// its own player: a seat is never given one, so no seat's input fights the host's. The
    /// characters a seat plays already stay with it.
    pub fn set_host_characters(&mut self, characters: &[EntityId]) {
        self.kept = characters.iter().copied().collect();
    }

    /// Gives the seat `seat` the role `role` (the host's `net.role`): what it may send from
    /// now on. A seat made a player that plays nothing is given the first free character of
    /// the document, or the change is refused; the characters a seat plays stay with it
    /// otherwise. A seat that is connected is told at once ([`Message::Seat`]): a reliable
    /// message, so its client reports the new role within a packet interval, lost packets or
    /// not. An absent seat is told by its welcome when it returns.
    pub fn set_role(&mut self, seat_id: u32, role: Role) -> Result<(), NetError> {
        let claim = self.claim(&self.shown);
        let seat = self
            .seats
            .get_mut(&seat_id)
            .ok_or(NetError::UnknownSeat(seat_id))?;
        if role == Role::Player && seat.owned.is_empty() {
            let Some(id) = claim else {
                return Err(NetError::Session(format!(
                    "seat {seat_id} plays no character and none is free: add a character \
                     before making it a player"
                )));
            };
            seat.owned.push(id);
            if let Some(conn) = seat.conn {
                // The replication takes the character as the client's own view point. The
                // client goes on: removed and added again, its packets would be numbered from
                // the first while the client went on acknowledging the ones it had, which it
                // was refused for (since 2026-12-10).
                let set = self.replication.set_owned(conn, &seat.owned);
                match set {
                    Err(NetError::UnknownClient(_)) => {
                        self.replication.add_client(conn, &seat.owned)?;
                    }
                    other => other?,
                }
            }
        }
        seat.role = role;
        count(&mut seat.stats.role_changes, 1);
        count(&mut self.stats.role_changes, 1);
        // The seat is told at once, as a reliable message: its client reports its new role
        // (and a character it was given) within a packet interval, lost packets or not.
        if seat.conn.is_some() {
            let change = SeatChange {
                seat: seat_id,
                role,
                entities: seat.owned.clone(),
            };
            let bytes = Message::Seat(change).encode()?;
            let pushed = seat.outbox.push(&bytes);
            if pushed.is_err() {
                self.make_absent(seat_id);
            }
        }
        Ok(())
    }

    /// Sends the seat `seat` away (the host's `net.kick`): its client is told `reason` as a
    /// refusal, its connection and seat are dropped and its token no longer returns it. Its
    /// characters stay in the world, played by nobody.
    pub fn kick(&mut self, seat_id: u32, reason: &str) -> Result<(), NetError> {
        let conn = self
            .seats
            .get(&seat_id)
            .ok_or(NetError::UnknownSeat(seat_id))?
            .conn;
        if let Some(conn) = conn {
            let reason: String = reason.chars().take(200).collect();
            self.direct.push((
                conn,
                Refusal {
                    reason: format!("the host sent this seat away: {reason}"),
                }
                .encode(),
            ));
        }
        self.make_absent(seat_id);
        self.seats.remove(&seat_id);
        Ok(())
    }

    /// Raises an event: the next session packets carry it, once, to every seat with a view
    /// point within its reach (a seat's own entity's event aside). More than
    /// [`MAX_PENDING_EVENTS`] waiting are dropped and counted.
    pub fn emit(&mut self, event: NetEvent) {
        if self.pending_events.len() >= MAX_PENDING_EVENTS {
            count(&mut self.stats.events_dropped, 1);
            return;
        }
        count(&mut self.stats.events, 1);
        self.pending_events.push(event);
    }

    /// The event of a `sound.emit` that ran: at the entity or the point, as high as it said, as far as its
    /// level carries ([`audible_reach_m`]).
    fn emit_sound(&mut self, now: u64, session: &gamecraft_engine::Session, params: &Value) {
        let world = session.current_world();
        let entity = params.get("entity").and_then(|e| match e {
            Value::Number(n) => n.as_u64().and_then(|id| world.entity(EntityId(id))),
            Value::String(name) => world.entities().find(|x| x.name == *name),
            _ => None,
        });
        // Of an entity, or at a point and nobody's.
        let point: Option<[f64; 3]> = params
            .get("at")
            .and_then(|at| serde_json::from_value(at.clone()).ok());
        let Some(mut at) = entity.map(|e| e.position).or(point) else {
            return;
        };
        let level_db = params
            .get("level_db")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let height = params
            .get("height_m")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        at[1] += if height.is_finite() { height } else { 0.0 };
        let mut data = Map::new();
        data.insert("level_db".into(), json!(level_db));
        if let Some(name) = params.get("event").and_then(Value::as_str) {
            data.insert(
                "event".into(),
                json!(name.chars().take(64).collect::<String>()),
            );
        }
        // A voice says so in its data (said only then, so a signal's is as it was): a client
        // tells a cry from a bell, as the `heard` events do by their kind.
        if params.get("kind").and_then(Value::as_str) == Some("voice") {
            data.insert("kind".into(), json!("voice"));
        }
        self.emit(NetEvent {
            tick: now,
            kind: "sound".to_string(),
            entity: entity.map(|e| e.id),
            at,
            reach_m: audible_reach_m(level_db),
            data: Value::Object(data),
        });
    }

    /// Raises the events of the shots of tick `now` in the server's `session`: each launcher
    /// that fired, at its muzzle, reaching `shot_reach_m`. A host calls it after each step.
    pub fn note_shots(&mut self, now: u64, session: &gamecraft_engine::Session) {
        let reach = self.config.shot_reach_m as f64;
        let shots: Vec<NetEvent> = session
            .shots()
            .iter()
            .filter(|shot| shot.tick == now)
            .map(|shot| {
                let mut data = Map::new();
                if let Some(round) = &shot.round {
                    data.insert(
                        "round".into(),
                        json!(round.chars().take(64).collect::<String>()),
                    );
                }
                NetEvent {
                    tick: now,
                    kind: "shot".to_string(),
                    entity: Some(shot.entity),
                    at: shot.point,
                    reach_m: reach,
                    data: Value::Object(data),
                }
            })
            .collect();
        for shot in shots {
            self.emit(shot);
        }
    }

    /// Raises the event of every burst of tick `now` in the server's `session`
    /// (`docs/design/burst.md`), kind `burst`: where it went off, whose doing it was, and what a
    /// client shows and plays of it, reaching as far as its sound carries and at least
    /// [`SessionConfig::shot_reach_m`], for it is seen as well. What it did to the world the
    /// server's records say. A host calls it after each step, as it calls
    /// [`NetServer::note_shots`].
    pub fn note_bursts(&mut self, now: u64, session: &gamecraft_engine::Session) {
        let least = self.config.shot_reach_m as f64;
        let said: Vec<NetEvent> = session
            .bursts()
            .iter()
            .filter(|event| event.tick == now)
            .filter_map(|event| burst_said(now, &event.kind, least))
            .collect();
        for event in said {
            self.emit(event);
        }
    }

    /// The messages shown since the last call (`message.show` by a game master's command, a
    /// trigger or a script; [`gamecraft_engine::Session::messages_since`]). Each goes, once,
    /// to every seat connected now that is a game master or a spectator (they see every
    /// message) or plays a character it is for, as a message of the reliable channel
    /// ([`Message::Notice`]): numbered, acknowledged and sent again until it is, so it arrives
    /// exactly once whatever the link loses. A seat that joins while a message still shows is
    /// sent it with its document. A host calls it after each step and after each of its own
    /// commands, as it calls [`NetServer::note_shots`]. Never part of the state hash. A
    /// message that cannot be written (the engine's always can) is dropped and counted.
    pub fn note_messages(&mut self, now: u64, session: &gamecraft_engine::Session) {
        let shown = session.messages_since(self.message_seq);
        if shown.is_empty() {
            return;
        }
        self.showing.retain(|notice| notice.until_tick > now);
        let mut overflowing = Vec::new();
        for message in shown {
            self.message_seq = message.seq;
            count(&mut self.stats.notices, 1);
            let notice = Notice {
                until_tick: message.until_tick,
                text: message.text,
                by_key: message.by_key,
                to: message.to,
                recipients: message.recipients,
                role: message.role.map(|role| role.name().to_string()),
                shown_at_s: message.shown_at_s,
                until_s: message.until_s,
            };
            let Ok(bytes) = Message::Notice(Box::new(notice.clone())).encode() else {
                count(&mut self.stats.notices_dropped, 1);
                continue;
            };
            for (seat_id, seat) in &mut self.seats {
                if seat.state != SeatState::Connected || !notice_is_for(seat, &notice) {
                    continue;
                }
                match seat.outbox.push(&bytes) {
                    Ok(()) => count(&mut seat.stats.notices_sent, 1),
                    Err(_) => overflowing.push(*seat_id),
                }
            }
            while self.showing.len() >= MAX_NOTICES_KEPT {
                self.showing.remove(0);
            }
            self.showing.push(notice);
        }
        // As for the document: a client that cannot keep up is let go.
        for seat in overflowing {
            self.make_absent_because(
                seat,
                Some("the server let this seat go: it could not keep up with its messages"),
            );
        }
    }

    /// Lag compensation for the shots of tick `now` (`crate::lagcomp`), after the server's
    /// `session` stepped into it: each round fired by an input that said which tick its client
    /// showed is traced against the characters as they stood then; one that meets a character
    /// is carried into its present frame by `projectile.place` (journaled), so the
    /// simulation's hit test decides the hit. A shot whose client showed a tick older than
    /// `max_rewind_ticks` is not rewound. Answers what was done to each shot: `hit` with the
    /// character, `missed` or `refused`.
    pub fn compensate(
        &mut self,
        now: u64,
        session: &mut gamecraft_engine::Session,
    ) -> Vec<(u32, EntityId, &'static str, Option<EntityId>)> {
        let fires: Vec<(u32, EntityId, u64, u64)> = std::mem::take(&mut self.fires);
        let (due, later): (Vec<_>, Vec<_>) = fires.into_iter().partition(|f| f.2 <= now);
        self.fires = later;
        let mut out = Vec::new();
        if due.is_empty() || self.config.max_rewind_ticks == 0 {
            return out;
        }
        let Some(sim) = session.live() else {
            return out;
        };
        let present: BTreeMap<EntityId, [f64; 3]> = crate::replica::capture(sim)
            .into_iter()
            .filter(|(_, r)| r.kind == crate::replica::Kind::Character)
            .map(|(id, r)| (id, r.position_mm.map(crate::replica::mm_to_m)))
            .collect();
        let tick_s = 1.0 / f64::from(gamecraft_sim::TICK_HZ);
        let mut places = Vec::new();
        for (seat, shooter, tick, view) in due {
            if tick != now {
                continue;
            }
            let rewind = now.saturating_sub(view);
            if rewind > self.config.max_rewind_ticks {
                count(&mut self.stats.rewinds_refused, 1);
                out.push((seat, shooter, "refused", None));
                continue;
            }
            let rounds: Vec<(u64, [f64; 3], [f64; 3], f64)> = sim
                .projectiles()
                .iter()
                .filter(|p| p.shooter == shooter && p.age_s <= 2.0 * tick_s)
                .map(|p| (p.id, p.position, p.velocity, p.age_s))
                .collect();
            let mut met = None;
            for (id, position, velocity, age_s) in rounds {
                let age_ticks = (age_s / tick_s).ceil().clamp(0.0, 2.0) as u64;
                let from = view.saturating_add(age_ticks);
                let flight = rewind.saturating_sub(age_ticks).saturating_add(1);
                if let Some(hit) = crate::lagcomp::trace(
                    &self.history,
                    &present,
                    shooter,
                    from,
                    flight,
                    position,
                    velocity,
                ) {
                    let (at, v) = crate::lagcomp::placement(&hit);
                    places.push((id, at, v));
                    met = Some(hit.target);
                }
            }
            match met {
                Some(target) => {
                    count(&mut self.stats.rewinds_hit, 1);
                    out.push((seat, shooter, "hit", Some(target)));
                }
                None => {
                    count(&mut self.stats.rewinds_missed, 1);
                    out.push((seat, shooter, "missed", None));
                }
            }
        }
        for (id, at, v) in places {
            let _ = session.run(
                "projectile.place",
                &json!({"id": id, "position": at, "velocity": v}),
            );
        }
        out
    }

    /// Reads the exact state of every character a seat plays off `sim`, the server's running
    /// simulation after the step of tick `now`: the next session packets carry them to their
    /// seats, for the clients' reconciliation (`predict`). A host calls it after each step.
    pub fn note_owners(&mut self, now: u64, sim: &Sim) {
        let owned: Vec<EntityId> = self
            .seats
            .values()
            .flat_map(|seat| seat.owned.iter().copied())
            .collect();
        self.owner_states = exact_states(sim, &owned)
            .into_iter()
            .map(|(id, exact)| (id, (now, exact)))
            .collect();
    }

    /// Reads what every fallen body's record says off `sim`, the server's running simulation
    /// after the step ([`FallWord`]): the next replication's cadence tells each seat the falls
    /// of the bodies it holds ([`NetServer::sync_falls`]). A host calls it after each step, as
    /// it calls [`NetServer::note_owners`]; a host that does not tells no seat of a fall.
    pub fn note_falls(&mut self, sim: &Sim) {
        self.falls = sim
            .all_fallen()
            .iter()
            .map(|(id, fallen)| (*id, FallWord::of(fallen)))
            .collect();
    }

    /// Tells every seat the falls of the bodies it holds, as their records are now
    /// ([`NetServer::note_falls`]): a fall it was not told of, a body that came to rest since
    /// it was told, and that a body is up again, gone or out of the seat's sight. Each word
    /// travels once per change over the reliable channel: nothing of a body at rest once the
    /// seat acknowledged it, and nothing at all of a character that stands
    /// (`docs/design/networking.md`, *In a shared game*).
    fn sync_falls(&mut self) {
        let mut overflowing = Vec::new();
        for (seat_id, seat) in self.seats.iter_mut() {
            let Some(conn) = seat.conn else {
                continue;
            };
            let Ok(relevant) = self.replication.relevant(conn) else {
                continue;
            };
            let mut changes: Vec<(EntityId, Option<FallWord>)> = Vec::new();
            for (id, word) in &self.falls {
                if !relevant.contains(id) || seat.falls.get(id) == Some(word) {
                    continue;
                }
                seat.falls.insert(*id, word.clone());
                changes.push((*id, Some(word.clone())));
                count(&mut seat.stats.falls_sent, 1);
            }
            let over: Vec<EntityId> = seat
                .falls
                .keys()
                .filter(|id| !relevant.contains(*id) || !self.falls.contains_key(*id))
                .copied()
                .collect();
            for id in over {
                seat.falls.remove(&id);
                changes.push((id, None));
                count(&mut seat.stats.falls_dropped, 1);
            }
            let mut pushed = Ok(());
            for chunk in changes.chunks(FALLS_PER_MESSAGE) {
                if pushed.is_err() {
                    break;
                }
                pushed = Message::Falls {
                    falls: chunk.to_vec(),
                    unread: Vec::new(),
                }
                .encode()
                .and_then(|bytes| {
                    count(&mut seat.stats.fall_bytes, bytes.len() as u64);
                    seat.outbox.push(&bytes)
                });
            }
            if pushed.is_err() {
                overflowing.push(*seat_id);
            }
        }
        for seat in overflowing {
            self.make_absent_because(
                seat,
                Some("the server let this seat go: it could not keep up with its records"),
            );
        }
    }

    /// The seats, in seat order: id, role, state and the entities it plays.
    pub fn seats(&self) -> Vec<(u32, Role, SeatState, Vec<EntityId>)> {
        self.seats
            .iter()
            .map(|(id, seat)| (*id, seat.role, seat.state, seat.owned.clone()))
            .collect()
    }

    /// What was counted for a seat.
    pub fn seat_stats(&self, seat: u32) -> Option<&SeatStats> {
        self.seats.get(&seat).map(|seat| &seat.stats)
    }

    /// What was counted besides the seats.
    pub fn stats(&self) -> &SessionStats {
        &self.stats
    }

    /// Everything the server knows of its session at tick `now`, as JSON: what `net.state`
    /// answers on a server (AGENTS.md rule 4).
    pub fn state_json(&self, now: u64) -> Value {
        let seats: Vec<Value> = self
            .seats
            .iter()
            .map(|(id, seat)| {
                let replication = seat
                    .conn
                    .and_then(|conn| {
                        let stats = self.replication.stats(conn).ok()?;
                        let relevant = self.replication.relevant(conn).ok()?.len();
                        Some(peer_json(stats, relevant))
                    })
                    .unwrap_or(Value::Null);
                let s = &seat.stats;
                json!({
                    "seat": id,
                    "name": seat.name,
                    "role": seat.role.name(),
                    "state": seat.state.name(),
                    "connection": seat.conn.map(|conn| conn.0),
                    "target": seat.target,
                    "entities": seat.owned.iter().map(|id| id.0).collect::<Vec<u64>>(),
                    "joined_tick": seat.joined_at,
                    "silent_ticks": now.saturating_sub(seat.last_heard),
                    "rtt_ms": seat.echo.rtt_ms(),
                    "echoes": {
                        "sent": seat.echo.counts().0,
                        "measured": seat.echo.counts().1,
                        "answered": seat.echo.counts().2,
                    },
                    "inputs": {
                        "buffered": seat.inputs.len(),
                        "newest_tick": seat.newest_input,
                        "taken": s.inputs_buffered,
                        "applied": s.inputs_applied,
                        "missing": s.inputs_missing,
                        "too_far": s.inputs_too_far,
                    },
                    "channel": {
                        "pending_units": seat.outbox.pending(),
                        "pending_bytes": seat.outbox.queued_bytes(),
                        "units_sent": seat.outbox.stats().units_sent,
                        "units_resent": seat.outbox.stats().units_resent,
                        "messages_received": seat.inbox.stats().messages_received,
                        "session_packets": s.session_packets,
                        "session_bytes": s.session_bytes,
                    },
                    "document": {
                        "edits": s.doc_edits,
                        "records_sent": s.records_sent,
                        "records_dropped": s.records_dropped,
                        "falls_sent": s.falls_sent,
                        "falls_dropped": s.falls_dropped,
                        "fall_bytes": s.fall_bytes,
                        "records_held": seat.records.len(),
                        "static_records_sent": s.static_records_sent,
                        "static_records_dropped": s.static_records_dropped,
                        "soil_edits": s.soil_edits,
                        "soil_samples_sent": s.soil_samples_sent,
                        "soil_bytes": s.soil_bytes,
                        "terrain_edits": s.terrain_edits,
                        "terrain_strokes_sent": s.terrain_strokes_sent,
                        "terrain_bytes": s.terrain_bytes,
                    },
                    "residency": match &seat.residency {
                        Some(placed) => json!({
                            "whole": false,
                            "cells": placed.resident().len(),
                            "records": seat.statics.len(),
                            "entered": s.cells_entered,
                            "left": s.cells_left,
                        }),
                        None => json!({
                            "whole": true,
                            "cells": Value::Null,
                            "records": Value::Null,
                            "entered": s.cells_entered,
                            "left": s.cells_left,
                        }),
                    },
                    "interest": {
                        "checks_sent": s.checks_sent,
                        "matched": s.checks_matched,
                        "differed": s.checks_differed,
                        "waiting": u64::from(seat.check.is_some()),
                        "unanswered": s.checks_unanswered,
                        "repairs": s.repairs,
                        "misses_in_a_row": seat.check_misses,
                    },
                    "events_sent": s.events_sent,
                    "notices_sent": s.notices_sent,
                    "role_changes": s.role_changes,
                    "requests": s.requests,
                    "refused_requests": s.refused_requests,
                    "refused_unknown": s.refused_unknown,
                    "censored_replies": s.censored_replies,
                    "hidden": s.hidden,
                    "oversized_replies": s.oversized_replies,
                    "bad_packets": s.bad_packets,
                    "bad_messages": s.bad_messages,
                    "replication": replication,
                })
            })
            .collect();
        json!({
            "role": "server",
            "tick": now,
            "engine": self.config.engine,
            "fingerprint": format!("{:016x}", self.config.fingerprint),
            "seats": seats,
            "connections": self.conns.len(),
            "journal": self.journal,
            "document_edits": self.stats.doc_edits,
            "soil_edits": self.stats.soil_edits,
            "soil_samples_sent": self.stats.soil_samples_sent,
            "terrain_edits": self.stats.terrain_edits,
            "terrain_strokes_sent": self.stats.terrain_strokes_sent,
            "terrain_edits_unsent": self.stats.terrain_edits_unsent,
            "terrain_clients_hold": self.terrain_refused.is_none(),
            "absent_rule": self.absent.0.name(),
            "absent_keep_ticks": self.absent.1,
            "residency": {
                "radius_m": self.residency.radius_m,
                "band_m": self.residency.band_m,
                "cell_m": self.residency.cell_m,
            },
            "seats_given_up": self.stats.seats_given_up,
            "absent_commands": self.stats.absent_commands,
            "check_ticks": self.config.check_ticks,
            "events": self.stats.events,
            "events_dropped": self.stats.events_dropped,
            "notices": self.stats.notices,
            "notices_dropped": self.stats.notices_dropped,
            "lag_compensation": {
                "max_rewind_ticks": self.config.max_rewind_ticks,
                "hit": self.stats.rewinds_hit,
                "missed": self.stats.rewinds_missed,
                "refused": self.stats.rewinds_refused,
            },
            "role_changes": self.stats.role_changes,
            "refused": self.stats.refused,
            "bad_packets": self.stats.bad_packets,
        })
    }
}

/// Whether the seat is sent the notice: a game master and a spectator see every message, a
/// player those for everyone and those for a character it plays.
fn notice_is_for(seat: &Seat, notice: &Notice) -> bool {
    seat.role != Role::Player
        || notice.to.is_none()
        || notice
            .recipients
            .as_ref()
            .is_some_and(|ids| seat.owned.iter().any(|id| ids.contains(id)))
}

/// The replication's counts of a client, as JSON.
fn peer_json(stats: &PeerStats, relevant: usize) -> Value {
    json!({
        "relevant": relevant,
        "packets_sent": stats.packets_sent,
        "bytes_sent": stats.bytes_sent,
        "largest_packet_bytes": stats.largest_packet_bytes,
        "records_full": stats.records_full,
        "records_delta": stats.records_delta,
        "deferred": stats.deferred,
        "leaves_sent": stats.leaves_sent,
        "packets_received": stats.packets_received,
        "bytes_received": stats.bytes_received,
        "stale_inputs": stats.stale_inputs,
    })
}

/// Where a client is in the handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientState {
    /// It says hello and waits.
    Connecting,
    /// It has a seat.
    Seated,
    /// The server refused it ([`NetClient::refusal`] says why).
    Refused,
    /// It stopped waiting: nobody answered its hello, or the server seated it and sent no
    /// state of the world ([`NetClient::timeout`] says which, after how long, and what to
    /// try). It ended: nothing goes out any more, and whatever comes is not its.
    TimedOut,
}

/// What a client counted besides its replication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetClientStats {
    /// Edits of the document applied.
    pub doc_edits: u64,
    /// Records of entities applied, of edits and of moving entities.
    pub records_applied: u64,
    /// Records that could not be applied to the document held.
    pub records_failed: u64,
    /// Inputs sent, repeats included.
    pub inputs_sent: u64,
    /// Packets that were not packets of this protocol, or not one a server sends.
    pub bad_packets: u64,
    /// Messages of the reliable channel that were malformed or not a server's.
    pub bad_messages: u64,
    /// Interest checks of the server answered.
    pub checks_answered: u64,
    /// Checks whose hash differed from the server's.
    pub checks_differed: u64,
    /// Events received.
    pub events_received: u64,
    /// Notices received: messages shown (`message.show`) the server sent this seat.
    pub notices_received: u64,
    /// Roles the host gave this seat, as its messages told it.
    pub role_changes: u64,
    /// Times the client made its whole document a view of the cells the server said
    /// resident: at its join, and when a seat that looked at nothing first was given a view.
    pub views_made: u64,
    /// Changes of the soil layer applied, and the samples they named.
    pub soil_edits: u64,
    /// Soil samples they named, set and gone.
    pub soil_samples: u64,
    /// Changes of the terrain applied, and the strokes they named.
    pub terrain_edits: u64,
    /// Strokes they named.
    pub terrain_strokes: u64,
    /// Falls the server told this seat ([`crate::fall`]): at their beginning, and again once
    /// the body rested.
    pub falls_received: u64,
    /// Falls the server told this seat are over.
    pub falls_released: u64,
}

/// A client's side of a session.
#[derive(Clone, Debug)]
pub struct NetClient {
    hello: Hello,
    state: ClientState,
    welcome: Option<Welcome>,
    refusal: Option<String>,
    replication: Client,
    outbox: Outbox,
    inbox: Inbox,
    ack_due: bool,
    world: World,
    /// The inputs not yet acknowledged, one a tick, oldest first.
    inputs: VecDeque<(u64, Vec<u8>)>,
    /// The newest tick each input packet carried, by its number.
    sent_inputs: BTreeMap<u64, u64>,
    last_sent: Option<u64>,
    last_hello: Option<u64>,
    next_request: u64,
    replies: Vec<(u64, Result<Value, String>)>,
    edits: VecDeque<(u64, Option<String>)>,
    clock: Option<Clock>,
    /// The states received, by tick, for what the client shows.
    timeline: Timeline,
    /// How far behind the newest state the client shows the others, ticks.
    interp_ticks: u64,
    /// The server's exact states of the characters this seat plays, newest first come,
    /// waiting for the host's predictor ([`NetClient::take_owner_states`]).
    owner_states: Vec<(EntityId, u64, Exact)>,
    /// The newest tick of an owner state received.
    newest_owner_tick: u64,
    /// Where the server last said each character of this seat is, and at which tick: the
    /// newest of the exact states it sent ([`NetClient::server_position`]).
    server_at: BTreeMap<EntityId, (u64, [f64; 3])>,
    /// Counts the changes of the world the client holds (an edit, a record that came or
    /// went), so that a predictor knows when to take it again.
    world_version: u64,
    /// The answer to the server's last interest check, sent with the next session packet.
    check_answer: Option<Check>,
    /// The events received, waiting for the host ([`NetClient::take_events`]).
    events: Vec<NetEvent>,
    /// The notices received that still show at the server's clock, oldest first.
    notices: Vec<Notice>,
    /// The notices received since the last call, waiting for the host
    /// ([`NetClient::take_notices`]).
    fresh: Vec<Notice>,
    /// The round trip to the server, measured with echoes, and the tick the client is at.
    /// A client steps as many ticks as its host does between two of its sends, so an answer
    /// that comes in between is measured at the next of them ([`Echo::sending`]).
    echo: Echo,
    now: u64,
    /// The server's echo requests, to send back with the next packet.
    echo_answers: Vec<Vec<u8>>,
    stats: NetClientStats,

    /// The cells whose records the client keeps, as the server last said
    /// ([`crate::resident`]): `None` until it was told (a seat that looked at nothing holds
    /// everything).
    resident: Option<ResidentCells>,
    /// What the server said of the fall of each character it was told of ([`crate::fall`]):
    /// the fall, and the pose the body rests in once it was said to.
    falls: BTreeMap<EntityId, FallWord>,
    /// The words of falls this client could not read, the last [`MAX_EDIT_LOG`]: said in its
    /// state, for a pack or a server that sends what the wire does not carry.
    unread_falls: VecDeque<String>,
    /// Where the host that runs this client shows its own character, ahead of the server's
    /// states: a window's prediction ([`NetClient::show_position`]).
    shown: Option<(EntityId, [f64; 3])>,
    /// How long the client waits for the server's answers ([`Patience`]).
    patience: Patience,
    /// The address the client was told it joins ([`NetClient::at`]), for its sentences.
    address: String,
    /// The tick of the step a wait began at ([`NetClient::wait`]): of the hello, at the
    /// client's first step; of the first state, at the step after the last that came of the
    /// server. `None` before the first step.
    wait_since: Option<u64>,
    /// That something came of the server since the last step: the wait for the first state
    /// starts afresh at the next.
    progress: bool,
    /// How many ticks the client had waited at its last step, while a wait was on.
    waited_ticks: u64,
    /// Why the client stopped waiting, once it did ([`NetClient::timeout`]).
    timeout: Option<String>,
}

/// How a state of `at` shows a body whose fall the client was told of: the box its replica
/// carries while it moves; else the pose the server said it rests in, where the fall began and
/// one was said; else the body standing where the replica has it, in the box it began in. A
/// state that still moves the body is history once `stale` says so: a body at rest is sent no
/// more, and its last state is the last that moved it. The pose, and the stage the body is in.
fn fall_shown(at: u64, replica: &Replica, word: &FallWord, stale: bool) -> (Pose, FallStage) {
    if let Some(stage) = replica.fall_stage() {
        if stale && word.rest.is_some() {
            return (rest_shown(word), FallStage::Resting);
        }
        return (
            Pose {
                position: replica.position(),
                rotation_deg: replica.rotation.map(turn_to_deg),
                velocity: replica.velocity_cms.map(cms_to_mps),
            },
            stage,
        );
    }
    match word.rest {
        Some(_) if at >= word.since_tick => (rest_shown(word), FallStage::Resting),
        _ => {
            // Standing: the box it began in, upright over where its feet are.
            let said = word.said();
            let mut position = replica.position();
            if let (Some(y), Some(length)) = (position.get_mut(1), said.began_in.get(1)) {
                *y += 0.5 * *length;
            }
            let mut rotation_deg = [0.0; 3];
            if let (Some(out), Some(yaw)) = (rotation_deg.first_mut(), replica.rotation.first()) {
                *out = turn_to_deg(*yaw);
            }
            (
                Pose {
                    position,
                    rotation_deg,
                    velocity: [0.0; 3],
                },
                FallStage::Falling,
            )
        }
    }
}

/// The pose the server said a body rests in.
fn rest_shown(word: &FallWord) -> Pose {
    let Some(rest) = word.rest else {
        return Pose {
            position: [0.0; 3],
            rotation_deg: [0.0; 3],
            velocity: [0.0; 3],
        };
    };
    Pose {
        position: rest.at_mm.map(mm_to_m),
        rotation_deg: rest.turn.map(turn_to_deg),
        velocity: [0.0; 3],
    }
}

/// A state that moves a body is history this many packets after the render tick left it
/// behind: at most two packets' interval, for a state is of every third tick.
const STALE_AFTER_TICKS: u64 = 2 * 3;

impl NetClient {
    /// A client that will say `hello`, holding `world`: the document of the project it opened,
    /// the same the server opened. A hello that cannot be written is an error.
    pub fn new(hello: Hello, world: World) -> Result<NetClient, NetError> {
        hello.encode()?;
        Ok(NetClient {
            hello,
            state: ClientState::Connecting,
            welcome: None,
            refusal: None,
            replication: Client::new(),
            outbox: Outbox::new(),
            inbox: Inbox::new(),
            ack_due: false,
            world,
            inputs: VecDeque::new(),
            sent_inputs: BTreeMap::new(),
            last_sent: None,
            last_hello: None,
            next_request: 0,
            replies: Vec::new(),
            edits: VecDeque::new(),
            clock: None,
            timeline: Timeline::new(),
            interp_ticks: INTERP_TICKS,
            owner_states: Vec::new(),
            newest_owner_tick: 0,
            server_at: BTreeMap::new(),
            world_version: 0,
            check_answer: None,
            events: Vec::new(),
            notices: Vec::new(),
            fresh: Vec::new(),
            echo: Echo::default(),
            now: 0,
            echo_answers: Vec::new(),
            resident: None,
            falls: BTreeMap::new(),
            unread_falls: VecDeque::new(),
            shown: None,
            patience: Patience::default(),
            address: String::new(),
            wait_since: None,
            progress: false,
            waited_ticks: 0,
            timeout: None,
            stats: NetClientStats::default(),
        })
    }

    /// The client of the server at `address` (`ws://HOST:PORT/`): its sentences, when it
    /// stops waiting for that server, name it ([`Patience::hello_timeout`]). A client that
    /// was told no address names the server only. At most [`crate::patience::MAX_ADDRESS_BYTES`]
    /// bytes go into a sentence.
    pub fn at(mut self, address: &str) -> NetClient {
        self.address = address.to_string();
        self
    }

    /// The address the client was told it joins ([`NetClient::at`]); empty when none.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// How long the client waits for the server's answers.
    pub fn patience(&self) -> Patience {
        self.patience
    }

    /// How long the client waits for the server's answers from now on
    /// ([`Patience`]). A limit outside its range is an error that names the field, and the
    /// patience it had stands. A wait that is on goes on from where it was, under the new
    /// limit.
    pub fn set_patience(&mut self, patience: Patience) -> Result<(), NetError> {
        patience.validate()?;
        self.patience = patience;
        Ok(())
    }

    /// Why the client stopped waiting for the server ([`ClientState::TimedOut`]): a sentence
    /// that names the address, how long it waited and what to try. `None` while it did not.
    pub fn timeout(&self) -> Option<&str> {
        self.timeout.as_deref()
    }

    /// Says where the host shows the character `id` this client plays, as a window's
    /// prediction has it, ahead of the server's states: a plan
    /// ([`crate::plan`](crate)) reads it before the timeline, so that it decides each tick
    /// from where the prediction has the character, whatever the pace of the frames. A
    /// position that is not finite, or the character's not being this client's, changes
    /// nothing; [`NetClient::forget_position`] drops it.
    pub fn show_position(&mut self, id: EntityId, position: [f64; 3]) {
        if self.welcome.as_ref().is_some_and(|w| w.owned.contains(&id))
            && position.iter().all(|v| v.is_finite())
        {
            self.shown = Some((id, position));
        }
    }

    /// Forgets where the host showed its own character ([`NetClient::show_position`]): the
    /// timeline is read again.
    pub fn forget_position(&mut self) {
        self.shown = None;
    }

    /// Where the host last said it shows its own character, if it did and `id` is it.
    pub fn shown_position(&self, id: EntityId) -> Option<[f64; 3]> {
        self.shown
            .filter(|(shown, _)| *shown == id)
            .map(|(_, position)| position)
    }

    /// The cells whose records the client keeps, as the server last said them; `None` until
    /// the server said (a seat that looked at nothing holds the whole document).
    pub fn resident(&self) -> Option<&ResidentCells> {
        self.resident.as_ref()
    }

    /// Shows the others `ticks` behind the newest state received (default
    /// [`INTERP_TICKS`]); at most 600.
    pub fn set_interp_ticks(&mut self, ticks: u64) -> Result<(), NetError> {
        if ticks > 600 {
            return Err(NetError::Config {
                field: "interp_ticks",
                detail: format!(
                    "{ticks}; a client shows the others 0 to 600 ticks in the past (6 bridges \
                     one lost packet at twenty a second)"
                ),
            });
        }
        self.interp_ticks = ticks;
        Ok(())
    }

    /// The server's exact states of the characters this seat plays that arrived since the last
    /// call, oldest first, each with the tick it is of: what a [`Predictor`](crate::Predictor) reconciles with.
    pub fn take_owner_states(&mut self) -> Vec<(EntityId, u64, Exact)> {
        std::mem::take(&mut self.owner_states)
    }

    /// Where the server last said the character `id` is, and at which tick: its exact state
    /// in the newest session packet that named it. `None` until the server said, and for a
    /// character this seat does not play. It is the server's present, a round trip old at
    /// least: what it will act on when a request comes.
    pub fn server_position(&self, id: EntityId) -> Option<(u64, [f64; 3])> {
        self.server_at.get(&id).copied()
    }

    /// Counts every change of the world the client holds; a predictor over an older count
    /// takes the world again ([`Predictor::restart`](crate::Predictor::restart)).
    pub fn world_version(&self) -> u64 {
        self.world_version
    }

    /// The states received, by tick.
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// The tick the client shows: `interp_ticks` behind the newest state received.
    pub fn render_tick(&self) -> u64 {
        self.timeline.render_tick(self.interp_ticks)
    }

    /// The client's world at the server's tick `tick`: the document it holds with every
    /// moving entity it holds placed where it was then, interpolated between the states
    /// around that tick (`view`); a body that fell is where its fall has its feet, turned as
    /// its entity is ([`NetClient::fallen_at`]). Nothing in it is stepped: the proxies are
    /// where the server put them.
    pub fn world_at(&self, tick: u64) -> World {
        let mut world = self.world.clone();
        self.timeline.place(&mut world, tick);
        for id in self.falls.keys().copied().collect::<Vec<_>>() {
            let (Some(fallen), Some(entity)) = (self.fallen_at(id, tick), world.entity_mut(id))
            else {
                continue;
            };
            entity.position = fallen.feet();
            entity.rotation_y_deg = fallen.yaw_deg();
            entity.pitch_deg = 0.0;
            entity.roll_deg = 0.0;
        }
        world
    }

    /// The client's world as it is shown: at the render tick ([`NetClient::render_tick`]).
    pub fn shown_world(&self) -> World {
        self.world_at(self.render_tick())
    }

    /// What the server said of the fall of `id`, if it said of one and did not say it is over
    /// ([`crate::fall`]).
    pub fn fall(&self, id: EntityId) -> Option<&FallWord> {
        self.falls.get(&id)
    }

    /// Every character this client was told of a fall, in id order.
    pub fn falls(&self) -> &BTreeMap<EntityId, FallWord> {
        &self.falls
    }

    /// The record of the fall of `id` as this client shows it at `tick`: what a host writes
    /// into a simulation whose falls are given (`gamecraft_sim::Sim::give_fall`) and what
    /// [`NetClient::world_at`] places the entity by. The frame is the replicas' while the body
    /// moves, on the line between the two states around the tick as every pose is; the pose
    /// the server said it rests in once it does; and before the tick the character went down
    /// in, the body standing where its replica has it, for a fall begins in the stance the
    /// record says. `None` for a character this client was told nothing of.
    pub fn fallen_at(&self, id: EntityId, tick: u64) -> Option<Fallen> {
        let word = self.falls.get(&id)?;
        // A body that came to rest is sent no more: its last state is the last that moved it.
        // Once the render tick is a window past that state (and the server said it rests), the
        // body is where the word says it rests, wherever that last state had it.
        let stale_from = self
            .timeline
            .newest_tick()
            .saturating_sub(self.interp_ticks)
            .saturating_sub(STALE_AFTER_TICKS);
        let (before, after, f) = match self.timeline.around(id, tick)? {
            Around::Before(at, replica) | Around::Past(at, replica) => (
                fall_shown(at, replica, word, at < stale_from),
                fall_shown(at, replica, word, at < stale_from),
                0.0,
            ),
            Around::Between((t0, a), (t1, b), f) => (
                fall_shown(t0, a, word, t0 < stale_from),
                fall_shown(t1, b, word, t1 < stale_from),
                f,
            ),
        };
        let stage = if f < 0.5 { before.1 } else { after.1 };
        let shown = Pose::lerp(&before.0, &after.0, f);
        let velocity = Velocity {
            linear: shown.velocity,
            angular: [0.0; 3],
        };
        Some(Fallen::given(&word.said(), stage, shown.frame(), velocity))
    }

    /// The record of every fall this client was told of, as it shows them at `tick`
    /// ([`NetClient::fallen_at`]): what a host writes into its simulation each tick.
    pub fn falls_at(&self, tick: u64) -> BTreeMap<EntityId, Fallen> {
        self.falls
            .keys()
            .filter_map(|id| self.fallen_at(*id, tick).map(|fallen| (*id, fallen)))
            .collect()
    }

    /// The same, with the tick each fall began on put on the clock of the host that shows it
    /// ([`NetClient::settle_falls`], once; [`FallWord::shown_from`]): a window that predicts
    /// its character runs ahead of the server's tick and one that shows the others runs behind
    /// it, and a picture times a fall by the ticks of the simulation it is handed
    /// (`gamecraft_render::collapse_pose::Fall::since_s`). The body is where the server had it
    /// at `tick`; the clip plays from the tick of that clock the fall began at. A fall not
    /// settled yet is shown with the server's tick.
    ///
    /// On that clock, a body whose rest the server said has come to rest once its swing is
    /// done (`own_tick`): the window's clock runs on while the tick it shows may stand still,
    /// and the picture is to hold the body still from then, not to stir it as one settling.
    pub fn falls_shown_from(&self, tick: u64, own_tick: u64) -> BTreeMap<EntityId, Fallen> {
        self.falls
            .iter()
            .filter_map(|(id, word)| Some((*id, word, self.fallen_at(*id, tick)?)))
            .map(|(id, word, mut fallen)| {
                if let Some(since) = word.shown_from {
                    fallen.since_tick = since;
                    if word.rest.is_some()
                        && since.saturating_add(u64::from(word.down_ticks)) <= own_tick
                    {
                        fallen.stage = FallStage::Resting;
                        fallen.rested = true;
                        fallen.velocity = Velocity {
                            linear: [0.0; 3],
                            angular: [0.0; 3],
                        };
                    }
                }
                (id, fallen)
            })
            .collect()
    }

    /// Settles, for every fall this client holds and has not settled yet, the tick it began at
    /// on the clock of a host whose own tick is `own_tick` while it shows the server's `tick`
    /// ([`FallWord::shown_from`]). Called when a word came, with the clocks as they are then.
    pub fn settle_falls(&mut self, tick: u64, own_tick: u64) {
        // The shift is signed: a host may run behind the server as well as ahead.
        let shift = i128::from(own_tick) - i128::from(tick);
        for word in self.falls.values_mut() {
            if word.shown_from.is_none() {
                let since = (i128::from(word.since_tick) + shift).clamp(0, i128::from(u64::MAX));
                word.shown_from = Some(u64::try_from(since).unwrap_or(0));
            }
        }
    }

    /// Where the client is in the handshake.
    pub fn state(&self) -> ClientState {
        self.state
    }

    /// The welcome, once seated. Its `role` and `owned` are the seat's as they are now: the
    /// server tells the client each change the host makes with `net.role`.
    pub fn welcome(&self) -> Option<&Welcome> {
        self.welcome.as_ref()
    }

    /// The ticks the last echo's round trip took, once one was measured: what a client's
    /// input lead follows from. They are the server's: this client's clock follows the
    /// server's tick, whatever the pace of either's frames.
    pub fn rtt_ticks(&self) -> Option<u64> {
        self.echo.rtt_ticks()
    }

    /// Why the server refused, once refused.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// The document the client holds: the static world as the server's is, and the records
    /// of the moving entities relevant to it.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The replicas the client holds.
    pub fn replication(&self) -> &Client {
        &self.replication
    }

    /// The events the server sent since the last call, oldest first: what happened near the
    /// client that nobody can ask for later (a shot, a sound).
    pub fn take_events(&mut self) -> Vec<NetEvent> {
        std::mem::take(&mut self.events)
    }

    /// The messages the server showed since the last call (`message.show` by a game master, a
    /// trigger or a script), in the order they were shown and each exactly once, whatever the
    /// link lost: what a host tells its player as it comes.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.fresh)
    }

    /// The messages still showing, as `sim.state` lists a session's (`{text, to, recipients,
    /// shown_at_s, until_s, key?, args?, role?}`) with `left_s`, the time each has left at the
    /// server's tick the client knows: with `who`, those that character sees (for everyone, or
    /// among the characters it reached when shown); without, all the client was sent. Empty
    /// until the server's clock says what still shows.
    pub fn messages_json(&self, who: Option<EntityId>) -> Value {
        Value::Array(
            self.notices
                .iter()
                .filter(|notice| who.is_none_or(|id| notice.is_for(id)))
                .map(|notice| notice.listed(self.clock.map(|clock| clock.tick)))
                .collect(),
        )
    }

    /// The replicas the client holds, to change: for tests and tools that put a difference in
    /// on purpose ([`Client::overwrite`]), which the interest hash finds.
    pub fn replication_mut(&mut self) -> &mut Client {
        &mut self.replication
    }

    /// The server's clock, as its newest session packet said.
    pub fn clock(&self) -> Option<Clock> {
        self.clock
    }

    /// The edits of the document applied, oldest first, each with the journal's length after
    /// it and its command: the newest [`MAX_EDIT_LOG`].
    pub fn edits(&self) -> impl Iterator<Item = &(u64, Option<String>)> + '_ {
        self.edits.iter()
    }

    /// The replies received since the last call, in order.
    pub fn take_replies(&mut self) -> Vec<(u64, Result<Value, String>)> {
        std::mem::take(&mut self.replies)
    }

    /// The inputs sent and not yet acknowledged.
    pub fn pending_inputs(&self) -> usize {
        self.inputs.len()
    }

    /// What was counted.
    pub fn stats(&self) -> &NetClientStats {
        &self.stats
    }

    /// Sends a command to the server's session; its reply comes with the number returned
    /// ([`NetClient::take_replies`]).
    pub fn request(&mut self, method: &str, params: Value) -> Result<u64, NetError> {
        let id = self.next_request.saturating_add(1);
        let bytes = Message::Request {
            id,
            method: method.to_string(),
            params,
        }
        .encode()?;
        self.outbox.push(&bytes)?;
        self.next_request = id;
        Ok(id)
    }

    /// Takes a packet of the server. Any bytes whatever give `Ok` or an error, and an error
    /// changes nothing but the counts of bad packets. While the first state of the world is
    /// waited for, only the document coming is progress ([`Self::session_packet`]): it starts
    /// the wait afresh at the client's next step ([`NetClient::wait`]). An echo is not
    /// progress, nor a session packet that carries nothing: until 2026-12-27 every packet
    /// read was, and a server that seats, answers echoes and never sends a state kept a
    /// client waiting for ever, the very bug of the wait.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<(), NetError> {
        let result = self.receive_inner(bytes);
        if result.is_err() {
            count(&mut self.stats.bad_packets, 1);
        }
        result
    }

    /// Whether the client is seated and the server's clock did not come yet: the wait for
    /// the first state of the world is on.
    fn waiting_for_state(&self) -> bool {
        self.state == ClientState::Seated && self.clock.is_none()
    }

    /// The client's host stepped it to tick `now`: counts the wait that is on, and ends it
    /// at its limit. A wait begins at the client's first step; the wait for the first state
    /// begins anew at the first step after anything came of the server ([`NetClient::receive`]).
    /// At its limit the client is [`ClientState::TimedOut`] and says why
    /// ([`NetClient::timeout`]); from then on this counts nothing.
    fn wait(&mut self, now: u64) {
        let limit = match self.state {
            ClientState::Connecting => self.patience.hello_ticks,
            ClientState::Seated if self.clock.is_none() => self.patience.first_state_ticks,
            ClientState::Seated | ClientState::Refused | ClientState::TimedOut => {
                self.progress = false;
                return;
            }
        };
        if self.progress {
            self.wait_since = Some(now);
            self.progress = false;
        }
        let since = *self.wait_since.get_or_insert(now);
        let waited = now.saturating_sub(since);
        self.waited_ticks = waited;
        if waited < limit {
            return;
        }
        self.state = ClientState::TimedOut;
        self.timeout = Some(match self.welcome.as_ref() {
            None => self.patience.hello_timeout(&self.address, waited),
            Some(welcome) => self
                .patience
                .first_state_timeout(&self.address, welcome.seat, waited),
        });
    }

    fn receive_inner(&mut self, bytes: &[u8]) -> Result<(), NetError> {
        match packet_type(bytes)? {
            TYPE_WELCOME => {
                let welcome = Welcome::decode(bytes)?;
                if self.state == ClientState::Connecting {
                    self.state = ClientState::Seated;
                    self.hello.token = welcome.token;
                    self.welcome = Some(welcome);
                    // The welcome is the server's first answer: the wait for its first
                    // state begins at the next step.
                    self.progress = true;
                }
                Ok(())
            }
            TYPE_REFUSE => {
                let refusal = Refusal::decode(bytes)?;
                // A refusal while seated is the host sending the seat away (`net.kick`). A
                // client that stopped waiting takes it too: the server is there and says why
                // it will not have this seat, which is a better answer than that nobody came
                // (under a heavy load the answer is late, and a seat that opened another
                // world ended as "stopped waiting" without the reason; 2026-12-27). What it
                // ignores after its wait is everything else.
                if matches!(
                    self.state,
                    ClientState::Connecting | ClientState::Seated | ClientState::TimedOut
                ) {
                    self.state = ClientState::Refused;
                    self.timeout = None;
                    self.refusal = Some(refusal.reason);
                }
                Ok(())
            }
            TYPE_STATE => {
                self.replication.receive(bytes)?;
                self.timeline.record(&self.replication);
                self.drop_acknowledged_inputs();
                Ok(())
            }
            TYPE_SESSION => self.session_packet(bytes),
            TYPE_ECHO => {
                // The server's request is answered with the next packet; an answer to this
                // client's own request measures the round trip, at the tick this client is at
                // when it next sends: between two of its frames it steps many ticks.
                self.echo.arrived_between_frames(bytes, self.now);
                self.echo_answers.extend(self.echo.take_answer(self.now));
                Ok(())
            }
            other => Err(NetError::Malformed {
                what: "packet type",
                detail: format!(
                    "{other} is not a packet a server sends; a server sends state (1), session \
                     (3), echo (7), welcome (5) and refusal (6) packets"
                ),
            }),
        }
    }

    /// The server took the input packets up to its acknowledgement: their inputs need not
    /// be repeated.
    fn drop_acknowledged_inputs(&mut self) {
        let ack = self.replication.input_ack();
        let Some(tick) = self.sent_inputs.range(..=ack).next_back().map(|(_, t)| *t) else {
            return;
        };
        while self.inputs.front().is_some_and(|(t, _)| *t <= tick) {
            self.inputs.pop_front();
        }
        self.sent_inputs = self.sent_inputs.split_off(&ack.saturating_add(1));
    }

    fn session_packet(&mut self, bytes: &[u8]) -> Result<(), NetError> {
        let packet = SessionPacket::decode(bytes)?;
        self.outbox.acknowledge(packet.ack);
        for (id, tick, exact) in &packet.owners {
            // A packet overtaken by a newer one says nothing new.
            if *tick >= self.newest_owner_tick {
                self.newest_owner_tick = *tick;
                self.server_at.insert(*id, (*tick, exact.position));
                self.owner_states.push((*id, *tick, *exact));
            }
        }
        while self.owner_states.len() > OWNER_STATES_KEPT {
            self.owner_states.remove(0);
        }
        if let Some(clock) = packet.clock {
            if self
                .clock
                .is_some_and(|held| clock.tick.saturating_add(RUN_RESTART_TICKS) < held.tick)
            {
                // The server's clock went back by far: a new run, in which what showed before
                // is over.
                self.notices.clear();
                self.fresh.clear();
            }
            let first_clock = self.clock.is_none();
            if self.clock.is_none_or(|held| held.tick <= clock.tick) {
                if first_clock {
                    // The server's clock, heard for the first time. A request this client
                    // sent before it named a tick of its host's own clock, which is not the
                    // server's: left in flight, its answer would be counted across the two.
                    self.echo.forget_request();
                }
                self.clock = Some(clock);
                self.notices.retain(|notice| notice.until_tick > clock.tick);
            }
        }
        count(&mut self.stats.events_received, packet.events.len() as u64);
        self.events.extend(packet.events);
        if self.events.len() > EVENTS_KEPT {
            let extra = self.events.len() - EVENTS_KEPT;
            self.events.drain(..extra);
        }
        if let Some(asked) = packet.check {
            let answer = self.replication.interest(asked.through);
            count(&mut self.stats.checks_answered, 1);
            if answer != asked {
                count(&mut self.stats.checks_differed, 1);
            }
            self.check_answer = Some(answer);
        }
        // A part of the document: the first state is waited for and the server is sending it,
        // so the wait starts afresh at the next step ([`NetClient::wait`]).
        if !packet.units.is_empty() {
            self.ack_due = true;
            self.progress = true;
        }
        let mut first_error = None;
        for unit in packet.units {
            let messages = match self.inbox.receive(unit) {
                Ok(messages) => messages,
                Err(error) => {
                    count(&mut self.stats.bad_messages, 1);
                    first_error.get_or_insert(error);
                    continue;
                }
            };
            for bytes in messages {
                if let Err(error) = Message::decode(&bytes).and_then(|m| self.apply(m)) {
                    count(&mut self.stats.bad_messages, 1);
                    first_error.get_or_insert(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn apply(&mut self, message: Message) -> Result<(), NetError> {
        match message {
            Message::Reply { id, result } => {
                self.replies.push((id, result));
                Ok(())
            }
            Message::Document(edit) => {
                let edit = *edit;
                self.world.reserve_entity_ids(EntityId(edit.next_entity_id));
                for (id, entity) in edit.entities {
                    self.apply_record(id, entity);
                }
                if let Some(environment) = edit.environment {
                    self.world.environment = environment;
                }
                if let Some(scenario) = edit.scenario {
                    self.world.vars = scenario.vars;
                    self.world.objectives = scenario.objectives;
                }
                if let Some(soils) = edit.soils {
                    self.world.soils = soils;
                }
                if let Some(soil) = edit.soil {
                    self.apply_soil(soil);
                }
                if let Some(terrain) = edit.terrain {
                    self.apply_terrain(terrain)?;
                }
                self.world_version = self.world_version.wrapping_add(1);
                count(&mut self.stats.doc_edits, 1);
                self.edits.push_back((edit.journal, edit.command));
                while self.edits.len() > MAX_EDIT_LOG {
                    self.edits.pop_front();
                }
                Ok(())
            }
            Message::Records(records) => {
                for (id, entity) in records {
                    self.apply_record(id, entity);
                }
                Ok(())
            }
            Message::Falls { falls, unread } => {
                for sentence in &unread {
                    count(&mut self.stats.bad_messages, 1);
                    self.unread_falls.push_back(sentence.clone());
                }
                while self.unread_falls.len() > MAX_EDIT_LOG {
                    self.unread_falls.pop_front();
                }
                self.apply_falls(falls)
            }
            Message::Request { .. } => Err(NetError::Malformed {
                what: "reliable message",
                detail: "a server sends no requests".to_string(),
            }),
            Message::Notice(notice) => {
                self.keep_notice(*notice);
                Ok(())
            }
            Message::Resident(cells) => self.apply_resident(cells),
            Message::Seat(change) => {
                let welcome = self.welcome.as_mut().ok_or_else(|| NetError::Malformed {
                    what: "reliable message",
                    detail: "a seat's role reaches a seated client only".to_string(),
                })?;
                if change.seat != welcome.seat {
                    return Err(NetError::Malformed {
                        what: "reliable message",
                        detail: format!(
                            "it tells seat {} of seat {}'s role",
                            welcome.seat, change.seat
                        ),
                    });
                }
                welcome.role = change.role;
                welcome.owned = change.entities;
                count(&mut self.stats.role_changes, 1);
                Ok(())
            }
        }
    }

    /// Takes the cells the server says are resident. With `drop_rest` the document the
    /// client holds becomes a view of them first: every entity that does not stand in one of
    /// them goes, as [`World::remove_entities`] takes entities out (with what belongs to
    /// them, and no list, joint or key left naming one). At the join that is the document the
    /// client opened; when a seat that looked at nothing is first given a view, what it held.
    fn apply_resident(&mut self, cells: ResidentCells) -> Result<(), NetError> {
        if cells.drop_rest {
            let kept: std::collections::BTreeSet<Cell> = cells.cells.iter().copied().collect();
            let cell_m = cells.cell_m;
            let gone: Vec<EntityId> = self
                .world
                .entities()
                .filter(|entity| !kept.contains(&standing_cell(&self.world, entity, cell_m)))
                .map(|entity| entity.id)
                .collect();
            self.world.remove_entities(&gone);
            count(&mut self.stats.views_made, 1);
            self.world_version = self.world_version.wrapping_add(1);
        }
        if self.cut_soil(&cells.cells.iter().copied().collect(), cells.cell_m) > 0 {
            self.world_version = self.world_version.wrapping_add(1);
        }
        self.resident = Some(cells);
        Ok(())
    }

    /// Keeps of the soil layer the client holds only the samples that stand in `cells` (cells
    /// of `cell_m` metres), and says how many went. The server sends a client the layer's
    /// samples that stand in its resident cells, and those of a cell when it comes in, so
    /// after this its layer is the server's as far as its cells go.
    fn cut_soil(&mut self, cells: &BTreeSet<Cell>, cell_m: f64) -> usize {
        let keep: BTreeSet<[u32; 2]> = self
            .world
            .soil
            .iter()
            .flat_map(|layer| layer.iter())
            .filter(|sample| {
                self.world
                    .soil_sample_at(sample.at)
                    .is_some_and(|[x, z]| cells.contains(&Cell::of(x, z, cell_m)))
            })
            .map(|sample| sample.at)
            .collect();
        let Some(layer) = self.world.soil.as_mut() else {
            return 0;
        };
        let before = layer.len();
        layer.samples.retain(|sample| keep.contains(&sample.at));
        let gone = before.saturating_sub(layer.len());
        if layer.is_empty() {
            self.world.soil = None;
        }
        gone
    }

    /// Puts a change of the terrain into the document held ([`TerrainChange::applied`]):
    /// the strokes as the server's, over the recipe, and the ground is rebuilt from it. A
    /// change that cannot be put is an error that says why; the terrain then stands as it
    /// was, and the message is counted bad.
    fn apply_terrain(&mut self, terrain: TerrainChange) -> Result<(), NetError> {
        let strokes = terrain.strokes() as u64;
        self.world.terrain = terrain.applied(self.world.terrain.as_ref())?;
        count(&mut self.stats.terrain_edits, 1);
        count(&mut self.stats.terrain_strokes, strokes);
        Ok(())
    }

    /// Puts a change of the soil layer into the document held: the samples that went out of
    /// it (a sample with nothing left takes one out, [`SoilLayer::put`]), then those as they
    /// are now. The samples travel as the document writes them, so the ground is the
    /// server's to the bit.
    fn apply_soil(&mut self, soil: SoilEdit) {
        let named = (soil.set.len() as u64).saturating_add(soil.gone.len() as u64);
        let mut moved = 0u64;
        for at in soil.gone {
            if self
                .world
                .soil
                .as_ref()
                .is_some_and(|layer| layer.get(at).is_some())
            {
                moved = moved.saturating_add(1);
            }
            self.world
                .soil
                .get_or_insert_with(SoilLayer::default)
                .put(SoilSample::new(at, 0.0, 0.0, None));
        }
        for sample in soil.set {
            if self
                .world
                .soil
                .as_ref()
                .and_then(|layer| layer.get(sample.at))
                != Some(&sample)
            {
                moved = moved.saturating_add(1);
            }
            self.world
                .soil
                .get_or_insert_with(SoilLayer::default)
                .put(sample);
        }
        if self.world.soil.as_ref().is_some_and(SoilLayer::is_empty) {
            self.world.soil = None;
        }
        if moved > 0 {
            self.world_version = self.world_version.wrapping_add(1);
        }
        count(&mut self.stats.soil_edits, 1);
        count(&mut self.stats.soil_samples, named);
    }

    /// Keeps a notice that arrived: among those showing while the server's clock says it
    /// does, and for the host until it takes it. A seat that returns is sent what still shows
    /// again; one the client holds already is not kept twice.
    fn keep_notice(&mut self, notice: Notice) {
        if self.notices.contains(&notice) {
            return;
        }
        if self
            .clock
            .is_none_or(|clock| notice.until_tick > clock.tick)
        {
            self.notices.push(notice.clone());
            while self.notices.len() > MAX_NOTICES_KEPT {
                self.notices.remove(0);
            }
        }
        self.fresh.push(notice);
        while self.fresh.len() > NOTICES_FRESH_KEPT {
            self.fresh.remove(0);
        }
        count(&mut self.stats.notices_received, 1);
    }

    /// Puts a record into the document held, or takes the entity out.
    fn apply_record(&mut self, id: EntityId, entity: Option<Entity>) {
        self.world_version = self.world_version.wrapping_add(1);
        let Some(entity) = entity else {
            self.world.remove_entity(id);
            count(&mut self.stats.records_applied, 1);
            return;
        };
        if let Some(slot) = self.world.entity_mut(id) {
            *slot = entity;
            count(&mut self.stats.records_applied, 1);
            return;
        }
        self.world
            .reserve_entity_ids(EntityId(id.0.saturating_add(1)));
        match self.world.restore_entity(entity) {
            Ok(_) => count(&mut self.stats.records_applied, 1),
            Err(_) => count(&mut self.stats.records_failed, 1),
        }
    }

    /// Keeps what the server said of the falls of `falls` ([`crate::fall`]): the word of a
    /// fall, or that it is over and nothing is held of it. A fall said to begin more than
    /// [`FALL_TICK_SLACK`] ticks after the newest tick the server named is refused: it cannot
    /// have; the others of the message are kept.
    fn apply_falls(&mut self, falls: Vec<(EntityId, Option<FallWord>)>) -> Result<(), NetError> {
        let newest = self.replication.server_tick();
        let mut first_error = None;
        for (id, word) in falls {
            match word {
                None => {
                    if self.falls.remove(&id).is_some() {
                        count(&mut self.stats.falls_released, 1);
                    }
                }
                Some(mut word) => {
                    if word.since_tick > newest.saturating_add(FALL_TICK_SLACK) {
                        first_error.get_or_insert(NetError::Malformed {
                            what: "reliable message",
                            detail: format!(
                                "the fall of entity {} is said to begin at tick {}, {} ticks \
                                 after the server's {}; a fall cannot begin in the future",
                                id.0,
                                word.since_tick,
                                word.since_tick.saturating_sub(newest),
                                newest
                            ),
                        });
                        continue;
                    }
                    // The same fall, told again (its rest, once it rests) keeps the tick it
                    // began at on this clock: that was settled when the word of the fall came,
                    // with the clocks of then, and a later word comes with later ones.
                    if let Some(settled) = self.falls.get(&id)
                        && settled.since_tick == word.since_tick
                        && let Some(shown_from) = settled.shown_from
                    {
                        word.shown_from = Some(shown_from);
                    }
                    self.falls.insert(id, word);
                    count(&mut self.stats.falls_received, 1);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// The packets to send at tick `now`. Until seated: a hello every [`HELLO_EVERY_TICKS`].
    /// Seated: with `input`, the input for the server's tick `input.0` (the parameters of
    /// `sim.input` without the entity) with those not yet acknowledged; without, an
    /// acknowledgement every [`ACK_EVERY_TICKS`]; and the reliable channel's units when some
    /// are due. Inputs are one a tick: an input whose tick does not follow the last one starts
    /// the repeats afresh. The step counts the client's wait for the server and ends it at
    /// its limit ([`NetClient::wait`]): a client that stopped waiting, or that the server
    /// refused, sends nothing more.
    pub fn send(
        &mut self,
        now: u64,
        input: Option<(u64, &Map<String, Value>)>,
    ) -> Result<Vec<Vec<u8>>, NetError> {
        let mut out = Vec::new();
        self.now = now;
        self.wait(now);
        // An answer that came between two of this client's frames is measured at `now`.
        self.echo.sending(now);
        // The echoes the server sent, answered as they came.
        out.extend(std::mem::take(&mut self.echo_answers));
        match self.state {
            ClientState::Connecting => {
                if self
                    .last_hello
                    .is_none_or(|at| now.saturating_sub(at) >= HELLO_EVERY_TICKS)
                {
                    out.push(self.hello.encode()?);
                    self.last_hello = Some(now);
                }
                return Ok(out);
            }
            ClientState::Refused | ClientState::TimedOut => return Ok(out),
            ClientState::Seated => {}
        }
        if let Some(echo) = self.echo.request(now) {
            out.push(echo);
        }
        let has_input = input.is_some();
        if let Some((tick, input)) = input {
            let bytes = crate::input::encode(input)?;
            if self
                .inputs
                .back()
                .is_some_and(|(last, _)| last.saturating_add(1) != tick)
            {
                self.inputs.clear();
            }
            self.inputs.push_back((tick, bytes));
            while self.inputs.len() > MAX_INPUTS_PER_PACKET {
                self.inputs.pop_front();
            }
        }
        let ack_time = self
            .last_sent
            .is_none_or(|at| now.saturating_sub(at) >= ACK_EVERY_TICKS);
        if (has_input && !self.inputs.is_empty()) || ack_time {
            let (tick, list) = match self.inputs.back() {
                Some((tick, _)) if has_input => (
                    *tick,
                    self.inputs.iter().map(|(_, bytes)| bytes.clone()).collect(),
                ),
                _ => (self.replication.server_tick(), Vec::new()),
            };
            let carried = list.len() as u64;
            let bytes = self.replication.input_packet_of(tick, list)?;
            if carried > 0 {
                count(&mut self.stats.inputs_sent, carried);
                self.sent_inputs.insert(self.replication.input_seq(), tick);
                while self.sent_inputs.len() > SENT_INPUTS_KEPT {
                    self.sent_inputs.pop_first();
                }
            }
            out.push(bytes);
            self.last_sent = Some(now);
        }
        let units = self.outbox.due(now, 12, 1200, MAX_UNITS_PER_PACKET);
        if !units.is_empty() || self.ack_due || self.check_answer.is_some() {
            let packet = SessionPacket {
                ack: self.inbox.through(),
                clock: None,
                owners: Vec::new(),
                check: self.check_answer.take(),
                events: Vec::new(),
                units,
            };
            out.push(packet.encode()?);
            self.ack_due = false;
        }
        Ok(out)
    }

    /// What this client's link counted, both ways, as [`counted`] writes it: what
    /// `net.profile` shows of a client.
    pub fn counted_json(&self) -> Value {
        let r = self.replication.stats();
        json!({
            "packets": { "sent": r.packets_sent, "received": r.packets_received },
            "bytes": { "sent": r.bytes_sent, "received": r.bytes_received },
        })
    }

    /// Everything the client knows of its session, as JSON: what `net.state` answers on a
    /// client (AGENTS.md rule 4). `waited_ticks` is how long it waited at its last step while
    /// a wait was on or ended ([`Patience`]), `null` once the server's clock came; `timeout`
    /// is why it stopped waiting.
    pub fn state_json(&self) -> Value {
        let r = self.replication.stats();
        let waiting = matches!(self.state, ClientState::Connecting | ClientState::TimedOut)
            || self.waiting_for_state();
        json!({
            "role": "client",
            "state": match self.state {
                ClientState::Connecting => "connecting",
                ClientState::Seated => "seated",
                ClientState::Refused => "refused",
                ClientState::TimedOut => "timed_out",
            },
            "refusal": self.refusal,
            "timeout": self.timeout,
            "waited_ticks": if waiting { json!(self.waited_ticks) } else { Value::Null },
            "patience": {
                "hello_ticks": self.patience.hello_ticks,
                "first_state_ticks": self.patience.first_state_ticks,
            },
            "address": self.address,
            "seat": self.welcome.as_ref().map(|w| w.seat),
            "seat_role": self.welcome.as_ref().map(|w| w.role.name()),
            "role_changes": self.stats.role_changes,
            "notices_received": self.stats.notices_received,
            "messages": self.messages_json(None),
            "entities": self
                .welcome
                .as_ref()
                .map(|w| w.owned.iter().map(|id| id.0).collect::<Vec<u64>>()),
            "server_tick": self.clock.map(|c| c.tick),
            "input_depth": self.clock.map(|c| c.depth),
            "inputs_pending": self.inputs.len(),
            "inputs_sent": self.stats.inputs_sent,
            "held": self.replication.len(),
            "render_tick": self.render_tick(),
            "interp_ticks": self.interp_ticks,
            "document": {
                "entities": self.world.entity_count(),
                "cells": self.resident.as_ref().map(|r| r.cells.len()),
                "cell_m": self.resident.as_ref().map(|r| r.cell_m),
                "views_made": self.stats.views_made,
                "edits": self.stats.doc_edits,
                "journal": self.edits.back().map(|(journal, _)| *journal),
                "records_applied": self.stats.records_applied,
                "records_failed": self.stats.records_failed,
                "soil_edits": self.stats.soil_edits,
                "soil_samples": self.stats.soil_samples,
                "soil_samples_held": self.world.soil.as_ref().map_or(0, |layer| layer.len()),
                "terrain_edits": self.stats.terrain_edits,
                "terrain_strokes": self.stats.terrain_strokes,
                "terrain_strokes_held": self
                    .world
                    .terrain
                    .as_ref()
                    .map_or(0, |terrain| terrain.edits.len()),
                "falls_held": self.falls.len(),
                "falls_received": self.stats.falls_received,
                "falls_released": self.stats.falls_released,
                "falls_unread": self.unread_falls.iter().cloned().collect::<Vec<String>>(),
            },
            "channel": {
                "pending_units": self.outbox.pending(),
                "units_resent": self.outbox.stats().units_resent,
                "messages_received": self.inbox.stats().messages_received,
            },
            "replication": {
                "packets_received": r.packets_received,
                "bytes_received": r.bytes_received,
                "records_applied": r.records_applied,
                "duplicates": r.duplicates,
                "missing_baselines": r.missing_baselines,
                "packets_sent": r.packets_sent,
                "bytes_sent": r.bytes_sent,
            },
            "interest": {
                "checks_answered": self.stats.checks_answered,
                "differed": self.stats.checks_differed,
            },
            "events_received": self.stats.events_received,
            "bad_packets": self.stats.bad_packets,
            "bad_messages": self.stats.bad_messages,
            "rtt_ms": self.echo.rtt_ms(),
            "echoes": {
                "sent": self.echo.counts().0,
                "measured": self.echo.counts().1,
                "answered": self.echo.counts().2,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server's tokens come from the system's randomness, so two servers give other
    /// tokens and a server's second seat's token does not follow from its first by the
    /// engine's generator; a configuration that names a seed (tests only) gets the seeded
    /// source (2026-12-28: until then every server drew seed 1's first token).
    #[test]
    fn two_servers_give_other_tokens_and_a_seed_is_for_tests_only() {
        let world = World::new("tokens", 1);
        let config = SessionConfig::default();
        assert_eq!(config.seed, None, "no host seeds its tokens");
        let mut one = NetServer::new(config.clone(), ServerConfig::default(), &world).unwrap();
        let mut two = NetServer::new(config, ServerConfig::default(), &world).unwrap();
        let first = one.tokens.draw();
        let second = one.tokens.draw();
        let other = two.tokens.draw();
        assert_ne!(first, 0);
        assert_ne!(first, second, "a server's two seats");
        assert_ne!(first, other, "two servers' first seats");
        let mut rng = gamecraft_math::Rng::new(1);
        let mut follows = false;
        for _ in 0..1_000 {
            if rng.next_u64() | 1 == second {
                follows = true;
            }
        }
        assert!(!follows, "the second seat's token is the generator's");
        let seeded = SessionConfig {
            seed: Some(5),
            ..SessionConfig::default()
        };
        let mut server = NetServer::new(seeded, ServerConfig::default(), &world).unwrap();
        let mut expected = gamecraft_math::Rng::new(5);
        assert_eq!(server.tokens.draw(), expected.next_u64() | 1);
        server.with_tokens(crate::token::system_tokens());
        assert_ne!(server.tokens.draw(), expected.next_u64() | 1);
    }

    /// A connection whose hellos are refused stays for a better one until its fifth: then it
    /// is let go, and the host closes its socket. Until 2026-12-28 nothing counted them, and
    /// a connection could try tokens for as long as it liked.
    #[test]
    fn a_connection_is_let_go_after_five_hellos_refused() {
        let world = World::new("tokens", 1);
        let config = SessionConfig::default();
        let mut server = NetServer::new(config.clone(), ServerConfig::default(), &world).unwrap();
        let refused_hello = Hello {
            fingerprint: config.fingerprint,
            engine: config.engine.clone(),
            target: "native".into(),
            name: "x".into(),
            role: Role::Player,
            // No absent seat has this token: refused.
            token: 7,
        }
        .encode()
        .expect("a hello encodes");
        let conn = ClientId(1);
        server.connect(conn).unwrap();
        for refused in 1..MAX_REFUSED_HELLOS {
            server
                .receive(1, conn, &refused_hello, &world)
                .expect("the hello is a packet");
            server.send(1, &world, &BTreeMap::new());
            assert!(
                server.take_let_go().is_empty(),
                "the connection stays until the fifth: {refused}"
            );
        }
        server
            .receive(1, conn, &refused_hello, &world)
            .expect("the hello is a packet");
        server.send(1, &world, &BTreeMap::new());
        let let_go = server.take_let_go();
        assert_eq!(
            let_go.len(),
            1,
            "{let_go:?}; refused {}, direct {:?}, conns {:?}",
            server.stats().refused,
            server.direct.len(),
            server.conns.len()
        );
        assert_eq!(let_go[0].0, conn);
        assert!(let_go[0].1.contains("hellos were refused"), "{let_go:?}");
        assert!(server.take_let_go().is_empty(), "once");
        // The connection is gone; a new one counts from nothing.
        assert!(server.disconnect(conn).is_err(), "the connection is gone");
        server.connect(conn).unwrap();
        server
            .receive(1, conn, &refused_hello, &world)
            .expect("the hello is a packet");
        server.send(1, &world, &BTreeMap::new());
        assert!(
            server.take_let_go().is_empty(),
            "a new connection counts anew"
        );
    }

    #[test]
    fn a_client_seat_follows_the_server_s_word_and_no_other_seat_s() {
        let hello = Hello {
            fingerprint: 1,
            engine: "e".to_string(),
            target: "native".to_string(),
            name: "ana".to_string(),
            role: Role::Player,
            token: 0,
        };
        let mut client = NetClient::new(hello, World::new("m", 1)).unwrap();
        // Not seated: there is no seat to tell.
        assert!(
            client
                .apply(Message::Seat(SeatChange {
                    seat: 7,
                    role: Role::GameMaster,
                    entities: Vec::new(),
                }))
                .is_err()
        );
        let welcome = Welcome {
            seat: 7,
            token: 5,
            tick: 0,
            send_every_ticks: 3,
            role: Role::Player,
            owned: vec![EntityId(3)],
        };
        client.receive(&welcome.encode().unwrap()).unwrap();
        assert_eq!(client.stats().role_changes, 0);
        // Another seat's role is not this client's business: refused, and nothing changed.
        assert!(
            client
                .apply(Message::Seat(SeatChange {
                    seat: 8,
                    role: Role::GameMaster,
                    entities: Vec::new(),
                }))
                .is_err()
        );
        assert_eq!(client.welcome().unwrap().role, Role::Player);
        assert_eq!(client.stats().role_changes, 0);
        // Its own: the seat and what it plays follow.
        client
            .apply(Message::Seat(SeatChange {
                seat: 7,
                role: Role::GameMaster,
                entities: vec![EntityId(3), EntityId(9)],
            }))
            .unwrap();
        let welcome = client.welcome().unwrap();
        assert_eq!(
            (welcome.seat, welcome.role, welcome.owned.clone()),
            (7, Role::GameMaster, vec![EntityId(3), EntityId(9)])
        );
        assert_eq!(client.stats().role_changes, 1);
        assert_eq!(client.state_json()["seat_role"], "game_master");
        assert_eq!(client.state_json()["entities"], json!([3, 9]));

        // A notice the client holds already (sent again to a seat that returns) is kept once.
        let notice = Notice {
            until_tick: 480,
            text: "Back so soon?".to_string(),
            by_key: None,
            to: None,
            recipients: None,
            role: None,
            shown_at_s: 0.0,
            until_s: 8.0,
        };
        client
            .apply(Message::Notice(Box::new(notice.clone())))
            .unwrap();
        client.apply(Message::Notice(Box::new(notice))).unwrap();
        assert_eq!(
            client.messages_json(None),
            json!([{
                "text": "Back so soon?", "to": null, "recipients": null,
                "shown_at_s": 0.0, "until_s": 8.0, "until_tick": 480, "left_s": null,
            }])
        );
        assert_eq!(client.stats().notices_received, 1);
    }
}
