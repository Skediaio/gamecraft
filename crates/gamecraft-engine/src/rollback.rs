//! Rollback for a small session of peers (`docs/design/rollback.md`).
//!
//! Two to four peers, each a whole [`Session`] of the same world, exchange input records only.
//! Each tick a peer sends the others the records of the characters it plays for the ticks they
//! have not acknowledged; a record it has not received for a tick it must step is predicted as
//! the tick before (nothing is written: the simulation keeps its record); when the real record
//! arrives and differs, the snapshot before that tick is put back and the ticks since are
//! stepped again. The state hash of a tick every peer's input is known for (a *confirmed*
//! tick) travels with every packet and is compared, so a peer that parted from the others is
//! found at the first confirmed tick after it.
//!
//! A [`Rollback`] is the state of one peer, beside the session's simulation: the ring of
//! snapshots (the simulation whole after each tick, as `sim.undo` keeps a turn), the records
//! by tick, what it knows of the other peers, and what it counted. The frame itself
//! ([`frame`]) is the session's: `sim.step {ticks: 1}` runs it while a session is open, and
//! `sim.input` keeps its record with the peer for the tick it is for ([`Rollback::queue_input`]).

use std::collections::{BTreeMap, VecDeque};

use gamecraft_sim::{Input, Sim};
use gamecraft_world::{EntityId, World};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::CommandError;
use crate::session::Session;
use crate::triggers;

/// The fewest peers of a session.
pub const MIN_PEERS: usize = 2;
/// The most peers of a session (GGPO's `GGPO_MAX_PLAYERS`): every peer sends every other, so
/// the links grow with the square of it, and every peer simulates the whole world.
pub const MAX_PEERS: usize = 4;

/// The ticks a peer's own input is delayed by default (GGPO's frame delay): an input sampled
/// at tick *t* is for tick *t + 1 + INPUT_DELAY_TICKS*, which gives it two ticks to reach the
/// others before its tick on a short link.
pub const INPUT_DELAY_TICKS: u8 = 2;
/// The most a session may delay its input.
pub const MAX_INPUT_DELAY_TICKS: u8 = 8;

/// The most ticks a late input may be behind the tick a peer is at (GGPO's
/// `MAX_PREDICTION_FRAMES`): the depth of a rollback, and how far a peer runs ahead of
/// another's known inputs before it waits (the prediction barrier). 8 is 133 ms at sixty
/// ticks a second.
pub const ROLLBACK_WINDOW_TICKS: u64 = 8;

/// The most ticks one frame steps again: one rollback a frame, of at most the window.
pub const RESIM_BUDGET_TICKS: u64 = ROLLBACK_WINDOW_TICKS;

/// The snapshots a peer keeps: the simulation after each of its last ticks, the tick it is
/// at included. A rollback to tick *u* needs the snapshot of *u − 1*, and *u* is at most the
/// window behind, so the window and two are enough (GGPO keeps `MAX_PREDICTION_FRAMES + 2`).
pub const RING_TICKS: usize = ROLLBACK_WINDOW_TICKS as usize + 2;

/// How many ticks a peer keeps the hashes of the ticks it hashed, for a peer's hash that
/// comes a round trip late: a second.
pub const HASH_KEEP_TICKS: u64 = 60;

/// The most ticks of input one packet carries (GGPO's input queue): a peer that has not
/// acknowledged for longer is beyond the barrier anyway.
pub const MAX_INPUT_TICKS_PER_PACKET: u64 = 128;

/// The ticks a peer keeps the records of its confirmed ticks for, for a peer that joins
/// late: ten minutes at sixty ticks a second. Past it the records are not kept and a late
/// join is refused, naming the tick.
pub const MAX_LATE_JOIN_TICKS: u64 = 36_000;

/// Whether the records of tick `tick` are kept for a late join.
pub fn log_keeps(tick: u64) -> bool {
    tick <= MAX_LATE_JOIN_TICKS
}

/// The settings of a session, the same on every peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RollbackSettings {
    /// How many peers the session has, 2 to [`MAX_PEERS`].
    pub peers: u8,
    /// The ticks a peer's own input is delayed by, 0 to [`MAX_INPUT_DELAY_TICKS`].
    pub input_delay_ticks: u8,
}

impl Default for RollbackSettings {
    fn default() -> RollbackSettings {
        RollbackSettings {
            peers: MIN_PEERS as u8,
            input_delay_ticks: INPUT_DELAY_TICKS,
        }
    }
}

impl RollbackSettings {
    /// Whether the settings are ones the engine knows; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_PEERS..=MAX_PEERS).contains(&usize::from(self.peers)) {
            return Err(format!(
                "`peers` is {}; a session of peers has {} to {}",
                self.peers, MIN_PEERS, MAX_PEERS
            ));
        }
        if self.input_delay_ticks > MAX_INPUT_DELAY_TICKS {
            return Err(format!(
                "`input_delay_ticks` is {}; it must be 0 to {MAX_INPUT_DELAY_TICKS}",
                self.input_delay_ticks
            ));
        }
        Ok(())
    }
}

/// The record of one character for one tick: the whole record, as `sim.input` left it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityInput {
    /// The character.
    pub entity: EntityId,
    /// Its record.
    pub input: Input,
}

/// The records of a tick that differ from the tick before; a character left out keeps its
/// record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TickInputs {
    /// The tick.
    pub tick: u64,
    /// The records that changed, in id order.
    pub records: Vec<EntityInput>,
}

/// The state hash of a confirmed tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmedHash {
    /// The tick.
    pub tick: u64,
    /// The state hash after it.
    pub hash: u64,
}

/// What a peer sends another every frame (`docs/design/rollback.md`, *What a peer sends*).
/// Read from any bytes whatever by the host's transport (`gamecraft-net`'s `rollback`): a
/// packet that is not one is refused there, never a panic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerPacket {
    /// The tick the sender has stepped to: every tick up to it is known, changed or not.
    pub tick: u64,
    /// The newest tick of the receiver's inputs the sender holds, records of ticks to come
    /// included: the receiver sends nothing older again.
    pub ack: u64,
    /// The sender's records for the ticks the receiver has not acknowledged: only the ticks
    /// whose records differ from the tick before, in tick order.
    pub inputs: Vec<TickInputs>,
    /// The sender's newest confirmed tick and the hash of it, once there is one.
    pub confirmed: Option<ConfirmedHash>,
}

/// A difference found between two peers' hashes of one confirmed tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desync {
    /// The tick.
    pub tick: u64,
    /// The peer whose hash differed from this peer's.
    pub peer: usize,
    /// This peer's hash.
    pub mine: u64,
    /// The other's.
    pub theirs: u64,
}

/// The rollback of one frame: the tick stepped again from, and how many ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resimulation {
    /// The first tick stepped again.
    pub to_tick: u64,
    /// The ticks stepped again.
    pub ticks: u64,
}

/// What a peer counted (its `net.profile`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RollbackStats {
    /// The frames that stepped a tick.
    pub frames: u64,
    /// The ticks stepped while some peer's input for them was not known.
    pub predicted_ticks: u64,
    /// The frames that rolled back.
    pub rollbacks: u64,
    /// The ticks stepped again after a rollback.
    pub resimulated_ticks: u64,
    /// The records that came for a tick already stepped.
    pub late_inputs: u64,
    /// The hashes of confirmed ticks compared with a peer's.
    pub hash_checks: u64,
    /// Those that were equal.
    pub hash_matched: u64,
    /// A peer's hash of a tick this peer no longer holds: late, not wrong.
    pub hash_unverified: u64,
    /// The packets sent and received.
    pub packets_sent: u64,
    /// The packets received.
    pub packets_received: u64,
    /// The packets that were not a peer's packet.
    pub bad_packets: u64,
    /// The packets of a tick a newer packet covered already.
    pub stale_packets: u64,
    /// The ticks a late joiner stepped again from the records of the confirmed ticks.
    pub catch_up_ticks: u64,
}

/// What this peer knows of one other peer.
#[derive(Clone, Debug)]
struct Link {
    joined: bool,
    /// Told by the host that the peer left: its characters keep their records and nothing
    /// waits for it.
    left: bool,
    entities: Vec<EntityId>,
    /// The newest tick of its inputs known here.
    known_tick: Option<u64>,
    /// The newest tick of this peer's inputs it acknowledged: the newest it holds, records
    /// of ticks to come included.
    acked_tick: Option<u64>,
    /// Its newest confirmed tick, as it told it.
    confirmed_tick: Option<u64>,
    /// Its hashes by tick, those not compared yet.
    hashes: BTreeMap<u64, u64>,
    /// Its records by tick that differ from the tick before, within the ring.
    changes: BTreeMap<u64, Vec<EntityInput>>,
}

impl Link {
    fn new() -> Link {
        Link {
            joined: false,
            left: false,
            entities: Vec::new(),
            known_tick: None,
            acked_tick: None,
            confirmed_tick: None,
            hashes: BTreeMap::new(),
            changes: BTreeMap::new(),
        }
    }
}

/// The characters in id order that are characters standing on their own: what a peer plays
/// one of. The rule the server seats by (`gamecraft-net`'s `NetServer::claim`).
fn characters(world: &World) -> Vec<EntityId> {
    world
        .entities()
        .filter(|entity| entity.character().is_some() && entity.parent.is_none())
        .map(|entity| entity.id)
        .collect()
}

/// The characters a peer plays by default: the `seat`-th character in id order. Every peer
/// finds the same roster by itself (the opener takes the first, each joiner the next); a peer
/// that would play another names `entities`.
fn default_own(world: &World, seat: usize) -> Result<Vec<EntityId>, String> {
    characters(world)
        .get(seat)
        .map(|id| vec![*id])
        .ok_or_else(|| {
            format!(
                "no character is free for seat {seat}: the world has fewer characters standing \
                 on their own than peers; name `entities`, or add characters"
            )
        })
}

/// Whether `own` are characters standing on their own, each once.
fn check_own(world: &World, own: &[EntityId]) -> Result<(), String> {
    for (index, id) in own.iter().enumerate() {
        if own.iter().take(index).any(|other| other == id) {
            return Err(format!("`entities` names entity {id} twice"));
        }
        match world.entity(*id) {
            Some(entity) if entity.character().is_none() => {
                return Err(format!(
                    "entity {id} has no `character` component, so a peer cannot play it; a \
                     peer plays characters (a vehicle is driven through its driver's record)"
                ));
            }
            Some(entity) if entity.parent.is_some() => {
                return Err(format!(
                    "entity {id} hangs under another entity (a part of a body), so no peer \
                     plays it"
                ));
            }
            Some(_) => {}
            None => return Err(format!("entity {id} is not in the world")),
        }
    }
    Ok(())
}

/// What a peer keeps of a tick it stepped: the simulation as it stood after it, and the
/// variables the scripts of its triggers changed since their `var` events last ran (the
/// play log's `pending_vars`), which the frame after it fires. A rollback puts both back, so
/// that the ticks stepped again run the same events on this peer as on every other.
#[derive(Clone, Debug)]
struct Snapshot {
    tick: u64,
    sim: Sim,
    pending_vars: Vec<String>,
}

/// The state of one peer of a rollback session beside its session's simulation (see the
/// module docs). Made by [`Session::open_rollback`] or [`Session::join_rollback`].
#[derive(Clone, Debug)]
pub struct Rollback {
    settings: RollbackSettings,
    seat: usize,
    own: Vec<EntityId>,
    /// This peer's records by tick that differ from the tick before: what `sim.input` kept
    /// for tick *t + 1 + d*.
    own_changes: BTreeMap<u64, Vec<EntityInput>>,
    links: Vec<Link>,
    /// What it keeps of each of its last [`RING_TICKS`] ticks ([`Snapshot`]), oldest first:
    /// the state at tick 0 first while the run is young.
    ring: VecDeque<Snapshot>,
    /// The state hashes of ticks, by tick, for the last [`HASH_KEEP_TICKS`].
    hashes: BTreeMap<u64, u64>,
    /// The newest confirmed tick and its hash, once there is one.
    confirmed: Option<ConfirmedHash>,
    /// The records each of the last ticks stepped with, by tick (what [`Rollback::inputs_for`]
    /// gave and the tick ran on), from the oldest snapshot on: what the log is made of.
    stepped: BTreeMap<u64, Vec<EntityInput>>,
    /// The records of every confirmed tick, by tick, while [`log_keeps`] them: a confirmed
    /// tick cannot change, so a peer that joins late steps them from tick 0 and lands on the
    /// same state ([`Session::rollback_catch_up`]). Only ticks with a record are listed.
    log: BTreeMap<u64, Vec<EntityInput>>,
    inbox: Vec<(usize, PeerPacket)>,
    outbox: Vec<(usize, PeerPacket)>,
    stats: RollbackStats,
    desync: Option<Desync>,
    last_rollback: Option<Resimulation>,
}

/// Whether a packet was one a newer packet covered already.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stale {
    No,
    Yes,
}

impl Rollback {
    /// The peer `seat` of a session of `settings` over the running `world`, at tick 0, playing
    /// `own` or the default.
    fn seated(
        settings: RollbackSettings,
        seat: usize,
        world: &World,
        own: Option<Vec<EntityId>>,
        sim: &Sim,
        pending_vars: Vec<String>,
    ) -> Result<Rollback, String> {
        settings.validate()?;
        if usize::from(settings.peers) <= seat {
            return Err(format!(
                "seat {seat} is no seat of a session of {} peers",
                settings.peers
            ));
        }
        let own = match own {
            Some(own) if own.is_empty() => {
                return Err(format!(
                    "seat {seat} plays no character; name `entities`, or add a character to \
                     the world"
                ));
            }
            Some(own) => {
                check_own(world, &own)?;
                own
            }
            None => default_own(world, seat)?,
        };
        let mut links: Vec<Link> = Vec::new();
        for _ in 0..settings.peers {
            links.push(Link::new());
        }
        if let Some(link) = links.get_mut(seat) {
            link.joined = true;
            link.entities = own.clone();
        }
        let mut ring = VecDeque::new();
        ring.push_back(Snapshot {
            tick: sim.tick(),
            sim: sim.clone(),
            pending_vars,
        });
        Ok(Rollback {
            settings,
            seat,
            own,
            own_changes: BTreeMap::new(),
            links,
            ring,
            hashes: BTreeMap::new(),
            confirmed: None,
            stepped: BTreeMap::new(),
            log: BTreeMap::new(),
            inbox: Vec::new(),
            outbox: Vec::new(),
            stats: RollbackStats::default(),
            desync: None,
            last_rollback: None,
        })
    }

    /// Peer 0, the opener: a session of `settings` over the running `world`, playing `own`.
    pub fn open(
        settings: RollbackSettings,
        world: &World,
        own: Option<Vec<EntityId>>,
        sim: &Sim,
        pending_vars: Vec<String>,
    ) -> Result<Rollback, String> {
        Rollback::seated(settings, 0, world, own, sim, pending_vars)
    }

    /// A peer that joins: seat `seat` (1 to `peers − 1`) of a session of `settings`.
    pub fn join(
        settings: RollbackSettings,
        seat: usize,
        world: &World,
        own: Option<Vec<EntityId>>,
        sim: &Sim,
        pending_vars: Vec<String>,
    ) -> Result<Rollback, String> {
        if seat == 0 {
            return Err("seat 0 opens the session; a peer that joins takes a seat from 1".into());
        }
        Rollback::seated(settings, seat, world, own, sim, pending_vars)
    }

    /// The settings.
    pub fn settings(&self) -> RollbackSettings {
        self.settings
    }

    /// This peer's seat.
    pub fn seat(&self) -> usize {
        self.seat
    }

    /// The characters this peer plays.
    pub fn own(&self) -> &[EntityId] {
        &self.own
    }

    /// Whether this peer plays `id`.
    pub fn owns(&self, id: EntityId) -> bool {
        self.own.contains(&id)
    }

    /// What was counted.
    pub fn stats(&self) -> &RollbackStats {
        &self.stats
    }

    /// The first difference found between this peer's hash of a confirmed tick and another's.
    pub fn desync(&self) -> Option<Desync> {
        self.desync
    }

    /// The tick this peer stepped to.
    pub fn tick(&self) -> u64 {
        self.ring.back().map_or(0, |kept| kept.tick)
    }

    /// The newest tick every peer's input is known for, once all the peers joined.
    pub fn confirmed_tick(&self) -> Option<u64> {
        self.confirmed.map(|confirmed| confirmed.tick)
    }

    /// The newest confirmed tick with the state hash of it: what a late joiner replays to.
    pub fn confirmed(&self) -> Option<ConfirmedHash> {
        self.confirmed
    }

    /// The records of the confirmed ticks from `from_tick` on, in tick order, for a late
    /// joiner ([`Session::rollback_catch_up`]). Empty before the first confirmed tick, and
    /// from a tick past [`MAX_LATE_JOIN_TICKS`] (nothing is kept there: a join is refused).
    pub fn log_since(&self, from_tick: u64) -> Vec<TickInputs> {
        self.log_chunk(from_tick, usize::MAX)
    }

    /// [`Rollback::log_since`] with at most `most` entries: a chunk of the log.
    pub fn log_chunk(&self, from_tick: u64, most: usize) -> Vec<TickInputs> {
        if from_tick > MAX_LATE_JOIN_TICKS {
            return Vec::new();
        }
        self.log
            .range(from_tick..)
            .take(most)
            .map(|(tick, records)| TickInputs {
                tick: *tick,
                records: records.clone(),
            })
            .collect()
    }

    /// The newest tick the log holds, once it holds one.
    pub fn log_last_tick(&self) -> Option<u64> {
        self.log.last_key_value().map(|(tick, _)| *tick)
    }

    /// Whether a peer may still join this session late: the records are kept to
    /// [`MAX_LATE_JOIN_TICKS`], and a session that ran past them has none to give.
    pub fn late_join_open(&self) -> Result<(), String> {
        let tick = self.confirmed.map_or(0, |kept| kept.tick);
        if log_keeps(tick) {
            return Ok(());
        }
        Err(format!(
            "this session ran to tick {tick}, past the {MAX_LATE_JOIN_TICKS} ticks whose \
             records a peer keeps for one that joins late (ten minutes); nobody can join it \
             late any more"
        ))
    }

    /// Says the peer `seat`'s inputs are known through `tick` after a late join's replay: its
    /// records of every tick to there were stepped, so this peer acknowledges them, and they
    /// are final as far as that.
    pub(crate) fn known_through(&mut self, seat: usize, tick: u64) -> Result<(), String> {
        let link = self
            .links
            .get_mut(seat)
            .ok_or_else(|| format!("seat {seat} is no seat of this session"))?;
        if seat == self.seat {
            return Err("this peer's own seat is known through what it stepped".into());
        }
        let stepped_to = tick.saturating_sub(1 + u64::from(self.settings.input_delay_ticks));
        link.known_tick = Some(
            link.known_tick
                .map_or(stepped_to, |known| known.max(stepped_to)),
        );
        link.joined = true;
        Ok(())
    }

    /// The late join's replay ended on the hash it was told: the confirmed tick is the head's.
    fn caught_up(&mut self, head: ConfirmedHash) {
        self.confirmed = Some(head);
        self.hashes.insert(head.tick, head.hash);
        self.stats.catch_up_ticks = self.stats.catch_up_ticks.saturating_add(head.tick);
    }

    /// Notes what `tick` stepped with, for the log once the tick is confirmed.
    fn note_stepped(&mut self, tick: u64, inputs: &[EntityInput]) {
        if !inputs.is_empty() {
            self.stepped.insert(tick, inputs.to_vec());
        }
    }

    /// Keeps the last [`RING_TICKS`] snapshots.
    fn trim_ring(&mut self) {
        while self.ring.len() > RING_TICKS {
            if self.ring.pop_front().is_none() {
                break;
            }
        }
    }

    /// The newest tick of the peer `peer`'s inputs this peer holds, records of ticks to come
    /// included: what it acknowledges.
    fn held_of(&self, peer: usize) -> u64 {
        self.links.get(peer).map_or(0, |link| {
            link.known_tick
                .unwrap_or(0)
                .max(link.changes.keys().next_back().copied().unwrap_or(0))
        })
    }

    /// The newest tick the peer `peer`'s inputs are final for: a packet that says it stepped
    /// to tick *t* carries every record its sender kept for the ticks up to *t + 1 + d* (its
    /// input delay), and the sender keeps none for a tick once it is at *t + 1 + d* itself. A
    /// tick beyond it without a record is not known: the peer may still send one.
    fn final_tick(&self, peer: usize) -> u64 {
        self.links.get(peer).map_or(0, |link| {
            link.known_tick.map_or(0, |known| {
                known.saturating_add(1 + u64::from(self.settings.input_delay_ticks))
            })
        })
    }

    /// The peers a step of `tick` waits for: those not joined (nor left), and those whose
    /// inputs are final only beyond the window behind it. A peer that sent nothing yet is
    /// final for tick 0: nothing is to be known before the first tick.
    pub fn waiting_for(&self, tick: u64) -> Vec<usize> {
        self.links
            .iter()
            .enumerate()
            .filter(|(seat, link)| {
                *seat != self.seat
                    && !link.left
                    && (!link.joined
                        || self.final_tick(*seat).saturating_add(ROLLBACK_WINDOW_TICKS) < tick)
            })
            .map(|(seat, _)| seat)
            .collect()
    }

    /// The seat of the peer that plays `id`, if another does.
    pub fn peer_of(&self, id: EntityId) -> Option<usize> {
        self.links
            .iter()
            .enumerate()
            .find(|(seat, link)| *seat != self.seat && link.entities.contains(&id))
            .map(|(seat, _)| seat)
    }

    /// Another peer joined the session, as the host heard its handshake: seat `seat` plays
    /// `entities`, or else the seat-th character (the default every peer finds by itself);
    /// the answer is what it plays.
    pub fn peer_joined(
        &mut self,
        seat: usize,
        entities: Option<Vec<EntityId>>,
        world: &World,
    ) -> Result<Vec<EntityId>, String> {
        let Some(link) = self.links.get(seat) else {
            return Err(format!(
                "seat {seat} is no seat of a session of {} peers",
                self.settings.peers
            ));
        };
        if seat == self.seat {
            return Err(format!("seat {seat} is this peer's own"));
        }
        if link.joined {
            return Err(format!("seat {seat} joined already"));
        }
        let own = match entities {
            Some(own) => {
                check_own(world, &own)?;
                if own.is_empty() {
                    return Err(format!(
                        "seat {seat} plays no character; name its `entities`, or add a \
                         character to the world"
                    ));
                }
                own
            }
            None => default_own(world, seat)?,
        };
        for (other, link) in self.links.iter().enumerate() {
            if other != seat && link.entities.iter().any(|id| own.contains(id)) {
                let taken = link
                    .entities
                    .iter()
                    .find(|id| own.contains(id))
                    .map_or_else(|| "a character".to_owned(), |id| format!("entity {id}"));
                return Err(format!(
                    "seat {seat} would play {taken}, which seat {other} plays; name other \
                     `entities`"
                ));
            }
        }
        let link = self
            .links
            .get_mut(seat)
            .ok_or_else(|| format!("no seat {seat}"))?;
        link.joined = true;
        link.left = false;
        link.entities = own;
        Ok(link.entities.clone())
    }

    /// Another peer left the session, as the host heard it: its characters keep their records,
    /// nothing more waits for it, and its seat is not given again.
    pub fn peer_left(&mut self, seat: usize) -> Result<(), String> {
        let link = self
            .links
            .get_mut(seat)
            .ok_or_else(|| format!("seat {seat} is no seat of this session"))?;
        if seat == self.seat {
            return Err("this peer's own seat leaves with net.leave".into());
        }
        link.left = true;
        Ok(())
    }

    /// The tick a peer's input sampled when the simulation is at `tick` is for: the next tick
    /// and the delay.
    pub fn input_tick(&self, tick: u64) -> u64 {
        tick.saturating_add(1 + u64::from(self.settings.input_delay_ticks))
    }

    /// Keeps `record` as this peer's input for `id` for the tick `for_tick` (`sim.input` in a
    /// session: the tick the command ran at, plus one and the delay). A record for a character
    /// that is not this peer's is an error.
    pub fn queue_input(
        &mut self,
        for_tick: u64,
        id: EntityId,
        record: Input,
        base: &Input,
    ) -> Result<(), String> {
        if !self.owns(id) {
            let who = self
                .peer_of(id)
                .map(|seat| format!("peer {seat} plays it"))
                .unwrap_or_else(|| "nobody does: the world's own (its behaviour) moves it".into());
            return Err(format!(
                "entity {id} is not played by this peer (seat {}): {who}. In a session of \
                 peers sim.input drives the characters this peer plays; sim.state's `rollback` \
                 lists them under `own`",
                self.seat
            ));
        }
        // A record that is what the tick would have anyway (`base`: the record the handler
        // patched, kept for a later tick or stored in the simulation) is no change: the
        // receiver steps the tick on the record of the tick before, as it does without a
        // packet of it.
        if &record == base {
            return Ok(());
        }
        let tick_changes = self.own_changes.entry(for_tick).or_default();
        match tick_changes.iter_mut().find(|change| change.entity == id) {
            Some(change) => change.input = record,
            None => tick_changes.push(EntityInput {
                entity: id,
                input: record,
            }),
        }
        tick_changes.sort_by_key(|change| change.entity);
        Ok(())
    }

    /// The record a further `sim.input` for `id` patches at the tick `tick` (the tick the
    /// simulation is at): the newest this peer kept for a tick still to step, else the one
    /// the simulation stores, as `sim.input` patches it outside a session (its presses
    /// spent by the ticks that ran). With an input delay a record kept for a later tick is
    /// the base, as the intent of the player goes on from what they last asked; a press it
    /// carries is still on in it. `None` when nothing is kept for a later tick.
    pub fn kept_input(&self, id: EntityId, tick: u64) -> Option<&Input> {
        self.own_changes
            .range((tick.saturating_add(1))..)
            .rev()
            .find_map(|(_, changes)| changes.iter().find(|change| change.entity == id))
            .map(|change| &change.input)
    }

    /// A packet from the peer `peer` arrived; it is read at the next frame.
    pub fn push_inbox(&mut self, peer: usize, packet: PeerPacket) {
        self.inbox.push((peer, packet));
    }

    /// Bytes came off the link of the peer `peer` that were not a packet at all (the host's
    /// transport refused them before they were read): counted as received and bad, and
    /// nothing else happens.
    pub fn refuse_packet(&mut self) {
        self.stats.packets_received = self.stats.packets_received.saturating_add(1);
        self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
    }

    /// The packets to send since the last look, each with the peer it is for.
    pub fn take_outbox(&mut self) -> Vec<(usize, PeerPacket)> {
        std::mem::take(&mut self.outbox)
    }

    /// Everything the peer knows, as `sim.state` and `net.state` show it (AGENTS.md rule 4).
    pub fn json(&self) -> Value {
        let links: Vec<Value> = self
            .links
            .iter()
            .enumerate()
            .map(|(seat, link)| {
                json!({
                    "seat": seat,
                    "joined": link.joined,
                    "left": link.left,
                    "entities": link.entities.iter().map(|id| id.0).collect::<Vec<u64>>(),
                    "known_tick": link.known_tick,
                    "acked_tick": link.acked_tick,
                    "confirmed_tick": link.confirmed_tick,
                })
            })
            .collect();
        let waiting = self.waiting_for(self.tick().saturating_add(1));
        json!({
            "seat": self.seat,
            "peers": self.settings.peers,
            "input_delay_ticks": self.settings.input_delay_ticks,
            "window_ticks": ROLLBACK_WINDOW_TICKS,
            "tick": self.tick(),
            "confirmed_tick": self.confirmed_tick(),
            "own": self.own.iter().map(|id| id.0).collect::<Vec<u64>>(),
            "links": links,
            "waiting_for": waiting,
            "predicted_ticks": self.stats.predicted_ticks,
            "rollbacks": self.stats.rollbacks,
            "resimulated_ticks": self.stats.resimulated_ticks,
            "late_inputs": self.stats.late_inputs,
            "catch_up_ticks": self.stats.catch_up_ticks,
            "log_kept_to_tick": self.log.last_key_value().map_or(0, |(tick, _)| *tick),
            "last_rollback": self.last_rollback.map(|last| json!({
                "to_tick": last.to_tick,
                "ticks": last.ticks,
            })),
            "hash_checks": self.stats.hash_checks,
            "hash_matched": self.stats.hash_matched,
            "hash_unverified": self.stats.hash_unverified,
            "desync": self.desync.map(|desync| json!({
                "tick": desync.tick,
                "peer": desync.peer,
                "mine": crate::journal::hash_text(desync.mine),
                "theirs": crate::journal::hash_text(desync.theirs),
            })),
            "frames": self.stats.frames,
            "packets_sent": self.stats.packets_sent,
            "packets_received": self.stats.packets_received,
            "bad_packets": self.stats.bad_packets,
            "stale_packets": self.stats.stale_packets,
        })
    }

    /// Reads the inbox and returns the first tick whose real input differs from what was
    /// stepped, if any. A bad packet is counted and dropped: never a panic.
    fn read_inbox(&mut self) -> Option<u64> {
        let inbox = std::mem::take(&mut self.inbox);
        let mut first_bad: Option<u64> = None;
        for (peer, packet) in inbox {
            self.stats.packets_received = self.stats.packets_received.saturating_add(1);
            match self.take_packet(peer, packet) {
                Ok((Stale::No, bad)) => {
                    if let Some(bad) = bad {
                        first_bad = Some(first_bad.map_or(bad, |known: u64| known.min(bad)));
                    }
                }
                Ok((Stale::Yes, _)) => {
                    self.stats.stale_packets = self.stats.stale_packets.saturating_add(1);
                }
                Err(_) => {
                    self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
                }
            }
        }
        first_bad
    }

    /// Reads one packet. Every check comes before anything is taken. `Ok` tells whether the
    /// packet was stale (a newer one covered it already) and, when it was not, the first tick
    /// it carries a differing late record for.
    fn take_packet(
        &mut self,
        peer: usize,
        packet: PeerPacket,
    ) -> Result<(Stale, Option<u64>), String> {
        if peer == self.seat {
            return Err("a peer's own packet came back to it".into());
        }
        let tick = self.tick();
        let Some(link) = self.links.get(peer) else {
            return Err(format!("seat {peer} is no seat of this session"));
        };
        if !link.joined {
            return Err(format!("seat {peer} did not join, yet sent a packet"));
        }
        if let Some(known) = link.known_tick
            && packet.tick <= known
        {
            return Ok((Stale::Yes, None));
        }
        if packet.inputs.len() as u64 > MAX_INPUT_TICKS_PER_PACKET {
            return Err(format!(
                "the packet carries {} ticks of input; at most {MAX_INPUT_TICKS_PER_PACKET}",
                packet.inputs.len()
            ));
        }
        // The sender holds the records this peer kept for the ticks to come too (its
        // acknowledgement reaches this peer's input delay), but nothing beyond.
        if packet.ack > tick.saturating_add(1 + u64::from(self.settings.input_delay_ticks)) {
            return Err(format!(
                "the packet acknowledges tick {}, and this peer stepped to {tick}",
                packet.ack
            ));
        }
        let mut last: Option<u64> = None;
        for changes in &packet.inputs {
            // A peer sends the records it kept for the ticks to come too (its own input
            // delay), at most as far as its delay reaches.
            if changes.tick
                > packet
                    .tick
                    .saturating_add(1 + u64::from(self.settings.input_delay_ticks))
            {
                return Err(format!(
                    "the packet carries tick {} and says it stepped to {}",
                    changes.tick, packet.tick
                ));
            }
            if changes.tick == 0 {
                return Err("the packet carries tick 0, which no input is for".into());
            }
            if let Some(previous) = last
                && changes.tick <= previous
            {
                return Err(format!(
                    "the packet carries tick {} after {}",
                    changes.tick, previous
                ));
            }
            last = Some(changes.tick);
            let mut seen: Vec<EntityId> = Vec::new();
            for record in &changes.records {
                if !link.entities.contains(&record.entity) {
                    return Err(format!(
                        "the packet carries the record of entity {}, which seat {peer} does \
                         not play",
                        record.entity
                    ));
                }
                if seen.contains(&record.entity) {
                    return Err(format!(
                        "the packet carries the record of entity {} twice for tick {}",
                        record.entity, changes.tick
                    ));
                }
                seen.push(record.entity);
            }
        }
        if let Some(confirmed) = packet.confirmed
            && confirmed.tick > packet.tick
        {
            return Err(format!(
                "the packet confirms tick {} and says it stepped to {}",
                confirmed.tick, packet.tick
            ));
        }
        // Every check passed: the packet is taken.
        let since = link.known_tick;
        let mut first_bad: Option<u64> = None;
        let mut taken: Vec<(u64, Vec<EntityInput>)> = Vec::new();
        for changes in packet.inputs {
            // A record this peer holds already (a packet repeats what was not acknowledged)
            // changes nothing. One for a tick already stepped, not held, is late: it counts,
            // and when it differs from what the tick stepped with it asks for a rollback. What
            // the tick stepped with is the record the simulation stored after the tick before;
            // a character whose record was never written stepped idle, and any record come for
            // it differs from that.
            let new = since.is_none_or(|since| changes.tick > since)
                && !link.changes.contains_key(&changes.tick);
            if new && changes.tick <= tick {
                self.stats.late_inputs = self
                    .stats
                    .late_inputs
                    .saturating_add(u64::try_from(changes.records.len()).unwrap_or(u64::MAX));
                if let Some(kept) = self.snapshot(changes.tick.saturating_sub(1))
                    && changes.records.iter().any(|record| {
                        kept.sim
                            .input(record.entity)
                            .is_none_or(|input| *input != record.input)
                    })
                {
                    first_bad =
                        Some(first_bad.map_or(changes.tick, |bad: u64| bad.min(changes.tick)));
                }
            }
            if new {
                taken.push((changes.tick, changes.records));
            }
        }
        let confirmed = packet.confirmed;
        let oldest = self.oldest_tick();
        let hashes_from = tick.saturating_sub(HASH_KEEP_TICKS);
        let link = self
            .links
            .get_mut(peer)
            .ok_or_else(|| format!("no seat {peer}"))?;
        for (tick, records) in taken {
            link.changes.insert(tick, records);
        }
        link.known_tick = Some(packet.tick);
        link.acked_tick = Some(packet.ack);
        if let Some(confirmed) = confirmed {
            link.confirmed_tick = Some(confirmed.tick);
            link.hashes.entry(confirmed.tick).or_insert(confirmed.hash);
        }
        link.changes.retain(|kept, _| *kept > oldest);
        link.hashes.retain(|kept, _| *kept >= hashes_from);
        // A hash the peer told that this peer holds the tick of is compared now.
        let with_mine: Vec<(u64, u64, u64)> = link
            .hashes
            .iter()
            .filter_map(|(kept, theirs)| self.hashes.get(kept).map(|mine| (*kept, *mine, *theirs)))
            .collect();
        for (kept, mine, theirs) in with_mine {
            if let Some(link) = self.links.get_mut(peer) {
                link.hashes.remove(&kept);
            }
            self.compared(kept, peer, mine, theirs);
        }
        Ok((Stale::No, first_bad))
    }

    /// Notes a comparison of this peer's hash `mine` of `tick` with `theirs` of `peer`.
    fn compared(&mut self, tick: u64, peer: usize, mine: u64, theirs: u64) {
        self.stats.hash_checks = self.stats.hash_checks.saturating_add(1);
        if mine == theirs {
            self.stats.hash_matched = self.stats.hash_matched.saturating_add(1);
            return;
        }
        if self.desync.is_none() {
            self.desync = Some(Desync {
                tick,
                peer,
                mine,
                theirs,
            });
        }
    }

    /// The tick of the oldest snapshot kept.
    fn oldest_tick(&self) -> u64 {
        self.ring.front().map_or(0, |kept| kept.tick)
    }

    /// The snapshot of `tick`, while the ring holds it.
    fn snapshot(&self, tick: u64) -> Option<&Snapshot> {
        self.ring.iter().find(|kept| kept.tick == tick)
    }

    /// What is kept of `tick`, to put back (a clone, which becomes the running one). `None`
    /// for a tick the ring no longer holds.
    fn snapshot_clone(&self, tick: u64) -> Option<Snapshot> {
        self.snapshot(tick).cloned()
    }

    /// The state hash of `tick`, from the cache or the snapshot; `None` for a tick the ring
    /// no longer holds and the cache forgot.
    fn hash_of(&mut self, tick: u64) -> Option<u64> {
        if let Some(hash) = self.hashes.get(&tick) {
            return Some(*hash);
        }
        let hash = self.snapshot(tick).map(|kept| kept.sim.state_hash())?;
        self.hashes.insert(tick, hash);
        Some(hash)
    }

    /// Forgets what no rollback can need again: the records of ticks before the oldest
    /// snapshot, and the hashes older than a second.
    fn forget_before(&mut self, tick: u64) {
        let oldest = self.oldest_tick();
        self.own_changes.retain(|kept, _| *kept > oldest);
        self.stepped.retain(|kept, _| *kept >= oldest);
        for link in &mut self.links {
            link.changes.retain(|kept, _| *kept > oldest);
            let hashes_from = tick.saturating_sub(HASH_KEEP_TICKS);
            link.hashes.retain(|kept, _| *kept >= hashes_from);
        }
        let hashes_from = tick.saturating_sub(HASH_KEEP_TICKS);
        self.hashes.retain(|kept, _| *kept >= hashes_from);
    }

    /// Before tick `tick` steps: the inbox is read and the barrier is checked. `Err` names the
    /// peers a step waits for; `Ok(Some(u))` asks for a rollback to `u` first (the snapshot of
    /// `u − 1` is put back and `u..` stepped again).
    pub(crate) fn before_step(&mut self, tick: u64) -> Result<Option<u64>, CommandError> {
        let first_bad = self.read_inbox();
        let waiting = self.waiting_for(tick);
        if !waiting.is_empty() {
            let peers: Vec<String> = waiting
                .iter()
                .map(|seat| {
                    let link = self.links.get(*seat);
                    // A peer that joined and sent nothing yet is final for tick 0.
                    let final_tick = link
                        .filter(|link| link.joined)
                        .map(|_| self.final_tick(*seat));
                    match final_tick {
                        Some(final_tick) => format!(
                            "peer {seat} (its inputs are final to tick {final_tick}, {} of \
                             {ROLLBACK_WINDOW_TICKS} ticks back)",
                            tick.saturating_sub(final_tick)
                        ),
                        None => format!("peer {seat} (not joined)"),
                    }
                })
                .collect();
            return Err(CommandError::Failed(format!(
                "this peer is at tick {} and waits for {}: no step goes further than the \
                 rollback window of {ROLLBACK_WINDOW_TICKS} ticks; the peer's packets come \
                 with the next frames (sim.step again), or net.leave ends the session",
                tick.saturating_sub(1),
                peers.join(", ")
            )));
        }
        Ok(first_bad)
    }

    /// The records of `tick` to write before it steps: this peer's own and every peer's that
    /// came. A peer whose input for the tick is not known predicts: nothing is written.
    pub(crate) fn inputs_for(&self, tick: u64) -> Vec<EntityInput> {
        let mut out: Vec<EntityInput> = Vec::new();
        if let Some(own) = self.own_changes.get(&tick) {
            out.extend(own.iter().cloned());
        }
        for link in &self.links {
            if let Some(changes) = link.changes.get(&tick) {
                out.extend(changes.iter().cloned());
            }
        }
        out
    }

    /// Whether the tick about to step is predicted for some peer.
    pub(crate) fn is_predicted(&self, tick: u64) -> bool {
        self.links.iter().enumerate().any(|(seat, link)| {
            seat != self.seat
                && link.joined
                && !link.left
                && self.final_tick(seat) < tick
                && !link.changes.contains_key(&tick)
        })
    }

    /// A rollback to `from` was asked: the snapshots of `from` on go, and their hashes.
    pub(crate) fn begin_rollback(&mut self, from: u64) {
        self.ring.retain(|kept| kept.tick < from);
        self.stepped.retain(|kept, _| *kept < from);
        self.hashes.retain(|tick, _| *tick < from);
        for link in &mut self.links {
            link.hashes.retain(|tick, _| *tick < from);
        }
        if let Some(confirmed) = self.confirmed
            && confirmed.tick >= from
        {
            self.confirmed = None;
        }
        self.stats.rollbacks = self.stats.rollbacks.saturating_add(1);
    }

    /// A tick stepped again during a rollback or a late join's replay: what is kept of it is
    /// kept again, with what it stepped with.
    pub(crate) fn stepped_again(
        &mut self,
        tick: u64,
        sim: &Sim,
        pending_vars: &[String],
        inputs: &[EntityInput],
    ) {
        self.ring.push_back(Snapshot {
            tick,
            sim: sim.clone(),
            pending_vars: pending_vars.to_vec(),
        });
        self.trim_ring();
        self.note_stepped(tick, inputs);
    }

    /// Ends a rollback that stepped `from..=to` again.
    pub(crate) fn end_rollback(&mut self, from: u64, to: u64) {
        let ticks = to.saturating_sub(from).saturating_add(1);
        self.stats.resimulated_ticks = self.stats.resimulated_ticks.saturating_add(ticks);
        self.last_rollback = Some(Resimulation {
            to_tick: from,
            ticks,
        });
    }

    /// After `tick` stepped (or, with `stepped` false, after the inbox was read alone): the
    /// snapshot is taken, the confirmed tick is hashed and compared, and the packets go out.
    pub(crate) fn after_step(
        &mut self,
        tick: u64,
        sim: &Sim,
        pending_vars: &[String],
        inputs: &[EntityInput],
    ) {
        self.ring.push_back(Snapshot {
            tick,
            sim: sim.clone(),
            pending_vars: pending_vars.to_vec(),
        });
        self.trim_ring();
        self.note_stepped(tick, inputs);
        self.stats.frames = self.stats.frames.saturating_add(1);
        self.settle(tick);
    }

    /// The packets go out without a step (`sim.step {ticks: 0}`).
    pub(crate) fn after_no_step(&mut self) {
        let tick = self.tick();
        self.settle(tick);
    }

    /// The confirmed tick is hashed, compared with what the peers told, and the packets go
    /// out.
    fn settle(&mut self, tick: u64) {
        self.forget_before(tick);
        // The newest tick every peer's input is known for: a peer that joined and sent
        // nothing yet is known to tick 0, the state every peer started from; one that sent
        // is known through its input delay ([`Rollback::final_tick`]).
        let mut confirmed = tick;
        for seat in 0..self.links.len() {
            let Some(link) = self.links.get(seat) else {
                continue;
            };
            if seat == self.seat || link.left {
                continue;
            }
            if !link.joined {
                return;
            }
            confirmed = confirmed.min(self.final_tick(seat));
        }
        // Every tick the confirmed tick moved over is hashed and compared with what the
        // peers told of it: after a lost packet the tick jumps, and a tick skipped would be a
        // tick a parting peer is not found at.
        let from = self.confirmed.map_or(0, |kept| kept.tick.saturating_add(1));
        for tick in from..=confirmed {
            let Some(hash) = self.hash_of(tick) else {
                continue;
            };
            self.confirmed = Some(ConfirmedHash { tick, hash });
            // The tick is final: what it stepped with is kept for a peer that joins late.
            if log_keeps(tick)
                && let Some(records) = self.stepped.get(&tick)
            {
                self.log.entry(tick).or_insert_with(|| records.clone());
            }
            for peer in 0..self.links.len() {
                let theirs = self
                    .links
                    .get(peer)
                    .and_then(|link| link.hashes.get(&tick).copied());
                if let Some(theirs) = theirs {
                    if let Some(link) = self.links.get_mut(peer) {
                        link.hashes.remove(&tick);
                    }
                    self.compared(tick, peer, hash, theirs);
                }
            }
        }
        // A peer's hash of a tick this peer no longer holds is late, not wrong.
        let keep: Vec<Vec<u64>> = self
            .links
            .iter()
            .map(|link| {
                link.hashes
                    .keys()
                    .copied()
                    .filter(|kept| {
                        self.snapshot(*kept).is_some()
                            || self.hashes.contains_key(kept)
                            || *kept > tick
                    })
                    .collect()
            })
            .collect();
        let unverified: u64 = self
            .links
            .iter()
            .zip(&keep)
            .filter(|(link, _)| link.joined)
            .map(|(link, keep)| link.hashes.len().saturating_sub(keep.len()) as u64)
            .sum();
        for (link, keep) in self.links.iter_mut().zip(keep) {
            link.hashes.retain(|kept, _| keep.contains(kept));
        }
        self.stats.hash_unverified = self.stats.hash_unverified.saturating_add(unverified);
    }

    /// Builds a packet for every joined peer, of the state now: the tick `tick` completed,
    /// the records kept for the ticks not acknowledged and the newest confirmed hash.
    fn send_packets(&mut self, tick: u64) {
        for peer in 0..self.links.len() {
            if peer == self.seat {
                continue;
            }
            let Some(link) = self.links.get(peer) else {
                continue;
            };
            if !link.joined || link.left {
                continue;
            }
            let acked = link.acked_tick.unwrap_or(0);
            // The records of the ticks the peer has not acknowledged, the newest ones first
            // (a packet carries at most so many ticks): those of the ticks to come too, kept
            // by this peer's input delay, so that they are known before their tick.
            let newest = self
                .own_changes
                .last_key_value()
                .map_or(tick, |(kept, _)| *kept);
            let mut inputs: Vec<TickInputs> = Vec::new();
            let from = acked.saturating_add(1);
            if from <= newest {
                for (kept, records) in self.own_changes.range(from..=newest).rev() {
                    if inputs.len() as u64 >= MAX_INPUT_TICKS_PER_PACKET {
                        break;
                    }
                    inputs.push(TickInputs {
                        tick: *kept,
                        records: records.clone(),
                    });
                }
                inputs.reverse();
            }
            self.outbox.push((
                peer,
                PeerPacket {
                    tick,
                    ack: self.held_of(peer),
                    inputs,
                    confirmed: self.confirmed,
                },
            ));
            self.stats.packets_sent = self.stats.packets_sent.saturating_add(1);
        }
    }
}

/// The tick a peer's input is delayed by, in a sentence.
fn count_predicted(rollback: &mut Rollback) {
    rollback.stats.predicted_ticks = rollback.stats.predicted_ticks.saturating_add(1);
}

/// Reads the inbox before anything else in a `sim.step` of a session of peers, and rolls back
/// when a late input differs from what was stepped: the snapshot before the tick is put back
/// and the ticks since step again, without the host's notes (`play_cmds::step_one_tick`), with
/// the events of the frame as every peer runs them. `step` tells whether a tick steps after
/// this (`ticks: 1`): then a peer beyond the window is an error that names it.
pub(crate) fn prepare(session: &mut Session, step: bool) -> Result<(), CommandError> {
    let present = session
        .rollback
        .as_ref()
        .map_or(0, |rollback| rollback.tick());
    let first_bad = match session.rollback.as_mut() {
        Some(rollback) => {
            if step {
                rollback.before_step(present.saturating_add(1))?
            } else {
                rollback.read_inbox()
            }
        }
        None => return Ok(()),
    };
    let Some(from) = first_bad.filter(|from| *from > 0) else {
        // The packets of the frame go out before its tick steps: each says the tick completed
        // and carries the records kept for the ticks to come, so that a peer on a short link
        // knows them before it steps them (GGPO's `RunFrame` sends before it advances).
        if let Some(rollback) = session.rollback.as_mut() {
            rollback.send_packets(present);
        }
        return Ok(());
    };
    if present.saturating_sub(from) >= RESIM_BUDGET_TICKS {
        return Err(CommandError::Failed(format!(
            "a late input for tick {from} is {} ticks behind tick {present}, beyond the \
             resimulation budget of {RESIM_BUDGET_TICKS}: the rollback window was passed \
             (docs/design/rollback.md)",
            present.saturating_sub(from)
        )));
    }
    let Some(snapshot) = session
        .rollback
        .as_ref()
        .and_then(|rollback| rollback.snapshot_clone(from - 1))
    else {
        return Err(CommandError::Failed(format!(
            "the snapshot before tick {from} is not kept: the rollback window was passed \
             (docs/design/rollback.md)"
        )));
    };
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.begin_rollback(from);
    }
    session.restore_turn(snapshot.sim);
    session.play_mut().pending_vars = snapshot.pending_vars;
    // A step that fails half way cannot leave the ring and the simulation apart: the run's
    // transaction puts the simulation back, and the session ends.
    let outcome = resimulate(session, from, present);
    if outcome.is_err() {
        session.rollback = None;
        return outcome.map_err(|e| {
            CommandError::Failed(format!(
                "{e}; the session of peers ended (net.open or net.join to start another)"
            ))
        });
    }
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.end_rollback(from, present);
    }
    // The packets of the frame go out before its tick steps: each says the tick completed
    // and carries the records kept for the ticks to come, so that a peer on a short link
    // knows them before it steps them (GGPO's `RunFrame` sends before it advances).
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.send_packets(present);
    }
    Ok(())
}

/// Steps `from..=to` again, as the first pass stepped them: for each tick the `var` events of
/// the tick before, a fresh budget for the scripts, the records of the tick, the tick, and
/// what comes after a tick in the world.
fn resimulate(session: &mut Session, from: u64, to: u64) -> Result<(), CommandError> {
    for tick in from..=to {
        triggers::run_pending(session, tick.saturating_sub(1));
        session.play_mut().script_operations = None;
        let inputs = session
            .rollback
            .as_ref()
            .map(|rollback| rollback.inputs_for(tick))
            .unwrap_or_default();
        write_inputs(session, &inputs)?;
        crate::play_cmds::step_one_tick(session, false, &mut Vec::new())?;
        let pending_vars = std::mem::take(&mut session.play_mut().pending_vars);
        let sim = session
            .live()
            .ok_or_else(|| CommandError::Failed("the simulation vanished under a rollback".into()))?
            .clone();
        if let Some(rollback) = session.rollback.as_mut() {
            rollback.stepped_again(tick, &sim, &pending_vars, &inputs);
        }
        session.play_mut().pending_vars = pending_vars;
    }
    Ok(())
}

/// The frame of a session of peers after [`prepare`]: one tick (`docs/design/rollback.md`,
/// *The frame loop*) when `step`, else only the confirmed tick hashed, compared, and the
/// packets sent. `shots` collects what the launchers fired in the tick, for the answer.
pub(crate) fn frame(
    session: &mut Session,
    step: bool,
    shots: &mut Vec<gamecraft_sim::Shots>,
) -> Result<(), CommandError> {
    let Some(rollback) = session.rollback.as_mut() else {
        return Err(CommandError::Failed(
            "this session plays alone; net.open opens a session of peers".into(),
        ));
    };
    let present = rollback.tick();
    if !step {
        rollback.after_no_step();
        return Ok(());
    }
    let next = present.saturating_add(1);
    let inputs = rollback.inputs_for(next);
    let predicted = rollback.is_predicted(next);
    write_inputs(session, &inputs)?;
    crate::play_cmds::step_one_tick(session, true, shots)?;
    let pending_vars = std::mem::take(&mut session.play_mut().pending_vars);
    let Some(sim) = session.live() else {
        return Err(CommandError::Failed(
            "the simulation vanished under a step".into(),
        ));
    };
    let snapshot = sim.clone();
    let Some(rollback) = session.rollback.as_mut() else {
        return Err(CommandError::Failed(
            "the session of peers vanished under a step".into(),
        ));
    };
    if predicted {
        count_predicted(rollback);
    }
    rollback.after_step(next, &snapshot, &pending_vars, &inputs);
    session.play_mut().pending_vars = pending_vars;
    Ok(())
}

/// The replay of a peer that joins a running session late ([`Session::rollback_catch_up`]):
/// `inputs` are the records of the confirmed ticks a peer that was there from the start holds
/// ([`Rollback::log_since`]) and `head` the newest confirmed tick with its state hash. Every
/// tick from 1 to the head's is stepped with them, as a rollback steps a tick again (the
/// notes off: the picture's is not made for ticks nobody saw), and the state hash of the last
/// must be the head's, or nothing of it stands: the simulation is put back to tick 0 and the
/// error names both hashes. The peer then knows the others' inputs through the head's tick.
pub(crate) fn catch_up(
    session: &mut Session,
    inputs: Vec<TickInputs>,
    head: ConfirmedHash,
) -> Result<(), String> {
    let Some(rollback) = session.rollback.as_mut() else {
        return Err(
            "this host is in no session of peers; net.join {url, seat, peers} joins one, and a \
             late join's snapshot is replayed then"
                .into(),
        );
    };
    let at = rollback.tick();
    if at != 0 {
        return Err(format!(
            "this peer is at tick {at}: a late join's snapshot is replayed from tick 0, where \
             every peer starts; sim.stop, sim.start, then net.join again"
        ));
    }
    rollback.late_join_open()?;
    if head.tick == 0 {
        // Nothing ran yet: the peer stands where every peer stands.
        return Ok(());
    }
    // The shape of the log, before anything steps: ticks in order, none beyond the head.
    let mut last: Option<u64> = None;
    for changes in &inputs {
        if changes.tick == 0 {
            return Err("the snapshot carries tick 0, which no input is for".into());
        }
        if changes.tick > head.tick {
            return Err(format!(
                "the snapshot carries tick {}, beyond the confirmed tick {} it says it \
                 ends on",
                changes.tick, head.tick
            ));
        }
        if let Some(previous) = last
            && changes.tick <= previous
        {
            return Err(format!(
                "the snapshot carries tick {} after {previous}",
                changes.tick
            ));
        }
        last = Some(changes.tick);
    }
    let by_tick: BTreeMap<u64, Vec<EntityInput>> = inputs
        .into_iter()
        .map(|changes| (changes.tick, changes.records))
        .collect();
    // Where a replay that is refused puts the simulation back: the state of tick 0.
    let start = session
        .rollback
        .as_ref()
        .and_then(|rollback| rollback.ring.front().cloned());
    for tick in 1..=head.tick {
        triggers::run_pending(session, tick.saturating_sub(1));
        session.play_mut().script_operations = None;
        let records = by_tick.get(&tick).cloned().unwrap_or_default();
        write_inputs(session, &records).map_err(|e| {
            format!(
                "the snapshot's record of tick {tick} is refused by the simulation: {e}; the \
                 peers are not the same build or the same world"
            )
        })?;
        crate::play_cmds::step_one_tick(session, false, &mut Vec::new())
            .map_err(|e| format!("tick {tick} did not step again: {e}"))?;
        let pending_vars = std::mem::take(&mut session.play_mut().pending_vars);
        let Some(sim) = session.live() else {
            return Err("the simulation vanished under the replay".into());
        };
        let sim = sim.clone();
        if let Some(rollback) = session.rollback.as_mut() {
            rollback.stepped_again(tick, &sim, &pending_vars, &records);
        }
        session.play_mut().pending_vars = pending_vars;
    }
    let hash = session.live().map(Sim::state_hash);
    if hash != Some(head.hash) {
        if let (Some(rollback), Some(start)) = (session.rollback.as_mut(), start) {
            rollback.ring.clear();
            rollback.ring.push_back(start.clone());
            rollback.stepped.clear();
            session.restore_turn(start.sim);
            session.play_mut().pending_vars = start.pending_vars;
        }
        return Err(format!(
            "the snapshot ends on tick {} with the state hash {}, and the records it \
             carried reach {} on this peer: the peers are not the same world or the same \
             build, or the records were changed on the way; nothing of it was stepped here",
            head.tick,
            crate::journal::hash_text(head.hash),
            hash.map_or("no hash".to_owned(), crate::journal::hash_text)
        ));
    }
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.caught_up(head);
    }
    Ok(())
}

/// What a command sent to a session of peers is refused for, before it runs: a command that
/// changes the world or acts on the moment would run here and not on the other peers, and
/// they would part (AGENTS.md rule 3). What every peer runs alike is not refused: `sim.step`
/// with its frame, `sim.input` (the records travel), the reads, and what a trigger's or a
/// script's command does inside a tick (nested, not gated). `sim.stop` ends the session.
pub(crate) fn gate(
    command: &str,
    scope: crate::spec::Scope,
    rollback: &Rollback,
) -> Result<(), CommandError> {
    use crate::rights::{Right, right_of};
    let seat = rollback.seat();
    match right_of(command, scope) {
        Right::GameMaster => Err(CommandError::Failed(format!(
            "{command}: this world plays in a session of peers (this host is peer {seat}), \
             whose peers exchange input records only, so a change made here would not reach \
             them and they would part; net.leave first, or have a trigger or a script make \
             the change inside a tick, which every peer runs alike \
             (docs/design/rollback.md, Limits and open)"
        ))),
        Right::Own if command != "sim.input" => Err(CommandError::Failed(format!(
            "{command}: a session of peers carries input records only (sim.input), and \
             {command} acts on the moment, which the other peers would not see; put it in the \
             record instead, or net.leave first (docs/design/rollback.md, Limits and open)"
        ))),
        Right::Host if command == "sim.load" => Err(CommandError::Failed(
            "sim.load: a session of peers steps one world, tick by tick, from where every \
             peer started; a load would put this peer somewhere the others are not. net.leave \
             first"
                .into(),
        )),
        _ => Ok(()),
    }
}

/// Writes the records of the tick about to step into the simulation, as `sim.input` stores a
/// record whole.
fn write_inputs(session: &mut Session, inputs: &[EntityInput]) -> Result<(), CommandError> {
    let Some(sim) = session.live_mut() else {
        return Err(CommandError::Failed("no simulation is running".into()));
    };
    for record in inputs {
        sim.set_input(record.entity, record.input.clone())
            .map_err(|e| {
                CommandError::Failed(format!(
                    "the record of entity {} for its tick was refused by the simulation: {e}",
                    record.entity
                ))
            })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Character, Component, EntityDraft};
    use serde_json::Value;

    /// The example world with a second character, `Walker`, two metres east of the `Scout`.
    fn two_characters() -> World {
        let mut world = crate::example_world();
        world
            .add_entity(EntityDraft {
                name: "Walker".into(),
                position: [2.0, 0.0, 0.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        world
    }

    /// Two sessions of the same world in one process, exchanging their packets by hand.
    struct Peers {
        a: Session,
        b: Session,
        /// The packets on their way to `b` that the test holds back.
        held: Vec<PeerPacket>,
        hold_for_b: bool,
        scout: EntityId,
        walker: EntityId,
    }

    fn peers(settings: RollbackSettings) -> Peers {
        let mut a = Session::new(two_characters());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, None).unwrap();
        a.rollback_peer_joined(1, None).unwrap();
        let mut b = Session::new(two_characters());
        b.run("sim.start", &Value::Null).unwrap();
        b.join_rollback(settings, 1, None).unwrap();
        b.rollback_peer_joined(0, None).unwrap();
        let scout = a.rollback().unwrap().own()[0];
        let walker = b.rollback().unwrap().own()[0];
        assert_ne!(scout, walker);
        Peers {
            a,
            b,
            held: Vec::new(),
            hold_for_b: false,
            scout,
            walker,
        }
    }

    /// The packets of `a` reach `b`, unless the test holds them.
    fn to_b(p: &mut Peers) {
        for (_, packet) in p.a.rollback_take_outbox() {
            if p.hold_for_b {
                p.held.push(packet);
            } else {
                p.b.rollback_deliver(0, packet);
            }
        }
    }

    /// The packets of `b` reach `a`.
    fn to_a(p: &mut Peers) {
        for (_, packet) in p.b.rollback_take_outbox() {
            p.a.rollback_deliver(1, packet);
        }
    }

    /// One frame over a link of no latency: a record each (for the character each plays),
    /// `a` steps and its packets reach `b` at once, `b` steps and its packets reach `a`.
    /// The error of a step, and whose.
    fn frame(
        p: &mut Peers,
        input_a: Option<Value>,
        input_b: Option<Value>,
    ) -> Result<(), (char, String)> {
        if let Some(input) = input_a {
            p.a.run("sim.input", &with_entity(input, p.scout))
                .map_err(|e| ('a', e.to_string()))?;
        }
        if let Some(input) = input_b {
            p.b.run("sim.input", &with_entity(input, p.walker))
                .map_err(|e| ('b', e.to_string()))?;
        }
        p.a.run("sim.step", &json!({"ticks": 1}))
            .map_err(|e| ('a', e.to_string()))?;
        to_b(p);
        p.b.run("sim.step", &json!({"ticks": 1}))
            .map_err(|e| ('b', e.to_string()))?;
        to_a(p);
        Ok(())
    }

    fn with_entity(mut input: Value, id: EntityId) -> Value {
        input["entity"] = json!(id.0);
        input
    }

    /// Lets the held packets reach `b`, oldest first.
    fn release(p: &mut Peers) {
        p.hold_for_b = false;
        let held = std::mem::take(&mut p.held);
        for packet in held {
            p.b.rollback_deliver(0, packet);
        }
    }

    fn hash_of(session: &mut Session) -> String {
        session
            .run("sim.state", &Value::Null)
            .unwrap()
            .get("hash")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// What a peer counted, by name.
    fn counted(session: &Session, name: &str) -> u64 {
        session
            .rollback()
            .unwrap()
            .json()
            .get(name)
            .and_then(Value::as_u64)
            .unwrap()
    }

    /// The record the scout's peer sends at frame `at`, and that of the walker's peer (`None`
    /// before frame 5): the scout walks north and runs every seventh frame, the walker walks
    /// north-west from frame 5 and jumps at frame 10.
    fn records(at: u64) -> (Value, Option<Value>) {
        let a = json!({"forward": 1, "run": at.is_multiple_of(7)});
        let b = if at < 5 {
            None
        } else if at == 10 {
            Some(json!({"forward": 1, "right": -1, "jump": true}))
        } else {
            Some(json!({"forward": 0.5, "right": -1}))
        };
        (a, b)
    }

    /// A session alone that plays both characters: the records of `inputs` (the frame they
    /// were sent at, who sent them, the record) are stored at frame `f + delay`, as a peer's
    /// input delay makes its peers step them.
    fn reference(inputs: &[(u64, char, Value)], frames: u64, delay: u64) -> Session {
        let mut s = Session::new(two_characters());
        s.run("sim.start", &Value::Null).unwrap();
        let ids: Vec<EntityId> = s
            .live()
            .unwrap()
            .world()
            .entities()
            .filter(|entity| entity.character().is_some() && entity.parent.is_none())
            .map(|entity| entity.id)
            .collect();
        for frame in 1..=frames {
            for (at, who, input) in inputs {
                if *at + delay == frame {
                    let id = if *who == 'a' { ids[0] } else { ids[1] };
                    s.run("sim.input", &with_entity(input.clone(), id)).unwrap();
                }
            }
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        s
    }

    /// What both peers send over `frames` frames of the script, for the reference session.
    fn script(frames: u64, b_from: u64) -> Vec<(u64, char, Value)> {
        let mut inputs = Vec::new();
        for at in 1..=frames {
            let (a, b) = records(at);
            inputs.push((at, 'a', a));
            if at >= b_from
                && let Some(b) = b
            {
                inputs.push((at, 'b', b));
            }
        }
        inputs
    }

    fn settings(delay: u8) -> RollbackSettings {
        RollbackSettings {
            input_delay_ticks: delay,
            ..RollbackSettings::default()
        }
    }

    #[test]
    fn two_peers_end_on_the_hash_of_one_session_playing_both() {
        let mut p = peers(settings(0));
        for at in 1..=30 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        let mut expected = reference(&script(30, 5), 30, 0);
        assert_eq!(hash_of(&mut p.a), hash_of(&mut expected));
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected));
        // The link of the harness takes a packet one frame: `a` steps first and gets `b`'s
        // record of a tick one frame late, so with no input delay every tick it steps is
        // stepped on a prediction and stepped again; `b` gets `a`'s records in time.
        assert_eq!(counted(&p.a, "predicted_ticks"), 30);
        assert!(counted(&p.a, "rollbacks") > 0);
        assert_eq!(counted(&p.b, "rollbacks"), 0);
        assert_eq!(counted(&p.b, "predicted_ticks"), 0);
        // `a` is told of `b` one frame late: the last tick every input is known for is the
        // one before the last.
        assert_eq!(p.a.rollback().unwrap().confirmed_tick(), Some(29));
        assert_eq!(p.b.rollback().unwrap().confirmed_tick(), Some(30));
        for s in [&p.a, &p.b] {
            assert!(counted(s, "hash_checks") > 0);
            assert_eq!(counted(s, "hash_checks"), counted(s, "hash_matched"));
            assert!(s.rollback().unwrap().desync().is_none());
            assert_eq!(s.rollback().unwrap().stats().packets_sent, 30);
        }
    }

    #[test]
    fn the_delay_makes_the_peers_step_the_record_later_as_one_session_does() {
        let mut p = peers(settings(2));
        for at in 1..=30 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        let mut expected = reference(&script(30, 5), 30, 2);
        assert_eq!(hash_of(&mut p.a), hash_of(&mut expected));
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected));
        // Two ticks of delay cover the frame the link takes: nothing is rolled back, and only
        // `a`, which steps first and hears of `b` one frame late, steps its first tick (before
        // any packet came) on a prediction.
        for s in [&p.a, &p.b] {
            assert_eq!(counted(s, "rollbacks"), 0);
            assert_eq!(counted(s, "late_inputs"), 0);
            assert!(s.rollback().unwrap().desync().is_none());
            assert_eq!(s.rollback().unwrap().confirmed_tick(), Some(30));
        }
        assert_eq!(counted(&p.a, "predicted_ticks"), 1);
        assert_eq!(counted(&p.b, "predicted_ticks"), 0);
    }

    #[test]
    fn a_late_input_rolls_back_and_ends_on_the_same_hash() {
        let mut p = peers(settings(2));
        p.hold_for_b = true;
        let mut inputs = Vec::new();
        // The scout's records reach the walker's peer only after twelve frames: it steps
        // eight ticks on predictions (the window), then waits. The walker stands still.
        for at in 1..=12 {
            let (a, _) = records(at);
            inputs.push((at, 'a', a.clone()));
            p.a.run("sim.input", &with_entity(a, p.scout)).unwrap();
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
            to_b(&mut p);
            let outcome = p.b.run("sim.step", &json!({"ticks": 1}));
            if at <= 8 {
                outcome.unwrap();
            } else {
                let error = outcome.unwrap_err().to_string();
                assert!(
                    error.contains("peer 0") && error.contains("rollback window"),
                    "{error}"
                );
            }
            to_a(&mut p);
        }
        assert_eq!(counted(&p.b, "rollbacks"), 0);
        assert_eq!(p.b.rollback().unwrap().tick(), 8);
        assert_eq!(p.a.rollback().unwrap().tick(), 12);
        assert_eq!(counted(&p.b, "predicted_ticks"), 8);
        // The held packets come at once: the walker's peer rolls back to the first tick it
        // stepped on a prediction of the scout's record (the first the delay reaches, tick
        // 3) and steps them all again.
        release(&mut p);
        p.b.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(counted(&p.b, "rollbacks"), 1);
        assert_eq!(counted(&p.b, "resimulated_ticks"), 6);
        assert_eq!(
            p.b.rollback()
                .unwrap()
                .last_rollback
                .map(|last| last.to_tick),
            Some(3)
        );
        // Only the scout's records that differ from the one before are sent (one a change,
        // the rest "the same as the tick before"): the first is the late one, and it is the
        // one that rolls back.
        assert_eq!(counted(&p.b, "late_inputs"), 1);
        to_a(&mut p);
        // Then both go on; b is three ticks behind and catches up within the window.
        for at in 13..=30 {
            let (a, b) = records(at);
            inputs.push((at, 'a', a.clone()));
            p.a.run("sim.input", &with_entity(a, p.scout)).unwrap();
            if let Some(b) = &b {
                p.b.run("sim.input", &with_entity(b.clone(), p.walker))
                    .unwrap();
                // b is three ticks behind a (it is at tick `at - 4` here), so its record of
                // frame `at` is for tick `at - 1`: the reference stores it at frame `at - 3`.
                inputs.push((at - 3, 'b', b.clone()));
            }
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
            to_b(&mut p);
            let _ = p.b.run("sim.step", &json!({"ticks": 1}));
            to_a(&mut p);
        }
        for _ in 0..3 {
            p.b.run("sim.step", &json!({"ticks": 1})).unwrap();
            to_a(&mut p);
        }
        let mut expected = reference(&inputs, 30, 2);
        assert_eq!(hash_of(&mut p.a), hash_of(&mut expected));
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected));
        assert!(counted(&p.b, "hash_matched") > 0);
        assert!(p.b.rollback().unwrap().desync().is_none());
    }

    #[test]
    fn a_corrupted_peer_is_a_desync_at_the_confirmed_tick() {
        let mut p = peers(settings(0));
        for at in 1..=5 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        assert!(p.a.rollback().unwrap().desync().is_none());
        // The walker's peer moves the scout by hand: not a record, a change the scout's
        // peer never sees.
        let mut state = p.b.live().unwrap().character_state(p.scout).unwrap();
        state.position[0] += 0.5;
        p.b.live_mut()
            .unwrap()
            .set_character_state(p.scout, &state)
            .unwrap();
        for at in 6..=12 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
            if p.a.rollback().unwrap().desync().is_some() {
                break;
            }
        }
        let desync_a = p.a.rollback().unwrap().desync().expect("a saw the desync");
        let desync_b = p.b.rollback().unwrap().desync().expect("b saw it too");
        assert_eq!(desync_a.peer, 1);
        assert_eq!(desync_b.peer, 0);
        assert_eq!(desync_a.tick, desync_b.tick);
        assert_eq!(desync_a.mine, desync_b.theirs);
        assert_eq!(desync_a.theirs, desync_b.mine);
        assert_ne!(desync_a.mine, desync_a.theirs);
        // The first confirmed tick after the hand moved the scout.
        assert_eq!(desync_a.tick, 6);
        let shown = p.a.rollback().unwrap().json();
        assert_eq!(shown["desync"]["peer"], 1);
        assert_eq!(shown["desync"]["tick"], 6);
        assert_eq!(
            shown["desync"]["mine"],
            json!(crate::journal::hash_text(desync_a.mine))
        );
        // The first one is kept: a later difference does not replace it.
        assert_eq!(
            counted(&p.a, "hash_checks"),
            counted(&p.a, "hash_matched") + 1
        );
    }

    #[test]
    fn bad_packets_are_counted_and_never_a_panic() {
        let mut p = peers(settings(0));
        let record = Input {
            forward: 1.0,
            ..Input::default()
        };
        let packet = |tick, ack, inputs, confirmed| PeerPacket {
            tick,
            ack,
            inputs,
            confirmed,
        };
        let bad = vec![
            // A record for a character the sender does not play.
            packet(
                1,
                0,
                vec![TickInputs {
                    tick: 1,
                    records: vec![EntityInput {
                        entity: p.scout,
                        input: record.clone(),
                    }],
                }],
                None,
            ),
            // Acknowledges a tick this peer never stepped.
            packet(1, 9, vec![], None),
            // Carries a tick beyond the one it says it stepped to.
            packet(
                1,
                0,
                vec![TickInputs {
                    tick: 4,
                    records: vec![],
                }],
                None,
            ),
            // Confirms a tick beyond the one it stepped to.
            packet(1, 0, vec![], Some(ConfirmedHash { tick: 3, hash: 1 })),
            // Carries tick 0, which no input is for.
            packet(
                1,
                0,
                vec![TickInputs {
                    tick: 0,
                    records: vec![],
                }],
                None,
            ),
            // A seat that is not, and this peer's own.
            packet(1, 0, vec![], None),
            packet(1, 0, vec![], None),
        ];
        let seats = [1, 1, 1, 1, 1, 5, 0];
        for (seat, packet) in seats.into_iter().zip(bad) {
            p.a.rollback_deliver(usize::try_from(seat).unwrap(), packet);
        }
        p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(counted(&p.a, "bad_packets"), 7);
        assert_eq!(counted(&p.a, "packets_received"), 7);
        // Nothing of them was taken: the walker's peer's inputs are unknown.
        let shown = p.a.rollback().unwrap().json();
        assert_eq!(shown["links"][1]["known_tick"], Value::Null);
    }

    #[test]
    fn a_packet_a_newer_one_covered_is_stale_not_bad() {
        let mut p = peers(settings(0));
        for at in 1..=3 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        let packet = PeerPacket {
            tick: 1,
            ack: 1,
            inputs: vec![],
            confirmed: None,
        };
        p.a.rollback_deliver(1, packet.clone());
        p.a.rollback_deliver(1, packet);
        p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(counted(&p.a, "stale_packets"), 2);
        assert_eq!(counted(&p.a, "bad_packets"), 0);
    }

    #[test]
    fn what_a_session_refuses_and_why() {
        let mut p = peers(settings(0));
        let error = |s: &mut Session, command: &str, params: &Value| {
            s.run(command, params).expect_err("refused").to_string()
        };
        // Another peer's character.
        let e = error(
            &mut p.a,
            "sim.input",
            &json!({"entity": p.walker.0, "forward": 1}),
        );
        assert!(
            e.contains("sim.input") && e.contains("peer 1 plays it"),
            "{e}"
        );
        // Nobody's character: a seat that named the walker leaves the scout to the world.
        let mut lone = Session::new(two_characters());
        lone.run("sim.start", &Value::Null).unwrap();
        lone.open_rollback(settings(0), Some(vec![p.walker]))
            .unwrap();
        let e = error(
            &mut lone,
            "sim.input",
            &json!({"entity": p.scout.0, "forward": 1}),
        );
        assert!(e.contains("nobody does"), "{e}");
        // A treatment is the host's hand on the moment.
        let e = error(
            &mut p.a,
            "sim.input",
            &json!({"entity": p.scout.0, "treat": {"bleeding": false}}),
        );
        assert!(e.contains("`treat`") && e.contains("net.leave"), "{e}");
        // More than one tick a frame, and seconds.
        let e = error(&mut p.a, "sim.step", &json!({"ticks": 2}));
        assert!(
            e.contains("`ticks` is 2") && e.contains("one tick a frame"),
            "{e}"
        );
        let e = error(&mut p.a, "sim.step", &json!({"seconds": 0.5}));
        assert!(
            e.contains("`seconds` is 0.5") && e.contains("30 ticks"),
            "{e}"
        );
        // A world command, a play command that acts on the moment, a load.
        let e = error(
            &mut p.a,
            "entity.add",
            &json!({"name": "Late", "position": [0, 0, 0]}),
        );
        assert!(e.contains("entity.add") && e.contains("net.leave"), "{e}");
        let e = error(&mut p.a, "sim.fire", &json!({"entity": p.scout.0}));
        assert!(e.contains("sim.fire") && e.contains("sim.input"), "{e}");
        let e = error(&mut p.a, "sim.load", &json!({"save": {}}));
        assert!(e.contains("sim.load") && e.contains("net.leave"), "{e}");
        // What takes no input alone takes none in a session either: the crate's refusal is
        // the one it always had.
        let e = error(&mut p.a, "sim.input", &json!({"entity": 1, "throttle": 1}));
        assert!(e.contains("takes no input"), "{e}");
        // Nothing of that changed anything.
        assert_eq!(p.a.rollback().unwrap().tick(), 0);
        // What the session shows of itself.
        let shown = p.a.run("sim.state", &Value::Null).unwrap();
        let rollback = &shown["rollback"];
        assert_eq!(rollback["seat"], 0);
        assert_eq!(rollback["peers"], 2);
        assert_eq!(rollback["own"], json!([p.scout.0]));
        assert_eq!(rollback["links"][1]["entities"], json!([p.walker.0]));
        assert_eq!(rollback["window_ticks"], 8);
        assert_eq!(rollback["waiting_for"], json!([]));
        assert_eq!(rollback["desync"], Value::Null);
        assert_eq!(rollback["input_delay_ticks"], 0);
    }

    #[test]
    fn a_step_waits_for_a_peer_that_did_not_join_and_for_one_beyond_the_window() {
        let mut a = Session::new(two_characters());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings(0), None).unwrap();
        let e = a
            .run("sim.step", &json!({"ticks": 1}))
            .expect_err("waits")
            .to_string();
        assert!(e.contains("peer 1 (not joined)"), "{e}");
        a.rollback_peer_joined(1, None).unwrap();
        // Nothing came of it: eight ticks on predictions, then the window.
        let mut steps = 0;
        while a.run("sim.step", &json!({"ticks": 1})).is_ok() {
            steps += 1;
        }
        assert_eq!(steps, 8);
        let e = a
            .run("sim.step", &json!({"ticks": 1}))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("peer 1 (its inputs are final to tick 0, 9 of 8 ticks back)"),
            "{e}"
        );
        // A step of no tick reads the inbox and sends the packets, and waits for nobody.
        assert_eq!(a.rollback_take_outbox().len(), 8);
        a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(a.rollback_take_outbox().len(), 1);
        assert_eq!(counted(&a, "frames"), 8);
        // The peer left: nothing waits for it, the ticks go on alone, and no tick is
        // confirmed (nobody else's input is to be known).
        a.rollback_peer_left(1).unwrap();
        a.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(a.rollback().unwrap().tick(), 9);
        // Alone in the session, every tick is confirmed as soon as it steps: nothing is left
        // to compare it with.
        assert_eq!(a.rollback().unwrap().confirmed_tick(), Some(9));
        assert!(a.rollback_take_outbox().is_empty());
        let e = a.rollback_peer_left(0).unwrap_err();
        assert!(e.contains("net.leave"), "{e}");
    }

    #[test]
    fn the_settings_and_the_seats_are_checked() {
        let mut s = Session::new(two_characters());
        let e = s
            .open_rollback(
                RollbackSettings {
                    peers: 1,
                    input_delay_ticks: 0,
                },
                None,
            )
            .expect_err("not playing")
            .to_string();
        assert!(e.contains("sim.start"), "{e}");
        s.run("sim.start", &Value::Null).unwrap();
        let e = s
            .open_rollback(
                RollbackSettings {
                    peers: 1,
                    input_delay_ticks: 0,
                },
                None,
            )
            .expect_err("one peer")
            .to_string();
        assert!(e.contains("`peers` is 1"), "{e}");
        let e = s
            .open_rollback(
                RollbackSettings {
                    peers: 2,
                    input_delay_ticks: 9,
                },
                None,
            )
            .expect_err("delay")
            .to_string();
        assert!(e.contains("`input_delay_ticks` is 9"), "{e}");
        let e = s
            .join_rollback(RollbackSettings::default(), 0, None)
            .expect_err("seat 0")
            .to_string();
        assert!(e.contains("seat 0 opens"), "{e}");
        let e = s
            .join_rollback(RollbackSettings::default(), 2, None)
            .expect_err("no seat")
            .to_string();
        assert!(e.contains("seat 2 is no seat"), "{e}");
        // The crate is no character, and 99 is nothing.
        let e = s
            .open_rollback(RollbackSettings::default(), Some(vec![EntityId(1)]))
            .expect_err("crate")
            .to_string();
        assert!(e.contains("entity 1 has no `character`"), "{e}");
        let e = s
            .open_rollback(RollbackSettings::default(), Some(vec![EntityId(99)]))
            .expect_err("no entity")
            .to_string();
        assert!(e.contains("entity 99 is not in the world"), "{e}");
        let e = s
            .open_rollback(
                RollbackSettings::default(),
                Some(vec![EntityId(3), EntityId(3)]),
            )
            .expect_err("twice")
            .to_string();
        assert!(e.contains("twice"), "{e}");
        s.open_rollback(RollbackSettings::default(), None).unwrap();
        let e = s
            .open_rollback(RollbackSettings::default(), None)
            .expect_err("already")
            .to_string();
        assert!(e.contains("already"), "{e}");
        // A run that started is no start of a session.
        let mut t = Session::new(two_characters());
        t.run("sim.start", &Value::Null).unwrap();
        t.run("sim.step", &json!({"ticks": 1})).unwrap();
        let e = t
            .open_rollback(RollbackSettings::default(), None)
            .expect_err("tick 1")
            .to_string();
        assert!(e.contains("at tick 1"), "{e}");
        // A world that steps on its input.
        let mut world = two_characters();
        world.view.turn_based = true;
        let mut u = Session::new(world);
        u.run("sim.start", &Value::Null).unwrap();
        let e = u
            .open_rollback(RollbackSettings::default(), None)
            .expect_err("turns")
            .to_string();
        assert!(e.contains("steps on its input"), "{e}");
    }

    #[test]
    fn a_session_ends_with_leave_and_with_stop() {
        let mut p = peers(settings(0));
        frame(&mut p, None, None).unwrap();
        assert!(p.a.leave_rollback());
        assert!(!p.a.leave_rollback());
        assert!(p.a.rollback_json().is_none());
        assert!(p.a.rollback_take_outbox().is_empty());
        // Alone again: a world command runs, and a step is a step.
        p.a.run(
            "entity.add",
            &json!({"name": "Late", "position": [0, 0, 0]}),
        )
        .unwrap();
        p.a.run("sim.step", &json!({"ticks": 3})).unwrap();
        // A stop ends the session of the other peer.
        p.b.run("sim.stop", &json!({})).unwrap();
        assert!(p.b.rollback().is_none());
    }

    #[test]
    fn a_peer_joined_twice_or_playing_what_another_plays_is_refused() {
        let mut p = peers(settings(0));
        let e = p.a.rollback_peer_joined(1, None).unwrap_err();
        assert!(e.contains("joined already"), "{e}");
        let e = p.a.rollback_peer_joined(0, None).unwrap_err();
        assert!(e.contains("own"), "{e}");
        let e = p.a.rollback_peer_joined(7, None).unwrap_err();
        assert!(e.contains("no seat of a session"), "{e}");
        // Three peers: the third finds no free character by the default rule.
        let mut c = Session::new(two_characters());
        c.run("sim.start", &Value::Null).unwrap();
        let e = c
            .join_rollback(
                RollbackSettings {
                    peers: 3,
                    input_delay_ticks: 0,
                },
                2,
                None,
            )
            .expect_err("no third character")
            .to_string();
        assert!(e.contains("no character is free for seat 2"), "{e}");
    }

    /// The example world with a third character, `Cara`, four metres east of the `Scout`.
    fn three_characters() -> World {
        let mut world = two_characters();
        world
            .add_entity(EntityDraft {
                name: "Cara".into(),
                position: [4.0, 0.0, 0.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        world
    }

    /// The record of the third character's peer at its frame `at`: Cara walks backwards and
    /// runs every fourth frame, and jumps at frame 5.
    fn record_c(at: u64) -> Value {
        if at == 5 {
            json!({"forward": -1, "jump": true})
        } else {
            json!({"forward": -1, "run": at.is_multiple_of(4)})
        }
    }

    /// Three seats over a link of no latency: `a` and `b` step a frame each, `c` from the
    /// frame it is in. The packets reach the others at once.
    struct Three {
        a: Session,
        b: Session,
        /// The third peer; it plays only while `c_plays`.
        c: Session,
        c_plays: bool,
        scout: EntityId,
        walker: EntityId,
        cara: EntityId,
        inputs: Vec<(u64, char, Value)>,
    }

    fn three(settings: RollbackSettings, with_c: bool) -> Three {
        let mut a = Session::new(three_characters());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, None).unwrap();
        a.rollback_peer_joined(1, None).unwrap();
        let mut b = Session::new(three_characters());
        b.run("sim.start", &Value::Null).unwrap();
        b.join_rollback(settings, 1, None).unwrap();
        b.rollback_peer_joined(0, None).unwrap();
        let world = three_characters();
        let cara = characters(&world)[2];
        let scout = a.rollback().unwrap().own()[0];
        let walker = b.rollback().unwrap().own()[0];
        let mut c = Session::new(world);
        if with_c {
            c.run("sim.start", &Value::Null).unwrap();
            c.join_rollback(settings, 2, Some(vec![cara])).unwrap();
            c.rollback_peer_joined(0, None).unwrap();
            c.rollback_peer_joined(1, None).unwrap();
            a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
            b.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        } else {
            a.rollback_peer_left(2).unwrap();
            b.rollback_peer_left(2).unwrap();
        }
        Three {
            a,
            b,
            c,
            c_plays: with_c,
            scout,
            walker,
            cara,
            inputs: Vec::new(),
        }
    }

    /// Steps `t.which` (`ticks` ticks) and hands what it has to say to the others by seat:
    /// the session is taken out of `t` for it and put back.
    macro_rules! stepped {
        ($t:expr, $which:ident, $ticks:expr) => {{
            let mut own = std::mem::replace(&mut $t.$which, Session::new(three_characters()));
            own.run("sim.step", &json!({"ticks": $ticks})).unwrap();
            let from = own.rollback().unwrap().seat();
            for (seat, packet) in own.rollback_take_outbox() {
                let other: &mut Session = match (from, seat) {
                    (0, 1) | (2, 1) => &mut $t.b,
                    (0, 2) | (1, 2) => &mut $t.c,
                    (1, 0) | (2, 0) => &mut $t.a,
                    _ => panic!("no such pair of seats: {from} to {seat}"),
                };
                other.rollback_deliver(from, packet);
            }
            $t.$which = own;
        }};
    }

    /// One frame of the three: `a` and `b` send the frame's records and step, `c` sends
    /// `record_c` of its own frame (when it plays) and steps; the packets reach the others at
    /// once. The records go to the reference's list with the frame they were sent at.
    fn frame_three(t: &mut Three, at: u64, c_frame: Option<u64>) {
        let (ra, rb) = records(at);
        t.a.run("sim.input", &with_entity(ra.clone(), t.scout))
            .unwrap();
        t.inputs.push((at, 'a', ra));
        if let Some(rb) = rb {
            t.b.run("sim.input", &with_entity(rb.clone(), t.walker))
                .unwrap();
            t.inputs.push((at, 'b', rb));
        }
        let rc = c_frame.map(|at_c| {
            let rc = record_c(at_c);
            // The frame of the reference is the tick `c` is at, plus one.
            let frame = t.c.rollback().unwrap().tick() + 1;
            t.inputs.push((frame, 'c', rc.clone()));
            rc
        });
        stepped!(t, a, 1);
        stepped!(t, b, 1);
        if let Some(rc) = rc {
            t.c.run("sim.input", &with_entity(rc, t.cara)).unwrap();
            stepped!(t, c, 1);
        }
    }

    /// Six frames in which nobody steps: the links are read and the last ticks confirmed.
    fn settle_three(t: &mut Three) {
        for _ in 0..6 {
            stepped!(t, a, 0);
            stepped!(t, b, 0);
            if t.c_plays {
                stepped!(t, c, 0);
            }
        }
    }

    /// A session alone that plays the three characters with the records of `inputs` (the
    /// frame each was sent at, who sent it, the record), with the input delay: the frame a
    /// record is for is the frame it was sent at plus the delay.
    fn reference_three(inputs: &[(u64, char, Value)], frames: u64, delay: u64) -> Session {
        let mut s = Session::new(three_characters());
        s.run("sim.start", &Value::Null).unwrap();
        let ids = characters(s.live().unwrap().world());
        for frame in 1..=frames {
            for (at, who, input) in inputs {
                if *at + delay == frame {
                    let id = ids[usize::from(u8::try_from(*who).unwrap_or(0) - b'a')];
                    s.run("sim.input", &with_entity(input.clone(), id)).unwrap();
                }
            }
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        s
    }

    /// `c`'s record of its frame `at_c`, sent and stepped, while `a` and `b` pump.
    fn c_catches_up(t: &mut Three, at_c: u64) {
        let frame = t.c.rollback().unwrap().tick() + 1;
        t.inputs.push((frame, 'c', record_c(at_c)));
        t.c.run("sim.input", &with_entity(record_c(at_c), t.cara))
            .unwrap();
        stepped!(t, c, 1);
        stepped!(t, a, 0);
        stepped!(t, b, 0);
    }

    #[test]
    fn a_peer_that_joins_late_replays_the_confirmed_log_and_ends_on_the_same_hash() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
        };
        let mut t = three(settings, false);
        // Nobody waits for the seat that is absent at the start: thirty frames step.
        for at in 1..=30 {
            frame_three(&mut t, at, None);
        }
        assert_eq!(t.a.rollback().unwrap().tick(), 30);
        assert_eq!(t.b.rollback().unwrap().tick(), 30);
        assert!(t.a.rollback().unwrap().waiting_for(31).is_empty());
        // What `a` holds for a late joiner: the records of every confirmed tick and the hash
        // of the newest one.
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        assert!(head.tick >= 28, "confirmed to {}", head.tick);
        assert!(!log.is_empty(), "the log holds the records");
        assert!(log.iter().all(|tick| tick.tick <= head.tick));
        let mut c = Session::new(three_characters());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        c.rollback_catch_up(log, head)
            .expect("the snapshot replays to its hash");
        assert_eq!(c.rollback().unwrap().tick(), head.tick);
        assert_eq!(c.live().unwrap().state_hash(), head.hash);
        assert_eq!(counted(&c, "catch_up_ticks"), head.tick);
        assert_eq!(c.rollback().unwrap().confirmed_tick(), Some(head.tick));
        // The others are told it joined, and it knows them through the head's tick: nothing
        // waits, and it goes on from there.
        t.a.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.b.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.a.rollback_known_through(2, head.tick).unwrap();
        t.b.rollback_known_through(2, head.tick).unwrap();
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_peer_joined(1, None).unwrap();
        c.rollback_known_through(0, head.tick).unwrap();
        c.rollback_known_through(1, head.tick).unwrap();
        assert!(c.rollback().unwrap().waiting_for(head.tick + 1).is_empty());
        t.c = c;
        t.c_plays = true;
        let behind = 30 - head.tick;
        let mut c_frame = 0;
        for at in 31..=60 {
            c_frame += 1;
            frame_three(&mut t, at, Some(c_frame));
        }
        // `c` is the ticks `a` was confirmed short of behind: it steps them while the others
        // pump, then all settle.
        for _ in 0..behind {
            c_frame += 1;
            c_catches_up(&mut t, c_frame);
        }
        settle_three(&mut t);
        let ticks = 60 + behind;
        assert_eq!(t.a.rollback().unwrap().tick(), ticks);
        assert_eq!(t.b.rollback().unwrap().tick(), ticks);
        assert_eq!(t.c.rollback().unwrap().tick(), ticks);
        let mut expected = reference_three(&t.inputs, ticks, 2);
        let hash = hash_of(&mut expected);
        for (who, s) in [("a", &mut t.a), ("b", &mut t.b)] {
            assert_eq!(hash_of(s), hash, "peer {who}");
            assert!(s.rollback().unwrap().desync().is_none(), "peer {who}");
        }
        assert_eq!(hash_of(&mut t.c), hash, "peer c");
        assert!(t.c.rollback().unwrap().desync().is_none());
        assert_eq!(t.c.rollback().unwrap().confirmed_tick(), Some(ticks));
    }

    #[test]
    fn a_snapshot_that_lies_is_refused_naming_both_hashes() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
        };
        let mut t = three(settings, false);
        for at in 1..=12 {
            frame_three(&mut t, at, None);
        }
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        let mut c = Session::new(three_characters());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        // A record changed: another hash than the head's.
        let mut lying = log.clone();
        lying.last_mut().expect("a record").records = vec![EntityInput {
            entity: t.scout,
            input: Input {
                forward: 0.25,
                ..Input::default()
            },
        }];
        let e = c
            .rollback_catch_up(lying, head)
            .expect_err("another record, another hash");
        assert!(
            e.contains(&format!("tick {}", head.tick))
                && e.contains(&crate::journal::hash_text(head.hash)),
            "{e}"
        );
        assert_eq!(c.rollback().unwrap().tick(), 0, "nothing of it stands");
        // A log that names a tick beyond the head, or none in order.
        let mut beyond = log.clone();
        beyond.push(TickInputs {
            tick: head.tick + 1,
            records: vec![],
        });
        let e = c.rollback_catch_up(beyond, head).unwrap_err();
        assert!(e.contains("beyond"), "{e}");
        let mut twice = log.clone();
        if let Some(last) = twice.last() {
            twice.push(last.clone());
        }
        let e = c.rollback_catch_up(twice, head).unwrap_err();
        assert!(e.contains("after"), "{e}");
        assert_eq!(c.rollback().unwrap().tick(), 0, "nothing of it was stepped");
    }

    #[test]
    fn the_log_keeps_ten_minutes_and_a_join_past_them_is_refused() {
        assert!(log_keeps(MAX_LATE_JOIN_TICKS));
        assert!(!log_keeps(MAX_LATE_JOIN_TICKS + 1));
        assert_eq!(MAX_LATE_JOIN_TICKS, 36_000);
        // A session not at tick 0 cannot replay a snapshot.
        let mut t = three(
            RollbackSettings {
                peers: 3,
                input_delay_ticks: 2,
            },
            true,
        );
        frame_three(&mut t, 1, Some(1));
        let head = ConfirmedHash { tick: 0, hash: 0 };
        let e = t.c.rollback_catch_up(Vec::new(), head).unwrap_err();
        assert!(e.contains("tick 1") && e.contains("tick 0"), "{e}");
    }

    #[test]
    fn the_packet_round_trips_as_json() {
        let packet = PeerPacket {
            tick: 12,
            ack: 9,
            inputs: vec![TickInputs {
                tick: 10,
                records: vec![EntityInput {
                    entity: EntityId(3),
                    input: Input {
                        forward: 1.0,
                        jump: true,
                        ..Input::default()
                    },
                }],
            }],
            confirmed: Some(ConfirmedHash { tick: 9, hash: 42 }),
        };
        let text = serde_json::to_string(&packet).unwrap();
        let back: PeerPacket = serde_json::from_str(&text).unwrap();
        assert_eq!(back, packet);
        // A packet with a field the engine does not know is not one.
        assert!(
            serde_json::from_str::<PeerPacket>(
                r#"{"tick": 1, "ack": 0, "inputs": [], "confirmed": null, "extra": 1}"#
            )
            .is_err()
        );
        // Settings: the defaults, and a field left out.
        let s: RollbackSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, RollbackSettings::default());
        let s: RollbackSettings = serde_json::from_str("{\"peers\": 3}").unwrap();
        assert_eq!(s.peers, 3);
        assert_eq!(s.input_delay_ticks, INPUT_DELAY_TICKS);
    }
}
