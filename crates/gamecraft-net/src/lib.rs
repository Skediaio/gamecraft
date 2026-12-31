//! Many players in one GameCraft world: the replication core (`docs/design/networking.md`).
//!
//! One authoritative server simulates the world. For each client it picks the entities that
//! are *relevant* (near what the client plays or watches) and sends their quantised state as
//! acknowledged differences, most urgent first, within a byte budget per packet. This crate is
//! that mechanism and nothing else yet:
//!
//! - [`replica`]: the state of one moving entity as integers ([`Replica`]), its difference
//!   from another ([`Delta`]), and [`capture`], which reads the replicas off a running
//!   simulation;
//! - [`packet`]: the two packets of the protocol, of version [`PROTOCOL_VERSION`] (6 since
//!   2026-12-31, for bursts, which a build of 5 would not simulate; 5 since
//!   2026-12-29: a character's record may carry `grab`, the press that takes hold of a body
//!   that is down or lets go of it; 4 since 2026-12-29: a peer's packet says under which
//!   holders of seats its told hash was confirmed, and the welcome of a newcomer carries an
//!   empty seat's last word and characters; 3 since 2026-12-29: a peer's packet says under
//!   which holders of seats its told hashes stand; 2 since 2026-12-27), [`StatePacket`] from
//!   the server and [`InputPacket`] from a client;
//! - [`fall`]: what a server says of the fall of a character's body
//!   (`docs/design/death.md`, *In a shared game*): the frame of the box travels in the replica
//!   while the body moves ([`replica::FLAG_LYING`]), and the fall and the pose it rests in
//!   travel reliably, once each ([`FallWord`], [`message::Message::Falls`]). A client's
//!   simulation makes no fall of its own: it holds the server's
//!   (`gamecraft_sim::Sim::set_falls_given`).
//! - [`server`]: [`Server`], which decides per client what is relevant, what goes first and
//!   what it is a difference from, and moves its baselines by the client's acknowledgements;
//! - [`client`]: [`Client`], which holds the replicas it was sent, each with the tick it is of;
//! - [`link`]: the [`Link`] a packet travels over, and the [`Loopback`] whose latency, jitter,
//!   loss and duplication are data;
//! - [`session`]: the session over that core (step 2): [`NetServer`] with its seats, the
//!   handshake ([`control`]), the reliable channel ([`reliable`]) and its messages
//!   ([`message`]: requests, replies, the edits of the document, the records of moving
//!   entities, the notices of messages shown to the players and a seat's role), and the
//!   inputs buffered by tick ([`input`]: the binary input record); and [`NetClient`], which
//!   says hello, keeps its document, shows the messages the server shows and sends its
//!   inputs with the ones not yet acknowledged;
//! - [`predict`]: the client's prediction of what it plays (step 4): its own session stepped
//!   on its own input at once, a ring of copies, and the server's exact state compared and,
//!   when it differs, written and stepped again from ([`Predictor`]).
//! - [`rollback`]: the second mode for a small session (`docs/design/rollback.md`): peers
//!   that exchange input records only over [`Link`]s, predict a missing record and step again
//!   from a snapshot when it differs ([`Peer`], the engine doing the rest).
//! - [`ws`]: WebSocket framing (step 5), pure: the handshake and the frames a host's socket
//!   carries the packets in.
//! - [`plan`]: a seat's plan (step 10): what an agent playing over the network does, as data
//!   (walk to, take, put down, wait until near, send a command), carried out against what its
//!   client shows.
//! - [`rights`]: the server's check of a seat's command against its right (step 6), and
//!   [`knowledge`]: what a player seat holds of the entities that move, and how its readings
//!   are refused and cut down to it, by the shape of their JSON (so a reading is filtered the
//!   day it exists).
//! - [`view`]: what a client shows (step 3): the [`Timeline`] of the states it received and
//!   the others' poses at the render tick, interpolated, so that [`NetClient::shown_world`] is
//!   a world an engine session reads (`entity.get`) and a renderer draws.
//!
//! - [`identity`]: the engine's name a hello states, a world's fingerprint and a server's
//!   address (`ws://HOST:PORT/`), read the same by the command line, the window and the page.
//! - [`patience`]: how long a client waits for the answer to its hello and for the first
//!   state of the world ([`Patience`]), counted in the ticks its host steps it, and the
//!   sentence it ends with at its limit ([`ClientState::TimedOut`]).
//! - [`echo`]: the round trip of a link, measured with echo packets (`rtt_ms`).
//! - [`socket`] and [`serve`] (native only): WebSocket over TCP behind the [`Link`], and a
//!   server bound on a socket that its host pumps around each tick ([`Serving`]), which
//!   `gamecraft-cli serve --net`, the window's `net.host` and the MCP server share. A
//!   browser's WebSocket is the page's own, behind the same trait.
//! - [`relay`]: the server process in a relay role for a session of peers
//!   (`docs/design/rollback.md`, *The relay*): the handshake that refuses another protocol
//!   version, world, build, delay or seat with a sentence, the start at an agreed tick, the
//!   forwarding of the
//!   peers' packets, and the records a late joiner replays ([`Relay`], native only: it
//!   listens on a socket); its [`relay::Message`]s are every target's, and
//!   [`rollback::PeerSession`] is a peer's end of it over any [`Transport`] (a socket, the
//!   page's WebSocket), which a window or a command line pumps around each tick as a server
//!   pumps [`Serving`].
//! - [`transport`]: [`Transport`], a [`Link`] a host can also ask why it ended and close: a
//!   socket is one, and the window's page is one for the browser's WebSocket.
//! - [`script`]: a peer's [`Script`], the records of its characters by tick, as data (the
//!   command line's `--script`, the page's `?script=`).
//!
//! There is no clock and no thread in the protocol: time is the tick a caller hands in, and a
//! whole server with its clients is a pure function of its seeds, which is what its tests pin.
//!
//! **What the protocol promises.** Every packet may be lost, repeated or overtaken. A replica
//! a client holds is, bit for bit, the server's replica of the tick it is labelled with; an
//! entity that is not relevant to a client is never sent to it; and once the world stops
//! changing every client comes to hold exactly its relevant entities in their final state.
//!
//! **Never crash.** Every packet is hostile input: [`Server::receive`] and
//! [`Client::receive`] return a [`NetError`] for any bytes whatever.

pub mod client;
pub mod control;
pub mod echo;
mod error;
pub mod fall;
pub mod grid;
pub mod identity;
pub mod input;
pub mod interest;
pub mod knowledge;
pub mod lagcomp;
pub mod link;
pub mod message;
pub mod packet;
pub mod patience;
pub mod plan;
pub mod predict;
pub mod relay;
pub mod reliable;
pub mod replica;
pub mod resident;
pub mod rights;
pub mod rollback;
pub mod script;
pub mod server;
pub mod session;
pub mod token;
pub mod transport;
pub mod view;
pub mod wire;
pub mod ws;

// Sockets and the server over them: a browser's WebSocket is the page's own (the window's
// `?net=`), behind the same `Link`, so these two are native only.
#[cfg(not(target_arch = "wasm32"))]
pub mod serve;
#[cfg(not(target_arch = "wasm32"))]
pub mod socket;

pub use client::{Client, ClientStats, Held};
pub use control::{Check, Clock, Hello, NetEvent, Refusal, Role, SessionPacket, Welcome};
pub use echo::{ECHO_EVERY_TICKS, Echo};
pub use error::NetError;
pub use fall::{FallWord, RestPose};
pub use identity::{Address, engine, fingerprint, parse_url, target};
pub use interest::{CHECK_MISSES_TO_REPAIR, interest_hash};
pub use knowledge::{Knowledge, KnowledgeIndex};
pub use link::{Counters, Duplex, Link, LinkStats, Loopback, Profile};
pub use message::{DocEdit, Message, Notice, ResidentCells, ScenarioState, SeatChange, SoilEdit};
pub use packet::{InputPacket, Record, RecordBody, StatePacket};
pub use patience::{
    FIRST_STATE_PATIENCE_TICKS, HELLO_PATIENCE_TICKS, MAX_PATIENCE_TICKS, Patience,
};
pub use plan::Plan;
pub use predict::{Exact, MAX_CATCH_UP_TICKS, PredictStats, Predictor, exact_states};
#[cfg(not(target_arch = "wasm32"))]
pub use relay::{Event as RelayEvent, Relay, RelayStats};
pub use relay::{HELLO_WAIT_TICKS, Message as RelayMessage, START_WAIT_TICKS};
pub use replica::{Delta, Kind, Replica, capture};
pub use resident::{Standing, check_agreement, standing_cell};
pub use rollback::{Peer, PeerEvent, PeerSession, decode, encode};
pub use script::Script;
#[cfg(not(target_arch = "wasm32"))]
pub use serve::{EPOCH_TICKS, Epoch, Serving};
pub use server::{ClientId, Input, PeerStats, Server, ServerConfig, Work};
pub use session::{
    AbsentRule, ClientState, Event, NetClient, NetClientStats, NetServer, SeatState, SeatStats,
    SessionConfig, SessionStats, audible_reach_m, counted, total_journal,
};
#[cfg(not(target_arch = "wasm32"))]
pub use socket::{Ending, Listener, SocketLink};
pub use transport::Transport;
pub use view::{Around, INTERP_TICKS, Pose, Timeline};

/// The version of the protocol this build speaks: the first byte of every packet. 6 since
/// 2026-12-31, though no packet's bytes changed: a world may hold what goes off (the `fuze` of
/// an item, the `burst` of a round, `burst.set_off`; `docs/design/burst.md`). In a session of
/// peers every window simulates for itself, and a build of version 5 has none of it: it reads
/// every message, refuses such a world at best, and parts from the others at the first burst at
/// worst. So the two may not play together. 5 since
/// 2026-12-29: a character's record carries `grab` (`input::KEYS`, 43 fields), the press
/// that takes hold of a body that is down or lets go of it (`docs/design/physics.md`,
/// *Dragging a body*), written only while it is on; a build of version 4 knows 42 fields
/// and refuses a record with that byte as malformed, so two such builds may not play
/// together: a record without it is read by both. 4 since 2026-12-29: a peer's packet says
/// under how many holders of seats its told hash was
/// confirmed (`PeerPacket::holders`), a newcomer's welcome carries an empty seat's last
/// word and characters (`relay::Empty`), a seat's last word carries the records of its
/// last ticks from the lowest head a joiner still needs; a build of version 3 would
/// compare a word confirmed before a newcomer came, let an empty seat's character walk
/// on, and step a tick above its head without a gone seat's record. 3 since
/// 2026-12-29: a peer's packet says under how many holders of seats its told hashes stand
/// (`PeerPacket::holders`), and a build that does not read it compares hashes told under
/// holders that were given again.
pub const PROTOCOL_VERSION: u8 = 6;

/// The most bytes a packet may have. A longer one is refused before it is read.
pub const MAX_PACKET_BYTES: usize = 16 * 1024;

/// The most bytes of one input record.
pub const MAX_INPUT_BYTES: usize = 256;

/// The most inputs in one input packet: the newest and the ones before it that the server has
/// not yet acknowledged. At sixty ticks a second, a quarter of a second of loss.
pub const MAX_INPUTS_PER_PACKET: usize = 16;

/// The most records, and the most leaves, in one state packet.
pub const MAX_RECORDS_PER_PACKET: usize = 4096;

/// How many packets before the newest an acknowledgement covers: the bits of its mask.
pub const ACK_WINDOW: u64 = 64;

/// The oldest baseline the server writes a difference from, in packets: an older one is
/// forgotten and the entity is sent whole.
pub const BASELINE_MAX_AGE: u64 = 128;

/// How many packets back a client keeps the states it received, so that every baseline the
/// server may still use is there: a baseline is at most [`BASELINE_MAX_AGE`] older than the
/// packet that uses it, and that packet at most [`ACK_WINDOW`] older than the newest.
pub const HISTORY_KEEP: u64 = BASELINE_MAX_AGE + ACK_WINDOW + 1;

/// How many sent packets the server remembers per client while it waits for their
/// acknowledgement; an older one counts as lost.
pub const SENT_WINDOW: usize = 256;

/// After how many packets a state that was sent and not yet acknowledged is sent again while
/// the entity has not changed. Below it the acknowledgement is probably still on its way.
pub const RESEND_AFTER_PACKETS: u64 = 4;

/// The most view points a client has besides its own entities.
pub const MAX_VIEW_POINTS: usize = 8;

/// The most clients of one server.
pub const MAX_CLIENTS: usize = 1024;
