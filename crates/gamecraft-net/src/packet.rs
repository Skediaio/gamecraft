//! The two packets of the protocol, of version [`PROTOCOL_VERSION`] (`crate`): version 1 until
//! 2026-12-27, version 2 since the words of a fall travel in a session packet (`Message::Falls`),
//! version 3 since 2026-12-29, when a peer's packet says under which holders of seats its told
//! hashes stand (`gamecraft_engine::rollback::PeerPacket::holders`), version 4 the same day,
//! when a peer's packet says under which holders its told hash was confirmed
//! (`PeerPacket::holders`), a newcomer's welcome carries an empty seat's last word
//! and characters (`relay::Empty`), a seat's last word carries the records of its last
//! ticks from the lowest head a joiner still needs, and version 5 the same day, when a
//! character's record may carry `grab` (`input::KEYS`'s last field, written only while it is
//! on): a build of version 4 reads 42 fields and refuses a record with that byte. Version 6
//! since 2026-12-31: the bytes are those of 5, and a peer of 5 simulates no burst
//! (`docs/design/burst.md`).
//!
//! A **state packet** goes from the server to one client: its number, the tick it is of, the
//! newest input of that client the server has taken, the entities that left the client's
//! relevant set, and the records of entities, each whole or as a difference from a state the
//! client acknowledged. An **input packet** goes from a client to the server: its number, the
//! acknowledgement of the state packets it received (the newest number and a mask of the
//! [`ACK_WINDOW`](crate::ACK_WINDOW) before it), the tick of its newest input, and the inputs
//! of that tick and the ticks just before it that the server has not yet acknowledged, oldest
//! first, so a lost packet costs nothing: the next one repeats what it carried.
//!
//! Both begin with the protocol version and a byte saying which packet it is. Reading never
//! trusts a count: it is capped by a constant and by the bytes that are left.

use gamecraft_world::EntityId;

use crate::replica::{Delta, Replica};
use crate::wire::{Reader, Writer};
use crate::{
    MAX_INPUT_BYTES, MAX_INPUTS_PER_PACKET, MAX_PACKET_BYTES, MAX_RECORDS_PER_PACKET, NetError,
    PROTOCOL_VERSION,
};

/// The byte of a state packet.
pub(crate) const TYPE_STATE: u8 = 1;
/// The byte of an input packet.
pub(crate) const TYPE_INPUT: u8 = 2;
/// The byte of a session packet: the reliable channel ([`crate::control`]).
pub(crate) const TYPE_SESSION: u8 = 3;
/// The byte of a client's hello.
pub(crate) const TYPE_HELLO: u8 = 4;
/// The byte of the server's welcome.
pub(crate) const TYPE_WELCOME: u8 = 5;
/// The byte of the server's refusal.
pub(crate) const TYPE_REFUSE: u8 = 6;
/// The byte of an echo, which measures a link's round trip ([`crate::echo`]).
pub(crate) const TYPE_ECHO: u8 = 7;

/// The type of a packet, read from its first two bytes: the version must be this build's.
/// What follows is not read.
pub fn packet_type(bytes: &[u8]) -> Result<u8, NetError> {
    let mut r = Reader::new(bytes);
    let version = r.u8("protocol version")?;
    if version != PROTOCOL_VERSION {
        return Err(NetError::Version {
            got: version,
            want: PROTOCOL_VERSION,
        });
    }
    r.u8("packet type")
}
/// A record that carries the state whole.
const TAG_FULL: u8 = 0;
/// A record that carries a difference.
const TAG_DELTA: u8 = 1;

/// What a record says of its entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordBody {
    /// The state, whole.
    Full(Replica),
    /// The difference from the state the packet numbered `base_seq` carried for this entity.
    Delta {
        /// The number of the packet whose state is the baseline.
        base_seq: u64,
        /// What changed since.
        delta: Delta,
    },
}

/// One entity's state in a state packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    /// The entity.
    pub id: EntityId,
    /// Its state, whole or as a difference.
    pub body: RecordBody,
}

/// What the server tells one client, every few ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatePacket {
    /// The number of this packet for this client, from 1, one more each packet.
    pub seq: u64,
    /// The server's tick the states are of.
    pub tick: u64,
    /// The number of the newest input packet of this client the server has taken; 0 for none.
    pub input_ack: u64,
    /// The entities that are no longer relevant to the client, or no longer exist.
    pub leaves: Vec<EntityId>,
    /// The states.
    pub records: Vec<Record>,
}

/// What a client tells the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputPacket {
    /// The number of this packet, from 1, one more each packet.
    pub seq: u64,
    /// The number of the newest state packet received; 0 for none.
    pub ack: u64,
    /// Bit `i` says that state packet `ack - 1 - i` was received too.
    pub ack_mask: u64,
    /// The tick the newest input is for.
    pub tick: u64,
    /// The inputs of the ticks up to `tick`, one a tick, oldest first: the last is for `tick`,
    /// the one before it for `tick - 1`, and so on. Each at most [`MAX_INPUT_BYTES`], at most
    /// [`MAX_INPUTS_PER_PACKET`] of them; none for an acknowledgement alone.
    pub inputs: Vec<Vec<u8>>,
}

/// Writes the version and the packet's type.
pub(crate) fn header(w: &mut Writer, packet_type: u8) {
    w.u8(PROTOCOL_VERSION);
    w.u8(packet_type);
}

/// Reads the version and the packet's type, and refuses a packet that is too long, of another
/// version or of another type.
pub(crate) fn read_header(bytes: &[u8], want_type: u8) -> Result<Reader<'_>, NetError> {
    if bytes.len() > MAX_PACKET_BYTES {
        return Err(NetError::TooLarge {
            what: "a packet, in bytes,",
            size: bytes.len(),
            max: MAX_PACKET_BYTES,
        });
    }
    let mut r = Reader::new(bytes);
    let version = r.u8("protocol version")?;
    if version != PROTOCOL_VERSION {
        return Err(NetError::Version {
            got: version,
            want: PROTOCOL_VERSION,
        });
    }
    let packet_type = r.u8("packet type")?;
    if packet_type != want_type {
        return Err(NetError::Malformed {
            what: "packet type",
            detail: format!(
                "{packet_type} where {want_type} was expected; a client sends input (2), \
                 session (3) and hello (4) packets, a server state (1), session (3), welcome \
                 (5) and refusal (6) packets"
            ),
        });
    }
    Ok(r)
}

impl Record {
    /// Writes this record for the packet numbered `seq`: the entity, then the state whole or
    /// how many packets back its baseline is and the difference.
    pub fn write(&self, seq: u64, w: &mut Writer) {
        w.var_u64(self.id.0);
        match &self.body {
            RecordBody::Full(replica) => {
                w.u8(TAG_FULL);
                replica.write_full(w);
            }
            RecordBody::Delta { base_seq, delta } => {
                w.u8(TAG_DELTA);
                w.var_u64(seq.saturating_sub(*base_seq));
                delta.write(w);
            }
        }
    }

    /// Reads a record of the packet numbered `seq`.
    fn read(seq: u64, r: &mut Reader<'_>) -> Result<Record, NetError> {
        let id = EntityId(r.var_u64("record entity")?);
        let tag = r.u8("record tag")?;
        let body = match tag {
            TAG_FULL => RecordBody::Full(Replica::read_full(r)?),
            TAG_DELTA => {
                let age = r.var_u64("record baseline")?;
                if age == 0 || age >= seq {
                    return Err(NetError::Malformed {
                        what: "record baseline",
                        detail: format!(
                            "a baseline {age} packets before packet {seq}; a baseline is an \
                             earlier packet, 1 to {} back",
                            seq.saturating_sub(1)
                        ),
                    });
                }
                RecordBody::Delta {
                    base_seq: seq.saturating_sub(age),
                    delta: Delta::read(r)?,
                }
            }
            other => {
                return Err(NetError::Malformed {
                    what: "record tag",
                    detail: format!("{other} is no tag; 0 is a whole state and 1 a difference"),
                });
            }
        };
        Ok(Record { id, body })
    }
}

impl StatePacket {
    /// The bytes of the packet before its leaves and records.
    pub fn write_head(seq: u64, tick: u64, input_ack: u64) -> Writer {
        let mut w = Writer::new();
        header(&mut w, TYPE_STATE);
        w.var_u64(seq);
        w.var_u64(tick);
        w.var_u64(input_ack);
        w
    }

    /// The packet as bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = StatePacket::write_head(self.seq, self.tick, self.input_ack);
        w.var_u64(self.leaves.len() as u64);
        for id in &self.leaves {
            w.var_u64(id.0);
        }
        w.var_u64(self.records.len() as u64);
        for record in &self.records {
            record.write(self.seq, &mut w);
        }
        w.into_bytes()
    }

    /// Reads a state packet. Any bytes whatever give a packet or an error.
    pub fn decode(bytes: &[u8]) -> Result<StatePacket, NetError> {
        let mut r = read_header(bytes, TYPE_STATE)?;
        let seq = r.var_u64("packet number")?;
        if seq == 0 {
            return Err(NetError::Malformed {
                what: "packet number",
                detail: "0; packets are numbered from 1".to_string(),
            });
        }
        let tick = r.var_u64("tick")?;
        let input_ack = r.var_u64("input acknowledgement")?;
        let leave_count = r.count("leaves", MAX_RECORDS_PER_PACKET)?;
        let mut leaves = Vec::with_capacity(leave_count);
        for _ in 0..leave_count {
            leaves.push(EntityId(r.var_u64("leave")?));
        }
        let record_count = r.count("records", MAX_RECORDS_PER_PACKET)?;
        let mut records = Vec::with_capacity(record_count);
        for _ in 0..record_count {
            records.push(Record::read(seq, &mut r)?);
        }
        r.finish("state packet")?;
        Ok(StatePacket {
            seq,
            tick,
            input_ack,
            leaves,
            records,
        })
    }
}

impl InputPacket {
    /// The packet as bytes; an input above [`MAX_INPUT_BYTES`], or more than
    /// [`MAX_INPUTS_PER_PACKET`] inputs, is an error.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        if self.inputs.len() > MAX_INPUTS_PER_PACKET {
            return Err(NetError::TooLarge {
                what: "the inputs of one packet",
                size: self.inputs.len(),
                max: MAX_INPUTS_PER_PACKET,
            });
        }
        if let Some(long) = self.inputs.iter().find(|i| i.len() > MAX_INPUT_BYTES) {
            return Err(NetError::TooLarge {
                what: "an input, in bytes,",
                size: long.len(),
                max: MAX_INPUT_BYTES,
            });
        }
        if (self.inputs.len() as u64) > self.tick.saturating_add(1) {
            return Err(NetError::Malformed {
                what: "inputs",
                detail: format!(
                    "{} inputs end at tick {}, so the first would be before tick 0",
                    self.inputs.len(),
                    self.tick
                ),
            });
        }
        let mut w = Writer::new();
        header(&mut w, TYPE_INPUT);
        w.var_u64(self.seq);
        w.var_u64(self.ack);
        w.var_u64(self.ack_mask);
        w.var_u64(self.tick);
        w.var_u64(self.inputs.len() as u64);
        for input in &self.inputs {
            w.var_u64(input.len() as u64);
            w.raw(input);
        }
        Ok(w.into_bytes())
    }

    /// Reads an input packet. Any bytes whatever give a packet or an error.
    pub fn decode(bytes: &[u8]) -> Result<InputPacket, NetError> {
        let mut r = read_header(bytes, TYPE_INPUT)?;
        let seq = r.var_u64("packet number")?;
        if seq == 0 {
            return Err(NetError::Malformed {
                what: "packet number",
                detail: "0; packets are numbered from 1".to_string(),
            });
        }
        let ack = r.var_u64("acknowledgement")?;
        let ack_mask = r.var_u64("acknowledgement mask")?;
        let tick = r.var_u64("tick")?;
        let count = r.count("inputs", MAX_INPUTS_PER_PACKET)?;
        if (count as u64) > tick.saturating_add(1) {
            return Err(NetError::Malformed {
                what: "inputs",
                detail: format!(
                    "{count} inputs end at tick {tick}, so the first would be before tick 0"
                ),
            });
        }
        let mut inputs = Vec::with_capacity(count);
        for _ in 0..count {
            let len = r.count("input", MAX_INPUT_BYTES)?;
            inputs.push(r.take(len, "input")?.to_vec());
        }
        r.finish("input packet")?;
        Ok(InputPacket {
            seq,
            ack,
            ack_mask,
            tick,
            inputs,
        })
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

/// Whether the acknowledgement `ack` with `mask` covers the packet numbered `seq`.
pub fn is_acknowledged(seq: u64, ack: u64, mask: u64) -> bool {
    if seq == 0 || seq > ack {
        return false;
    }
    let age = ack - seq;
    if age == 0 {
        return true;
    }
    age <= crate::ACK_WINDOW && (mask >> (age - 1)) & 1 == 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replica::Kind;

    fn sample() -> StatePacket {
        let a = Replica::from_parts(
            Kind::Character,
            [12.5, 3.0, -40.25],
            [90.0, 0.0, 0.0],
            [1.5, 0.0, 0.0],
            1,
        );
        let b = Replica::from_parts(
            Kind::Character,
            [12.6, 3.0, -40.25],
            [91.0, 0.0, 0.0],
            [1.5, 0.0, 0.0],
            1,
        );
        StatePacket {
            seq: 9,
            tick: 12_345,
            input_ack: 77,
            leaves: vec![EntityId(4), EntityId(900)],
            records: vec![
                Record {
                    id: EntityId(1),
                    body: RecordBody::Full(a),
                },
                Record {
                    id: EntityId(2),
                    body: RecordBody::Delta {
                        base_seq: 6,
                        delta: Delta::between(&a, &b),
                    },
                },
            ],
        }
    }

    #[test]
    fn a_state_packet_comes_back_as_it_went() {
        let packet = sample();
        assert_eq!(StatePacket::decode(&packet.encode()).unwrap(), packet);
    }

    #[test]
    fn an_input_packet_comes_back_as_it_went() {
        let packet = InputPacket {
            seq: 3,
            ack: 9,
            ack_mask: 0b1011,
            tick: 12_400,
            inputs: vec![vec![1, 2, 3], vec![4], vec![5, 6]],
        };
        assert_eq!(
            InputPacket::decode(&packet.encode().unwrap()).unwrap(),
            packet
        );
        let ticks: Vec<u64> = packet.by_tick().map(|(tick, _)| tick).collect();
        assert_eq!(ticks, vec![12_398, 12_399, 12_400]);
    }

    #[test]
    fn an_acknowledgement_alone_is_as_long_as_it_was_in_step_one() {
        // A count of no inputs takes the byte an empty input's length took.
        let packet = InputPacket {
            seq: 3,
            ack: 9,
            ack_mask: 0,
            tick: 100,
            inputs: Vec::new(),
        };
        assert_eq!(packet.encode().unwrap().len(), 7);
    }

    #[test]
    fn inputs_before_tick_zero_and_too_many_inputs_are_refused() {
        let packet = InputPacket {
            seq: 1,
            ack: 0,
            ack_mask: 0,
            tick: 1,
            inputs: vec![vec![1]; 3],
        };
        assert!(matches!(packet.encode(), Err(NetError::Malformed { .. })));
        let packet = InputPacket {
            seq: 1,
            ack: 0,
            ack_mask: 0,
            tick: 1000,
            inputs: vec![vec![1]; MAX_INPUTS_PER_PACKET + 1],
        };
        assert!(matches!(packet.encode(), Err(NetError::TooLarge { .. })));
        let mut w = Writer::new();
        header(&mut w, TYPE_INPUT);
        for v in [1u64, 0, 0, 1, 3] {
            w.var_u64(v);
        }
        for _ in 0..3 {
            w.var_u64(1);
            w.u8(7);
        }
        assert!(matches!(
            InputPacket::decode(w.as_bytes()),
            Err(NetError::Malformed { what: "inputs", .. })
        ));
    }

    #[test]
    fn every_cut_of_a_packet_is_an_error() {
        let bytes = sample().encode();
        for cut in 0..bytes.len() {
            assert!(StatePacket::decode(&bytes[..cut]).is_err(), "cut at {cut}");
        }
        let bytes = InputPacket {
            seq: 3,
            ack: 9,
            ack_mask: 5,
            tick: 1,
            inputs: vec![vec![7; 20], vec![8; 3]],
        }
        .encode()
        .unwrap();
        for cut in 0..bytes.len() {
            assert!(InputPacket::decode(&bytes[..cut]).is_err(), "cut at {cut}");
        }
    }

    #[test]
    fn another_version_and_another_type_are_named() {
        let mut bytes = sample().encode();
        let other = PROTOCOL_VERSION.wrapping_add(1);
        bytes[0] = other;
        assert_eq!(
            StatePacket::decode(&bytes),
            Err(NetError::Version {
                got: other,
                want: PROTOCOL_VERSION,
            })
        );
        let bytes = sample().encode();
        assert!(matches!(
            InputPacket::decode(&bytes),
            Err(NetError::Malformed {
                what: "packet type",
                ..
            })
        ));
    }

    /// The version is a number, not only its sentence: 5 came with `grab`, the last of
    /// `input::KEYS`, and 6 with the bursts a peer of 5 does not simulate. The sentence said 5 on
    /// 2026-12-29 while the constant stayed at 4, so two builds that differ in `grab` read each
    /// other's packets.
    #[test]
    fn the_version_is_six_since_a_world_may_hold_what_goes_off() {
        assert_eq!(PROTOCOL_VERSION, 6);
        assert_eq!(crate::input::KEYS.len(), 43);
        assert_eq!(crate::input::KEYS.last().copied(), Some("grab"));
    }

    #[test]
    fn a_wild_count_allocates_nothing_and_is_an_error() {
        let mut w = StatePacket::write_head(1, 1, 0);
        w.var_u64(u64::MAX);
        assert!(matches!(
            StatePacket::decode(w.as_bytes()),
            Err(NetError::TooLarge { .. })
        ));
        let mut w = StatePacket::write_head(1, 1, 0);
        w.var_u64(0);
        w.var_u64(4000);
        assert!(matches!(
            StatePacket::decode(w.as_bytes()),
            Err(NetError::Truncated { .. })
        ));
    }

    #[test]
    fn a_baseline_is_an_earlier_packet() {
        for age in [0u64, 5, 6] {
            let mut w = StatePacket::write_head(5, 1, 0);
            w.var_u64(0);
            w.var_u64(1);
            w.var_u64(1);
            w.u8(TAG_DELTA);
            w.var_u64(age);
            w.u8(0);
            assert!(
                matches!(
                    StatePacket::decode(w.as_bytes()),
                    Err(NetError::Malformed {
                        what: "record baseline",
                        ..
                    })
                ),
                "age {age}"
            );
        }
    }

    #[test]
    fn a_packet_over_the_cap_and_an_input_over_its_cap_are_refused() {
        let long = vec![0u8; MAX_PACKET_BYTES + 1];
        assert!(matches!(
            StatePacket::decode(&long),
            Err(NetError::TooLarge { .. })
        ));
        assert!(matches!(
            InputPacket::decode(&long),
            Err(NetError::TooLarge { .. })
        ));
        let packet = InputPacket {
            seq: 1,
            ack: 0,
            ack_mask: 0,
            tick: 0,
            inputs: vec![vec![0; MAX_INPUT_BYTES + 1]],
        };
        assert!(matches!(packet.encode(), Err(NetError::TooLarge { .. })));
    }

    #[test]
    fn an_acknowledgement_covers_its_number_and_the_bits_of_its_mask() {
        assert!(is_acknowledged(10, 10, 0));
        assert!(!is_acknowledged(11, 10, u64::MAX));
        assert!(!is_acknowledged(0, 10, u64::MAX));
        assert!(is_acknowledged(9, 10, 0b1));
        assert!(!is_acknowledged(8, 10, 0b1));
        assert!(is_acknowledged(8, 10, 0b10));
        assert!(is_acknowledged(100 - 64, 100, 1 << 63));
        assert!(!is_acknowledged(100 - 65, 100, u64::MAX));
    }
}
