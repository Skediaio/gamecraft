//! A relay for a session of peers (`docs/design/rollback.md`, *The relay*): the server
//! process in a relay role. Peers meet through it because a browser cannot accept
//! connections and two peers behind their own routers cannot reach each other: each opens
//! one WebSocket to the relay, and the relay forwards what one says to the others. It never
//! simulates and reads no record: the world is every peer's own, the inputs travel between
//! them, and the relay is the post.
//!
//! What it does besides forwarding is the session's **handshake** and its **start**. The
//! relay is told the world the session plays when it is bound ([`Relay::bind`]): every
//! connection is told at once what session the relay seats ([`Message::Relay`]), the world's
//! fingerprint from the first connection on, so that a peer of another world ends before it
//! says hello; a peer answers with a [`Message::Hello`] that states the engine build, the
//! world's fingerprint, its seat, the peers count and the input delay. The world's
//! fingerprint is compared with every hello **before it is seated**, the first too: whatever
//! order the hellos come in (on a slow, loaded machine another peer's hello can be the first
//! the relay takes: CI run 50486896804, 2026-12-19), a peer of another world is
//! [`Message::Refused`] and never plays. The first hello is the session's for the input delay
//! and the engine build, and one that differs is refused with a sentence naming what differs.
//! The session
//! **starts** when every seat is taken, or [`START_WAIT_TICKS`] after the first hello with
//! the seats that are there ([`Relay::start_wait`]; a connection that said no hello yet
//! holds the start for as long as its hello may come); the seats absent at the start are
//! told left to everybody. A peer that joins after the start is **late**: the relay asks the
//! lowest peer that was there from the start for its records of the confirmed ticks
//! ([`Message::Snapshot`]), forwards them ([`Message::Log`]), and once the joiner replayed
//! them ([`Message::Ready`]) tells the others it joined ([`Message::Joined`]) and the joiner
//! where to start ([`Message::Start`]).
//!
//! Time is the tick the relay's host hands in ([`Relay::pump`]); there is no clock here.
//! The forwarded packets may be delayed, lost and repeated on purpose
//! ([`Relay::faults`]): a test of the rollback's oracles over real sockets.
//! Bytes that are not a message are counted and dropped, never a panic.
//!
//! The messages ([`Message`]) are every target's: a page's peer's end reads them over the
//! browser's WebSocket too (`rollback::PeerSession`). The relay itself listens on a socket,
//! so it is native only.

#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;

use gamecraft_engine::rollback::{ConfirmedHash, PeerPacket, TickInputs};
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_engine::rollback::{MAX_INPUT_DELAY_TICKS, MAX_PEERS, MIN_PEERS};
use gamecraft_world::EntityId;
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_world::World;
use serde::{Deserialize, Serialize};
#[cfg(not(target_arch = "wasm32"))]
use serde_json::{Value, json};

#[cfg(not(target_arch = "wasm32"))]
use crate::link::{Link, Loopback, Profile};
#[cfg(not(target_arch = "wasm32"))]
use crate::socket::{Listener, SocketLink};
use crate::{MAX_PACKET_BYTES, NetError};

/// How many ticks of the relay's host pass after the first hello before the session starts
/// with the seats that are there: ten seconds at sixty ticks a second.
pub const START_WAIT_TICKS: u64 = 600;

/// How many ticks a connection may stay without a hello before it is refused.
pub const HELLO_WAIT_TICKS: u64 = 300;

/// The most characters of a peer's name.
#[cfg(not(target_arch = "wasm32"))]
const MAX_NAME_CHARS: usize = 64;

/// One peer as the relay seats it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Other {
    /// Its seat.
    pub seat: u8,
    /// The characters it plays, when it named them (`None`: the seat's character).
    pub entities: Option<Vec<EntityId>>,
}

/// What travels between a peer and the relay: one JSON message per WebSocket frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    /// The relay to a new connection, first of all: the session it seats: the world's
    /// fingerprint (a relay told no world, before 2026-12-19, said `None` until the first
    /// hello), and the engine build once a hello said it.
    Relay {
        seats: u8,
        input_delay_ticks: u8,
        fingerprint: Option<u64>,
        engine: Option<String>,
        started: bool,
    },
    /// The handshake of a peer: what it is, what world it opened, where it sits.
    Hello {
        engine: String,
        fingerprint: u64,
        seat: u8,
        peers: u8,
        input_delay_ticks: u8,
        entities: Option<Vec<EntityId>>,
        name: String,
    },
    /// The relay's answer: the seat is this peer's, the others listed are present. `late`:
    /// the session runs, and a snapshot is on its way.
    Welcome {
        seat: u8,
        peers: u8,
        input_delay_ticks: u8,
        others: Vec<Other>,
        late: bool,
    },
    /// The relay refuses the connection, saying why; it is closed after this.
    Refused { reason: String },
    /// The session starts: step from `tick` (0, or the confirmed tick of a late join).
    Start { tick: u64 },
    /// A peer joined: it plays `entities` (or the seat's character) and stands at `tick`
    /// (the head of its snapshot, for a late join: the others know its inputs through it).
    Joined {
        seat: u8,
        entities: Option<Vec<EntityId>>,
        tick: u64,
    },
    /// A peer left.
    Left { seat: u8 },
    /// A peer's packet, to the peer at `seat`.
    To { seat: u8, packet: PeerPacket },
    /// A peer's packet, from the peer at `seat` (what the relay makes of a [`Message::To`]).
    From { seat: u8, packet: PeerPacket },
    /// The relay to a peer that was there from the start: the peer `seat` joins late; send
    /// it the records of the confirmed ticks ([`Message::Log`]).
    Snapshot { seat: u8 },
    /// The records of the confirmed ticks from `from_tick` on, to the late peer `seat`, in
    /// chunks whose `from_tick` follows the chunk before; `head` is the same in every chunk;
    /// `refused` says the log cannot be given (past the kept ticks).
    Log {
        seat: u8,
        from_tick: u64,
        inputs: Vec<TickInputs>,
        head: ConfirmedHash,
        last: bool,
        refused: Option<String>,
    },
    /// The late peer replayed its snapshot and stands at `tick`.
    Ready { tick: u64 },
}

impl Message {
    /// The frame a link carries.
    pub fn encode(&self) -> Result<Vec<u8>, NetError> {
        let bytes = serde_json::to_vec(self).map_err(|e| NetError::Malformed {
            what: "a relay message",
            detail: format!("it cannot be written as JSON: {e}"),
        })?;
        if bytes.len() > MAX_PACKET_BYTES {
            return Err(NetError::TooLarge {
                what: "a relay message, in bytes,",
                size: bytes.len(),
                max: MAX_PACKET_BYTES,
            });
        }
        Ok(bytes)
    }

    /// Reads a message out of the frame `bytes` a link gave; `Err` for any bytes whatever
    /// that are not one.
    pub fn decode(bytes: &[u8]) -> Result<Message, NetError> {
        if bytes.len() > MAX_PACKET_BYTES {
            return Err(NetError::TooLarge {
                what: "a relay message, in bytes,",
                size: bytes.len(),
                max: MAX_PACKET_BYTES,
            });
        }
        serde_json::from_slice(bytes).map_err(|e| NetError::Malformed {
            what: "a relay message",
            detail: format!("the frame is not one: {e}"),
        })
    }
}

/// What the relay told its host of a pump ([`Relay::pump`]).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A peer's hello was taken: it holds `seat` until it leaves.
    Seated { seat: u8, name: String },
    /// The session started with the seats that were there.
    Started { present: Vec<u8> },
    /// A peer joined the running session late, and stands at `tick`.
    CaughtUp { seat: u8, tick: u64 },
    /// The relay asked the peer `seat` for the records a late joiner needs.
    Snapshot { from: u8, for_seat: u8 },
    /// A peer's connection ended.
    Left { seat: u8 },
    /// A connection was refused, saying why; `None` for one that said no hello.
    Refused { seat: Option<u8>, reason: String },
}

#[cfg(not(target_arch = "wasm32"))]
impl Event {
    /// The sentence the relay's host shows for the event.
    pub fn line(&self) -> String {
        match self {
            Event::Seated { seat, name } => format!("Peer {seat} (`{name}`) is seated"),
            Event::Started { present } => format!(
                "The session starts with peer{} {}",
                if present.len() == 1 { "" } else { "s" },
                present
                    .iter()
                    .map(u8::to_string)
                    .collect::<Vec<String>>()
                    .join(", ")
            ),
            Event::CaughtUp { seat, tick } => {
                format!("Peer {seat} joined late and stands at tick {tick}")
            }
            Event::Snapshot { from, for_seat } => {
                format!("Peer {from} is asked for the records peer {for_seat} replays")
            }
            Event::Left { seat } => format!("Peer {seat} left"),
            Event::Refused { seat: None, reason } => format!("A connection was refused: {reason}"),
            Event::Refused {
                seat: Some(seat),
                reason,
            } => {
                format!("Peer {seat} was refused: {reason}")
            }
        }
    }
}

/// How the relay took a frame of a peer.
#[cfg(not(target_arch = "wasm32"))]
enum Taken {
    /// It was a message, and it was handled.
    Ok,
    /// Bytes that are not a message, or a message that makes no sense here: counted.
    Bad,
    /// A message out of turn that ends the connection, saying why.
    OutOfTurn(String),
}

/// A peer's hello, as the relay took it (its world was the relay's: [`Relay::check_hello`]).
#[cfg(not(target_arch = "wasm32"))]
struct Hello {
    seat: u8,
    engine: String,
    input_delay_ticks: u8,
    entities: Option<Vec<EntityId>>,
    name: String,
}

/// What the session is, as the first hello said it: the world is the relay's own
/// ([`Relay`]'s `world`), said when it was bound.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Card {
    input_delay_ticks: u8,
    engine: String,
}

/// A peer the relay seats.
#[cfg(not(target_arch = "wasm32"))]
struct Peer {
    link: SocketLink,
    name: String,
    entities: Option<Vec<EntityId>>,
    /// It was there when the session started: it holds the records from tick 0.
    original: bool,
    /// It joined after the start and did not say `Ready` yet: nothing is forwarded to it
    /// and the others are not told of it.
    joining: bool,
    since_tick: u64,
    bad_packets: u64,
}

/// A connection that said no hello yet.
#[cfg(not(target_arch = "wasm32"))]
struct Pending {
    link: SocketLink,
    since_tick: u64,
}

/// What the relay counted.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RelayStats {
    /// Packets forwarded between peers.
    pub forwarded: u64,
    /// Packets a peer addressed to a seat that is not there.
    pub undeliverable: u64,
    /// Frames that were not a message, or a message out of turn.
    pub bad_packets: u64,
    /// Connections refused, hello or no.
    pub refused: u64,
    /// The times a peer was asked for the records of a late join.
    pub snapshots_asked: u64,
}

/// The relay, bound on a socket and pumped by its host's thread.
#[cfg(not(target_arch = "wasm32"))]
pub struct Relay {
    listener: Listener,
    seats: u8,
    /// The fingerprint of the world the session plays, as the relay was told it: every hello
    /// is compared with it before it is seated, the first too, and every connection is told
    /// it at once.
    world: u64,
    faults: Profile,
    start_wait: u64,
    pending: Vec<Pending>,
    peers: BTreeMap<u8, Peer>,
    session: Option<Card>,
    /// The tick of the host the session started at, once it did.
    started: Option<u64>,
    first_hello: Option<u64>,
    /// A peer that joins late, by the seat it asked for: its hello is taken once a peer
    /// answered the snapshot. At most one at a time: a second is refused.
    ///
    /// The forwarded packets wait here, by the seat they are for, for the faults' time.
    forward: BTreeMap<u8, Loopback>,
    refused: Vec<(Option<u8>, String)>,
    stats: RelayStats,
    now: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Relay")
            .field("url", &self.url())
            .field("seats", &self.seats)
            .field("started", &self.started)
            .field("now", &self.now)
            .finish()
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Relay {
    /// Relays a session of `seats` peers (2 to 4) over the world `world` on `addr`
    /// (`127.0.0.1:7000`, or `127.0.0.1:0` for any free port, then [`Relay::url`] names it).
    /// The relay simulates nothing, but it is told the world so that it keeps another one
    /// out: every connection is told the world's fingerprint at once, and a hello of another
    /// world is refused before it is seated, whichever hello comes first. The packets are
    /// forwarded as they come until [`Relay::faults`] says otherwise.
    pub fn bind(addr: &str, seats: u8, world: &World) -> Result<Relay, NetError> {
        if !(MIN_PEERS..=MAX_PEERS).contains(&usize::from(seats)) {
            return Err(NetError::Config {
                field: "seats",
                detail: format!(
                    "`seats` is {seats}; a session of peers has {MIN_PEERS} to {MAX_PEERS}"
                ),
            });
        }
        let listener = Listener::bind(addr)?;
        let forward = (0..seats)
            .map(|seat| (seat, Loopback::new(Profile::default(), u64::from(seat) + 1)))
            .collect();
        Ok(Relay {
            listener,
            seats,
            world: crate::fingerprint(world),
            faults: Profile::default(),
            start_wait: START_WAIT_TICKS,
            pending: Vec::new(),
            peers: BTreeMap::new(),
            session: None,
            started: None,
            first_hello: None,
            forward,
            refused: Vec::new(),
            stats: RelayStats::default(),
            now: 0,
        })
    }

    /// From now on the forwarded packets take at least `latency_ticks`, may be lost and
    /// repeated, as the profile says; a test of the rollback over real sockets. The relay's
    /// own messages (the handshake, the start, the records of a late join) are not touched.
    pub fn faults(&mut self, profile: Profile) {
        self.faults = profile;
        for loopback in self.forward.values_mut() {
            loopback.set_profile(profile);
        }
    }

    /// How many ticks after the first hello the session starts with the seats that are
    /// there, when not every seat is taken ([`START_WAIT_TICKS`] by default).
    pub fn start_wait(&mut self, ticks: u64) {
        self.start_wait = ticks;
    }

    /// `ws://HOST:PORT/`: the address a peer joins.
    pub fn url(&self) -> String {
        self.listener.url()
    }

    /// The port relaid on (with 0 asked for, the one the system gave).
    pub fn port(&self) -> u16 {
        self.listener.local_addr().port()
    }

    /// The seats of the session.
    pub fn seats(&self) -> u8 {
        self.seats
    }

    /// Whether the session started, and at which tick of the host.
    pub fn started(&self) -> Option<u64> {
        self.started
    }

    /// The peers present, by seat, with their names.
    pub fn present(&self) -> Vec<(u8, &str)> {
        self.peers
            .iter()
            .filter(|(_, peer)| !peer.joining)
            .map(|(seat, peer)| (*seat, peer.name.as_str()))
            .collect()
    }

    /// What was counted.
    pub fn stats(&self) -> RelayStats {
        self.stats
    }

    /// One pump at tick `now`: the connections that came, what every peer said, the faults'
    /// due frames, and the start when it is due. The events are the host's to show.
    pub fn pump(&mut self, now: u64) -> Vec<Event> {
        self.now = now;
        let mut events = Vec::new();
        while let Some((_, mut link)) = self.listener.accept() {
            // Every connection is told at once what session this is.
            let card = self.card();
            if link.send(now, card.encode().unwrap_or_default()).is_err() {
                continue;
            }
            self.pending.push(Pending {
                link,
                since_tick: now,
            });
        }
        self.take_hellos(now, &mut events);
        self.take_peers(now, &mut events);
        self.deliver_due(now, &mut events);
        self.start_if_due(now, &mut events);
        events
    }

    /// The relay's card: the first frame of every connection. It names the world from the
    /// first connection on, and the input delay and the engine build once a hello said them.
    fn card(&self) -> Message {
        Message::Relay {
            seats: self.seats,
            input_delay_ticks: self
                .session
                .as_ref()
                .map_or(gamecraft_engine::rollback::INPUT_DELAY_TICKS, |card| {
                    card.input_delay_ticks
                }),
            fingerprint: Some(self.world),
            engine: self.session.as_ref().map(|card| card.engine.clone()),
            started: self.started.is_some(),
        }
    }

    /// Answers `net.state` on a relaying host.
    pub fn state_json(&self) -> Value {
        let peers: Vec<Value> = (0..self.seats)
            .map(|seat| {
                let Some(peer) = self.peers.get(&seat) else {
                    return json!({"seat": seat, "state": "absent"});
                };
                json!({
                    "seat": seat,
                    "state": if peer.joining { "joining" } else { "present" },
                    "name": peer.name,
                    "entities": peer.entities,
                    "original": peer.original,
                    "since_tick": peer.since_tick,
                    "bad_packets": peer.bad_packets,
                    "counted": peer.link.counters().to_json(),
                })
            })
            .collect();
        json!({
            "role": "relay",
            "url": self.url(),
            "seats": self.seats,
            "input_delay_ticks": self.session.as_ref().map(|card| card.input_delay_ticks),
            "fingerprint": format!("{:016x}", self.world),
            "engine": self.session.as_ref().map(|card| card.engine.clone()),
            "started": self.started.is_some(),
            "start_tick": self.started,
            "tick": self.now,
            "start_wait_ticks": self.start_wait,
            "peers": peers,
            "pending": self.pending.len(),
            "forwarded": self.stats.forwarded,
            "undeliverable": self.stats.undeliverable,
            "bad_packets": self.stats.bad_packets,
            "refused": self.stats.refused,
            "snapshots_asked": self.stats.snapshots_asked,
            "refusals": self.refused.iter().map(|(seat, reason)| json!({
                "seat": seat,
                "reason": reason,
            })).collect::<Vec<Value>>(),
            "faults": {
                "latency_ticks": self.faults.latency_ticks,
                "jitter_ticks": self.faults.jitter_ticks,
                "loss_per_mille": self.faults.loss_per_mille,
                "duplicate_per_mille": self.faults.duplicate_per_mille,
            },
        })
    }

    /// What the sockets counted, packets and bytes both ways.
    pub fn counters(&self) -> crate::link::Counters {
        let mut total = crate::link::Counters::default();
        for peer in self.peers.values() {
            total.add(peer.link.counters());
        }
        for pending in &self.pending {
            total.add(pending.link.counters());
        }
        total
    }

    /// Ends the relay: every peer is let go and the listening socket closes.
    pub fn stop(self) {}

    /// The connections without a hello: the first frame must be one, and in time.
    fn take_hellos(&mut self, now: u64, events: &mut Vec<Event>) {
        let mut kept = Vec::new();
        for mut pending in std::mem::take(&mut self.pending) {
            // The first frame is the hello, or the connection is refused.
            let first = pending.link.receive(now);
            let taken: Result<Hello, String> = match first {
                Some(frame) => match Message::decode(&frame) {
                    Ok(Message::Hello {
                        engine,
                        fingerprint,
                        seat,
                        peers,
                        input_delay_ticks,
                        entities,
                        name,
                    }) => {
                        let checked = self.check_hello(
                            seat,
                            peers,
                            input_delay_ticks,
                            fingerprint,
                            &engine,
                            &name,
                        );
                        checked.map(|()| Hello {
                            seat,
                            engine,
                            input_delay_ticks,
                            entities,
                            name,
                        })
                    }
                    Ok(_) => {
                        self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
                        Err(
                            "the first frame of a peer is its hello (net.join {url, seat, peers} \
                             sends it); this was another message"
                                .to_string(),
                        )
                    }
                    Err(_) => {
                        self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
                        Err(NOT_A_RELAY_MESSAGE.to_string())
                    }
                },
                // The card said another world, input delay or number of peers: the peer
                // saw it and left without a hello.
                None if pending.link.closed() => Err(
                    "it left before its hello: a peer that reads the relay's card and sees \
                     another world, input delay or number of peers ends there, without one"
                        .to_string(),
                ),
                None if now.saturating_sub(pending.since_tick) >= HELLO_WAIT_TICKS => Err(format!(
                    "no hello came within {HELLO_WAIT_TICKS} ticks; a peer says hello at once \
                     (net.join {{url, seat, peers}})"
                )),
                None => {
                    kept.push(pending);
                    continue;
                }
            };
            match taken {
                Ok(hello) => self.seat(pending, hello, now, events),
                Err(reason) => self.refuse(pending, None, reason, events),
            }
        }
        self.pending = kept;
    }

    /// Whether a hello is one of this session, field by field; the error names what differs.
    fn check_hello(
        &self,
        seat: u8,
        peers: u8,
        input_delay_ticks: u8,
        fingerprint: u64,
        engine: &str,
        name: &str,
    ) -> Result<(), String> {
        if peers != self.seats {
            return Err(format!(
                "the session seats {} peers and the peer says {peers}: net.open's `peers` \
                 must be the same on every peer",
                self.seats
            ));
        }
        if seat >= self.seats {
            return Err(format!(
                "seat {seat} is no seat of a session of {} peers (the seats are 0 to {})",
                self.seats,
                self.seats.saturating_sub(1)
            ));
        }
        if input_delay_ticks > MAX_INPUT_DELAY_TICKS {
            return Err(format!(
                "`input_delay_ticks` is {input_delay_ticks}; a delay is 0 to \
                 {MAX_INPUT_DELAY_TICKS}"
            ));
        }
        // Before any seat, and whatever hello came first: the world is the relay's own.
        if self.world != fingerprint {
            return Err(format!(
                "the world differs: the session's fingerprint is {:016x} and the peer's \
                 is {fingerprint:016x}; open the same world",
                self.world
            ));
        }
        if let Some(card) = &self.session {
            if card.input_delay_ticks != input_delay_ticks {
                return Err(format!(
                    "the session's input delay is {} ticks and the peer's is \
                     {input_delay_ticks}: the delay must be the same on every peer",
                    card.input_delay_ticks
                ));
            }
            if card.engine != engine {
                return Err(format!(
                    "the engine build differs: the session is `{}` and the peer is \
                     `{engine}`; use the same build",
                    card.engine
                ));
            }
        }
        if self.peers.contains_key(&seat) {
            return Err(format!(
                "seat {seat} is taken, by `{}`; take a free seat",
                self.peers
                    .get(&seat)
                    .map(|peer| peer.name.clone())
                    .unwrap_or_default()
            ));
        }
        if self.peers.values().any(|peer| peer.joining) {
            return Err(
                "a peer is joining the session right now; try again in a moment".to_string(),
            );
        }
        if name.trim().is_empty() || name.chars().count() > MAX_NAME_CHARS {
            return Err(format!(
                "`name` must be 1 to {MAX_NAME_CHARS} characters, and the peer gave \
                 `{}`",
                name.chars().take(MAX_NAME_CHARS + 1).collect::<String>()
            ));
        }
        Ok(())
    }

    /// A hello was taken: the connection is the peer of its seat.
    fn seat(&mut self, pending: Pending, hello: Hello, now: u64, events: &mut Vec<Event>) {
        let Hello {
            seat,
            engine,
            input_delay_ticks,
            entities,
            name,
        } = hello;
        if self.session.is_none() {
            self.session = Some(Card {
                input_delay_ticks,
                engine,
            });
            self.first_hello = Some(now);
        }
        let original = self.started.is_none();
        let joining = self.started.is_some();
        // The records of the confirmed ticks come from the lowest peer that was there from
        // the start and caught up; then from a peer that joined late and caught up, which
        // holds the log of every tick it replayed and of its own since (2026-12-27: until
        // then only a peer from the start was asked, and a late joiner was refused when none
        // was left). A peer still catching up is never asked. Without any, a late joiner is
        // refused.
        let snapshot_from = self
            .peers
            .iter()
            .find(|(_, peer)| peer.original && !peer.joining)
            .or_else(|| {
                self.peers
                    .iter()
                    .find(|(_, peer)| !peer.original && !peer.joining)
            })
            .map(|(seat, _)| *seat);
        if joining && snapshot_from.is_none() {
            let reason =
                "no peer that holds the session's log is left, so a peer cannot join it late"
                    .to_string();
            self.refuse(pending, Some(seat), reason, events);
            return;
        }
        let others: Vec<Other> = self
            .peers
            .iter()
            .filter(|(_, peer)| !peer.joining)
            .map(|(seat, peer)| Other {
                seat: *seat,
                entities: peer.entities.clone(),
            })
            .collect();
        let mut link = pending.link;
        let welcome = Message::Welcome {
            seat,
            peers: self.seats,
            input_delay_ticks,
            others,
            late: joining,
        };
        if link
            .send(now, welcome.encode().unwrap_or_default())
            .is_err()
        {
            events.push(Event::Left { seat });
            return;
        }
        events.push(Event::Seated {
            seat,
            name: name.clone(),
        });
        self.peers.insert(
            seat,
            Peer {
                link,
                name,
                entities,
                original,
                joining,
                since_tick: now,
                bad_packets: 0,
            },
        );
        // The seats nobody holds are told to a late joiner after its welcome, as the start
        // tells them to the peers present then: a seat that was open from the start, or that
        // left since, is not one to wait for. Until 2026-12-28 a late joiner was told only who
        // was present, and in a session with an open seat it waited for that seat for ever,
        // and the others for it. A peer of the waiting room is told nothing: its fellows are
        // still on their way, and the start tells the absent ones.
        if joining {
            let absent: Vec<u8> = (0..self.seats)
                .filter(|absent| !self.peers.contains_key(absent))
                .collect();
            for absent in absent {
                let told = Message::Left { seat: absent }.encode().unwrap_or_default();
                self.send_to(seat, told);
            }
        }
        if joining && let Some(from) = snapshot_from {
            self.stats.snapshots_asked = self.stats.snapshots_asked.saturating_add(1);
            self.send_to(
                from,
                Message::Snapshot { seat }.encode().unwrap_or_default(),
            );
            events.push(Event::Snapshot {
                from,
                for_seat: seat,
            });
        }
    }

    /// Refuses a connection, telling it why, and closes it.
    fn refuse(
        &mut self,
        mut pending: Pending,
        seat: Option<u8>,
        reason: String,
        events: &mut Vec<Event>,
    ) {
        self.stats.refused = self.stats.refused.saturating_add(1);
        self.refused.push((seat, reason.clone()));
        let _ = pending.link.send(
            self.now,
            Message::Refused {
                reason: reason.clone(),
            }
            .encode()
            .unwrap_or_default(),
        );
        pending.link.close_saying(Some((1008, reason.clone())));
        events.push(Event::Refused { seat, reason });
    }

    /// Sends `frame` to the peer `seat`, when it is there.
    fn send_to(&mut self, seat: u8, frame: Vec<u8>) {
        if let Some(peer) = self.peers.get_mut(&seat)
            && peer.link.send(self.now, frame).is_err()
        {
            // Closed on the write: its end is seen at its next pump.
        }
    }

    /// What the peers said, and whose connection ended.
    fn take_peers(&mut self, now: u64, events: &mut Vec<Event>) {
        let seats: Vec<u8> = self.peers.keys().copied().collect();
        for seat in seats {
            let Some(peer) = self.peers.get_mut(&seat) else {
                continue;
            };
            let mut frames = Vec::new();
            while let Some(frame) = peer.link.receive(now) {
                frames.push(frame);
            }
            let closed = peer.link.closed();
            for frame in &frames {
                match self.take_from(seat, frame, events) {
                    Taken::Ok => {}
                    Taken::Bad => {
                        self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
                        if let Some(peer) = self.peers.get_mut(&seat) {
                            peer.bad_packets = peer.bad_packets.saturating_add(1);
                        }
                    }
                    Taken::OutOfTurn(reason) => {
                        self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
                        self.refuse_peer(seat, reason, events);
                        break;
                    }
                }
            }
            if closed && self.peers.contains_key(&seat) {
                self.peer_left(seat, events);
            }
        }
    }

    /// Reads one frame of the peer `seat`: a packet to forward, the records of a late join,
    /// or the late joiner's ready. A message out of turn ends the connection with a sentence.
    fn take_from(&mut self, seat: u8, frame: &[u8], events: &mut Vec<Event>) -> Taken {
        let message = match Message::decode(frame) {
            Ok(message) => message,
            Err(_) => return Taken::Bad,
        };
        let joining = self.peers.get(&seat).is_some_and(|peer| peer.joining);
        match message {
            Message::To { seat: to, packet } => {
                if joining {
                    return Taken::Bad;
                }
                let present = self.peers.get(&to).is_some_and(|peer| !peer.joining);
                if !present || to == seat {
                    self.stats.undeliverable = self.stats.undeliverable.saturating_add(1);
                    return Taken::Ok;
                }
                let Ok(frame) = Message::From { seat, packet }.encode() else {
                    self.stats.undeliverable = self.stats.undeliverable.saturating_add(1);
                    return Taken::Ok;
                };
                // The faults' time: a loopback per destination.
                let queued = self
                    .forward
                    .get_mut(&to)
                    .is_some_and(|loopback| loopback.send(self.now, frame).is_ok());
                if !queued {
                    self.stats.undeliverable = self.stats.undeliverable.saturating_add(1);
                    return Taken::Ok;
                }
                self.stats.forwarded = self.stats.forwarded.saturating_add(1);
                Taken::Ok
            }
            Message::Log { seat: to, .. } => {
                // The records of a late join are the peers' own: forwarded as they are, at
                // once, for the WebSocket loses nothing.
                if !self.peers.get(&to).is_some_and(|peer| peer.joining) {
                    self.stats.undeliverable = self.stats.undeliverable.saturating_add(1);
                    return Taken::Ok;
                }
                self.send_to(to, frame.to_vec());
                Taken::Ok
            }
            Message::Ready { tick } => {
                if !joining {
                    return Taken::Bad;
                }
                let entities = self.peers.get(&seat).and_then(|peer| peer.entities.clone());
                let Ok(told) = Message::Joined {
                    seat,
                    entities,
                    tick,
                }
                .encode() else {
                    return Taken::Bad;
                };
                let others: Vec<u8> = self.peers.keys().copied().filter(|s| *s != seat).collect();
                for other in others {
                    self.send_to(other, told.clone());
                }
                if let Some(peer) = self.peers.get_mut(&seat) {
                    peer.joining = false;
                }
                let Ok(start) = Message::Start { tick }.encode() else {
                    return Taken::Bad;
                };
                self.send_to(seat, start);
                events.push(Event::CaughtUp { seat, tick });
                Taken::Ok
            }
            Message::Hello { .. } => {
                Taken::OutOfTurn("a peer says hello once; this said it twice".to_string())
            }
            _ => Taken::Bad,
        }
    }

    /// Refuses a seated peer, telling it why: its connection ends.
    fn refuse_peer(&mut self, seat: u8, reason: String, events: &mut Vec<Event>) {
        if let Some(peer) = self.peers.remove(&seat) {
            self.stats.refused = self.stats.refused.saturating_add(1);
            self.refused.push((Some(seat), reason.clone()));
            let mut link = peer.link;
            let _ = link.send(
                self.now,
                Message::Refused {
                    reason: reason.clone(),
                }
                .encode()
                .unwrap_or_default(),
            );
            link.close_saying(Some((1008, reason.clone())));
            events.push(Event::Refused {
                seat: Some(seat),
                reason,
            });
            // A peer the others knew is told left to them, as one that left is: else they
            // wait at the barrier for a seat that is gone.
            if !peer.joining {
                self.tell_left(seat, events);
            }
        }
    }

    /// Tells every other peer that `seat` left (it did, or it was refused), and says so.
    fn tell_left(&mut self, seat: u8, events: &mut Vec<Event>) {
        let told = Message::Left { seat }.encode().unwrap_or_default();
        let others: Vec<u8> = self.peers.keys().copied().collect();
        for other in others {
            self.send_to(other, told.clone());
        }
        events.push(Event::Left { seat });
    }

    /// The peer `seat`'s connection ended: the others are told.
    fn peer_left(&mut self, seat: u8, events: &mut Vec<Event>) {
        if let Some(mut peer) = self.peers.remove(&seat) {
            peer.link.close();
            if !peer.joining {
                self.tell_left(seat, events);
            }
        }
    }

    /// The frames the faults held, due by now, go on their sockets.
    fn deliver_due(&mut self, now: u64, _events: &mut Vec<Event>) {
        let seats: Vec<u8> = self.forward.keys().copied().collect();
        for seat in seats {
            let Some(loopback) = self.forward.get_mut(&seat) else {
                continue;
            };
            let mut due = Vec::new();
            while let Some(frame) = loopback.receive(now) {
                due.push(frame);
            }
            for frame in due {
                self.send_to(seat, frame);
            }
        }
    }

    /// The session starts when every seat is taken, or `start_wait` ticks after the first
    /// hello with the seats that are there (a connection that said no hello yet holds the
    /// start for as long as its hello may come): the absent seats are told left to everybody,
    /// every peer is told who plays what, and the start goes out.
    fn start_if_due(&mut self, now: u64, events: &mut Vec<Event>) {
        if self.started.is_some() || self.peers.is_empty() {
            return;
        }
        let present = self.peers.len();
        let all = usize::from(self.seats) == present;
        // A connection that was taken but said no hello yet holds the start for as long as
        // its hello may still come: a peer whose hello is a few frames on the way is not
        // left out of the start.
        let hello_pending = self
            .pending
            .iter()
            .any(|pending| now.saturating_sub(pending.since_tick) < HELLO_WAIT_TICKS);
        let waited = self
            .first_hello
            .is_some_and(|first| now.saturating_sub(first) >= self.start_wait)
            && !hello_pending;
        if !all && !waited {
            return;
        }
        self.started = Some(now);
        let seats: Vec<u8> = self.peers.keys().copied().collect();
        let absent: Vec<u8> = (0..self.seats)
            .filter(|seat| !self.peers.contains_key(seat))
            .collect();
        for absent in absent {
            let told = Message::Left { seat: absent }.encode().unwrap_or_default();
            for seat in &seats {
                self.send_to(*seat, told.clone());
            }
        }
        for seat in &seats {
            let entities = self.peers.get(seat).and_then(|peer| peer.entities.clone());
            let told = Message::Joined {
                seat: *seat,
                entities,
                tick: 0,
            }
            .encode()
            .unwrap_or_default();
            for other in &seats {
                if other != seat {
                    self.send_to(*other, told.clone());
                }
            }
        }
        let start = Message::Start { tick: 0 }.encode().unwrap_or_default();
        for seat in &seats {
            self.send_to(*seat, start.clone());
        }
        events.push(Event::Started { present: seats });
    }
}

/// What a connection is told whose first frame is not a message.
#[cfg(not(target_arch = "wasm32"))]
const NOT_A_RELAY_MESSAGE: &str = "this is a relay for a session of peers, not a server: its \
                                   first frame must be a peer's hello (net.join {url, seat, \
                                   peers}; `gamecraft-cli serve --relay --world WORLD` runs a \
                                   relay); a server's session is served with `serve --net` and \
                                   joined with net.join {url} without `peers`";

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> Message {
        Message::Hello {
            engine: "gamecraft 0.1.0".into(),
            fingerprint: 42,
            seat: 1,
            peers: 2,
            input_delay_ticks: 2,
            entities: Some(vec![EntityId(3)]),
            name: "window".into(),
        }
    }

    #[test]
    fn a_message_round_trips_through_its_frame() {
        let messages = vec![
            hello(),
            Message::Relay {
                seats: 2,
                input_delay_ticks: 2,
                fingerprint: None,
                engine: None,
                started: false,
            },
            Message::Welcome {
                seat: 1,
                peers: 2,
                input_delay_ticks: 2,
                others: vec![Other {
                    seat: 0,
                    entities: None,
                }],
                late: false,
            },
            Message::Refused {
                reason: "the world differs".into(),
            },
            Message::Start { tick: 0 },
            Message::Joined {
                seat: 2,
                entities: Some(vec![EntityId(9)]),
                tick: 120,
            },
            Message::Left { seat: 1 },
            Message::To {
                seat: 0,
                packet: PeerPacket {
                    tick: 3,
                    final_tick: 3,
                    clock: 0,
                    seen: None,
                    held: false,
                    paced: false,
                    frame: 0,
                    waited: 0,
                    ack: 2,
                    inputs: vec![],
                    confirmed: None,
                },
            },
            Message::Snapshot { seat: 2 },
            Message::Log {
                seat: 2,
                from_tick: 1,
                inputs: vec![],
                head: ConfirmedHash { tick: 30, hash: 7 },
                last: true,
                refused: None,
            },
            Message::Ready { tick: 30 },
        ];
        for message in messages {
            let frame = message.encode().expect("it encodes");
            assert_eq!(Message::decode(&frame).expect("it reads"), message);
        }
        assert!(
            Message::decode(
                &Message::decode(&hello().encode().unwrap())
                    .unwrap()
                    .encode()
                    .unwrap()
            )
            .is_ok()
        );
    }

    #[test]
    fn any_other_bytes_are_refused_never_a_panic() {
        let bad: Vec<Vec<u8>> = vec![
            Vec::new(),
            b"not json".to_vec(),
            b"{}".to_vec(),
            b"null".to_vec(),
            b"[1,2,3]".to_vec(),
            vec![0u8, 1, 2],
            br#"{"type": "hello"}"#.to_vec(),
            br#"{"type": "relay", "seats": 2}"#.to_vec(),
            br#"{"type": "nope", "seats": 2, "input_delay_ticks": 2, "fingerprint": null, "engine": null, "started": false}"#.to_vec(),
            br#"{"type": "hello", "engine": "gamecraft 0.1.0", "fingerprint": 42, "seat": 1, "peers": 2, "input_delay_ticks": 2, "entities": null, "name": "w", "extra": 1}"#.to_vec(),
            br#"{"type": "hello", "engine": "gamecraft 0.1.0", "fingerprint": -1, "seat": 1, "peers": 2, "input_delay_ticks": 2, "entities": null, "name": "w"}"#.to_vec(),
            br#"{"type": "hello", "engine": "gamecraft 0.1.0", "fingerprint": 42, "seat": 300, "peers": 2, "input_delay_ticks": 2, "entities": null, "name": "w"}"#.to_vec(),
            br#"{"type": "to", "seat": 1, "packet": {"tick": 1, "ack": 0, "inputs": [], "confirmed": null, "x": 1}}"#.to_vec(),
            br#"{"type": "start", "tick": -1}"#.to_vec(),
            vec![0u8; MAX_PACKET_BYTES + 1],
            (0..=255u8).collect(),
        ];
        for bytes in bad {
            assert!(Message::decode(&bytes).is_err(), "{bytes:?}");
        }
        // A valid message followed by nothing strange: the longest frame that is still read.
        let frame = hello().encode().unwrap();
        assert!(Message::decode(&frame).is_ok());
    }

    /// Random and mutated frames: never a panic.
    #[test]
    fn random_and_mutated_frames_are_messages_or_errors() {
        let seed_text = hello().encode().unwrap();
        let mut rng = gamecraft_math::Rng::new(7);
        for _ in 0..4000 {
            let len = usize::try_from(rng.below(200)).unwrap_or(0);
            let bytes: Vec<u8> = (0..len)
                .map(|_| u8::try_from(rng.below(256)).unwrap_or(0))
                .collect();
            let _ = Message::decode(&bytes);
            let mut mutated = seed_text.clone();
            let at = usize::try_from(rng.below(mutated.len() as u64 + 1)).unwrap_or(0);
            if at < mutated.len() {
                mutated[at] = u8::try_from(rng.below(256)).unwrap_or(0);
            }
            let _ = Message::decode(&mutated);
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_relay_on_any_free_port_names_its_address_and_refuses_a_bad_seat_count() {
        let world = World::new("relay-unit", 7);
        let relay = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        assert!(
            relay.url().starts_with("ws://127.0.0.1:"),
            "{}",
            relay.url()
        );
        assert_eq!(relay.seats(), 3);
        assert!(!relay.started().is_some());
        let state = relay.state_json();
        assert_eq!(state["role"], "relay");
        assert_eq!(state["seats"], 3);
        assert_eq!(state["peers"][2]["state"], "absent");
        let error = Relay::bind("127.0.0.1:0", 1, &world).expect_err("one seat");
        assert!(error.to_string().contains("`seats` is 1"), "{error}");
    }

    /// The world is the relay's from the moment it is bound: its card names the fingerprint
    /// before any hello, and a hello of another world is refused before it is seated, the
    /// first hello too (CI run 50486896804: the stranger's hello came first).
    #[test]
    fn the_world_is_the_relays_before_any_hello_and_a_strangers_is_refused_first() {
        let world = World::new("relay-unit", 7);
        let mut other = World::new("relay-unit", 7);
        other.name = "another-world".into();
        let relay = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        match relay.card() {
            Message::Relay {
                fingerprint: Some(card),
                engine: None,
                ..
            } => assert_eq!(card, crate::fingerprint(&world)),
            other => panic!("the card names the world's fingerprint before any hello: {other:?}"),
        }
        assert_eq!(
            relay.state_json()["fingerprint"],
            format!("{:016x}", crate::fingerprint(&world))
        );
        // A hello of another world is refused before it is seated, with nothing seated yet.
        let error = relay
            .check_hello(
                1,
                3,
                2,
                crate::fingerprint(&other),
                "gamecraft 0.1.0",
                "stranger",
            )
            .expect_err("another world");
        assert!(
            error.contains("the world differs") && error.contains("open the same world"),
            "{error}"
        );
        assert!(relay.peers.is_empty() && relay.session.is_none());
        // The world's hello is one of the session.
        let fingerprint = crate::fingerprint(&world);
        relay
            .check_hello(1, 3, 2, fingerprint, "gamecraft 0.1.0", "ana")
            .expect("the world's peer");
    }
}
