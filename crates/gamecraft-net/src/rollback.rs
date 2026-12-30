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
//!
//! Over a socket the peers meet through a relay ([`crate::relay`]), and a peer's end of that
//! is [`PeerSession`]: one connection, the handshake, the start at the agreed tick, the
//! late join's replay, and the packets multiplexed by seat. A host pumps it around each
//! tick as it pumps a server ([`crate::Serving`]): [`PeerSession::before_tick`] reads, the
//! step runs, [`PeerSession::after_tick`] sends. The connection is any [`Transport`]: a
//! socket natively, the browser's WebSocket in the window's page.

use gamecraft_engine::rollback::{BeyondWindow, Desync, PeerPacket, RollbackSettings};
use gamecraft_engine::{CommandError, Session};
use gamecraft_world::EntityId;
use serde_json::Value;

use crate::MAX_PACKET_BYTES;
use crate::error::NetError;
use crate::link::{Counters, Link};
use crate::transport::Transport;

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
        // The packets the step built go out whether it stepped or waited: a cut packet
        // vouches only through its last record and leans on the acknowledgements, so a host
        // that waits without sending holds the other for good (2026-12-29; the window and the
        // CLI always sent).
        let stepped = self
            .session
            .run("sim.step", &serde_json::json!({"ticks": 1}));
        self.write(now)
            .map_err(|e| CommandError::Failed(format!("the packet did not go on its link: {e}")))?;
        stepped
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

/// A peer's end of a session of peers over a relay ([`crate::relay`]), over any
/// [`Transport`]: a socket natively, the page's WebSocket in a browser.
mod session {
    use super::*;
    use crate::relay::{HELLO_WAIT_TICKS, Message, version_differs};
    use crate::{NetError, identity};
    use gamecraft_engine::rollback::{ConfirmedHash, TickInputs};
    use gamecraft_world::World;
    use serde_json::json;

    /// How many ticks a late joiner waits for the records of the session: a minute.
    pub const LOG_WAIT_TICKS: u64 = 3600;

    /// The most bytes of records one chunk of a late join carries; the frame stays under
    /// [`MAX_PACKET_BYTES`] with room for the message around them.
    pub const LOG_CHUNK_BYTES: usize = MAX_PACKET_BYTES / 2;

    /// The most entries one chunk of a late join carries, whatever their size.
    pub const LOG_CHUNK_ENTRIES: usize = 4096;

    /// Where a peer's connection to the relay stands.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Phase {
        /// The connection is open; the relay's card is waited for.
        Connecting,
        /// The hello went; the welcome is waited for.
        Helloed,
        /// Welcomed; the start is waited for, with the other peers.
        Waiting,
        /// Welcomed late; the records of the confirmed ticks are waited for.
        CatchingUp,
        /// The session runs: a tick a frame steps and the packets travel.
        Running,
        /// The relay refused the hello, or its card said a session this peer is not of
        /// (another protocol version, world, delay or peers count) and the peer ended
        /// before it said hello, or its welcome said one (another version) and the peer
        /// ended before it took anything of it, saying why; the connection is closed.
        Refused(String),
        /// The connection ended, or the handshake got no answer; the session is over.
        Failed(String),
        /// `net.leave` ended it.
        Left,
    }

    impl Phase {
        /// Its name, as `net.state` shows it.
        pub fn name(&self) -> &'static str {
            match self {
                Phase::Connecting => "connecting",
                Phase::Helloed => "helloed",
                Phase::Waiting => "waiting",
                Phase::CatchingUp => "catching_up",
                Phase::Running => "running",
                Phase::Refused(_) => "refused",
                Phase::Failed(_) => "failed",
                Phase::Left => "left",
            }
        }

        /// Why it ended, once it did.
        pub fn reason(&self) -> Option<&str> {
            match self {
                Phase::Refused(reason) | Phase::Failed(reason) => Some(reason),
                _ => None,
            }
        }
    }

    /// What a pump told the host of the session ([`PeerSession::before_tick`]).
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum PeerEvent {
        /// The relay took the hello: this peer holds its seat; `late` when the session runs
        /// and its records are on their way.
        Welcomed { seat: u8, late: bool },
        /// The session starts: step from `tick`.
        Started { tick: u64 },
        /// A peer joined.
        Joined { seat: u8 },
        /// A peer left.
        Left { seat: u8 },
        /// A peer joins late, and this one was asked for the records of the session: they
        /// go out with the next frames.
        Snapshot { for_seat: u8 },
        /// The late join's records came and were replayed to `tick`.
        CaughtUp { tick: u64 },
        /// The relay refused this peer, saying why; the session is over.
        Refused(String),
        /// The connection ended or the handshake got no answer; the session is over.
        Failed(String),
        /// This peer's state hash of the confirmed tick `tick` is `mine` and peer `peer`'s is
        /// `theirs`: the two simulations parted, and a session of equals cannot repair it
        /// (`net.state`'s `desync`). Told once for each parting; the session goes on until
        /// the host ends it.
        Desync {
            tick: u64,
            peer: u8,
            mine: u64,
            theirs: u64,
        },
        /// A record of peer `peer` for tick `tick` came when this peer stood at `at_tick`,
        /// past the rollback window: the tick is not stepped again, and the peers part at it
        /// (`net.state`'s `beyond_window`). Told once for each.
        BeyondWindow { tick: u64, peer: u8, at_tick: u64 },
    }

    impl PeerEvent {
        /// The sentence a window shows for the event.
        pub fn line(&self) -> String {
            match self {
                PeerEvent::Welcomed { seat, late: false } => {
                    format!("This window is peer {seat} of the session; the others are waited for")
                }
                PeerEvent::Welcomed { seat, late: true } => format!(
                    "This window is peer {seat} of the running session; the records of its \
                     ticks so far are waited for"
                ),
                PeerEvent::Started { tick } => format!("The session starts at tick {tick}"),
                PeerEvent::Joined { seat } => format!("Peer {seat} joined the session"),
                PeerEvent::Left { seat } => format!("Peer {seat} left the session"),
                PeerEvent::Snapshot { for_seat } => format!(
                    "Peer {for_seat} joins late: the records of the confirmed ticks go to it"
                ),
                PeerEvent::CaughtUp { tick } => format!(
                    "The records of the session were replayed to tick {tick}, on the others' \
                     hash"
                ),
                PeerEvent::Refused(reason) => format!("The relay refused this window: {reason}"),
                PeerEvent::Failed(reason) => reason.clone(),
                PeerEvent::Desync {
                    tick,
                    peer,
                    mine,
                    theirs,
                } => format!(
                    "This peer parted from peer {peer} at tick {tick}: its state hash of the \
                     tick is {mine:016x} and the peer's is {theirs:016x}. A session of peers \
                     cannot repair that (its peers are equals); net.leave ends it"
                ),
                PeerEvent::BeyondWindow {
                    tick,
                    peer,
                    at_tick,
                } => format!(
                    "A record of peer {peer} for tick {tick} came when this peer stood at tick \
                     {at_tick}, past the rollback window: the tick is not stepped again, and \
                     the peers part at it; net.leave ends the session"
                ),
            }
        }

        /// Whether the session is over after this event.
        pub fn ends(&self) -> bool {
            matches!(self, PeerEvent::Refused(_) | PeerEvent::Failed(_))
        }
    }

    /// A late join this peer serves: the records it still has to send, for one seat.
    #[derive(Clone, Copy, Debug)]
    struct Serving {
        for_seat: u8,
        from_tick: u64,
        head: ConfirmedHash,
    }

    /// One peer of a session of peers over a relay: its connection, the handshake and the
    /// start, and the packets by seat. The engine's session is the host's ([`PeerSession`]
    /// borrows it for each frame); the world must play at tick 0 and hold the session of
    /// peers already ([`Session::open_rollback`], [`Session::join_rollback`]) when this is
    /// made.
    pub struct PeerSession {
        link: Box<dyn Transport>,
        url: String,
        settings: RollbackSettings,
        seat: u8,
        own: Option<Vec<EntityId>>,
        name: String,
        fingerprint: u64,
        engine: String,
        phase: Phase,
        /// The token of the seat's holder, from the welcome: what the peer comes back on the
        /// seat with ([`PeerSession::token`]). 0 before the welcome said it. It goes in no
        /// event, no state and no error.
        token: u64,
        /// The tick of the host the phase began at, once the host said one.
        since: Option<u64>,
        /// The link says the hello itself as soon as the relay's card came ([`Transport::greet`]):
        /// reading the card then only checks it.
        greeted: bool,
        /// The peers the welcome said were present, for the whole session
        /// (`present_at_welcome` of `net.state`): whoever leaves later does not change
        /// what the relay's card said at the welcome.
        present: Vec<u8>,
        /// The records of the late join so far, and the tick the next chunk must start at.
        log: Vec<TickInputs>,
        log_next: u64,
        serving: Option<Serving>,
        /// The tick of the host a seat began holding this peer past its word in
        /// ([`Rollback::held_by_a_seat_past_its_word`]), for the sentence that ends it.
        held_since: Option<u64>,
        start_tick: u64,
        bad_frames: u64,
        /// The parts of the seats' last words the relay sent before the words they belong to
        /// ([`Message::Records`]): put into the word of that seat when it comes, in tick order,
        /// at most what a packet carries in ticks; a word that would carry more is refused.
        record_parts: std::collections::BTreeMap<u8, Vec<TickInputs>>,
        /// The parting and the record beyond the window the host was told of
        /// ([`PeerEvent::Desync`], [`PeerEvent::BeyondWindow`]): each is told once. The engine
        /// keeps the first of each for the whole session.
        told_desync: Option<Desync>,
        told_beyond: Option<BeyondWindow>,
    }

    impl std::fmt::Debug for PeerSession {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("PeerSession")
                .field("url", &self.url)
                .field("seat", &self.seat)
                .field("phase", &self.phase.name())
                .field("start_tick", &self.start_tick)
                .finish()
        }
    }

    impl PeerSession {
        /// Connects to the relay at `url` as the peer `seat` of a session of `settings`
        /// (seat 0 opens it, a joiner takes a seat from 1), playing `own` or the seat's
        /// character, named `name`, for the world `document` (whose fingerprint and engine
        /// build the hello states), over a socket ([`crate::SocketLink`]). The hello goes
        /// once the relay's card came. `token` is the token of the seat's holder when this
        /// peer comes back on the seat it left ([`PeerSession::over`]).
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::too_many_arguments)]
        pub fn connect(
            url: &str,
            settings: RollbackSettings,
            seat: u8,
            own: Option<Vec<EntityId>>,
            name: &str,
            document: &World,
            seed: u64,
            token: u64,
        ) -> Result<PeerSession, NetError> {
            let link = crate::socket::SocketLink::connect(url, seed)?;
            Self::over(
                Box::new(link),
                url,
                settings,
                seat,
                own,
                name,
                document,
                token,
            )
        }

        /// A peer's end over `link`, a connection the host made to the relay at `url` (a
        /// page's WebSocket, [`PeerSession::connect`]'s socket): as the peer `seat` of a
        /// session of `settings`, playing `own` or the seat's character, named `name`, for
        /// the world `document`. The hello goes once the relay's card came. `token` is the
        /// token the relay gave the seat's holder in its welcome ([`PeerSession::token`]): a
        /// peer that comes back on the seat it left sends it, and the relay seats it there
        /// again as a late joiner; 0 for a peer that holds none (refused for a seat that was
        /// taken before: it is another player's).
        #[allow(clippy::too_many_arguments)]
        pub fn over(
            link: Box<dyn Transport>,
            url: &str,
            settings: RollbackSettings,
            seat: u8,
            own: Option<Vec<EntityId>>,
            name: &str,
            document: &World,
            token: u64,
        ) -> Result<PeerSession, NetError> {
            settings.validate().map_err(|detail| NetError::Config {
                field: if detail.starts_with("`peers`") {
                    "peers"
                } else {
                    "input_delay_ticks"
                },
                detail,
            })?;
            if seat >= settings.peers {
                return Err(NetError::Config {
                    field: "seat",
                    detail: format!(
                        "`seat` is {seat}, and a session of {} peers has the seats 0 to {}",
                        settings.peers,
                        settings.peers.saturating_sub(1)
                    ),
                });
            }
            let mut link = link;
            let fingerprint = identity::fingerprint(document);
            let engine = identity::engine();
            // A page's link says the hello itself once the card came: its frames are too
            // long to say it in time ([`Transport::greet`]). The card is checked all the same
            // when it is read, and the relay checks the hello.
            let hello = Message::Hello {
                engine: engine.clone(),
                fingerprint,
                seat,
                peers: settings.peers,
                input_delay_ticks: settings.input_delay_ticks,
                entities: own.clone(),
                name: name.to_string(),
                token,
                protocol: crate::PROTOCOL_VERSION,
            };
            let greeted = hello.encode().is_ok_and(|frame| link.greet(frame));
            Ok(PeerSession {
                link,
                url: url.to_string(),
                settings,
                seat,
                own,
                name: name.to_string(),
                fingerprint,
                engine,
                phase: Phase::Connecting,
                // The token this peer comes with: its seat's, from the welcome before; the
                // welcome that comes says it again (the same for the holder).
                token,
                since: None,
                greeted,
                present: Vec::new(),
                log: Vec::new(),
                log_next: 1,
                serving: None,
                held_since: None,
                start_tick: 0,
                bad_frames: 0,
                record_parts: std::collections::BTreeMap::new(),
                told_desync: None,
                told_beyond: None,
            })
        }

        /// Says what the engine found of the session in the step before, as an event for the
        /// host, each once: a desync (two hashes of one confirmed tick that differ) and a
        /// record that came beyond the rollback window. Both are the engine's, kept as the
        /// first of their kind ([`Rollback::desync`], [`Rollback::beyond_window`]) and laid
        /// open in `net.state` (`desync`, `beyond_window`) with a sentence (`warning`); the
        /// event is the line a window or the command line shows. Nothing is said again on a
        /// host's next frame for the same one.
        fn tell_parting(&mut self, session: &Session, events: &mut Vec<PeerEvent>) {
            let Some(rollback) = session.rollback() else {
                return;
            };
            if let Some(desync) = rollback.desync()
                && self.told_desync != Some(desync)
            {
                self.told_desync = Some(desync);
                events.push(PeerEvent::Desync {
                    tick: desync.tick,
                    peer: u8::try_from(desync.peer).unwrap_or(u8::MAX),
                    mine: desync.mine,
                    theirs: desync.theirs,
                });
            }
            if let Some(beyond) = rollback.beyond_window()
                && self.told_beyond != Some(beyond)
            {
                self.told_beyond = Some(beyond);
                events.push(PeerEvent::BeyondWindow {
                    tick: beyond.tick,
                    peer: u8::try_from(beyond.peer).unwrap_or(u8::MAX),
                    at_tick: beyond.at_tick,
                });
            }
        }

        /// The relay's address.
        pub fn url(&self) -> &str {
            &self.url
        }

        /// This peer's seat.
        pub fn seat(&self) -> u8 {
            self.seat
        }

        /// The token the relay gave this peer for its seat in its welcome: what it comes
        /// back on the seat with ([`PeerSession::over`]). `None` before the welcome, and
        /// after a refusal. The token is the host's to keep out of everything it shows.
        pub fn token(&self) -> Option<u64> {
            (self.token != 0).then_some(self.token)
        }

        /// Where the connection stands.
        pub fn phase(&self) -> &Phase {
            &self.phase
        }

        /// Whether the session runs: ticks step and packets travel.
        pub fn running(&self) -> bool {
            self.phase == Phase::Running
        }

        /// Why the session is over, once it is (the relay's refusal, or the connection's end).
        /// The word of `seat` with the parts of its records that came before it
        /// ([`Message::Records`]), in tick order; the parts are dropped with them.
        fn word_with_parts(
            &mut self,
            seat: u8,
            mut last: Option<PeerPacket>,
        ) -> Option<PeerPacket> {
            let parts = self.record_parts.remove(&seat).unwrap_or_default();
            if let Some(word) = last.as_mut() {
                let mut inputs = std::mem::take(&mut word.inputs);
                inputs.extend(parts);
                inputs.sort_by_key(|kept| kept.tick);
                inputs.dedup_by_key(|kept| kept.tick);
                word.inputs = inputs;
            }
            last
        }

        pub fn ended(&self) -> Option<&str> {
            self.phase.reason()
        }

        /// The tick the session started from.
        pub fn start_tick(&self) -> u64 {
            self.start_tick
        }

        /// What the link counted, packets and bytes both ways.
        pub fn counters(&self) -> Counters {
            self.link.counters()
        }

        /// Ends the session here: the connection closes and the relay tells the others.
        pub fn leave(&mut self) {
            let _ = self.link.close();
            self.phase = Phase::Left;
        }

        /// Before the step into tick `now`: what the relay said since the last frame is
        /// read, the handshake goes on, a late join's records are replayed, and the peers'
        /// packets are handed to the session. The events are the host's to show. Nothing
        /// steps here, and the step is refused by the engine until the session runs
        /// ([`PeerSession::running`]).
        pub fn before_tick(&mut self, now: u64, session: &mut Session) -> Vec<PeerEvent> {
            let mut events = Vec::new();
            if self.since.is_none() {
                self.since = Some(now);
            }
            self.tell_parting(session, &mut events);
            while self.ended().is_none() && self.phase != Phase::Left {
                let Some(frame) = self.link.receive(now) else {
                    break;
                };
                match Message::decode(&frame) {
                    Ok(message) => self.take(message, now, session, &mut events),
                    Err(_) => self.bad_frames = self.bad_frames.saturating_add(1),
                }
            }
            // The connection's own sentence says the server; at a relay it is the relay's.
            if self.ended().is_none()
                && self.phase != Phase::Left
                && let Some(why) = self.link.ended()
            {
                self.fail(why.replace("the server", "the relay"), &mut events);
            }
            let since = self.since.unwrap_or(now);
            let waited = now.saturating_sub(since);
            match &self.phase {
                Phase::Connecting | Phase::Helloed if waited >= HELLO_WAIT_TICKS => {
                    let why = format!(
                        "the relay at {} said nothing within {HELLO_WAIT_TICKS} ticks: is it a \
                         relay (`gamecraft-cli serve --relay --world WORLD`)? A server's address \
                         is joined with net.join {{url}} without `peers`",
                        self.url
                    );
                    self.fail(why, &mut events);
                }
                Phase::CatchingUp if waited >= LOG_WAIT_TICKS => {
                    let why = format!(
                        "the records of the session did not come within {LOG_WAIT_TICKS} ticks"
                    );
                    self.fail(why, &mut events);
                }
                _ => {}
            }
            // A running peer that a seat holds past its word hears why it gets nowhere: the
            // seat says its input is final only through what this peer replayed anyway while
            // it stands further, so this peer's barrier holds it for good (a join far behind
            // on a long session whose records the others forgot). Counted from the first
            // frame it is seen; ended with a sentence, never a standstill (2026-12-29).
            if self.phase == Phase::Running
                && let Some(seat) = session.rollback_held_by_a_seat_past_its_word()
            {
                let since = *self.held_since.get_or_insert(now);
                if now.saturating_sub(since) >= LOG_WAIT_TICKS {
                    let why = format!(
                        "seat {seat} went on without sending the records of the ticks above tick \
                         {}, so this peer cannot step one tick further: the session is too long \
                         to join here (the others keep their records for {} ticks)",
                        session.rollback_confirmed().map_or(0, |kept| kept.tick),
                        gamecraft_engine::rollback::KEEP_OWN_TICKS
                    );
                    self.fail(why, &mut events);
                }
            } else {
                self.held_since = None;
            }
            events
        }

        /// After the step that ended on tick `now`: the session's packets go to the relay
        /// for their seats, and a late join's records go out a chunk a frame. An error means
        /// the connection is gone.
        pub fn after_tick(&mut self, now: u64, session: &mut Session) -> Result<(), NetError> {
            if self.phase != Phase::Running {
                return Ok(());
            }
            // Every packet goes out, and the log chunk is served, whatever one of them does:
            // the first error is given back at the end (until 2026-12-29 a frame that could
            // not be written came out of the loop with `?`, and the other seats' packets and
            // the chunk of a late join stayed unsent that frame).
            let mut first: Option<NetError> = None;
            for (seat, packet) in session.rollback_take_outbox() {
                let sent = u8::try_from(seat)
                    .map_err(|_| {
                        NetError::Session(
                            "a seat over 255 came out of the engine's session".to_string(),
                        )
                    })
                    .and_then(|seat| {
                        Message::To { seat, packet }
                            .encode()
                            .and_then(|frame| self.link.send(now, frame))
                    });
                if let Err(error) = sent
                    && first.is_none()
                {
                    first = Some(error);
                }
            }
            if let Some(serving) = self.serving.take()
                && let Err(error) = self.serve(serving, now, session)
                && first.is_none()
            {
                first = Some(error);
            }
            match first {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }

        /// What the connection knows, as `net.state` lays it over the engine's `rollback`
        /// block: the mode, the relay's address, the phase and why it ended, the tick the
        /// session started from and the link's counters.
        pub fn link_json(&self) -> Value {
            json!({
                "role": "peer",
                "mode": "relay",
                "url": self.url,
                "name": self.name,
                "seat": self.seat,
                "phase": self.phase.name(),
                "reason": self.phase.reason(),
                "start_tick": self.start_tick,
                "entities": self.own,
                "relay": {
                    "seats": self.settings.peers,
                    "input_delay_ticks": self.settings.input_delay_ticks,
                    "present_at_welcome": self.present,
                    "bad_frames": self.bad_frames,
                    "serving_snapshot_for": self.serving.map(|serving| serving.for_seat),
                },
                "counted": self.link.counters().to_json(),
            })
        }

        /// Everything the peer knows, as `net.state` shows it: the engine's `rollback` block
        /// with [`PeerSession::link_json`] laid over it.
        pub fn state_json(&self, session: &Session) -> Value {
            let mut state = session.rollback_json().unwrap_or_else(|| json!({}));
            if let (Some(state), Some(link)) = (state.as_object_mut(), self.link_json().as_object())
            {
                for (key, value) in link {
                    state.insert(key.clone(), value.clone());
                }
            }
            state
        }

        /// What the link counted, as `net.profile` lays it over the engine's rollback
        /// statistics.
        pub fn link_profile(&self) -> Value {
            json!({
                "role": "peer",
                "mode": "relay",
                "seat": self.seat,
                "url": self.url,
                "phase": self.phase.name(),
                "reason": self.phase.reason(),
                "counted": self.link.counters().to_json(),
                "bad_frames": self.bad_frames,
            })
        }

        /// One message of the relay.
        fn take(
            &mut self,
            message: Message,
            now: u64,
            session: &mut Session,
            events: &mut Vec<PeerEvent>,
        ) {
            match message {
                Message::Relay {
                    seats,
                    input_delay_ticks,
                    fingerprint,
                    engine,
                    protocol,
                    ..
                } if self.phase == Phase::Connecting => {
                    // The protocol version first: two builds that differ there differ in
                    // whatever else (2026-12-30). An old relay cannot refuse a peer of a
                    // newer version, so the peer ends itself with the relay's own sentence.
                    let differs = if protocol != crate::PROTOCOL_VERSION {
                        Some(version_differs(
                            crate::PROTOCOL_VERSION,
                            protocol,
                            "the relay",
                        ))
                    } else if seats != self.settings.peers {
                        Some(format!(
                            "the relay seats {seats} peers and this peer is one of {} (net.open's \
                             `peers`)",
                            self.settings.peers
                        ))
                    } else if input_delay_ticks != self.settings.input_delay_ticks {
                        Some(format!(
                            "the session's input delay is {input_delay_ticks} ticks and this \
                             peer's is {}",
                            self.settings.input_delay_ticks
                        ))
                    } else if fingerprint.is_some_and(|known| known != self.fingerprint) {
                        Some(format!(
                            "the world differs: the relay's session is of fingerprint \
                             {:016x} and this peer's is {:016x}; open the same world",
                            fingerprint.unwrap_or(0),
                            self.fingerprint
                        ))
                    } else if engine.as_deref().is_some_and(|known| known != self.engine) {
                        Some(format!(
                            "the engine build differs: the session is `{}` and this peer is `{}`; \
                             use the same build",
                            engine.as_deref().unwrap_or(""),
                            self.engine
                        ))
                    } else {
                        None
                    };
                    if let Some(why) = differs {
                        self.refused(why, events);
                        return;
                    }
                    if self.greeted {
                        // The link said it as the card came.
                        self.phase = Phase::Helloed;
                        self.since = Some(now);
                        return;
                    }
                    let hello = Message::Hello {
                        engine: self.engine.clone(),
                        fingerprint: self.fingerprint,
                        seat: self.seat,
                        peers: self.settings.peers,
                        input_delay_ticks: self.settings.input_delay_ticks,
                        entities: self.own.clone(),
                        name: self.name.clone(),
                        token: self.token,
                        protocol: crate::PROTOCOL_VERSION,
                    };
                    match hello.encode().and_then(|frame| self.link.send(now, frame)) {
                        Ok(()) => {
                            self.phase = Phase::Helloed;
                            self.since = Some(now);
                        }
                        Err(e) => self.fail(format!("the hello did not go out: {e}"), events),
                    }
                }
                Message::Welcome {
                    seat,
                    peers,
                    input_delay_ticks: _,
                    others,
                    late,
                    token,
                    epoch,
                    empty,
                    protocol,
                } if self.phase == Phase::Helloed => {
                    // Before anything of the welcome is taken (the token, the peers): a
                    // relay of another version, or of a build older than the field, ends
                    // this peer with the same sentence the relay would have for its hello
                    // (2026-12-30).
                    if protocol != crate::PROTOCOL_VERSION {
                        self.refused(
                            version_differs(crate::PROTOCOL_VERSION, protocol, "the relay"),
                            events,
                        );
                        return;
                    }
                    if seat != self.seat {
                        self.fail(
                            format!(
                                "the relay seated this peer at {seat}, where it asked for {}",
                                self.seat
                            ),
                            events,
                        );
                        return;
                    }
                    // The seat is this peer's for as long as the relay runs: its token is
                    // what brings it back. And it is the seat's `epoch`th holder: its packets
                    // say so.
                    self.token = token;
                    session.rollback_at_epoch(epoch);
                    self.present = others.iter().map(|other| other.seat).collect();
                    for other in &others {
                        let joined = session
                            .rollback_peer_joined(usize::from(other.seat), other.entities.clone())
                            .and_then(|_| {
                                session.rollback_peer_epoch(usize::from(other.seat), other.epoch)
                            });
                        if let Err(why) = joined {
                            self.fail(
                                format!(
                                    "the relay says peer {} joined, and the session refuses it: {why}",
                                    other.seat
                                ),
                                events,
                            );
                            return;
                        }
                    }
                    // The seats taken before and empty now: counted as the survivors
                    // count them, so that a hash told under these holders is a word this
                    // peer compares (a seat never taken is 0 on all, and nothing to set);
                    // and left as the survivors saw them leave, with the seat's last word,
                    // so that the seat's last ticks step on the same records here, whoever
                    // lost a frame, or without one, when they knew no let-go either. The
                    // seat is joined for the word only: it is left, nothing waits for it,
                    // and it counts the one holder it had. Its characters are the hello's.
                    // A seat the welcome names in neither list was never taken, or its only
                    // taker broke off before its `Ready`: nobody is coming on it now, and
                    // the newcomer waits for no packet of it (the survivors were told it
                    // left at the start). Joined for nothing, left without a word.
                    for seat in 0..usize::from(peers) {
                        if seat == usize::from(self.seat)
                            || others.iter().any(|other| usize::from(other.seat) == seat)
                            || empty.iter().any(|empty| usize::from(empty.seat) == seat)
                        {
                            continue;
                        }
                        if let Err(why) = session.rollback_peer_left_with(seat, None) {
                            self.fail(
                                format!(
                                    "the relay named no holder of seat {seat}, and the session \
                                     refuses its leaving: {why}"
                                ),
                                events,
                            );
                            return;
                        }
                    }
                    for empty in &empty {
                        let seat = usize::from(empty.seat);
                        let taken = session
                            .rollback_peer_joined(seat, empty.entities.clone())
                            .and_then(|_| session.rollback_peer_epoch(seat, empty.epoch))
                            .and_then(|_| {
                                session.rollback_peer_left_with(
                                    seat,
                                    self.word_with_parts(empty.seat, empty.last.clone()),
                                )
                            });
                        if let Err(why) = taken {
                            self.fail(
                                format!(
                                    "the relay says seat {} was taken and left, and the session \
                                     refuses it: {why}",
                                    empty.seat
                                ),
                                events,
                            );
                            return;
                        }
                    }
                    self.phase = if late {
                        Phase::CatchingUp
                    } else {
                        Phase::Waiting
                    };
                    self.since = Some(now);
                    events.push(PeerEvent::Welcomed { seat, late });
                }
                Message::Start { tick } if self.phase == Phase::Waiting => {
                    let at = session.rollback().map_or(0, |rollback| rollback.tick());
                    if tick != at {
                        self.fail(
                            format!(
                                "the relay says the session starts at tick {tick}, and this peer \
                                 stands at {at}"
                            ),
                            events,
                        );
                        return;
                    }
                    self.start_tick = tick;
                    self.phase = Phase::Running;
                    self.since = Some(now);
                    events.push(PeerEvent::Started { tick });
                }
                Message::Log {
                    seat: _,
                    from_tick,
                    inputs,
                    head,
                    last,
                    refused,
                } if self.phase == Phase::CatchingUp => {
                    if let Some(why) = refused {
                        self.fail(
                            format!("the records of the session cannot be given: {why}"),
                            events,
                        );
                        return;
                    }
                    if from_tick != self.log_next {
                        // A chunk from the first tick while others were held: the serving
                        // began anew, the peer that served it having left and the relay
                        // having asked another. A chunk says only whom it is for, not who
                        // sends it, so the serving's beginning is the sign; the order is
                        // safe, for the old server's chunks reached the joiner before its
                        // end was seen. What was held is dropped. Until 2026-12-29 the
                        // joiner stood in `CatchingUp` for ever.
                        if from_tick <= 1 && self.log_next > 1 {
                            self.log.clear();
                            self.log_next = 1;
                        } else {
                            self.fail(
                                format!(
                                    "the records of the session came out of order: a chunk from \
                                     tick {from_tick} where {} was expected",
                                    self.log_next
                                ),
                                events,
                            );
                            return;
                        }
                    }
                    if let Some(newest) = inputs.last().map(|changes| changes.tick) {
                        self.log_next = newest.saturating_add(1);
                    }
                    self.log.extend(inputs);
                    if !last {
                        return;
                    }
                    // The peers that are present are the welcome's (joined); where each
                    // stands is what its packets say from here: until the first comes this
                    // peer waits (the barrier), then it catches up with the present
                    // (`gamecraft_engine::rollback::Rollback::catch_up_ticks`).
                    let log = std::mem::take(&mut self.log);
                    let present = std::mem::take(&mut self.present);

                    let replayed = session.rollback_catch_up(log, head);
                    let replayed = replayed.and_then(|()| {
                        Message::Ready { tick: head.tick }
                            .encode()
                            .and_then(|frame| self.link.send(now, frame))
                            .map_err(|e| e.to_string())
                    });
                    match replayed {
                        Ok(()) => {
                            self.present = present;
                            self.start_tick = head.tick;
                            self.phase = Phase::Waiting;
                            self.since = Some(now);
                            events.push(PeerEvent::CaughtUp { tick: head.tick });
                        }
                        Err(e) => {
                            let why = e.to_string();
                            self.fail(why, events);
                        }
                    }
                }
                Message::From { seat, packet } if self.phase == Phase::Running => {
                    session.rollback_deliver(usize::from(seat), packet);
                }
                Message::Joined {
                    seat,
                    entities,
                    tick,
                    epoch,
                } if matches!(self.phase, Phase::Running | Phase::Waiting) => {
                    // A peer the welcome listed is said to join again at the start: the
                    // same characters make it the same news, other ones a relay that lies.
                    let again =
                        session
                            .rollback_peer_plays(usize::from(seat))
                            .is_some_and(|plays| {
                                entities
                                    .as_ref()
                                    .is_none_or(|entities| plays == entities.as_slice())
                            });
                    let joined = if again {
                        Ok(())
                    } else {
                        session
                            .rollback_peer_joined(usize::from(seat), entities)
                            .map(|_| ())
                    }
                    // The relay counts the holders of the seat; the engine takes its count.
                    .and_then(|_| session.rollback_peer_epoch(usize::from(seat), epoch))
                    .and_then(|_| {
                        if tick > 0 {
                            session.rollback_known_through(usize::from(seat), tick)
                        } else {
                            Ok(())
                        }
                    });
                    match joined {
                        Ok(()) => events.push(PeerEvent::Joined { seat }),
                        Err(why) => self.fail(
                            format!("the relay says peer {seat} joined, and the session refuses it: {why}"),
                            events,
                        ),
                    }
                }
                Message::Records { seat, inputs } => {
                    // Part of the seat's last word, before the word itself: kept for it.
                    // (A word of 128 ticks is more than a frame carries; until 2026-12-29
                    // the relay sent the word as an empty frame instead.)
                    let held = self.record_parts.entry(seat).or_default();
                    for changes in inputs {
                        held.push(changes);
                    }
                    held.sort_by_key(|kept| kept.tick);
                    held.dedup_by_key(|kept| kept.tick);
                    if held.len()
                        > usize::try_from(gamecraft_engine::rollback::MAX_INPUT_TICKS_PER_PACKET)
                            .unwrap_or(usize::MAX)
                    {
                        self.fail(
                            format!(
                                "the relay sent more parts of seat {seat}'s last word than a \
                                 packet carries in ticks"
                            ),
                            events,
                        );
                    }
                }
                Message::Left { seat, last }
                    if matches!(
                        self.phase,
                        Phase::Running | Phase::Waiting | Phase::CatchingUp
                    ) =>
                {
                    // With the seat's last word, as the relay made it, its records put back
                    // from the parts that came before it: the survivors step the seat's last
                    // ticks on the same records, whoever lost a frame.
                    let last = self.word_with_parts(seat, last);
                    if let Err(why) = session.rollback_peer_left_with(usize::from(seat), last) {
                        self.fail(
                            format!(
                                "the relay says seat {seat} left, and the session refuses its \
                                     leaving: {why}"
                            ),
                            events,
                        );
                        return;
                    }
                    // `present` stays what the welcome said: the leaving is this event and
                    // the session's `rollback_peer_left`, not a rewriting of the card.
                    events.push(PeerEvent::Left { seat });
                }
                Message::Snapshot { seat } if self.phase == Phase::Running => {
                    let served = session.rollback().and_then(|rollback| {
                        rollback.late_join_open().ok()?;
                        Some(Serving {
                            for_seat: seat,
                            from_tick: 1,
                            head: rollback
                                .confirmed()
                                .unwrap_or(ConfirmedHash { tick: 0, hash: 0 }),
                        })
                    });
                    match served {
                        Some(serving) => {
                            self.serving = Some(serving);
                            events.push(PeerEvent::Snapshot { for_seat: seat });
                        }
                        None => {
                            // The records are not kept any more: the joiner is told so.
                            let why = session
                                .rollback()
                                .and_then(|rollback| rollback.late_join_open().err())
                                .unwrap_or_else(|| {
                                    "this peer holds no session of peers".to_string()
                                });
                            let message = Message::Log {
                                seat,
                                from_tick: 0,
                                inputs: Vec::new(),
                                head: ConfirmedHash { tick: 0, hash: 0 },
                                last: true,
                                refused: Some(why),
                            };
                            if let Ok(frame) = message.encode() {
                                let _ = self.link.send(now, frame);
                            }
                        }
                    }
                }
                Message::Refused { reason } => self.refused(reason, events),
                _ => self.bad_frames = self.bad_frames.saturating_add(1),
            }
        }

        /// Refused, saying why: the relay refused the hello, or its card said a session this
        /// peer is not of. The connection is closed.
        fn refused(&mut self, reason: String, events: &mut Vec<PeerEvent>) {
            if self.ended().is_some() {
                // The card and the relay's answer can both say it: told once.
                return;
            }
            self.phase = Phase::Refused(reason.clone());
            let _ = self.link.close();
            events.push(PeerEvent::Refused(reason));
        }

        /// The session is over, saying why.
        fn fail(&mut self, why: String, events: &mut Vec<PeerEvent>) {
            if self.ended().is_some() {
                return;
            }
            let _ = self.link.close();
            self.phase = Phase::Failed(why.clone());
            events.push(PeerEvent::Failed(why));
        }

        /// Sends one chunk of the records a late joiner replays, of at most
        /// [`LOG_CHUNK_BYTES`]; the rest goes with the next frames. The head is the confirmed
        /// tick of now, never lower than the one the chunk before named: serving a long log
        /// takes time (eight kilobytes a frame, about six ticks with three players moving)
        /// while the others step on, and a head fixed when the serving began left the joiner
        /// hundreds of ticks behind, past what the others still kept (2026-12-29: every join
        /// after 1500 ticks stood still in a circle). The joiner takes the head from the last
        /// chunk, so no message changes; a chunk of no entries is the last one, as before.
        fn serve(
            &mut self,
            serving: Serving,
            now: u64,
            session: &mut Session,
        ) -> Result<(), NetError> {
            let serving = match session.rollback_confirmed() {
                Some(confirmed) if confirmed.tick >= serving.head.tick => Serving {
                    head: confirmed,
                    ..serving
                },
                _ => serving,
            };
            // The records up to the head the joiner is promised now: the log may hold ticks
            // beyond it that are not confirmed yet, and the joiner replays the confirmed.
            let entries = session.rollback_log_chunk(serving.from_tick, LOG_CHUNK_ENTRIES);
            let mut inputs: Vec<TickInputs> = Vec::new();
            let mut bytes = 0_usize;
            for entry in &entries {
                if entry.tick > serving.head.tick {
                    break;
                }
                let size = serde_json::to_vec(&entry).map_or(MAX_PACKET_BYTES, |bytes| bytes.len());
                if !inputs.is_empty() && bytes.saturating_add(size) > LOG_CHUNK_BYTES {
                    break;
                }
                bytes = bytes.saturating_add(size);
                inputs.push(entry.clone());
            }
            let newest = inputs.last().map(|changes| changes.tick);
            let last = newest.is_none_or(|newest| newest >= serving.head.tick);
            let message = Message::Log {
                seat: serving.for_seat,
                from_tick: serving.from_tick,
                inputs,
                head: serving.head,
                last,
                refused: None,
            };
            let sent = message
                .encode()
                .and_then(|frame| self.link.send(now, frame));
            sent?;
            if !last {
                self.serving = Some(Serving {
                    from_tick: newest.map_or(serving.from_tick, |newest| newest.saturating_add(1)),
                    ..serving
                });
            }
            Ok(())
        }
    }
}

pub use session::{
    LOG_CHUNK_BYTES, LOG_CHUNK_ENTRIES, LOG_WAIT_TICKS, PeerEvent, PeerSession, Phase,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::Message;
    use gamecraft_engine::rollback::{ConfirmedHash, EntityInput, PeerPacket, TickInputs};
    use gamecraft_sim::Input;
    use gamecraft_world::{Character, Component, EntityDraft, World};
    use serde_json::json;

    fn packet() -> PeerPacket {
        PeerPacket {
            tick: 12,
            epoch: 1,
            final_tick: 12,
            clock: 0,
            seen: None,
            held: false,
            paced: false,
            frame: 0,
            waited: 0,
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
                    look_follows: false,
                }],
            }],
            confirmed: Some(ConfirmedHash { tick: 9, hash: 42 }),
            holders: 2,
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

    /// A link that says the hello itself when the relay's card comes
    /// ([`Transport::greet`]), as the page's WebSocket does when `says_it`, and never does as
    /// a socket; what it was handed and what went out is kept for the test.
    struct FakeLink {
        shared: std::rc::Rc<std::cell::RefCell<Fake>>,
        says_it: bool,
    }

    #[derive(Default)]
    struct Fake {
        inbox: std::collections::VecDeque<Vec<u8>>,
        sent: Vec<Vec<u8>>,
        greeted: Option<Vec<u8>>,
        closed: bool,
    }

    impl FakeLink {
        fn new(says_it: bool) -> (FakeLink, std::rc::Rc<std::cell::RefCell<Fake>>) {
            let shared = std::rc::Rc::new(std::cell::RefCell::new(Fake::default()));
            (
                FakeLink {
                    shared: std::rc::Rc::clone(&shared),
                    says_it,
                },
                shared,
            )
        }
    }

    impl Fake {
        /// The relay's card comes: a link that says the hello itself says it now.
        fn card(&mut self, fingerprint: u64) {
            let card = Message::Relay {
                seats: 2,
                input_delay_ticks: 2,
                fingerprint: Some(fingerprint),
                engine: None,
                started: false,
                protocol: crate::PROTOCOL_VERSION,
            }
            .encode()
            .expect("the card is written");
            self.inbox.push_back(card);
            if let Some(hello) = self.greeted.take() {
                self.sent.push(hello);
            }
        }

        fn hellos(&self) -> usize {
            self.sent
                .iter()
                .filter(|frame| matches!(Message::decode(frame), Ok(Message::Hello { .. })))
                .count()
        }
    }

    impl Link for FakeLink {
        fn send(&mut self, _now: u64, frame: Vec<u8>) -> Result<(), NetError> {
            self.shared.borrow_mut().sent.push(frame);
            Ok(())
        }

        fn receive(&mut self, _now: u64) -> Option<Vec<u8>> {
            self.shared.borrow_mut().inbox.pop_front()
        }
    }

    impl Transport for FakeLink {
        fn ended(&self) -> Option<String> {
            self.shared.borrow().closed.then(|| "closed".to_string())
        }

        fn close(&mut self) -> Result<(), NetError> {
            self.shared.borrow_mut().closed = true;
            Ok(())
        }

        fn greet(&mut self, hello: Vec<u8>) -> bool {
            if !self.says_it {
                return false;
            }
            self.shared.borrow_mut().greeted = Some(hello);
            true
        }
    }

    /// A world with two characters, as a session of two peers needs.
    fn two_characters() -> World {
        let mut world = World::new("two", 9);
        for (name, x) in [("Ann", 0.0), ("Bob", 2.0)] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, 0.0, 0.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .expect("a character");
        }
        world
    }

    /// A page's link says the hello as the card comes, without a frame of the host's: the
    /// relay waits [`crate::relay::HELLO_WAIT_TICKS`] for it, less than a software adapter's
    /// frame. Reading the card then checks it and says nothing twice; a socket's link, which
    /// says nothing by itself, has the host say the hello when it reads the card.
    #[test]
    fn a_link_that_says_the_hello_when_the_card_comes_needs_no_frame_of_the_host_for_it() {
        let world = two_characters();
        let settings = RollbackSettings::default();
        let fingerprint = crate::identity::fingerprint(&world);
        for says_it in [true, false] {
            let mut host = Session::new(world.clone());
            host.run("sim.start", &Value::Null).unwrap();
            host.join_rollback(settings, 1, None).unwrap();
            let (link, fake) = FakeLink::new(says_it);
            let mut peer = session::PeerSession::over(
                Box::new(link),
                "ws://127.0.0.1:1/",
                settings,
                1,
                None,
                "page",
                &world,
                0,
            )
            .expect("a peer's end");
            assert_eq!(peer.phase(), &session::Phase::Connecting);
            if says_it {
                // Handed to the link as the connection was made, and gone when the card is.
                assert!(fake.borrow().greeted.is_some(), "the link took the hello");
            } else {
                assert!(fake.borrow().greeted.is_none(), "a socket says nothing");
            }
            fake.borrow_mut().card(fingerprint);
            assert_eq!(peer.before_tick(1, &mut host), Vec::new());
            assert_eq!(peer.phase(), &session::Phase::Helloed, "said it: {says_it}");
            assert_eq!(fake.borrow().hellos(), 1, "said it: {says_it}");
            assert!(fake.borrow().sent.len() == 1, "nothing else went out");
            let hello = match Message::decode(&fake.borrow().sent[0]) {
                Ok(Message::Hello {
                    seat,
                    peers,
                    fingerprint,
                    name,
                    ..
                }) => (seat, peers, fingerprint, name),
                other => panic!("not a hello: {other:?}"),
            };
            assert_eq!(hello, (1, 2, fingerprint, "page".to_string()));
        }
        // A card of another world is refused, said hello or not: told once.
        let mut host = Session::new(world.clone());
        host.run("sim.start", &Value::Null).unwrap();
        host.join_rollback(settings, 1, None).unwrap();
        let (link, fake) = FakeLink::new(true);
        let mut peer = session::PeerSession::over(
            Box::new(link),
            "ws://127.0.0.1:1/",
            settings,
            1,
            None,
            "page",
            &world,
            0,
        )
        .expect("a peer's end");
        fake.borrow_mut().card(fingerprint ^ 1);
        let events = peer.before_tick(1, &mut host);
        assert!(
            matches!(
                events.as_slice(),
                [session::PeerEvent::Refused(reason)] if reason.contains("the world differs")
            ),
            "{events:?}"
        );
        assert!(fake.borrow().closed, "the connection is closed");
    }

    /// What every refusal of another protocol version says: that the versions differ, this
    /// build's, the relay's (`theirs`) and what to do.
    fn assert_version_sentence(reason: &str, theirs: &str) {
        assert!(reason.contains("the protocol version differs"), "{reason}");
        assert!(
            reason.contains(&format!("protocol {}", crate::PROTOCOL_VERSION)),
            "{reason}"
        );
        assert!(reason.contains(theirs), "{reason}");
        assert!(
            reason.contains("run the same version on every window and the relay"),
            "{reason}"
        );
    }

    /// The card and the welcome say the relay's protocol version. One of another version, or
    /// one without it (a build older than the field, read as none), ends this peer with the
    /// sentence that names both versions and what to do: an old relay cannot refuse a peer
    /// of a newer version, so the peer ends itself (2026-12-30; until then both were seated,
    /// sent their packets for ever and received none). The card is refused before the hello,
    /// the welcome before anything of it is taken (the token, the peers), and `net.state`
    /// carries the sentence in `reason`. A welcome of this build's version welcomes as ever.
    #[test]
    fn a_card_or_a_welcome_of_another_protocol_version_or_of_an_older_build_ends_the_peer_with_a_sentence()
     {
        let world = two_characters();
        let settings = RollbackSettings::default();
        let fingerprint = crate::identity::fingerprint(&world);
        let newer = crate::PROTOCOL_VERSION.wrapping_add(1);
        let with_version = |mut message: Value, protocol: Option<u8>| {
            if let Some(protocol) = protocol {
                message["protocol"] = json!(protocol);
            }
            message.to_string().into_bytes()
        };
        let card = || {
            json!({
                "type": "relay", "seats": 2, "input_delay_ticks": 2,
                "fingerprint": fingerprint, "engine": null, "started": false,
            })
        };
        let welcome = || {
            json!({
                "type": "welcome", "seat": 1, "peers": 2, "input_delay_ticks": 2,
                "others": [{"seat": 0, "entities": null, "epoch": 1}],
                "late": false, "token": 7, "epoch": 1, "empty": [],
            })
        };
        // A peer's end over a socket (it says the hello when its host reads the card), on
        // the host's session with seat 0 joined.
        let connect = || {
            let mut host = Session::new(world.clone());
            host.run("sim.start", &Value::Null).unwrap();
            host.join_rollback(settings, 1, None).unwrap();
            let (link, fake) = FakeLink::new(false);
            let peer = session::PeerSession::over(
                Box::new(link),
                "ws://127.0.0.1:1/",
                settings,
                1,
                None,
                "window",
                &world,
                0,
            )
            .expect("a peer's end");
            (peer, host, fake)
        };
        for (which, theirs, protocol) in [
            ("newer", format!("and the relay {newer};"), Some(newer)),
            (
                "older",
                "and the relay an older one that does not say its version".to_string(),
                None,
            ),
        ] {
            // The card: ended before the hello went out.
            let (mut peer, mut host, fake) = connect();
            fake.borrow_mut()
                .inbox
                .push_back(with_version(card(), protocol));
            let events = peer.before_tick(1, &mut host);
            assert!(
                matches!(
                    events.as_slice(),
                    [session::PeerEvent::Refused(reason)] if reason.contains("the protocol version differs")
                ),
                "the {which} build's card: {events:?}"
            );
            assert_version_sentence(peer.ended().expect("ended"), &theirs);
            assert!(fake.borrow().closed, "the connection is closed");
            assert_eq!(fake.borrow().hellos(), 0, "no hello went out");
            let state = peer.state_json(&host);
            assert_eq!(state["phase"], "refused", "{state}");
            assert_version_sentence(state["reason"].as_str().expect("the reason"), &theirs);
            assert_eq!(state["relay"]["bad_frames"], 0, "{state}");
            // The welcome: ended before anything of it was taken.
            let (mut peer, mut host, fake) = connect();
            fake.borrow_mut()
                .inbox
                .push_back(with_version(card(), Some(crate::PROTOCOL_VERSION)));
            assert_eq!(peer.before_tick(1, &mut host), Vec::new());
            assert_eq!(peer.phase(), &session::Phase::Helloed);
            let hello = match Message::decode(&fake.borrow().sent[0]) {
                Ok(hello) => hello,
                Err(e) => panic!("the hello is a message: {e}"),
            };
            assert_eq!(
                serde_json::to_value(&hello).expect("JSON")["protocol"],
                json!(crate::PROTOCOL_VERSION),
                "{hello:?}"
            );
            fake.borrow_mut()
                .inbox
                .push_back(with_version(welcome(), protocol));
            let events = peer.before_tick(2, &mut host);
            assert!(
                matches!(
                    events.as_slice(),
                    [session::PeerEvent::Refused(reason)] if reason.contains("the protocol version differs")
                ),
                "the {which} build's welcome: {events:?}"
            );
            assert_version_sentence(peer.ended().expect("ended"), &theirs);
            assert!(fake.borrow().closed, "the connection is closed");
            assert!(peer.token().is_none(), "the welcome's token was not taken");
            assert!(
                matches!(peer.phase(), session::Phase::Refused(_)),
                "{:?}",
                peer.phase()
            );
        }
        // A welcome of this build's version welcomes as ever.
        let (mut peer, mut host, fake) = connect();
        fake.borrow_mut()
            .inbox
            .push_back(with_version(card(), Some(crate::PROTOCOL_VERSION)));
        assert_eq!(peer.before_tick(1, &mut host), Vec::new());
        fake.borrow_mut()
            .inbox
            .push_back(with_version(welcome(), Some(crate::PROTOCOL_VERSION)));
        assert_eq!(
            peer.before_tick(2, &mut host),
            vec![session::PeerEvent::Welcomed {
                seat: 1,
                late: false
            }]
        );
        assert_eq!(peer.token(), Some(7));
    }
    /// A peer's end over a link that says nothing, welcomed beside seat 0 in a session of
    /// two (so it runs), on the host's session with seat 0 joined, saying the token `token`.
    fn running_beside_seat_0_with(
        token: u64,
    ) -> (
        session::PeerSession,
        Session,
        std::rc::Rc<std::cell::RefCell<Fake>>,
    ) {
        let world = two_characters();
        let settings = RollbackSettings::default();
        let fingerprint = crate::identity::fingerprint(&world);
        let mut host = Session::new(world.clone());
        host.run("sim.start", &Value::Null).unwrap();
        host.join_rollback(settings, 1, None).unwrap();
        let (link, fake) = FakeLink::new(false);
        let mut peer = session::PeerSession::over(
            Box::new(link),
            "ws://127.0.0.1:1/",
            settings,
            1,
            None,
            "page",
            &world,
            token,
        )
        .expect("a peer's end");
        fake.borrow_mut().card(fingerprint);
        assert_eq!(peer.before_tick(1, &mut host), Vec::new());
        let welcome = Message::Welcome {
            seat: 1,
            peers: 2,
            input_delay_ticks: 2,
            others: vec![crate::relay::Other {
                seat: 0,
                entities: None,
                epoch: 1,
            }],
            empty: vec![],
            protocol: crate::PROTOCOL_VERSION,
            late: false,
            token,
            epoch: 1,
        }
        .encode()
        .expect("the welcome is written");
        fake.borrow_mut().inbox.push_back(welcome);
        assert_eq!(
            peer.before_tick(2, &mut host),
            vec![session::PeerEvent::Welcomed {
                seat: 1,
                late: false
            }]
        );
        // The relay says the session starts at the tick this peer stands at.
        let start = Message::Start { tick: 0 }
            .encode()
            .expect("the start is written");
        fake.borrow_mut().inbox.push_back(start);
        assert_eq!(
            peer.before_tick(3, &mut host),
            vec![session::PeerEvent::Started { tick: 0 }]
        );
        assert!(peer.running(), "the session runs");
        (peer, host, fake)
    }

    /// A peer's end over a link that says nothing, welcomed beside seat 0 in a session of
    /// two (so it runs), on the host's session with seat 0 joined.
    fn running_beside_seat_0() -> (
        session::PeerSession,
        Session,
        std::rc::Rc<std::cell::RefCell<Fake>>,
    ) {
        running_beside_seat_0_with(7)
    }

    /// Neither a state hash nor a replay depends on a token. Two peers' ends with other tokens
    /// say hellos that differ in the token alone, and stepping the same packets (a relay
    /// forwards the same frames to whoever holds the seat) they stand on one hash with one
    /// `net.state`, the token in neither (2026-12-28, when the tokens became draws from the
    /// system's randomness: nothing deterministic may hang on them).
    #[test]
    fn the_token_is_nowhere_but_in_the_hello_and_no_hash_hangs_on_it() {
        let (mut one, mut host_one, fake_one) = running_beside_seat_0_with(11);
        let (mut other, mut host_other, fake_other) =
            running_beside_seat_0_with(0xfeed_face_cafe_babe);
        let hello = |fake: &std::rc::Rc<std::cell::RefCell<Fake>>| -> Message {
            fake.borrow()
                .sent
                .iter()
                .find_map(|frame| match Message::decode(frame) {
                    Ok(hello @ Message::Hello { .. }) => Some(hello),
                    _ => None,
                })
                .expect("the hello went out")
        };
        let (Message::Hello { token: first, .. }, Message::Hello { token: second, .. }) =
            (hello(&fake_one), hello(&fake_other))
        else {
            panic!("the hellos are hellos");
        };
        assert_eq!((first, second), (11, 0xfeed_face_cafe_babe));
        let said = |fake: &std::rc::Rc<std::cell::RefCell<Fake>>| -> String {
            fake.borrow()
                .sent
                .iter()
                .map(|frame| {
                    let mut value: serde_json::Value = serde_json::from_slice(frame).expect("JSON");
                    if let Some(object) = value.as_object_mut() {
                        object.remove("token");
                    }
                    value.to_string()
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(
            said(&fake_one),
            said(&fake_other),
            "the same frames, the token aside"
        );
        // The same frames come in; both step what they are given, from the tick they stand
        // at, for a while.
        // Six ticks: the peers wait for seat 0's packets at the window, as any peer does.
        for now in 4..=10u64 {
            let _ = stepped_on_packets(&mut one, &mut host_one, Vec::new());
            let _ = one.after_tick(now, &mut host_one);
            let _ = stepped_on_packets(&mut other, &mut host_other, Vec::new());
            let _ = other.after_tick(now, &mut host_other);
        }
        let hash = |host: &mut Session| {
            host.run("sim.state", &Value::Null)
                .expect("the state")
                .get("hash")
                .cloned()
                .expect("a hash")
        };
        assert_eq!(hash(&mut host_one), hash(&mut host_other), "one hash");
        let state_one = one.state_json(&host_one);
        let state_other = other.state_json(&host_other);
        assert_eq!(
            state_one, state_other,
            "one net.state, the token in neither"
        );
        assert!(
            !state_one.to_string().contains("18446744073709551615")
                && !state_one.to_string().contains("4702111234474983745"),
            "{state_one}"
        );
    }

    /// One frame: the packets seat 0 is said to send are delivered, the host's frame starts
    /// (`before_tick`) and one tick steps. The tick the host stands at is returned.
    fn stepped_on_packets(
        peer: &mut session::PeerSession,
        host: &mut Session,
        packets: Vec<PeerPacket>,
    ) -> u64 {
        for packet in packets {
            host.rollback_deliver(0, packet);
        }
        let _ = peer.before_tick(u64::MAX, host);
        host.run("sim.step", &json!({"ticks": 1}))
            .map_err(|e| e.to_string())
            .expect("a step");
        host.rollback().map_or(0, |rollback| rollback.tick())
    }

    /// A parting (two hashes of one confirmed tick that differ) and a record that came
    /// beyond the rollback window are told to the host once each, as an event with a line,
    /// and never on a frame that has nothing new.
    #[test]
    fn a_parting_and_a_record_beyond_the_window_are_told_once_each() {
        let (mut peer, mut host, fake) = running_beside_seat_0();
        assert!(fake.borrow().inbox.is_empty(), "nothing more comes");
        let scout = host
            .rollback_peer_plays(0)
            .and_then(|ids| ids.first().copied())
            .expect("the other seat's character");
        let first = Input {
            forward: 1.0,
            ..Input::default()
        };
        let other = Input {
            forward: 1.0,
            run: true,
            ..Input::default()
        };
        let straight = Input {
            forward: 1.0,
            right: 1.0,
            ..Input::default()
        };
        let rec = |tick: u64, input: &Input| TickInputs {
            tick,
            records: vec![EntityInput {
                entity: scout,
                input: input.clone(),
                look_follows: false,
            }],
        };
        let said = |tick: u64, final_tick: u64, frame: u64, inputs: Vec<TickInputs>| PeerPacket {
            tick,
            epoch: 1,
            final_tick,
            frame,
            clock: frame,
            seen: None,
            held: false,
            paced: false,
            waited: 0,
            ack: 0,
            inputs,
            confirmed: None,
            holders: 2,
        };
        // Nothing is told while the session steps as it should: the scout walks from tick 3,
        // runs from tick 5 (a record the packets carry two ticks ahead of the tick stepped).
        let at = stepped_on_packets(
            &mut peer,
            &mut host,
            vec![said(0, 3, 1, vec![rec(3, &first)])],
        );
        assert_eq!(at, 1);
        let at = stepped_on_packets(
            &mut peer,
            &mut host,
            vec![said(1, 5, 2, vec![rec(3, &first), rec(5, &other)])],
        );
        assert_eq!(at, 2);
        let at = stepped_on_packets(
            &mut peer,
            &mut host,
            vec![said(2, 8, 3, vec![rec(3, &first), rec(5, &other)])],
        );
        assert_eq!(at, 3);
        for tick in 4..=15 {
            let now = stepped_on_packets(&mut peer, &mut host, vec![]);
            assert_eq!(now, tick);
        }
        assert_eq!(host.rollback().map_or(0, |rollback| rollback.tick()), 15);
        assert!(host.rollback().unwrap().beyond_window().is_none());
        assert_eq!(peer.before_tick(1, &mut host), Vec::new());
        // Ten ticks past tick 5, the peer (still at tick 3, as its packet says) says another
        // record for it: a record the tick cannot be stepped again with. Beyond the window.
        stepped_on_packets(
            &mut peer,
            &mut host,
            vec![said(3, 9, 4, vec![rec(3, &first), rec(5, &straight)])],
        );
        let beyond = host
            .rollback()
            .unwrap()
            .beyond_window()
            .expect("said by the engine at once");
        assert_eq!(beyond.tick, 5);
        assert_eq!(beyond.at_tick, 15);
        let events = peer.before_tick(2, &mut host);
        assert!(
            matches!(
                events.as_slice(),
                [session::PeerEvent::BeyondWindow {
                    tick: 5,
                    peer: 0,
                    at_tick: 15
                }]
            ),
            "{events:?}"
        );
        let line = events[0].line();
        assert!(
            line.contains("record of peer 0 for tick 5")
                && line.contains("past the rollback window"),
            "{line}"
        );
        assert!(!events[0].ends(), "the host decides when the session ends");
        // Told once: the next frame, which has nothing new, says nothing.
        assert_eq!(peer.before_tick(3, &mut host), Vec::new());
        // A peer that lies about the hash of a confirmed tick: a parting, told once too.
        let tick = host.rollback().map_or(0, |rollback| rollback.tick());
        host.rollback_deliver(
            0,
            PeerPacket {
                confirmed: Some(ConfirmedHash { tick, hash: 1 }),
                holders: 2,
                ..said(tick, tick, tick + 2, vec![])
            },
        );
        let _ = peer.before_tick(4, &mut host);
        host.run("sim.step", &json!({"ticks": 1}))
            .map_err(|e| e.to_string())
            .expect("a step");
        let desync = host.rollback().unwrap().desync().expect("a parting");
        let events = peer.before_tick(5, &mut host);
        assert!(
            matches!(
                events.as_slice(),
                [session::PeerEvent::Desync {
                    tick,
                    peer: 0,
                    mine,
                    theirs: 1
                }] if *tick == desync.tick && *mine == desync.mine
            ),
            "{events:?}"
        );
        let line = events[0].line();
        assert!(
            line.contains("parted from peer 0") && line.contains(&format!("{:016x}", desync.mine)),
            "{line}"
        );
        assert_eq!(peer.before_tick(6, &mut host), Vec::new(), "told once");
    }

    /// `present_at_welcome` is what the welcome said, for the whole session: a peer that
    /// leaves later is an event and a `rollback_peer_left`, not a rewriting of the card.
    #[test]
    fn a_peer_that_left_later_stays_in_who_was_present_at_the_welcome() {
        let world = two_characters();
        let settings = RollbackSettings::default();
        let fingerprint = crate::identity::fingerprint(&world);
        let mut host = Session::new(world.clone());
        host.run("sim.start", &Value::Null).unwrap();
        host.join_rollback(settings, 1, None).unwrap();
        let (link, fake) = FakeLink::new(false);
        let mut peer = session::PeerSession::over(
            Box::new(link),
            "ws://127.0.0.1:1/",
            settings,
            1,
            None,
            "page",
            &world,
            0,
        )
        .expect("a peer's end");
        fake.borrow_mut().card(fingerprint);
        assert_eq!(peer.before_tick(1, &mut host), Vec::new());
        assert_eq!(peer.phase(), &session::Phase::Helloed);
        let welcome = Message::Welcome {
            seat: 1,
            peers: 2,
            input_delay_ticks: 2,
            others: vec![crate::relay::Other {
                seat: 0,
                entities: None,
                epoch: 1,
            }],
            empty: vec![],
            protocol: crate::PROTOCOL_VERSION,
            late: false,
            token: 7,
            epoch: 1,
        }
        .encode()
        .expect("the welcome is written");
        fake.borrow_mut().inbox.push_back(welcome);
        assert_eq!(
            peer.before_tick(2, &mut host),
            vec![session::PeerEvent::Welcomed {
                seat: 1,
                late: false
            }],
            "welcomed beside peer 0"
        );
        let left = Message::Left {
            seat: 0,
            last: None,
        }
        .encode()
        .expect("the leaving is written");
        fake.borrow_mut().inbox.push_back(left);
        let events = peer.before_tick(3, &mut host);
        assert!(
            events.contains(&session::PeerEvent::Left { seat: 0 }),
            "the other peer left: {events:?}"
        );
        assert_eq!(
            peer.link_json()["relay"]["present_at_welcome"],
            Value::Array(vec![Value::from(0)]),
            "the welcome said peer 0 was there"
        );
    }
}
