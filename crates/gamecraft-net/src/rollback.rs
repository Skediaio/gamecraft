//! Rollback for a small session of peers over [`Link`]s (`docs/design/rollback.md`).
//!
//! A [`Peer`] is one engine [`Session`] seated in a session of peers
//! ([`gamecraft_engine::rollback`]), a link to every other peer, and the frame that ties them:
//! what the links give is read ([`decode`]) and handed to the session, one tick steps, and
//! what the session has to say is put on the links ([`encode`]). The engine does the rest:
//! keeps the records for the input delay, predicts a peer's missing record, steps again from a
//! snapshot when a late record differs, and compares the state hash of every confirmed tick.
//!
//! A packet is JSON today (the typed records of the engine, as they are): a frame that is not
//! one is refused before anything is read, and counted, never a panic. Time is the tick the
//! host hands in, as everywhere in this crate; there is no clock and no thread here.

use gamecraft_engine::rollback::{PeerPacket, RollbackSettings};
use gamecraft_engine::{CommandError, Session};
use gamecraft_world::EntityId;
use serde_json::Value;

use crate::MAX_PACKET_BYTES;
use crate::error::NetError;
use crate::link::{Counters, Link};

/// Encodes `packet` as the frame a link carries.
pub fn encode(packet: &PeerPacket) -> Result<Vec<u8>, NetError> {
    let bytes = serde_json::to_vec(packet).map_err(|e| NetError::Malformed {
        what: "a peer's packet",
        detail: format!("it cannot be written as JSON: {e}"),
    })?;
    if bytes.len() > MAX_PACKET_BYTES {
        return Err(NetError::TooLarge {
            what: "a peer's packet, in bytes,",
            size: bytes.len(),
            max: MAX_PACKET_BYTES,
        });
    }
    Ok(bytes)
}

/// Reads a packet out of the frame `bytes` a link gave. `Err` for any bytes whatever that are
/// not a peer's packet: too long, not JSON, a field missing or unknown, a record that is not
/// one.
pub fn decode(bytes: &[u8]) -> Result<PeerPacket, NetError> {
    if bytes.len() > MAX_PACKET_BYTES {
        return Err(NetError::TooLarge {
            what: "a peer's packet, in bytes,",
            size: bytes.len(),
            max: MAX_PACKET_BYTES,
        });
    }
    serde_json::from_slice(bytes).map_err(|e| NetError::Malformed {
        what: "a peer's packet",
        detail: format!("the frame is not one: {e}"),
    })
}

/// One peer of a session of peers: its session, and a link to every other peer by seat
/// (`None` for its own seat and for a peer not connected yet).
pub struct Peer {
    session: Session,
    settings: RollbackSettings,
    seat: usize,
    links: Vec<Option<Box<dyn Link>>>,
    counters: Vec<Counters>,
}

impl Peer {
    /// The session `session` (playing, at tick 0) becomes peer `seat` of a session of
    /// `settings`: seat 0 opens it, a joiner takes a seat from 1. It plays `own`, or else the
    /// `seat`-th character in id order. `Err` (the engine's sentence) when it cannot.
    pub fn new(
        mut session: Session,
        settings: RollbackSettings,
        seat: usize,
        own: Option<Vec<EntityId>>,
    ) -> Result<Peer, String> {
        if seat == 0 {
            session.open_rollback(settings, own)?;
        } else {
            session.join_rollback(settings, seat, own)?;
        }
        let mut links = Vec::new();
        let mut counters = Vec::new();
        for _ in 0..settings.peers {
            links.push(None);
            counters.push(Counters::default());
        }
        Ok(Peer {
            session,
            settings,
            seat,
            links,
            counters,
        })
    }

    /// The peer `seat` joined, as the host heard its handshake: its link, and the characters
    /// it plays (`entities`, or else the `seat`-th character in id order).
    pub fn connect(
        &mut self,
        seat: usize,
        link: Box<dyn Link>,
        entities: Option<Vec<EntityId>>,
    ) -> Result<(), String> {
        if seat == self.seat {
            return Err("a peer's own seat has no link to itself".into());
        }
        let Some(slot) = self.links.get_mut(seat) else {
            return Err(format!(
                "seat {seat} is no seat of a session of {} peers",
                self.settings.peers
            ));
        };
        self.session.rollback_peer_joined(seat, entities)?;
        *slot = Some(link);
        Ok(())
    }

    /// The peer `seat` left, as the host heard it: nothing waits for it any more and its
    /// link is let go of.
    pub fn disconnect(&mut self, seat: usize) -> Result<(), String> {
        if let Some(slot) = self.links.get_mut(seat) {
            *slot = None;
        }
        self.session.rollback_peer_left(seat)
    }

    /// The engine session.
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The engine session, to send a command to (`sim.input`, `sim.state`); the frame is
    /// [`Peer::frame`].
    pub fn session_mut(&mut self) -> &mut Session {
        &mut self.session
    }

    /// This peer's seat.
    pub fn seat(&self) -> usize {
        self.seat
    }

    /// The tick the session stepped to.
    pub fn tick(&self) -> u64 {
        self.session
            .rollback()
            .map_or(0, |rollback| rollback.tick())
    }

    /// What this peer knows and counted (`sim.state`'s `rollback`), or `None` once the session
    /// ended.
    pub fn state(&self) -> Option<Value> {
        self.session.rollback_json()
    }

    /// What the links carried, by seat.
    pub fn counters(&self) -> &[Counters] {
        &self.counters
    }

    /// One frame at tick `now`: every link is read and what it gives is handed to the session
    /// (bytes that are not a packet are counted and dropped), one tick steps
    /// ([`Session::run`] of `sim.step {ticks: 1}`), and the packets of the frame go on their
    /// links. The answer is the step's; its error is a step's (a peer beyond the window, a
    /// link that refused a frame), and then nothing was sent.
    pub fn frame(&mut self, now: u64) -> Result<Value, CommandError> {
        self.read(now);
        let answer = self
            .session
            .run("sim.step", &serde_json::json!({"ticks": 1}))?;
        self.write(now)
            .map_err(|e| CommandError::Failed(format!("the packet did not go on its link: {e}")))?;
        Ok(answer)
    }

    /// Reads what the links give at tick `now` into the session; the step is the host's.
    pub fn read(&mut self, now: u64) {
        for seat in 0..self.links.len() {
            let Some(Some(link)) = self.links.get_mut(seat) else {
                continue;
            };
            while let Some(frame) = link.receive(now) {
                let len = frame.len();
                if let Some(counter) = self.counters.get_mut(seat) {
                    counter.received(len);
                }
                match decode(&frame) {
                    Ok(packet) => self.session.rollback_deliver(seat, packet),
                    Err(_) => self.session.rollback_refuse_packet(),
                }
            }
        }
    }

    /// Puts the packets the session has to say on their links at tick `now`.
    pub fn write(&mut self, now: u64) -> Result<(), NetError> {
        let outbox = self.session.rollback_take_outbox();
        for (seat, packet) in outbox {
            let frame = encode(&packet)?;
            let Some(Some(link)) = self.links.get_mut(seat) else {
                continue;
            };
            if let Some(counter) = self.counters.get_mut(seat) {
                counter.sent(frame.len());
            }
            link.send(now, frame)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_engine::rollback::{ConfirmedHash, EntityInput, TickInputs};
    use gamecraft_sim::Input;

    fn packet() -> PeerPacket {
        PeerPacket {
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
        }
    }

    #[test]
    fn a_packet_round_trips_through_its_frame() {
        let frame = encode(&packet()).unwrap();
        assert_eq!(decode(&frame).unwrap(), packet());
    }

    #[test]
    fn any_other_bytes_are_refused_never_a_panic() {
        let bad: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"not json".to_vec(),
            b"{}".to_vec(),
            b"null".to_vec(),
            b"[1,2,3]".to_vec(),
            br#"{"tick": 1, "ack": 0, "inputs": [], "confirmed": null, "extra": 1}"#.to_vec(),
            br#"{"tick": -1, "ack": 0, "inputs": [], "confirmed": null}"#.to_vec(),
            br#"{"tick": 1, "ack": 0, "inputs": [{"tick": 1, "records": [{"entity": 3, "input": {"forward": "fast"}}]}], "confirmed": null}"#.to_vec(),
            vec![0u8; MAX_PACKET_BYTES + 1],
            (0..=255u8).collect(),
        ];
        for bytes in bad {
            assert!(decode(&bytes).is_err(), "{bytes:?}");
        }
        // The longest frame that is still read.
        let frame = encode(&packet()).unwrap();
        assert!(decode(&frame).is_ok());
        assert!(decode(&vec![b' '; MAX_PACKET_BYTES]).is_err());
    }
}
