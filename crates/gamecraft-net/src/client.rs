//! The client's side of replication: the replicas it was sent, and the acknowledgement it
//! sends back.
//!
//! A client holds, for every entity the server told it of, the newest state and the tick it
//! is of ([`Held`]), and a short history of earlier states: a record that is a difference
//! names the packet whose state it is a difference from, and that state must still be there.
//!
//! Packets arrive lost, repeated and overtaken, and the rules that keep a client right are
//! few. A packet that was already received, or that is older than the acknowledgement's
//! window, is dropped. A record older than the newest state of its entity is kept only as
//! history, or dropped when its own baseline was let go already. An entity that left stays
//! left for older packets (a tombstone with the number of
//! the packet that said so). And a packet with a record whose baseline is missing is not
//! acknowledged, so the server never takes it for a baseline; that baseline ages out and the
//! entity then comes whole.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use gamecraft_world::EntityId;

use crate::control::Check;
use crate::interest::interest_hash;
use crate::packet::{InputPacket, RecordBody, StatePacket};
use crate::replica::Replica;
use crate::{ACK_WINDOW, HISTORY_KEEP, NetError};

/// A state of an entity as a client holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held {
    /// The server's tick the state is of.
    pub tick: u64,
    /// The number of the packet that carried it.
    pub seq: u64,
    /// The state.
    pub replica: Replica,
}

/// What a client counted (AGENTS.md rules 4 and 18).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientStats {
    /// Packets received, good or not.
    pub packets_received: u64,
    /// Their bytes.
    pub bytes_received: u64,
    /// Packets that were not packets of this protocol.
    pub bad_packets: u64,
    /// Packets received a second time.
    pub duplicates: u64,
    /// Packets older than the acknowledgement's window.
    pub too_old: u64,
    /// Records applied as the newest state of their entity.
    pub records_applied: u64,
    /// Records that were older than the state already held.
    pub records_stale: u64,
    /// Records whose baseline was not held.
    pub missing_baselines: u64,
    /// Entities that left.
    pub leaves_applied: u64,
    /// Packets sent.
    pub packets_sent: u64,
    /// Their bytes.
    pub bytes_sent: u64,
}

/// Adds to a counter without ever wrapping.
fn count(slot: &mut u64, n: u64) {
    *slot = slot.saturating_add(n);
}

/// The states of one entity a client keeps, oldest first by packet number.
#[derive(Clone, Debug, Default)]
struct Track {
    history: VecDeque<Held>,
}

impl Track {
    fn newest(&self) -> Option<&Held> {
        self.history.back()
    }

    fn at(&self, seq: u64) -> Option<&Held> {
        self.history.iter().find(|held| held.seq == seq)
    }

    /// Keeps `held` in order of packet number; a state of a packet already kept is dropped.
    fn insert(&mut self, held: Held) {
        match self.history.iter().position(|kept| kept.seq >= held.seq) {
            None => self.history.push_back(held),
            Some(index) => {
                if self
                    .history
                    .get(index)
                    .is_some_and(|kept| kept.seq != held.seq)
                {
                    self.history.insert(index, held);
                }
            }
        }
    }

    /// Drops the states of packets before `seq`, the newest state aside.
    fn drop_before(&mut self, seq: u64) {
        while self.history.len() > 1 && self.history.front().is_some_and(|held| held.seq < seq) {
            self.history.pop_front();
        }
    }
}

/// One client's replicas of the server's world.
#[derive(Clone, Debug, Default)]
pub struct Client {
    /// The number of the newest state packet received and acknowledged; 0 for none.
    newest_seq: u64,
    /// Bit `i`: packet `newest_seq - 1 - i` was received too.
    mask: u64,
    /// The newest tick of the server a packet named.
    server_tick: u64,
    /// The newest input of this client the server says it took.
    input_ack: u64,
    tracks: BTreeMap<EntityId, Track>,
    /// The entities that left, each with the number of the packet that said so.
    tombstones: BTreeMap<EntityId, u64>,
    /// The number of the last input packet sent.
    input_seq: u64,
    /// The state packets received whole and acknowledged, back to [`HISTORY_KEEP`]: what the
    /// interest hash counts ([`Client::interest`]).
    marked: BTreeSet<u64>,
    stats: ClientStats,
}

impl Client {
    /// A client that holds nothing yet.
    pub fn new() -> Client {
        Client::default()
    }

    /// The newest state held of `id`, `None` when the entity is not held.
    pub fn held(&self, id: EntityId) -> Option<&Held> {
        self.tracks.get(&id).and_then(Track::newest)
    }

    /// Every entity held with its newest state, in id order.
    pub fn entities(&self) -> impl Iterator<Item = (EntityId, &Held)> + '_ {
        self.tracks
            .iter()
            .filter_map(|(id, track)| track.newest().map(|held| (*id, held)))
    }

    /// How many entities are held.
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether no entity is held.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// The newest tick of the server a packet named.
    pub fn server_tick(&self) -> u64 {
        self.server_tick
    }

    /// The number of the newest input packet the server says it took; 0 for none.
    pub fn input_ack(&self) -> u64 {
        self.input_ack
    }

    /// What was counted.
    pub fn stats(&self) -> &ClientStats {
        &self.stats
    }

    /// Whether the packet numbered `seq` was received already, or is too old to tell.
    fn seen(&mut self, seq: u64) -> bool {
        if seq > self.newest_seq {
            return false;
        }
        let age = self.newest_seq - seq;
        if age == 0 {
            count(&mut self.stats.duplicates, 1);
            return true;
        }
        if age > ACK_WINDOW {
            count(&mut self.stats.too_old, 1);
            return true;
        }
        if (self.mask >> (age - 1)) & 1 == 1 {
            count(&mut self.stats.duplicates, 1);
            return true;
        }
        false
    }

    /// The interest hash of what the client holds as of the state packet `through`
    /// ([`crate::interest`]): for every entity, the newest state from a packet up to `through`
    /// that it acknowledged. The server's [`Server::interest`](crate::Server::interest) of the
    /// same packet is equal unless something went wrong.
    pub fn interest(&self, through: u64) -> Check {
        let states = self.tracks.iter().filter_map(|(id, track)| {
            let held = track
                .history
                .iter()
                .rev()
                .find(|held| held.seq <= through && self.marked.contains(&held.seq))?;
            Some((*id, held.seq, &held.replica))
        });
        let (count, hash) = interest_hash(states);
        Check {
            through,
            count,
            hash,
        }
    }

    /// Writes `replica` over the newest state held of `id`, as a protocol bug or a memory gone
    /// wrong would: what the interest hash is there to find. For tests and tools; `false` when
    /// the entity is not held.
    pub fn overwrite(&mut self, id: EntityId, replica: Replica) -> bool {
        match self
            .tracks
            .get_mut(&id)
            .and_then(|track| track.history.back_mut())
        {
            Some(held) => {
                held.replica = replica;
                true
            }
            None => false,
        }
    }

    /// Marks the packet numbered `seq` as received, for the next acknowledgement.
    fn mark(&mut self, seq: u64) {
        self.marked.insert(seq);
        if seq > self.newest_seq {
            let shift = seq - self.newest_seq;
            self.mask = if shift >= 64 { 0 } else { self.mask << shift };
            if self.newest_seq != 0 && shift <= ACK_WINDOW {
                self.mask |= 1u64 << (shift - 1);
            }
            self.newest_seq = seq;
        } else {
            let age = self.newest_seq - seq;
            if (1..=ACK_WINDOW).contains(&age) {
                self.mask |= 1u64 << (age - 1);
            }
        }
    }

    /// Takes a state packet of the server. Any bytes whatever give `Ok` or an error; an
    /// error changes nothing but the count of bad packets.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<(), NetError> {
        count(&mut self.stats.packets_received, 1);
        count(&mut self.stats.bytes_received, bytes.len() as u64);
        let packet = match StatePacket::decode(bytes) {
            Ok(packet) => packet,
            Err(error) => {
                count(&mut self.stats.bad_packets, 1);
                return Err(error);
            }
        };
        if self.seen(packet.seq) {
            return Ok(());
        }
        let seq = packet.seq;
        let mut complete = true;
        for record in &packet.records {
            if self
                .tombstones
                .get(&record.id)
                .is_some_and(|left| *left >= seq)
            {
                count(&mut self.stats.records_stale, 1);
                continue;
            }
            let track = self.tracks.get(&record.id);
            let newest = track.and_then(Track::newest).map(|held| held.seq);
            let is_news = newest.is_none_or(|newest| newest < seq);
            let (replica, base) = match record.body {
                RecordBody::Full(replica) => (replica, None),
                RecordBody::Delta { base_seq, delta } => {
                    match track.and_then(|track| track.at(base_seq)) {
                        Some(base) => (delta.apply(&base.replica), Some(base_seq)),
                        // An overtaken record whose baseline a newer record already let
                        // go: the newer state is held, and nothing is missing.
                        None if !is_news => {
                            count(&mut self.stats.records_stale, 1);
                            continue;
                        }
                        None => {
                            count(&mut self.stats.missing_baselines, 1);
                            complete = false;
                            continue;
                        }
                    }
                }
            };
            let track = self.tracks.entry(record.id).or_default();
            track.insert(Held {
                tick: packet.tick,
                seq,
                replica,
            });
            if is_news {
                count(&mut self.stats.records_applied, 1);
                // The server's baseline for this entity only moves forward: nothing before
                // the one it just used is needed again.
                if let Some(base_seq) = base {
                    track.drop_before(base_seq);
                }
                track.drop_before(seq.saturating_sub(HISTORY_KEEP));
            } else {
                count(&mut self.stats.records_stale, 1);
            }
        }
        for id in &packet.leaves {
            let newer_held = self
                .tracks
                .get(id)
                .and_then(Track::newest)
                .is_some_and(|held| held.seq > seq);
            if newer_held {
                continue;
            }
            if self.tracks.remove(id).is_some() {
                count(&mut self.stats.leaves_applied, 1);
            }
            let left = self.tombstones.entry(*id).or_insert(seq);
            *left = (*left).max(seq);
        }
        if complete {
            self.mark(seq);
            self.server_tick = self.server_tick.max(packet.tick);
            self.input_ack = self.input_ack.max(packet.input_ack);
        }
        let horizon = self.newest_seq.saturating_sub(HISTORY_KEEP);
        self.tombstones.retain(|_, left| *left >= horizon);
        self.marked = self.marked.split_off(&horizon);
        Ok(())
    }

    /// The next packet to the server: the acknowledgement of what was received, and `input`
    /// for the tick `tick` (empty for an acknowledgement alone). An input above
    /// [`MAX_INPUT_BYTES`](crate::MAX_INPUT_BYTES) is an error.
    pub fn input_packet(&mut self, tick: u64, input: &[u8]) -> Result<Vec<u8>, NetError> {
        let inputs = if input.is_empty() {
            Vec::new()
        } else {
            vec![input.to_vec()]
        };
        self.input_packet_of(tick, inputs)
    }

    /// The next packet to the server with several inputs: those of the ticks up to `tick`,
    /// oldest first, the last for `tick` ([`InputPacket::inputs`]). At most
    /// [`MAX_INPUTS_PER_PACKET`](crate::MAX_INPUTS_PER_PACKET).
    pub fn input_packet_of(
        &mut self,
        tick: u64,
        inputs: Vec<Vec<u8>>,
    ) -> Result<Vec<u8>, NetError> {
        let packet = InputPacket {
            seq: self.input_seq.saturating_add(1),
            ack: self.newest_seq,
            ack_mask: self.mask,
            tick,
            inputs,
        };
        let bytes = packet.encode()?;
        self.input_seq = packet.seq;
        count(&mut self.stats.packets_sent, 1);
        count(&mut self.stats.bytes_sent, bytes.len() as u64);
        Ok(bytes)
    }

    /// The number of the last input packet built; 0 for none.
    pub fn input_seq(&self) -> u64 {
        self.input_seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::{Record, is_acknowledged};
    use crate::replica::{Delta, Kind};

    fn replica(x: f64) -> Replica {
        Replica::from_parts(Kind::Character, [x, 0.0, 0.0], [0.0; 3], [0.0; 3], 0)
    }

    fn full(seq: u64, id: u64, x: f64) -> Vec<u8> {
        StatePacket {
            seq,
            tick: seq * 3,
            input_ack: 0,
            leaves: Vec::new(),
            records: vec![Record {
                id: EntityId(id),
                body: RecordBody::Full(replica(x)),
            }],
        }
        .encode()
    }

    fn delta(seq: u64, id: u64, base_seq: u64, from: f64, to: f64) -> Vec<u8> {
        StatePacket {
            seq,
            tick: seq * 3,
            input_ack: 0,
            leaves: Vec::new(),
            records: vec![Record {
                id: EntityId(id),
                body: RecordBody::Delta {
                    base_seq,
                    delta: Delta::between(&replica(from), &replica(to)),
                },
            }],
        }
        .encode()
    }

    fn leave(seq: u64, id: u64) -> Vec<u8> {
        StatePacket {
            seq,
            tick: seq * 3,
            input_ack: 0,
            leaves: vec![EntityId(id)],
            records: Vec::new(),
        }
        .encode()
    }

    fn ack_of(client: &mut Client) -> InputPacket {
        InputPacket::decode(&client.input_packet(0, &[]).unwrap()).unwrap()
    }

    #[test]
    fn a_difference_is_applied_to_the_state_it_names() {
        let mut client = Client::new();
        client.receive(&full(1, 7, 1.0)).unwrap();
        client.receive(&delta(2, 7, 1, 1.0, 1.5)).unwrap();
        let held = client.held(EntityId(7)).unwrap();
        assert_eq!(held.replica, replica(1.5));
        assert_eq!(held.tick, 6);
        assert_eq!(held.seq, 2);
    }

    #[test]
    fn a_repeated_packet_changes_nothing() {
        let mut client = Client::new();
        client.receive(&full(1, 7, 1.0)).unwrap();
        client.receive(&full(1, 7, 1.0)).unwrap();
        assert_eq!(client.stats().duplicates, 1);
        assert_eq!(client.stats().records_applied, 1);
    }

    #[test]
    fn an_overtaken_packet_does_not_replace_newer_state_and_is_acknowledged() {
        let mut client = Client::new();
        client.receive(&full(1, 7, 1.0)).unwrap();
        client.receive(&delta(3, 7, 1, 1.0, 3.0)).unwrap();
        client.receive(&delta(2, 7, 1, 1.0, 2.0)).unwrap();
        assert_eq!(client.held(EntityId(7)).unwrap().replica, replica(3.0));
        assert_eq!(client.stats().records_stale, 1);
        let ack = ack_of(&mut client);
        for seq in 1..=3 {
            assert!(is_acknowledged(seq, ack.ack, ack.ack_mask), "{seq}");
        }
        // The overtaken state is history: the server may take it for a baseline.
        client.receive(&delta(4, 7, 2, 2.0, 4.0)).unwrap();
        assert_eq!(client.held(EntityId(7)).unwrap().replica, replica(4.0));
    }

    #[test]
    fn an_overtaken_record_whose_baseline_was_let_go_is_stale_not_missing() {
        let mut client = Client::new();
        client.receive(&full(1, 7, 1.0)).unwrap();
        client.receive(&delta(2, 7, 1, 1.0, 2.0)).unwrap();
        // Packet 4 uses packet 2 as its baseline, so packet 1's state is let go.
        client.receive(&delta(4, 7, 2, 2.0, 4.0)).unwrap();
        // Packet 3, overtaken, still names packet 1.
        client.receive(&delta(3, 7, 1, 1.0, 3.0)).unwrap();
        assert_eq!(client.stats().missing_baselines, 0);
        assert_eq!(client.stats().records_stale, 1);
        assert_eq!(client.held(EntityId(7)).unwrap().replica, replica(4.0));
        let ack = ack_of(&mut client);
        for seq in 1..=4 {
            assert!(is_acknowledged(seq, ack.ack, ack.ack_mask), "{seq}");
        }
    }

    #[test]
    fn a_missing_baseline_is_counted_and_its_packet_not_acknowledged() {
        let mut client = Client::new();
        client.receive(&full(1, 7, 1.0)).unwrap();
        client.receive(&delta(3, 8, 2, 1.0, 2.0)).unwrap();
        assert_eq!(client.stats().missing_baselines, 1);
        assert!(client.held(EntityId(8)).is_none());
        let ack = ack_of(&mut client);
        assert!(is_acknowledged(1, ack.ack, ack.ack_mask));
        assert!(!is_acknowledged(3, ack.ack, ack.ack_mask));
    }

    #[test]
    fn an_entity_that_left_stays_left_for_older_packets() {
        let mut client = Client::new();
        client.receive(&full(1, 7, 1.0)).unwrap();
        client.receive(&leave(3, 7)).unwrap();
        assert!(client.held(EntityId(7)).is_none());
        client.receive(&full(2, 7, 2.0)).unwrap();
        assert!(client.held(EntityId(7)).is_none());
        // It enters again with a newer packet.
        client.receive(&full(4, 7, 4.0)).unwrap();
        assert_eq!(client.held(EntityId(7)).unwrap().replica, replica(4.0));
        // And a leave older than that does not take it away again.
        let mut late = Client::new();
        late.receive(&full(4, 7, 4.0)).unwrap();
        late.receive(&leave(3, 7)).unwrap();
        assert_eq!(late.held(EntityId(7)).unwrap().replica, replica(4.0));
    }

    #[test]
    fn the_acknowledgement_names_the_newest_packet_and_those_before_it() {
        let mut client = Client::new();
        for seq in [1u64, 2, 4, 7] {
            client.receive(&full(seq, 7, seq as f64)).unwrap();
        }
        let ack = ack_of(&mut client);
        assert_eq!(ack.ack, 7);
        for (seq, want) in [
            (1u64, true),
            (2, true),
            (3, false),
            (4, true),
            (5, false),
            (6, false),
            (7, true),
        ] {
            assert_eq!(is_acknowledged(seq, ack.ack, ack.ack_mask), want, "{seq}");
        }
        // A jump of more than the window forgets what was before it.
        client.receive(&full(200, 7, 0.0)).unwrap();
        let ack = ack_of(&mut client);
        assert_eq!((ack.ack, ack.ack_mask), (200, 0));
        // A packet older than the window is dropped.
        client.receive(&full(100, 7, 9.0)).unwrap();
        assert_eq!(client.stats().too_old, 1);
        assert_eq!(client.held(EntityId(7)).unwrap().replica, replica(0.0));
    }

    #[test]
    fn bad_bytes_are_an_error_and_are_counted() {
        let mut client = Client::new();
        assert!(client.receive(&[]).is_err());
        assert!(client.receive(&[1, 1]).is_err());
        assert!(client.receive(&[0xff; 40]).is_err());
        assert_eq!(client.stats().bad_packets, 3);
        assert!(client.is_empty());
    }
}
