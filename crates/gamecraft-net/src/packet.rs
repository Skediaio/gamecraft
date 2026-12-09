//! The two packets of protocol version 1.
//!
//! A **state packet** goes from the server to one client: its number, the tick it is of, the
//! newest input of that client the server has taken, the entities that left the client's
//! relevant set, and the records of entities, each whole or as a difference from a state the
//! client acknowledged. An **input packet** goes from a client to the server: its number, the
//! acknowledgement of the state packets it received (the newest number and a mask of the
//! [`ACK_WINDOW`](crate::ACK_WINDOW) before it), the tick the input is for, and the input
//! itself as bytes this crate does not read.
//!
//! Both begin with the protocol version and a byte saying which packet it is. Reading never
//! trusts a count: it is capped by a constant and by the bytes that are left.

use gamecraft_world::EntityId;

use crate::replica::{Delta, Replica};
use crate::wire::{Reader, Writer};
use crate::{
    MAX_INPUT_BYTES, MAX_PACKET_BYTES, MAX_RECORDS_PER_PACKET, NetError, PROTOCOL_VERSION,
};

/// The byte of a state packet.
const TYPE_STATE: u8 = 1;
/// The byte of an input packet.
const TYPE_INPUT: u8 = 2;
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
    /// The client's tick the input is for.
    pub tick: u64,
    /// The input, at most [`MAX_INPUT_BYTES`]; empty for an acknowledgement alone.
    pub input: Vec<u8>,
}

/// Writes the version and the packet's type.
fn header(w: &mut Writer, packet_type: u8) {
    w.u8(PROTOCOL_VERSION);
    w.u8(packet_type);
}

/// Reads the version and the packet's type, and refuses a packet that is too long, of another
/// version or of another type.
fn read_header(bytes: &[u8], want_type: u8) -> Result<Reader<'_>, NetError> {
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
                "{packet_type} where {want_type} was expected; a server reads input packets \
                 (2) and a client state packets (1)"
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
    /// The packet as bytes; an input above [`MAX_INPUT_BYTES`] is an error.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        if self.input.len() > MAX_INPUT_BYTES {
            return Err(NetError::TooLarge {
                what: "an input, in bytes,",
                size: self.input.len(),
                max: MAX_INPUT_BYTES,
            });
        }
        let mut w = Writer::new();
        header(&mut w, TYPE_INPUT);
        w.var_u64(self.seq);
        w.var_u64(self.ack);
        w.var_u64(self.ack_mask);
        w.var_u64(self.tick);
        w.var_u64(self.input.len() as u64);
        w.raw(&self.input);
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
        let len = r.count("input", MAX_INPUT_BYTES)?;
        let input = r.take(len, "input")?.to_vec();
        r.finish("input packet")?;
        Ok(InputPacket {
            seq,
            ack,
            ack_mask,
            tick,
            input,
        })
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
            input: vec![1, 2, 3],
        };
        assert_eq!(
            InputPacket::decode(&packet.encode().unwrap()).unwrap(),
            packet
        );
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
            input: vec![7; 20],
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
        bytes[0] = 2;
        assert_eq!(
            StatePacket::decode(&bytes),
            Err(NetError::Version { got: 2, want: 1 })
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
            input: vec![0; MAX_INPUT_BYTES + 1],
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
