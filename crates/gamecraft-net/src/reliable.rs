//! The reliable channel: messages that must arrive, in order, over datagrams that may not.
//!
//! What a game master changes, a request and its reply, and an entity's document record are
//! rare and must arrive (`docs/design/networking.md`, *What travels*). An [`Outbox`] cuts each
//! message into numbered units of at most [`FRAGMENT_BYTES`], sends each until it is
//! acknowledged, and sends it again when no acknowledgement came within the caller's resend
//! time. An [`Inbox`] puts the units back in order, drops what it holds already, and hands out
//! each message whole, once. The acknowledgement is the number of the newest unit before which
//! every unit has arrived: one number, cumulative.
//!
//! Every count is capped: a message by [`MAX_MESSAGE_BYTES`], what waits to be sent by
//! [`MAX_QUEUED_BYTES`], and what an inbox holds ahead of the order by [`RELIABLE_WINDOW`]
//! units. A sender never runs further ahead of the acknowledgement than that window, so a unit
//! an inbox drops for being too far ahead is one it was never meant to get yet.

use std::collections::{BTreeMap, VecDeque};

use crate::NetError;

/// The most bytes of a message in one unit.
pub const FRAGMENT_BYTES: usize = 1000;

/// The most bytes of one message: room for a large document's records.
pub const MAX_MESSAGE_BYTES: usize = 8 << 20;

/// The most bytes an outbox holds unacknowledged; one more message is an error.
pub const MAX_QUEUED_BYTES: usize = 64 << 20;

/// How many units a sender sends ahead of the acknowledgement, and an inbox keeps ahead of
/// its order.
pub const RELIABLE_WINDOW: u64 = 512;

/// The bytes a unit costs in a packet besides its own: its number, its flag and its length.
pub const UNIT_OVERHEAD: usize = 16;

/// A piece of a message: its number in the channel, whether it ends a message, and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// The number of the unit, from 1, one more each unit.
    pub seq: u64,
    /// Whether the message ends with this unit.
    pub last: bool,
    /// At most [`FRAGMENT_BYTES`].
    pub bytes: Vec<u8>,
}

/// What a channel counted (AGENTS.md rules 4 and 18).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReliableStats {
    /// Messages pushed to the outbox.
    pub messages_sent: u64,
    /// Units sent, the first time.
    pub units_sent: u64,
    /// Units sent again because no acknowledgement came in time.
    pub units_resent: u64,
    /// Bytes of the units sent, resends included.
    pub bytes_sent: u64,
    /// Messages the inbox handed out whole.
    pub messages_received: u64,
    /// Units the inbox took.
    pub units_received: u64,
    /// Units that arrived a second time.
    pub units_duplicate: u64,
    /// Units that arrived too far ahead of the order and were dropped.
    pub units_too_early: u64,
}

/// Adds to a counter without ever wrapping.
fn count(slot: &mut u64, n: u64) {
    *slot = slot.saturating_add(n);
}

/// A unit waiting for its acknowledgement, with the tick it was last sent at.
#[derive(Clone, Debug)]
struct Pending {
    unit: Unit,
    sent_at: Option<u64>,
}

/// The sending side of a reliable channel.
#[derive(Clone, Debug)]
pub struct Outbox {
    next: u64,
    pending: VecDeque<Pending>,
    queued_bytes: usize,
    stats: ReliableStats,
}

impl Default for Outbox {
    fn default() -> Outbox {
        Outbox::new()
    }
}

impl Outbox {
    /// An outbox with nothing to send; its first unit is number 1.
    pub fn new() -> Outbox {
        Outbox {
            next: 1,
            pending: VecDeque::new(),
            queued_bytes: 0,
            stats: ReliableStats::default(),
        }
    }

    /// Queues a message. One above [`MAX_MESSAGE_BYTES`], or one that would take the queue
    /// above [`MAX_QUEUED_BYTES`], is an error and nothing is queued.
    pub fn push(&mut self, message: &[u8]) -> Result<(), NetError> {
        if message.len() > MAX_MESSAGE_BYTES {
            return Err(NetError::TooLarge {
                what: "a reliable message, in bytes,",
                size: message.len(),
                max: MAX_MESSAGE_BYTES,
            });
        }
        let queued = self.queued_bytes.saturating_add(message.len());
        if queued > MAX_QUEUED_BYTES {
            return Err(NetError::TooLarge {
                what: "the bytes waiting on a reliable channel",
                size: queued,
                max: MAX_QUEUED_BYTES,
            });
        }
        let chunks: Vec<&[u8]> = if message.is_empty() {
            vec![message]
        } else {
            message.chunks(FRAGMENT_BYTES).collect()
        };
        let last = chunks.len().saturating_sub(1);
        for (index, chunk) in chunks.into_iter().enumerate() {
            self.pending.push_back(Pending {
                unit: Unit {
                    seq: self.next,
                    last: index == last,
                    bytes: chunk.to_vec(),
                },
                sent_at: None,
            });
            self.next = self.next.saturating_add(1);
        }
        self.queued_bytes = queued;
        count(&mut self.stats.messages_sent, 1);
        Ok(())
    }

    /// The receiver holds every unit up to `through`: they are done.
    pub fn acknowledge(&mut self, through: u64) {
        while self
            .pending
            .front()
            .is_some_and(|pending| pending.unit.seq <= through)
        {
            if let Some(done) = self.pending.pop_front() {
                self.queued_bytes = self.queued_bytes.saturating_sub(done.unit.bytes.len());
            }
        }
    }

    /// The units to send at tick `now`: those never sent, and those sent at least
    /// `resend_after` ticks ago and not yet acknowledged, in order, within `budget` bytes
    /// (one unit at least, when one is due), at most `max_units` of them, and within
    /// [`RELIABLE_WINDOW`] of the oldest unacknowledged.
    pub fn due(
        &mut self,
        now: u64,
        resend_after: u64,
        budget: usize,
        max_units: usize,
    ) -> Vec<Unit> {
        let mut out: Vec<Unit> = Vec::new();
        let mut used = 0usize;
        let Some(first) = self.pending.front().map(|pending| pending.unit.seq) else {
            return out;
        };
        let end = first.saturating_add(RELIABLE_WINDOW);
        for pending in &mut self.pending {
            if pending.unit.seq >= end {
                break;
            }
            let resend = match pending.sent_at {
                None => false,
                Some(at) if now.saturating_sub(at) >= resend_after.max(1) => true,
                Some(_) => continue,
            };
            let size = pending.unit.bytes.len().saturating_add(UNIT_OVERHEAD);
            if out.len() >= max_units || (!out.is_empty() && used.saturating_add(size) > budget) {
                break;
            }
            used = used.saturating_add(size);
            if resend {
                count(&mut self.stats.units_resent, 1);
            } else {
                count(&mut self.stats.units_sent, 1);
            }
            count(&mut self.stats.bytes_sent, pending.unit.bytes.len() as u64);
            pending.sent_at = Some(now);
            out.push(pending.unit.clone());
        }
        out
    }

    /// Units not yet acknowledged.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Bytes not yet acknowledged.
    pub fn queued_bytes(&self) -> usize {
        self.queued_bytes
    }

    /// What was counted.
    pub fn stats(&self) -> &ReliableStats {
        &self.stats
    }
}

/// The receiving side of a reliable channel.
#[derive(Clone, Debug, Default)]
pub struct Inbox {
    through: u64,
    early: BTreeMap<u64, Unit>,
    partial: Vec<u8>,
    /// The rest of a message that was too long is dropped up to its last unit.
    skipping: bool,
    stats: ReliableStats,
}

impl Inbox {
    /// An inbox that has received nothing.
    pub fn new() -> Inbox {
        Inbox::default()
    }

    /// Takes a unit, and hands out the messages it completes, in order. A unit received
    /// already, or too far ahead, is dropped; one longer than [`FRAGMENT_BYTES`], or one that
    /// makes a message longer than [`MAX_MESSAGE_BYTES`], is an error (that message is lost;
    /// the channel goes on with the next).
    pub fn receive(&mut self, unit: Unit) -> Result<Vec<Vec<u8>>, NetError> {
        if unit.bytes.len() > FRAGMENT_BYTES {
            return Err(NetError::TooLarge {
                what: "a unit of a reliable message, in bytes,",
                size: unit.bytes.len(),
                max: FRAGMENT_BYTES,
            });
        }
        if unit.seq <= self.through || self.early.contains_key(&unit.seq) {
            count(&mut self.stats.units_duplicate, 1);
            return Ok(Vec::new());
        }
        if unit.seq > self.through.saturating_add(RELIABLE_WINDOW) {
            count(&mut self.stats.units_too_early, 1);
            return Ok(Vec::new());
        }
        count(&mut self.stats.units_received, 1);
        self.early.insert(unit.seq, unit);
        let mut out = Vec::new();
        let mut overflow = None;
        while let Some(next) = self.early.remove(&self.through.saturating_add(1)) {
            self.through = next.seq;
            if self.skipping {
                self.skipping = !next.last;
                continue;
            }
            let size = self.partial.len().saturating_add(next.bytes.len());
            if size > MAX_MESSAGE_BYTES {
                self.partial.clear();
                self.skipping = !next.last;
                overflow = Some(size);
                continue;
            }
            self.partial.extend_from_slice(&next.bytes);
            if next.last {
                out.push(std::mem::take(&mut self.partial));
                count(&mut self.stats.messages_received, 1);
            }
        }
        match overflow {
            Some(size) => Err(NetError::TooLarge {
                what: "a reliable message, in bytes,",
                size,
                max: MAX_MESSAGE_BYTES,
            }),
            None => Ok(out),
        }
    }

    /// The acknowledgement: every unit up to this number has arrived.
    pub fn through(&self) -> u64 {
        self.through
    }

    /// What was counted.
    pub fn stats(&self) -> &ReliableStats {
        &self.stats
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Rng;

    #[test]
    fn a_long_message_is_cut_and_comes_back_whole() {
        let mut out = Outbox::new();
        let mut inbox = Inbox::new();
        let message: Vec<u8> = (0..2500u32).map(|i| (i % 251) as u8).collect();
        out.push(&message).unwrap();
        out.push(&[]).unwrap();
        assert_eq!(out.pending(), 4);
        let units = out.due(0, 10, usize::MAX, 64);
        assert_eq!(units.len(), 4);
        let mut got = Vec::new();
        for unit in units.into_iter().rev() {
            got.extend(inbox.receive(unit).unwrap());
        }
        assert_eq!(got, vec![message, Vec::new()]);
        out.acknowledge(inbox.through());
        assert_eq!(out.pending(), 0);
        assert_eq!(out.queued_bytes(), 0);
    }

    #[test]
    fn a_unit_is_sent_again_only_after_the_resend_time() {
        let mut out = Outbox::new();
        out.push(b"hello").unwrap();
        assert_eq!(out.due(0, 5, 1200, 64).len(), 1);
        assert!(out.due(4, 5, 1200, 64).is_empty());
        assert_eq!(out.due(5, 5, 1200, 64).len(), 1);
        assert_eq!(out.stats().units_resent, 1);
        out.acknowledge(1);
        assert!(out.due(50, 5, 1200, 64).is_empty());
    }

    #[test]
    fn the_budget_bounds_a_packet_but_one_unit_always_goes() {
        let mut out = Outbox::new();
        out.push(&[1; 3000]).unwrap();
        assert_eq!(out.due(0, 5, 10, 64).len(), 1);
        assert_eq!(out.due(0, 5, 2100, 64).len(), 2);
    }

    #[test]
    fn under_loss_and_disorder_every_message_arrives_once_and_in_order() {
        let mut rng = Rng::new(5);
        let mut out = Outbox::new();
        let mut inbox = Inbox::new();
        let sent: Vec<Vec<u8>> = (0..200u32)
            .map(|i| vec![i as u8; (i as usize * 37) % 2300])
            .collect();
        let mut got = Vec::new();
        let mut wire: Vec<(u64, Unit)> = Vec::new();
        let mut queue = sent.iter();
        for now in 0..5000u64 {
            if now % 3 == 0
                && let Some(message) = queue.next()
            {
                out.push(message).unwrap();
            }
            for unit in out.due(now, 8, 1200, 64) {
                // A third is lost; the rest arrive within six ticks, in any order, some twice.
                if rng.below(3) == 0 {
                    continue;
                }
                let at = now + 1 + rng.below(6);
                if rng.below(10) == 0 {
                    wire.push((at + 2, unit.clone()));
                }
                wire.push((at, unit));
            }
            let (arrived, waiting): (Vec<_>, Vec<_>) =
                wire.drain(..).partition(|(at, _)| *at <= now);
            wire = waiting;
            for (_, unit) in arrived {
                got.extend(inbox.receive(unit).unwrap());
            }
            // The acknowledgement is lost too, now and then.
            if rng.below(4) != 0 {
                out.acknowledge(inbox.through());
            }
        }
        assert_eq!(got, sent);
        assert_eq!(out.pending(), 0);
        assert!(inbox.stats().units_duplicate > 0);
    }

    #[test]
    fn hostile_units_are_errors_or_dropped_never_panics() {
        let mut inbox = Inbox::new();
        assert!(
            inbox
                .receive(Unit {
                    seq: 1,
                    last: true,
                    bytes: vec![0; FRAGMENT_BYTES + 1],
                })
                .is_err()
        );
        let far = Unit {
            seq: u64::MAX,
            last: true,
            bytes: Vec::new(),
        };
        assert!(inbox.receive(far).unwrap().is_empty());
        assert_eq!(inbox.stats().units_too_early, 1);
        // A message that never ends is cut off at the cap, and the channel goes on.
        let mut seq = 0u64;
        let mut errors = 0;
        while (seq as usize) * FRAGMENT_BYTES <= MAX_MESSAGE_BYTES + FRAGMENT_BYTES {
            seq += 1;
            if inbox
                .receive(Unit {
                    seq,
                    last: false,
                    bytes: vec![1; FRAGMENT_BYTES],
                })
                .is_err()
            {
                errors += 1;
            }
        }
        assert_eq!(errors, 1);
        let end = inbox
            .receive(Unit {
                seq: seq + 1,
                last: true,
                bytes: vec![2],
            })
            .unwrap();
        assert!(end.is_empty(), "the rest of the long message is dropped");
        let next = inbox
            .receive(Unit {
                seq: seq + 2,
                last: true,
                bytes: vec![3],
            })
            .unwrap();
        assert_eq!(next, vec![vec![3]]);
    }

    #[test]
    fn a_message_over_the_cap_is_refused_by_the_outbox() {
        let mut out = Outbox::new();
        assert!(out.push(&vec![0; MAX_MESSAGE_BYTES + 1]).is_err());
        assert_eq!(out.pending(), 0);
    }
}
