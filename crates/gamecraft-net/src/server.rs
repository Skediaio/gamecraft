//! The server's side of replication: for each client, what is relevant, what goes first and
//! what it is a difference from.
//!
//! [`Server::send`] is called after every tick with the replicas of the world
//! ([`capture`](crate::capture)); every `send_every_ticks` it builds one packet per client:
//!
//! 1. **Relevancy.** An entity enters a client's relevant set within `enter_m` of one of the
//!    client's view points and leaves it beyond `leave_m`; the band between is hysteresis. A
//!    client's own entities are always relevant.
//! 2. **News.** A relevant entity has news when its replica differs from the *baseline*: the
//!    newest state of it the client acknowledged.
//! 3. **Priority.** Every entity with news gains priority by its closeness; the highest are
//!    written until the packet's byte budget is full, and what was written starts from zero.
//!    What waits keeps gaining, so nothing starves.
//! 4. **Differences.** A record is the difference from the baseline, or the state whole when
//!    there is none (or it is too old, or of another kind).
//!
//! [`Server::receive`] takes a client's packet: its acknowledgement moves the baselines of
//! every entity the acknowledged packets carried, and its input is handed back to the caller.
//!
//! Nothing here is resent because it was lost. An entity whose state was not acknowledged has
//! news in the next packet, and is sent as it is *then*.

use crate::grid::Grid;
use std::collections::{BTreeMap, VecDeque};

use gamecraft_world::EntityId;

use crate::control::Check;
use crate::interest::interest_hash;
use crate::packet::{InputPacket, Record, RecordBody, StatePacket, is_acknowledged};
use crate::replica::{Delta, Replica, quantise_mm};
use crate::wire::{MAX_VARINT_BYTES, Writer};
use crate::{
    BASELINE_MAX_AGE, MAX_CLIENTS, MAX_PACKET_BYTES, MAX_RECORDS_PER_PACKET, MAX_VIEW_POINTS,
    NetError, RESEND_AFTER_PACKETS, SENT_WINDOW,
};

/// The most entities one client owns.
pub const MAX_OWNED: usize = 16;

/// The smallest byte budget of a packet: room for its head and a record.
pub const MIN_PACKET_BUDGET_BYTES: usize = 64;

/// The largest radius of relevancy, metres.
pub const MAX_RADIUS_M: f64 = 1.0e9;

/// The priority an entity at `near_m` or nearer gains per packet; further away it gains this
/// times the square of `near_m` over its distance, and always at least 1.
const PRIORITY_NEAR: i128 = 1000;

/// The bytes kept free for the count of records, which is written after them.
const COUNT_RESERVE: usize = 2;

/// Who a packet is for: a client of the server, by the number the host gave it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(pub u32);

/// How a server replicates. Every number is data (AGENTS.md rule 8).
#[derive(Clone, Debug, PartialEq)]
pub struct ServerConfig {
    /// A packet goes to each client every this many ticks. 1 to 600; default 3 (twenty a
    /// second at sixty ticks).
    pub send_every_ticks: u32,
    /// The most bytes of a packet, a client's own entities aside.
    /// [`MIN_PACKET_BUDGET_BYTES`] to [`MAX_PACKET_BYTES`]; default 1200.
    pub packet_budget_bytes: usize,
    /// An entity becomes relevant within this distance of a view point, metres. Above 0, at
    /// most [`MAX_RADIUS_M`]; default 1000.
    pub enter_m: f64,
    /// A relevant entity stops being so beyond this distance of every view point, metres. At
    /// least `enter_m`; default 1100.
    pub leave_m: f64,
    /// Within this distance an entity has the highest priority, metres; beyond it the
    /// priority falls with the square of the distance. Above 0; default 50.
    pub near_m: f64,
    /// The most entities relevant to one client at once, the nearest first. 1 to 65536;
    /// default 4096.
    pub max_entities: usize,
}

impl Default for ServerConfig {
    fn default() -> ServerConfig {
        ServerConfig {
            send_every_ticks: 3,
            packet_budget_bytes: 1200,
            enter_m: 1000.0,
            leave_m: 1100.0,
            near_m: 50.0,
            max_entities: 4096,
        }
    }
}

/// Whether `metres` is a finite radius from `least` to [`MAX_RADIUS_M`].
fn radius_between(metres: f64, least: f64) -> bool {
    metres.is_finite() && (least..=MAX_RADIUS_M).contains(&metres)
}

impl ServerConfig {
    /// Whether every field is within what it may be; the error names the field.
    pub fn validate(&self) -> Result<(), NetError> {
        if !(1..=600).contains(&self.send_every_ticks) {
            return Err(NetError::Config {
                field: "send_every_ticks",
                detail: format!(
                    "{}; a packet goes out every 1 to 600 ticks (3 is twenty a second)",
                    self.send_every_ticks
                ),
            });
        }
        if !(MIN_PACKET_BUDGET_BYTES..=MAX_PACKET_BYTES).contains(&self.packet_budget_bytes) {
            return Err(NetError::Config {
                field: "packet_budget_bytes",
                detail: format!(
                    "{}; a packet has {MIN_PACKET_BUDGET_BYTES} to {MAX_PACKET_BYTES} bytes \
                     (1200 fits a datagram on most paths)",
                    self.packet_budget_bytes
                ),
            });
        }
        if !radius_between(self.enter_m, f64::MIN_POSITIVE) {
            return Err(NetError::Config {
                field: "enter_m",
                detail: format!(
                    "{}; the radius of relevancy is a number of metres above 0 and at most \
                     {MAX_RADIUS_M}, such as 1000",
                    self.enter_m
                ),
            });
        }
        if !radius_between(self.leave_m, self.enter_m) {
            return Err(NetError::Config {
                field: "leave_m",
                detail: format!(
                    "{}; an entity leaves at a distance of at least `enter_m` ({}) and at most \
                     {MAX_RADIUS_M} metres, such as a tenth more than `enter_m`",
                    self.leave_m, self.enter_m
                ),
            });
        }
        if !radius_between(self.near_m, f64::MIN_POSITIVE) {
            return Err(NetError::Config {
                field: "near_m",
                detail: format!(
                    "{}; the distance of highest priority is a number of metres above 0 and at \
                     most {MAX_RADIUS_M}, such as 50",
                    self.near_m
                ),
            });
        }
        if !(1..=65_536).contains(&self.max_entities) {
            return Err(NetError::Config {
                field: "max_entities",
                detail: format!(
                    "{}; a client has 1 to 65536 relevant entities at once",
                    self.max_entities
                ),
            });
        }
        Ok(())
    }
}

/// A client's inputs as the server received them, for the host to apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// The number of the packet that carried them.
    pub seq: u64,
    /// The tick the newest is for.
    pub tick: u64,
    /// The inputs of the ticks up to `tick`, oldest first, as the client wrote them: the
    /// last is for `tick`. The earlier ones repeat what earlier packets carried, in case
    /// those were lost.
    pub inputs: Vec<Vec<u8>>,
}

impl Input {
    /// The newest input: the one for `tick`.
    pub fn newest(&self) -> Option<&[u8]> {
        self.inputs.last().map(Vec::as_slice)
    }

    /// The inputs with the tick each is for, oldest first.
    pub fn by_tick(&self) -> impl Iterator<Item = (u64, &[u8])> + '_ {
        let first = self
            .tick
            .saturating_sub((self.inputs.len() as u64).saturating_sub(1));
        self.inputs
            .iter()
            .enumerate()
            .map(move |(i, input)| (first.saturating_add(i as u64), input.as_slice()))
    }
}

/// What the server counted for one client (AGENTS.md rules 4 and 18).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeerStats {
    /// State packets built for the client.
    pub packets_sent: u64,
    /// Their bytes.
    pub bytes_sent: u64,
    /// The largest of them, bytes.
    pub largest_packet_bytes: u64,
    /// Records that carried a state whole.
    pub records_full: u64,
    /// Records that carried a difference.
    pub records_delta: u64,
    /// Leaves written, repeats included.
    pub leaves_sent: u64,
    /// Records that had news and did not fit the budget of their packet.
    pub deferred: u64,
    /// Distances computed to decide relevancy: the entities of the grid's cells near the
    /// client times its view points, every packet.
    pub distance_tests: u64,
    /// Distances testing every entity would have cost: entities times view points.
    pub all_pairs: u64,
    /// Cells of the grid looked at.
    pub cells_looked: u64,
    /// Packets received from the client.
    pub packets_received: u64,
    /// Their bytes.
    pub bytes_received: u64,
    /// Packets that were not packets of this protocol.
    pub bad_packets: u64,
    /// Input packets that were older than one already taken.
    pub stale_inputs: u64,
}

/// Adds to a counter without ever wrapping.
fn count(slot: &mut u64, n: u64) {
    *slot = slot.saturating_add(n);
}

/// A packet the server sent and still waits for the acknowledgement of.
#[derive(Clone, Debug)]
struct Sent {
    seq: u64,
    records: Vec<(EntityId, Replica)>,
    leaves: Vec<EntityId>,
}

/// The configuration as the numbers a packet is built with.
#[derive(Clone, Copy, Debug)]
struct Limits {
    send_every_ticks: u64,
    budget: usize,
    enter2: i128,
    leave2: i128,
    /// The leave radius, millimetres: how far the grid is searched.
    leave_mm: i64,
    near2: i128,
    max_entities: usize,
}

/// The server's work in its last packet tick ([`Server::work`]), counted, not timed
/// (AGENTS.md rule 18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The tick.
    pub tick: u64,
    /// The entities replicated.
    pub entities: u64,
    /// The clients a packet was built for.
    pub clients: u64,
    /// Distances computed to decide relevancy, all clients together.
    pub distance_tests: u64,
    /// What testing every entity against every view point of every client would have cost.
    pub all_pairs: u64,
    /// Cells of the grid looked at, all clients together.
    pub cells_looked: u64,
    /// Bytes of the packets built.
    pub bytes: u64,
}

/// What the server knows of one client.
#[derive(Clone, Debug)]
struct Peer {
    /// The entities the client plays: its view points, and always relevant.
    owned: Vec<EntityId>,
    /// View points besides them, millimetres.
    extra_views: Vec<[i64; 3]>,
    /// The view points of the last packet, for when the owned entities are gone.
    last_views: Vec<[i64; 3]>,
    /// The relevant entities, each with the number of the packet it entered with.
    relevant: BTreeMap<EntityId, u64>,
    /// The priority each entity with news has gathered.
    priority: BTreeMap<EntityId, u64>,
    /// The newest state of each entity the client acknowledged, with its packet's number.
    baselines: BTreeMap<EntityId, (u64, Replica)>,
    /// The newest state of each entity that was sent and not yet acknowledged.
    in_flight: BTreeMap<EntityId, (u64, Replica)>,
    /// The entities the client must still be told left, each with the number of the packet
    /// that first said so.
    leaving: BTreeMap<EntityId, u64>,
    /// The packets not yet acknowledged, oldest first.
    sent: VecDeque<Sent>,
    /// The number of the next packet.
    next_seq: u64,
    /// The number of the newest input packet taken.
    input_seq: u64,
    /// The newest state packet the client acknowledged.
    acked_through: u64,
    stats: PeerStats,
}

/// The square of the distance between two points, millimetres squared.
fn distance2(a: &[i64; 3], b: &[i64; 3]) -> i128 {
    a.iter()
        .zip(b.iter())
        .map(|(p, q)| {
            let d = i128::from(*p) - i128::from(*q);
            d.saturating_mul(d)
        })
        .fold(0i128, i128::saturating_add)
}

/// The square of the distance from `at` to the nearest of `views`; `None` without views.
fn nearest2(views: &[[i64; 3]], at: &[i64; 3]) -> Option<i128> {
    views.iter().map(|view| distance2(view, at)).min()
}

/// What an entity with news gains per packet, by the square of its distance.
fn gain(distance2: i128, near2: i128) -> u64 {
    let near2 = near2.max(1);
    let far2 = distance2.max(near2);
    let scaled = near2.saturating_mul(PRIORITY_NEAR) / far2;
    u64::try_from(scaled).unwrap_or(u64::MAX).saturating_add(1)
}

impl Peer {
    fn new(owned: Vec<EntityId>) -> Peer {
        Peer {
            owned,
            extra_views: Vec::new(),
            last_views: Vec::new(),
            relevant: BTreeMap::new(),
            priority: BTreeMap::new(),
            baselines: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            leaving: BTreeMap::new(),
            sent: VecDeque::new(),
            next_seq: 1,
            input_seq: 0,
            acked_through: 0,
            stats: PeerStats::default(),
        }
    }

    /// The entity is no longer relevant: everything known of it goes, and the client is told
    /// from the packet numbered `seq` on.
    fn forget(&mut self, id: EntityId, seq: u64) {
        self.relevant.remove(&id);
        self.priority.remove(&id);
        self.baselines.remove(&id);
        self.in_flight.remove(&id);
        self.leaving.insert(id, seq);
    }

    /// Decides what is relevant now, and returns the squared distance of every relevant
    /// entity to the nearest view point.
    fn update_relevancy(
        &mut self,
        limits: Limits,
        seq: u64,
        world: &BTreeMap<EntityId, Replica>,
        grid: &Grid,
    ) -> BTreeMap<EntityId, i128> {
        let mut views: Vec<[i64; 3]> = self
            .owned
            .iter()
            .filter_map(|id| world.get(id))
            .map(|replica| replica.position_mm)
            .collect();
        views.extend(self.extra_views.iter().copied());
        if views.is_empty() {
            views.clone_from(&self.last_views);
        } else {
            self.last_views.clone_from(&views);
        }

        let mut distances = BTreeMap::new();
        let mut gone = Vec::new();
        let mut entering: Vec<(i128, EntityId)> = Vec::new();
        // Only the entities in the grid's cells within the leave radius of a view point can be
        // relevant, besides the client's own and what is relevant now (which leaves).
        let (mut candidates, cells) = grid.near(&views, limits.leave_mm);
        count(&mut self.stats.cells_looked, cells);
        count(
            &mut self.stats.all_pairs,
            (world.len() as u64).saturating_mul(views.len() as u64),
        );
        candidates.extend(self.relevant.keys().copied());
        candidates.extend(self.owned.iter().copied());
        for id in &candidates {
            let Some(replica) = world.get(id) else {
                continue;
            };
            let owned = self.owned.contains(id);
            let nearest = nearest2(&views, &replica.position_mm);
            count(&mut self.stats.distance_tests, views.len() as u64);
            if self.relevant.contains_key(id) {
                if owned || nearest.is_some_and(|d| d <= limits.leave2) {
                    distances.insert(*id, nearest.unwrap_or(0));
                } else {
                    gone.push(*id);
                }
            } else if owned {
                entering.push((0, *id));
            } else if let Some(d) = nearest.filter(|d| *d <= limits.enter2) {
                entering.push((d, *id));
            }
        }
        gone.extend(
            self.relevant
                .keys()
                .filter(|id| !world.contains_key(*id))
                .copied(),
        );
        for id in gone {
            self.forget(id, seq);
        }
        // The nearest first, so that the cap keeps what is closest.
        entering.sort();
        for (d, id) in entering {
            if self.owned.contains(&id) || self.relevant.len() < limits.max_entities {
                self.relevant.insert(id, seq);
                self.leaving.remove(&id);
                distances.insert(id, d);
            }
        }
        distances
    }

    /// Builds the packet of this tick.
    fn build(
        &mut self,
        limits: Limits,
        tick: u64,
        world: &BTreeMap<EntityId, Replica>,
        grid: &Grid,
    ) -> Vec<u8> {
        let seq = self.next_seq;
        let distances = self.update_relevancy(limits, seq, world, grid);

        // The entities with news, each having gained for this packet.
        let mut candidates: Vec<(bool, u64, EntityId)> = Vec::new();
        for id in self.relevant.keys() {
            let Some(now) = world.get(id) else {
                continue;
            };
            if self.baselines.get(id).is_some_and(|(_, base)| base == now) {
                self.priority.remove(id);
                continue;
            }
            let waits_for_ack = self.in_flight.get(id).is_some_and(|(sent, state)| {
                state == now && seq.saturating_sub(*sent) < RESEND_AFTER_PACKETS
            });
            if waits_for_ack {
                continue;
            }
            let distance = distances.get(id).copied().unwrap_or(0);
            let slot = self.priority.entry(*id).or_insert(0);
            *slot = slot.saturating_add(gain(distance, limits.near2));
            candidates.push((self.owned.contains(id), *slot, *id));
        }
        // The client's own first, then the highest priority, then the lowest id.
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));

        let mut w = StatePacket::write_head(seq, tick, self.input_seq);
        let max_leaves =
            (limits.budget / 2 / MAX_VARINT_BYTES as usize).min(MAX_RECORDS_PER_PACKET);
        let leaves: Vec<EntityId> = self.leaving.keys().copied().take(max_leaves).collect();
        w.var_u64(leaves.len() as u64);
        for id in &leaves {
            w.var_u64(id.0);
        }
        count(&mut self.stats.leaves_sent, leaves.len() as u64);

        let mut body = Writer::new();
        let mut written: Vec<(EntityId, Replica)> = Vec::new();
        for (owned, _, id) in candidates {
            let Some(now) = world.get(&id) else {
                continue;
            };
            let record = Record {
                id,
                body: match self.baselines.get(&id) {
                    Some((base_seq, base))
                        if base.kind == now.kind
                            && seq.saturating_sub(*base_seq) <= BASELINE_MAX_AGE =>
                    {
                        RecordBody::Delta {
                            base_seq: *base_seq,
                            delta: Delta::between(base, now),
                        }
                    }
                    _ => RecordBody::Full(*now),
                },
            };
            let mut one = Writer::new();
            record.write(seq, &mut one);
            let size = w.len() + COUNT_RESERVE + body.len() + one.len();
            let limit = if owned {
                MAX_PACKET_BYTES
            } else {
                limits.budget
            };
            if size > limit || written.len() >= MAX_RECORDS_PER_PACKET {
                count(&mut self.stats.deferred, 1);
                continue;
            }
            body.raw(one.as_bytes());
            match record.body {
                RecordBody::Full(_) => count(&mut self.stats.records_full, 1),
                RecordBody::Delta { .. } => count(&mut self.stats.records_delta, 1),
            }
            self.in_flight.insert(id, (seq, *now));
            self.priority.insert(id, 0);
            written.push((id, *now));
        }
        w.var_u64(written.len() as u64);
        w.raw(body.as_bytes());

        self.sent.push_back(Sent {
            seq,
            records: written,
            leaves,
        });
        while self.sent.len() > SENT_WINDOW {
            self.sent.pop_front();
        }
        self.next_seq = seq.saturating_add(1);
        let bytes = w.into_bytes();
        count(&mut self.stats.packets_sent, 1);
        count(&mut self.stats.bytes_sent, bytes.len() as u64);
        self.stats.largest_packet_bytes = self.stats.largest_packet_bytes.max(bytes.len() as u64);
        bytes
    }

    /// The client received the packets `ack` and `mask` name: what they carried becomes the
    /// baseline, and the leaves they carried are done.
    fn acknowledge(&mut self, ack: u64, mask: u64) {
        if ack == 0 {
            return;
        }
        self.acked_through = self.acked_through.max(ack);
        let mut kept = VecDeque::with_capacity(self.sent.len());
        for sent in std::mem::take(&mut self.sent) {
            if !is_acknowledged(sent.seq, ack, mask) {
                kept.push_back(sent);
                continue;
            }
            for (id, replica) in sent.records {
                // A packet from before the entity (re-)entered says nothing of it now: the
                // client dropped that state when it was told the entity left.
                let Some(entered) = self.relevant.get(&id) else {
                    continue;
                };
                if sent.seq < *entered {
                    continue;
                }
                if self
                    .baselines
                    .get(&id)
                    .is_none_or(|(base, _)| *base < sent.seq)
                {
                    self.baselines.insert(id, (sent.seq, replica));
                }
                if self
                    .in_flight
                    .get(&id)
                    .is_some_and(|(flight, _)| *flight == sent.seq)
                {
                    self.in_flight.remove(&id);
                }
            }
            for id in sent.leaves {
                if self.leaving.get(&id).is_some_and(|left| sent.seq >= *left) {
                    self.leaving.remove(&id);
                }
            }
        }
        self.sent = kept;
    }
}

/// The server's replication of one world to its clients.
#[derive(Clone, Debug)]
pub struct Server {
    config: ServerConfig,
    limits: Limits,
    peers: BTreeMap<ClientId, Peer>,
    work: Work,
}

/// The square of a radius in metres, as millimetres squared.
fn radius2(metres: f64) -> i128 {
    let mm = i128::from(quantise_mm(metres));
    mm.saturating_mul(mm)
}

impl Server {
    /// A server without clients; an invalid configuration is an error that names its field.
    pub fn new(config: ServerConfig) -> Result<Server, NetError> {
        config.validate()?;
        let limits = Limits {
            send_every_ticks: u64::from(config.send_every_ticks),
            budget: config.packet_budget_bytes,
            enter2: radius2(config.enter_m),
            leave2: radius2(config.leave_m),
            leave_mm: quantise_mm(config.leave_m),
            near2: radius2(config.near_m),
            max_entities: config.max_entities,
        };
        Ok(Server {
            config,
            limits,
            peers: BTreeMap::new(),
            work: Work::default(),
        })
    }

    /// The configuration.
    pub fn config(&self) -> &ServerConfig {
        &self.config
    }

    /// Adds a client that plays the entities `owned` (at most [`MAX_OWNED`]; none for a
    /// spectator, who needs [`Server::set_view_points`]).
    pub fn add_client(&mut self, id: ClientId, owned: &[EntityId]) -> Result<(), NetError> {
        if self.peers.contains_key(&id) {
            return Err(NetError::ClientExists(id.0));
        }
        if self.peers.len() >= MAX_CLIENTS {
            return Err(NetError::TooLarge {
                what: "the number of clients",
                size: self.peers.len().saturating_add(1),
                max: MAX_CLIENTS,
            });
        }
        if owned.len() > MAX_OWNED {
            return Err(NetError::TooLarge {
                what: "the number of entities a client owns",
                size: owned.len(),
                max: MAX_OWNED,
            });
        }
        self.peers.insert(id, Peer::new(owned.to_vec()));
        Ok(())
    }

    /// Removes a client and everything known of it.
    pub fn remove_client(&mut self, id: ClientId) -> Result<(), NetError> {
        self.peers
            .remove(&id)
            .map(|_| ())
            .ok_or(NetError::UnknownClient(id.0))
    }

    /// Gives a connected client other entities to play than it did (a seat made a player
    /// while it is connected): from its next packet they are its own view points. Its packet
    /// numbers and its baselines go on, so the acknowledgements of what it was sent before are
    /// still of packets it was sent (a client added anew numbers its packets from the first).
    /// At most [`MAX_OWNED`].
    pub fn set_owned(&mut self, id: ClientId, owned: &[EntityId]) -> Result<(), NetError> {
        if owned.len() > MAX_OWNED {
            return Err(NetError::TooLarge {
                what: "the number of entities a client owns",
                size: owned.len(),
                max: MAX_OWNED,
            });
        }
        let peer = self
            .peers
            .get_mut(&id)
            .ok_or(NetError::UnknownClient(id.0))?;
        peer.owned = owned.to_vec();
        Ok(())
    }

    /// Gives a client view points besides its own entities, metres: a free camera's place. At
    /// most [`MAX_VIEW_POINTS`]; an empty list takes them away.
    pub fn set_view_points(&mut self, id: ClientId, points: &[[f64; 3]]) -> Result<(), NetError> {
        if points.len() > MAX_VIEW_POINTS {
            return Err(NetError::TooLarge {
                what: "the number of view points",
                size: points.len(),
                max: MAX_VIEW_POINTS,
            });
        }
        let peer = self
            .peers
            .get_mut(&id)
            .ok_or(NetError::UnknownClient(id.0))?;
        peer.extra_views = points.iter().map(|p| p.map(quantise_mm)).collect();
        Ok(())
    }

    /// The view points of a client as of its last packet, world metres: its own entities and
    /// the points it was given. Empty for an unknown client.
    pub fn view_points(&self, id: ClientId) -> Vec<[f64; 3]> {
        self.peers
            .get(&id)
            .map(|peer| {
                peer.last_views
                    .iter()
                    .map(|p| p.map(crate::replica::mm_to_m))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The clients, in id order.
    pub fn clients(&self) -> impl Iterator<Item = ClientId> + '_ {
        self.peers.keys().copied()
    }

    /// The entities relevant to a client as of its last packet, in id order.
    pub fn relevant(&self, id: ClientId) -> Result<Vec<EntityId>, NetError> {
        self.peers
            .get(&id)
            .map(|peer| peer.relevant.keys().copied().collect())
            .ok_or(NetError::UnknownClient(id.0))
    }

    /// The newest state of `entity` the client acknowledged, `None` when it holds none.
    pub fn acknowledged(&self, id: ClientId, entity: EntityId) -> Option<&Replica> {
        self.peers
            .get(&id)
            .and_then(|peer| peer.baselines.get(&entity))
            .map(|(_, replica)| replica)
    }

    /// The interest hash of what the server believes the client holds
    /// (`docs/design/networking.md`, *What determinism is still for*): every baseline, the
    /// newest state of a relevant entity the client acknowledged, with its packet's number, as
    /// of the newest packet it acknowledged. The client hashes the same of what it holds
    /// ([`Client::interest`](crate::Client::interest)); a difference is a protocol bug.
    pub fn interest(&self, id: ClientId) -> Result<Check, NetError> {
        let peer = self.peers.get(&id).ok_or(NetError::UnknownClient(id.0))?;
        let (count, hash) = interest_hash(
            peer.baselines
                .iter()
                .map(|(entity, (seq, replica))| (*entity, *seq, replica)),
        );
        Ok(Check {
            through: peer.acked_through,
            count,
            hash,
        })
    }

    /// Forgets every baseline of a client and what is in flight to it, so that every entity
    /// relevant to it is sent whole again, most urgent first: the repair of a difference the
    /// interest hash found.
    pub fn resend_whole(&mut self, id: ClientId) -> Result<(), NetError> {
        let peer = self
            .peers
            .get_mut(&id)
            .ok_or(NetError::UnknownClient(id.0))?;
        peer.baselines.clear();
        peer.in_flight.clear();
        Ok(())
    }

    /// What was counted for a client.
    pub fn stats(&self, id: ClientId) -> Result<&PeerStats, NetError> {
        self.peers
            .get(&id)
            .map(|peer| &peer.stats)
            .ok_or(NetError::UnknownClient(id.0))
    }

    /// Called after every tick with the replicas of the world: on a tick that is a multiple
    /// of `send_every_ticks`, one packet for each client, in id order; otherwise nothing.
    pub fn send(
        &mut self,
        tick: u64,
        world: &BTreeMap<EntityId, Replica>,
    ) -> Vec<(ClientId, Vec<u8>)> {
        if tick.checked_rem(self.limits.send_every_ticks) != Some(0) {
            return Vec::new();
        }
        let limits = self.limits;
        if self.peers.is_empty() {
            return Vec::new();
        }
        let grid = Grid::new(limits.leave_mm, world);
        let mut work = Work {
            tick,
            entities: world.len() as u64,
            clients: self.peers.len() as u64,
            ..Work::default()
        };
        let packets = self
            .peers
            .iter_mut()
            .map(|(id, peer)| {
                let before = (
                    peer.stats.distance_tests,
                    peer.stats.all_pairs,
                    peer.stats.cells_looked,
                );
                let packet = peer.build(limits, tick, world, &grid);
                count(
                    &mut work.distance_tests,
                    peer.stats.distance_tests.saturating_sub(before.0),
                );
                count(
                    &mut work.all_pairs,
                    peer.stats.all_pairs.saturating_sub(before.1),
                );
                count(
                    &mut work.cells_looked,
                    peer.stats.cells_looked.saturating_sub(before.2),
                );
                count(&mut work.bytes, packet.len() as u64);
                (*id, packet)
            })
            .collect();
        self.work = work;
        packets
    }

    /// The server's work in its last packet tick: entities, clients, the distances tested
    /// against what testing every pair would cost, the grid's cells looked at, bytes.
    pub fn work(&self) -> Work {
        self.work
    }

    /// Takes a packet of a client. Its acknowledgement moves the client's baselines; its
    /// input, when it has one and is newer than every input taken before, is returned for the
    /// host to apply. Any bytes whatever give that or an error, and an error changes nothing
    /// but the count of bad packets.
    pub fn receive(&mut self, from: ClientId, bytes: &[u8]) -> Result<Option<Input>, NetError> {
        let peer = self
            .peers
            .get_mut(&from)
            .ok_or(NetError::UnknownClient(from.0))?;
        count(&mut peer.stats.packets_received, 1);
        count(&mut peer.stats.bytes_received, bytes.len() as u64);
        let packet = match InputPacket::decode(bytes) {
            Ok(packet) => packet,
            Err(error) => {
                count(&mut peer.stats.bad_packets, 1);
                return Err(error);
            }
        };
        if packet.ack >= peer.next_seq {
            count(&mut peer.stats.bad_packets, 1);
            return Err(NetError::Malformed {
                what: "acknowledgement",
                detail: format!(
                    "it acknowledges packet {}, and the newest packet sent to this client is \
                     {}",
                    packet.ack,
                    peer.next_seq.saturating_sub(1)
                ),
            });
        }
        peer.acknowledge(packet.ack, packet.ack_mask);
        if packet.seq <= peer.input_seq {
            count(&mut peer.stats.stale_inputs, 1);
            return Ok(None);
        }
        peer.input_seq = packet.seq;
        if packet.inputs.is_empty() {
            return Ok(None);
        }
        Ok(Some(Input {
            seq: packet.seq,
            tick: packet.tick,
            inputs: packet.inputs,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invalid_configuration_names_its_field() {
        let cases: [(&str, ServerConfig); 6] = [
            (
                "send_every_ticks",
                ServerConfig {
                    send_every_ticks: 0,
                    ..ServerConfig::default()
                },
            ),
            (
                "packet_budget_bytes",
                ServerConfig {
                    packet_budget_bytes: 8,
                    ..ServerConfig::default()
                },
            ),
            (
                "enter_m",
                ServerConfig {
                    enter_m: f64::NAN,
                    ..ServerConfig::default()
                },
            ),
            (
                "leave_m",
                ServerConfig {
                    leave_m: 10.0,
                    ..ServerConfig::default()
                },
            ),
            (
                "near_m",
                ServerConfig {
                    near_m: 0.0,
                    ..ServerConfig::default()
                },
            ),
            (
                "max_entities",
                ServerConfig {
                    max_entities: 0,
                    ..ServerConfig::default()
                },
            ),
        ];
        for (field, config) in cases {
            match Server::new(config) {
                Err(NetError::Config { field: named, .. }) => assert_eq!(named, field),
                other => panic!("{field}: {other:?}"),
            }
        }
        assert!(Server::new(ServerConfig::default()).is_ok());
    }

    #[test]
    fn priority_falls_with_the_square_of_the_distance_and_never_to_zero() {
        let near2 = radius2(50.0);
        assert_eq!(gain(0, near2), 1001);
        assert_eq!(gain(radius2(50.0), near2), 1001);
        assert_eq!(gain(radius2(100.0), near2), 251);
        assert_eq!(gain(radius2(500.0), near2), 11);
        assert_eq!(gain(radius2(1.0e9), near2), 1);
        assert_eq!(gain(i128::MAX, 0), 1);
    }

    #[test]
    fn a_client_is_added_once_and_an_unknown_one_is_named() {
        let mut server = Server::new(ServerConfig::default()).unwrap();
        server.add_client(ClientId(1), &[EntityId(1)]).unwrap();
        assert_eq!(
            server.add_client(ClientId(1), &[]),
            Err(NetError::ClientExists(1))
        );
        assert_eq!(
            server.receive(ClientId(2), &[]),
            Err(NetError::UnknownClient(2))
        );
        assert_eq!(
            server.remove_client(ClientId(2)),
            Err(NetError::UnknownClient(2))
        );
        let too_many = [EntityId(1); MAX_OWNED + 1];
        assert!(matches!(
            server.add_client(ClientId(3), &too_many),
            Err(NetError::TooLarge { .. })
        ));
        let points = [[0.0; 3]; MAX_VIEW_POINTS + 1];
        assert!(matches!(
            server.set_view_points(ClientId(1), &points),
            Err(NetError::TooLarge { .. })
        ));
        server.remove_client(ClientId(1)).unwrap();
        assert_eq!(server.clients().count(), 0);
    }

    #[test]
    fn a_client_given_a_character_goes_on_being_acknowledged_and_sees_from_it() {
        let empty = BTreeMap::new();
        let mut server = Server::new(ServerConfig::default()).unwrap();
        server.add_client(ClientId(1), &[]).unwrap();
        let ack = |seq: u64| {
            let packet = InputPacket {
                seq: seq + 1,
                ack: seq,
                ack_mask: 0,
                tick: 0,
                inputs: Vec::new(),
            };
            packet.encode().unwrap()
        };
        // Three packets went out, and the client acknowledged the third.
        for tick in [0, 3, 6] {
            assert_eq!(server.send(tick, &empty).len(), 1);
        }
        server.receive(ClientId(1), &ack(2)).unwrap();
        assert!(server.view_points(ClientId(1)).is_empty());

        // Given a character: the next packet is the fourth, and acknowledging it is no error.
        let character = Replica::from_parts(
            crate::replica::Kind::Character,
            [5.0, 0.0, -2.0],
            [0.0; 3],
            [0.0; 3],
            0,
        );
        let world = BTreeMap::from([(EntityId(7), character)]);
        server.set_owned(ClientId(1), &[EntityId(7)]).unwrap();
        assert_eq!(server.send(9, &world).len(), 1);
        assert!(server.receive(ClientId(1), &ack(3)).is_ok());
        assert_eq!(server.stats(ClientId(1)).unwrap().bad_packets, 0);
        // Its character is where it looks from, and it is told of it.
        assert_eq!(server.view_points(ClientId(1)), vec![[5.0, 0.0, -2.0]]);
        assert_eq!(server.relevant(ClientId(1)).unwrap(), vec![EntityId(7)]);

        let too_many = [EntityId(1); MAX_OWNED + 1];
        assert!(matches!(
            server.set_owned(ClientId(1), &too_many),
            Err(NetError::TooLarge { .. })
        ));
        assert_eq!(
            server.set_owned(ClientId(2), &[]),
            Err(NetError::UnknownClient(2))
        );
    }

    #[test]
    fn an_acknowledgement_of_a_packet_never_sent_is_an_error() {
        let mut server = Server::new(ServerConfig::default()).unwrap();
        server.add_client(ClientId(1), &[]).unwrap();
        let packet = InputPacket {
            seq: 1,
            ack: 5,
            ack_mask: 0,
            tick: 0,
            inputs: Vec::new(),
        };
        let result = server.receive(ClientId(1), &packet.encode().unwrap());
        assert!(matches!(
            result,
            Err(NetError::Malformed {
                what: "acknowledgement",
                ..
            })
        ));
        assert_eq!(server.stats(ClientId(1)).unwrap().bad_packets, 1);
    }
}
