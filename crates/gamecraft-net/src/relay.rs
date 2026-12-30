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
//! **The protocol version comes first** (2026-12-30): the card, the hello and the welcome say
//! it ([`Message::Relay`], [`Message::Hello`], [`Message::Welcome`]), the relay refuses a
//! hello of another version with [`version_differs`], and a peer that reads a card or a
//! welcome of another version ends itself with the same sentence
//! (`rollback::PeerSession`); a seated peer whose every frame is bad is ended after
//! [`BAD_FRAMES_IN_A_ROW`] of them, for nothing else tells two builds apart once both were
//! seated. The session
//! **starts** when every seat is taken, or [`START_WAIT_TICKS`] after the first hello with
//! the seats that are there ([`Relay::start_wait`]; a connection that said no hello yet
//! holds the start for as long as its hello may come); the seats absent at the start are
//! told left to everybody. A peer that joins after the start is **late**: the relay asks the
//! lowest peer that was there from the start for its records of the confirmed ticks
//! ([`Message::Snapshot`]), forwards them ([`Message::Log`]), and once the joiner replayed
//! them ([`Message::Ready`]) tells the others it joined ([`Message::Joined`]) and the joiner
//! where to start ([`Message::Start`]).
//!
//! **A seat is its holder's.** The welcome gives the holder of a seat a token, as a server's
//! sessions do (`session.rs`: a `u64`, never 0, drawn from the relay's seeded generator), and
//! the relay keeps it for the seat for as long as it runs. A peer that left, cleanly or with a
//! line that dropped, comes back on the seat it left with that token in its hello
//! ([`Message::Hello::token`]): it is a late join on a seat that was used before, not a
//! resumed connection, and what its character did meanwhile is what it does when its peer is
//! gone. A hello without the token, or with another, is refused: the seat is another player's.
//! A hello with the token while the relay still holds the seat's old connection ends that one
//! and takes over ([`Relay::supersede`]). Each taking of a seat counts its **epoch**
//! ([`Message::Welcome::epoch`], [`Message::Joined::epoch`]): the frames of the former holder
//! can still be under way when the new one is told joined, and the peers tell them apart by it
//! (`gamecraft_engine::rollback::PeerPacket::epoch`). The token is in no event, no state and
//! no error of the relay: only the holder's connection ever sees it.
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

#[cfg(not(target_arch = "wasm32"))]
use gamecraft_engine::rollback::EntityInput;
use gamecraft_engine::rollback::{ConfirmedHash, PeerPacket, TickInputs};
#[cfg(not(target_arch = "wasm32"))]
use gamecraft_engine::rollback::{
    MAX_INPUT_DELAY_TICKS, MAX_PEERS, MIN_PEERS, PACKET_RECORDS_BYTES,
};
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
    /// Which holder of its seat it is: the epoch last said of the seat in a `Joined`
    /// ([`Message::Welcome::epoch`]), which is what its peers heard, not the count of its
    /// takings (a joiner that broke off before `Ready` raised that, and nobody heard of it).
    #[serde(default = "first_holder")]
    pub epoch: u64,
}

/// A seat that was taken before and is empty now, as a newcomer is told of it: the
/// holders its peers counted for it, so that the newcomer counts the same
/// (`PeerPacket::holders`). Its epoch is the one last said in a `Joined`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {
    /// The seat.
    pub seat: u8,
    /// The epoch last said of it.
    pub epoch: u64,
    /// The characters its holder played, as its hello said them ([`Message::Hello::entities`]):
    /// the seat is joined with them for its last word, whatever the word's records name (a
    /// word with no records names nobody, and the seat's characters are let go all the same).
    #[serde(default)]
    pub entities: Option<Vec<EntityId>>,
    /// The seat's last word, as its leaving told the others ([`Message::Left`]): a newcomer
    /// steps the seat's last ticks on the same records as they did, whoever lost a frame.
    /// `None` when the seat left without one: the newcomer then knows the let-go no more than
    /// the survivors did (the seat is left, and its characters go on the record they stood on).
    #[serde(default)]
    pub last: Option<PeerPacket>,
}

/// What travels between a peer and the relay: one JSON message per WebSocket frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    /// The relay to a new connection, first of all: the session it seats: the world's
    /// fingerprint (a relay told no world, before 2026-12-19, said `None` until the first
    /// hello), the engine build once a hello said it, and the protocol version the relay's
    /// build speaks ([`crate::PROTOCOL_VERSION`]; since 2026-12-30). A peer of another
    /// version ends on the card ([`rollback::PeerSession`]).
    Relay {
        seats: u8,
        input_delay_ticks: u8,
        fingerprint: Option<u64>,
        engine: Option<String>,
        started: bool,
        /// The protocol version of the relay's build. 0 as a card of a build older than
        /// this field reads: it said none.
        #[serde(default)]
        protocol: u8,
    },
    /// The handshake of a peer: what it is, what world it opened, where it sits, and the
    /// protocol version its build speaks (since 2026-12-30): the relay refuses another
    /// version before it seats the peer ([`Relay::check_hello`]).
    Hello {
        engine: String,
        fingerprint: u64,
        seat: u8,
        peers: u8,
        input_delay_ticks: u8,
        entities: Option<Vec<EntityId>>,
        name: String,
        /// The token of the seat's holder, from the welcome it was given at: a peer that
        /// comes back on the seat it left sends it; 0 for a peer that holds none.
        #[serde(default)]
        token: u64,
        /// The protocol version of the peer's build. 0 as a hello of a build older than
        /// this field reads: it said none.
        #[serde(default)]
        protocol: u8,
    },
    /// The relay's answer: the seat is this peer's, the others listed are present. `late`:
    /// the session runs, and a snapshot is on its way. `token` is the seat's, the holder's to
    /// come back with; `epoch` counts the takings of the seat, this one included; `protocol`
    /// is the relay's version (since 2026-12-30): a peer of another ends on it.
    Welcome {
        seat: u8,
        peers: u8,
        input_delay_ticks: u8,
        others: Vec<Other>,
        late: bool,
        #[serde(default)]
        token: u64,
        #[serde(default = "first_holder")]
        epoch: u64,
        /// The seats that were taken before and are empty now and whose epoch was said in a
        /// `Joined`, with that epoch and the seat's last word: a newcomer counts their holders
        /// as the survivors do, or every hash it is told would be a word under other holders,
        /// and a parting between them were never seen (2026-12-29); and it steps the seat's
        /// last ticks on the word, as the survivors did. A seat whose taker broke off before
        /// its first `Ready` is not among them: nobody heard of it, and it counts 0 on all.
        /// Empty in a welcome of an older build.
        #[serde(default)]
        empty: Vec<Empty>,
        /// The protocol version of the relay's build. 0 as a welcome of a build older than
        /// this field reads: it said none.
        #[serde(default)]
        protocol: u8,
    },
    /// The relay refuses the connection, saying why; it is closed after this.
    Refused { reason: String },
    /// The session starts: step from `tick` (0, or the confirmed tick of a late join).
    Start { tick: u64 },
    /// A peer joined: it plays `entities` (or the seat's character) and stands at `tick`
    /// (the head of its snapshot, for a late join: the others know its inputs through it),
    /// as the seat's `epoch`th holder.
    Joined {
        seat: u8,
        entities: Option<Vec<EntityId>>,
        tick: u64,
        #[serde(default = "first_holder")]
        epoch: u64,
    },
    /// A peer left, and this is its last word: the records of its newest packet to each
    /// receiver, the same for everybody, as one packet of the seat's holder (what it said
    /// last: the tick it stepped to, the tick its input is final through, its frame). The
    /// survivors step the same ticks on the same records, whoever of them lost a frame of
    /// the seat on the way; `None` when the seat said nothing yet (it left before it
    /// played). A frame of the seat still under way comes after this and is of no use.
    Left { seat: u8, last: Option<PeerPacket> },
    /// Part of the records of the seat `seat`'s last word, sent before the [`Message::Left`]
    /// it belongs to (a word holds up to [`RECENT_TICKS_MOST`] ticks, more than a frame
    /// carries): the receiver puts the parts it holds of the seat into the word it receives
    /// after them. The word's own `inputs` are empty; the parts are the word's records.
    Records { seat: u8, inputs: Vec<TickInputs> },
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

/// The epoch a message of an older build reads with: its seat's first holder.
fn first_holder() -> u64 {
    1
}

/// The sentence that ends a connection of another protocol version, the relay's for a peer's
/// hello ([`Relay::check_hello`]) and a peer's for the relay's card or welcome
/// (`rollback::PeerSession`): the same words on both sides, so that whoever reads them knows
/// what happened and what to do. `mine` is the version of the one that says it, `theirs` the
/// other's as its message said it (0: a build older than the field, which said none), and
/// `other` who that is.
///
/// Until 2026-12-30 the card, the hello and the welcome said no version: windows of one
/// version at a relay of another were both seated, sent 2400 packets each, received none
/// (the packets were `Taken::Bad`, counted at the relay only) and stood for ever.
pub fn version_differs(mine: u8, theirs: u8, other: &str) -> String {
    let theirs = if theirs == 0 {
        "an older one that does not say its version".to_string()
    } else {
        theirs.to_string()
    };
    format!(
        "the protocol version differs: this build speaks protocol {mine} and {other} \
         {theirs}; run the same version on every window and the relay"
    )
}

/// How many messages in a row a seated peer may say that the relay cannot read ([`Taken::Bad`])
/// before its connection is ended with a sentence ([`bad_frames`]): a second of one
/// receiver's messages at sixty a second. A frame that is a
/// message starts the count over, so one bad packet among good ones ends nobody. Until
/// 2026-12-30 the relay counted them and the peer stood for ever (`net.state` says the run
/// in `bad_in_a_row`).
pub const BAD_FRAMES_IN_A_ROW: u64 = 60;

/// Why a seated peer whose last [`BAD_FRAMES_IN_A_ROW`] frames were none the relay reads is
/// ended: the frames of another protocol version are those, and nothing else tells the two
/// builds apart once both were seated.
#[cfg(not(target_arch = "wasm32"))]
fn bad_frames() -> String {
    format!(
        "the relay cannot read the last {BAD_FRAMES_IN_A_ROW} messages of this player in a \
         row: they may come from a build of another protocol version (this relay speaks \
         protocol {}); run the same version on every window and the relay",
        crate::PROTOCOL_VERSION
    )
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
    /// The holder of `seat` said hello again with the seat's token while the relay still held
    /// its connection: that one is ended, and the seat is the hello's.
    Superseded { seat: u8 },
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
            Event::Superseded { seat } => {
                format!(
                    "Peer {seat}'s holder came back with the seat's token: the connection \
                          before is ended, and the seat is given again"
                )
            }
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
    token: u64,
}

/// What the relay keeps of a seat once it was taken: the token of its holder, given at the
/// first taking and the same at every return, and how many times the seat was taken (its
/// epoch: the first holder is 1).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
struct Held {
    token: u64,
    takings: u64,
    /// The epoch last said of the seat in a `Joined` (or at the start): what its peers
    /// counted. A takings that no `Joined` said yet (a joiner that broke off before `Ready`)
    /// is not theirs to know. 0 while nothing was said.
    said: u64,
    /// The seat's last word when it left, for a newcomer beside the empty seat
    /// ([`Message::Welcome::empty`]): the log it replays ends at a confirmed head below the
    /// let-go, and without the word it would repeat the seat's last real input above it.
    /// `None` while the seat holds, or when it left without one.
    last: Option<PeerPacket>,
    /// The characters its holder played, as the hello of its last taking said them.
    entities: Option<Vec<EntityId>>,
    /// The records the holder said, by tick, from the lowest head a late joiner still needs
    /// on ([`Relay::recent_from`]): a last word carries only what no receiver acknowledged,
    /// and a newcomer beside the empty seat, or one that is joining while the seat is there
    /// and sees it leave before a packet of it came, has nothing else to step the ticks above
    /// its head with ([`Relay::last_word`]). Bounded by [`RECENT_TICKS_MOST`] (128 ticks): a
    /// joiner whose replay takes longer than that than has a gap above its head when a seat
    /// leaves meanwhile, counted in [`RelayStats::words_with_a_gap`].
    recent: BTreeMap<u64, Vec<EntityInput>>,
    /// The highest final tick the seat's holder vouched for in any packet the relay took
    /// (`PeerPacket::final_tick`, of the holder of now: `epoch` is `takings`). A packet is
    /// cut by bytes, and a newer cut packet to a receiver vouches for less than an older one
    /// did, which `last_said` keeps no more: the word says this number. 0 until a packet said
    /// one; cleared when the seat is given again.
    final_tick: u64,
    /// The newest record the holder said of each of its characters, with the tick it was
    /// for, kept for as long as the seat is held: a player that holds one key for longer
    /// than the window has no record in `recent` when it leaves, and a newcomer that takes
    /// the word at the welcome, before its replay, lets the character go on this one
    /// ([`Relay::last_word`]).
    newest: Vec<(u64, EntityInput)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Held {
    /// Notes what a packet of the seat says its holder's input is final through: the
    /// highest any packet of the holder of now said, never less. A packet of a former
    /// holder, under way still, is not the word of this one.
    fn vouched_by(&mut self, packet: &PeerPacket) {
        if packet.epoch == self.takings {
            self.final_tick = self.final_tick.max(packet.final_tick);
        }
    }
}

/// The most ticks of a seat's records the relay keeps for its last word. A joiner whose head
/// lies further back than this gets a word without the records below it: the join is served
/// as well as a word can carry it, and the peers part at the first tick above the head that
/// stepped on another record, as before this bound (the engine's `beyond_window` rule).
const RECENT_TICKS_MOST: u64 = gamecraft_engine::rollback::MAX_INPUT_TICKS_PER_PACKET;

/// How far back a seat's records are kept below the head a joiner is served on, and below the
/// newest final tick while nobody joins: the rollback window (a confirmed head may lie that
/// far below the present tick), the input delay twice (a final tick lies a delay above the
/// present tick, and a tick's record is said a delay before it steps) and a margin for the
/// frames between a welcome and its first chunk. The ticks a peer may still step again, and a
/// few more; at most what a packet can carry ([`RECENT_TICKS_MOST`]).
const RECENT_TICKS_IDLE: u64 = gamecraft_engine::rollback::ROLLBACK_WINDOW_TICKS
    + 2 * gamecraft_engine::rollback::INPUT_DELAY_TICKS as u64
    + 4;

/// Why the connection of a seat's former holder is ended when the holder comes back.
#[cfg(not(target_arch = "wasm32"))]
const SUPERSEDED: &str = "the holder of this seat came back with the token of their welcome, \
                          and took the seat again; this connection is ended";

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
    /// The head of the log it replays, as the first chunk said it: from there a seat's
    /// records are kept for its last word while this peer joins ([`Relay::recent_from`]).
    log_head: Option<u64>,
    /// The peer asked for this peer's records while it joins, once asked: asked again only
    /// when that one leaves (a peer that does not serve leaving must not start the serving
    /// anew: its chunks under way would come "out of order").
    served_by: Option<u8>,
    since_tick: u64,
    bad_packets: u64,
    /// The messages in a row that the relay could not read: ended at
    /// [`BAD_FRAMES_IN_A_ROW`] ([`bad_frames`]), and 0 again after a frame that was one.
    bad_in_a_row: u64,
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
    /// The connections ended because the seat's holder said hello again with its token.
    pub superseded: u64,
    /// Messages the relay could not write for a peer (too large for a frame, or not JSON):
    /// said, counted, and the peer's connection is ended, never sent empty (until
    /// 2026-12-29 a word too large for a frame went out as an empty frame, and the
    /// receiver waited for a seat that was gone for ever).
    pub unsaid: u64,
    /// The last words whose records begin above the head of a joiner still being served:
    /// its replay took longer than the [`RECENT_TICKS_MOST`] ticks the relay keeps of a
    /// seat, so the ticks between its head and the oldest kept record are in no word. The
    /// newcomer then lets the seat's characters go on the newest record it replayed, as a
    /// survivor that lost a frame does; said, so that it is never silent.
    pub words_with_a_gap: u64,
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
    /// The seats that were taken, with the token of each holder and how many times the seat
    /// was taken: a seat that left stays its holder's.
    held: BTreeMap<u8, Held>,
    /// Of each seated peer, its newest packet to each receiver: what the relay says as the
    /// seat's last word when the seat leaves ([`Message::Left`]). Bounded by what a packet
    /// may carry; forgotten with the seat.
    last_said: BTreeMap<u8, BTreeMap<u8, PeerPacket>>,
    /// Draws the tokens of the seats ([`Relay::seed`]).
    /// Where the tokens of the seats come from: the system's randomness unless a host gives
    /// another ([`Relay::with_tokens`]); the seeded one is for tests only ([`Relay::seed`]).
    tokens: crate::token::Tokens,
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
            held: BTreeMap::new(),
            last_said: BTreeMap::new(),
            tokens: crate::token::Tokens::system(),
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

    /// The tokens of the seats from the engine's seeded generator, from `seed`: for tests
    /// only, which need the same tokens twice. A host gives [`crate::token::system_tokens`],
    /// or gives nothing and gets it; the generator runs backwards, so a seed is no secret.
    pub fn seed(&mut self, seed: u64) {
        self.tokens = crate::token::Tokens::seeded_for_tests(seed);
    }

    /// Where the tokens of the seats come from: a `u64` that is never 0, one draw a token.
    /// A host that gives nothing gets the system's randomness ([`crate::token`]).
    pub fn with_tokens(&mut self, source: crate::token::TokenSource) {
        self.tokens = crate::token::Tokens::from(source);
    }

    /// The token of `seat`'s holder, once the seat was taken: what its holder comes back
    /// with. For a host's own use; it goes in no event, state or error.
    pub fn token_of(&self, seat: u8) -> Option<u64> {
        self.held.get(&seat).map(|held| held.token)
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
            let frame = match card.encode() {
                Ok(frame) => frame,
                Err(error) => {
                    // The card is the relay's own: it cannot be written, the connection is
                    // ended saying so (a refusal written by hand, the only way left).
                    self.stats.unsaid = self.stats.unsaid.saturating_add(1);
                    let _ = link.send(
                        now,
                        Message::Refused {
                            reason: format!("the relay could not write its card: {error}"),
                        }
                        .encode()
                        .unwrap_or_default(),
                    );
                    link.close_saying(Some((
                        1008,
                        "the relay could not write its card".to_string(),
                    )));
                    continue;
                }
            };
            if link.send(now, frame).is_err() {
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
            protocol: crate::PROTOCOL_VERSION,
        }
    }

    /// Answers `net.state` on a relaying host.
    pub fn state_json(&self) -> Value {
        let peers: Vec<Value> = (0..self.seats)
            .map(|seat| {
                // How many times the seat was taken (0: never), and whose it stays: the
                // token itself is said nowhere.
                let held = self.held.get(&seat).map_or(json!(null), |held| {
                    json!({
                        "takings": held.takings,
                        "said": held.said,
                        // The seat's last word: how many records it carries and through which tick
                        // the holder's input was final (null: no word kept).
                        "last_records": held.last.as_ref().map(|last| last.inputs.len()),
                        "last_final": held.last.as_ref().map(|last| last.final_tick),
                        "last_ticks": held.last.as_ref().map(|last| {
                            last.inputs.iter().map(|kept| kept.tick).collect::<Vec<u64>>()
                        }),
                    })
                });
                let Some(peer) = self.peers.get(&seat) else {
                    return json!({"seat": seat, "state": "absent", "held": held});
                };
                json!({
                    "seat": seat,
                    "state": if peer.joining { "joining" } else { "present" },
                    "held": held,
                    "name": peer.name,
                    "entities": peer.entities,
                    "original": peer.original,
                    "since_tick": peer.since_tick,
                    "bad_packets": peer.bad_packets,
                    "bad_in_a_row": peer.bad_in_a_row,
                    "counted": peer.link.counters().to_json(),
                })
            })
            .collect();
        json!({
            "role": "relay",
            "url": self.url(),
            "protocol": crate::PROTOCOL_VERSION,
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
            "superseded": self.stats.superseded,
            "unsaid": self.stats.unsaid,
            "words_with_a_gap": self.stats.words_with_a_gap,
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
                        token,
                        protocol,
                    }) => {
                        let checked = self.check_hello(
                            seat,
                            peers,
                            input_delay_ticks,
                            fingerprint,
                            protocol,
                            &engine,
                            &name,
                            token,
                        );
                        checked.map(|()| Hello {
                            seat,
                            engine,
                            input_delay_ticks,
                            entities,
                            name,
                            token,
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
    /// The protocol version comes first (since 2026-12-30): a peer of another version, or of
    /// a build older than the field, is refused with [`version_differs`], before anything
    /// else is looked at, for two builds that differ there differ in whatever else. A seat
    /// that was taken before is its holder's: only a hello with the token of its welcome is
    /// seated on it ([`Relay::supersede`] when the relay still holds the seat's connection);
    /// another is refused, saying the seat is another player's. The token is in no sentence.
    #[allow(clippy::too_many_arguments)]
    fn check_hello(
        &self,
        seat: u8,
        peers: u8,
        input_delay_ticks: u8,
        fingerprint: u64,
        protocol: u8,
        engine: &str,
        name: &str,
        token: u64,
    ) -> Result<(), String> {
        if protocol != crate::PROTOCOL_VERSION {
            return Err(version_differs(
                crate::PROTOCOL_VERSION,
                protocol,
                "the peer",
            ));
        }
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
        let holder = self.held.get(&seat).is_some_and(|held| held.token == token);
        if let Some(peer) = self.peers.get(&seat) {
            // The seat is held. Its holder may come back on it, and then the connection
            // before is ended ([`Relay::supersede`]); anybody else is refused as for a taken
            // seat.
            if !holder {
                return Err(format!(
                    "seat {seat} is taken, by `{}`; take a free seat",
                    peer.name
                ));
            }
        } else if !holder && self.held.contains_key(&seat) {
            return Err(format!(
                "seat {seat} is another player's: it was taken before, and only its holder \
                 comes back on it, with the token of their welcome (net.join {{url, seat, \
                 peers, token}}); take a seat nobody had"
            ));
        }
        // One late join at a time; the connection of the seat's former holder, about to be
        // ended, is no joiner in the way.
        let takeover = self.peers.contains_key(&seat);
        if self
            .peers
            .iter()
            .any(|(other, peer)| peer.joining && (*other != seat || !takeover))
        {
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

    /// A hello was taken: the connection is the peer of its seat. A seat the relay still
    /// held is given again to its holder: the connection before is ended
    /// ([`Relay::supersede`]), and the seat counts one taking more.
    fn seat(&mut self, pending: Pending, hello: Hello, now: u64, events: &mut Vec<Event>) {
        let Hello {
            seat,
            engine,
            input_delay_ticks,
            entities,
            name,
            token,
        } = hello;
        if self.peers.contains_key(&seat) {
            self.supersede(seat, events);
        }
        // The seat's token is drawn at its first taking and stays the holder's; each taking
        // counts the epoch the peers tell the frames of the seat's holders apart by.
        let epoch = match self.held.get_mut(&seat) {
            Some(held) => {
                held.takings = held.takings.saturating_add(1);
                held.entities = entities.clone();
                held.recent.clear();
                held.newest.clear();
                held.final_tick = 0;
                held.takings
            }
            None => {
                let token = self.tokens.draw();
                self.held.insert(
                    seat,
                    Held {
                        token,
                        takings: 1,
                        said: 0,
                        last: None,
                        entities: entities.clone(),
                        recent: BTreeMap::new(),
                        final_tick: 0,
                        newest: Vec::new(),
                    },
                );
                1
            }
        };
        let token = self.held.get(&seat).map_or(token, |held| held.token);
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
        let snapshot_from = self.log_server();
        if joining && snapshot_from.is_none() {
            let reason =
                "no peer that holds the session's log is left, so a peer cannot join it late"
                    .to_string();
            self.refuse(pending, Some(seat), reason, events);
            return;
        }
        // A present peer runs, so a `Joined` said its epoch (the start's, or its late one's).
        let said_of = |seat: u8| self.held.get(&seat).map_or(1, |held| held.said.max(1));
        let others: Vec<Other> = self
            .peers
            .iter()
            .filter(|(_, peer)| !peer.joining)
            .map(|(seat, peer)| Other {
                seat: *seat,
                entities: peer.entities.clone(),
                epoch: said_of(*seat),
            })
            .collect();
        // The seats taken before and empty now whose epoch was said in a `Joined`: the
        // newcomer counts their holders as the survivors do. A seat never taken is 0 on all,
        // and so is one whose taker broke off before its first `Ready`: nobody heard of that
        // taker, and its takings are not the peers' to know.
        // The words of the empty seats go without their records (a welcome with two words of
        // twenty ticks was 18 KB, more than a frame carries): the records go as parts before
        // the welcome, and the newcomer puts them into the words it is welcomed with.
        let mut empty_parts: Vec<(u8, Vec<Vec<TickInputs>>)> = Vec::new();
        let empty: Vec<Empty> = self
            .held
            .iter()
            .filter(|(taken, held)| {
                !self.peers.contains_key(taken) && **taken != seat && held.said > 0
            })
            .map(|(taken, held)| {
                let (last, parts) = Self::word_in_parts(held.last.clone());
                empty_parts.push((*taken, parts));
                Empty {
                    seat: *taken,
                    epoch: held.said,
                    entities: held.entities.clone(),
                    last,
                }
            })
            .collect();
        let mut link = pending.link;
        let welcome = Message::Welcome {
            seat,
            peers: self.seats,
            input_delay_ticks,
            others,
            late: joining,
            token,
            epoch,
            empty,
            protocol: crate::PROTOCOL_VERSION,
        };
        // The parts first, on the connection the welcome goes on: they are of the welcome.
        // Written as every message is: a part that cannot be written refuses the connection.
        let parts_written = empty_parts.iter().try_for_each(|(taken, parts)| {
            parts.iter().try_for_each(|inputs| {
                Message::Records {
                    seat: *taken,
                    inputs: inputs.clone(),
                }
                .encode()
                .map(|frame| link.send(now, frame))
                .and_then(|sent| sent)
            })
        });
        let welcome_frame = match parts_written.and_then(|()| welcome.encode()) {
            Ok(frame) => frame,
            Err(error) => {
                self.stats.unsaid = self.stats.unsaid.saturating_add(1);
                let reason = format!("the relay could not write the welcome: {error}");
                let _ = link.send(
                    now,
                    Message::Refused {
                        reason: reason.clone(),
                    }
                    .encode()
                    .unwrap_or_default(),
                );
                link.close_saying(Some((1008, reason.clone())));
                self.stats.refused = self.stats.refused.saturating_add(1);
                self.refused.push((Some(seat), reason.clone()));
                events.push(Event::Refused {
                    seat: Some(seat),
                    reason,
                });
                return;
            }
        };
        if link.send(now, welcome_frame).is_err() {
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
                log_head: None,
                served_by: None,
                since_tick: now,
                bad_packets: 0,
                bad_in_a_row: 0,
            },
        );
        self.last_said.insert(seat, BTreeMap::new());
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
                let told = Message::Left {
                    seat: absent,
                    last: None,
                }
                .encode()
                .unwrap_or_default();
                self.send_to(seat, told);
            }
        }
        if joining && let Some(from) = snapshot_from {
            if let Some(peer) = self.peers.get_mut(&seat) {
                peer.served_by = Some(from);
            }
            self.stats.snapshots_asked = self.stats.snapshots_asked.saturating_add(1);
            self.say(from, &Message::Snapshot { seat }, events);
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

    /// Says a message to the peer `seat`: written as a frame, and refused, never sent
    /// empty, when it cannot be (too large for a frame, or not JSON). The peer's connection
    /// is ended with the reason, said and counted.
    fn say(&mut self, seat: u8, message: &Message, events: &mut Vec<Event>) {
        match message.encode() {
            Ok(frame) => self.send_to(seat, frame),
            Err(error) => {
                self.stats.unsaid = self.stats.unsaid.saturating_add(1);
                self.refuse_peer(
                    seat,
                    format!("the relay could not write a message for this peer: {error}"),
                    events,
                );
            }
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
                    Taken::Ok => {
                        if let Some(peer) = self.peers.get_mut(&seat) {
                            peer.bad_in_a_row = 0;
                        }
                    }
                    Taken::Bad => {
                        self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
                        let in_a_row = self.peers.get_mut(&seat).map_or(0, |peer| {
                            peer.bad_packets = peer.bad_packets.saturating_add(1);
                            peer.bad_in_a_row = peer.bad_in_a_row.saturating_add(1);
                            peer.bad_in_a_row
                        });
                        // A seated peer of which every frame is bad is ended with a reason,
                        // never left standing: nothing else tells two builds of other
                        // versions apart once both were seated (2026-12-30).
                        if in_a_row >= BAD_FRAMES_IN_A_ROW {
                            self.refuse_peer(seat, bad_frames(), events);
                            break;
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
                // Kept as what the seat said last to `to`: the seat's last word when it
                // leaves is the union of these, over the receivers.
                if let Some(said) = self.last_said.get_mut(&seat) {
                    match said.get(&to) {
                        Some(kept) if kept.frame > packet.frame => {}
                        _ => {
                            said.insert(to, packet.clone());
                        }
                    }
                }
                // The highest final tick the seat said, kept as a number of its own: the
                // newest packet to a receiver may be a cut one that vouches for less than
                // the one it replaced.
                if let Some(held) = self.held.get_mut(&seat) {
                    held.vouched_by(&packet);
                }
                // The records of the seat from the lowest head a joiner still needs, for
                // its last word, and the newest record of each of its characters for good.
                let from = self.recent_from(packet.final_tick);
                if let Some(held) = self.held.get_mut(&seat) {
                    for changes in &packet.inputs {
                        held.recent.insert(changes.tick, changes.records.clone());
                        for record in &changes.records {
                            match held
                                .newest
                                .iter_mut()
                                .find(|(_, kept)| kept.entity == record.entity)
                            {
                                Some((tick, kept)) if *tick >= changes.tick => {}
                                Some((tick, kept)) => {
                                    *tick = changes.tick;
                                    *kept = record.clone();
                                }
                                None => held.newest.push((changes.tick, record.clone())),
                            }
                        }
                    }
                    held.recent.retain(|tick, _| *tick >= from);
                    while held.recent.len() as u64 > RECENT_TICKS_MOST {
                        let oldest = held.recent.keys().next().copied();
                        match oldest {
                            Some(oldest) => {
                                held.recent.remove(&oldest);
                            }
                            None => break,
                        }
                    }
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
            Message::Log {
                seat: to,
                head,
                last,
                ..
            } => {
                // The records of a late join are the peers' own: forwarded as they are, at
                // once, for the WebSocket loses nothing. The head is the joiner's: from there
                // the records of every seat are kept for a last word while it joins.
                // The latest head a chunk named while the joiner is served: heads only rise,
                // so the joiner's last head is never below it, and the server's log holds
                // what lies under it. (A serving that begins again with another peer names a
                // head a few ticks lower: `RECENT_TICKS_IDLE` is taken off the head when the
                // seat's records are kept from it, which covers that.)
                if let Some(peer) = self.peers.get_mut(&to)
                    && peer.joining
                {
                    peer.log_head =
                        Some(peer.log_head.map_or(head.tick, |kept| kept.max(head.tick)));
                    // The last chunk went by: the serving is done, and a peer leaving after
                    // it does not start another.
                    if last {
                        peer.served_by = None;
                    }
                }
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
                // The seat's epoch is said to all now, so it is what its peers count.
                let said = self.held.get(&seat).map_or(1, |held| held.takings);
                if let Some(held) = self.held.get_mut(&seat) {
                    held.said = said;
                }
                let Ok(told) = Message::Joined {
                    seat,
                    entities,
                    tick,
                    epoch: said,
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

    /// The holder of `seat` said hello again while the relay still held the seat's
    /// connection: that one is ended with a sentence, the others are told the peer left with
    /// its last word (as for a connection that ended), and the frames on their way to the
    /// seat are dropped: the former holder's inbox is not the new holder's. The frames the
    /// former holder sent are left on their way, and the survivors refuse them: the word
    /// said it all.
    fn supersede(&mut self, seat: u8, events: &mut Vec<Event>) {
        let Some(mut peer) = self.peers.remove(&seat) else {
            return;
        };
        self.stats.superseded = self.stats.superseded.saturating_add(1);
        if let Some(loopback) = self.forward.get_mut(&seat) {
            loopback.clear();
        }
        let told = Message::Refused {
            reason: SUPERSEDED.to_string(),
        }
        .encode()
        .unwrap_or_default();
        let _ = peer.link.send(self.now, told);
        peer.link.close_saying(Some((1008, SUPERSEDED.to_string())));
        events.push(Event::Superseded { seat });
        if !peer.joining {
            self.tell_left(seat, events);
        }
        self.last_said.remove(&seat);
    }

    /// The seat's last word: its newest packet to each receiver, as one packet of its holder
    /// (what it said last), with the records of them all in the place of its own: the
    /// records a seat sends are the same to every receiver, only the acknowledged part
    /// differs, and where two say another record for one tick the later sampled one counts
    /// (`frame`), as a peer's `take_packet` does. The final tick is the highest the seat's
    /// packets said, never the newest packet's: a packet is cut by bytes for the receiver
    /// that acknowledged least, and vouches for less than the seat said to another in the
    /// same frame or in an older packet to the same one, which `last_said` keeps no more
    /// ([`Held::final_tick`]). `None` when the seat said nothing yet.
    fn last_word(&self, seat: u8) -> Option<PeerPacket> {
        let said = self.last_said.get(&seat)?;
        let mut newest: Option<&PeerPacket> = None;
        let mut records: BTreeMap<u64, (u64, Vec<EntityInput>)> = BTreeMap::new();
        for packet in said.values() {
            if newest.is_none_or(|kept| packet.frame >= kept.frame) {
                newest = Some(packet);
            }
            for changes in &packet.inputs {
                let keep = records
                    .get(&changes.tick)
                    .is_none_or(|(frame, _)| packet.frame >= *frame);
                if keep {
                    records.insert(changes.tick, (packet.frame, changes.records.clone()));
                }
            }
        }
        let mut last = newest?.clone();
        // Until 2026-12-29 the word said the final tick of the packet of the newest frame,
        // and of two of one frame the last the map gave: a word that said 60 let a survivor
        // that held the records of 61..=63 go at 61 while another, which lacked them, went
        // on on its prediction, and the two parted. The receiver lets go at the word's final
        // tick, and the records of every packet are in the word through the highest. The
        // number the relay kept is the highest of the holder of now; the packets kept say no
        // more (a former holder's packet under way is not this one's word).
        last.final_tick = self.held.get(&seat).map_or(0, |held| held.final_tick);
        // The records of the seat's last ticks that the packets under way do not carry (every
        // receiver acknowledged them) go with the word at their own ticks: a newcomer beside
        // the empty seat lets the character go on the newest, as a survivor does on what its
        // simulation stored, and one that joined while the seat was there steps the ticks
        // above its head on the others, as the survivors did.
        if let Some(held) = self.held.get(&seat) {
            for (tick, kept) in &held.recent {
                let entry = records.entry(*tick).or_insert((0, Vec::new()));
                for record in kept {
                    if !entry
                        .1
                        .iter()
                        .any(|carried| carried.entity == record.entity)
                    {
                        entry.1.push(record.clone());
                    }
                }
            }
            // The newest record of a character nothing carried (held longer than the window)
            // goes with the word at its own tick: the receiver lets the character go on it,
            // as a survivor does on what its simulation stored.
            for (tick, record) in &held.newest {
                let carried = records
                    .values()
                    .any(|(_, kept)| kept.iter().any(|carried| carried.entity == record.entity));
                if !carried {
                    records
                        .entry(*tick)
                        .or_insert((0, Vec::new()))
                        .1
                        .push(record.clone());
                }
            }
        }
        let mut inputs: Vec<TickInputs> = records
            .into_iter()
            .map(|(tick, (_, records))| TickInputs { tick, records })
            .collect();
        inputs.sort_by_key(|kept| kept.tick);
        last.inputs = inputs;
        last.confirmed = None;
        Some(last)
    }

    /// The lowest tick a late joiner still needs a seat's records from, counted in ticks of
    /// the simulation, never in the relay's clock (which counts its pumps since it began: a
    /// relay that waited in the lobby stands far above the session). A joiner whose log is
    /// being served: its head, as the chunks said it. A joiner welcomed before its first
    /// chunk came by, or nobody joining: the newest `final_tick` any seat said, less
    /// [`RECENT_TICKS_IDLE`]. Said of every seat's records alike, so that whichever leaves,
    /// its word has what the joiner needs.
    fn recent_from(&self, final_tick: u64) -> u64 {
        let joining = self
            .peers
            .values()
            .filter(|peer| peer.joining)
            .filter_map(|peer| peer.log_head)
            .min();
        let newest = self
            .last_said
            .values()
            .flat_map(|said| said.values())
            .map(|packet| packet.final_tick)
            .max()
            .unwrap_or(0)
            .max(final_tick);
        joining.unwrap_or(newest).saturating_sub(RECENT_TICKS_IDLE)
    }

    /// A word without its records, and its records in parts each at most
    /// [`PACKET_RECORDS_BYTES`]: the parts go before the word, and the receiver puts them
    /// back. A tick's records over the bound on their own are a part of their own (said by
    /// `say`, never dropped).
    fn word_in_parts(last: Option<PeerPacket>) -> (Option<PeerPacket>, Vec<Vec<TickInputs>>) {
        let Some(mut word) = last else {
            return (None, Vec::new());
        };
        let inputs = std::mem::take(&mut word.inputs);
        let mut parts: Vec<Vec<TickInputs>> = Vec::new();
        let mut part: Vec<TickInputs> = Vec::new();
        let mut bytes = 0_usize;
        for changes in inputs {
            let size = serde_json::to_vec(&changes).map_or(usize::MAX, |kept| kept.len());
            if !part.is_empty() && bytes.saturating_add(size) > PACKET_RECORDS_BYTES {
                parts.push(std::mem::take(&mut part));
                bytes = 0;
            }
            bytes = bytes.saturating_add(size);
            part.push(changes);
        }
        if !part.is_empty() {
            parts.push(part);
        }
        (Some(word), parts)
    }

    /// Tells every other peer that `seat` left (it did, or it was refused), with its last
    /// word (its records in parts before it), and says so.
    fn tell_left(&mut self, seat: u8, events: &mut Vec<Event>) {
        // A joiner still being served whose head lies below the oldest record kept of this
        // seat: the word has a gap above its head (the replay took longer than
        // `RECENT_TICKS_MOST`). Counted, and said in `net.state`.
        let joining_heads: Vec<u64> = self
            .peers
            .values()
            .filter(|peer| peer.joining)
            .filter_map(|peer| peer.log_head)
            .collect();
        if let Some(held) = self.held.get(&seat)
            && let Some(oldest) = held.recent.keys().next()
            && joining_heads.iter().any(|head| *head < *oldest)
        {
            self.stats.words_with_a_gap = self.stats.words_with_a_gap.saturating_add(1);
        }
        let last = self.last_word(seat);
        if let Some(held) = self.held.get_mut(&seat) {
            held.last = last.clone();
        }
        // The word's records go in parts before it, each at most a packet's worth of bytes:
        // a word of 128 ticks is some 57 KB against a frame's 16 (until 2026-12-29 the relay
        // sent the word as an empty frame, and every receiver waited for the seat for ever).
        let (last, parts) = Self::word_in_parts(last);
        let others: Vec<u8> = self.peers.keys().copied().collect();
        for other in &others {
            for inputs in &parts {
                self.say(
                    *other,
                    &Message::Records {
                        seat,
                        inputs: inputs.clone(),
                    },
                    events,
                );
            }
            self.say(
                *other,
                &Message::Left {
                    seat,
                    last: last.clone(),
                },
                events,
            );
        }
        events.push(Event::Left { seat });
        // A joiner whose server left loses the peer that served its records (until
        // 2026-12-29 it stood in `CatchingUp` for ever): another peer is asked, and the
        // joiner, told that that seat left, takes the new serving from the first tick. A
        // joiner whose server is still there is left alone: its chunks under way are its
        // serving, and a new one beside them would be "out of order".
        let to_ask: Vec<u8> = self
            .peers
            .iter()
            .filter(|(_, peer)| peer.joining && peer.served_by == Some(seat))
            .map(|(seat, _)| *seat)
            .collect();
        for joiner in to_ask {
            self.ask_for_records(joiner, events);
        }
    }

    /// The peer to ask for a late joiner's records: one from the start that is not joining,
    /// else any that is not joining; none when every peer is a joiner still catching up.
    fn log_server(&self) -> Option<u8> {
        self.peers
            .iter()
            .find(|(_, peer)| peer.original && !peer.joining)
            .or_else(|| {
                self.peers
                    .iter()
                    .find(|(_, peer)| !peer.original && !peer.joining)
            })
            .map(|(seat, _)| *seat)
    }

    /// Asks a peer for the records the joiner `seat` replays, and remembers which: asked
    /// again only when that one leaves. Nobody left to ask: the joiner's connection is
    /// refused with the hello's sentence, not left in silence.
    fn ask_for_records(&mut self, seat: u8, events: &mut Vec<Event>) {
        let Some(from) = self.log_server() else {
            // Nobody left to ask: refused with the hello's sentence, not left in silence.
            self.refuse_peer(
                seat,
                "no peer that holds the session's log is left, so a peer cannot join it late"
                    .to_string(),
                events,
            );
            return;
        };
        if let Some(peer) = self.peers.get_mut(&seat)
            && peer.joining
        {
            peer.served_by = Some(from);
        } else {
            return;
        }
        self.stats.snapshots_asked = self.stats.snapshots_asked.saturating_add(1);
        self.say(from, &Message::Snapshot { seat }, events);
        events.push(Event::Snapshot {
            from,
            for_seat: seat,
        });
    }

    /// The peer `seat`'s connection ended: the others are told.
    fn peer_left(&mut self, seat: u8, events: &mut Vec<Event>) {
        if let Some(mut peer) = self.peers.remove(&seat) {
            peer.link.close();
            if !peer.joining {
                self.tell_left(seat, events);
            }
        }
        self.last_said.remove(&seat);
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
            let told = Message::Left {
                seat: absent,
                last: None,
            }
            .encode()
            .unwrap_or_default();
            for seat in &seats {
                self.send_to(*seat, told.clone());
            }
        }
        for seat in &seats {
            let entities = self.peers.get(seat).and_then(|peer| peer.entities.clone());
            let said = self.held.get(seat).map_or(1, |held| held.takings);
            if let Some(held) = self.held.get_mut(seat) {
                held.said = said;
            }
            let told = Message::Joined {
                seat: *seat,
                entities,
                tick: 0,
                epoch: said,
            }
            .encode()
            .unwrap_or_default();
            for other in &seats {
                if other != seat {
                    self.send_to(*other, told.clone());
                }
            }
        }
        for seat in &seats {
            self.say(*seat, &Message::Start { tick: 0 }, events);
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
    use crate::PROTOCOL_VERSION;

    fn hello() -> Message {
        Message::Hello {
            engine: "gamecraft 0.1.0".into(),
            fingerprint: 42,
            seat: 1,
            peers: 2,
            input_delay_ticks: 2,
            entities: Some(vec![EntityId(3)]),
            name: "window".into(),
            token: 0,
            protocol: PROTOCOL_VERSION,
        }
    }

    /// A word of 128 full ticks (the most a packet carries) is more than a frame: its records
    /// go in parts before it, each a frame, and the word without them is a frame too. Until
    /// 2026-12-29 the relay wrote the word as an empty frame, and every receiver waited for
    /// the seat for ever.
    #[test]
    fn a_word_of_128_full_ticks_travels_in_parts_and_never_as_an_empty_frame() {
        let input = gamecraft_engine::rollback::EntityInput {
            entity: gamecraft_world::EntityId(7),
            input: gamecraft_sim::Input {
                forward: 0.5,
                right: 0.25,
                yaw_deg: 123.0,
                pitch_deg: -12.5,
                head_yaw_deg: 3.0,
                head_pitch_deg: 1.0,
                pace: 1.0,
                lean: 0.3,
                ..Default::default()
            },
            look_follows: false,
        };
        let word = PeerPacket {
            tick: 400,
            epoch: 1,
            final_tick: 400,
            frame: 1,
            clock: 1,
            seen: None,
            held: true,
            paced: false,
            waited: 0,
            ack: 395,
            confirmed: None,
            holders: 2,
            inputs: (273..=400)
                .map(|tick| TickInputs {
                    tick,
                    records: vec![input.clone()],
                })
                .collect(),
        };
        // The word as one message is over a frame: that is the fault the parts mend.
        assert!(
            Message::Left {
                seat: 1,
                last: Some(word.clone())
            }
            .encode()
            .is_err(),
            "the word as one frame is too large"
        );
        let (bare, parts) = Relay::word_in_parts(Some(word.clone()));
        let bare = bare.expect("a word stays a word");
        assert!(bare.inputs.is_empty(), "the word goes without its records");
        assert!(parts.len() >= 2, "in parts: {}", parts.len());
        let mut put_back: Vec<TickInputs> = Vec::new();
        for inputs in &parts {
            let frame = Message::Records {
                seat: 1,
                inputs: inputs.clone(),
            }
            .encode()
            .expect("each part is a frame");
            match Message::decode(&frame).expect("each part decodes") {
                Message::Records { inputs, .. } => put_back.extend(inputs),
                other => panic!("a part came back as {other:?}"),
            }
        }
        let frame = Message::Left {
            seat: 1,
            last: Some(bare),
        }
        .encode()
        .expect("the word without its records is a frame");
        let Message::Left {
            last: Some(mut back),
            ..
        } = Message::decode(&frame).expect("the word decodes")
        else {
            panic!("the word came back as something else");
        };
        put_back.sort_by_key(|kept| kept.tick);
        back.inputs = put_back;
        assert_eq!(back.inputs.len(), 128);
        assert_eq!(back.tick, word.tick);
        assert_eq!(back.final_tick, word.final_tick);
        assert_eq!(back.inputs.first().map(|kept| kept.tick), Some(273));
        assert_eq!(back.inputs.last().map(|kept| kept.tick), Some(400));
        // A word without records is one part less: the word alone.
        let (bare, parts) = Relay::word_in_parts(Some(PeerPacket {
            inputs: Vec::new(),
            ..word
        }));
        assert!(bare.is_some_and(|kept| kept.inputs.is_empty()));
        assert!(parts.is_empty());
        assert!(Relay::word_in_parts(None).0.is_none());
    }

    /// The word's final tick is the highest the seat's packets said. A packet is cut by
    /// bytes for the receiver that acknowledged least, and vouches for less than the seat
    /// said to another in the same frame, or than an older packet said to the same one,
    /// which `last_said` keeps no more. Until 2026-12-29 the word took the final tick of the
    /// packet of the newest frame, and of two of one frame the last the map gave (the one to
    /// the highest seat): a word that said 60 let a survivor that held 61..=63 go at 61 while
    /// another went on on the real records (the engine's *a word lets go on every survivor on
    /// one tick*). The relay keeps the highest as a number of the seat's own, and the word
    /// says it; the records come from the packets and from what the relay kept, so the word
    /// carries those of 61..=63, and the highest final tick says they are final.
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_word_says_the_highest_final_tick_the_seat_s_packets_said() {
        let world = World::new("relay-unit", 7);
        let cara = gamecraft_world::EntityId(9);
        let record = |tick| gamecraft_engine::rollback::EntityInput {
            entity: cara,
            input: gamecraft_sim::Input {
                forward: 0.5 + (tick % 7) as f64 / 10.0,
                ..Default::default()
            },
            look_follows: false,
        };
        let packet = |frame: u64, final_tick: u64, inputs: Vec<TickInputs>| PeerPacket {
            tick: 60,
            epoch: 1,
            final_tick,
            frame,
            clock: 60,
            seen: None,
            held: false,
            paced: false,
            waited: 0,
            ack: 60,
            confirmed: None,
            holders: 3,
            inputs,
        };
        let through = |from: u64, to: u64| {
            (from..=to)
                .map(|tick| TickInputs {
                    tick,
                    records: vec![record(tick)],
                })
                .collect()
        };
        // What the relay kept of seat 2: its highest final tick, and the records of its last
        // ticks that the packets under way do not carry.
        let kept =
            |final_tick: u64,
             recent: BTreeMap<u64, Vec<gamecraft_engine::rollback::EntityInput>>| {
                Held {
                    token: 1,
                    takings: 1,
                    said: 1,
                    last: None,
                    entities: None,
                    recent,
                    final_tick,
                    newest: Vec::new(),
                }
            };
        let recent = |from: u64, to: u64| {
            (from..=to)
                .map(|tick| (tick, vec![record(tick)]))
                .collect::<BTreeMap<_, _>>()
        };
        // One frame: the whole packet to seat 1, the cut one to seat 2.
        let mut relay = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        relay.last_said.insert(
            2,
            BTreeMap::from([
                (1, packet(60, 63, through(61, 63))),
                (2, packet(60, 60, Vec::new())),
            ]),
        );
        relay.held.insert(2, kept(63, recent(47, 63)));
        let word = relay.last_word(2).expect("the seat said something");
        assert_eq!(word.final_tick, 63, "the highest final tick of the frame");
        assert_eq!(word.inputs.last().map(|kept| kept.tick), Some(63));
        // The other way round: the whole packet to the highest seat.
        let mut relay = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        relay.last_said.insert(
            2,
            BTreeMap::from([
                (1, packet(60, 60, Vec::new())),
                (2, packet(60, 63, through(61, 63))),
            ]),
        );
        relay.held.insert(2, kept(63, recent(47, 63)));
        let word = relay.last_word(2).expect("the seat said something");
        assert_eq!(word.final_tick, 63);
        // A packet of an older frame said the highest: the head is the newest packet's,
        // the final tick and the records are the seat's.
        let mut relay = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        relay.last_said.insert(
            2,
            BTreeMap::from([
                (1, packet(59, 63, through(61, 63))),
                (2, packet(60, 62, through(61, 62))),
            ]),
        );
        relay.held.insert(2, kept(63, recent(47, 63)));
        let word = relay.last_word(2).expect("the seat said something");
        assert_eq!(word.frame, 60);
        assert_eq!(word.final_tick, 63);
        assert_eq!(word.inputs.last().map(|kept| kept.tick), Some(63));
        // To one receiver: an older packet vouched 63, the newer one, cut, 62. `last_said`
        // keeps the newer; the relay's number says 63, and the word carries 63 from what the
        // relay kept. Until 2026-12-29 the word said 62, and the character let go at 63 on
        // every survivor: a tick before the one after the seat's last record.
        let mut relay = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        relay
            .last_said
            .insert(2, BTreeMap::from([(1, packet(60, 62, through(61, 62)))]));
        relay.held.insert(2, kept(63, recent(61, 63)));
        let word = relay.last_word(2).expect("the seat said something");
        assert_eq!(word.frame, 60);
        assert_eq!(word.final_tick, 63, "the older packet's final tick stands");
        assert_eq!(word.inputs.last().map(|kept| kept.tick), Some(63));
    }

    /// The seat's highest final tick is raised by every packet of the holder of now, never
    /// lowered by a newer cut one, and not by a former holder's packet under way; a seat
    /// given again starts over (`Relay::seat` clears it beside `recent`).
    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn the_seat_s_highest_final_tick_is_raised_by_every_packet_of_its_holder_and_by_no_former_holder_s()
     {
        let packet = |epoch: u64, final_tick: u64| PeerPacket {
            tick: 60,
            epoch,
            final_tick,
            frame: 60,
            clock: 60,
            seen: None,
            held: false,
            paced: false,
            waited: 0,
            ack: 60,
            confirmed: None,
            holders: 3,
            inputs: Vec::new(),
        };
        let mut held = Held {
            token: 1,
            takings: 2,
            said: 1,
            last: None,
            entities: None,
            recent: BTreeMap::new(),
            final_tick: 0,
            newest: Vec::new(),
        };
        assert_eq!(held.final_tick, 0, "nothing said yet");
        held.vouched_by(&packet(2, 63));
        assert_eq!(held.final_tick, 63, "the holder's packet");
        held.vouched_by(&packet(2, 62));
        assert_eq!(held.final_tick, 63, "a newer cut packet lowers nothing");
        held.vouched_by(&packet(1, 70));
        assert_eq!(
            held.final_tick, 63,
            "a former holder's packet is not this one's word"
        );
        held.vouched_by(&packet(2, 64));
        assert_eq!(held.final_tick, 64, "raised again");
        held.vouched_by(&packet(2, 0));
        assert_eq!(held.final_tick, 64);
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
                protocol: PROTOCOL_VERSION,
            },
            Message::Welcome {
                seat: 1,
                peers: 2,
                input_delay_ticks: 2,
                others: vec![Other {
                    seat: 0,
                    entities: None,
                    epoch: 1,
                }],
                empty: vec![],
                protocol: PROTOCOL_VERSION,
                late: false,
                token: 7,
                epoch: 1,
            },
            Message::Refused {
                reason: "the world differs".into(),
            },
            Message::Start { tick: 0 },
            Message::Joined {
                seat: 2,
                entities: Some(vec![EntityId(9)]),
                tick: 120,
                epoch: 2,
            },
            Message::Left {
                seat: 1,
                last: None,
            },
            Message::To {
                seat: 0,
                packet: PeerPacket {
                    tick: 3,
                    epoch: 1,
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
                    holders: 2,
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
                PROTOCOL_VERSION,
                "gamecraft 0.1.0",
                "stranger",
                0,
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
            .check_hello(
                1,
                3,
                2,
                fingerprint,
                PROTOCOL_VERSION,
                "gamecraft 0.1.0",
                "ana",
                0,
            )
            .expect("the world's peer");
    }

    /// Two relays give other tokens, and a relay's second seat's token does not follow from
    /// its first by the engine's generator: a token is a draw from the system's randomness,
    /// not a number of a seeded source (2026-12-28: until then every relay drew the same
    /// first token, and the second followed from the first).
    #[test]
    fn two_relays_give_other_tokens_and_a_second_seat_s_follows_from_no_first() {
        let world = World::new("relay-unit", 7);
        let mut one = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        let mut two = Relay::bind("127.0.0.1:0", 3, &world).expect("another relay");
        let first = one.tokens.draw();
        let second = one.tokens.draw();
        let other = two.tokens.draw();
        assert_ne!(first, 0);
        assert_ne!(first, second, "a relay's two seats");
        assert_ne!(first, other, "two relays' first seats");
        assert_ne!(second, other);
        let mut rng = gamecraft_math::Rng::new(1);
        let mut follows = false;
        for _ in 0..1_000 {
            if rng.next_u64() | 1 == second {
                follows = true;
            }
        }
        assert!(!follows, "the second seat's token is the generator's");
        // A host that gives a source gets its tokens; the seeded one is for tests only.
        let mut given = Relay::bind("127.0.0.1:0", 3, &world).expect("a relay");
        given.with_tokens(crate::token::seeded_tokens_for_tests(5));
        let mut expected = gamecraft_math::Rng::new(5);
        assert_eq!(given.tokens.draw(), expected.next_u64() | 1);
    }

    /// A seat is its holder's: the token of its welcome, and only that, seats a peer on it
    /// again once it left; the token goes in no sentence. The token is drawn when the seat is
    /// taken (`seat`, over a socket: `tests/relay.rs`, *a player who left comes back on its
    /// seat with its token*); here `held` is what a first taking left.
    #[test]
    fn a_seat_that_was_taken_is_its_holder_s_by_the_token_of_its_welcome() {
        let world = World::new("relay-unit", 7);
        let fingerprint = crate::fingerprint(&world);
        let mut relay = Relay::bind("127.0.0.1:0", 2, &world).expect("a relay");
        relay.seed(9);
        // The first taking: `check_hello` lets a hello without a token through.
        relay
            .check_hello(
                1,
                2,
                2,
                fingerprint,
                PROTOCOL_VERSION,
                "gamecraft 0.1.0",
                "ben",
                0,
            )
            .expect("the first taking needs no token");
        let token = relay.tokens.draw();
        relay.held.insert(
            1,
            Held {
                token,
                takings: 1,
                said: 0,
                last: None,
                entities: None,
                recent: BTreeMap::new(),
                final_tick: 0,
                newest: Vec::new(),
            },
        );
        assert_ne!(token, 0);
        assert!(!relay.state_json().to_string().contains(&token.to_string()));
        // The seat left (its holder's connection is gone: `peers` holds it no more; a seat
        // the relay still holds is `tests/relay.rs`' *taken again by its holder*): without
        // the token, or with another, it is another player's.
        for wrong in [0, token.wrapping_add(2)] {
            let why = relay
                .check_hello(
                    1,
                    2,
                    2,
                    fingerprint,
                    PROTOCOL_VERSION,
                    "gamecraft 0.1.0",
                    "x",
                    wrong,
                )
                .expect_err("not the holder");
            assert!(
                why.contains("another player's") && why.contains("token"),
                "{why}"
            );
            assert!(!why.contains(&token.to_string()), "{why}");
        }
        relay
            .check_hello(
                1,
                2,
                2,
                fingerprint,
                PROTOCOL_VERSION,
                "gamecraft 0.1.0",
                "ben",
                token,
            )
            .expect("the holder comes back on the seat it left");
    }

    /// Another version, or none, is refused before anything else is looked at: even a hello
    /// of another world and a taken seat says the version first (two builds that differ
    /// there differ in whatever else). The card and the welcome say the relay's version, and
    /// so does its `net.state`.
    #[test]
    fn another_protocol_version_is_refused_first_of_all_and_the_card_and_welcome_say_ours() {
        let world = World::new("relay-unit", 7);
        let fingerprint = crate::fingerprint(&world);
        let relay = Relay::bind("127.0.0.1:0", 2, &world).expect("a relay");
        for other in [0u8, PROTOCOL_VERSION.wrapping_add(1), u8::MAX] {
            let why = relay
                .check_hello(9, 7, 99, fingerprint ^ 1, other, "another build", " ", 5)
                .expect_err("another version");
            assert_eq!(
                why,
                version_differs(PROTOCOL_VERSION, other, "the peer"),
                "{other}"
            );
        }
        relay
            .check_hello(
                1,
                2,
                2,
                fingerprint,
                PROTOCOL_VERSION,
                "gamecraft 0.1.0",
                "ana",
                0,
            )
            .expect("this build's version");
        match relay.card() {
            Message::Relay { protocol, .. } => assert_eq!(protocol, PROTOCOL_VERSION),
            other => panic!("the card: {other:?}"),
        }
        assert_eq!(relay.state_json()["protocol"], PROTOCOL_VERSION);
        let welcome = Message::Welcome {
            seat: 1,
            peers: 2,
            input_delay_ticks: 2,
            others: Vec::new(),
            late: false,
            token: 7,
            epoch: 1,
            empty: Vec::new(),
            protocol: PROTOCOL_VERSION,
        };
        assert_eq!(
            serde_json::to_value(&welcome).expect("JSON")["protocol"],
            PROTOCOL_VERSION
        );
    }

    /// The messages of a build before the field (`.52` and before), as it wrote them: this
    /// build reads them, and the version reads as none (0), so a peer of one is refused and
    /// a peer of a relay of one ends. And the other way round, what an old build makes of a
    /// new card, welcome and hello: a relay message never carried a field it does not know
    /// (`deny_unknown_fields`, as ever), so it refuses the frame as no message, counted, and
    /// never panics: an old page says its hello without reading the card and is refused by
    /// the relay with the version's sentence, and an old native window, which waits for the
    /// card to say hello, ends at `HELLO_WAIT_TICKS` with the sentence that names the relay
    /// and asks whether it is one.
    #[test]
    fn the_messages_of_an_older_build_are_read_with_no_version_and_it_refuses_ours_as_no_message() {
        #[derive(Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
        #[allow(dead_code)]
        enum Old {
            Relay {
                seats: u8,
                input_delay_ticks: u8,
                fingerprint: Option<u64>,
                engine: Option<String>,
                started: bool,
            },
            Hello {
                engine: String,
                fingerprint: u64,
                seat: u8,
                peers: u8,
                input_delay_ticks: u8,
                entities: Option<Vec<EntityId>>,
                name: String,
                #[serde(default)]
                token: u64,
            },
            Welcome {
                seat: u8,
                peers: u8,
                input_delay_ticks: u8,
                others: Vec<Other>,
                late: bool,
                #[serde(default)]
                token: u64,
                #[serde(default = "first_holder")]
                epoch: u64,
                #[serde(default)]
                empty: Vec<Empty>,
            },
        }
        let version = format!("\"protocol\":{PROTOCOL_VERSION}");
        // This build's texts, as its `encode` writes them (asserted below).
        let ours = [
            format!(
                "{{\"type\":\"relay\",\"seats\":2,\"input_delay_ticks\":2,\"fingerprint\":42,\
                 \"engine\":null,\"started\":false,{version}}}"
            ),
            format!(
                "{{\"type\":\"hello\",\"engine\":\"gamecraft 0.1.0\",\"fingerprint\":42,\
                 \"seat\":1,\"peers\":2,\"input_delay_ticks\":2,\"entities\":null,\
                 \"name\":\"window\",\"token\":0,{version}}}"
            ),
            format!(
                "{{\"type\":\"welcome\",\"seat\":1,\"peers\":2,\"input_delay_ticks\":2,\
                 \"others\":[],\"late\":false,\"token\":7,\"epoch\":1,\"empty\":[],{version}}}"
            ),
        ];
        // The same without the field: what a build before it wrote.
        let theirs = ours
            .iter()
            .map(|text| text.replace(&format!(",{version}"), ""))
            .collect::<Vec<_>>();
        for (text, old) in ours.iter().zip(&theirs) {
            let read = Message::decode(text.as_bytes()).expect("this build reads its own");
            assert_eq!(
                String::from_utf8(read.encode().expect("written")).expect("text"),
                *text,
                "the stored text is what this build writes"
            );
            let version_of = |message: &Message| match message {
                Message::Relay { protocol, .. }
                | Message::Hello { protocol, .. }
                | Message::Welcome { protocol, .. } => *protocol,
                other => panic!("a card, a hello or a welcome: {other:?}"),
            };
            assert_eq!(version_of(&read), PROTOCOL_VERSION, "{text}");
            // The old build's text: read as one of none.
            let read = Message::decode(old.as_bytes()).expect("an older build's text is read");
            assert_eq!(version_of(&read), 0, "{old}");
            assert!(
                serde_json::from_str::<Old>(old).is_ok(),
                "the old build reads its own: {old}"
            );
            // What the old build makes of this one's text: no message, never a panic.
            let refused = match serde_json::from_str::<Old>(text) {
                Ok(_) => panic!("an old build read this build's text: {text}"),
                Err(e) => e,
            };
            assert!(
                refused.to_string().contains("unknown field `protocol`"),
                "{text}: {refused}"
            );
        }
    }
}
