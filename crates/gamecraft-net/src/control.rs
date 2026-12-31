//! The packets of the session: the handshake and the reliable channel.
//!
//! A client opens with a [`Hello`]: the engine it runs, its target, the fingerprint of the
//! project it opened, its name, the role it asks for and, to return to a seat, its token. It
//! sends it again every few ticks until the server answers with a [`Welcome`] (its seat, token
//! and entities, the server's tick) or a [`Refusal`] (a sentence that says why). From then on
//! both sides send [`SessionPacket`]s besides the state and input packets: the units of the
//! reliable channel ([`crate::reliable`]), the acknowledgement of the units received, and from
//! the server the clock: its tick and how far ahead of it the seat's inputs are buffered.
//! Every few seconds the server also asks a [`Check`] of the interest hash: what it believes the
//! client holds, which the client answers with what it does hold (step 7).
//!
//! Reading takes any bytes and gives a packet or an error; every count and every text is
//! capped.

use gamecraft_world::EntityId;

use crate::NetError;
use crate::packet::{TYPE_HELLO, TYPE_REFUSE, TYPE_SESSION, TYPE_WELCOME, header, read_header};
use crate::predict::Exact;
use crate::reliable::{FRAGMENT_BYTES, Unit};
use crate::server::MAX_OWNED;
use crate::wire::{Reader, Writer};

/// The most bytes of a name, an engine version or a target in a hello.
pub const MAX_TEXT_BYTES: usize = 64;

/// The most bytes of a refusal's sentence.
pub const MAX_REASON_BYTES: usize = 512;

/// The most units of the reliable channel in one session packet.
pub const MAX_UNITS_PER_PACKET: usize = 64;

/// What a seat is for (`docs/design/networking.md`, *Game masters and rights*). The host is
/// the process that runs the server, seat 0, and never says hello.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// Plays a character of the world.
    Player,
    /// Watches from view points of its own; plays nothing.
    Spectator,
    /// Directs the world with its commands, and may play.
    GameMaster,
}

impl Role {
    /// The byte of the role on the wire.
    pub fn code(self) -> u8 {
        match self {
            Role::Player => 0,
            Role::Spectator => 1,
            Role::GameMaster => 2,
        }
    }

    /// The role of a byte, `None` for no role.
    pub fn from_code(code: u8) -> Option<Role> {
        match code {
            0 => Some(Role::Player),
            1 => Some(Role::Spectator),
            2 => Some(Role::GameMaster),
            _ => None,
        }
    }

    /// The role of a name as [`Role::name`] writes it; `None` for another.
    pub fn parse(name: &str) -> Option<Role> {
        [Role::Player, Role::Spectator, Role::GameMaster]
            .into_iter()
            .find(|role| role.name() == name)
    }

    /// The role's name, as `net.state` writes it.
    pub fn name(self) -> &'static str {
        match self {
            Role::Player => "player",
            Role::Spectator => "spectator",
            Role::GameMaster => "game_master",
        }
    }
}

/// A client's first packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The fingerprint of the project the client opened: the server refuses another.
    pub fingerprint: u64,
    /// The engine version the client runs: the server refuses another.
    pub engine: String,
    /// The client's target (`native`, `wasm32`), for `net.state`.
    pub target: String,
    /// The player's name, at most [`MAX_TEXT_BYTES`].
    pub name: String,
    /// The role asked for.
    pub role: Role,
    /// The token of a seat to return to; 0 for a new seat.
    pub token: u64,
}

/// The server's answer to a hello it accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    /// The seat, from 1 (0 is the host's).
    pub seat: u32,
    /// The token that returns the client to this seat.
    pub token: u64,
    /// The server's tick when it answered.
    pub tick: u64,
    /// A state packet comes every this many ticks.
    pub send_every_ticks: u32,
    /// The role given.
    pub role: Role,
    /// The entities the seat plays, at most [`MAX_OWNED`].
    pub owned: Vec<EntityId>,
}

/// The server's answer to a hello it refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Why, as a sentence the player or agent can act on.
    pub reason: String,
}

/// The server's clock, as a session packet carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// The server's tick.
    pub tick: u64,
    /// The newest tick the seat's buffered inputs reach, minus the server's tick: how far the
    /// client runs ahead. Negative when its inputs come late.
    pub depth: i64,
}

/// The packet of the reliable channel, both ways.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionPacket {
    /// Every unit up to this number has arrived.
    pub ack: u64,
    /// The server's clock; `None` from a client.
    pub clock: Option<Clock>,
    /// The exact states of the characters the seat plays, each with the tick it is of
    /// (`predict`); empty from a client. At most [`MAX_OWNED`].
    pub owners: Vec<(EntityId, u64, Exact)>,
    /// The interest hash (step 7): from the server, what it believes the client holds; from
    /// the client, its answer for the same packet number.
    pub check: Option<Check>,
    /// The events near the seat since its last session packet, sent once (step 8); empty from
    /// a client. At most [`MAX_EVENTS_PER_PACKET`].
    pub events: Vec<NetEvent>,
    /// Units of the channel, at most [`MAX_UNITS_PER_PACKET`].
    pub units: Vec<Unit>,
}

/// The most events in one session packet; more wait for the next.
pub const MAX_EVENTS_PER_PACKET: usize = 32;

/// The most bytes of an event's kind.
pub const MAX_EVENT_KIND_BYTES: usize = 32;

/// The most bytes of an event's data, as JSON text.
pub const MAX_EVENT_DATA_BYTES: usize = 512;

/// The farthest an event reaches, metres.
pub const MAX_EVENT_REACH_M: f64 = 20_000.0;

/// What the simulation raised in a tick that nobody can ask for later: a shot, a sound, a
/// notice (`docs/design/networking.md`, *What travels*, events). The server sends it once, in
/// the next session packet, to the seats whose view points are within its reach.
#[derive(Clone, Debug, PartialEq)]
pub struct NetEvent {
    /// The server's tick it happened in.
    pub tick: u64,
    /// What it is (`shot`, `sound`, `burst`), at most [`MAX_EVENT_KIND_BYTES`].
    pub kind: String,
    /// The entity it is of, if any.
    pub entity: Option<EntityId>,
    /// Where it happened, world metres (sent to the millimetre).
    pub at: [f64; 3],
    /// How far it reaches, metres (sent to the millimetre), at most [`MAX_EVENT_REACH_M`].
    pub reach_m: f64,
    /// What else it says, as JSON, at most [`MAX_EVENT_DATA_BYTES`] as text.
    pub data: serde_json::Value,
}

impl NetEvent {
    fn write(&self, w: &mut Writer) -> Result<(), NetError> {
        if self.kind.len() > MAX_EVENT_KIND_BYTES {
            return Err(NetError::TooLarge {
                what: "an event's kind, in bytes,",
                size: self.kind.len(),
                max: MAX_EVENT_KIND_BYTES,
            });
        }
        let data = self.data.to_string();
        if data.len() > MAX_EVENT_DATA_BYTES {
            return Err(NetError::TooLarge {
                what: "an event's data, in bytes,",
                size: data.len(),
                max: MAX_EVENT_DATA_BYTES,
            });
        }
        w.var_u64(self.tick);
        text(w, &self.kind);
        w.var_u64(self.entity.map_or(0, |id| id.0.saturating_add(1)));
        for v in self.at {
            w.var_i64(crate::replica::quantise_mm(v));
        }
        w.var_u64(
            crate::replica::quantise_mm(self.reach_m.clamp(0.0, MAX_EVENT_REACH_M)).unsigned_abs(),
        );
        text(w, &data);
        Ok(())
    }

    fn read(r: &mut Reader<'_>) -> Result<NetEvent, NetError> {
        let tick = r.var_u64("event tick")?;
        let kind = read_text(r, "event kind", MAX_EVENT_KIND_BYTES)?;
        let entity = r.var_u64("event entity")?.checked_sub(1).map(EntityId);
        let mut at = [0.0; 3];
        for v in &mut at {
            *v = crate::replica::mm_to_m(r.var_i64("event place")?);
        }
        let reach_mm = r.var_u64("event reach")?;
        let reach_m = crate::replica::mm_to_m(i64::try_from(reach_mm).unwrap_or(i64::MAX))
            .min(MAX_EVENT_REACH_M);
        let data = read_text(r, "event data", MAX_EVENT_DATA_BYTES)?;
        let data = serde_json::from_str(&data).map_err(|e| NetError::Malformed {
            what: "event data",
            detail: format!("it is not JSON: {e}"),
        })?;
        Ok(NetEvent {
            tick,
            kind,
            entity,
            at,
            reach_m,
            data,
        })
    }
}

/// The interest hash of the replicas a client holds, as of the state packet `through`
/// (`docs/design/networking.md`, *What determinism is still for*): for every entity, the newest
/// state the client acknowledged from a packet up to `through`, hashed with its id and the
/// packet's number ([`crate::interest_hash`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Check {
    /// The newest state packet whose acknowledgement the server had taken.
    pub through: u64,
    /// How many entities the hash covers.
    pub count: u64,
    /// The hash.
    pub hash: u64,
}

/// Writes a text with its length.
fn text(w: &mut Writer, value: &str) {
    w.var_u64(value.len() as u64);
    w.raw(value.as_bytes());
}

/// Reads a text of at most `max` bytes, which must be UTF-8.
fn read_text(r: &mut Reader<'_>, what: &'static str, max: usize) -> Result<String, NetError> {
    let len = r.count(what, max)?;
    let bytes = r.take(len, what)?;
    String::from_utf8(bytes.to_vec()).map_err(|_| NetError::Malformed {
        what,
        detail: "it is not UTF-8 text".to_string(),
    })
}

/// Refuses a text over its cap before it is written.
fn check_text(what: &'static str, value: &str, max: usize) -> Result<(), NetError> {
    if value.len() > max {
        return Err(NetError::TooLarge {
            what,
            size: value.len(),
            max,
        });
    }
    Ok(())
}

/// Reads a role byte.
fn read_role(r: &mut Reader<'_>) -> Result<Role, NetError> {
    let code = r.u8("role")?;
    Role::from_code(code).ok_or_else(|| NetError::Malformed {
        what: "role",
        detail: format!("{code} is no role; 0 is a player, 1 a spectator and 2 a game master"),
    })
}

impl Hello {
    /// The packet as bytes; a text over [`MAX_TEXT_BYTES`] is an error.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        check_text(
            "the engine version of a hello, in bytes,",
            &self.engine,
            MAX_TEXT_BYTES,
        )?;
        check_text(
            "the target of a hello, in bytes,",
            &self.target,
            MAX_TEXT_BYTES,
        )?;
        check_text("the name of a hello, in bytes,", &self.name, MAX_TEXT_BYTES)?;
        let mut w = Writer::new();
        header(&mut w, TYPE_HELLO);
        w.var_u64(self.fingerprint);
        text(&mut w, &self.engine);
        text(&mut w, &self.target);
        text(&mut w, &self.name);
        w.u8(self.role.code());
        w.var_u64(self.token);
        Ok(w.into_bytes())
    }

    /// Reads a hello. Any bytes whatever give a packet or an error.
    pub fn decode(bytes: &[u8]) -> Result<Hello, NetError> {
        let mut r = read_header(bytes, TYPE_HELLO)?;
        let fingerprint = r.var_u64("fingerprint")?;
        let engine = read_text(&mut r, "engine version", MAX_TEXT_BYTES)?;
        let target = read_text(&mut r, "target", MAX_TEXT_BYTES)?;
        let name = read_text(&mut r, "name", MAX_TEXT_BYTES)?;
        let role = read_role(&mut r)?;
        let token = r.var_u64("token")?;
        r.finish("hello")?;
        Ok(Hello {
            fingerprint,
            engine,
            target,
            name,
            role,
            token,
        })
    }
}

impl Welcome {
    /// The packet as bytes; more than [`MAX_OWNED`] entities is an error.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        if self.owned.len() > MAX_OWNED {
            return Err(NetError::TooLarge {
                what: "the entities of a seat",
                size: self.owned.len(),
                max: MAX_OWNED,
            });
        }
        let mut w = Writer::new();
        header(&mut w, TYPE_WELCOME);
        w.var_u64(u64::from(self.seat));
        w.var_u64(self.token);
        w.var_u64(self.tick);
        w.var_u64(u64::from(self.send_every_ticks));
        w.u8(self.role.code());
        w.var_u64(self.owned.len() as u64);
        for id in &self.owned {
            w.var_u64(id.0);
        }
        Ok(w.into_bytes())
    }

    /// Reads a welcome. Any bytes whatever give a packet or an error.
    pub fn decode(bytes: &[u8]) -> Result<Welcome, NetError> {
        let mut r = read_header(bytes, TYPE_WELCOME)?;
        let seat = u32::try_from(r.var_u64("seat")?).map_err(|_| NetError::Malformed {
            what: "seat",
            detail: "above the largest seat number".to_string(),
        })?;
        let token = r.var_u64("token")?;
        let tick = r.var_u64("tick")?;
        let send_every_ticks =
            u32::try_from(r.var_u64("send rate")?).map_err(|_| NetError::Malformed {
                what: "send rate",
                detail: "above the largest number of ticks".to_string(),
            })?;
        let role = read_role(&mut r)?;
        let count = r.count("owned entities", MAX_OWNED)?;
        let mut owned = Vec::with_capacity(count);
        for _ in 0..count {
            owned.push(EntityId(r.var_u64("owned entity")?));
        }
        r.finish("welcome")?;
        Ok(Welcome {
            seat,
            token,
            tick,
            send_every_ticks,
            role,
            owned,
        })
    }
}

impl Refusal {
    /// The packet as bytes; the sentence is cut to [`MAX_REASON_BYTES`] at a character's
    /// boundary.
    pub fn encode(&self) -> Vec<u8> {
        let mut end = self.reason.len().min(MAX_REASON_BYTES);
        while end > 0 && !self.reason.is_char_boundary(end) {
            end -= 1;
        }
        let mut w = Writer::new();
        header(&mut w, TYPE_REFUSE);
        text(&mut w, self.reason.get(..end).unwrap_or(""));
        w.into_bytes()
    }

    /// Reads a refusal. Any bytes whatever give a packet or an error.
    pub fn decode(bytes: &[u8]) -> Result<Refusal, NetError> {
        let mut r = read_header(bytes, TYPE_REFUSE)?;
        let reason = read_text(&mut r, "reason", MAX_REASON_BYTES)?;
        r.finish("refusal")?;
        Ok(Refusal { reason })
    }
}

impl SessionPacket {
    /// The packet as bytes; more than [`MAX_UNITS_PER_PACKET`] units, or a unit over
    /// [`FRAGMENT_BYTES`], is an error.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        if self.units.len() > MAX_UNITS_PER_PACKET {
            return Err(NetError::TooLarge {
                what: "the units of a session packet",
                size: self.units.len(),
                max: MAX_UNITS_PER_PACKET,
            });
        }
        if self.owners.len() > MAX_OWNED {
            return Err(NetError::TooLarge {
                what: "the owner states of a session packet",
                size: self.owners.len(),
                max: MAX_OWNED,
            });
        }
        let mut w = Writer::new();
        header(&mut w, TYPE_SESSION);
        w.var_u64(self.ack);
        let flags = u8::from(self.clock.is_some())
            | (u8::from(!self.owners.is_empty()) << 1)
            | (u8::from(self.check.is_some()) << 2)
            | (u8::from(!self.events.is_empty()) << 3);
        w.u8(flags);
        if let Some(clock) = self.clock {
            w.var_u64(clock.tick);
            w.var_i64(clock.depth);
        }
        if !self.owners.is_empty() {
            w.var_u64(self.owners.len() as u64);
            for (id, tick, exact) in &self.owners {
                w.var_u64(id.0);
                w.var_u64(*tick);
                exact.write(&mut w);
            }
        }
        if let Some(check) = self.check {
            w.var_u64(check.through);
            w.var_u64(check.count);
            w.var_u64(check.hash);
        }
        if !self.events.is_empty() {
            if self.events.len() > MAX_EVENTS_PER_PACKET {
                return Err(NetError::TooLarge {
                    what: "the events of a session packet",
                    size: self.events.len(),
                    max: MAX_EVENTS_PER_PACKET,
                });
            }
            w.var_u64(self.events.len() as u64);
            for event in &self.events {
                event.write(&mut w)?;
            }
        }
        w.var_u64(self.units.len() as u64);
        for unit in &self.units {
            if unit.bytes.len() > FRAGMENT_BYTES {
                return Err(NetError::TooLarge {
                    what: "a unit of a reliable message, in bytes,",
                    size: unit.bytes.len(),
                    max: FRAGMENT_BYTES,
                });
            }
            w.var_u64(unit.seq);
            w.u8(u8::from(unit.last));
            w.var_u64(unit.bytes.len() as u64);
            w.raw(&unit.bytes);
        }
        Ok(w.into_bytes())
    }

    /// Reads a session packet. Any bytes whatever give a packet or an error.
    pub fn decode(bytes: &[u8]) -> Result<SessionPacket, NetError> {
        let mut r = read_header(bytes, TYPE_SESSION)?;
        let ack = r.var_u64("channel acknowledgement")?;
        let flags = r.u8("session flags")?;
        if flags > 15 {
            return Err(NetError::Malformed {
                what: "session flags",
                detail: format!(
                    "{flags}; the bits are 1 a clock, 2 owner states, 4 an interest check and \
                     8 events"
                ),
            });
        }
        let clock = if flags & 1 != 0 {
            Some(Clock {
                tick: r.var_u64("clock tick")?,
                depth: r.var_i64("input depth")?,
            })
        } else {
            None
        };
        let mut owners = Vec::new();
        if flags & 2 != 0 {
            let count = r.count("owner states", MAX_OWNED)?;
            for _ in 0..count {
                let id = EntityId(r.var_u64("owned entity")?);
                let tick = r.var_u64("owner state tick")?;
                owners.push((id, tick, Exact::read(&mut r)?));
            }
        }
        let check = if flags & 4 != 0 {
            Some(Check {
                through: r.var_u64("check packet")?,
                count: r.var_u64("check count")?,
                hash: r.var_u64("check hash")?,
            })
        } else {
            None
        };
        let mut events = Vec::new();
        if flags & 8 != 0 {
            let count = r.count("events", MAX_EVENTS_PER_PACKET)?;
            for _ in 0..count {
                events.push(NetEvent::read(&mut r)?);
            }
        }
        let count = r.count("units", MAX_UNITS_PER_PACKET)?;
        let mut units = Vec::with_capacity(count);
        for _ in 0..count {
            let seq = r.var_u64("unit number")?;
            if seq == 0 {
                return Err(NetError::Malformed {
                    what: "unit number",
                    detail: "0; units are numbered from 1".to_string(),
                });
            }
            let last = match r.u8("unit flag")? {
                0 => false,
                1 => true,
                other => {
                    return Err(NetError::Malformed {
                        what: "unit flag",
                        detail: format!("{other}; 0 goes on and 1 ends a message"),
                    });
                }
            };
            let len = r.count("unit", FRAGMENT_BYTES)?;
            let bytes = r.take(len, "unit")?.to_vec();
            units.push(Unit { seq, last, bytes });
        }
        r.finish("session packet")?;
        Ok(SessionPacket {
            ack,
            clock,
            owners,
            check,
            events,
            units,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Rng;

    fn hello() -> Hello {
        Hello {
            fingerprint: 0xdead_beef_1234,
            engine: "0.1.0".to_string(),
            target: "wasm32".to_string(),
            name: "Ana".to_string(),
            role: Role::GameMaster,
            token: 77,
        }
    }

    fn welcome() -> Welcome {
        Welcome {
            seat: 3,
            token: u64::MAX,
            tick: 12_000,
            send_every_ticks: 3,
            role: Role::Player,
            owned: vec![EntityId(4), EntityId(900)],
        }
    }

    fn session() -> SessionPacket {
        SessionPacket {
            ack: 41,
            clock: Some(Clock {
                tick: 600,
                depth: -2,
            }),
            owners: vec![(
                EntityId(4),
                598,
                Exact {
                    position: [1.25, 0.0, -3.5],
                    rotation_y_deg: 90.0,
                    velocity: [0.0, -0.5, 1.0],
                    posture: [1.0, 0.0, 0.0, 0.0],
                    limbs: [1.0; 4],
                    off_ground_ticks: 0,
                    flags: 1,
                },
            )],
            check: Some(Check {
                through: 40,
                count: 3,
                hash: u64::MAX - 5,
            }),
            events: vec![NetEvent {
                tick: 599,
                kind: "shot".to_string(),
                entity: Some(EntityId(4)),
                at: [1.25, 1.5, -300.125],
                reach_m: 1500.0,
                data: serde_json::json!({"round": "ball"}),
            }],
            units: vec![
                Unit {
                    seq: 42,
                    last: false,
                    bytes: vec![9; FRAGMENT_BYTES],
                },
                Unit {
                    seq: 43,
                    last: true,
                    bytes: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn every_packet_comes_back_as_it_went() {
        assert_eq!(Hello::decode(&hello().encode().unwrap()).unwrap(), hello());
        assert_eq!(
            Welcome::decode(&welcome().encode().unwrap()).unwrap(),
            welcome()
        );
        let refusal = Refusal {
            reason: "open the same game".to_string(),
        };
        assert_eq!(Refusal::decode(&refusal.encode()).unwrap(), refusal);
        assert_eq!(
            SessionPacket::decode(&session().encode().unwrap()).unwrap(),
            session()
        );
        let quiet = SessionPacket {
            ack: 0,
            clock: None,
            owners: Vec::new(),
            check: None,
            events: Vec::new(),
            units: Vec::new(),
        };
        assert_eq!(
            SessionPacket::decode(&quiet.encode().unwrap()).unwrap(),
            quiet
        );
    }

    #[test]
    fn a_long_reason_is_cut_at_a_character() {
        let refusal = Refusal {
            reason: "é".repeat(MAX_REASON_BYTES),
        };
        let back = Refusal::decode(&refusal.encode()).unwrap();
        assert_eq!(back.reason.chars().count(), MAX_REASON_BYTES / 2);
    }

    #[test]
    fn texts_over_their_cap_are_refused() {
        let mut long = hello();
        long.name = "x".repeat(MAX_TEXT_BYTES + 1);
        assert!(matches!(long.encode(), Err(NetError::TooLarge { .. })));
    }

    #[test]
    fn every_cut_and_random_bytes_are_errors_never_panics() {
        let packets = [
            hello().encode().unwrap(),
            welcome().encode().unwrap(),
            Refusal {
                reason: "no".to_string(),
            }
            .encode(),
            session().encode().unwrap(),
        ];
        for bytes in &packets {
            for cut in 0..bytes.len() {
                let part = &bytes[..cut];
                assert!(Hello::decode(part).is_err());
                assert!(Welcome::decode(part).is_err());
                assert!(Refusal::decode(part).is_err());
                assert!(SessionPacket::decode(part).is_err());
            }
        }
        let mut rng = Rng::new(11);
        for round in 0..20_000u32 {
            let len = rng.below(64) as usize;
            let mut bytes: Vec<u8> = (0..len).map(|_| rng.below(256) as u8).collect();
            if round % 2 == 0 && bytes.len() >= 2 {
                bytes[0] = crate::PROTOCOL_VERSION;
                bytes[1] = 3 + (round % 4) as u8;
            }
            let _ = Hello::decode(&bytes);
            let _ = Welcome::decode(&bytes);
            let _ = Refusal::decode(&bytes);
            let _ = SessionPacket::decode(&bytes);
        }
    }

    #[test]
    fn a_bad_role_and_bad_flags_are_named() {
        let mut bytes = hello().encode().unwrap();
        let at = bytes.len() - 2;
        bytes[at] = 9;
        assert!(matches!(
            Hello::decode(&bytes),
            Err(NetError::Malformed { what: "role", .. })
        ));
        let mut w = Writer::new();
        header(&mut w, TYPE_SESSION);
        w.var_u64(0);
        w.u8(16);
        assert!(matches!(
            SessionPacket::decode(w.as_bytes()),
            Err(NetError::Malformed {
                what: "session flags",
                ..
            })
        ));
    }
}
