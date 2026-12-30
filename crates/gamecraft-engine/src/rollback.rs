//! Rollback for a small session of peers (`docs/design/rollback.md`).
//!
//! Two to four peers, each a whole [`Session`] of the same world, exchange input records only.
//! Each tick a peer sends the others the records of the characters it plays for the ticks they
//! have not acknowledged; a record it has not received for a tick it must step is predicted as
//! the tick before (nothing is written: the simulation keeps its record); when the real record
//! arrives and differs, the snapshot before that tick is put back and the ticks since are
//! stepped again. A peer that is behind the present of the others gives no input while it
//! catches up, and for those ticks it gives the record with the controls let go, an empty
//! record that is a real one ([`Rollback::give_empty`]): nothing stays predicted for good. The
//! state hash of a tick every peer's input is known for (a *confirmed* tick) travels with every
//! packet and is compared, so a peer that parted from the others is found at the first confirmed
//! tick after it. A peer that stands more than the session's pace ([`RollbackSettings::pace_ticks`])
//! ahead of another steps nothing and waits ([`Rollback::pacing_for`]), so every peer plays at
//! the pace of the slowest. A record is what the host gave, not a copy of the simulation's state:
//! it is kept as the simulation stores it, so one given again while it is held is no change,
//! and the look the host does not give, for a character that keeps no record, is the
//! character's facing when the tick steps, taken alike on every peer ([`EntityInput::look_follows`]).
//!
//! A [`Rollback`] is the state of one peer, beside the session's simulation: the ring of
//! snapshots (the simulation whole after each tick, as `sim.undo` keeps a turn), the records
//! by tick, what it knows of the other peers, and what it counted. The frame itself
//! ([`frame`]) is the session's: `sim.step {ticks: 1}` runs it while a session is open, and
//! `sim.input` keeps its record with the peer for the tick it is for ([`Rollback::queue_input`]).

use std::collections::{BTreeMap, VecDeque};

use gamecraft_sim::{Input, Sim};
use gamecraft_world::{EntityId, World};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::CommandError;
use crate::session::Session;
use crate::triggers;

/// The fewest peers of a session.
pub const MIN_PEERS: usize = 2;
/// The most peers of a session (GGPO's `GGPO_MAX_PLAYERS`): every peer sends every other, so
/// the links grow with the square of it, and every peer simulates the whole world.
pub const MAX_PEERS: usize = 4;

/// The ticks a peer's own input is delayed by default (GGPO's frame delay): an input sampled
/// at tick *t* is for tick *t + 1 + INPUT_DELAY_TICKS*, which gives it two ticks to reach the
/// others before its tick on a short link.
pub const INPUT_DELAY_TICKS: u8 = 2;
/// The most a session may delay its input.
pub const MAX_INPUT_DELAY_TICKS: u8 = 8;

/// The most ticks a late input may be behind the tick a peer is at (GGPO's
/// `MAX_PREDICTION_FRAMES`): the depth of a rollback, and how far a peer runs ahead of
/// another's known inputs before it waits (the prediction barrier). 8 is 133 ms at sixty
/// ticks a second.
pub const ROLLBACK_WINDOW_TICKS: u64 = 8;

/// The most ticks one frame steps again: one rollback a frame, of at most the window.
pub const RESIM_BUDGET_TICKS: u64 = ROLLBACK_WINDOW_TICKS;

/// The snapshots a peer keeps: the simulation after each of its last ticks, the tick it is
/// at included. A rollback to tick *u* needs the snapshot of *u − 1*, and *u* is at most the
/// window behind, so the window and two are enough (GGPO keeps `MAX_PREDICTION_FRAMES + 2`).
pub const RING_TICKS: usize = ROLLBACK_WINDOW_TICKS as usize + 2;

/// How many ticks a peer keeps the hashes of the ticks it hashed, for a peer's hash that
/// comes a round trip late: a second.
pub const HASH_KEEP_TICKS: u64 = 60;

/// The most ticks of input one packet carries (GGPO's input queue): a peer that has not
/// acknowledged for longer is beyond the barrier anyway.
pub const MAX_INPUT_TICKS_PER_PACKET: u64 = 128;

/// The most bytes of records one packet carries: a relay message is a `PeerPacket` in a
/// frame of at most 16 KiB ([`crate::net`]'s cap), and the packet's own fields and the relay's
/// envelope take the rest. A peer puts records in oldest first until this is full; what does
/// not fit goes in the next packet, and the packet's `final_tick` says what it really carries.
pub const PACKET_RECORDS_BYTES: usize = 12 * 1024;

/// How many ticks a peer on `tick` may catch up this frame beyond the frame's own tick: what
/// is `due`, and never more than the barrier leaves room for. The lowest final tick of the
/// other seats plus the window is the last tick the peer may step; the frame's own tick
/// steps `tick + 1`, so the room for more is that less `tick + 1`. The barrier is asked of
/// the first tick of a frame only, and a catch-up frame steps up to
/// [`CATCH_UP_TICKS_PER_FRAME`] ticks: until 2026-12-29 it could step a peer over its
/// barrier (a joiner on 36 with a final tick of 29 was allowed more, stood on 38 and 39,
/// on records it did not have, and parted at 38).
pub(crate) fn catch_up_within(lowest_final: u64, window: u64, tick: u64, due: u64) -> u64 {
    let room = lowest_final
        .saturating_add(window)
        .saturating_sub(tick.saturating_add(1));
    due.min(room)
}

/// How many ticks of its own records a peer keeps for a peer that acknowledged none of
/// them, at most: twenty seconds, far past what the barrier lets a peer run ahead of
/// another whose packets come; a peer whose acknowledgements alone are lost is not kept
/// for ever.
pub const KEEP_UNACKED_TICKS: u64 = 1200;

/// How many ticks of its own records a peer keeps whatever its peers acknowledged. Until
/// 2026-12-29 it was 120, two seconds: enough for a joiner's first packets after its
/// replay, not for the replay itself, which is one blocking call over every tick and takes
/// time while the others step on and forget (a join after 1500 ticks found the records of
/// the ticks above its head gone, and stood still). Now one bound, [`KEEP_UNACKED_TICKS`]:
/// what is sent still begins at the acknowledgement, and about half a megabyte is kept at
/// the worst.
pub const KEEP_OWN_TICKS: u64 = KEEP_UNACKED_TICKS;

/// The ticks a peer keeps the records of its confirmed ticks for, for a peer that joins
/// late: ten minutes at sixty ticks a second. Past it the records are not kept and a late
/// join is refused, naming the tick.
pub const MAX_LATE_JOIN_TICKS: u64 = 36_000;

/// How far behind the newest tick a peer's packet told of a peer plays from: one that is
/// further behind (it joined late, or its window was closed for a moment) steps several
/// ticks a frame without input until it is this close. Its records are for the ticks to
/// come, past its input delay, and one of a tick the others passed by more than the
/// rollback window could not be stepped again there: from two ticks behind, a record of
/// the peers still comes in time over a link of up to four ticks, and over one of eight
/// while the others wait for the peer that joined late.
pub const CATCH_UP_BEHIND_TICKS: u64 = 2;

/// How much further behind the present a peer gives its input in a session with a pace
/// ([`RollbackSettings::pace_ticks`]): the others hold themselves no more than the pace
/// ahead of where its packets say it stands, credited with what it stepped since they were
/// sent, and for a peer that bursts (a page that steps four ticks twice a second) that
/// credit overshoots its place by a burst. Within the rollback window its records are never
/// late, so it plays; further behind it catches up first, as without a pace.
pub const PACED_BEHIND_TICKS: u64 = 6;

/// How far ahead of this one a peer is credited with what it stepped since its packets
/// were sent, at the most, while its packets say it stands no further ahead than that
/// ([`Rollback::stood`]). A peer that catches up steps three ticks a frame, is measured at a
/// tick a tick, and credited with half a round trip more it is taken for further ahead than
/// it will ever stand: it stops catching up at the present, which is this one. Under load
/// (a round trip of twelve ticks and more) this one was then behind that present, refused
/// its own input and caught up in turn, and two command line peers that stood level each
/// gave the empty record (2026-12-20, the load recipe). Within the rollback budget it
/// changes nothing: level peers' records reach each other as before, and a peer that is
/// ahead says so in its packets, and is credited whole.
pub const CREDIT_AHEAD_TICKS: u64 = PACED_BEHIND_TICKS - 1;

/// The most ticks a peer that is behind steps in one frame to catch up, beyond the one it
/// steps anyway: enough to close a late join's distance in a few frames, and few enough
/// that a record of a tick it steps into, lost once and sent again a frame later, is no
/// further behind than the rollback window (every frame of the catch-up adds so many
/// ticks to its distance).
pub const CATCH_UP_TICKS_PER_FRAME: u64 = 2;

/// How many ticks a peer may stand ahead of the one furthest behind before it waits, by
/// default: the threshold at which a peer that is behind gives no input
/// ([`CATCH_UP_BEHIND_TICKS`]), so beside peers that keep the pace no peer ever falls behind
/// it. The pace of a session ([`RollbackSettings::pace_ticks`]).
pub const PACE_TICKS: u8 = CATCH_UP_BEHIND_TICKS as u8;

/// The most a session may set its pace to: the rollback window. A peer that paces itself by
/// the window only ever waits where the barrier would make it wait anyway.
pub const MAX_PACE_TICKS: u8 = ROLLBACK_WINDOW_TICKS as u8;

/// Over how many packets of a peer what it stepped per tick of this one is measured, at
/// most: a packet a frame, so about sixteen; enough that a link that delivers in bursts (a
/// relay, a slow socket, a tick of jitter) averages out to what the peer stepped, and few
/// enough that a peer that became slow shows so within a few ticks.
const RATE_WINDOW_PACKETS: usize = 16;

/// Over how many ticks of this peer's clock the window must span, at the least, to say what
/// the peer stepped: one says nothing (a burst arrives with one, none with the next).
const RATE_MIN_TICKS: u64 = 2;

/// Over how many ticks of this one's clock a packet that shows the peer stepped less than
/// half a tick a tick says at once that it is not coming: a peer that stopped (none at all)
/// is seen stopped with its next packet, not after the window.
const RATE_STALL_TICKS: u64 = 3;

/// Whether the records of tick `tick` are kept for a late join.
pub fn log_keeps(tick: u64) -> bool {
    tick <= MAX_LATE_JOIN_TICKS
}

/// The settings of a session, the same on every peer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RollbackSettings {
    /// How many peers the session has, 2 to [`MAX_PEERS`].
    pub peers: u8,
    /// The ticks a peer's own input is delayed by, 0 to [`MAX_INPUT_DELAY_TICKS`].
    pub input_delay_ticks: u8,
    /// The pace: how many ticks a peer may stand ahead of the one furthest behind before it
    /// steps nothing for a frame and waits ([`Rollback::furthest_behind`]), 0 to
    /// [`MAX_PACE_TICKS`]; 0 is off. Every peer of a session with a pace then plays at the
    /// pace of the slowest, as rollback engines do with their frame advantage, and a slow
    /// peer's input is never let go for it. A peer's pace is its own: a host may set another
    /// than the session's (`gamecraft-cli join --pace`), and the others are not told.
    pub pace_ticks: u8,
}

impl Default for RollbackSettings {
    fn default() -> RollbackSettings {
        RollbackSettings {
            peers: MIN_PEERS as u8,
            input_delay_ticks: INPUT_DELAY_TICKS,
            pace_ticks: PACE_TICKS,
        }
    }
}

impl RollbackSettings {
    /// Whether the settings are ones the engine knows; the error names the field.
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_PEERS..=MAX_PEERS).contains(&usize::from(self.peers)) {
            return Err(format!(
                "`peers` is {}; a session of peers has {} to {}",
                self.peers, MIN_PEERS, MAX_PEERS
            ));
        }
        if self.input_delay_ticks > MAX_INPUT_DELAY_TICKS {
            return Err(format!(
                "`input_delay_ticks` is {}; it must be 0 to {MAX_INPUT_DELAY_TICKS}",
                self.input_delay_ticks
            ));
        }
        if self.pace_ticks > MAX_PACE_TICKS {
            return Err(format!(
                "`pace_ticks` is {}; it must be 0 to {MAX_PACE_TICKS} (0 is off)",
                self.pace_ticks
            ));
        }
        Ok(())
    }
}

/// Whether a flag is off: records and packets say a flag only when it is on.
fn is_off(on: &bool) -> bool {
    !*on
}

/// The record of one character for one tick: the whole record, as `sim.input` left it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityInput {
    /// The character.
    pub entity: EntityId,
    /// Its record.
    pub input: Input,
    /// The host gave no look and the character kept none: where it looks is its facing when
    /// the tick steps, taken on every peer from the state the tick steps from
    /// ([`stepped_in`]), as `sim.input` takes the facing of a character without a
    /// record. `input.yaw_deg` is then nothing. The look is not the host's, so it is not
    /// sampled from the simulation when the record is (`2026-12-21`: it was, and a seated
    /// driver's record carried the machine's facing of three ticks before its tick, with the
    /// noise of the physics in it). false in a record of an older build.
    #[serde(default, skip_serializing_if = "is_off")]
    pub look_follows: bool,
}

impl EntityInput {
    /// This record with every control let go ([`Input::released`]); a look that follows the
    /// character's facing follows it still.
    pub(crate) fn released(&self) -> EntityInput {
        EntityInput {
            entity: self.entity,
            input: self.input.released(),
            look_follows: self.look_follows,
        }
    }
}

/// The records of a tick that differ from the tick before; a character left out keeps its
/// record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TickInputs {
    /// The tick.
    pub tick: u64,
    /// The records that changed, in id order.
    pub records: Vec<EntityInput>,
}

/// The state hash of a confirmed tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmedHash {
    /// The tick.
    pub tick: u64,
    /// The state hash after it.
    pub hash: u64,
}

/// What a peer sends another every frame (`docs/design/rollback.md`, *What a peer sends*).
/// Read from any bytes whatever by the host's transport (`gamecraft-net`'s `rollback`): a
/// packet that is not one is refused there, never a panic.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerPacket {
    /// The tick the sender has stepped to: every tick up to it is known, changed or not.
    pub tick: u64,
    /// Which holder of its seat the sender is: 1 for the first, one more each time the seat
    /// is given again to a peer that comes back ([`Rollback::epoch`]). A seat that is given
    /// again is a late join on a seat that was used before, and the frames of its former
    /// holder can still be under way when the new one is told joined: they say the same seat,
    /// and are told apart by this ([`Rollback::take_packet`] refuses them). A packet of an
    /// older build reads as its seat's first holder.
    #[serde(default = "first_holder")]
    pub epoch: u64,
    /// The newest tick the sender's inputs are final for: it stepped past it less its input
    /// delay, or sampled its input for it (`sim.input` of the frame). A peer that waits
    /// (a late joiner makes the others) samples nothing until it steps again, and what it
    /// samples then is a record the receiver did not have: the tick is not final before.
    /// A frame that waits says one tick less than its horizon: its host may sample the tick
    /// it aims at again before the peer steps.
    #[serde(default)]
    pub final_tick: u64,
    /// The sender's frame, the count of frames it ran (`Rollback::frames`): a count that only
    /// grows, so that the receiver knows which of two packets is the newer whatever order
    /// they arrive in (a link's jitter), and which record the sender sampled last. 0 in a
    /// frame of an older build.
    #[serde(default)]
    pub frame: u64,
    /// The sender's clock: its tick and the frames it waited in ([`Rollback::clock`]), the
    /// time of the session as its hosts count it, whether they step or wait. 0 in a packet
    /// of an older build (then no round trip is measured).
    #[serde(default)]
    pub clock: u64,
    /// The receiver's clock as the sender last saw it in a packet of the receiver: the
    /// receiver measures the round trip (its clock now less this one), and so the link's
    /// delay, half of it, since the latency is the same both ways; what the sender stepped
    /// since it saw that is what its packets since say it did ([`Rollback::stood`]). The
    /// clock, not the frame: a page draws frames without stepping, and two hosts' frames
    /// say nothing of each other. `None` when the sender holds no packet of the receiver
    /// yet: there is no round trip then, and where the sender is taken to stand is its
    /// packet's tick.
    #[serde(default)]
    pub seen: Option<u64>,
    /// Whether the sender steps nothing for the frame: it waits, by the session's pace
    /// ([`RollbackSettings::pace_ticks`]) or at the rollback window for a peer. A peer that
    /// waits is not behind, whatever its tick says: the receiver does not wait for it by
    /// the pace ([`Rollback::pacing_for`]), so two peers that each took the other for behind
    /// over a link's delay step on instead of standing still for good.
    #[serde(default)]
    pub held: bool,
    /// Whether the pace holds the sender ([`Rollback::pacing_for`]): one of the two reasons
    /// `held` says. A peer the pace holds is not behind a present that moves on: it waits
    /// for the receiver as often as not, so the receiver is not taken for behind it
    /// ([`Rollback::behind_present`]); a peer held at the window, for a peer beyond it, is
    /// one that peer is behind. false in a packet of an older build.
    #[serde(default)]
    pub paced: bool,
    /// How many frames the sender waited in so far ([`Rollback::held_frames`]), by the pace
    /// or at the window: with `frame`, the receiver measures the sender's pace per frame of
    /// its own in which it did not wait ([`Link::rate`]), whatever the receiver itself did,
    /// and however the link delivers in bursts. 0 in a frame of an older build.
    #[serde(default)]
    pub waited: u64,
    /// The newest tick of the receiver's inputs the sender holds, records of ticks to come
    /// included: the receiver sends nothing older again.
    pub ack: u64,
    /// The sender's records for the ticks the receiver has not acknowledged: only the ticks
    /// whose records differ from the tick before, in tick order.
    pub inputs: Vec<TickInputs>,
    /// The sender's newest confirmed tick and the hash of it, once there is one.
    pub confirmed: Option<ConfirmedHash>,
    /// The holders of seats the sender counted when it **confirmed** the hash it tells
    /// ([`Self::confirmed`]): the epochs of every seat summed, its own included, as it knew
    /// them then. A told hash is a word about a tick *under a set of holders*. A seat that is
    /// left is skipped when ticks are called final, so a hash told while a seat was left for
    /// the teller is no word about the ticks above the head that seat was given again on. A
    /// newcomer on a head below ticks the survivors confirmed gives input for ticks they
    /// confirmed without it, and they step and confirm those again: a word of such a tick,
    /// confirmed before the newcomer came, is about a world without its input, told by a
    /// sender that counts the newcomer already. So the count is that of the confirmation,
    /// not of the telling: the receiver keeps a word told under more than it counts until it
    /// counts the same, and counts one told under fewer as stale. Every peer hears the same
    /// `Joined`s, so two peers that counted the same holders hold the same word. 0 in a
    /// packet of an older build, which the protocol's version refuses before it is read.
    #[serde(default)]
    pub holders: u64,
}

/// The epoch a packet of an older build reads with: its seat's first holder.
fn first_holder() -> u64 {
    1
}

/// A hash a peer told of a tick, with the holders of seats it counted when it did
/// ([`PeerPacket::holders`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Told {
    hash: u64,
    holders: u64,
}

/// A difference found between two peers' hashes of one confirmed tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desync {
    /// The tick.
    pub tick: u64,
    /// The peer whose hash differed from this peer's.
    pub peer: usize,
    /// This peer's hash.
    pub mine: u64,
    /// The other's.
    pub theirs: u64,
}

/// A record that came for a tick this peer cannot step again: it stood [`ROLLBACK_WINDOW_TICKS`]
/// or more past the tick when the record came, and the record is not what the tick stepped
/// with. The tick stays as this peer stepped it while the other stepped another record, so
/// the peers part at it; the hash of the tick says so once it is confirmed ([`Desync`]).
/// The barrier keeps every new record within the window on a link a session steps on (a
/// record is new only for a tick beyond the one the sender stepped to, and a peer steps no
/// further than the window past the tick a sender's inputs are final to:
/// [`Rollback::waiting_for`]), whatever the link's latency and loss. So this means a peer
/// that is not the same build, or a bug in the engine: it is said at once
/// ([`Rollback::beyond_window`], [`Rollback::warning`]) and not only by the hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeyondWindow {
    /// The tick the record is for.
    pub tick: u64,
    /// The peer whose record it is.
    pub peer: usize,
    /// The tick this peer stood at when the record came.
    pub at_tick: u64,
}

/// The tick a late record asked a rollback to, and the peer whose record asked: the earliest
/// such tick, kept from the packet that brought the record until the rollback ran. A step
/// whose frame the barrier refuses, or one of no tick, keeps it for the step that runs
/// ([`Rollback::before_step`]): the packets that follow repeat the record, which is no
/// longer new, so a request dropped with a refusal was never made again, and the tick stayed
/// as it was stepped (2026-12-22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The tick to step again from.
    pub tick: u64,
    /// The peer whose record differs from what the tick stepped with.
    pub peer: usize,
}

/// The rollback of one frame: the tick stepped again from, and how many ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Resimulation {
    /// The first tick stepped again.
    pub to_tick: u64,
    /// The ticks stepped again.
    pub ticks: u64,
}

/// What a peer counted (its `net.profile`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RollbackStats {
    /// The frames that stepped a tick.
    pub frames: u64,
    /// The ticks stepped while some peer's input for them was not known.
    pub predicted_ticks: u64,
    /// The frames that rolled back.
    pub rollbacks: u64,
    /// The ticks stepped again after a rollback.
    pub resimulated_ticks: u64,
    /// The records that came for a tick already stepped.
    pub late_inputs: u64,
    /// The hashes of confirmed ticks compared with a peer's.
    pub hash_checks: u64,
    /// Those that were equal.
    pub hash_matched: u64,
    /// A peer's hash of a tick this peer no longer holds: late, not wrong.
    pub hash_unverified: u64,
    /// The packets sent and received.
    pub packets_sent: u64,
    /// The packets received.
    pub packets_received: u64,
    /// The packets that were not a peer's packet.
    pub bad_packets: u64,
    /// The records that came for a tick the sender had vouched needed none (at or below a
    /// final tick it gave before), differed from what the tick stepped with, and were taken
    /// as news: the sender broke its word. Said, never silent; no real sender does it.
    pub broken_word: u64,
    /// The packets this peer could not fill for a seat: the seat's acknowledgement lies at
    /// or below the tick through which this peer forgot its own records (a joiner that is
    /// far behind on a long session). The packet went out vouching for nothing above the gap.
    pub unserved_records: u64,
    /// The kept words of seats that left during a late join's replay that the session
    /// refused once the replay ended: counted and named, never a stop of the join.
    pub refused_kept_words: u64,
    /// The packets of a tick a newer packet covered already.
    pub stale_packets: u64,
    /// The hashes peers told of confirmed ticks under fewer holders of seats than this peer
    /// counted ([`PeerPacket::holders`]): told while a seat was left for the teller that was
    /// given again for this peer, so not kept and not compared.
    pub stale_told: u64,
    /// The last words of seats that left which the packet's rules refused: the seat let go
    /// without them, as a seat that left without a word does.
    pub refused_words: u64,
    /// The ticks a late joiner stepped again from the records of the confirmed ticks.
    pub catch_up_ticks: u64,
    /// The ticks this peer gave the empty record for, with the controls let go, because it
    /// was behind the present of the others and gave no input ([`Rollback::give_empty`]):
    /// an empty record is a real one, so nothing stays predicted for good.
    pub ungiven_ticks: u64,
    /// The frames this peer stepped nothing because it stood more than the session's pace
    /// ahead of a peer ([`RollbackSettings::pace_ticks`]): it waits, and the session plays at
    /// that peer's pace.
    pub pace_waits: u64,
    /// The records that came for a tick this peer stood the window past, and were not what
    /// the tick stepped with ([`BeyondWindow`]): the tick cannot be stepped again, and the
    /// peers part at it.
    pub records_beyond_window: u64,
    /// The packets of a seat's former holder that came once the seat was given again: the
    /// same seat said them, but not the peer that holds it now, so nothing of them was
    /// taken ([`PeerPacket::epoch`]).
    pub former_packets: u64,
}

/// What this peer knows of one other peer.
#[derive(Clone, Debug)]
struct Link {
    joined: bool,
    /// Told by the host that the peer left: its characters keep their records and nothing
    /// waits for it.
    left: bool,
    /// The seat left with its last word ([`Rollback::peer_left`]): a frame of it still under
    /// way says nothing the word did not.
    said_last: bool,
    /// The word of a seat that left while the link was no seat's yet on this peer (a
    /// newcomer hears it while it replays): taken once the replay ended, for until then the
    /// word would be refused. Until 2026-12-29 it was dropped, and the joiner waited for the
    /// empty seat for ever.
    left_word: Option<PeerPacket>,
    /// Which holder of the seat this peer knows: 1 from the first joining, one more each time
    /// a seat that left is given again ([`Rollback::peer_joined`]), or what the host's
    /// transport said the relay told ([`Rollback::peer_epoch`]). A packet of another epoch is
    /// a former holder's, under way still ([`Rollback::take_packet`]).
    epoch: u64,
    entities: Vec<EntityId>,
    /// The newest tick the peer stepped to, as its packets said (or the tick a late join
    /// replayed to, less the input delay).
    known_tick: Option<u64>,
    /// The newest tick the peer's inputs are final for, as its newest packet said
    /// ([`Rollback::final_tick`]).
    final_tick: Option<u64>,
    /// The newest tick of this peer's inputs it acknowledged: the newest it holds, records
    /// of ticks to come included.
    acked_tick: Option<u64>,
    /// Its newest confirmed tick, as it told it.
    confirmed_tick: Option<u64>,
    /// Its hashes by tick, those not compared yet, each with the holders of seats the peer
    /// counted when it told it ([`PeerPacket::holders`]): compared only once this peer
    /// counted the same ([`Rollback::settle`]).
    hashes: BTreeMap<u64, Told>,
    /// Its records by tick that differ from the tick before, within the ring.
    changes: BTreeMap<u64, Vec<EntityInput>>,
    /// The frame of the peer's packet that set each held record ([`PeerPacket::frame`]): a
    /// record the peer sampled again comes in a later packet, and an older one that arrives
    /// after it (a link's jitter) does not put the first back.
    sampled_at: BTreeMap<u64, u64>,
    /// The peer's clock in its newest packet ([`PeerPacket::clock`]), and the clock of this
    /// peer it saw then ([`PeerPacket::seen`]): `None` until its packet said one.
    known_clock: Option<u64>,
    seen: Option<u64>,
    /// How many ticks the peer stepped per tick of this one's clock over its last packets, in
    /// thousandths (1000: it keeps up; a page bursting
    /// three ticks every half second beside a host that steps sixty: 100; a peer that
    /// waited the time out: 0), and 0 until two of its packets a tick of this one apart
    /// came. Ticks are the measure, since the question is whether the peer goes on stepping
    /// while this one does, and two hosts' frames say nothing of each other. A peer that
    /// keeps up is taken to step on while its packet travels ([`Rollback::stood`]), at this
    /// share. A packet that shows the peer stepped less than half a tick per tick of this
    /// one's clock over [`RATE_STALL_TICKS`] or more brings it to 0 at once and starts the
    /// window again, so a peer that stopped (it steps none while it goes on sending) is not
    /// taken for one that keeps up while it stands. A peer that falls silent keeps the rate its last packets showed: its packets
    /// may be lost, and the window decides how far the others run. Until its first two
    /// packets were measured it is taken to keep up (1000): taken for stopped instead, the
    /// others would wait for it by the link's delay at the start, it would run that far
    /// ahead of them, and they would fall behind it.
    rate: i64,
    /// This peer's clock when each of the peer's packets was read, the peer's tick then, and
    /// the round trip of the clock each measured (this peer's clock less what the packet
    /// said the peer saw of it; `None` when it saw nothing), the oldest first (at most
    /// [`RATE_WINDOW_PACKETS`]).
    samples: VecDeque<(u64, u64, Option<u64>)>,
    /// Whether a packet of the peer came, and in which frame of this peer the last one did:
    /// where the peer stands is known from its packets alone, not from what a relay's
    /// welcome said ([`Rollback::behind`]).
    heard: Option<u64>,
    /// Whether a packet of the peer said it saw this peer's clock at or past
    /// [`Rollback::since_clock`] (the clock this peer had when it became the seat's holder):
    /// the peer heard this holder. True for a first holder from the start (its `since_clock`
    /// is 0 and the first packet of a peer says it saw that); a peer that joined late, or
    /// came back on its seat, starts with every link unanswered. Until every joined peer did,
    /// this holder gives no input and lets go ([`Rollback::plays_now`]): the others step its
    /// characters on the released record, and its first real record is no older than the
    /// rollback window when it comes.
    answered: bool,
    /// Whether the peer's newest packet said it waits the frame out ([`PeerPacket::held`]).
    held: bool,
    /// Whether the pace holds the peer, as its newest packet says ([`PeerPacket::paced`]).
    paced: bool,
    /// The peer's frame in its newest packet ([`PeerPacket::frame`]).
    frame: Option<u64>,
    /// The ticks this peer stepped on a repeat of the peer's last record for which the
    /// peer's empty record then came and rolled them back: the peer had given none, it was
    /// behind and caught up ([`Rollback::give_empty`]). A record of a player who lets go
    /// of everything that comes late for a tick stepped on a repeat counts too: the two
    /// are the same record.
    repeats: u64,
}

impl Link {
    fn new() -> Link {
        Link {
            joined: false,
            left: false,
            said_last: false,
            left_word: None,
            epoch: 0,
            entities: Vec::new(),
            known_tick: None,
            final_tick: None,
            acked_tick: None,
            confirmed_tick: None,
            hashes: BTreeMap::new(),
            changes: BTreeMap::new(),
            sampled_at: BTreeMap::new(),
            known_clock: None,
            seen: None,
            held: false,
            paced: false,
            frame: None,
            rate: 1000,
            samples: VecDeque::new(),
            heard: None,
            answered: true,
            repeats: 0,
        }
    }
}

/// The characters in id order that are characters standing on their own: what a peer plays
/// one of. The rule the server seats by (`gamecraft-net`'s `NetServer::claim`).
fn characters(world: &World) -> Vec<EntityId> {
    world
        .entities()
        .filter(|entity| entity.character().is_some() && entity.parent.is_none())
        .map(|entity| entity.id)
        .collect()
}

/// The characters a peer plays by default: the `seat`-th character in id order. Every peer
/// finds the same roster by itself (the opener takes the first, each joiner the next); a peer
/// that would play another names `entities`.
fn default_own(world: &World, seat: usize) -> Result<Vec<EntityId>, String> {
    characters(world)
        .get(seat)
        .map(|id| vec![*id])
        .ok_or_else(|| {
            format!(
                "no character is free for seat {seat}: the world has fewer characters standing \
                 on their own than peers; name `entities`, or add characters"
            )
        })
}

/// Whether `own` are characters standing on their own, each once.
fn check_own(world: &World, own: &[EntityId]) -> Result<(), String> {
    for (index, id) in own.iter().enumerate() {
        if own.iter().take(index).any(|other| other == id) {
            return Err(format!("`entities` names entity {id} twice"));
        }
        match world.entity(*id) {
            Some(entity) if entity.character().is_none() => {
                return Err(format!(
                    "entity {id} has no `character` component, so a peer cannot play it; a \
                     peer plays characters (a vehicle is driven through its driver's record)"
                ));
            }
            Some(entity) if entity.parent.is_some() => {
                return Err(format!(
                    "entity {id} hangs under another entity (a part of a body), so no peer \
                     plays it"
                ));
            }
            Some(_) => {}
            None => return Err(format!("entity {id} is not in the world")),
        }
    }
    Ok(())
}

/// What a peer keeps of a tick it stepped: the simulation as it stood after it, and the
/// variables the scripts of its triggers changed since their `var` events last ran (the
/// play log's `pending_vars`), which the frame after it fires. A rollback puts both back, so
/// that the ticks stepped again run the same events on this peer as on every other.
#[derive(Clone, Debug)]
struct Snapshot {
    tick: u64,
    sim: Sim,
    pending_vars: Vec<String>,
}

/// The state of one peer of a rollback session beside its session's simulation (see the
/// module docs). Made by [`Session::open_rollback`] or [`Session::join_rollback`].
#[derive(Clone, Debug)]
pub struct Rollback {
    settings: RollbackSettings,
    seat: usize,
    /// Which holder of its seat this peer is ([`PeerPacket::epoch`]): the first, until its
    /// host's transport says the relay seated it again ([`Rollback::at_epoch`]).
    epoch: u64,
    own: Vec<EntityId>,
    /// This peer's records by tick that differ from the tick before: what `sim.input` kept
    /// for tick *t + 1 + d*.
    own_changes: BTreeMap<u64, Vec<EntityInput>>,
    links: Vec<Link>,
    /// What it keeps of each of its last [`RING_TICKS`] ticks ([`Snapshot`]), oldest first:
    /// the state at tick 0 first while the run is young.
    ring: VecDeque<Snapshot>,
    /// The state hashes of ticks, by tick, for the last [`HASH_KEEP_TICKS`].
    hashes: BTreeMap<u64, u64>,
    /// The newest confirmed tick and its hash, once there is one.
    confirmed: Option<ConfirmedHash>,
    /// The holders of seats this peer counted when it confirmed [`Self::confirmed`]: what its
    /// packet says of the word ([`PeerPacket::holders`]).
    confirmed_under: u64,
    /// The head a late join replayed to: this peer holds every seat's records through it,
    /// whatever its links say, so its first packet acknowledges it ([`Rollback::held_of`]).
    /// 0 for a peer that was there from the start.
    replayed_through: u64,
    /// The tick through which this peer's own records were forgotten, once any were: a
    /// seat acknowledged at or below it is owed records this peer no longer has.
    forgotten_through: u64,
    /// The fault of a seat said by the last packet that could not be filled for it, for
    /// `net.state` and the warning, so that it is never silent.
    unserved: Option<String>,
    /// The sentence of the last kept word the session refused (`refused_kept_words`).
    kept_word_error: Option<String>,
    /// The records each of the last ticks stepped with, by tick (what [`Rollback::inputs_for`]
    /// gave and the tick ran on), from the oldest snapshot on: what the log is made of.
    stepped: BTreeMap<u64, Vec<EntityInput>>,
    /// The records of every confirmed tick, by tick, while [`log_keeps`] them: a confirmed
    /// tick cannot change, so a peer that joins late steps them from tick 0 and lands on the
    /// same state ([`Session::rollback_catch_up`]). Only ticks with a record are listed.
    log: BTreeMap<u64, Vec<EntityInput>>,
    inbox: Vec<(usize, PeerPacket)>,
    outbox: Vec<(usize, PeerPacket)>,
    /// The frames of this peer, stepped or not ([`Link::rate`]).
    frames: u64,
    /// How many of them this peer waited in (by the pace or at the window).
    held_frames: u64,
    /// The ticks of time the frames took since the session's first tick, as the host said
    /// them with `sim.step {frame_ticks}` ([`Rollback::clock`]).
    clock_ticks: u64,
    /// The frame in which the pace last held this peer.
    last_pacing: Option<u64>,
    stats: RollbackStats,
    desync: Option<Desync>,
    last_rollback: Option<Resimulation>,
    /// Whether this peer joined a running session late and replayed to its head: until a
    /// packet of every other says where it stands, this peer is behind the present
    /// ([`Rollback::behind_present`]).
    joined_late: bool,
    /// The clock of this peer when it became its seat's holder (a first holder: 0; a late
    /// join: its clock when the replay ended). A peer's packet that says it saw this peer's
    /// clock at or past it heard this holder ([`Link::answered`]).
    since_clock: u64,
    /// The newest tick this peer sampled its input for (`sim.input`), changed or not: what
    /// its packets vouch for ([`PeerPacket::final_tick`]).
    sampled_through: Option<u64>,
    /// The newest tick a packet of this peer said its input final for
    /// ([`PeerPacket::final_tick`]): no record of its own changes a tick up to it any more
    /// ([`Rollback::give_empty`]), since the others confirm, hash and tell those ticks.
    vouched_through: u64,
    /// The rollback a late record asked for and that did not run yet ([`Asked`]).
    asked: Option<Asked>,
    /// The first record that came beyond the window ([`BeyondWindow`]), kept as [`Rollback::desync`]
    /// is: for the whole session.
    beyond_window: Option<BeyondWindow>,
}

/// Whether a packet was one a newer packet covered already, or one of a seat's former holder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stale {
    No,
    Yes,
    /// The packet says the seat, but not the epoch of its holder as this peer knows it
    /// ([`PeerPacket::epoch`]): a former holder's, under way still once the seat was given
    /// again. Nothing of it is taken.
    Former,
}

impl Rollback {
    /// The peer `seat` of a session of `settings` over the running `world`, at tick 0, playing
    /// `own` or the default.
    fn seated(
        settings: RollbackSettings,
        seat: usize,
        world: &World,
        own: Option<Vec<EntityId>>,
        sim: &Sim,
        pending_vars: Vec<String>,
    ) -> Result<Rollback, String> {
        settings.validate()?;
        if usize::from(settings.peers) <= seat {
            return Err(format!(
                "seat {seat} is no seat of a session of {} peers",
                settings.peers
            ));
        }
        let own = match own {
            Some(own) if own.is_empty() => {
                return Err(format!(
                    "seat {seat} plays no character; name `entities`, or add a character to \
                     the world"
                ));
            }
            Some(own) => {
                check_own(world, &own)?;
                own
            }
            None => default_own(world, seat)?,
        };
        let mut links: Vec<Link> = Vec::new();
        for _ in 0..settings.peers {
            links.push(Link::new());
        }
        if let Some(link) = links.get_mut(seat) {
            link.joined = true;
            link.entities = own.clone();
        }
        let mut ring = VecDeque::new();
        ring.push_back(Snapshot {
            tick: sim.tick(),
            sim: sim.clone(),
            pending_vars,
        });
        Ok(Rollback {
            settings,
            seat,
            epoch: 1,
            own,
            own_changes: BTreeMap::new(),
            links,
            ring,
            hashes: BTreeMap::new(),
            confirmed: None,
            confirmed_under: 0,
            replayed_through: 0,
            forgotten_through: 0,
            unserved: None,
            kept_word_error: None,
            stepped: BTreeMap::new(),
            log: BTreeMap::new(),
            inbox: Vec::new(),
            outbox: Vec::new(),
            frames: 0,
            held_frames: 0,
            clock_ticks: 0,
            last_pacing: None,
            stats: RollbackStats::default(),
            desync: None,
            last_rollback: None,
            joined_late: false,
            since_clock: 0,
            sampled_through: None,
            vouched_through: 0,
            asked: None,
            beyond_window: None,
        })
    }

    /// Peer 0, the opener: a session of `settings` over the running `world`, playing `own`.
    pub fn open(
        settings: RollbackSettings,
        world: &World,
        own: Option<Vec<EntityId>>,
        sim: &Sim,
        pending_vars: Vec<String>,
    ) -> Result<Rollback, String> {
        Rollback::seated(settings, 0, world, own, sim, pending_vars)
    }

    /// A peer that joins: seat `seat` (1 to `peers − 1`) of a session of `settings`.
    pub fn join(
        settings: RollbackSettings,
        seat: usize,
        world: &World,
        own: Option<Vec<EntityId>>,
        sim: &Sim,
        pending_vars: Vec<String>,
    ) -> Result<Rollback, String> {
        if seat == 0 {
            return Err("seat 0 opens the session; a peer that joins takes a seat from 1".into());
        }
        Rollback::seated(settings, seat, world, own, sim, pending_vars)
    }

    /// The settings.
    pub fn settings(&self) -> RollbackSettings {
        self.settings
    }

    /// This peer's seat.
    pub fn seat(&self) -> usize {
        self.seat
    }

    /// Which holder of its seat this peer is ([`PeerPacket::epoch`]): the first, until its
    /// host's transport says the relay seated it again ([`Rollback::at_epoch`]).
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Says this peer is the `epoch`th holder of its seat, as the relay's welcome did when it
    /// seated it again: every packet it sends says so, and a peer takes only packets of the
    /// epoch it was told ([`Rollback::peer_epoch`]). Below 1 is the first.
    pub fn at_epoch(&mut self, epoch: u64) {
        self.epoch = epoch.max(1);
    }

    /// Says the seat `seat` is held by its `epoch`th holder, as the relay told it (a welcome
    /// that lists the peer, or the news that it joined again): a packet of another epoch is a
    /// former holder's, under way still, and is refused ([`PeerPacket::epoch`]). A host that
    /// carries the packets itself says nothing of it, and the seat counts its joinings here
    /// ([`Rollback::peer_joined`]).
    pub fn peer_epoch(&mut self, seat: usize, epoch: u64) -> Result<(), String> {
        let Some(link) = self.links.get_mut(seat) else {
            return Err(format!(
                "seat {seat} is no seat of a session of {} peers",
                self.settings.peers
            ));
        };
        link.epoch = epoch.max(1);
        Ok(())
    }

    /// The characters this peer plays.
    /// The holders of the seats this peer counted: the epochs of every seat, its own
    /// included, summed. Every peer hears the same `Joined`s, so peers that heard as many
    /// count the same; a hash told of a tick is a word under that count
    /// ([`PeerPacket::holders`]).
    pub(crate) fn holders(&self) -> u64 {
        self.links
            .iter()
            .fold(self.epoch, |sum, link| sum.saturating_add(link.epoch))
    }

    /// The characters this peer plays.
    pub fn own(&self) -> &[EntityId] {
        &self.own
    }

    /// Whether this peer plays `id`.
    pub fn owns(&self, id: EntityId) -> bool {
        self.own.contains(&id)
    }

    /// What was counted.
    pub fn stats(&self) -> &RollbackStats {
        &self.stats
    }

    /// The first difference found between this peer's hash of a confirmed tick and another's.
    pub fn desync(&self) -> Option<Desync> {
        self.desync
    }

    /// The first record that came for a tick this peer cannot step again ([`BeyondWindow`]).
    pub fn beyond_window(&self) -> Option<BeyondWindow> {
        self.beyond_window
    }

    /// The rollback a late record asked for that did not run yet ([`Asked`]): the tick it is
    /// asked to, and the peer whose record asked. `None` while nothing is waited for.
    pub fn asked(&self) -> Option<Asked> {
        self.asked
    }

    /// The tick this peer stepped to.
    pub fn tick(&self) -> u64 {
        self.ring.back().map_or(0, |kept| kept.tick)
    }

    /// The newest tick every peer's input is known for, once all the peers joined.
    pub fn confirmed_tick(&self) -> Option<u64> {
        self.confirmed.map(|confirmed| confirmed.tick)
    }

    /// Whether a joined seat says its input is final only through what this peer replayed
    /// anyway, while it stands further: it went on without sending what it stepped on, so
    /// this peer's barrier holds it for good (a joiner far behind on a long session whose
    /// records the others forgot: 2026-12-29, a standstill in a circle). Named for
    /// `net.state` and for a peer that waits for it to say why it gets nowhere.
    pub fn held_by_a_seat_past_its_word(&self) -> Option<usize> {
        // A late joiner only, one that replayed and never got beyond its head: a survivor
        // whose seat says no news is held for a moment, not for good.
        if self.replayed_through == 0 {
            return None;
        }
        let through = self
            .replayed_through
            .max(self.confirmed_tick().unwrap_or(0));
        self.links.iter().enumerate().find_map(|(seat, link)| {
            (seat != self.seat
                && link.joined
                && !link.left
                && link
                    .final_tick
                    .is_some_and(|final_tick| final_tick <= through)
                && link
                    .known_tick
                    .is_some_and(|known| known > through + ROLLBACK_WINDOW_TICKS))
            .then_some(seat)
        })
    }

    /// The newest confirmed tick with the state hash of it: what a late joiner replays to.
    pub fn confirmed(&self) -> Option<ConfirmedHash> {
        self.confirmed
    }

    /// The records of the confirmed ticks from `from_tick` on, in tick order, for a late
    /// joiner ([`Session::rollback_catch_up`]). Empty before the first confirmed tick, and
    /// from a tick past [`MAX_LATE_JOIN_TICKS`] (nothing is kept there: a join is refused).
    pub fn log_since(&self, from_tick: u64) -> Vec<TickInputs> {
        self.log_chunk(from_tick, usize::MAX)
    }

    /// [`Rollback::log_since`] with at most `most` entries: a chunk of the log.
    pub fn log_chunk(&self, from_tick: u64, most: usize) -> Vec<TickInputs> {
        if from_tick > MAX_LATE_JOIN_TICKS {
            return Vec::new();
        }
        self.log
            .range(from_tick..)
            .take(most)
            .map(|(tick, records)| TickInputs {
                tick: *tick,
                records: records.clone(),
            })
            .collect()
    }

    /// Whether a peer may still join this session late: the records are kept to
    /// [`MAX_LATE_JOIN_TICKS`], and a session that ran past them has none to give.
    pub fn late_join_open(&self) -> Result<(), String> {
        let tick = self.confirmed.map_or(0, |kept| kept.tick);
        if log_keeps(tick) {
            return Ok(());
        }
        Err(format!(
            "this session ran to tick {tick}, past the {MAX_LATE_JOIN_TICKS} ticks whose \
             records a peer keeps for one that joins late (ten minutes); nobody can join it \
             late any more"
        ))
    }

    /// Says the peer `seat`'s inputs are known through `tick` after a late join's replay: its
    /// records of every tick to there were stepped, so this peer acknowledges them, and they
    /// are final as far as that.
    ///
    /// A seat that was used before: the records its former holder sent for the ticks above
    /// `tick` count no more. The new holder replayed to `tick` and steps the ticks above it on
    /// the record its replay stored there, and has none of the former holder's: a tick this
    /// peer stepped with one steps again without it, from the tick after the head (the
    /// rollback is asked for as a late record's is, [`Rollback::asked`]), and a tick not yet
    /// stepped simply steps without. Within the rollback window only: beyond it the ticks
    /// stay as they stepped, and the state hashes of them say the parting in time
    /// ([`Desync`]). What the ticks up to the head stepped with stays: the new holder
    /// replayed exactly that.
    pub(crate) fn known_through(&mut self, seat: usize, tick: u64) -> Result<(), String> {
        if seat == self.seat {
            return Err("this peer's own seat is known through what it stepped".into());
        }
        let Some(link) = self.links.get(seat) else {
            return Err(format!("seat {seat} is no seat of this session"));
        };
        // The former holder's records above the head, and whether a tick this peer stepped
        // (it stands at `at`) was stepped with one.
        let at = self.tick();
        let above: Vec<u64> = link
            .changes
            .iter()
            .filter(|(kept, records)| **kept > tick && !records.is_empty())
            .map(|(kept, _)| *kept)
            .collect();
        let stepped_with_one = above.iter().any(|kept| *kept <= at);
        if !above.is_empty()
            && (!stepped_with_one || at.saturating_sub(tick.saturating_add(1)) < RESIM_BUDGET_TICKS)
        {
            let link = self
                .links
                .get_mut(seat)
                .ok_or_else(|| format!("seat {seat} is no seat of this session"))?;
            link.changes.retain(|kept, _| *kept <= tick);
            link.sampled_at.retain(|kept, _| *kept <= tick);
            if stepped_with_one {
                // The earliest ask stands: a rollback to a tick before runs over these too,
                // and the former holder's records are gone.
                let asked = Asked {
                    tick: tick.saturating_add(1),
                    peer: seat,
                };
                self.asked = Some(self.asked.map_or(asked, |kept| {
                    if kept.tick <= asked.tick { kept } else { asked }
                }));
            }
        }
        let link = self
            .links
            .get_mut(seat)
            .ok_or_else(|| format!("seat {seat} is no seat of this session"))?;
        let stepped_to = tick.saturating_sub(1 + u64::from(self.settings.input_delay_ticks));
        link.known_tick = Some(
            link.known_tick
                .map_or(stepped_to, |known| known.max(stepped_to)),
        );
        link.final_tick = Some(link.final_tick.map_or(tick, |kept| kept.max(tick)));
        // The joiner holds this peer's records through its head (it replayed them), so it
        // acknowledged them: the first packet begins at the head, and the peer that merely
        // has not spoken yet is not taken for one whose records were forgotten.
        link.acked_tick = Some(link.acked_tick.map_or(tick, |kept| kept.max(tick)));
        link.joined = true;
        link.left = false;
        link.said_last = false;
        // The joiner replays to `tick` without this peer's records of the ticks above it:
        // what this peer confirmed there was confirmed without them, and a hash a peer told
        // of them says a state that may still change. The confirmed tick is found again from
        // the ticks every peer's input is final for ([`Rollback::settle`]).
        if self.confirmed.is_some_and(|kept| kept.tick > tick) {
            self.confirmed = None;
        }
        // The ticks above the head are stepped again ([`Asked`] above) or step for the first
        // time, on other records than a hash of them may have been cached for
        // ([`Rollback::hash_of`]): the cache of this peer's own hashes forgets them with the
        // links' ([`Rollback::settle`] finds them again).
        self.hashes.retain(|kept, _| *kept <= tick);
        for other in &mut self.links {
            other.hashes.retain(|kept, _| *kept <= tick);
            other.confirmed_tick = other.confirmed_tick.map(|kept| kept.min(tick));
        }
        Ok(())
    }

    /// The late join's replay ended on the hash it was told: the confirmed tick is the head's.
    fn caught_up(&mut self, head: ConfirmedHash) {
        self.joined_late = true;
        // This peer is the seat's holder from now: a peer heard it once a packet of the peer
        // says it saw this clock ([`Link::answered`]).
        self.since_clock = self.clock();
        for link in &mut self.links {
            link.answered = false;
        }
        // What the replayed ticks stepped with is the log this peer was given, kept as every
        // peer keeps it when a tick is confirmed ([`Rollback::settle`]): a record a peer sends
        // again for one of them is compared with it ([`Rollback::differs_from_log`]), and is
        // no news when it is the same. Until 2026-12-27 a late join's log stayed empty for
        // them, so every such record differed from "idle", and the joiner said `beyond_window`
        // though nothing was lost.
        for (tick, records) in &self.stepped {
            if log_keeps(*tick) && !records.is_empty() {
                self.log.entry(*tick).or_insert_with(|| records.clone());
            }
        }
        // The joiner holds every seat's records through the head (the log it replayed). The
        // head is kept as one number of its own, read by the acknowledgement alone
        // ([`Rollback::held_of`]): the links stay as they were, final for nothing until a
        // packet of each peer said where it stands, so that the barrier holds the joiner
        // until it heard everyone (with the head in a link's final tick the barrier opened
        // before anyone was heard, the joiner stepped on its own, and three tests parted).
        self.replayed_through = head.tick;
        // The words of seats that left while this peer replayed, now that its links are the
        // replay's: taken as any word is, so that the characters let go on the same tick on
        // every peer, and nothing waits for the empty seat.
        for seat in 0..self.links.len() {
            let word = self.links.get(seat).and_then(|link| link.left_word.clone());
            if let Some(word) = word {
                // One bad word does not end the join: the joiner stands on its head with the
                // others' hash, the seat is left and nothing waits for it, so at most the
                // tick the characters let go on is not the survivors'. Counted and named in
                // `net.state` (until 2026-12-29 the error was swallowed here, as the net
                // crate's was).
                if let Err(why) = self.peer_left(seat, Some(word)) {
                    self.stats.refused_kept_words = self.stats.refused_kept_words.saturating_add(1);
                    self.kept_word_error = Some(format!(
                        "the word of seat {seat}, kept while this peer replayed, the session refuses: {why}"
                    ));
                }
                if let Some(link) = self.links.get_mut(seat) {
                    link.left_word = None;
                }
            }
        }
        self.confirmed = Some(head);
        self.confirmed_under = self.holders();
        self.hashes.insert(head.tick, head.hash);
        self.stats.catch_up_ticks = self.stats.catch_up_ticks.saturating_add(head.tick);
    }

    /// After a late join's replay: the records of the confirmed ticks the ring still holds
    /// are kept as what this peer stepped them with, as if they had come in packets: one
    /// of them that a peer sends now (it does not know they were replayed) is not new, and
    /// a rollback into those ticks steps them as they were.
    fn kept_replayed(&mut self, by_tick: &BTreeMap<u64, Vec<EntityInput>>) {
        let oldest = self.oldest_tick();
        for (tick, records) in by_tick {
            if *tick <= oldest {
                continue;
            }
            for record in records {
                let Some(seat) = self.peer_of(record.entity) else {
                    continue;
                };
                let Some(link) = self.links.get_mut(seat) else {
                    continue;
                };
                let changes = link.changes.entry(*tick).or_default();
                if !changes.iter().any(|kept| kept.entity == record.entity) {
                    changes.push(record.clone());
                }
                changes.sort_by_key(|kept| kept.entity);
            }
        }
    }

    /// Notes what `tick` stepped with, for the log once the tick is confirmed.
    fn note_stepped(&mut self, tick: u64, inputs: &[EntityInput]) {
        if !inputs.is_empty() {
            self.stepped.insert(tick, inputs.to_vec());
        }
    }

    /// Keeps the last [`RING_TICKS`] snapshots.
    fn trim_ring(&mut self) {
        while self.ring.len() > RING_TICKS {
            if self.ring.pop_front().is_none() {
                break;
            }
        }
    }

    /// What this peer acknowledges to the peer `peer`: the highest `final_tick` it took from
    /// the seat ([`Link::final_tick`]). It is free of gaps by itself: a packet starts at the
    /// sender's `acked_tick + 1`, which this peer said itself, and vouches through its
    /// `final_tick`, so each packet joins on to what is held, whatever order they come in;
    /// records above it are sent once more, cheap and right. Not the peer's `tick` (a cut
    /// packet carries fewer records than the ticks it stepped through: until 2026-12-29 the
    /// acknowledgement said "held through your tick" all the same, the sender began its next
    /// packet after records the receiver never got, and the receiver, confirming no tick it
    /// holds no record of, stood still while the others waited for it: the late joiner over a
    /// terrain, parted at 37); not the newest record either (too low while a key is held, too
    /// high for a record above the final tick the sender may sample again).
    fn held_of(&self, peer: usize) -> u64 {
        self.links
            .get(peer)
            .and_then(|link| link.final_tick)
            .unwrap_or(0)
            .max(self.replayed_through)
    }

    /// The newest tick the peer `peer`'s inputs are final for, as its newest packet said
    /// ([`PeerPacket::final_tick`]): a tick beyond it without a record is not known, the
    /// peer may still send one.
    fn final_tick(&self, peer: usize) -> u64 {
        self.links
            .get(peer)
            .and_then(|link| link.final_tick)
            .unwrap_or(0)
    }

    /// The peers a step of `tick` waits for: those not joined (nor left), and those whose
    /// inputs are final only beyond the window behind it. A peer that sent nothing yet is
    /// final for tick 0: nothing is to be known before the first tick.
    pub fn waiting_for(&self, tick: u64) -> Vec<usize> {
        self.links
            .iter()
            .enumerate()
            .filter(|(seat, link)| {
                *seat != self.seat
                    && !link.left
                    && (!link.joined
                        || self.final_tick(*seat).saturating_add(ROLLBACK_WINDOW_TICKS) < tick)
            })
            .map(|(seat, _)| seat)
            .collect()
    }

    /// The lowest final tick of the other seats that joined and did not leave; the largest
    /// there is when there is none. Every one of them counts, waited for or not: at tick 36
    /// with a final tick of 29 nobody is waited for (29 + 8 is 37), and a catch-up frame of
    /// three would step 38 and 39 all the same.
    fn lowest_final_of_others(&self) -> u64 {
        self.links
            .iter()
            .enumerate()
            .filter(|(seat, link)| *seat != self.seat && link.joined && !link.left)
            .map(|(seat, _)| self.final_tick(seat))
            .min()
            .unwrap_or(u64::MAX)
    }

    /// The seat of the peer that plays `id`, if another does.
    pub fn peer_of(&self, id: EntityId) -> Option<usize> {
        self.links
            .iter()
            .enumerate()
            .find(|(seat, link)| *seat != self.seat && link.entities.contains(&id))
            .map(|(seat, _)| seat)
    }

    /// Another peer joined the session, as the host heard its handshake: seat `seat` plays
    /// `entities`, or else the seat-th character (the default every peer finds by itself);
    /// the answer is what it plays. A seat that left is given again, to the same player or
    /// to nobody else ([`Rollback::known_through`] says where the new holder stands): its
    /// link begins anew as a late joiner's does, but for what the ring's ticks stepped with
    /// (`changes`: a rollback into them steps them as they stepped), and it counts one holder
    /// more ([`Link::epoch`]). A seat that is joined and did not left is refused.
    pub fn peer_joined(
        &mut self,
        seat: usize,
        entities: Option<Vec<EntityId>>,
        world: &World,
    ) -> Result<Vec<EntityId>, String> {
        let Some(link) = self.links.get(seat) else {
            return Err(format!(
                "seat {seat} is no seat of a session of {} peers",
                self.settings.peers
            ));
        };
        if seat == self.seat {
            return Err(format!("seat {seat} is this peer's own"));
        }
        // `joined` stays true after a `Left`: the last packets of a peer that left are taken
        // as any of its packets (a tick stepped on a prediction of them steps again, and the
        // log says so). What is refused is a seat that is joined and did not leave.
        let again = link.joined && link.left;
        if link.joined && !link.left {
            return Err(format!("seat {seat} joined already"));
        }
        let own = match entities {
            Some(own) => {
                check_own(world, &own)?;
                if own.is_empty() {
                    return Err(format!(
                        "seat {seat} plays no character; name its `entities`, or add a \
                         character to the world"
                    ));
                }
                own
            }
            None => default_own(world, seat)?,
        };
        for (other, link) in self.links.iter().enumerate() {
            if other != seat && link.entities.iter().any(|id| own.contains(id)) {
                let taken = link
                    .entities
                    .iter()
                    .find(|id| own.contains(id))
                    .map_or_else(|| "a character".to_owned(), |id| format!("entity {id}"));
                return Err(format!(
                    "seat {seat} would play {taken}, which seat {other} plays; name other \
                     `entities`"
                ));
            }
        }
        let link = self
            .links
            .get_mut(seat)
            .ok_or_else(|| format!("no seat {seat}"))?;
        link.joined = true;
        link.left = false;
        link.entities = own;
        // A holder that comes back is heard again: the word of the one before counts for
        // its frames, never for the new holder's.
        link.said_last = false;
        if again {
            // The new holder's link begins anew: its acknowledgement (a new peer's starts
            // at 0), the hashes it told, where its packets said it stands and its clock, and
            // its repeats. Kept: the records of the ticks the ring still holds, which a
            // rollback into them steps with, as the ticks stepped. The host's transport
            // then says how many holders the seat had ([`Rollback::peer_epoch`]); counted
            // here until it does.
            link.epoch = link.epoch.saturating_add(1);
            link.known_tick = None;
            link.final_tick = None;
            link.acked_tick = None;
            link.confirmed_tick = None;
            link.hashes.clear();
            link.known_clock = None;
            link.seen = None;
            link.rate = 1000;
            link.samples.clear();
            link.heard = None;
            link.held = false;
            link.paced = false;
            link.frame = None;
            link.repeats = 0;
            // The new holder is not heard yet: this peer gives no input until a packet of
            // it says it saw this one ([`Rollback::plays_now`]), as the new holder gives
            // none until it heard this one.
            link.answered = false;
        } else {
            // The seat's first holder, until the host's transport says the relay counts
            // otherwise ([`Rollback::peer_epoch`]).
            link.epoch = link.epoch.max(1);
        }
        Ok(link.entities.clone())
    }

    /// The characters the peer at `seat` plays, once it joined: `None` while it did not, or
    /// left, or is no seat. A transport that hears of a peer twice (a welcome that lists
    /// it, then the news of its joining) tells them apart with this.
    pub fn peer_plays(&self, seat: usize) -> Option<&[EntityId]> {
        let link = self.links.get(seat)?;
        (link.joined && !link.left).then_some(link.entities.as_slice())
    }

    /// Another peer left the session, as the host heard it: nothing more waits for it, and
    /// its characters stand still from the tick after its last word (below). Its seat stays
    /// its holder's: given again to a peer that comes back on it ([`Rollback::peer_joined`]),
    /// as a late join on a seat that was used before.
    ///
    /// `last` is the seat's last word, as a relay says it in its `Left`: the records of the
    /// seat's newest packet to each receiver, as one packet of its holder (what it said last:
    /// the tick it stepped to, the tick its input is final through, its frame), the same for
    /// everybody. It goes through the very checks and the very path of a packet of the
    /// seat's holder ([`Rollback::take_packet`]: the epoch included, and a tick stepped on
    /// another prediction of a record steps again). From then on the link is left, and a
    /// frame of the seat still under way is of no use: refused as a former holder's.
    ///
    /// The word ends with letting go: for every character of the seat, the record of the
    /// tick after the word's `final_tick` is the released record of its newest one (the very
    /// record a peer that catches up gives, [`Rollback::give_empty`]), and the character
    /// stands still on every peer from there on. It comes from the same word on every
    /// survivor, so it is the same tick and the same record everywhere, and it is in the log
    /// as a peer's record is. It is what the server's default does with an absent seat, so
    /// the two kinds of session agree. Until 2026-12-28 the characters kept their last
    /// record: who dropped out while running ran on for ever, and the one who came back said
    /// "every control let go" for the ticks it caught up in, which differed, and was old
    /// news beyond the window.
    ///
    /// Without a relay a host says `None`: the last packets under way are taken as they were
    /// before (a session of the engine's own loses nothing), and the characters keep their
    /// records: a host alone cannot know the tick after which every peer would let go, since
    /// the seat's `final_tick` is what its last packet said, and that packet need not have
    /// reached everybody. Until 2026-12-28 a left peer's last frames were taken as they came,
    /// each survivor on the last record it happened to hold: the two stepped the same tick on
    /// different inputs, never compared it (a left seat's tick is confirmed without asking),
    /// and a peer that came back on the seat desynced on the one it was not.
    pub fn peer_left(&mut self, seat: usize, last: Option<PeerPacket>) -> Result<(), String> {
        let Some(link) = self.links.get(seat) else {
            return Err(format!("seat {seat} is no seat of this session"));
        };
        if seat == self.seat {
            return Err("this peer's own seat leaves with net.leave".into());
        }
        let Some(mut last) = last else {
            self.links
                .get_mut(seat)
                .ok_or_else(|| format!("seat {seat} is no seat of this session"))?
                .left = true;
            return Ok(());
        };
        if !link.joined {
            // A seat that is no seat's yet on this peer (a newcomer's links are made so by
            // its replay), and this peer stepped no tick: the word is kept for the replay's
            // end. After a first tick a word for a seat that never joined stays an error.
            // Until 2026-12-29 the newcomer's replay swallowed it, and the joiner waited for
            // the empty seat for ever.
            if self.tick() == 0
                && let Some(link) = self.links.get_mut(seat)
            {
                link.left_word = Some(last);
                link.left = true;
                return Ok(());
            }
            return Err(format!(
                "seat {seat} did not join, yet left with a last word"
            ));
        }
        // The word is of the seat's holder as this peer knows it; what it acknowledges and
        // confirms is nothing a left seat can say, and what it says of clocks is no
        // measurement between a peer that never heard it and a holder that is gone (a
        // newcomer beside the empty seat takes the word as the survivors made it).
        last.epoch = link.epoch;
        last.ack = self
            .tick()
            .saturating_add(u64::from(self.settings.input_delay_ticks));
        last.confirmed = None;
        last.seen = None;
        // ... and it ends with letting go: the tick after the last one the holder's input is
        // final for, each character on the released record of its newest one. The word
        // carries only what was not acknowledged, and a host that gives the same record again
        // says nothing (no change): a player who changed nothing for a while has none in it.
        // The newest record is the one the word says, else the newest this peer's link kept
        // at or before the final tick (acknowledged by every peer, or the holder would have
        // sent it again, to all), else what the simulation stored at the tick this peer
        // stands, which every survivor stepped on the same records; only then the default.
        // So the record is the same on every survivor.
        let let_go = last.final_tick.saturating_add(1);
        let in_word = |entity: EntityId| -> Option<EntityInput> {
            last.inputs.iter().rev().find_map(|changes| {
                changes
                    .records
                    .iter()
                    .find(|kept| kept.entity == entity)
                    .cloned()
            })
        };
        let kept = |entity: EntityId| -> Option<EntityInput> {
            link.changes
                .range(..=last.final_tick)
                .rev()
                .find_map(|(_, records)| records.iter().find(|kept| kept.entity == entity))
                .cloned()
        };
        let stored = |entity: EntityId| -> Option<EntityInput> {
            self.snapshot(self.tick())
                .and_then(|kept| kept.sim.input(entity).cloned())
                .map(|input| EntityInput {
                    entity,
                    input,
                    look_follows: false,
                })
        };
        let mut letting_go = TickInputs {
            tick: let_go,
            records: Vec::new(),
        };
        for entity in &link.entities {
            let record = in_word(*entity)
                .or_else(|| kept(*entity))
                .or_else(|| stored(*entity))
                .unwrap_or_else(|| EntityInput {
                    entity: *entity,
                    input: Input::default(),
                    look_follows: false,
                });
            letting_go.records.push(record.released());
        }
        letting_go.records.sort_by_key(|record| record.entity);
        // A record of the word above the let-go tick would set the character going again
        // after it let go: the seat said nothing after its final tick that counts.
        last.inputs.retain(|changes| changes.tick < let_go);
        match last
            .inputs
            .binary_search_by_key(&let_go, |changes| changes.tick)
        {
            Ok(at) => {
                if let Some(kept) = last.inputs.get_mut(at) {
                    *kept = letting_go;
                }
            }
            Err(at) => last.inputs.insert(at, letting_go),
        }
        // A packet may carry the records up to its `tick` and the delay; the holder's last
        // packet said its input was final through `final_tick`, so the word says it stood
        // where that reaches. Nothing of a left seat's `tick` is read but this bound.
        last.tick = last
            .tick
            .max(let_go.saturating_sub(1 + u64::from(self.settings.input_delay_ticks)));
        // The let-go is the word's own, and stands whatever the link holds at or above it.
        // A holder that waits a frame samples the tick after its final one again, and its
        // last packet carries that record above what it vouches for (tick 61, final 63, a
        // record of 64): the relay keeps that packet as the seat's newest, so the word has
        // its `frame`. Until 2026-12-29 `take_packet` read the let-go on a survivor that
        // held that record as the sample it had already (`packet.frame > sampled_at` was
        // false) and dropped it, and on one that had not taken the packet as news: the two
        // stepped 64 on other records and never agreed again (the relay's whole test file
        // under load, 1 of 60). What the link kept from the let-go tick on goes before the
        // word is taken; a tick stepped on it is late as any record is, and steps again.
        let link = self
            .links
            .get_mut(seat)
            .ok_or_else(|| format!("seat {seat} is no seat of this session"))?;
        drop(link.changes.split_off(&let_go));
        drop(link.sampled_at.split_off(&let_go));
        // A word the packet's rules refuse (a record of a character nobody plays, a tick
        // beyond the window, a hostile relay's) is refused by every receiver the same way:
        // the seat is gone all the same, and lets go without it, as a seat that left without
        // a word does. Until 2026-12-29 the refusal came back as an error, `left` stayed
        // false, and the pace held every frame for the gone seat for good.
        match self.take_packet(seat, last) {
            Ok(_) => {}
            Err(_why) => {
                self.stats.refused_words = self.stats.refused_words.saturating_add(1);
            }
        }
        let link = self
            .links
            .get_mut(seat)
            .ok_or_else(|| format!("seat {seat} is no seat of this session"))?;
        link.left = true;
        link.said_last = true;
        Ok(())
    }

    /// The tick a peer's input sampled when the simulation is at `tick` is for: the next tick
    /// and the delay.
    pub fn input_tick(&self, tick: u64) -> u64 {
        tick.saturating_add(1 + u64::from(self.settings.input_delay_ticks))
    }

    /// Keeps `record` as this peer's input for its character for the tick `for_tick`
    /// (`sim.input` in a session: the tick the command ran at, plus one and the delay). A
    /// record for a character that is not this peer's is an error. `record` is the record as
    /// the simulation will store it ([`gamecraft_sim::Sim::tidied_input`]), and `base` the one
    /// it would step the tick on without a record.
    pub fn queue_input(
        &mut self,
        for_tick: u64,
        record: EntityInput,
        base: &EntityInput,
    ) -> Result<(), String> {
        let id = record.entity;
        if !self.owns(id) {
            let who = self
                .peer_of(id)
                .map(|seat| format!("peer {seat} plays it"))
                .unwrap_or_else(|| "nobody does: the world's own (its behaviour) moves it".into());
            return Err(format!(
                "entity {id} is not played by this peer (seat {}): {who}. In a session of \
                 peers sim.input drives the characters this peer plays; sim.state's `rollback` \
                 lists them under `own`",
                self.seat
            ));
        }
        // A peer that is behind catches up first: its record of a tick the others passed
        // by more than the rollback window could not be stepped again there.
        let behind = self.behind_present();
        let plays_from = self.plays_behind();
        if behind > plays_from {
            return Err(format!(
                "this peer is {behind} ticks behind the present of the others and catches \
                 up first ({} ticks a frame, without input): its input is taken again from tick \
                 {}, the tick it plays from",
                CATCH_UP_TICKS_PER_FRAME,
                self.tick().saturating_add(behind - plays_from)
            ));
        }
        // A holder that a joined peer did not hear yet lets go until every one did: the
        // others step its characters on the released record meanwhile, and its first real
        // record comes to them within the window.
        let unheard = self.unheard();
        if !unheard.is_empty() {
            let seats: Vec<String> = unheard.iter().map(ToString::to_string).collect();
            return Err(format!(
                "peer{} {} did not hear this holder of seat {} yet: its input is taken \
                 again from the tick every joined peer said it saw (net.state's `rollback` \
                 says who)",
                if unheard.len() > 1 { "s" } else { "" },
                seats.join(", "),
                self.seat
            ));
        }
        self.sampled_through = Some(
            self.sampled_through
                .map_or(for_tick, |kept| kept.max(for_tick)),
        );
        // A record that is what the tick would have anyway (`base`: the record the handler
        // patched, kept for a later tick or stored in the simulation) is no change: the
        // receiver steps the tick on the record of the tick before, as it does without a
        // packet of it. Both are as the simulation stores them, so a record given again
        // while it is held is no change (2026-12-21: kept as given, it differed from the
        // stored one whenever the simulation brought it within its ranges).
        if &record == base {
            return Ok(());
        }
        let tick_changes = self.own_changes.entry(for_tick).or_default();
        match tick_changes.iter_mut().find(|change| change.entity == id) {
            Some(change) => *change = record,
            None => tick_changes.push(record),
        }
        tick_changes.sort_by_key(|change| change.entity);
        Ok(())
    }

    /// The record a further `sim.input` for `id` patches at the tick `tick` (the tick the
    /// simulation is at): the newest this peer kept for a tick still to step, else the one
    /// the simulation stores, as `sim.input` patches it outside a session (its presses
    /// spent by the ticks that ran); `None` when neither exists, and the handler starts from
    /// the character's facing. With an input delay a record kept for a later tick is
    /// the base, as the intent of the player goes on from what they last asked; a press it
    /// carries is still on in it.
    pub fn kept_input(&self, id: EntityId, tick: u64) -> Option<EntityInput> {
        self.own_changes
            .range((tick.saturating_add(1))..)
            .rev()
            .find_map(|(_, changes)| changes.iter().find(|change| change.entity == id))
            .cloned()
    }

    /// Gives the record of tick `tick` for this peer's characters when the host gave none
    /// and the peer is behind the present of the others (`!plays_now`): the record each of
    /// them stores with every control let go ([`Input::released`]), an empty input that is a
    /// real one, sent as any record is. The prediction of a missing record stays the last one
    /// given (the common choice of rollback engines, corrected when the real one comes), but
    /// a peer that catches up gives no input, and without this its last record would be
    /// stepped for good on every peer: its character would go on walking with an input
    /// nobody gave, and nothing would say so. With the empty record the character stands
    /// still on every peer once the record comes, and a peer that stepped those ticks on the
    /// repeat rolls them back (counted `repeats`). The tick is counted `ungiven_ticks`.
    /// The empty record goes for the ticks up to the one a playing host would have sampled
    /// for, `tick` plus the input delay, as a host samples a record ahead: so what the peer
    /// says final is what it gave, and the others never stand further from its records than
    /// the window allows them to roll back. A tick the host sampled for, changed or not, is
    /// left alone, and so is one this peer's packets called final already: a host whose player
    /// changes nothing samples nothing, and its packets vouch for its tick and the delay all
    /// the same. An empty record for such a tick would change a tick the others confirmed and
    /// told the hash of, and the session would call itself parted (2026-12-22). `stored` is
    /// what each of this peer's characters has in the simulation, the
    /// record the tick would step on (a character without one: the way it faces when the tick
    /// steps, `look_follows`).
    pub(crate) fn give_empty(&mut self, tick: u64, stored: &[EntityInput]) {
        let through = tick.saturating_add(u64::from(self.settings.input_delay_ticks));
        if self.sampled_through.is_some_and(|kept| kept >= through) {
            return;
        }
        let first = self
            .sampled_through
            .map_or(0, |kept| kept.saturating_add(1))
            .max(self.vouched_through.saturating_add(1))
            .max(tick);
        self.sampled_through = Some(through);
        if first > through {
            return;
        }
        self.stats.ungiven_ticks = self
            .stats
            .ungiven_ticks
            .saturating_add(through.saturating_sub(first).saturating_add(1));
        for at in first..=through {
            for kept in stored {
                let id = kept.entity;
                if !self.owns(id) {
                    continue;
                }
                // What the tick would step on without a record: the newest record this peer
                // kept for a tick up to it, else what the simulation stores.
                let base = self
                    .own_changes
                    .range(..=at)
                    .rev()
                    .find_map(|(_, changes)| changes.iter().find(|change| change.entity == id));
                let base = base.map_or(kept, |change| change);
                let empty = base.released();
                if &empty == base {
                    // No change to send: the receiver steps the tick on the same record.
                    continue;
                }
                let tick_changes = self.own_changes.entry(at).or_default();
                match tick_changes.iter_mut().find(|change| change.entity == id) {
                    Some(change) => *change = empty,
                    None => tick_changes.push(empty),
                }
                tick_changes.sort_by_key(|change| change.entity);
            }
        }
    }

    /// A packet from the peer `peer` arrived; it is read at the next frame.
    pub fn push_inbox(&mut self, peer: usize, packet: PeerPacket) {
        self.inbox.push((peer, packet));
    }

    /// Bytes came off the link of the peer `peer` that were not a packet at all (the host's
    /// transport refused them before they were read): counted as received and bad, and
    /// nothing else happens.
    pub fn refuse_packet(&mut self) {
        self.stats.packets_received = self.stats.packets_received.saturating_add(1);
        self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
    }

    /// The packets to send since the last look, each with the peer it is for.
    pub fn take_outbox(&mut self) -> Vec<(usize, PeerPacket)> {
        std::mem::take(&mut self.outbox)
    }

    /// Everything the peer knows, as `sim.state` and `net.state` show it (AGENTS.md rule 4).
    pub fn json(&self) -> Value {
        let tick = self.tick();
        let links: Vec<Value> = self
            .links
            .iter()
            .enumerate()
            .map(|(seat, link)| {
                json!({
                    "seat": seat,
                    "joined": link.joined,
                    "left": link.left,
                    // Which holder of the seat this peer knows ([`PeerPacket::epoch`]).
                    "epoch": link.epoch,
                    "entities": link.entities.iter().map(|id| id.0).collect::<Vec<u64>>(),
                    "known_tick": link.known_tick,
                    "final_tick": link.final_tick,
                    "acked_tick": link.acked_tick,
                    "held_of": self.held_of(seat),
                    "confirmed_tick": link.confirmed_tick,
                    "frame": link.frame,
                    "seen": link.seen,
                    "heard": link.heard.is_some(),
                    "heard_this": link.answered,
                    "held": link.held,
                    "paced": link.paced,
                    // Where it is taken to stand (`Rollback::stood`), how far behind this
                    // peer that is (`Rollback::behind`), how many ticks a tick of this one's
                    // clock it stepped over its last packets, and the ticks this peer stepped
                    // on a repeat of its last record that its empty record then rolled back.
                    "stood": self.stood(seat),
                    "behind": self.behind(seat, tick.saturating_add(1)),
                    "rate": link.rate,
                    "repeats": link.repeats,
                })
            })
            .collect();
        let waiting = self.waiting_for(tick.saturating_add(1));
        let pacing = self.pacing_for(tick.saturating_add(1));
        let mut shown = json!({
            "seat": self.seat,
            "epoch": self.epoch,
            "peers": self.settings.peers,
            "input_delay_ticks": self.settings.input_delay_ticks,
            "pace_ticks": self.settings.pace_ticks,
            "window_ticks": ROLLBACK_WINDOW_TICKS,
            "tick": tick,
            "confirmed_tick": self.confirmed_tick(),
            "own": self.own.iter().map(|id| id.0).collect::<Vec<u64>>(),
            "links": links,
            "waiting_for": waiting,
            "pacing_for": pacing,
            "predicted_ticks": self.stats.predicted_ticks,
            "rollbacks": self.stats.rollbacks,
            "resimulated_ticks": self.stats.resimulated_ticks,
            "late_inputs": self.stats.late_inputs,
            "catch_up_ticks": self.stats.catch_up_ticks,
            "ungiven_ticks": self.stats.ungiven_ticks,
            "pace_waits": self.stats.pace_waits,
            "log_kept_to_tick": self.log.last_key_value().map_or(0, |(tick, _)| *tick),
            "last_rollback": self.last_rollback.map(|last| json!({
                "to_tick": last.to_tick,
                "ticks": last.ticks,
            })),
            "hash_checks": self.stats.hash_checks,
            "hash_matched": self.stats.hash_matched,
            "hash_unverified": self.stats.hash_unverified,
            "desync": self.desync.map(|desync| json!({
                "tick": desync.tick,
                "peer": desync.peer,
                "mine": crate::journal::hash_text(desync.mine),
                "theirs": crate::journal::hash_text(desync.theirs),
            })),
            // A record that came beyond the rollback window, said at once (`warning` says
            // it too): the tick is not stepped again, and the peers part at it.
            "beyond_window": self.beyond_window.map(|beyond| json!({
                "tick": beyond.tick,
                "peer": beyond.peer,
                "at_tick": beyond.at_tick,
            })),
            "records_beyond_window": self.stats.records_beyond_window,
            "former_packets": self.stats.former_packets,
            // The rollback a late record asked for and that waits for the step that runs it.
            "asked": self.asked.map(|asked| json!({
                "tick": asked.tick,
                "peer": asked.peer,
            })),
            // What is wrong or worth acting on, in a sentence; `null` when nothing is.
            "warning": self.warning(),
            "frame": self.frames,
            "clock": self.clock(),
            "frames": self.stats.frames,
            "packets_sent": self.stats.packets_sent,
            "packets_received": self.stats.packets_received,
            "bad_packets": self.stats.bad_packets,
            "stale_packets": self.stats.stale_packets,
            "stale_told": self.stats.stale_told,
            "refused_words": self.stats.refused_words,
            "holders": self.holders(),
        });
        if let Some(fields) = shown.as_object_mut() {
            fields.insert(
                "unserved_records".into(),
                json!(self.stats.unserved_records),
            );
            fields.insert("broken_word".into(), json!(self.stats.broken_word));
            fields.insert("forgotten_through".into(), json!(self.forgotten_through));
            if let Some(unserved) = &self.unserved {
                fields.insert("unserved".into(), json!(unserved));
            }
            fields.insert(
                "refused_kept_words".into(),
                json!(self.stats.refused_kept_words),
            );
            if let Some(why) = &self.kept_word_error {
                fields.insert("kept_word_error".into(), json!(why));
            }
        }
        shown
    }

    /// The sentence an agent can act on (AGENTS.md rule 4): this peer parted from another
    /// (a desync, or a record that came beyond the rollback window), this peer giving no
    /// input while it is behind, a peer whose records were repeated because it gave none, a
    /// peer waited for by the pace; `None` when the session steps as it should.
    pub fn warning(&self) -> Option<String> {
        let tick = self.tick();
        if let Some(desync) = self.desync {
            return Some(format!(
                "this peer parted from peer {}: at tick {} its state hash is {} and the \
                 peer's is {}. A session of peers cannot repair that (its peers are equals: no \
                 one holds the truth), and every tick after it is another world on each; \
                 net.state's `desync` keeps the first one. net.leave ends the session; a peer \
                 of another build, or a bug in the engine's determinism, is the cause",
                desync.peer,
                desync.tick,
                crate::journal::hash_text(desync.mine),
                crate::journal::hash_text(desync.theirs)
            ));
        }
        if let Some(beyond) = self.beyond_window {
            return Some(format!(
                "a record of peer {} for tick {} came when this peer stood at tick {}, {} \
                 ticks past it: beyond the rollback window of {} ticks, so the tick is not \
                 stepped again and the peers part there (the state hash of the tick says so \
                 once it is confirmed; net.state's `beyond_window` keeps the first one). The \
                 barrier keeps every record within the window on a link a session steps on, so \
                 this peer is not the same build as the other, or the engine has a bug: \
                 net.leave ends the session",
                beyond.peer,
                beyond.tick,
                beyond.at_tick,
                beyond.at_tick.saturating_sub(beyond.tick),
                ROLLBACK_WINDOW_TICKS
            ));
        }
        if self.stats.ungiven_ticks > 0 {
            let behind = self.behind_present();
            let how = if behind == u64::MAX {
                "not known how many".to_owned()
            } else {
                behind.to_string()
            };
            if !self.plays_now() {
                return Some(format!(
                    "this peer is {how} behind the present of the others and catches up without \
                     input: it has given the empty record for {} tick(s) so far (the controls let \
                     go: its characters stand still on every peer), and its player's input is \
                     refused until it is within {}. A host falls behind when \
                     its frames are long (a page on a software adapter, a background tab) beside \
                     peers that step on regardless: with the session's pace (pace_ticks, {} \
                     here) they wait for it instead, so it never falls behind (net.open {{pace: \
                     N}} sets it, 2 by default)",
                    self.stats.ungiven_ticks,
                    self.plays_behind(),
                    self.settings.pace_ticks,
                ));
            }
            return Some(format!(
                "this peer was behind the present of the others and gave the empty record for \
                 {} tick(s) (the controls let go: its player's input was let go for them, and its \
                 characters stood still on every peer). It caught up; a host falls behind when \
                 its frames are long (a page on a software adapter, a background tab) beside \
                 peers that step on: they wait for it with the session's pace (pace_ticks, {} \
                 here; net.open {{pace: N}} sets it)",
                self.stats.ungiven_ticks, self.settings.pace_ticks,
            ));
        }
        for (seat, link) in self.links.iter().enumerate() {
            if seat == self.seat || !link.joined || link.left {
                continue;
            }
            if link.repeats > 0 {
                return Some(format!(
                    "peer {seat} gave no input for {} ticks this peer stepped on a repeat of \
                     its last record (it fell behind the present and caught up): its real \
                     records came and rolled them back. It stands {} ticks behind as its \
                     packets say; this peer waited {} frames for it by the pace. Peers that \
                     keep the pace never fall behind: net.open {{pace: N}} sets it ({} \
                     here)",
                    link.repeats,
                    self.behind(seat, tick.saturating_add(1)),
                    self.stats.pace_waits,
                    self.settings.pace_ticks,
                ));
            }
        }
        if self.stats.pace_waits > 0 && !self.pacing_for(tick.saturating_add(1)).is_empty() {
            let peers = self.pacing_for(tick.saturating_add(1));
            return Some(format!(
                "this peer waits: it stands more than the pace ({}) ahead of peer{} {}; the \
                 session plays at that peer's pace ({} frames waited so far). A peer that \
                 steps less often than this one is waited for, not run from, so its input is \
                 never let go; net.open {{pace: 0}} steps on regardless",
                self.settings.pace_ticks,
                if peers.len() > 1 { "s" } else { "" },
                peers
                    .iter()
                    .map(|seat| seat.to_string())
                    .collect::<Vec<String>>()
                    .join(", "),
                self.stats.pace_waits,
            ));
        }
        if let Some(unserved) = &self.unserved {
            return Some(format!(
                "a packet to a seat could not be filled: {unserved}. The seat's packet vouches \
                 for nothing above the gap; the game of this peer steps on."
            ));
        }
        if let Some(why) = &self.kept_word_error {
            return Some(format!(
                "{why}. The seat is left and nothing waits for it; at most the tick its \
                 characters let go on is not the survivors'. The join stands."
            ));
        }
        None
    }

    /// Reads the inbox: every packet is checked whole before anything of it is taken, and a
    /// bad one is counted and dropped, never a panic. A late record that differs from what
    /// its tick stepped with asks for a rollback ([`Rollback::asked`]), and the request
    /// stands until the rollback runs: a step whose frame the barrier refuses keeps it
    /// ([`Rollback::before_step`]), since the packets that follow repeat the record, which is
    /// then no longer new, and nothing would ask again.
    fn read_inbox(&mut self) {
        let inbox = std::mem::take(&mut self.inbox);
        for (peer, packet) in inbox {
            self.stats.packets_received = self.stats.packets_received.saturating_add(1);
            match self.take_packet(peer, packet) {
                Ok(Stale::Yes) => {
                    self.stats.stale_packets = self.stats.stale_packets.saturating_add(1);
                }
                Ok(Stale::Former) => {
                    self.stats.former_packets = self.stats.former_packets.saturating_add(1);
                }
                Ok(Stale::No) => {}
                Err(_) => {
                    self.stats.bad_packets = self.stats.bad_packets.saturating_add(1);
                }
            }
        }
    }

    /// The inbox is read and nothing steps (`sim.step {ticks: 0}`): the rollback a late
    /// record asked for, if one waits, for the step that steps again.
    pub(crate) fn read(&mut self) -> Option<Asked> {
        self.read_inbox();
        self.asked
    }

    /// Reads one packet. Every check comes before anything is taken. `Ok` tells whether the
    /// packet was stale (a newer one came first: its tick, acknowledgement and confirmation
    /// are older than what this peer holds, and are not taken; its records are, those this
    /// peer lacks). A record for a tick already stepped, within the rollback window, that
    /// differs from what the tick stepped with asks for a rollback ([`Rollback::asked`]);
    /// one beyond the window is said ([`Rollback::beyond_window`]).
    fn take_packet(&mut self, peer: usize, packet: PeerPacket) -> Result<Stale, String> {
        if peer == self.seat {
            return Err("a peer's own packet came back to it".into());
        }
        let tick = self.tick();
        let Some(link) = self.links.get(peer) else {
            return Err(format!("seat {peer} is no seat of this session"));
        };
        if !link.joined {
            return Err(format!("seat {peer} did not join, yet sent a packet"));
        }
        // A packet of the seat's former holder: the seat was given again, and what the one
        // before it sent is still under way (the relay forwards what it is given). It says
        // the seat, and not the holder: nothing of it is taken, counted, or taken for the
        // new one. The records of such a packet that came before the seat was given again
        // were taken as a left peer's last ones are (the tick steps again on them, and the
        // log says so), and the ticks the new holder replays to were stepped with them.
        if packet.epoch != link.epoch || (link.left && link.said_last) {
            return Ok(Stale::Former);
        }
        // A packet of a tick a newer packet covered is stale: what it says of the sender
        // is older than what this peer holds. Its records are taken all the same: frames
        // that arrive out of order (a relay's jitter) make the older one carry ticks the
        // newer one does not repeat, and a tick stepped on a prediction of them is repaired
        // by the rollback it asks for, not left wrong.
        let stale = link.known_tick.is_some_and(|known| packet.tick <= known);
        if packet.inputs.len() as u64 > MAX_INPUT_TICKS_PER_PACKET {
            return Err(format!(
                "the packet carries {} ticks of input; at most {MAX_INPUT_TICKS_PER_PACKET}",
                packet.inputs.len()
            ));
        }
        // The sender holds the records this peer kept for the ticks to come too (its
        // acknowledgement reaches this peer's input delay), but nothing beyond.
        if packet.ack > tick.saturating_add(1 + u64::from(self.settings.input_delay_ticks)) {
            return Err(format!(
                "the packet acknowledges tick {}, and this peer stepped to {tick}",
                packet.ack
            ));
        }
        let mut last: Option<u64> = None;
        for changes in &packet.inputs {
            // A peer sends the records it kept for the ticks to come too (its own input
            // delay), at most as far as its delay reaches.
            if changes.tick
                > packet
                    .tick
                    .saturating_add(1 + u64::from(self.settings.input_delay_ticks))
            {
                return Err(format!(
                    "the packet carries tick {} and says it stepped to {}",
                    changes.tick, packet.tick
                ));
            }
            if changes.tick == 0 {
                return Err("the packet carries tick 0, which no input is for".into());
            }
            if let Some(previous) = last
                && changes.tick <= previous
            {
                return Err(format!(
                    "the packet carries tick {} after {}",
                    changes.tick, previous
                ));
            }
            last = Some(changes.tick);
            let mut seen: Vec<EntityId> = Vec::new();
            for record in &changes.records {
                if !link.entities.contains(&record.entity) {
                    return Err(format!(
                        "the packet carries the record of entity {}, which seat {peer} does \
                         not play",
                        record.entity
                    ));
                }
                if seen.contains(&record.entity) {
                    return Err(format!(
                        "the packet carries the record of entity {} twice for tick {}",
                        record.entity, changes.tick
                    ));
                }
                seen.push(record.entity);
            }
        }
        if let Some(confirmed) = packet.confirmed
            && confirmed.tick > packet.tick
        {
            return Err(format!(
                "the packet confirms tick {} and says it stepped to {}",
                confirmed.tick, packet.tick
            ));
        }
        if let Some(seen) = packet.seen
            && seen > self.clock()
        {
            return Err(format!(
                "the packet says the peer saw clock {seen} of this peer, which stands at {}",
                self.clock()
            ));
        }
        // Every check passed: the packet is taken. News is what lies above the highest final
        // tick taken from the seat BEFORE this packet: a cut packet (tick 607, final 585)
        // keeps records back for the next one, which brings 586 to 607; taken against the
        // packet's tick they lay below it, were dropped without a word, and acknowledged all
        // the same, and the peers parted silently (every late join after 2026-12-29's byte
        // budget). A record sampled again lies above the final tick by contract, so it is
        // news as before.
        let since = link.final_tick.unwrap_or(0);
        let mut taken: Vec<(u64, Vec<EntityInput>)> = Vec::new();
        let mut repeats: u64 = 0;
        // The ticks a record came for beyond the window, and not what the tick stepped
        // with: said once the loop is done (`held` is read in its next turn).
        let mut beyond: Vec<u64> = Vec::new();
        let oldest = self.oldest_tick();
        let hashes_from = tick.saturating_sub(HASH_KEEP_TICKS);
        let now = (
            self.clock(),
            packet.tick,
            packet.seen.map(|seen| self.clock().saturating_sub(seen)),
        );
        // What the link holds, read while the packet is gone through (the snapshots it
        // asks for borrow the whole rollback); the link is changed once that is done.
        let held = self
            .links
            .get(peer)
            .ok_or_else(|| format!("no seat {peer}"))?;
        for changes in packet.inputs {
            // A record this peer holds already (a packet repeats what was not acknowledged)
            // changes nothing, unless the peer sampled the tick again meanwhile and says
            // another record for it, in a later packet than the one that set it: a peer
            // that waits a frame (by the pace or at the window) samples the tick its host
            // aims at twice, and what it says last is what it steps with. An older packet
            // that arrives after it (a link's jitter) says the first sample again, and does
            // not put it back. One for a tick already stepped, not held, is late: it counts,
            // and when it differs from what the tick stepped with it asks for a rollback.
            // What the tick stepped with is the record the simulation stored once it
            // stepped; a character whose record was never written stepped idle, and any
            // record come for it differs from that. So it is for a tick that stepped on a
            // record the peer sampled first and then again: what it stepped with is what the
            // tick stored, the sample or the repeat before it.
            let resampled = held
                .changes
                .get(&changes.tick)
                .is_some_and(|kept| *kept != changes.records)
                && held
                    .sampled_at
                    .get(&changes.tick)
                    .is_none_or(|sampled| packet.frame > *sampled);
            // News: a tick above what was final from the seat before this packet and not held,
            // a record sampled again, or a record at or below that final tick for a tick not
            // held that differs from what the tick stepped with: the sender broke its word
            // (it vouched there were none), and that is said, never dropped in silence.
            let breaks_word = changes.tick <= since
                && !held.changes.contains_key(&changes.tick)
                && self.differs_from_log(changes.tick, &changes.records);
            let new = (changes.tick > since && !held.changes.contains_key(&changes.tick))
                || resampled
                || breaks_word;
            if breaks_word {
                self.stats.broken_word = self.stats.broken_word.saturating_add(1);
            }
            // A record for a tick the ring no longer resimulates from is beyond the
            // budget: it is not a late input, whatever it says.
            if new && changes.tick <= tick {
                if tick - changes.tick < RESIM_BUDGET_TICKS {
                    // A late input within the window (counted; whether it differs from what
                    // the tick stepped with is asked of the tick's held records once they
                    // are taken, below).
                    self.stats.late_inputs = self
                        .stats
                        .late_inputs
                        .saturating_add(u64::try_from(changes.records.len()).unwrap_or(u64::MAX));
                    // The world the tick stepped from: the snapshot of the tick before it,
                    // which the ring holds as long as the tick is within the budget.
                    let before = self.snapshot(changes.tick.saturating_sub(1));
                    if let Some(kept) = self.snapshot(changes.tick) {
                        let differs = changes.records.iter().any(|record| {
                            // As the tick stepped it: a look that follows the character's
                            // facing is the one of that world.
                            let stepped = before.map_or_else(
                                || record.input.clone(),
                                |before| stepped_in(before.sim.world(), record),
                            );
                            kept.sim
                                .input(record.entity)
                                .is_none_or(|input| *input != stepped)
                        });
                        // The record with every control let go came for a tick this peer
                        // stepped on the peer's last record: the peer was behind and gave
                        // none for it (it gives the empty record then), and this peer
                        // stepped the repeat as the player's own. Every tick from the
                        // record's to this peer's was stepped on the repeat, and is stepped
                        // again.
                        let released = changes.records.iter().any(|record| {
                            record.input.is_idle()
                                && kept
                                    .sim
                                    .input(record.entity)
                                    .is_some_and(|input| !input.is_idle())
                        });
                        if differs && released {
                            repeats = repeats.saturating_add(tick - changes.tick + 1);
                        }
                    }
                } else if self.differs_from_log(changes.tick, &changes.records) {
                    // Beyond the window: the ring no longer resimulates from the tick, so
                    // the record is not a late input. It is kept (the peer is acknowledged
                    // for it), the tick is not stepped again, and the peers part at it: said
                    // at once ([`Rollback::missed`]), and not only by the hash of the tick
                    // once it is confirmed.
                    beyond.push(changes.tick);
                }
            }
            if new {
                taken.push((changes.tick, changes.records));
            }
        }
        for missed in beyond {
            self.missed(missed, peer, tick);
        }
        let confirmed = packet.confirmed;
        let late: Vec<u64> = taken
            .iter()
            .map(|(kept, _)| *kept)
            .filter(|kept| *kept <= tick && tick - *kept < RESIM_BUDGET_TICKS)
            .collect();
        {
            let link = self
                .links
                .get_mut(peer)
                .ok_or_else(|| format!("no seat {peer}"))?;
            for (kept, records) in taken {
                link.changes.insert(kept, records);
                link.sampled_at.insert(kept, packet.frame);
            }
            link.repeats = link.repeats.saturating_add(repeats);
        }
        // What the tick holds now, this packet's records included, is what a rollback would
        // step it with: if it differs from what the tick stepped with, the rollback is asked
        // for until it runs; if a record sampled again is what the tick stepped with after
        // all, the ask of that tick is withdrawn.
        for at in late {
            if self.held_differs(at) {
                let asked = self.asked.map_or(Asked { tick: at, peer }, |kept| {
                    if at < kept.tick {
                        Asked { tick: at, peer }
                    } else {
                        kept
                    }
                });
                self.asked = Some(asked);
            } else if self.asked.is_some_and(|kept| kept.tick == at) {
                self.asked = None;
            }
        }
        let holders = self.holders();
        let link = self
            .links
            .get_mut(peer)
            .ok_or_else(|| format!("no seat {peer}"))?;
        // What the peer steps per tick of this one, from every well-formed packet (a peer
        // that stands still sends packets that say so too), over its last packets: a peer
        // that waited meanwhile stepped little, and one that keeps up a tick a tick. A
        // packet that shows it stepped less than half a tick per tick of this one's clock,
        // over the stall's ticks of it (a peer that stopped steps none at all), says at once
        // that it is not coming, and the window starts again. An older packet that arrives after a newer one (a link's jitter) is no
        // sample.
        if link.samples.back().is_none_or(|last| now.1 >= last.1) {
            if let Some(last) = link.samples.back()
                && now.0.saturating_sub(last.0) >= RATE_STALL_TICKS
                && now.1.saturating_sub(last.1) * 2 < now.0.saturating_sub(last.0)
            {
                link.samples.clear();
                link.rate = 0;
            }
            link.samples.push_back(now);
            while link.samples.len() > RATE_WINDOW_PACKETS {
                link.samples.pop_front();
            }
            if let (Some(from), Some(to)) = (link.samples.front(), link.samples.back())
                && to.0 - from.0 >= RATE_MIN_TICKS
            {
                // At most a tick a tick: a burst of a catch-up is not a peer that steps
                // faster than this one.
                let rate = (to.1 - from.1) * 1000 / (to.0 - from.0);
                link.rate = i64::try_from(rate).unwrap_or(1000).min(1000);
            }
        }
        // The final tick and the acknowledgement only go up: a cut packet of a newer tick
        // can say a lower final tick than an older uncut one, and a stale packet's final tick
        // is the sender's word all the same.
        let final_tick = link
            .final_tick
            .map_or(packet.final_tick, |kept| kept.max(packet.final_tick));
        let acked_tick = link
            .acked_tick
            .map_or(packet.ack, |kept| kept.max(packet.ack));
        link.final_tick = Some(final_tick);
        link.acked_tick = Some(acked_tick);
        if !stale {
            link.known_tick = Some(packet.tick);
            if let Some(confirmed) = confirmed {
                link.confirmed_tick = Some(confirmed.tick);
            }
        }
        // What the packet says of the sender itself, stale or not: a peer that waits steps
        // no tick and its packets of one tick are stale, but each says what it saw of this
        // one's clock (`seen`: the round trip) and whether it waits, and the link must follow
        // the newest (a stale one kept, the round trip grew by every frame the other waited,
        // and the waiting peer was credited with hundreds of ticks).
        if link.frame.is_none_or(|frame| packet.frame >= frame) {
            link.known_clock = Some(packet.clock);
            link.seen = packet.seen;
            link.held = packet.held;
            link.paced = packet.paced;
            link.frame = Some(packet.frame);
        }
        // The peer heard this holder: its packet says it saw this peer's clock at or past
        // the one this peer had when it became the seat's holder.
        if self.since_clock == 0 || packet.seen.is_some_and(|seen| seen >= self.since_clock) {
            link.answered = true;
        }
        if let Some(confirmed) = confirmed {
            // A told hash is a word about the tick under the holders the teller counted. Told
            // under fewer than this peer counts, a seat was given again since (this peer heard
            // of it and the teller did not): the ticks above that seat's head may change, and
            // the word is no word about them, as the former holder's packets are none (counted
            // so, not kept). Told under more: this peer did not hear of a giving again yet; the
            // word is kept with its count and compared once this peer counts the same, and its
            // own hashes of the ticks above that head were withdrawn by then ([`Rollback::known_through`]).
            // The word's holders are those the teller counted when it confirmed it
            // ([`PeerPacket::holders`]), not those it counts now: a newcomer on a head
            // below ticks the survivors confirmed changes those ticks, and a word of them
            // confirmed before it came is a word about a world without its input. A packet of
            // an older build says 0, and is refused by the protocol's version before it is
            // read: 0 is fewer than any peer counts, so nothing is compared.
            let word_holders = packet.holders;
            if word_holders < holders {
                self.stats.stale_told = self.stats.stale_told.saturating_add(1);
            } else {
                let told = Told {
                    hash: confirmed.hash,
                    holders: word_holders,
                };
                // The newest packet's hash of a tick is the one that stands: a peer tells the
                // tick again after a rollback changed it. A stale packet's is older than one
                // that came, and fills a gap only.
                let hashes = &mut link.hashes;
                if stale {
                    hashes.entry(confirmed.tick).or_insert(told);
                } else {
                    hashes.insert(confirmed.tick, told);
                }
            }
        }
        link.changes.retain(|kept, _| *kept > oldest);
        link.sampled_at.retain(|kept, _| *kept > oldest);
        link.hashes.retain(|kept, _| *kept >= hashes_from);
        Ok(if stale { Stale::Yes } else { Stale::No })
    }

    /// A record came for `tick` when this peer stood at `at_tick`, the window past it, and it
    /// is not what the tick stepped with ([`BeyondWindow`]): the first one is kept, every
    /// one is counted, and a rollback that waited for the tick is not asked for any more (it
    /// could not run: `prepare` says the same when an ask outlives the window).
    fn missed(&mut self, tick: u64, peer: usize, at_tick: u64) {
        let beyond = BeyondWindow {
            tick,
            peer,
            at_tick,
        };
        self.beyond_window = Some(self.beyond_window.unwrap_or(beyond));
        self.stats.records_beyond_window = self.stats.records_beyond_window.saturating_add(1);
        if self.asked.is_some_and(|kept| kept.tick == tick) {
            self.asked = None;
        }
    }

    /// Whether a record any peer holds for the tick `tick` (as its packets said it, those
    /// this peer keeps in its links) differs from what the tick stepped with, as the ring
    /// holds it. `false` for a tick the ring no longer holds.
    fn held_differs(&self, tick: u64) -> bool {
        let Some(kept) = self.snapshot(tick) else {
            return false;
        };
        let before = self.snapshot(tick.saturating_sub(1));
        for link in &self.links {
            for record in link.changes.get(&tick).into_iter().flatten() {
                let stepped = before.map_or_else(
                    || record.input.clone(),
                    |before| stepped_in(before.sim.world(), record),
                );
                if kept
                    .sim
                    .input(record.entity)
                    .is_none_or(|input| *input != stepped)
                {
                    return true;
                }
            }
        }
        false
    }

    /// Whether `records`, come for the tick `tick` the ring no longer holds, differ from
    /// what the tick stepped with, as the log and what is kept of the last ticks say it
    /// ([`Rollback::stepped_with`]).
    fn differs_from_log(&self, tick: u64, records: &[EntityInput]) -> bool {
        records.iter().any(|record| {
            self.stepped_with(tick, record.entity)
                .is_none_or(|stepped| !same_as_stepped(record, &stepped))
        })
    }

    /// The record `entity` stepped the tick `tick` with: its own of that tick, else the
    /// newest it stepped with at a tick before, within a packet's worth of ticks back (a
    /// record left out of a tick means "the same as the tick before"). `None` when none is
    /// kept: the character stepped idle, and any record differs from that.
    fn stepped_with(&self, tick: u64, entity: EntityId) -> Option<EntityInput> {
        let from = tick.saturating_sub(MAX_INPUT_TICKS_PER_PACKET);
        (from..=tick).rev().find_map(|at| {
            let records = self.log.get(&at).or_else(|| self.stepped.get(&at))?;
            records
                .iter()
                .find(|record| record.entity == entity)
                .cloned()
        })
    }

    /// The newest tick every peer's input is final for ([`Rollback::final_tick`]), over the
    /// peers that joined and did not leave; tick 0 while one did not join yet.
    fn final_to(&self) -> u64 {
        let mut confirmed = u64::MAX;
        for seat in 0..self.links.len() {
            let Some(link) = self.links.get(seat) else {
                continue;
            };
            if seat == self.seat || link.left {
                continue;
            }
            if !link.joined {
                return 0;
            }
            confirmed = confirmed.min(self.final_tick(seat));
        }
        confirmed
    }

    /// How many ticks this peer is behind the present of the others: where the peer that
    /// lags most is taken to stand ([`Rollback::stood`]), the least over the peers that
    /// joined, did not leave and said where they stand, less this peer's tick. The same
    /// measure as the pace's ([`Rollback::pacing_for`]), so a peer the pace keeps at the
    /// session's pace is never behind the present: counted from the packets alone, a peer
    /// that keeps up over a link with a delay would stand that delay behind the other, and
    /// catch up without input while the other waits for it. A peer that joined and sent
    /// nothing yet stands at the tick the session started from, which puts nobody behind it,
    /// unless this peer joined late: then where it stands is not known yet, and this peer is
    /// behind until its first packet says. A peer that is behind by more than
    /// [`CATCH_UP_BEHIND_TICKS`] catches up before it plays ([`Rollback::catch_up_ticks`]).
    pub fn behind_present(&self) -> u64 {
        let tick = self.tick();
        let mut present: Option<u64> = None;
        for seat in 0..self.links.len() {
            if !self.joined(seat) {
                continue;
            }
            // Before a packet of a peer said what it saw of this one (`seen`), where it
            // stands is not known: the pace does not hold for it either
            // ([`Rollback::pacing_for`]), and this peer is not taken for behind it. Nor
            // behind a peer that waits: its packet says it holds (`held`), for this one as
            // often as not (the pace: a slow peer three behind one that waits for it is not
            // behind a present that moves on; its records come while the other stands).
            if !self.joined_late
                && self
                    .links
                    .get(seat)
                    .is_some_and(|link| link.seen.is_none() || self.holds_now(link))
            {
                continue;
            }
            match self.stood(seat) {
                Some(stood) => present = Some(present.map_or(stood, |kept| kept.min(stood))),
                None if self.joined_late => return u64::MAX,
                None => present = Some(present.unwrap_or(0)),
            }
        }
        present.map_or(0, |present| present.saturating_sub(tick))
    }

    /// Whether this peer gives input this frame: not while it is behind the present by more
    /// than [`CATCH_UP_BEHIND_TICKS`], when it catches up first ([`Rollback::queue_input`]
    /// refuses it there); and not while a joined peer did not hear this holder yet
    /// ([`Rollback::unheard`]): it lets go until then, so the others step its characters on
    /// the released record, and its first real record is no older than the rollback window
    /// when it comes.
    pub fn plays_now(&self) -> bool {
        self.behind_present() <= self.plays_behind() && self.unheard().is_empty()
    }

    /// The joined peers that did not hear this holder yet: no packet of theirs said it saw
    /// this peer's clock at or past the one it had when it became the seat's holder
    /// ([`Link::answered`]). Until every one did, this holder plays no input
    /// ([`Rollback::plays_now`], [`Rollback::queue_input`]): a peer that comes back on its
    /// seat replays while the others step on, and a first record of its catch-up would come
    /// to them beyond the window; letting go ([`Rollback::give_empty`]) says what they step.
    pub fn unheard(&self) -> Vec<usize> {
        self.links
            .iter()
            .enumerate()
            .filter(|(seat, link)| *seat != self.seat && self.joined(*seat) && !link.answered)
            .map(|(seat, _)| seat)
            .collect()
    }

    /// How far behind the present this peer still gives its input
    /// ([`CATCH_UP_BEHIND_TICKS`], [`PACED_BEHIND_TICKS`] with a pace).
    fn plays_behind(&self) -> u64 {
        if self.settings.pace_ticks > 0 {
            PACED_BEHIND_TICKS
        } else {
            CATCH_UP_BEHIND_TICKS
        }
    }

    /// The ticks this peer steps this frame to catch up with the present, beyond the one it
    /// steps anyway: up to [`CATCH_UP_TICKS_PER_FRAME`] while it is behind by more than
    /// [`CATCH_UP_BEHIND_TICKS`]; none once it plays from there, and none while no packet of
    /// a peer said yet where it stands (the barrier holds this peer until one does). The
    /// step of those ticks is on the records the others sent of them: a peer that is behind
    /// holds them (the others kept them, and are held by the barrier while it catches up).
    pub fn catch_up_ticks(&self) -> u64 {
        let behind = self.behind_present();
        if behind == u64::MAX {
            // Where the others stand is not known yet (no packet came): the barrier holds
            // this peer until one does.
            return 0;
        }
        let due = behind
            .saturating_sub(CATCH_UP_BEHIND_TICKS)
            .min(CATCH_UP_TICKS_PER_FRAME);
        catch_up_within(
            self.lowest_final_of_others(),
            ROLLBACK_WINDOW_TICKS,
            self.tick(),
            due,
        )
    }

    /// How many ticks the peer furthest behind stands behind `tick`: over the peers that
    /// joined and did not leave, the most of [`Rollback::behind`]. A host that paces itself
    /// steps nothing while it is more than the session's pace ahead so
    /// ([`Rollback::pacing_for`]), so a slow peer is waited for and never falls behind the
    /// present: beside a peer that steps on regardless it would, and its input would be let
    /// go while it catches up.
    pub fn furthest_behind(&self, tick: u64) -> u64 {
        let mut behind = 0;
        for seat in 0..self.links.len() {
            if seat == self.seat {
                continue;
            }
            behind = behind.max(self.behind(seat, tick));
        }
        behind
    }

    /// The peers this peer stands more than the session's pace ahead of at `tick`: a frame
    /// steps nothing while there is one. Empty with no pace, and for a peer that is behind,
    /// left, whose place is not measured yet (no round trip of packets: where its packets say
    /// it stands is then behind by the link's delay, which would have every peer wait for
    /// every other at the start, so the window decides as it always did), or that waits
    /// itself ([`PeerPacket::held`]: a peer that waits is not coming, and is not slow).
    pub fn pacing_for(&self, tick: u64) -> Vec<usize> {
        let pace = u64::from(self.settings.pace_ticks);
        if pace == 0 {
            return Vec::new();
        }
        (0..self.links.len())
            .filter(|seat| {
                *seat != self.seat
                    && self.links.get(*seat).is_some_and(|link| {
                        link.joined && !link.left && link.seen.is_some() && !self.holds_now(link)
                    })
                    && self.behind(*seat, tick) > pace
            })
            .collect()
    }

    /// The tick the peer `seat` is taken to stand at now: the newest tick its packets said
    /// it stepped to, and what it stepped since its packet travelled. The round trip is
    /// measured in the clock ([`Rollback::clock`]: what the peer last saw of this one,
    /// [`PeerPacket::seen`]), half of it rounded up is the link's delay, and the peer is
    /// credited with its rate's share of that ([`Link::rate`]: what it stepped per tick of
    /// this one's clock over its last packets). A peer that keeps up stepped a tick a tick,
    /// and is taken to stand the delay on; one that steps less often, a page on a software
    /// adapter that bursts and then stands still, is credited with what it bursts, and its
    /// packet says the rest; one that waits the frame out says so ([`Link::held`]) and stands
    /// where its packet says. So two peers that keep up never stand behind each other,
    /// whatever the link's delay (counted from the packets alone, each stood the delay behind
    /// the other, and two peers pacing themselves at two ticks stepped one frame in two over
    /// a relay of three), and a peer that waited is not taken further ahead than it is while
    /// the other waits for it. Until the peer saw the clock of this peer there is no round
    /// trip, and its packet's tick stands. `None` for this peer's own seat, a seat that did
    /// not join or left, and a peer that joined and sent nothing yet: where it stands is not
    /// known from its packets, whatever a relay's welcome said, and the barrier holds this
    /// peer for it as it always did.
    /// Whether the peer of `link` waits now, as its newest packet says ([`PeerPacket::held`])
    /// while that packet is younger than a round trip: its clock is at least the one of this
    /// peer it last saw. An older packet said it of a frame gone by (the peer's packets may
    /// be lost), and the peer is taken to step on as its rate says.
    fn holds_now(&self, link: &Link) -> bool {
        link.paced
            && link
                .known_clock
                .zip(link.seen)
                .is_some_and(|(known_clock, seen)| known_clock >= seen)
    }

    fn stood(&self, seat: usize) -> Option<u64> {
        let link = self.links.get(seat)?;
        if seat == self.seat || !link.joined || link.left {
            return None;
        }
        let known = link.known_tick?;
        let round = link
            .seen
            .map_or(0, |seen| self.clock().saturating_sub(seen));
        if self.holds_now(link) {
            // The peer's newest packet said it waits the frame out: it is not coming, and
            // stands where the packet says (a peer held by the pace for a slow one would
            // else be taken a delay further ahead, and the slow one for behind the present
            // while the other waits for it).
            Some(known)
        } else if round > 0 {
            // What the peer stepped since its packet: half the round trip (the link's
            // delay) at its rate. The round trip is the average of what its last packets
            // measured, in whole ticks of this one's clock, rounded to the nearest tick: what
            // a peer that steps whole ticks stepped. Not what it may have stepped since the
            // round trip was last measured (a packet lost): a peer the pace holds steps
            // nothing meanwhile, and credited with a round trip more it is taken further
            // ahead than it stands, so this one runs that far ahead of it and it falls behind
            // the present (a page over a lossy relay did, and the other gave an empty record).
            let rate = u64::try_from(link.rate.max(0)).unwrap_or(0);
            let measured: Vec<u64> = link
                .samples
                .iter()
                .filter_map(|(_, _, round)| *round)
                .collect();
            let travelled = if measured.is_empty() {
                0
            } else {
                let count = u128::try_from(measured.len()).unwrap_or(1);
                let sum: u64 = measured.iter().sum();
                // (sum / count) * rate / 2000, rounded half up.
                let numer = u128::from(sum) * u128::from(rate);
                let denom = 2 * count * 1000;
                u64::try_from((numer + denom / 2) / denom).unwrap_or(0)
            };
            let place = known.saturating_add(travelled);
            // What it stepped since is credited up to where its packets would have to say
            // it stands ([`CREDIT_AHEAD_TICKS`]).
            let said = known.max(self.tick().saturating_add(CREDIT_AHEAD_TICKS));
            Some(place.min(said))
        } else {
            Some(known)
        }
    }

    /// How many ticks the peer `seat` stands behind `tick`: `tick` less where it is taken to
    /// stand ([`Rollback::stood`]). A peer that joined and sent nothing yet stands at the
    /// tick the session started from, unless this peer joined late: then where it stands is
    /// not known yet, and the answer is `u64::MAX` until its first packet says.
    fn behind(&self, seat: usize, tick: u64) -> u64 {
        if !self.joined(seat) {
            return 0;
        }
        match self.stood(seat) {
            Some(stood) => tick.saturating_sub(stood),
            None if self.joined_late => u64::MAX,
            None => tick,
        }
    }

    /// Whether the seat is another peer's of this session that joined and did not leave.
    fn joined(&self, seat: usize) -> bool {
        seat != self.seat
            && self
                .links
                .get(seat)
                .is_some_and(|link| link.joined && !link.left)
    }

    /// Notes a comparison of this peer's hash `mine` of `tick` with `theirs` of `peer`.
    fn compared(&mut self, tick: u64, peer: usize, mine: u64, theirs: u64) {
        self.stats.hash_checks = self.stats.hash_checks.saturating_add(1);
        if mine == theirs {
            self.stats.hash_matched = self.stats.hash_matched.saturating_add(1);
            return;
        }
        if self.desync.is_none() {
            self.desync = Some(Desync {
                tick,
                peer,
                mine,
                theirs,
            });
        }
    }

    /// This peer's clock: the ticks of time its frames took since the session's first tick,
    /// as its host said them with `sim.step {frame_ticks}` (one a frame unless said). The
    /// time of the session as this host counts it, whether it steps or waits, and the same
    /// for every host (a page that frames twice a second says thirty a frame): the round trip
    /// of a link is measured in it ([`PeerPacket::clock`], [`PeerPacket::seen`]).
    pub fn clock(&self) -> u64 {
        self.clock_ticks
    }

    /// The tick of the oldest snapshot kept.
    fn oldest_tick(&self) -> u64 {
        self.ring.front().map_or(0, |kept| kept.tick)
    }

    /// The snapshot of `tick`, while the ring holds it.
    fn snapshot(&self, tick: u64) -> Option<&Snapshot> {
        self.ring.iter().find(|kept| kept.tick == tick)
    }

    /// The state hash of `tick` as this peer stepped it, from the cache or the snapshot;
    /// `None` for a tick the ring no longer holds and the cache forgot.
    pub fn hash_of_tick(&self, tick: u64) -> Option<u64> {
        if let Some(hash) = self.hashes.get(&tick) {
            return Some(*hash);
        }
        self.snapshot(tick).map(|kept| kept.sim.state_hash())
    }

    /// What is kept of `tick`, to put back (a clone, which becomes the running one). `None`
    /// for a tick the ring no longer holds.
    fn snapshot_clone(&self, tick: u64) -> Option<Snapshot> {
        self.snapshot(tick).cloned()
    }

    /// The state hash of `tick`, from the cache or the snapshot; `None` for a tick the ring
    /// no longer holds and the cache forgot.
    fn hash_of(&mut self, tick: u64) -> Option<u64> {
        if let Some(hash) = self.hashes.get(&tick) {
            return Some(*hash);
        }
        let hash = self.snapshot(tick).map(|kept| kept.sim.state_hash())?;
        self.hashes.insert(tick, hash);
        Some(hash)
    }

    /// Forgets what no rollback can need again: the records of ticks before the oldest
    /// snapshot, and the hashes older than a second.
    fn forget_before(&mut self, tick: u64) {
        let oldest = self.oldest_tick();
        // A peer's own records are sent again from what each peer acknowledged, and a
        // late joiner asks for the ones after its head before its acknowledgements come:
        // they are kept from the oldest acknowledgement of a joined peer and for
        // `KEEP_OWN_TICKS` whatever came, never longer than `KEEP_UNACKED_TICKS`.
        let asked_from = self
            .links
            .iter()
            .enumerate()
            .filter(|(seat, link)| *seat != self.seat && link.joined && !link.left)
            .map(|(_, link)| link.acked_tick.unwrap_or(0))
            .min()
            .unwrap_or(u64::MAX);
        let own_from = asked_from
            .min(tick.saturating_sub(KEEP_OWN_TICKS))
            .max(tick.saturating_sub(KEEP_UNACKED_TICKS));
        // The tick through which this peer's own records were forgotten, kept as a number:
        // a record that was there and is gone is a gap a packet would vouch over, while a
        // tick the player gave no record for is none. Counted from what was really let go
        // (until 2026-12-29 the gap was taken from the keeping bound, and a seat whose
        // acknowledgement lay further back than that was served a packet over a gap in
        // silence: every late join after 1500 ticks ended on another hash).
        if self
            .own_changes
            .first_key_value()
            .is_some_and(|(kept, _)| *kept <= own_from)
        {
            self.forgotten_through = self.forgotten_through.max(own_from);
        }
        self.own_changes.retain(|kept, _| *kept > own_from);
        self.stepped.retain(|kept, _| *kept >= oldest);
        for link in &mut self.links {
            link.changes.retain(|kept, _| *kept > oldest);
            link.sampled_at.retain(|kept, _| *kept > oldest);
            let hashes_from = tick.saturating_sub(HASH_KEEP_TICKS);
            link.hashes.retain(|kept, _| *kept >= hashes_from);
        }
        let hashes_from = tick.saturating_sub(HASH_KEEP_TICKS);
        self.hashes.retain(|kept, _| *kept >= hashes_from);
    }

    /// Before tick `tick` steps: the inbox is read and the barrier is checked. `Err` names the
    /// peers a step waits for (the inbox was read all the same, and a rollback a late record
    /// of it asked for waits for the step that runs: [`Rollback::asked`]); `Ok(Some(asked))`
    /// asks for a rollback to its tick first (the snapshot of the tick before is put back and
    /// the ticks since stepped again).
    pub(crate) fn before_step(&mut self, tick: u64) -> Result<Option<Asked>, CommandError> {
        self.read_inbox();
        let waiting = self.waiting_for(tick);
        if !waiting.is_empty() {
            let peers: Vec<String> = waiting
                .iter()
                .map(|seat| {
                    let link = self.links.get(*seat);
                    // A peer that joined and sent nothing yet is final for tick 0.
                    let final_tick = link
                        .filter(|link| link.joined)
                        .map(|_| self.final_tick(*seat));
                    match final_tick {
                        Some(final_tick) => format!(
                            "peer {seat} (its inputs are final to tick {final_tick}, {} of \
                             {ROLLBACK_WINDOW_TICKS} ticks back)",
                            tick.saturating_sub(final_tick)
                        ),
                        None => format!("peer {seat} (not joined)"),
                    }
                })
                .collect();
            return Err(CommandError::Failed(format!(
                "this peer is at tick {} and waits for {}: no step goes further than the \
                 rollback window of {ROLLBACK_WINDOW_TICKS} ticks; the peer's packets come \
                 with the next frames (sim.step again), or net.leave ends the session",
                tick.saturating_sub(1),
                peers.join(", ")
            )));
        }
        Ok(self.asked)
    }

    /// The records of `tick` to write before it steps: this peer's own and every peer's that
    /// came, in id order ([`TickInputs::records`], as every peer keeps a tick whatever its own
    /// seat: a late joiner's log was another's with the own records first). A peer whose input
    /// for the tick is not known predicts: nothing is written.
    pub(crate) fn inputs_for(&self, tick: u64) -> Vec<EntityInput> {
        let mut out: Vec<EntityInput> = Vec::new();
        if let Some(own) = self.own_changes.get(&tick) {
            out.extend(own.iter().cloned());
        }
        for link in &self.links {
            if let Some(changes) = link.changes.get(&tick) {
                out.extend(changes.iter().cloned());
            }
        }
        out.sort_by_key(|record| record.entity);
        out
    }

    /// Whether the tick about to step is predicted for some peer.
    pub(crate) fn is_predicted(&self, tick: u64) -> bool {
        self.links.iter().enumerate().any(|(seat, link)| {
            seat != self.seat
                && link.joined
                && !link.left
                && self.final_tick(seat) < tick
                && !link.changes.contains_key(&tick)
        })
    }

    /// A rollback to `from` was asked: the snapshots of `from` on go, and their hashes.
    pub(crate) fn begin_rollback(&mut self, from: u64) {
        // The ticks from `from` on step again with every record held for them: the ask of
        // one of them ran.
        self.asked = None;
        self.ring.retain(|kept| kept.tick < from);
        self.stepped.retain(|kept, _| *kept < from);
        self.hashes.retain(|tick, _| *tick < from);
        for link in &mut self.links {
            link.hashes.retain(|tick, _| *tick < from);
        }
        if let Some(confirmed) = self.confirmed
            && confirmed.tick >= from
        {
            self.confirmed = None;
        }
        self.stats.rollbacks = self.stats.rollbacks.saturating_add(1);
    }

    /// A tick stepped again during a rollback or a late join's replay: what is kept of it is
    /// kept again, with what it stepped with.
    pub(crate) fn stepped_again(
        &mut self,
        tick: u64,
        sim: &Sim,
        pending_vars: &[String],
        inputs: &[EntityInput],
    ) {
        self.ring.push_back(Snapshot {
            tick,
            sim: sim.clone(),
            pending_vars: pending_vars.to_vec(),
        });
        self.trim_ring();
        self.note_stepped(tick, inputs);
    }

    /// Ends a rollback that stepped `from..=to` again.
    pub(crate) fn end_rollback(&mut self, from: u64, to: u64) {
        let ticks = to.saturating_sub(from).saturating_add(1);
        self.stats.resimulated_ticks = self.stats.resimulated_ticks.saturating_add(ticks);
        self.last_rollback = Some(Resimulation {
            to_tick: from,
            ticks,
        });
    }

    /// After `tick` stepped (or, with `stepped` false, after the inbox was read alone): the
    /// snapshot is taken, the confirmed tick is hashed and compared, and the packets go out.
    pub(crate) fn after_step(
        &mut self,
        tick: u64,
        sim: &Sim,
        pending_vars: &[String],
        inputs: &[EntityInput],
    ) {
        self.ring.push_back(Snapshot {
            tick,
            sim: sim.clone(),
            pending_vars: pending_vars.to_vec(),
        });
        self.trim_ring();
        self.note_stepped(tick, inputs);
        self.stats.frames = self.stats.frames.saturating_add(1);
        self.settle(tick);
    }

    /// The packets go out without a step (`sim.step {ticks: 0}`).
    pub(crate) fn after_no_step(&mut self) {
        let tick = self.tick();
        self.settle(tick);
    }

    /// The confirmed tick is hashed, compared with what the peers told, and the packets go
    /// out.
    fn settle(&mut self, tick: u64) {
        self.forget_before(tick);
        // The newest tick every peer's input is known for: a peer that joined and sent
        // nothing yet is known to tick 0, the state every peer started from; one that sent
        // is known through its input delay ([`Rollback::final_tick`]).
        let mut confirmed = self.final_to().min(tick);
        // A rollback still asked for ([`Rollback::asked`]) makes every tick from its own on
        // able to change: none of them is confirmed, hashed, told or compared before it ran,
        // or a peer would be told a hash that the rollback is about to change.
        if let Some(asked) = self.asked {
            confirmed = confirmed.min(
                self.confirmed
                    .map_or(0, |kept| kept.tick.max(asked.tick.saturating_sub(1))),
            );
        }
        // Every tick the confirmed tick moved over is hashed: after a lost packet the tick
        // jumps, and a tick skipped would be a tick a parting peer is not found at.
        let from = self.confirmed.map_or(0, |kept| kept.tick.saturating_add(1));
        for tick in from..=confirmed {
            let Some(hash) = self.hash_of(tick) else {
                continue;
            };
            self.confirmed = Some(ConfirmedHash { tick, hash });
            self.confirmed_under = self.holders();
            // The tick is final: what it stepped with is kept for a peer that joins late. The
            // last time it stepped: a tick can be confirmed, and then stepped again on a
            // record that came after all the same (a peer's last packets, arriving once it
            // left and nothing waits for it), and the log says what it stepped with then.
            // Until 2026-12-28 the first entry stayed, and a late joiner's replay of such a
            // log ended on another hash than the peer that served it.
            if log_keeps(tick)
                && let Some(records) = self.stepped.get(&tick)
            {
                self.log.insert(tick, records.clone());
            }
        }
        // What the peers told of a tick every peer's input is final for is compared with
        // this peer's hash of it, as it stands now: a late input of this frame rolled the
        // tick back before this, and a hash told of a tick a rollback still changes waits
        // (the peer that told it tells it again once it stepped the tick again).
        let holders = self.holders();
        for peer in 0..self.links.len() {
            let told: Vec<(u64, Told)> = self
                .links
                .get(peer)
                .map(|link| {
                    link.hashes
                        .iter()
                        .map(|(kept, told)| (*kept, *told))
                        .collect()
                })
                .unwrap_or_default();
            for (kept, word) in told {
                if kept > confirmed {
                    continue;
                }
                // Told under other holders than this peer counts now, it waits: told under
                // more, this peer has not heard of a giving again yet, and the ticks above
                // that head are not final for it until it does.
                if word.holders != holders {
                    continue;
                }
                let Some(mine) = self.hash_of(kept) else {
                    continue;
                };
                if let Some(link) = self.links.get_mut(peer) {
                    link.hashes.remove(&kept);
                }
                self.compared(kept, peer, mine, word.hash);
            }
        }
        // A peer's hash of a tick this peer no longer holds is late, not wrong.
        let keep: Vec<Vec<u64>> = self
            .links
            .iter()
            .map(|link| {
                link.hashes
                    .keys()
                    .copied()
                    .filter(|kept| {
                        self.snapshot(*kept).is_some()
                            || self.hashes.contains_key(kept)
                            || *kept > tick
                    })
                    .collect()
            })
            .collect();
        let unverified: u64 = self
            .links
            .iter()
            .zip(&keep)
            .filter(|(link, _)| link.joined)
            .map(|(link, keep)| link.hashes.len().saturating_sub(keep.len()) as u64)
            .sum();
        for (link, keep) in self.links.iter_mut().zip(keep) {
            link.hashes.retain(|kept, _| keep.contains(kept));
        }
        self.stats.hash_unverified = self.stats.hash_unverified.saturating_add(unverified);
    }

    /// Builds a packet for every joined peer, of the state now: the tick `tick` completed,
    /// the records kept for the ticks not acknowledged and the newest confirmed hash. The
    /// records go in oldest first, as many as fit in [`PACKET_RECORDS_BYTES`] and
    /// [`MAX_INPUT_TICKS_PER_PACKET`]; what does not fit goes in the next packet, and the
    /// packet's `final_tick` is the last tick it really vouches for. Until 2026-12-29 the
    /// newest 128 ticks went in whatever their size: a record is some 450 bytes of JSON, so a
    /// peer with more than about 35 unacknowledged changed ticks built a packet over the
    /// frame cap every frame, the relay refused it every frame, and that seat heard nothing
    /// for ever while the others waited for it. A tick whose records alone do not fit is an
    /// error that says so; the packets of the other seats go out all the same, and the first
    /// error is given back at the end.
    fn send_packets(&mut self, tick: u64) -> Result<(), String> {
        let horizon = tick.saturating_add(u64::from(self.settings.input_delay_ticks));
        let paced = !self.pacing_for(tick.saturating_add(1)).is_empty();
        let held = paced || !self.waiting_for(tick.saturating_add(1)).is_empty();
        // A peer that waits this frame samples the tick its host aims at again before
        // it steps (the tick after `tick`, less the input delay): that record is final
        // only once it steps, so a frame that waits vouches for one tick less than it
        // sampled through.
        let uncut = if held {
            horizon
        } else {
            self.sampled_through.unwrap_or(0).max(horizon)
        };
        let mut first_error: Option<String> = None;
        for peer in 0..self.links.len() {
            if peer == self.seat {
                continue;
            }
            let Some(link) = self.links.get(peer) else {
                continue;
            };
            if !link.joined || link.left {
                continue;
            }
            let acked = link.acked_tick.unwrap_or(0);
            // The records of the ticks the peer has not acknowledged, oldest first: those of
            // the ticks to come too, kept by this peer's input delay, so that they are known
            // before their tick. A record left out is read as "no change" by the receiver, so
            // it must be the newest ones that wait for the next packet, never the oldest.
            let newest = self
                .own_changes
                .last_key_value()
                .map_or(tick, |(kept, _)| *kept);
            let mut inputs: Vec<TickInputs> = Vec::new();
            let mut bytes = 0_usize;
            // The last tick the packet vouches for: the tick before the first record left out.
            let mut vouched = uncut;
            let from = acked.saturating_add(1);
            if from <= self.forgotten_through {
                // This peer forgot the records of the ticks from `from` through
                // `forgotten_through`: the packet would start after a gap and vouch over it,
                // and the receiver would read the gap as "no change" and part silently.
                // The fault of this seat (said in `net.state`, and a warning), never a stop of
                // this peer's own game: the packet to it vouches for nothing above the gap.
                self.stats.unserved_records = self.stats.unserved_records.saturating_add(1);
                self.unserved = Some(format!(
                    "the records of ticks {from}..={} are not kept any more (the peer forgot \
                     its own through {}), so the packet to seat {peer} cannot carry them",
                    self.forgotten_through, self.forgotten_through
                ));
                vouched = vouched.min(from.saturating_sub(1));
            } else if from <= newest {
                for (kept, records) in self.own_changes.range(from..=newest) {
                    let changes = TickInputs {
                        tick: *kept,
                        records: records.clone(),
                    };
                    let size = serde_json::to_vec(&changes)
                        .map_or(usize::MAX, |bytes| bytes.len())
                        .saturating_add(1);
                    if size > PACKET_RECORDS_BYTES {
                        // No packet could carry this tick: said once, the other seats' packets
                        // go out all the same, and this one vouches for no tick it left out.
                        first_error = first_error.or_else(|| {
                            Some(format!(
                                "the records of tick {kept} take {size} bytes, more than a \
                                 packet carries ({PACKET_RECORDS_BYTES})"
                            ))
                        });
                        vouched = vouched.min(kept.saturating_sub(1));
                        break;
                    }
                    if bytes.saturating_add(size) > PACKET_RECORDS_BYTES
                        || inputs.len() as u64 >= MAX_INPUT_TICKS_PER_PACKET
                    {
                        vouched = vouched.min(kept.saturating_sub(1));
                        break;
                    }
                    bytes = bytes.saturating_add(size);
                    inputs.push(changes);
                }
            }
            // A packet that left records out vouches for no tick it carries no record of.
            let final_tick = vouched.min(uncut);
            self.vouched_through = self.vouched_through.max(final_tick);
            self.outbox.push((
                peer,
                PeerPacket {
                    tick,
                    epoch: self.epoch,
                    final_tick,
                    held,
                    paced,
                    frame: self.frames,
                    clock: self.clock(),
                    seen: link.known_clock,
                    waited: self.held_frames,
                    ack: self.held_of(peer),
                    inputs,
                    confirmed: self.confirmed,
                    holders: self.confirmed_under,
                },
            ));
            self.stats.packets_sent = self.stats.packets_sent.saturating_add(1);
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// The tick a peer's input is delayed by, in a sentence.
fn count_predicted(rollback: &mut Rollback) {
    rollback.stats.predicted_ticks = rollback.stats.predicted_ticks.saturating_add(1);
}

/// Reads the inbox before anything else in a `sim.step` of a session of peers, and rolls back
/// when a late input differs from what was stepped: the snapshot before the tick is put back
/// and the ticks since step again, without the host's notes (`play_cmds::step_one_tick`), with
/// the events of the frame as every peer runs them. `step` tells whether a tick steps after
/// this (`ticks: 1`): then a peer beyond the window is an error that names it.
pub(crate) fn prepare(
    session: &mut Session,
    ticks: u64,
    frame_ticks: u64,
) -> Result<(), CommandError> {
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.frames = rollback.frames.saturating_add(1);
        // The clock counts the frame's time once the session runs (its first tick stepped):
        // the hosts' clocks must start together, or each takes the other for hundreds of
        // ticks ahead (a page that waited for its peer to join did).
        if rollback.tick() > 0 {
            rollback.clock_ticks = rollback.clock_ticks.saturating_add(frame_ticks);
        }
        // The frame this peer waits in is not one it could step in, and its packets say so
        // ([`PeerPacket::waited`]): by the pace, or at the window. A host that waits for the
        // session to start, before its first tick, lives no time of the session.
        let next = rollback.tick().saturating_add(1);
        let held_now = rollback.tick() > 0
            && (!rollback.pacing_for(next).is_empty() || !rollback.waiting_for(next).is_empty());
        if held_now {
            rollback.held_frames = rollback.held_frames.saturating_add(1);
        }
    }
    let present = session
        .rollback
        .as_ref()
        .map_or(0, |rollback| rollback.tick());
    // A frame of no tick reads what came and steps the ticks it is at again when a late
    // record asked for it, as a frame that steps does: a host that holds at a tick (a page
    // with `?ticks=`) corrects its world there too.
    let asked = match session.rollback.as_mut() {
        Some(rollback) => {
            if ticks > 0 {
                rollback.before_step(present.saturating_add(1))?
            } else {
                rollback.read()
            }
        }
        None => return Ok(()),
    };
    let Some(Asked {
        tick: from,
        peer: seat,
    }) = asked.filter(|asked| asked.tick > 0)
    else {
        // The packets of the frame go out before its tick steps: each says the tick completed
        // and carries the records kept for the ticks to come, so that a peer on a short link
        // knows them before it steps them (GGPO's `RunFrame` sends before it advances).
        if let Some(rollback) = session.rollback.as_mut() {
            rollback
                .send_packets(present)
                .map_err(CommandError::Failed)?;
        }
        return Ok(());
    };
    if present.saturating_sub(from) >= RESIM_BUDGET_TICKS {
        // Said as a record beyond the window is ([`Rollback::missed`]): the tick is not
        // stepped again, and the ask is not made again.
        if let Some(rollback) = session.rollback.as_mut() {
            rollback.missed(from, seat, present);
        }
        let why = CommandError::Failed(format!(
            "a late input of peer {seat} for tick {from} is {} ticks behind tick {present}, \
             beyond the resimulation budget of {RESIM_BUDGET_TICKS}: the rollback window was \
             passed (docs/design/rollback.md)",
            present.saturating_sub(from)
        ));
        if ticks == 0 {
            if let Some(rollback) = session.rollback.as_mut() {
                rollback
                    .send_packets(present)
                    .map_err(CommandError::Failed)?;
            }
            return Ok(());
        }
        return Err(why);
    }
    let Some(snapshot) = session
        .rollback
        .as_ref()
        .and_then(|rollback| rollback.snapshot_clone(from - 1))
    else {
        return Err(CommandError::Failed(format!(
            "the snapshot before tick {from} is not kept: the rollback window was passed \
             (docs/design/rollback.md)"
        )));
    };
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.begin_rollback(from);
    }
    session.restore_turn(snapshot.sim);
    session.play_mut().pending_vars = snapshot.pending_vars;
    // A step that fails half way cannot leave the ring and the simulation apart: the run's
    // transaction puts the simulation back, and the session ends.
    let outcome = resimulate(session, from, present);
    if outcome.is_err() {
        session.rollback = None;
        return outcome.map_err(|e| {
            CommandError::Failed(format!(
                "{e}; the session of peers ended (net.open or net.join to start another)"
            ))
        });
    }
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.end_rollback(from, present);
    }
    // The packets of the frame go out before its tick steps: each says the tick completed
    // and carries the records kept for the ticks to come, so that a peer on a short link
    // knows them before it steps them (GGPO's `RunFrame` sends before it advances).
    if let Some(rollback) = session.rollback.as_mut() {
        rollback
            .send_packets(present)
            .map_err(CommandError::Failed)?;
    }
    Ok(())
}

/// Steps `from..=to` again, as the first pass stepped them: for each tick the `var` events of
/// the tick before, a fresh budget for the scripts, the records of the tick, the tick, and
/// what comes after a tick in the world.
fn resimulate(session: &mut Session, from: u64, to: u64) -> Result<(), CommandError> {
    for tick in from..=to {
        triggers::run_pending(session, tick.saturating_sub(1))?;
        session.play_mut().script_operations = None;
        let inputs = session
            .rollback
            .as_ref()
            .map(|rollback| rollback.inputs_for(tick))
            .unwrap_or_default();
        let inputs = write_inputs(session, &inputs)?;
        crate::play_cmds::step_one_tick(session, false, &mut Vec::new())?;
        let pending_vars = std::mem::take(&mut session.play_mut().pending_vars);
        let sim = session
            .live()
            .ok_or_else(|| CommandError::Failed("the simulation vanished under a rollback".into()))?
            .clone();
        if let Some(rollback) = session.rollback.as_mut() {
            rollback.stepped_again(tick, &sim, &pending_vars, &inputs);
        }
        session.play_mut().pending_vars = pending_vars;
    }
    Ok(())
}

/// The frame of a session of peers after [`prepare`]: one tick (`docs/design/rollback.md`,
/// *The frame loop*), none when `ticks` is 0 (the confirmed tick is hashed, compared, and the
/// packets sent), and the ticks of a catch-up with the present when more
/// ([`Rollback::catch_up_ticks`]): each on the records the others sent of it, and the last
/// ones dropped when the barrier says wait half way. A peer that stands more than the
/// session's pace ahead of another steps nothing and waits ([`Rollback::pacing_for`]): the
/// frame reads and sends as one of `ticks: 0`, and counts `pace_waits`. A peer that is
/// behind the present gives the empty record for the ticks it steps without input
/// ([`Rollback::give_empty`]). `shots` collects what the launchers fired, for the answer.
pub(crate) fn frame(
    session: &mut Session,
    ticks: u64,
    shots: &mut Vec<gamecraft_sim::Shots>,
) -> Result<(), CommandError> {
    if session.rollback.is_none() {
        return Err(CommandError::Failed(
            "this session plays alone; net.open opens a session of peers".into(),
        ));
    }
    if ticks == 0 {
        let Some(rollback) = session.rollback.as_mut() else {
            return Ok(());
        };
        rollback.after_no_step();
        return Ok(());
    }
    let mut stepped = 0;
    for _ in 0..ticks {
        let next = {
            let Some(rollback) = session.rollback.as_ref() else {
                break;
            };
            let next = rollback.tick().saturating_add(1);
            // The barrier holds for every tick of a catch-up too: a tick that waits for a
            // peer is not stepped; the frame ends there. The pace ends the frame at a tick
            // this peer would stand more than it ahead of a peer.
            if !rollback.waiting_for(next).is_empty() || !rollback.pacing_for(next).is_empty() {
                break;
            }
            next
        };
        stepped += 1;
        // A peer that is behind the present catches up without input: the tick gets the
        // record with the controls let go, a real one, for each of its characters.
        let catches_up = {
            let Some(rollback) = session.rollback.as_ref() else {
                break;
            };
            !rollback.plays_now()
        };
        if catches_up {
            // What each of its characters has in the simulation, the record the tick would
            // step on: a character without a record looks where it faces when the tick
            // steps.
            let sim = session.live();
            let stored: Vec<EntityInput> = {
                let Some(rollback) = session.rollback.as_ref() else {
                    break;
                };
                rollback
                    .own()
                    .iter()
                    .map(|id| {
                        let Some(input) = sim.and_then(|sim| sim.input(*id).cloned()) else {
                            return EntityInput {
                                entity: *id,
                                input: Input::default(),
                                look_follows: true,
                            };
                        };
                        EntityInput {
                            entity: *id,
                            input,
                            look_follows: false,
                        }
                    })
                    .collect()
            };
            if let Some(rollback) = session.rollback.as_mut() {
                rollback.give_empty(next, &stored);
            }
        }
        let (inputs, predicted) = {
            let Some(rollback) = session.rollback.as_ref() else {
                break;
            };
            (rollback.inputs_for(next), rollback.is_predicted(next))
        };
        let inputs = write_inputs(session, &inputs)?;
        crate::play_cmds::step_one_tick(session, true, shots)?;
        let pending_vars = std::mem::take(&mut session.play_mut().pending_vars);
        let Some(sim) = session.live() else {
            return Err(CommandError::Failed(
                "the simulation vanished under a step".into(),
            ));
        };
        let snapshot = sim.clone();
        let Some(rollback) = session.rollback.as_mut() else {
            break;
        };
        if predicted {
            count_predicted(rollback);
        }
        rollback.after_step(next, &snapshot, &pending_vars, &inputs);
        session.play_mut().pending_vars = pending_vars;
    }
    if stepped > 1
        && let Some(rollback) = session.rollback.as_mut()
    {
        // The ticks of a catch-up beyond the one a frame steps anyway.
        rollback.stats.catch_up_ticks = rollback.stats.catch_up_ticks.saturating_add(stepped - 1);
    }
    if stepped == 0 {
        let Some(rollback) = session.rollback.as_mut() else {
            return Ok(());
        };
        let next = rollback.tick().saturating_add(1);
        if !rollback.pacing_for(next).is_empty() {
            rollback.last_pacing = Some(rollback.frames);
            // The pace held the whole frame: the confirmed tick is settled and the packets
            // of the frame went out in `prepare` already, as for a frame of `ticks: 0`.
            rollback.stats.pace_waits = rollback.stats.pace_waits.saturating_add(1);
            rollback.after_no_step();
        }
    }
    Ok(())
}

/// The replay of a peer that joins a running session late ([`Session::rollback_catch_up`]):
/// `inputs` are the records of the confirmed ticks a peer that was there from the start holds
/// ([`Rollback::log_since`]) and `head` the newest confirmed tick with its state hash. Every
/// tick from 1 to the head's is stepped with them, as a rollback steps a tick again (the
/// notes off: the picture's is not made for ticks nobody saw), and the state hash of the last
/// must be the head's, or nothing of it stands: the simulation is put back to tick 0 and the
/// error names both hashes. The peer then knows the others' inputs through the head's tick.
pub(crate) fn catch_up(
    session: &mut Session,
    inputs: Vec<TickInputs>,
    head: ConfirmedHash,
) -> Result<(), String> {
    let Some(rollback) = session.rollback.as_mut() else {
        return Err(
            "this host is in no session of peers; net.join {url, seat, peers} joins one, and a \
             late join's snapshot is replayed then"
                .into(),
        );
    };
    let at = rollback.tick();
    if at != 0 {
        return Err(format!(
            "this peer is at tick {at}: a late join's snapshot is replayed from tick 0, where \
             every peer starts; sim.stop, sim.start, then net.join again"
        ));
    }
    rollback.late_join_open()?;
    if head.tick == 0 {
        // Nothing ran yet: the peer stands where every peer stands.
        return Ok(());
    }
    // The shape of the log, before anything steps: ticks in order, none beyond the head.
    let mut last: Option<u64> = None;
    for changes in &inputs {
        if changes.tick == 0 {
            return Err("the snapshot carries tick 0, which no input is for".into());
        }
        if changes.tick > head.tick {
            return Err(format!(
                "the snapshot carries tick {}, beyond the confirmed tick {} it says it \
                 ends on",
                changes.tick, head.tick
            ));
        }
        if let Some(previous) = last
            && changes.tick <= previous
        {
            return Err(format!(
                "the snapshot carries tick {} after {previous}",
                changes.tick
            ));
        }
        last = Some(changes.tick);
    }
    let by_tick: BTreeMap<u64, Vec<EntityInput>> = inputs
        .into_iter()
        .map(|changes| (changes.tick, changes.records))
        .collect();
    // Where a replay that is refused puts the simulation back: the state of tick 0.
    let start = session
        .rollback
        .as_ref()
        .and_then(|rollback| rollback.ring.front().cloned());
    // The ticks step as a step's handler steps them, nested in a command
    // ([`Session::nested`]): what the triggers and scripts of a tick emit is not refused by
    // the gate of a session of peers (a tick runs alike on every peer) and is not journaled as
    // sent from outside. Stepped from outside any command, the replay refused every world
    // command a script emitted (2026-12-21: Kindle Isle's judge sets its clock's variable
    // every sixth tick, and a late joiner stood on another hash from the first of those
    // ticks while the ticks before them matched).
    session.nested(|session| -> Result<(), String> {
        for tick in 1..=head.tick {
            triggers::run_pending(session, tick.saturating_sub(1))
                .map_err(|e| format!("the `var` events before tick {tick} did not run: {e}"))?;
            session.play_mut().script_operations = None;
            let records = by_tick.get(&tick).cloned().unwrap_or_default();
            let records = write_inputs(session, &records).map_err(|e| {
                format!(
                    "the snapshot's record of tick {tick} is refused by the simulation: {e}; the \
                     peers are not the same build or the same world"
                )
            })?;
            crate::play_cmds::step_one_tick(session, false, &mut Vec::new())
                .map_err(|e| format!("tick {tick} did not step again: {e}"))?;
            let pending_vars = std::mem::take(&mut session.play_mut().pending_vars);
            let Some(sim) = session.live() else {
                return Err("the simulation vanished under the replay".into());
            };
            let sim = sim.clone();
            if let Some(rollback) = session.rollback.as_mut() {
                rollback.stepped_again(tick, &sim, &pending_vars, &records);
            }
            session.play_mut().pending_vars = pending_vars;
        }
        Ok(())
    })?;
    let hash = session.live().map(Sim::state_hash);
    if hash != Some(head.hash) {
        if let (Some(rollback), Some(start)) = (session.rollback.as_mut(), start) {
            rollback.ring.clear();
            rollback.ring.push_back(start.clone());
            rollback.stepped.clear();
            session.restore_turn(start.sim);
            session.play_mut().pending_vars = start.pending_vars;
        }
        return Err(format!(
            "the snapshot ends on tick {} with the state hash {}, and the records it \
             carried reach {} on this peer: the peers are not the same world or the same \
             build, or the records were changed on the way; nothing of it was stepped here",
            head.tick,
            crate::journal::hash_text(head.hash),
            hash.map_or("no hash".to_owned(), crate::journal::hash_text)
        ));
    }
    if let Some(rollback) = session.rollback.as_mut() {
        rollback.caught_up(head);
        rollback.kept_replayed(&by_tick);
    }
    Ok(())
}

/// What a command sent to a session of peers is refused for, before it runs: a command that
/// changes the world or acts on the moment would run here and not on the other peers, and
/// they would part (AGENTS.md rule 3). What every peer runs alike is not refused: `sim.step`
/// with its frame, `sim.input` (the records travel), the reads, and what a trigger's or a
/// script's command does inside a tick (nested, not gated). `sim.stop` ends the session.
pub(crate) fn gate(
    command: &str,
    scope: crate::spec::Scope,
    rollback: &Rollback,
) -> Result<(), CommandError> {
    use crate::rights::{Right, right_of};
    let seat = rollback.seat();
    match right_of(command, scope) {
        Right::GameMaster => Err(CommandError::Failed(format!(
            "{command}: this world plays in a session of peers (this host is peer {seat}), \
             whose peers exchange input records only, so a change made here would not reach \
             them and they would part; net.leave first, or have a trigger or a script make \
             the change inside a tick, which every peer runs alike \
             (docs/design/rollback.md, Limits and open)"
        ))),
        Right::Own if command != "sim.input" => Err(CommandError::Failed(format!(
            "{command}: a session of peers carries input records only (sim.input), and \
             {command} acts on the moment, which the other peers would not see; put it in the \
             record instead, or net.leave first (docs/design/rollback.md, Limits and open)"
        ))),
        Right::Host if command == "sim.load" => Err(CommandError::Failed(
            "sim.load: a session of peers steps one world, tick by tick, from where every \
             peer started; a load would put this peer somewhere the others are not. net.leave \
             first"
                .into(),
        )),
        _ => Ok(()),
    }
}

/// The record `record` as a tick steps it from `world`, the running world as the tick
/// starts: one whose look follows the character's facing takes it there, as `sim.input` takes
/// the facing of a character without a record; any other is as it is. Every peer steps a tick
/// from the same world, so the look is the same on every peer, and it is the one a session
/// alone stores that gives the record at the tick. The facing of a character nobody moved is
/// its document's; a seat turns it as its machine turns.
fn stepped_in(world: &World, record: &EntityInput) -> Input {
    if !record.look_follows {
        return record.input.clone();
    }
    let facing = world
        .entity(record.entity)
        .map_or(0.0, |entity| entity.rotation_y_deg);
    Input {
        yaw_deg: facing,
        ..record.input.clone()
    }
}

/// Whether the record `come`, as a peer sent it, is the record `stepped` a tick stepped with
/// (the form [`write_inputs`] keeps: its look taken from the world). A look that follows the
/// character's facing ([`EntityInput::look_follows`]) carries no yaw of its own: the stepped
/// record's is taken.
fn same_as_stepped(come: &EntityInput, stepped: &EntityInput) -> bool {
    let mut input = come.input.clone();
    if come.look_follows {
        input.yaw_deg = stepped.input.yaw_deg;
    }
    input == stepped.input
}

/// Writes the records of the tick about to step into the simulation, as `sim.input` stores a
/// record whole, in the form the tick steps them ([`stepped_in`]); that form is what is kept
/// of the tick.
fn write_inputs(
    session: &mut Session,
    inputs: &[EntityInput],
) -> Result<Vec<EntityInput>, CommandError> {
    let stepped: Vec<EntityInput> = match session.live() {
        Some(sim) => inputs
            .iter()
            .map(|record| EntityInput {
                entity: record.entity,
                input: stepped_in(sim.world(), record),
                look_follows: false,
            })
            .collect(),
        None => return Err(CommandError::Failed("no simulation is running".into())),
    };
    let Some(sim) = session.live_mut() else {
        return Err(CommandError::Failed("no simulation is running".into()));
    };
    for record in &stepped {
        sim.set_input(record.entity, record.input.clone())
            .map_err(|e| {
                CommandError::Failed(format!(
                    "the record of entity {} for its tick was refused by the simulation: {e}",
                    record.entity
                ))
            })?;
    }
    Ok(stepped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{
        Body, Character, Component, EntityDraft, Health, Script, ScriptWhen, Seat, SeatTaken,
        Shape, ShapeKind, Terrain, TerrainSource, TickEvent, VarValue, Vehicle, Wheel,
    };
    use serde_json::Value;

    /// The example world with a second character, `Walker`, two metres east of the `Scout`.
    fn two_characters() -> World {
        let mut world = crate::example_world();
        world
            .add_entity(EntityDraft {
                name: "Walker".into(),
                position: [2.0, 0.0, 0.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        world
    }

    /// Two sessions of the same world in one process, exchanging their packets by hand.
    struct Peers {
        a: Session,
        b: Session,
        /// The packets on their way to `b` that the test holds back.
        held: Vec<PeerPacket>,
        hold_for_b: bool,
        scout: EntityId,
        walker: EntityId,
    }

    fn peers(settings: RollbackSettings) -> Peers {
        peers_in(two_characters(), settings)
    }

    /// [`peers`] over `world`.
    fn peers_in(world: World, settings: RollbackSettings) -> Peers {
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, None).unwrap();
        a.rollback_peer_joined(1, None).unwrap();
        let mut b = Session::new(world);
        b.run("sim.start", &Value::Null).unwrap();
        b.join_rollback(settings, 1, None).unwrap();
        b.rollback_peer_joined(0, None).unwrap();
        let scout = a.rollback().unwrap().own()[0];
        let walker = b.rollback().unwrap().own()[0];
        assert_ne!(scout, walker);
        Peers {
            a,
            b,
            held: Vec::new(),
            hold_for_b: false,
            scout,
            walker,
        }
    }

    /// The packets of `a` reach `b`, unless the test holds them.
    fn to_b(p: &mut Peers) {
        for (_, packet) in p.a.rollback_take_outbox() {
            if p.hold_for_b {
                p.held.push(packet);
            } else {
                p.b.rollback_deliver(0, packet);
            }
        }
    }

    /// The packets of `b` reach `a`.
    fn to_a(p: &mut Peers) {
        for (_, packet) in p.b.rollback_take_outbox() {
            p.a.rollback_deliver(1, packet);
        }
    }

    /// One frame over a link of no latency: a record each (for the character each plays),
    /// `a` steps and its packets reach `b` at once, `b` steps and its packets reach `a`.
    /// The error of a step, and whose.
    fn frame(
        p: &mut Peers,
        input_a: Option<Value>,
        input_b: Option<Value>,
    ) -> Result<(), (char, String)> {
        if let Some(input) = input_a {
            p.a.run("sim.input", &with_entity(input, p.scout))
                .map_err(|e| ('a', e.to_string()))?;
        }
        if let Some(input) = input_b {
            p.b.run("sim.input", &with_entity(input, p.walker))
                .map_err(|e| ('b', e.to_string()))?;
        }
        p.a.run("sim.step", &json!({"ticks": 1}))
            .map_err(|e| ('a', e.to_string()))?;
        to_b(p);
        p.b.run("sim.step", &json!({"ticks": 1}))
            .map_err(|e| ('b', e.to_string()))?;
        to_a(p);
        Ok(())
    }

    fn with_entity(mut input: Value, id: EntityId) -> Value {
        input["entity"] = json!(id.0);
        input
    }

    /// Lets the held packets reach `b`, oldest first.
    fn release(p: &mut Peers) {
        p.hold_for_b = false;
        let held = std::mem::take(&mut p.held);
        for packet in held {
            p.b.rollback_deliver(0, packet);
        }
    }

    fn hash_of(session: &mut Session) -> String {
        session
            .run("sim.state", &Value::Null)
            .unwrap()
            .get("hash")
            .unwrap()
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// What a peer counted, by name.
    fn counted(session: &Session, name: &str) -> u64 {
        session
            .rollback()
            .unwrap()
            .json()
            .get(name)
            .and_then(Value::as_u64)
            .unwrap()
    }

    /// The record the scout's peer sends at frame `at`, and that of the walker's peer (`None`
    /// before frame 5): the scout walks north and runs every seventh frame, the walker walks
    /// north-west from frame 5 and jumps at frame 10.
    fn records(at: u64) -> (Value, Option<Value>) {
        let a = json!({"forward": 1, "run": at.is_multiple_of(7)});
        let b = if at < 5 {
            None
        } else if at == 10 {
            Some(json!({"forward": 1, "right": -1, "jump": true}))
        } else {
            Some(json!({"forward": 0.5, "right": -1}))
        };
        (a, b)
    }

    /// A session alone that plays both characters: the records of `inputs` (the frame they
    /// were sent at, who sent them, the record) are stored at frame `f + delay`, as a peer's
    /// input delay makes its peers step them.
    fn reference(inputs: &[(u64, char, Value)], frames: u64, delay: u64) -> Session {
        let mut s = Session::new(two_characters());
        s.run("sim.start", &Value::Null).unwrap();
        let ids: Vec<EntityId> = s
            .live()
            .unwrap()
            .world()
            .entities()
            .filter(|entity| entity.character().is_some() && entity.parent.is_none())
            .map(|entity| entity.id)
            .collect();
        for frame in 1..=frames {
            for (at, who, input) in inputs {
                if *at + delay == frame {
                    let id = if *who == 'a' { ids[0] } else { ids[1] };
                    s.run("sim.input", &with_entity(input.clone(), id)).unwrap();
                }
            }
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        s
    }

    /// A session alone that steps the records a peer's log holds ([`Rollback::log_since`]):
    /// what it stepped each confirmed tick with, the empty records a peer that was behind
    /// gave included, at the tick it stepped them. Two peers that stepped the same records
    /// end on its hash, whatever the frames their hosts gave them in (a peer that waits a
    /// frame samples the tick it aims at twice, and one that catches up gives the empty
    /// record for ticks its host never sampled). The scripts here use the walk's fields,
    /// which are passed on (`sim.input` takes no `stance_height` and the like).
    fn reference_of_log(log: &[TickInputs], ticks: u64) -> Session {
        reference_of_log_in(two_characters(), log, ticks)
    }

    /// [`reference_of_log`] over `world`.
    fn reference_of_log_in(world: World, log: &[TickInputs], ticks: u64) -> Session {
        let mut s = Session::new(world);
        s.run("sim.start", &Value::Null).unwrap();
        for tick in 1..=ticks {
            for changes in log.iter().filter(|changes| changes.tick == tick) {
                for record in &changes.records {
                    let all = serde_json::to_value(&record.input).unwrap();
                    let mut input = serde_json::Map::new();
                    for field in [
                        "forward",
                        "right",
                        "run",
                        "jump",
                        "yaw_deg",
                        "pitch_deg",
                        // The presses a character may give too (a drag's `grab`, since
                        // 2026-12-29); left out when the record has them off.
                        "interact",
                        "fire",
                        "aiming",
                        "vault",
                        "grab",
                    ] {
                        if let Some(value) = all.get(field)
                            && !value.is_null()
                        {
                            input.insert(field.into(), value.clone());
                        }
                    }
                    input.insert("entity".into(), json!(record.entity.0));
                    s.run("sim.input", &Value::Object(input)).unwrap();
                }
            }
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        s
    }

    /// What both peers send over `frames` frames of the script, for the reference session.
    fn script(frames: u64, b_from: u64) -> Vec<(u64, char, Value)> {
        let mut inputs = Vec::new();
        for at in 1..=frames {
            let (a, b) = records(at);
            inputs.push((at, 'a', a));
            if at >= b_from
                && let Some(b) = b
            {
                inputs.push((at, 'b', b));
            }
        }
        inputs
    }

    fn settings(delay: u8) -> RollbackSettings {
        RollbackSettings {
            input_delay_ticks: delay,
            ..RollbackSettings::default()
        }
    }

    /// The settings of a session without a pace (`net.open {pace: 0}`): a host that steps on
    /// regardless of the others, as `gamecraft-cli join --pace 0` does.
    fn unpaced(delay: u8) -> RollbackSettings {
        RollbackSettings {
            pace_ticks: 0,
            ..settings(delay)
        }
    }

    #[test]
    fn two_peers_end_on_the_hash_of_one_session_playing_both() {
        let mut p = peers(settings(0));
        for at in 1..=30 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        let mut expected = reference(&script(30, 5), 30, 0);
        assert_eq!(hash_of(&mut p.a), hash_of(&mut expected));
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected));
        // The link of the harness takes a packet one frame: `a` steps first and gets `b`'s
        // record of a tick one frame late, so with no input delay every tick it steps is
        // stepped on a prediction and stepped again; `b` gets `a`'s records in time.
        assert_eq!(counted(&p.a, "predicted_ticks"), 30);
        assert!(counted(&p.a, "rollbacks") > 0);
        assert_eq!(counted(&p.b, "rollbacks"), 0);
        assert_eq!(counted(&p.b, "predicted_ticks"), 0);
        // `a` is told of `b` one frame late: the last tick every input is known for is the
        // one before the last.
        assert_eq!(p.a.rollback().unwrap().confirmed_tick(), Some(29));
        assert_eq!(p.b.rollback().unwrap().confirmed_tick(), Some(30));
        for s in [&p.a, &p.b] {
            assert!(counted(s, "hash_checks") > 0);
            assert_eq!(counted(s, "hash_checks"), counted(s, "hash_matched"));
            assert!(s.rollback().unwrap().desync().is_none());
            assert_eq!(s.rollback().unwrap().stats().packets_sent, 30);
        }
    }

    #[test]
    fn a_record_sampled_again_while_the_peer_waits_is_the_one_the_other_steps_with() {
        // `a` waits a frame, as a peer held by the pace or at the window does (a step of no
        // tick), and its host samples the record of the tick ahead twice meanwhile: what it
        // says last is what it steps with. The first went out with the packet of the held
        // frame: the other peer holds it for that tick, and replaces it when the next packet
        // says another, instead of stepping the tick on a record nobody stepped with.
        let mut p = peers(settings(1));
        frame(&mut p, Some(json!({"forward": 1})), None).unwrap();
        let scout = p.scout;
        // The held frame: a record for tick 3, no step, and another for the same tick.
        p.a.run(
            "sim.input",
            &with_entity(json!({"forward": 1, "run": true}), scout),
        )
        .unwrap();
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        p.a.run(
            "sim.input",
            &with_entity(json!({"forward": 1, "right": 0.5}), scout),
        )
        .unwrap();
        p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        to_b(&mut p);
        p.b.run("sim.step", &json!({"ticks": 1})).unwrap();
        to_a(&mut p);
        assert_eq!(p.a.rollback().unwrap().tick(), 2);
        assert_eq!(p.b.rollback().unwrap().tick(), 2);
        frame(&mut p, None, None).unwrap();
        frame(&mut p, None, None).unwrap();
        let mut expected = Session::new(two_characters());
        expected.run("sim.start", &Value::Null).unwrap();
        let id = expected
            .live()
            .unwrap()
            .world()
            .entities()
            .find(|entity| entity.character().is_some() && entity.parent.is_none())
            .map(|entity| entity.id)
            .unwrap();
        // Tick 1 steps idle (the first record is for tick 2), tick 2 walks, tick 3 walks
        // sideways on a run, tick 4 goes on with the record of tick 3.
        expected.run("sim.step", &json!({"ticks": 1})).unwrap();
        expected
            .run("sim.input", &with_entity(json!({"forward": 1}), id))
            .unwrap();
        expected.run("sim.step", &json!({"ticks": 1})).unwrap();
        // The record of tick 3 went on top of the one kept for it, as `sim.input` patches.
        expected
            .run(
                "sim.input",
                &with_entity(json!({"forward": 1, "run": true, "right": 0.5}), id),
            )
            .unwrap();
        expected.run("sim.step", &json!({"ticks": 1})).unwrap();
        expected.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(p.a.rollback().unwrap().tick(), 4);
        assert_eq!(p.b.rollback().unwrap().tick(), 4);
        assert_eq!(hash_of(&mut p.a), hash_of(&mut expected), "a");
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected), "b");
        for s in [&p.a, &p.b] {
            assert!(s.rollback().unwrap().desync().is_none());
        }
    }

    #[test]
    fn the_delay_makes_the_peers_step_the_record_later_as_one_session_does() {
        let mut p = peers(settings(2));
        for at in 1..=30 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        let mut expected = reference(&script(30, 5), 30, 2);
        assert_eq!(hash_of(&mut p.a), hash_of(&mut expected));
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected));
        // Two ticks of delay cover the frame the link takes: nothing is rolled back, and only
        // `a`, which steps first and hears of `b` one frame late, steps its first tick (before
        // any packet came) on a prediction.
        for s in [&p.a, &p.b] {
            assert_eq!(counted(s, "rollbacks"), 0);
            assert_eq!(counted(s, "late_inputs"), 0);
            assert!(s.rollback().unwrap().desync().is_none());
            assert_eq!(s.rollback().unwrap().confirmed_tick(), Some(30));
        }
        assert_eq!(counted(&p.a, "predicted_ticks"), 1);
        assert_eq!(counted(&p.b, "predicted_ticks"), 0);
    }

    #[test]
    fn a_late_input_rolls_back_and_ends_on_the_same_hash() {
        // Not paced: `a` steps on regardless of `b`, which is held at the window.
        let mut p = peers(unpaced(2));
        p.hold_for_b = true;
        // The scout's records reach the walker's peer only after twelve frames: it steps
        // eight ticks on predictions (the window), then waits. The walker stands still.
        for at in 1..=12 {
            let (a, _) = records(at);
            p.a.run("sim.input", &with_entity(a, p.scout)).unwrap();
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
            to_b(&mut p);
            let outcome = p.b.run("sim.step", &json!({"ticks": 1}));
            if at <= 8 {
                outcome.unwrap();
            } else {
                let error = outcome.unwrap_err().to_string();
                assert!(
                    error.contains("peer 0") && error.contains("rollback window"),
                    "{error}"
                );
            }
            to_a(&mut p);
        }
        assert_eq!(counted(&p.b, "rollbacks"), 0);
        assert_eq!(p.b.rollback().unwrap().tick(), 8);
        assert_eq!(p.a.rollback().unwrap().tick(), 12);
        assert_eq!(counted(&p.b, "predicted_ticks"), 8);
        // The held packets come at once: the walker's peer rolls back to the first tick it
        // stepped on a prediction of the scout's record (the first the delay reaches, tick
        // 3) and steps them all again.
        release(&mut p);
        p.b.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(counted(&p.b, "rollbacks"), 1);
        assert_eq!(counted(&p.b, "resimulated_ticks"), 6);
        assert_eq!(
            p.b.rollback()
                .unwrap()
                .last_rollback
                .map(|last| last.to_tick),
            Some(3)
        );
        // Only the scout's records that differ from the one before are sent (one a change,
        // the rest "the same as the tick before"): the first is the late one, and it is the
        // one that rolls back.
        assert_eq!(counted(&p.b, "late_inputs"), 1);
        to_a(&mut p);
        // Then both go on; b is three ticks behind and catches up within the window. Its
        // host's records are taken while it plays from two ticks behind the present; when
        // it stands further behind (counted from where `a` is taken to stand: its packet's
        // tick and the tick it stepped while the packet travelled) the input is refused,
        // saying it catches up first, and it gives the empty record for the ticks it steps
        // without input.
        for at in 13..=30 {
            let (a, b) = records(at);
            p.a.run("sim.input", &with_entity(a, p.scout)).unwrap();
            if let Some(b) = &b
                && let Err(e) = p.b.run("sim.input", &with_entity(b.clone(), p.walker))
            {
                assert!(e.to_string().contains("catches up first"), "{e}");
            }
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
            to_b(&mut p);
            let _ = p.b.run("sim.step", &json!({"ticks": 1}));
            to_a(&mut p);
        }
        // `b` catches up with the tick `a` stands on, the ticks it is behind and two more a
        // frame, without input, while `a` only reads and sends.
        while p.b.rollback().unwrap().tick() < 30 {
            let at = p.b.rollback().unwrap().tick();
            let ticks = (1 + p.b.rollback().unwrap().catch_up_ticks()).min(30 - at);
            p.b.run("sim.step", &json!({"ticks": ticks})).unwrap();
            to_a(&mut p);
            p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
            to_b(&mut p);
        }
        // Both read and send until the last tick is confirmed (the log holds a tick once it
        // is), and neither steps further.
        for _ in 0..10 {
            if counted(&p.a, "confirmed_tick") >= 30 && counted(&p.b, "confirmed_tick") >= 30 {
                break;
            }
            p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
            to_b(&mut p);
            p.b.run("sim.step", &json!({"ticks": 0})).unwrap();
            to_a(&mut p);
        }
        assert_eq!(counted(&p.a, "confirmed_tick"), 30);
        // The oracle: one session that stepped the records `a` stepped, at the ticks it
        // stepped them (the walker's empty records included, as `b` gave them).
        let log = p.a.rollback().unwrap().log_since(1);
        let mut expected = reference_of_log(&log, 30);
        assert_eq!(hash_of(&mut p.a), hash_of(&mut expected));
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected));
        assert!(counted(&p.b, "hash_matched") > 0);
        assert!(p.b.rollback().unwrap().desync().is_none());
    }

    /// A packet of the scout's peer (seat 0) as its frame would send it to the walker's
    /// peer: it stepped to `tick`, its inputs are final through `final_tick`, it is the
    /// packet of its frame `frame`, it waits the frame out when `held`, and it carries
    /// `inputs`.
    fn said(
        tick: u64,
        final_tick: u64,
        frame: u64,
        held: bool,
        inputs: Vec<TickInputs>,
    ) -> PeerPacket {
        PeerPacket {
            tick,
            epoch: 1,
            final_tick,
            frame,
            clock: frame,
            seen: None,
            held,
            paced: held,
            waited: u64::from(held),
            ack: 0,
            inputs,
            confirmed: None,
            holders: 3,
        }
    }

    /// The scout's record for `tick`.
    fn scout_at(tick: u64, scout: EntityId, input: Input) -> TickInputs {
        TickInputs {
            tick,
            records: vec![EntityInput {
                entity: scout,
                input,
                look_follows: false,
            }],
        }
    }

    #[test]
    fn a_record_that_came_in_a_frame_the_barrier_held_is_stepped_again_before_the_next_tick() {
        // The scout's peer waits by the pace at tick 2 (its packets say it holds, its inputs
        // final to tick 4) and its host samples the record of tick 5 again, as a waiting
        // peer's host does. The walker's peer steps to tick 12 on what it holds, tick 5 on
        // the first sample, and waits at the window (tick 13 needs the scout's inputs final
        // to tick 5). The second sample comes in a frame that waits: the step is refused,
        // and the rollback the record asked for stands over until a step runs. Until
        // 2026-12-22 the refusal dropped it with its error, and the packets that follow
        // repeat the record, which is no longer new: tick 5 was never stepped again (two
        // peers parted at tick 300 over a link of 120 ms with loss, seed 1, in
        // `gamecraft-net`'s tests/rollback.rs).
        let mut p = peers(unpaced(2));
        let scout = p.scout;
        let first = Input {
            forward: 1.0,
            ..Input::default()
        };
        let x = Input {
            forward: 1.0,
            run: true,
            ..Input::default()
        };
        // Sampled again, the scout walks slower from tick 5 (a strafe would do too, but a
        // record of the packet says the look it is given, and a lone session's does not:
        // the two differ in the facing a strafe leaves).
        let y = Input {
            forward: 0.5,
            ..Input::default()
        };
        let z = Input {
            forward: 1.0,
            ..Input::default()
        };
        let step = |p: &mut Peers| {
            p.b.run("sim.step", &json!({"ticks": 1}))
                .map_err(|e| e.to_string())
        };
        // Three frames: tick 3's record comes in time; the scout's peer is held from the
        // third on, and its walker's peer steps to the window on what it holds.
        p.b.rollback_deliver(
            0,
            said(0, 3, 1, false, vec![scout_at(3, scout, first.clone())]),
        );
        step(&mut p).unwrap();
        p.b.rollback_deliver(
            0,
            said(1, 4, 2, false, vec![scout_at(3, scout, first.clone())]),
        );
        step(&mut p).unwrap();
        p.b.rollback_deliver(
            0,
            said(
                2,
                4,
                3,
                true,
                vec![
                    scout_at(3, scout, first.clone()),
                    scout_at(5, scout, x.clone()),
                ],
            ),
        );
        for _ in 3..=12 {
            step(&mut p).unwrap();
        }
        assert_eq!(p.b.rollback().unwrap().tick(), 12);
        // The record of tick 5, sampled again, comes in the frame that waits at the window.
        p.b.rollback_deliver(
            0,
            said(
                2,
                4,
                4,
                true,
                vec![
                    scout_at(3, scout, first.clone()),
                    scout_at(5, scout, y.clone()),
                ],
            ),
        );
        let error = step(&mut p).unwrap_err();
        assert!(error.contains("waits for peer 0"), "{error}");
        assert_eq!(p.b.rollback().unwrap().tick(), 12);
        assert_eq!(counted(&p.b, "rollbacks"), 0);
        // The scout's peer steps: its packet of that frame says the tick it said while it
        // waited (so it is stale), and the next one says where it stands. Both repeat the
        // record of tick 5, which this peer holds already.
        p.b.rollback_deliver(
            0,
            said(
                2,
                5,
                5,
                false,
                vec![
                    scout_at(3, scout, first.clone()),
                    scout_at(5, scout, y.clone()),
                ],
            ),
        );
        p.b.rollback_deliver(
            0,
            said(
                3,
                6,
                6,
                false,
                vec![
                    scout_at(3, scout, first.clone()),
                    scout_at(5, scout, y.clone()),
                    scout_at(6, scout, z.clone()),
                ],
            ),
        );
        step(&mut p).unwrap();
        assert_eq!(p.b.rollback().unwrap().tick(), 13);
        // The rollback waited for is the one to tick 5, before tick 13 steps.
        assert_eq!(counted(&p.b, "rollbacks"), 1);
        assert_eq!(
            p.b.rollback()
                .unwrap()
                .last_rollback
                .map(|last| last.to_tick),
            Some(5)
        );
        // The world is the one of the second sample: the scout walks slower from tick 5 (its
        // input of tick 3, stepped two ticks later) and at its pace again from tick 6 (the
        // record that came for tick 6). It is not the one of the first sample, which ticks 5
        // to 12 were stepped on before.
        let mut stepped_again = reference(
            &[
                (1, 'a', json!({"forward": 1})),
                (3, 'a', json!({"forward": 0.5})),
                (4, 'a', json!({"forward": 1})),
            ],
            13,
            2,
        );
        assert_eq!(hash_of(&mut p.b), hash_of(&mut stepped_again));
        let mut as_first_sampled = reference(
            &[
                (1, 'a', json!({"forward": 1})),
                (3, 'a', json!({"forward": 1, "run": true})),
                (4, 'a', json!({"forward": 1})),
            ],
            13,
            2,
        );
        assert_ne!(hash_of(&mut p.b), hash_of(&mut as_first_sampled));
        // Nothing waits any more.
        assert!(p.b.rollback().unwrap().asked().is_none());
        assert!(p.b.rollback().unwrap().desync().is_none());
    }

    #[test]
    fn a_record_beyond_the_window_that_differs_is_said_at_once() {
        // A peer says a record of tick 5 again, another one, after it said tick 5 final, and
        // this peer stands nine ticks past the tick: the window is passed, the tick cannot
        // be stepped again, and the peers part at it. That is said at once, in a counter, a
        // field and a sentence (`warning`), and not only by the hash of the tick once the
        // other peer confirms it. A record beyond the window that is what the tick stepped
        // with says nothing: it is a repeat, not a parting.
        let mut p = peers(unpaced(2));
        let scout = p.scout;
        let first = Input {
            forward: 1.0,
            ..Input::default()
        };
        let x = Input {
            forward: 1.0,
            run: true,
            ..Input::default()
        };
        let y = Input {
            forward: 1.0,
            right: 1.0,
            ..Input::default()
        };
        let step = |p: &mut Peers| {
            p.b.run("sim.step", &json!({"ticks": 1}))
                .map_err(|e| e.to_string())
        };
        p.b.rollback_deliver(
            0,
            said(0, 3, 1, false, vec![scout_at(3, scout, first.clone())]),
        );
        step(&mut p).unwrap();
        p.b.rollback_deliver(
            0,
            said(
                2,
                4,
                3,
                true,
                vec![
                    scout_at(3, scout, first.clone()),
                    scout_at(5, scout, x.clone()),
                ],
            ),
        );
        for _ in 2..=12 {
            step(&mut p).unwrap();
        }
        assert_eq!(p.b.rollback().unwrap().tick(), 12);
        // The scout's peer says tick 7 final: the walker's peer steps three more ticks, tick
        // 6 and 7 on the record of tick 5 repeated (none came for them).
        p.b.rollback_deliver(
            0,
            said(
                3,
                7,
                5,
                false,
                vec![
                    scout_at(3, scout, first.clone()),
                    scout_at(5, scout, x.clone()),
                ],
            ),
        );
        for _ in 13..=15 {
            step(&mut p).unwrap();
        }
        assert_eq!(p.b.rollback().unwrap().tick(), 15);
        assert_eq!(p.b.rollback().unwrap().confirmed_tick(), Some(7));
        assert!(p.b.rollback().unwrap().beyond_window().is_none());
        assert!(p.b.rollback().unwrap().warning().is_none());
        // Ten ticks past tick 5, its record comes another one; nine past tick 6, a record
        // comes where the tick stepped on the repeat; eight past tick 7, a record comes
        // that is the repeat. The first two are records the ticks cannot be stepped again
        // with: said. The third is what the tick stepped with: not said.
        p.b.rollback_deliver(
            0,
            said(
                4,
                8,
                6,
                false,
                vec![
                    scout_at(3, scout, first.clone()),
                    scout_at(5, scout, y.clone()),
                    scout_at(6, scout, first.clone()),
                    scout_at(7, scout, x.clone()),
                ],
            ),
        );
        step(&mut p).unwrap();
        let rollback = p.b.rollback().unwrap();
        let beyond = rollback.beyond_window().expect("said at once");
        assert_eq!(
            beyond,
            BeyondWindow {
                tick: 5,
                peer: 0,
                at_tick: 15
            }
        );
        assert_eq!(counted(&p.b, "records_beyond_window"), 2);
        assert_eq!(counted(&p.b, "rollbacks"), 0);
        assert!(rollback.asked().is_none());
        let shown = rollback.json();
        assert_eq!(shown["beyond_window"]["tick"], 5);
        assert_eq!(shown["beyond_window"]["peer"], 0);
        assert_eq!(shown["beyond_window"]["at_tick"], 15);
        assert_eq!(shown["records_beyond_window"], 2);
        assert!(shown["asked"].is_null());
        let warning = rollback.warning().expect("a sentence").to_owned();
        assert!(
            warning.contains("record of peer 0 for tick 5")
                && warning.contains("stood at tick 15")
                && warning.contains("beyond the rollback window of 8 ticks"),
            "{warning}"
        );
        // The peer goes on stepping: the ticks stay as they were stepped.
        assert_eq!(p.b.rollback().unwrap().tick(), 16);
        assert_eq!(counted(&p.b, "records_beyond_window"), 2);
    }

    #[test]
    fn a_peer_far_ahead_keeps_the_records_the_other_may_still_ask_for() {
        // Not paced: `a` steps on regardless of `b`.
        let mut p = peers(unpaced(2));
        p.hold_for_b = true;
        let mut inputs = Vec::new();
        // One frame: a record each (when the peer steps and the engine takes it; the
        // reference stores it at the frame of the tick it is for), `a` steps, its packets go
        // to `b` (held while `hold_for_b`), `b` steps, and its packets reach `a` saying it
        // acknowledged nothing (when `no_acks`), else as they are. A peer that is behind the
        // present has its input refused and gives the empty record for the ticks it steps
        // without input: the reference is given the empty record for the ticks the peer
        // counted, as the engine gave them.
        let frame = |p: &mut Peers,
                     inputs: &mut Vec<(u64, char, Value)>,
                     a_steps: bool,
                     b_steps: bool,
                     no_acks: bool| {
            // What a host steps: nothing while the peer waits for the other within the
            // window, and the ticks of a catch-up while it is behind the other's present,
            // without input until it plays from two ticks behind it.
            let at_a = p.a.rollback().unwrap().tick() + 1;
            let at_b = p.b.rollback().unwrap().tick() + 1;
            let (ticks_a, _) = host_step(&p.a, at_a, u64::MAX);
            let (ticks_b, _) = host_step(&p.b, at_b, u64::MAX);
            let steps_a = u64::from(a_steps) * ticks_a;
            let steps_b = u64::from(b_steps) * ticks_b;
            for (whose, record, steps) in [
                ('a', Some(records(at_a).0), steps_a),
                ('b', records(at_b).1, steps_b),
            ] {
                let (own, id) = if whose == 'a' {
                    (&mut p.a, p.scout)
                } else {
                    (&mut p.b, p.walker)
                };
                if let (Some(record), true) = (record, steps > 0)
                    && own
                        .run("sim.input", &with_entity(record.clone(), id))
                        .is_ok()
                {
                    inputs.push((own.rollback().unwrap().tick() + 1, whose, record));
                }
            }
            let ungiven = [
                counted(&p.a, "ungiven_ticks"),
                counted(&p.b, "ungiven_ticks"),
            ];
            p.a.run("sim.step", &json!({"ticks": steps_a})).unwrap();
            to_b(p);
            p.b.run("sim.step", &json!({"ticks": steps_b})).unwrap();
            for (who, own) in [('a', &mut p.a), ('b', &mut p.b)] {
                let gave = counted(own, "ungiven_ticks") - ungiven[usize::from(who == 'b')];
                if gave > 0 {
                    // The empty records of the ticks it stepped without input: the last
                    // `gave` to the horizon of its last tick (the tick and the input delay),
                    // stored by the reference at the frame of the tick they are for.
                    let through = own.rollback().unwrap().tick() + 2;
                    for tick in through + 1 - gave..=through {
                        inputs.push((
                            tick - 2,
                            who,
                            json!({"forward": 0, "right": 0, "jump": false}),
                        ));
                    }
                }
            }
            for (_, mut packet) in p.b.rollback_take_outbox() {
                if no_acks {
                    packet.ack = 0;
                }
                p.a.rollback_deliver(1, packet);
            }
        };
        // Every packet to the walker's peer is lost for twenty-five frames, and the
        // acknowledgements it sends never arrive: it steps eight ticks on predictions and
        // waits, while the other, told nothing of what is lost, goes ten ticks further (the
        // window past the eight the other's last packet vouches for: a peer that waits
        // samples no input, so its packet vouches for no tick to come), past the ring.
        for _ in 1..=25 {
            frame(&mut p, &mut inputs, true, true, true);
            // Lost: only the newest packet comes through, at the end.
            let newest = p.held.pop();
            p.held.clear();
            p.held.extend(newest);
        }
        assert_eq!(p.b.rollback().unwrap().tick(), 8);
        assert_eq!(p.a.rollback().unwrap().tick(), 18);
        assert_eq!(counted(&p.b, "rollbacks"), 0);
        let mut at_eighteen = reference(&inputs, 18, 2);
        assert_eq!(hash_of(&mut at_eighteen), hash_of(&mut p.a), "a at 18");
        // The newest packet comes at once, with every record the other was not known to
        // hold: the records of every tick the walker's peer stepped on a prediction are
        // there, it steps them again, and it stands where one session with the same records
        // does.
        release(&mut p);
        p.b.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(counted(&p.b, "rollbacks"), 1);
        assert_eq!(
            p.b.rollback()
                .unwrap()
                .last_rollback
                .map(|last| last.to_tick),
            Some(3)
        );
        assert!(p.b.rollback().unwrap().desync().is_none());
        let mut expected = reference(&inputs, 8, 2);
        assert_eq!(hash_of(&mut p.b), hash_of(&mut expected));
        // The acknowledgements come again; the scout's peer steps while the other is within
        // four ticks, and both go on to the same hash.
        p.hold_for_b = false;
        for _ in 26..=60 {
            let ahead = p.a.rollback().unwrap().tick() >= 50;
            let behind = p.a.rollback().unwrap().tick() - p.b.rollback().unwrap().tick();
            let b_behind = p.b.rollback().unwrap().tick() < 50;
            frame(&mut p, &mut inputs, !ahead && behind < 4, b_behind, false);
            if ahead && p.b.rollback().unwrap().tick() >= 50 {
                break;
            }
        }
        // The walker's peer steps the ticks it is behind, then six frames in which nobody
        // steps confirm the last ones.
        for _ in 0..20 {
            let behind = p.a.rollback().unwrap().tick() < p.b.rollback().unwrap().tick();
            let ahead = p.b.rollback().unwrap().tick() < p.a.rollback().unwrap().tick();
            frame(&mut p, &mut inputs, behind, ahead, false);
            if p.a.rollback().unwrap().tick() == p.b.rollback().unwrap().tick() {
                break;
            }
        }
        for _ in 0..6 {
            frame(&mut p, &mut inputs, false, false, false);
        }
        let ticks = p.a.rollback().unwrap().tick();
        assert_eq!(p.b.rollback().unwrap().tick(), ticks);
        let mut expected = reference(&inputs, ticks, 2);
        let hash = hash_of(&mut expected);
        assert_eq!(hash_of(&mut p.a), hash);
        assert_eq!(hash_of(&mut p.b), hash);
        assert!(p.a.rollback().unwrap().desync().is_none());
        assert!(p.b.rollback().unwrap().desync().is_none());
    }

    #[test]
    fn a_corrupted_peer_is_a_desync_at_the_confirmed_tick() {
        let mut p = peers(settings(0));
        for at in 1..=5 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        assert!(p.a.rollback().unwrap().desync().is_none());
        // The walker's peer moves the scout by hand: not a record, a change the scout's
        // peer never sees.
        let mut state = p.b.live().unwrap().character_state(p.scout).unwrap();
        state.position[0] += 0.5;
        p.b.live_mut()
            .unwrap()
            .set_character_state(p.scout, &state)
            .unwrap();
        for at in 6..=12 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
            if p.a.rollback().unwrap().desync().is_some() {
                break;
            }
        }
        let desync_a = p.a.rollback().unwrap().desync().expect("a saw the desync");
        let desync_b = p.b.rollback().unwrap().desync().expect("b saw it too");
        assert_eq!(desync_a.peer, 1);
        assert_eq!(desync_b.peer, 0);
        assert_eq!(desync_a.tick, desync_b.tick);
        assert_eq!(desync_a.mine, desync_b.theirs);
        assert_eq!(desync_a.theirs, desync_b.mine);
        assert_ne!(desync_a.mine, desync_a.theirs);
        // The first confirmed tick after the hand moved the scout.
        assert_eq!(desync_a.tick, 6);
        // Said in a sentence too, not only as a field: the first thing `warning` says.
        let warning =
            p.a.rollback()
                .unwrap()
                .warning()
                .expect("a sentence")
                .to_owned();
        assert!(
            warning.contains("parted from peer 1") && warning.contains("at tick 6"),
            "{warning}"
        );
        let shown = p.a.rollback().unwrap().json();
        assert_eq!(shown["desync"]["peer"], 1);
        assert_eq!(shown["desync"]["tick"], 6);
        assert_eq!(
            shown["desync"]["mine"],
            json!(crate::journal::hash_text(desync_a.mine))
        );
        // The first one is kept: a later difference does not replace it.
        assert_eq!(
            counted(&p.a, "hash_checks"),
            counted(&p.a, "hash_matched") + 1
        );
    }

    #[test]
    fn bad_packets_are_counted_and_never_a_panic() {
        let mut p = peers(settings(0));
        let record = Input {
            forward: 1.0,
            ..Input::default()
        };
        let packet = |tick, ack, inputs, confirmed| PeerPacket {
            tick,
            epoch: 1,
            final_tick: tick,
            clock: 0,
            seen: None,
            held: false,
            paced: false,
            frame: 0,
            waited: 0,
            ack,
            inputs,
            confirmed,
            holders: 3,
        };
        let bad = vec![
            // A record for a character the sender does not play.
            packet(
                1,
                0,
                vec![TickInputs {
                    tick: 1,
                    records: vec![EntityInput {
                        entity: p.scout,
                        input: record.clone(),
                        look_follows: false,
                    }],
                }],
                None,
            ),
            // Acknowledges a tick this peer never stepped.
            packet(1, 9, vec![], None),
            // Carries a tick beyond the one it says it stepped to.
            packet(
                1,
                0,
                vec![TickInputs {
                    tick: 4,
                    records: vec![],
                }],
                None,
            ),
            // Confirms a tick beyond the one it stepped to.
            packet(1, 0, vec![], Some(ConfirmedHash { tick: 3, hash: 1 })),
            // Carries tick 0, which no input is for.
            packet(
                1,
                0,
                vec![TickInputs {
                    tick: 0,
                    records: vec![],
                }],
                None,
            ),
            // A seat that is not, and this peer's own.
            packet(1, 0, vec![], None),
            packet(1, 0, vec![], None),
        ];
        let seats = [1, 1, 1, 1, 1, 5, 0];
        for (seat, packet) in seats.into_iter().zip(bad) {
            p.a.rollback_deliver(usize::try_from(seat).unwrap(), packet);
        }
        p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(counted(&p.a, "bad_packets"), 7);
        assert_eq!(counted(&p.a, "packets_received"), 7);
        // Nothing of them was taken: the walker's peer's inputs are unknown.
        let shown = p.a.rollback().unwrap().json();
        assert_eq!(shown["links"][1]["known_tick"], Value::Null);
    }

    #[test]
    fn a_packet_a_newer_one_covered_is_stale_not_bad() {
        let mut p = peers(settings(0));
        for at in 1..=3 {
            let (a, b) = records(at);
            frame(&mut p, Some(a), b).unwrap();
        }
        let packet = PeerPacket {
            tick: 1,
            epoch: 1,
            final_tick: 1,
            clock: 0,
            seen: None,
            held: false,
            paced: false,
            frame: 0,
            waited: 0,
            ack: 1,
            inputs: vec![],
            confirmed: None,
            holders: 3,
        };
        p.a.rollback_deliver(1, packet.clone());
        p.a.rollback_deliver(1, packet);
        p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(counted(&p.a, "stale_packets"), 2);
        assert_eq!(counted(&p.a, "bad_packets"), 0);
    }

    #[test]
    fn what_a_session_refuses_and_why() {
        let mut p = peers(settings(0));
        let error = |s: &mut Session, command: &str, params: &Value| {
            s.run(command, params).expect_err("refused").to_string()
        };
        // Another peer's character.
        let e = error(
            &mut p.a,
            "sim.input",
            &json!({"entity": p.walker.0, "forward": 1}),
        );
        assert!(
            e.contains("sim.input") && e.contains("peer 1 plays it"),
            "{e}"
        );
        // Nobody's character: a seat that named the walker leaves the scout to the world.
        let mut lone = Session::new(two_characters());
        lone.run("sim.start", &Value::Null).unwrap();
        lone.open_rollback(settings(0), Some(vec![p.walker]))
            .unwrap();
        let e = error(
            &mut lone,
            "sim.input",
            &json!({"entity": p.scout.0, "forward": 1}),
        );
        assert!(e.contains("nobody does"), "{e}");
        // A treatment is the host's hand on the moment.
        let e = error(
            &mut p.a,
            "sim.input",
            &json!({"entity": p.scout.0, "treat": {"bleeding": false}}),
        );
        assert!(e.contains("`treat`") && e.contains("net.leave"), "{e}");
        // More than one tick a frame, and seconds.
        let e = error(&mut p.a, "sim.step", &json!({"ticks": 2}));
        assert!(
            e.contains("`ticks` is 2") && e.contains("one tick a frame"),
            "{e}"
        );
        let e = error(&mut p.a, "sim.step", &json!({"seconds": 0.5}));
        assert!(
            e.contains("`seconds` is 0.5") && e.contains("30 ticks"),
            "{e}"
        );
        // A world command, a play command that acts on the moment, a load.
        let e = error(
            &mut p.a,
            "entity.add",
            &json!({"name": "Late", "position": [0, 0, 0]}),
        );
        assert!(e.contains("entity.add") && e.contains("net.leave"), "{e}");
        let e = error(&mut p.a, "sim.fire", &json!({"entity": p.scout.0}));
        assert!(e.contains("sim.fire") && e.contains("sim.input"), "{e}");
        let e = error(&mut p.a, "sim.load", &json!({"save": {}}));
        assert!(e.contains("sim.load") && e.contains("net.leave"), "{e}");
        // What takes no input alone takes none in a session either: the crate's refusal is
        // the one it always had.
        let e = error(&mut p.a, "sim.input", &json!({"entity": 1, "throttle": 1}));
        assert!(e.contains("takes no input"), "{e}");
        // Nothing of that changed anything.
        assert_eq!(p.a.rollback().unwrap().tick(), 0);
        // What the session shows of itself.
        let shown = p.a.run("sim.state", &Value::Null).unwrap();
        let rollback = &shown["rollback"];
        assert_eq!(rollback["seat"], 0);
        assert_eq!(rollback["peers"], 2);
        assert_eq!(rollback["own"], json!([p.scout.0]));
        assert_eq!(rollback["links"][1]["entities"], json!([p.walker.0]));
        assert_eq!(rollback["window_ticks"], 8);
        assert_eq!(rollback["waiting_for"], json!([]));
        assert_eq!(rollback["desync"], Value::Null);
        assert_eq!(rollback["input_delay_ticks"], 0);
    }

    #[test]
    fn a_step_waits_for_a_peer_that_did_not_join_and_for_one_beyond_the_window() {
        let mut a = Session::new(two_characters());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings(0), None).unwrap();
        let e = a
            .run("sim.step", &json!({"ticks": 1}))
            .expect_err("waits")
            .to_string();
        assert!(e.contains("peer 1 (not joined)"), "{e}");
        a.rollback_peer_joined(1, None).unwrap();
        // Nothing came of it: eight ticks on predictions, then the window.
        let mut steps = 0;
        while a.run("sim.step", &json!({"ticks": 1})).is_ok() {
            steps += 1;
        }
        assert_eq!(steps, 8);
        let e = a
            .run("sim.step", &json!({"ticks": 1}))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("peer 1 (its inputs are final to tick 0, 9 of 8 ticks back)"),
            "{e}"
        );
        // A step of no tick reads the inbox and sends the packets, and waits for nobody.
        assert_eq!(a.rollback_take_outbox().len(), 8);
        a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(a.rollback_take_outbox().len(), 1);
        assert_eq!(counted(&a, "frames"), 8);
        // The peer left: nothing waits for it, the ticks go on alone, and no tick is
        // confirmed (nobody else's input is to be known).
        a.rollback_peer_left(1).unwrap();
        a.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(a.rollback().unwrap().tick(), 9);
        // Alone in the session, every tick is confirmed as soon as it steps: nothing is left
        // to compare it with.
        assert_eq!(a.rollback().unwrap().confirmed_tick(), Some(9));
        assert!(a.rollback_take_outbox().is_empty());
        let e = a.rollback_peer_left(0).unwrap_err();
        assert!(e.contains("net.leave"), "{e}");
    }

    #[test]
    fn the_settings_and_the_seats_are_checked() {
        let mut s = Session::new(two_characters());
        let e = s
            .open_rollback(
                RollbackSettings {
                    peers: 1,
                    input_delay_ticks: 0,
                    ..RollbackSettings::default()
                },
                None,
            )
            .expect_err("not playing")
            .to_string();
        assert!(e.contains("sim.start"), "{e}");
        s.run("sim.start", &Value::Null).unwrap();
        let e = s
            .open_rollback(
                RollbackSettings {
                    peers: 1,
                    input_delay_ticks: 0,
                    ..RollbackSettings::default()
                },
                None,
            )
            .expect_err("one peer")
            .to_string();
        assert!(e.contains("`peers` is 1"), "{e}");
        let e = s
            .open_rollback(
                RollbackSettings {
                    peers: 2,
                    input_delay_ticks: 9,
                    ..RollbackSettings::default()
                },
                None,
            )
            .expect_err("delay")
            .to_string();
        assert!(e.contains("`input_delay_ticks` is 9"), "{e}");
        let e = s
            .join_rollback(RollbackSettings::default(), 0, None)
            .expect_err("seat 0")
            .to_string();
        assert!(e.contains("seat 0 opens"), "{e}");
        let e = s
            .join_rollback(RollbackSettings::default(), 2, None)
            .expect_err("no seat")
            .to_string();
        assert!(e.contains("seat 2 is no seat"), "{e}");
        // The crate is no character, and 99 is nothing.
        let e = s
            .open_rollback(RollbackSettings::default(), Some(vec![EntityId(1)]))
            .expect_err("crate")
            .to_string();
        assert!(e.contains("entity 1 has no `character`"), "{e}");
        let e = s
            .open_rollback(RollbackSettings::default(), Some(vec![EntityId(99)]))
            .expect_err("no entity")
            .to_string();
        assert!(e.contains("entity 99 is not in the world"), "{e}");
        let e = s
            .open_rollback(
                RollbackSettings::default(),
                Some(vec![EntityId(3), EntityId(3)]),
            )
            .expect_err("twice")
            .to_string();
        assert!(e.contains("twice"), "{e}");
        s.open_rollback(RollbackSettings::default(), None).unwrap();
        let e = s
            .open_rollback(RollbackSettings::default(), None)
            .expect_err("already")
            .to_string();
        assert!(e.contains("already"), "{e}");
        // A run that started is no start of a session.
        let mut t = Session::new(two_characters());
        t.run("sim.start", &Value::Null).unwrap();
        t.run("sim.step", &json!({"ticks": 1})).unwrap();
        let e = t
            .open_rollback(RollbackSettings::default(), None)
            .expect_err("tick 1")
            .to_string();
        assert!(e.contains("at tick 1"), "{e}");
        // A world that steps on its input.
        let mut world = two_characters();
        world.view.turn_based = true;
        let mut u = Session::new(world);
        u.run("sim.start", &Value::Null).unwrap();
        let e = u
            .open_rollback(RollbackSettings::default(), None)
            .expect_err("turns")
            .to_string();
        assert!(e.contains("steps on its input"), "{e}");
    }

    #[test]
    fn a_session_ends_with_leave_and_with_stop() {
        let mut p = peers(settings(0));
        frame(&mut p, None, None).unwrap();
        assert!(p.a.leave_rollback());
        assert!(!p.a.leave_rollback());
        assert!(p.a.rollback_json().is_none());
        assert!(p.a.rollback_take_outbox().is_empty());
        // Alone again: a world command runs, and a step is a step.
        p.a.run(
            "entity.add",
            &json!({"name": "Late", "position": [0, 0, 0]}),
        )
        .unwrap();
        p.a.run("sim.step", &json!({"ticks": 3})).unwrap();
        // A stop ends the session of the other peer.
        p.b.run("sim.stop", &json!({})).unwrap();
        assert!(p.b.rollback().is_none());
    }

    #[test]
    fn a_peer_joined_twice_or_playing_what_another_plays_is_refused() {
        let mut p = peers(settings(0));
        let e = p.a.rollback_peer_joined(1, None).unwrap_err();
        assert!(e.contains("joined already"), "{e}");
        let e = p.a.rollback_peer_joined(0, None).unwrap_err();
        assert!(e.contains("own"), "{e}");
        let e = p.a.rollback_peer_joined(7, None).unwrap_err();
        assert!(e.contains("no seat of a session"), "{e}");
        // Three peers: the third finds no free character by the default rule.
        let mut c = Session::new(two_characters());
        c.run("sim.start", &Value::Null).unwrap();
        let e = c
            .join_rollback(
                RollbackSettings {
                    peers: 3,
                    input_delay_ticks: 0,
                    ..RollbackSettings::default()
                },
                2,
                None,
            )
            .expect_err("no third character")
            .to_string();
        assert!(e.contains("no character is free for seat 2"), "{e}");
    }

    /// The example world with a third character, `Cara`, four metres east of the `Scout`.
    fn three_characters() -> World {
        let mut world = two_characters();
        world
            .add_entity(EntityDraft {
                name: "Cara".into(),
                position: [4.0, 0.0, 0.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        world
    }

    /// The record of the third character's peer at its frame `at`: Cara walks backwards and
    /// runs every fourth frame, and jumps at frame 5.
    fn record_c(at: u64) -> Value {
        if at == 5 {
            json!({"forward": -1, "jump": true})
        } else {
            json!({"forward": -1, "run": at.is_multiple_of(4)})
        }
    }

    /// Three seats over a link of no latency: `a` and `b` step a frame each, `c` from the
    /// frame it is in. The packets reach the others at once.
    struct Three {
        a: Session,
        b: Session,
        /// The third peer; it plays only while `c_plays`.
        c: Session,
        c_plays: bool,
        scout: EntityId,
        walker: EntityId,
        cara: EntityId,
        inputs: Vec<(u64, char, Value)>,
        /// The world every session plays.
        world: World,
    }

    fn three(settings: RollbackSettings, with_c: bool) -> Three {
        three_in(three_characters(), settings, with_c)
    }

    /// [`three`] over `world`.
    fn three_in(world: World, settings: RollbackSettings, with_c: bool) -> Three {
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, None).unwrap();
        a.rollback_peer_joined(1, None).unwrap();
        let mut b = Session::new(world.clone());
        b.run("sim.start", &Value::Null).unwrap();
        b.join_rollback(settings, 1, None).unwrap();
        b.rollback_peer_joined(0, None).unwrap();
        let cara = characters(&world)[2];
        let scout = a.rollback().unwrap().own()[0];
        let walker = b.rollback().unwrap().own()[0];
        let mut c = Session::new(world.clone());
        if with_c {
            c.run("sim.start", &Value::Null).unwrap();
            c.join_rollback(settings, 2, Some(vec![cara])).unwrap();
            c.rollback_peer_joined(0, None).unwrap();
            c.rollback_peer_joined(1, None).unwrap();
            a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
            b.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        } else {
            a.rollback_peer_left(2).unwrap();
            b.rollback_peer_left(2).unwrap();
        }
        Three {
            a,
            b,
            c,
            c_plays: with_c,
            scout,
            walker,
            cara,
            inputs: Vec::new(),
            world,
        }
    }

    /// Steps `t.which` (`ticks` ticks) and hands what it has to say to the others by seat:
    /// the session is taken out of `t` for it and put back.
    macro_rules! stepped {
        ($t:expr, $which:ident, $ticks:expr) => {{
            let mut own = std::mem::replace(&mut $t.$which, Session::new(three_characters()));
            own.run("sim.step", &json!({"ticks": $ticks})).unwrap();
            let from = own.rollback().unwrap().seat();
            for (seat, packet) in own.rollback_take_outbox() {
                let other: &mut Session = match (from, seat) {
                    (0, 1) | (2, 1) => &mut $t.b,
                    (0, 2) | (1, 2) => &mut $t.c,
                    (1, 0) | (2, 0) => &mut $t.a,
                    _ => panic!("no such pair of seats: {from} to {seat}"),
                };
                other.rollback_deliver(from, packet);
            }
            $t.$which = own;
        }};
    }

    /// What a host steps a peer at, about to step tick `at`: nothing while it waits for
    /// another within the rollback window, one tick, and the ticks of a catch-up while the
    /// peer is behind the present (a late joiner: several, without input). The second is
    /// whether the peer plays this frame.
    fn host_step(own: &Session, at: u64, until: u64) -> (u64, bool) {
        let rollback = own.rollback().unwrap();
        let waiting = !rollback.waiting_for(at).is_empty();
        let ticks = if at > until || waiting {
            0
        } else {
            1 + rollback.catch_up_ticks()
        };
        (ticks, rollback.plays_now())
    }

    /// One frame of the three as a host runs them: each peer that plays is given the record
    /// of the tick it is about to step (the reference's frame) when it steps and plays, steps
    /// what a host steps, and the packets reach the others at once. The records go to the
    /// reference's list with the frame they were sent at.
    fn frame_three(t: &mut Three, c_plays: bool) {
        frame_three_to(t, c_plays, u64::MAX)
    }

    /// [`frame_three`] with no peer stepping past tick `until`.
    fn frame_three_to(t: &mut Three, c_plays: bool, until: u64) {
        let (ticks_a, plays_a) = host_step(&t.a, t.a.rollback().unwrap().tick() + 1, until);
        let (ticks_b, plays_b) = host_step(&t.b, t.b.rollback().unwrap().tick() + 1, until);
        let (ticks_c, plays_c) = if c_plays {
            host_step(&t.c, t.c.rollback().unwrap().tick() + 1, until)
        } else {
            (0, false)
        };
        for (which, ticks, plays, id) in [
            ('a', ticks_a, plays_a, t.scout),
            ('b', ticks_b, plays_b, t.walker),
            ('c', ticks_c, plays_c, t.cara),
        ] {
            // A peer that steps without playing (a holder a joined peer did not hear yet)
            // lets go: `give_empty` gives the released record of its newest one, and the
            // reference steps the same. The frame of the reference is the tick it is at, plus
            // one, and the record is for that tick and the delay.
            if !plays && ticks > 0 {
                let own: &Session = match which {
                    'a' => &t.a,
                    'b' => &t.b,
                    _ => &t.c,
                };
                let at = own.rollback().unwrap().tick() + 1;
                let newest = t
                    .inputs
                    .iter()
                    .rev()
                    .find(|(kept, who, _)| *who == which && *kept < at)
                    .map(|(_, _, input)| input.clone());
                let released = newest.map_or_else(
                    || json!({"forward": 0, "right": 0}),
                    |kept| {
                        let mut kept = kept.clone();
                        kept["forward"] = json!(0);
                        kept["right"] = json!(0);
                        kept["jump"] = json!(false);
                        kept["run"] = json!(false);
                        kept
                    },
                );
                t.inputs.push((at, which, released));
            }
            if !plays || ticks == 0 {
                continue;
            }
            let own: &mut Session = match which {
                'a' => &mut t.a,
                'b' => &mut t.b,
                _ => &mut t.c,
            };
            // The frame of the reference is the tick the peer is at, plus one.
            let at = own.rollback().unwrap().tick() + 1;
            let given = match which {
                'a' => Some(records(at).0),
                'b' => records(at).1,
                _ => Some(record_c(at)),
            };
            if let Some(given) = given {
                own.run("sim.input", &with_entity(given.clone(), id))
                    .unwrap();
                t.inputs.push((at, which, given));
            }
        }
        stepped!(t, a, ticks_a);
        stepped!(t, b, ticks_b);
        if c_plays {
            stepped!(t, c, ticks_c);
        }
    }

    /// Frames until every peer that plays is at `ticks` (a late joiner catches up on the
    /// way, and the others wait for it within the window), then six in which nobody steps.
    fn run_three_to(t: &mut Three, ticks: u64) {
        for _ in 0..2_000 {
            frame_three_to(t, t.c_plays, ticks);
            let at = |own: &Session| own.rollback().unwrap().tick();
            if at(&t.a) >= ticks && at(&t.b) >= ticks && (!t.c_plays || at(&t.c) >= ticks) {
                settle_three(t);
                return;
            }
        }
        panic!("the three did not reach tick {ticks}");
    }

    /// Six frames in which nobody steps: the links are read and the last ticks confirmed.
    fn settle_three(t: &mut Three) {
        for _ in 0..6 {
            stepped!(t, a, 0);
            stepped!(t, b, 0);
            if t.c_plays {
                stepped!(t, c, 0);
            }
        }
    }

    /// A session alone that plays the three characters with the records of `inputs` (the
    /// frame each was sent at, who sent it, the record), with the input delay: the frame a
    /// record is for is the frame it was sent at plus the delay.
    fn reference_three(inputs: &[(u64, char, Value)], frames: u64, delay: u64) -> Session {
        reference_in(three_characters(), inputs, frames, delay)
    }

    /// [`reference_three`] over `world`.
    fn reference_in(
        world: World,
        inputs: &[(u64, char, Value)],
        frames: u64,
        delay: u64,
    ) -> Session {
        let mut s = Session::new(world);
        s.run("sim.start", &Value::Null).unwrap();
        let ids = characters(s.live().unwrap().world());
        for frame in 1..=frames {
            for (at, who, input) in inputs {
                if *at + delay == frame {
                    let id = ids[usize::from(u8::try_from(*who).unwrap_or(0) - b'a')];
                    s.run("sim.input", &with_entity(input.clone(), id)).unwrap();
                }
            }
            s.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        s
    }

    #[test]
    fn a_peer_that_joins_late_replays_the_confirmed_log_and_ends_on_the_same_hash() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three(settings, false);
        // Nobody waits for the seat that is absent at the start: thirty frames step.
        for _ in 1..=30 {
            frame_three(&mut t, false);
        }
        assert_eq!(t.a.rollback().unwrap().tick(), 30);
        assert_eq!(t.b.rollback().unwrap().tick(), 30);
        assert!(t.a.rollback().unwrap().waiting_for(31).is_empty());
        // What `a` holds for a late joiner: the records of every confirmed tick and the hash
        // of the newest one.
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        assert!(head.tick >= 28, "confirmed to {}", head.tick);
        assert!(!log.is_empty(), "the log holds the records");
        assert!(log.iter().all(|tick| tick.tick <= head.tick));
        let mut c = Session::new(three_characters());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        // The welcome told it who is present before anything replayed (as a relay's does):
        // the records it replays are kept as theirs.
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_peer_joined(1, None).unwrap();
        c.rollback_catch_up(log, head)
            .expect("the snapshot replays to its hash");
        assert_eq!(c.rollback().unwrap().tick(), head.tick);
        assert_eq!(c.live().unwrap().state_hash(), head.hash);
        assert_eq!(counted(&c, "catch_up_ticks"), head.tick);
        assert_eq!(c.rollback().unwrap().confirmed_tick(), Some(head.tick));
        // The others are told it joined: where they stand is what their packets say, so it
        // waits for the first of them (the barrier), then catches up with the present,
        // several ticks a frame and without input, and plays from two ticks behind it. The
        // others wait for it within the window meanwhile.
        t.a.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.b.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.a.rollback_known_through(2, head.tick).unwrap();
        t.b.rollback_known_through(2, head.tick).unwrap();
        assert!(
            !c.rollback().unwrap().waiting_for(head.tick + 1).is_empty(),
            "the joiner waits for the others' first packets"
        );
        t.c = c;
        t.c_plays = true;
        let behind = 30 - head.tick;
        let ticks = 60;
        run_three_to(&mut t, ticks);
        assert!(counted(&t.c, "catch_up_ticks") >= head.tick + behind);
        assert_eq!(t.a.rollback().unwrap().tick(), ticks);
        assert_eq!(t.b.rollback().unwrap().tick(), ticks);
        assert_eq!(t.c.rollback().unwrap().tick(), ticks);
        let mut expected = reference_three(&t.inputs, ticks, 2);
        let hash = hash_of(&mut expected);
        for (who, s) in [("a", &mut t.a), ("b", &mut t.b)] {
            assert_eq!(hash_of(s), hash, "peer {who}");
            assert!(s.rollback().unwrap().desync().is_none(), "peer {who}");
        }
        assert_eq!(hash_of(&mut t.c), hash, "peer c");
        assert!(t.c.rollback().unwrap().desync().is_none());
        assert_eq!(t.c.rollback().unwrap().confirmed_tick(), Some(ticks));
    }

    /// A late joiner's replay runs what the scripts of a tick do, as a step does
    /// (2026-12-21, Kindle Isle): the judge sets its clock's variable every sixth tick, and
    /// the joiner's replay stood on another hash from the first of those ticks while the
    /// ticks before them matched, because the replay stepped from outside any command, where
    /// the gate of a session of peers refused the script's `var.set`. The replay's ticks step
    /// nested, as a step's do.
    #[test]
    fn a_late_joiner_s_replay_runs_what_the_scripts_of_a_tick_do_as_a_step_does() {
        let mut world = two_characters();
        world.vars.insert("count".to_owned(), VarValue::Number(0.0));
        world.scripts.push(Script {
            id: "clock".to_owned(),
            when: ScriptWhen::Tick {
                event: TickEvent::Tick,
                period_ticks: 6,
            },
            source: "emit(\"var.set\", #{name: \"count\", value: variable(\"count\") + 6.0});"
                .to_owned(),
        });
        world.validate().unwrap();
        let settings = RollbackSettings::default();
        // The opener alone: the other seat is absent at the start, and thirteen ticks step,
        // two of them with the script due.
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, None).unwrap();
        a.rollback_peer_left(1).unwrap();
        for _ in 0..13 {
            a.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        let head = a.rollback().unwrap().confirmed().expect("a confirmed tick");
        assert!(head.tick >= 12, "confirmed to {}", head.tick);
        assert_eq!(
            a.live().unwrap().world().vars.get("count"),
            Some(&VarValue::Number(12.0)),
            "the opener's script ran at ticks 6 and 12"
        );
        let log = a.rollback().unwrap().log_since(0);
        let mut c = Session::new(world);
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 1, None).unwrap();
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_catch_up(log, head)
            .unwrap_or_else(|e| panic!("the snapshot replays to its hash: {e}"));
        assert_eq!(
            c.live().unwrap().world().vars.get("count"),
            Some(&VarValue::Number(12.0)),
            "the joiner's script ran at ticks 6 and 12"
        );
        assert_eq!(c.live().unwrap().state_hash(), head.hash);
        assert_eq!(c.rollback().unwrap().tick(), head.tick);
    }

    /// The example world with a second character and a judge's clock: a script due every
    /// sixth tick adds 6 to `count` with `var.set`, a command of the game master's, which the
    /// gate of a session of peers refuses when it reaches the session from outside a command.
    fn clocked_world() -> World {
        let mut world = two_characters();
        world.vars.insert("count".to_owned(), VarValue::Number(0.0));
        world.scripts.push(Script {
            id: "clock".to_owned(),
            when: ScriptWhen::Tick {
                event: TickEvent::Tick,
                period_ticks: 6,
            },
            source: "emit(\"var.set\", #{name: \"count\", value: variable(\"count\") + 6.0});"
                .to_owned(),
        });
        world.validate().unwrap();
        world
    }

    /// The value of the clock's variable in what `session` runs.
    fn count_of(session: &Session) -> Option<&VarValue> {
        session.live().unwrap().world().vars.get("count")
    }

    /// A late record makes a peer step its ticks again, and the scripts of those ticks run as
    /// they did on the first pass: the rollback is prepared inside the handler of `sim.step`
    /// (`rollback::prepare`), so its ticks are nested in a command as the frame's own are, and
    /// the gate of the session does not refuse what they emit (2026-12-21, the audit of every
    /// path that steps a tick). With the input delay 0, `a` hears of `b` a frame late, steps
    /// the tick of each record of `b` that changes on a prediction and again from a snapshot
    /// when the real record comes. The walker's record changes at his first frame, and at
    /// frames 12 and 24 (a jump, at the clock's own ticks) and the frame after each (the
    /// jump let go): five
    /// ticks are stepped again, two of them with the clock due. Both peers end on the hash of
    /// one session, the clock counted once a tick: 30. (Until 2026-12-21 more ticks were
    /// stepped again: a record kept as it was given differed from the one the simulation
    /// stored, scaled onto the unit disc, so a record come for a tick already stepped with
    /// it asked for a rollback again.)
    #[test]
    fn a_rollback_runs_the_scripts_of_its_ticks_again_as_the_first_pass_did() {
        let mut p = peers_in(clocked_world(), settings(0));
        let mut inputs: Vec<(u64, char, Value)> = Vec::new();
        for at in 1..=30 {
            let (a, _) = records(at);
            let b = if at == 12 || at == 24 {
                json!({"forward": 0.5, "right": -1, "jump": true})
            } else if at == 13 || at == 25 {
                json!({"forward": 0.5, "right": -1, "jump": false})
            } else {
                json!({"forward": 0.5, "right": -1})
            };
            frame(&mut p, Some(a.clone()), Some(b.clone())).unwrap();
            inputs.push((at, 'a', a));
            inputs.push((at, 'b', b));
        }
        assert_eq!(counted(&p.a, "rollbacks"), 5, "`a` rolled back");
        assert_eq!(
            counted(&p.a, "resimulated_ticks"),
            5,
            "`a` stepped ticks 1, 12, 13, 24 and 25 again"
        );
        for (who, s) in [("a", &p.a), ("b", &p.b)] {
            assert_eq!(
                count_of(s),
                Some(&VarValue::Number(30.0)),
                "the clock of peer {who} counted ticks 6, 12, 18, 24 and 30 once each"
            );
            assert!(s.rollback().unwrap().desync().is_none(), "peer {who}");
        }
        let mut expected = reference_in(clocked_world(), &inputs, 30, 0);
        assert_eq!(count_of(&expected), Some(&VarValue::Number(30.0)));
        let hash = hash_of(&mut expected);
        assert_eq!(
            hash_of(&mut p.a),
            hash,
            "peer a, which stepped its ticks again"
        );
        assert_eq!(hash_of(&mut p.b), hash, "peer b");
    }

    /// A world with a car on flat ground and the two characters of a session of two: the
    /// driver, seated in it from the start (a kept seat), and `Walker` beside the road. A
    /// script takes the driver's health in the tick `at` and every `at` ticks on, inside the
    /// tick as every peer runs it: a driver that is shot at the wheel.
    fn dead_driver_world(at: u64) -> World {
        let mut world = World::new("the dead driver's road", 7);
        world.terrain = Some(Terrain {
            size_m: 2048.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        world.environment.wind_speed_mps = 0.0;
        let mut driver_seat = Seat::at("driver", [-0.4, 0.0, -0.5], [-1.6, 0.0, -0.5]);
        driver_seat.role = "driver".to_owned();
        let car = world
            .add_entity(EntityDraft {
                name: "Car".to_owned(),
                position: [0.0, 0.65, 0.0],
                components: vec![
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: [1.8, 0.6, 4.0],
                        ..Shape::default()
                    }),
                    Component::Body(Body::of_mass(1200.0)),
                    Component::Vehicle(Vehicle {
                        wheels: vec![
                            Wheel {
                                steer: true,
                                ..Wheel::at([-0.8, 0.0, -1.3])
                            },
                            Wheel {
                                steer: true,
                                ..Wheel::at([0.8, 0.0, -1.3])
                            },
                            Wheel {
                                drive: true,
                                ..Wheel::at([-0.8, 0.0, 1.3])
                            },
                            Wheel {
                                drive: true,
                                ..Wheel::at([0.8, 0.0, 1.3])
                            },
                        ],
                        seats: vec![driver_seat],
                        ..Vehicle::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world
            .add_entity(EntityDraft {
                name: "Driver".to_owned(),
                position: [-0.4, 0.65, -0.5],
                components: vec![
                    Component::Character(Character {
                        seated: Some(SeatTaken {
                            vehicle: car,
                            seat: "driver".to_owned(),
                        }),
                        ..Character::default()
                    }),
                    Component::Health(Health {
                        max: 100.0,
                        current: 100.0,
                        ..Health::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world
            .add_entity(EntityDraft {
                name: "Walker".to_owned(),
                position: [6.0, 0.0, 6.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        world.scripts.push(Script {
            id: "down_the_driver".to_owned(),
            when: ScriptWhen::Tick {
                event: TickEvent::Tick,
                period_ticks: at,
            },
            source: "emit(\"entity.set_component\", #{id: \"Driver\", component: #{type: \
                     \"health\", max: 100.0, current: 0.0}});"
                .to_owned(),
        });
        world.validate().unwrap();
        world
    }

    /// The car of `session`: its id, how fast it goes, and the most any of its wheels is
    /// driven.
    fn car_of(session: &Session) -> (EntityId, f64, f64) {
        let sim = session.live().unwrap();
        let car = sim
            .world()
            .entities()
            .find(|entity| entity.name == "Car")
            .map(|entity| entity.id)
            .expect("the car");
        let state = sim.vehicle(car).expect("a vehicle");
        let driven = state
            .wheels
            .iter()
            .map(|wheel| wheel.drive_torque_nm.abs())
            .fold(0.0, f64::max);
        (car, state.speed_mps, driven)
    }

    /// A driver that goes down while the session plays lets go of the wheel on every peer,
    /// and the replay of the log steps the same: the driver's peer gave its record once (the
    /// throttle held) and nothing after; a script takes the driver's health in tick 120,
    /// inside the tick; from the next tick its seat asks nothing on both peers, the car
    /// coasts, and both end on the hash of one session that played both with the same
    /// records, whose car goes at the same speed at every tick. (Until 2026-12-28 the dead
    /// driver's held record kept driving the car on every peer alike: the hashes agreed on a
    /// car nobody drove.)
    #[test]
    fn a_driver_that_goes_down_in_a_session_lets_go_on_every_peer_and_in_the_replay() {
        let (frames, down_at) = (200u64, 120u64);
        let world = dead_driver_world(down_at);
        let mut p = peers_in(world.clone(), settings(2));
        // The session alone that plays the driver's record, stepped a frame at a time as the
        // peers are: its record is stored at frame `at + delay`, as a peer's input delay
        // makes its peers step it ([`reference_in`]). The walker's peer gives nothing: an
        // empty record is what its character would do anyway, and is kept nowhere.
        let mut expected = Session::new(world);
        expected.run("sim.start", &Value::Null).unwrap();
        let ids = characters(expected.live().unwrap().world());
        let driver = p.scout;
        let mut driving = None;
        for at in 1..=frames {
            // The driver's peer gives its record once, the throttle held; the walker stands.
            let a = (at == 1).then(|| json!({"throttle": 1.0}));
            frame(&mut p, a, None).unwrap();
            if at == 1 + 2 {
                expected
                    .run("sim.input", &with_entity(json!({"throttle": 1.0}), ids[0]))
                    .unwrap();
            }
            expected.run("sim.step", &json!({"ticks": 1})).unwrap();
            // Step by step, the car of both peers goes as the one session's does.
            let (_, mine, _) = car_of(&p.a);
            let (_, theirs, _) = car_of(&p.b);
            let (_, alone, _) = car_of(&expected);
            assert!(
                (mine - alone).abs() < 1e-9 && (theirs - alone).abs() < 1e-9,
                "tick {at}: the car goes {mine} and {theirs} on the peers, {alone} alone"
            );
            if at == down_at - 1 {
                let (_, speed, driven) = car_of(&p.a);
                assert!(driven > 0.0 && speed > 3.0, "the car goes: {speed}");
                assert_eq!(p.a.live().unwrap().input(driver).unwrap().throttle, 1.0);
                driving = Some(speed);
            }
            if at == down_at {
                // The tick of the down: the script ran inside it, after its step's physics.
                assert!(p.a.live().unwrap().is_dead(driver), "the driver is dead");
                assert!(
                    p.a.live().unwrap().input(driver).unwrap().throttle == 1.0,
                    "the tick it went down in stepped its record as it was"
                );
            }
        }
        let driving = driving.expect("the tick before the down was stepped");
        let check = |who: &str, session: &Session| {
            let sim = session.live().unwrap();
            assert!(sim.is_dead(driver), "{who}: the driver is dead");
            let held = sim.input(driver).expect("the record is kept");
            assert!(
                held.is_idle(),
                "{who}: what the seat held is let go: {held:?}"
            );
            let (_, speed, driven) = car_of(session);
            assert_eq!(driven, 0.0, "{who}: nothing drives the car");
            assert!(speed < driving, "{who}: it coasts, {driving} then {speed}");
        };
        check("peer a", &p.a);
        check("peer b", &p.b);
        check("the replay", &expected);
        for s in [&p.a, &p.b] {
            assert!(s.rollback().unwrap().desync().is_none());
            assert_eq!(counted(s, "rollbacks"), 0, "nothing was predicted wrong");
        }
        assert_eq!(hash_of(&mut p.a), hash_of(&mut p.b), "the peers agree");
        assert_eq!(
            hash_of(&mut p.a),
            hash_of(&mut expected),
            "as one session that played both"
        );
    }

    /// A world with the car of the dead driver and a third character for the joiner's seat:
    /// the driver, seated from the start, `Walker` and `Cara`. A script takes the driver's
    /// health in tick 40 and every 40 ticks on: the driver goes down in its seat while three
    /// peers play. (A script cannot fire a gun: `triggers.rs` lets a rule run world commands
    /// and a few of play, not `sim.fire`. The round through the door is the sim's `slumped`
    /// test's; here a ray stands in for it, on every peer and in the replay.)
    fn slumped_driver_world() -> World {
        let mut world = dead_driver_world(40);
        world
            .add_entity(EntityDraft {
                name: "Cara".to_owned(),
                position: [8.0, 0.0, 8.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        world.validate().unwrap();
        world
    }

    /// Where the car of the dead driver settles, and the seat's place over its origin.
    const SEAT_X: f64 = -0.4;
    const SEAT_Z: f64 = -0.5;
    /// The height of the chest of the driver once it slumps in its seat, world metres: the
    /// car's body settles at 0.568 m, the chest of a standing body of its height is 0.65 of
    /// 1.8 m over its base, and the slump takes it down by half of `SLUMPED_HEAD_DROP_M`.
    const SLUMPED_CHEST_Y: f64 = 0.568 + 0.65 * 1.8 - 0.5 * gamecraft_sim::SLUMPED_HEAD_DROP_M;
    /// Where a body lying on its side from the seat's base stuck out of the car (1.3 m west of
    /// the seat, on the ground), as the picture drew it until 2026-12-28.
    const LYING_WEST_X: f64 = SEAT_X - 1.3;

    /// The entity a ray meets from `from` along `dir` for `max_m` in `session`, as
    /// `query.raycast` says it: the character's id, or none.
    fn ray_meets(session: &mut Session, from: [f64; 3], dir: [f64; 3], max_m: f64) -> Value {
        session
            .run(
                "query.raycast",
                &json!({"origin": from, "direction": dir, "max_m": max_m}),
            )
            .unwrap()
    }

    /// The character a ray's answer names, when it is an entity or a character.
    fn ray_entity(r: &Value) -> Option<u64> {
        r.get("kind")
            .and_then(|k| k.as_str())
            .is_some_and(|k| k == "entity" || k == "character")
            .then(|| r.get("entity").and_then(|v| v.as_u64()))
            .flatten()
    }

    /// A driver that goes down in its seat slumps there on two peers, on a joiner that comes
    /// late, and in the replay: a ray through the door at the height of the seated chest meets
    /// the dead driver on every one of them, and a ray where the lying body stuck out of the
    /// car meets nobody; all end on the hash of one session that stepped the log, none
    /// desynced.
    #[test]
    fn a_driver_down_in_its_seat_is_met_there_on_two_peers_on_a_late_joiner_and_in_the_replay() {
        // Nobody's record drives: the car stands, and the script downs the driver inside its
        // tick on every peer and in the replay of the log (the oracle replays movement only).
        let mut t = late_join_over_slow_link(slumped_driver_world(), |_, _| None);
        let driver = characters(&t.world)[0];
        let through_the_door = ([SEAT_X - 10.0, SLUMPED_CHEST_Y, SEAT_Z], [1.0, 0.0, 0.0]);
        let where_it_lay = ([LYING_WEST_X, 0.3, SEAT_Z], [0.0, -1.0, 0.0]);
        let replay = {
            let log = t.a.rollback().unwrap().log_since(1);
            let ticks = t.a.rollback().unwrap().tick();
            reference_of_log_in(t.world.clone(), &log, ticks)
        };
        let mut replay = replay;
        let hash = hash_of(&mut replay);
        let mut others: Vec<(&str, &mut Session)> = vec![
            ("a", &mut t.a),
            ("b", &mut t.b),
            ("c", &mut t.c),
            ("the replay", &mut replay),
        ];
        for (who, s) in others.iter_mut() {
            let sim = s.live().unwrap();
            assert!(sim.is_dead(driver), "{who}: the driver is dead");
            assert!(sim.seated(driver).is_some(), "{who}: in its seat still");
            assert!(
                sim.body_place(driver).is_some_and(|p| p.is_down()),
                "{who}: the engine has it down in its seat"
            );
            let body = sim.seated_body(driver);
            let ray = ray_meets(s, through_the_door.0, through_the_door.1, 20.0);
            assert_eq!(
                ray_entity(&ray),
                Some(driver.0),
                "{who}: a ray through the door at {SLUMPED_CHEST_Y} meets the driver; the ray \
                 says {ray}; its body {body:?}"
            );
            let ray = ray_meets(s, where_it_lay.0, where_it_lay.1, 3.0);
            assert!(
                ray_entity(&ray) != Some(driver.0),
                "{who}: nothing of the driver lies where the body on its side stuck out: {ray}"
            );
        }
        for (who, s) in [("a", &mut t.a), ("b", &mut t.b), ("c", &mut t.c)] {
            assert_eq!(hash_of(s), hash, "peer {who}");
            assert!(
                s.rollback().unwrap().desync().is_none(),
                "peer {who}: {:?}",
                s.rollback().unwrap().desync()
            );
        }
    }

    /// A world with the car of the dead driver, its driver down from tick 10, and `Walker`
    /// beside the driver's door with a `drag` block, facing the car: it takes the driver out
    /// of its seat and drags it away while three peers play.
    fn dragged_driver_world() -> World {
        let mut world = dead_driver_world(10);
        let walker = world
            .entities()
            .find(|e| e.name == "Walker")
            .map(|e| e.id)
            .expect("Walker");
        {
            let entity = world.entity_mut(walker).unwrap();
            entity.position = [-1.6, 0.0, -0.5];
            entity.rotation_y_deg = 270.0;
            entity.character_mut().unwrap().drag = Some(Default::default());
        }
        world
            .add_entity(EntityDraft {
                name: "Cara".to_owned(),
                position: [8.0, 0.0, 8.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        world.validate().unwrap();
        world
    }

    /// Walker's record: a press of `grab` in tick 20, once the driver is down in its seat,
    /// and from tick 30 its forward, which backs it away from the body (west).
    fn drag_record(who: char, at: u64) -> Option<Value> {
        // Walker's alone: the dead driver and Cara give none.
        if who != 'b' {
            return None;
        }
        match at {
            20 => Some(json!({"grab": true})),
            30.. => Some(json!({"forward": 1})),
            _ => None,
        }
    }

    /// A body taken out of a seat and dragged is dragged alike on two peers, on a joiner that
    /// comes late, and in the replay: the driver is out of its seat, Walker drags it, and the
    /// body lies west of the car on every one of them; all end on the hash of one session
    /// that stepped the log, none desynced. The play command of the drag is refused in a
    /// session of peers: the record is the way.
    #[test]
    fn a_body_dragged_out_of_a_seat_is_dragged_alike_on_two_peers_on_a_late_joiner_and_in_the_replay()
     {
        let mut t = late_join_over_slow_link(dragged_driver_world(), drag_record);
        let driver = characters(&t.world)[0];
        let walker = t.walker;
        let replay = {
            let log = t.a.rollback().unwrap().log_since(1);
            let ticks = t.a.rollback().unwrap().tick();
            reference_of_log_in(t.world.clone(), &log, ticks)
        };
        let mut replay = replay;
        let hash = hash_of(&mut replay);
        let mut others: Vec<(&str, &mut Session)> = vec![
            ("a", &mut t.a),
            ("b", &mut t.b),
            ("c", &mut t.c),
            ("the replay", &mut replay),
        ];
        for (who, s) in others.iter_mut() {
            let sim = s.live().unwrap();
            assert!(
                sim.seated(driver).is_none(),
                "{who}: the driver left its seat"
            );
            assert_eq!(
                sim.dragging_of(driver),
                Some(walker),
                "{who}: Walker drags the driver"
            );
            // Out by the exit search and dragged from there: the driver lies on the ground,
            // more than a metre and a half from its seat, its shoulders at Walker's hands.
            let at = sim.world().entity(driver).unwrap().position;
            assert!(at[1] < 0.3, "{who}: on the ground: {at:?}");
            // The car's driver's seat is at [-0.4, 0, -0.5] in its frame (`dead_driver_world`).
            let car = sim
                .world()
                .entities()
                .find(|e| e.name == "Car")
                .map(|e| e.position)
                .expect("the car");
            let dx = at[0] - car[0] + 0.4;
            let dz = at[2] - car[2] + 0.5;
            assert!(
                (dx * dx + dz * dz).sqrt() > 1.5,
                "{who}: the body was dragged from its seat: {at:?}"
            );
            let dragging = sim.drag(walker).expect("Walker drags");
            let point = dragging.point;
            assert!(
                (point[2] + 0.3 + gamecraft_sim::drag::DRAG_HANDS_AHEAD_M).abs() < 0.15,
                "{who}: the shoulders at the hands: {point:?}"
            );
        }
        let hashes: Vec<(&str, String)> = [("a", &mut t.a), ("b", &mut t.b), ("c", &mut t.c)]
            .iter_mut()
            .map(|(who, s)| (*who, hash_of(s)))
            .collect();
        for (who, s) in [("a", &mut t.a), ("b", &mut t.b), ("c", &mut t.c)] {
            assert_eq!(
                hash_of(s),
                hash,
                "peer {who}: the peers {hashes:?}, the replay {hash}"
            );
            assert!(
                s.rollback().unwrap().desync().is_none(),
                "peer {who}: {:?}",
                s.rollback().unwrap().desync()
            );
        }
        // The play command of the drag is refused in a session of peers: the record is the way.
        let e =
            t.b.run("body.release", &json!({"entity": driver}))
                .unwrap_err()
                .to_string();
        assert!(
            e.contains("body.release") && e.contains("input records only"),
            "{e}"
        );
    }

    /// What [`Session::nested`] does, on its own: a command run inside it is a tick's. In a
    /// session of peers the gate refuses the same command sent from outside, and the journal
    /// keeps what passes from outside only.
    #[test]
    fn nested_in_a_command_a_command_passes_the_gate_of_the_peers_and_is_not_journaled() {
        let mut a = Session::new(two_characters());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(RollbackSettings::default(), None).unwrap();
        a.rollback_peer_joined(1, None).unwrap();
        let set = json!({"name": "count", "value": 1});
        let refused = a.run("var.set", &set).unwrap_err().to_string();
        assert!(refused.contains("session of peers"), "{refused}");
        let entries = |s: &Session| s.journal().map_or(0, |journal| journal.entries.len());
        let before = entries(&a);
        a.nested(|s| s.run("var.set", &set)).unwrap();
        assert_eq!(
            a.live().unwrap().world().vars.get("count"),
            Some(&VarValue::Number(1.0)),
            "nested, the command ran"
        );
        assert_eq!(entries(&a), before, "a nested command is not journaled");
        // From outside, once the session of peers ended, the same command is kept: it is the
        // host's.
        assert!(a.leave_rollback());
        a.run("var.set", &set).unwrap();
        assert_eq!(entries(&a), before + 1, "the host's command is journaled");
    }

    /// A peer that joins late over a link of three frames, while the others are some ticks
    /// ahead and go on stepping: its first ticks step on predictions, the records come late,
    /// and every peer must still end on the hash of one session with the same records (what
    /// a relay with latency makes of a late join).
    #[test]
    fn a_late_joiner_behind_the_others_over_a_slow_link_ends_on_the_same_hash() {
        late_join_over_slow_link(three_characters(), |who, at| match who {
            'a' => Some(records(at).0),
            'b' => records(at).1,
            'c' => Some(record_c(at)),
            _ => panic!("no such peer"),
        });
    }

    /// A late joiner is told a record of a tick it replayed, below its ring: the same as the
    /// log it replayed, it is no loss and is not said; another than that log, it is said as
    /// before, with the peer and the tick. Until 2026-12-27 the joiner kept no log of what it
    /// replayed, so every such record differed from "idle", and every late join said
    /// `beyond_window` (72 runs of 72 in `gamecraft-net`'s tests/relay_dig.rs).
    #[test]
    fn a_late_joiner_is_not_told_beyond_the_window_for_what_it_replayed() {
        let (beyond, _) = late_joiner_told(|same| same.clone());
        assert_eq!(beyond, None, "the record the joiner replayed is no loss");
    }

    #[test]
    fn a_late_joiner_is_told_beyond_the_window_for_a_record_that_is_not_what_it_replayed() {
        let (beyond, warning) = late_joiner_told(|same| EntityInput {
            entity: same.entity,
            input: Input {
                run: !same.input.run,
                ..same.input.clone()
            },
            look_follows: same.look_follows,
        });
        let beyond = beyond.expect("said at once");
        assert_eq!(beyond.peer, 0);
        let warning = warning.expect("a sentence").to_owned();
        assert!(
            warning.contains(&format!("record of peer 0 for tick {}", beyond.tick)),
            "{warning}"
        );
    }

    /// `a` and `b` play thirty frames over the link, `c` joins late on their head and replays
    /// their log; then a packet of `a` comes to `c` with a record for a tick of that log, well
    /// under `c`'s ring: the one the log says, changed as `change` says. `c` goes on with the
    /// others. What `c` said of it, and the sentence.
    fn late_joiner_told(
        change: impl Fn(&EntityInput) -> EntityInput,
    ) -> (Option<BeyondWindow>, Option<String>) {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three_in(three_characters(), settings, false);
        let mut wire: Wire = Vec::new();
        let mut frame = 0_u64;
        let record = |who: char, at: u64| match who {
            'a' => Some(records(at).0),
            'b' => records(at).1,
            'c' => Some(record_c(at)),
            _ => panic!("no such peer"),
        };
        for _ in 1..=30 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, false, u64::MAX, &record);
        }
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        let mut c = Session::new(t.world.clone());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_peer_joined(1, None).unwrap();
        c.rollback_catch_up(log.clone(), head)
            .expect("the snapshot replays to its hash");
        t.a.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.b.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.a.rollback_known_through(2, head.tick).unwrap();
        t.b.rollback_known_through(2, head.tick).unwrap();
        t.c = c;
        // A record of a character `a` plays, under the joiner's ring: a packet of `a` carries
        // only those. The packet says a tick past all `a` sent meanwhile, so it is not stale.
        let kept = log
            .iter()
            .find(|kept| {
                kept.tick + ROLLBACK_WINDOW_TICKS < head.tick
                    && kept.records.iter().any(|record| record.entity == t.scout)
            })
            .unwrap_or_else(|| panic!("the log holds a record under the ring: {log:?}"));
        let same = kept
            .records
            .iter()
            .find(|record| record.entity == t.scout)
            .cloned()
            .expect("a's record");
        let mut sent = head.tick + 40;
        sent += 1;
        t.c.rollback_deliver(
            0,
            said(
                sent,
                sent,
                frame + 1,
                false,
                vec![TickInputs {
                    tick: kept.tick,
                    records: vec![change(&same)],
                }],
            ),
        );
        // The joiner steps on with the others: its host reads its inbox by a step.
        for _ in 31..=40 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, true, u64::MAX, &record);
        }
        let rollback = t.c.rollback().unwrap();
        (
            rollback.beyond_window(),
            rollback.warning().map(|kept| kept.to_owned()),
        )
    }

    /// The same over a terrain, with records that turn (`right`, `yaw_deg`): the world and
    /// the records of the relay's test.
    #[test]
    fn a_late_joiner_over_a_terrain_with_turning_records_ends_on_the_same_hash() {
        let mut world = World::new("relay-walkers", 9);
        world.terrain = Some(gamecraft_world::Terrain {
            size_m: 128.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        });
        for (name, x) in [("ana", 60.0), ("ben", 66.0), ("cyd", 72.0)] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, 0.0, 60.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world.validate().unwrap();
        late_join_over_slow_link(world, |who, at| {
            let yaw = match who {
                'a' => 0.0,
                'b' => 90.0,
                'c' => 180.0,
                _ => panic!("no such peer"),
            };
            Some(json!({
                "forward": 1,
                "right": if at.is_multiple_of(2) { 1.0 } else { 0.75 },
                "yaw_deg": yaw,
            }))
        });
    }

    /// The frames a packet is on the link of the late-join tests.
    const LINK_FRAMES: u64 = 3;
    type Wire = Vec<(u64, usize, usize, PeerPacket)>;
    // A frame of the peers that play: each is given the record of the tick it is about
    // to step (the reference's frame), steps it unless it waits for another, and sends.
    fn frame_all(
        t: &mut Three,
        wire: &mut Wire,
        frame: u64,
        with_c: bool,
        until: u64,
        record: &impl Fn(char, u64) -> Option<Value>,
    ) {
        for which in ['a', 'b', 'c'] {
            if which == 'c' && !with_c {
                continue;
            }
            let (id, who) = match which {
                'a' => (t.scout, 'a'),
                'b' => (t.walker, 'b'),
                'c' => (t.cara, 'c'),
                _ => panic!("no such peer"),
            };
            let mut own = match which {
                'a' => std::mem::replace(&mut t.a, Session::new(three_characters())),
                'b' => std::mem::replace(&mut t.b, Session::new(three_characters())),
                'c' => std::mem::replace(&mut t.c, Session::new(three_characters())),
                _ => panic!("no such peer"),
            };
            let at = own.rollback().unwrap().tick() + 1;
            // What a host does: a peer that waits for another within the window steps
            // nothing this frame but reads what came; one that is behind the present
            // (the joiner) steps several ticks without input until it plays from
            // `CATCH_UP_BEHIND_TICKS` behind it.
            let (ticks, plays) = host_step(&own, at, until);
            let given = record(who, at).filter(|_| plays && ticks > 0);
            if let Some(given) = given {
                own.run("sim.input", &with_entity(given.clone(), id))
                    .unwrap();
                t.inputs.push((at, who, given));
            }
            own.run("sim.step", &json!({"ticks": ticks})).unwrap();
            let from = own.rollback().unwrap().seat();
            for (seat, packet) in own.rollback_take_outbox() {
                push_wired(&mut *wire, frame, from, seat, packet);
            }
            match which {
                'a' => t.a = own,
                'b' => t.b = own,
                'c' => t.c = own,
                _ => {}
            }
        }
        deliver_wired(t, wire, frame);
    }
    // What the link does with a packet, seeded: one in twenty is lost, one in ten
    // comes a frame late, one in a hundred comes twice (the second a frame later).
    fn push_wired(wire: &mut Wire, frame: u64, from: usize, seat: usize, packet: PeerPacket) {
        let index = wire.len() as u64;
        let mut rng = gamecraft_math::Rng::new(
            index.rotate_left(17) ^ frame ^ (from as u64) << 8 ^ (seat as u64) << 16,
        );
        let roll = rng.below(20);
        if roll == 0 {
            return;
        }
        let late = u64::from(roll == 1);
        wire.push((frame + LINK_FRAMES + late, from, seat, packet.clone()));
        if rng.below(100) == 0 {
            wire.push((frame + LINK_FRAMES + late + 1, from, seat, packet));
        }
    }
    // What is due by `frame` goes to its peers, oldest first.
    fn deliver_wired(t: &mut Three, wire: &mut Wire, frame: u64) {
        wire.sort_by_key(|(at, ..)| *at);
        wire.retain(|(at, from, to, packet)| {
            if *at <= frame {
                let other: &mut Session = match (from, to) {
                    (0, 1) | (2, 1) => &mut t.b,
                    (0, 2) | (1, 2) => &mut t.c,
                    (1, 0) | (2, 0) => &mut t.a,
                    _ => panic!("no such pair of seats: {from} to {to}"),
                };
                other.rollback_deliver(*from, packet.clone());
                false
            } else {
                true
            }
        });
    }

    /// Three seats over a link of [`LINK_FRAMES`]; `a` and `b` play thirty frames, `c`
    /// joins late on the head they confirmed and goes on behind them.
    fn late_join_over_slow_link(
        world: World,
        record: impl Fn(char, u64) -> Option<Value>,
    ) -> Three {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three_in(world, settings, false);
        let mut wire: Wire = Vec::new();
        let mut frame = 0_u64;
        // Thirty frames of `a` and `b` over the link.
        for _ in 1..=30 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, false, u64::MAX, &record);
        }
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        let mut c = Session::new(t.world.clone());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        // The welcome told it who is present before anything replayed (as a relay's does):
        // the records it replays are kept as theirs.
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_peer_joined(1, None).unwrap();
        c.rollback_catch_up(log, head)
            .expect("the snapshot replays to its hash");
        t.a.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.b.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.a.rollback_known_through(2, head.tick).unwrap();
        t.b.rollback_known_through(2, head.tick).unwrap();
        t.c = c;
        // The others go on while the joiner's handshake lasts: seven frames in which they
        // reach the window's end and wait there, stepping nothing.
        for _ in 31..=37 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, false, u64::MAX, &record);
        }
        // The joiner sent nothing yet: its place is not measured, the pace does not hold
        // the others for it, and the window does, as it always did.
        // The joiner sent nothing yet: the pace does not hold the others for it; the window
        // does, or the pace does for the second, which the window holds.
        let next = t.a.rollback().unwrap().tick().saturating_add(1);
        assert!(
            t.a.rollback().unwrap().waiting_for(next).contains(&2)
                || !t.a.rollback().unwrap().pacing_for(next).is_empty(),
            "the others wait for the joiner: {}",
            t.a.rollback().unwrap().json()
        );
        // Then the joiner steps too, behind the others, until every peer is at tick 100.
        t.c_plays = true;
        const UNTIL: u64 = 100;
        while t.a.rollback().unwrap().tick() < UNTIL
            || t.b.rollback().unwrap().tick() < UNTIL
            || t.c.rollback().unwrap().tick() < UNTIL
        {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, true, UNTIL, &record);
        }
        // Twelve frames in which nobody steps: the links are read and the last ticks confirmed.
        for _ in 0..12 {
            frame += 1;
            for which in ['a', 'b', 'c'] {
                let mut own = match which {
                    'a' => std::mem::replace(&mut t.a, Session::new(three_characters())),
                    'b' => std::mem::replace(&mut t.b, Session::new(three_characters())),
                    'c' => std::mem::replace(&mut t.c, Session::new(three_characters())),
                    _ => panic!("no such peer"),
                };
                own.run("sim.step", &json!({"ticks": 0})).unwrap();
                let from = own.rollback().unwrap().seat();
                for (seat, packet) in own.rollback_take_outbox() {
                    push_wired(&mut wire, frame, from, seat, packet);
                }
                match which {
                    'a' => t.a = own,
                    'b' => t.b = own,
                    'c' => t.c = own,
                    _ => {}
                }
            }
            deliver_wired(&mut t, &mut wire, frame);
        }
        let ticks = t.a.rollback().unwrap().tick();
        assert_eq!(t.b.rollback().unwrap().tick(), ticks);
        assert_eq!(t.c.rollback().unwrap().tick(), ticks);
        // The oracle is the log of what `a` stepped: the others waited by the pace at times,
        // and sampled the ticks their hosts aimed at again.
        let log = t.a.rollback().unwrap().log_since(1);
        let mut expected = reference_of_log_in(t.world.clone(), &log, ticks);
        let hash = hash_of(&mut expected);
        for (who, s) in [("a", &mut t.a), ("b", &mut t.b), ("c", &mut t.c)] {
            assert_eq!(hash_of(s), hash, "peer {who}");
            assert!(
                s.rollback().unwrap().desync().is_none(),
                "peer {who}: {:?}",
                s.rollback().unwrap().desync()
            );
            assert_eq!(
                s.rollback().unwrap().confirmed_tick(),
                Some(ticks),
                "peer {who}"
            );
        }
        assert!(counted(&t.c, "catch_up_ticks") >= head.tick);
        t
    }

    #[test]
    fn a_snapshot_that_lies_is_refused_naming_both_hashes() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three(settings, false);
        for _ in 1..=12 {
            frame_three(&mut t, false);
        }
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        let mut c = Session::new(three_characters());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        // A record changed: another hash than the head's.
        let mut lying = log.clone();
        lying.last_mut().expect("a record").records = vec![EntityInput {
            entity: t.scout,
            input: Input {
                forward: 0.25,
                ..Input::default()
            },
            look_follows: false,
        }];
        let e = c
            .rollback_catch_up(lying, head)
            .expect_err("another record, another hash");
        assert!(
            e.contains(&format!("tick {}", head.tick))
                && e.contains(&crate::journal::hash_text(head.hash)),
            "{e}"
        );
        assert_eq!(c.rollback().unwrap().tick(), 0, "nothing of it stands");
        // A log that names a tick beyond the head, or none in order.
        let mut beyond = log.clone();
        beyond.push(TickInputs {
            tick: head.tick + 1,
            records: vec![],
        });
        let e = c.rollback_catch_up(beyond, head).unwrap_err();
        assert!(e.contains("beyond"), "{e}");
        let mut twice = log.clone();
        if let Some(last) = twice.last() {
            twice.push(last.clone());
        }
        let e = c.rollback_catch_up(twice, head).unwrap_err();
        assert!(e.contains("after"), "{e}");
        assert_eq!(c.rollback().unwrap().tick(), 0, "nothing of it was stepped");
    }

    #[test]
    fn the_peer_furthest_behind_is_counted_from_the_packets_that_said_where_the_others_stand() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        // What the packets of `seat` said to `a` it stepped to, as `net.state` shows it.
        let known = |a: &Session, seat: usize| -> u64 {
            a.rollback().unwrap().json()["links"][seat]["known_tick"]
                .as_u64()
                .expect("a packet said where it stands")
        };
        let mut t = three(settings, true);
        // No packet came yet: both stand at the tick the session started from.
        assert_eq!(t.a.rollback().unwrap().furthest_behind(0), 0);
        assert_eq!(t.a.rollback().unwrap().furthest_behind(50), 50);
        for _ in 1..=5 {
            frame_three(&mut t, true);
        }
        {
            let a = t.a.rollback().unwrap();
            assert_eq!(a.tick(), 5);
            // Both stand where their packets said, and step as this one does: none is behind
            // the tick they stand at nor the one this peer is about to step, and of the ticks
            // they are behind a further tick, what they stepped while their packet travelled
            // is taken off (half of what this peer stepped since they saw it).
            let rest = known(&t.a, 1).min(known(&t.a, 2));
            assert!(rest > 0 && rest <= 5, "the packets said {rest}");
            assert_eq!(a.furthest_behind(rest), 0);
            assert!(a.furthest_behind(rest + 1) <= 1, "{}", a.json());
            // Of a further tick, what they stepped while their packets travelled is taken
            // off: each is taken to stand its packet's tick and half the round trip of the
            // clock (rounded to the tick), so of twelve they are less behind than their
            // packets say.
            let stood = |seat: usize| a.json()["links"][seat]["stood"].as_u64().unwrap();
            assert!(
                stood(1) > known(&t.a, 1) && stood(2) > known(&t.a, 2),
                "the delay is taken off: {}",
                a.json()
            );
            let furthest = 12 - stood(1).min(stood(2));
            assert_eq!(a.furthest_behind(12), furthest, "{}", a.json());
            assert!(furthest < 12 - rest, "the delay is taken off: {}", a.json());
            assert_eq!(a.furthest_behind(rest - 1), 0);
        }
        // The third peer stops: the others go on, and it is the one furthest behind. The
        // frame in which it would stand more than the pace behind, taken to stand where its
        // packet and half the round trip say (a tick and a half is more than two behind,
        // rounded down), `a` waits.
        for _ in 1..=3 {
            frame_three(&mut t, false);
        }
        let stopped = t.a.rollback().unwrap().tick();
        assert!(
            (7..=8).contains(&stopped),
            "the others go on until the pace holds them: {stopped}"
        );
        assert!(
            known(&t.a, 2) < known(&t.a, 1),
            "the third peer stands behind"
        );
        // The third peer steps nothing more but goes on sending (its frames of no tick):
        // its packets show it stood while this one stepped, so its rate says it stopped,
        // it is taken to stand where its packets say, and once it is more than the pace
        // behind, the others wait for it at the pace. A peer that fell silent altogether
        // (nothing pumped) would keep the rate its last packets showed: its packets may be
        // lost, and the window decides how far the others run.
        let mut waited = false;
        for _ in 0..12 {
            frame_three(&mut t, false);
            stepped!(t, c, 0);
            let next = t.a.rollback().unwrap().tick().saturating_add(1);
            let link = &t.a.rollback().unwrap().json()["links"][2];
            assert!(
                link["stood"].as_u64().unwrap() >= known(&t.a, 2),
                "where it stands is counted from its packets: {}",
                link
            );
            if t.a.rollback().unwrap().pacing_for(next) == vec![2] {
                waited = true;
                break;
            }
        }
        assert!(
            waited,
            "the others wait for it at the pace: {}",
            t.a.rollback().unwrap().json()
        );
        // Its packets go on saying it stood, and its rate says so within the stall's ticks.
        for _ in 0..RATE_STALL_TICKS {
            frame_three(&mut t, false);
            stepped!(t, c, 0);
        }
        assert!(
            t.a.rollback().unwrap().json()["links"][2]["rate"]
                .as_u64()
                .unwrap()
                < 1000,
            "its rate says it stood"
        );
        // A peer that left is not counted: the second, which steps as this one does, is not
        // behind either.
        t.a.rollback_peer_left(2).unwrap();
        assert!(
            t.a.rollback().unwrap().furthest_behind(8) <= 1,
            "{}",
            t.a.rollback().unwrap().json()
        );
    }

    /// Where a character stands in a session's simulation.
    fn stands(session: &Session, id: EntityId) -> [f64; 3] {
        session
            .live()
            .and_then(|sim| sim.character_state(id))
            .expect("the character is simulated")
            .position
    }

    /// Ten frames in step, both walking north; then `b` stalls, stepping once every tenth
    /// frame without input while `a` goes on walking, until `a` stood at tick `end`. A peer
    /// that is behind the present gives no input: `sim.input` is refused, saying it catches
    /// up first, and its host steps the catch-up's ticks on the records the others sent.
    /// Returns the frames the stall took.
    fn stall(p: &mut Peers, frames: u64) -> u64 {
        for _ in 1..=10 {
            frame(p, Some(json!({"forward": 1})), Some(json!({"forward": 1}))).unwrap();
        }
        for at in 11..=frames {
            p.a.run("sim.input", &with_entity(json!({"forward": 1}), p.scout))
                .unwrap();
            // `a` waits at the barrier while `b` is beyond the window, as a host does.
            let next = p.a.rollback().unwrap().tick().saturating_add(1);
            let ticks = u64::from(p.a.rollback().unwrap().waiting_for(next).is_empty());
            p.a.run("sim.step", &json!({"ticks": ticks})).unwrap();
            to_b(p);
            if at.is_multiple_of(10) {
                let catch_up = p.b.rollback().unwrap().catch_up_ticks();
                if !p.b.rollback().unwrap().plays_now() {
                    let e =
                        p.b.run("sim.input", &with_entity(json!({"forward": 1}), p.walker))
                            .unwrap_err()
                            .to_string();
                    assert!(e.contains("catches up first"), "{e}");
                }
                // `b` frames once in ten of `a`'s: its frame took ten ticks of time
                // (`sim.step {frame_ticks}`), as a slow page's does.
                p.b.run(
                    "sim.step",
                    &json!({"ticks": 1 + catch_up, "frame_ticks": 10}),
                )
                .unwrap();
            }
            to_a(p);
        }
        frames
    }

    /// `b` catches up with the tick `a` stands on, without input, while `a` only reads and
    /// sends; then both stand still for a few frames so the last records confirm.
    fn catch_up_to_a(p: &mut Peers) -> u64 {
        let end = p.a.rollback().unwrap().tick();
        for _ in 0..60 {
            let at = p.b.rollback().unwrap().tick();
            let ticks = if at < end {
                (1 + p.b.rollback().unwrap().catch_up_ticks()).min(end - at)
            } else {
                0
            };
            p.b.run("sim.step", &json!({"ticks": ticks})).unwrap();
            to_a(p);
            p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
            to_b(p);
            if at >= end && ticks == 0 && p.a.rollback().unwrap().confirmed_tick() >= Some(end) {
                break;
            }
        }
        for _ in 0..3 {
            p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
            to_b(p);
            p.b.run("sim.step", &json!({"ticks": 0})).unwrap();
            to_a(p);
        }
        end
    }

    /// A peer that falls behind gives no input (`Rollback::plays_now`): for every tick it
    /// steps without one it gives the record with the controls let go, an empty input that is
    /// a real one, so its character stands still on every peer once the record comes, and
    /// the peer that stepped those ticks on a repeat of its last record rolls them back.
    /// Nothing stays predicted for good, and both peers end on the hash of one session given
    /// the same records. Until 2026-12-19 the engine kept the last record for such a tick:
    /// the walker went on walking on both peers with an input nobody gave, and nothing said
    /// so (docs/design/rollback.md, *A peer that is behind gives an empty record*).
    #[test]
    fn a_peer_that_is_behind_gives_an_empty_record_and_the_other_rolls_the_repeat_back() {
        // Not paced: the fast peer steps on regardless, as `--pace 0` does.
        let mut p = peers(unpaced(2));
        stall(&mut p, 80);
        let end = catch_up_to_a(&mut p);
        assert_eq!(p.b.rollback().unwrap().tick(), end);
        // The records both gave: `a` walked the whole time; `b` walked the ticks it sampled
        // (to tick 12: its record of frame 10 is for tick 12 with the delay 2) and gave the
        // controls let go for every tick it stepped without input from tick 13 on.
        let mut inputs: Vec<(u64, char, Value)> = (1..=end)
            .map(|at| (at, 'a', json!({"forward": 1})))
            .collect();
        for at in 1..=10 {
            inputs.push((at, 'b', json!({"forward": 1})));
        }
        for at in 11..=end {
            inputs.push((at, 'b', json!({"forward": 0})));
        }
        let mut one = reference(&inputs, end, 2);
        assert_eq!(
            hash_of(&mut p.b),
            hash_of(&mut one),
            "the stalled peer is not the session of the records it gave"
        );
        assert_eq!(
            hash_of(&mut p.a),
            hash_of(&mut one),
            "the other peer did not roll the repeats back to the records it was given"
        );
        // The witness: the walker walked its ten sampled ticks and stands still since,
        // on both peers, where the one session has it.
        let walker = stands(&p.b, p.walker);
        let scout = stands(&p.a, p.scout);
        assert_eq!(stands(&p.a, p.walker), walker);
        assert_eq!(stands(&one, p.walker), walker);
        let travelled = ((walker[0] - 2.0) * (walker[0] - 2.0) + walker[2] * walker[2]).sqrt();
        assert!(travelled < 0.5, "the walker went on walking: {walker:?}");
        assert_eq!(stands(&one, p.scout), scout);
    }

    /// A peer whose player changes nothing samples nothing (its host gives a record only
    /// when it changes, as a script does), and its packets say its input final through its
    /// tick and the delay all the same. When it falls behind, its empty record goes for the
    /// ticks it did not say that of yet: one for a tick it called final would change a tick
    /// the other peer confirmed, hashed and told, and a session that is whole would call
    /// itself parted.
    #[test]
    fn a_silent_peer_that_falls_behind_changes_no_tick_it_called_final() {
        let mut p = peers(unpaced(2));
        frame(
            &mut p,
            Some(json!({"forward": 1})),
            Some(json!({"forward": 1})),
        )
        .unwrap();
        for _ in 2..=10 {
            frame(&mut p, None, None).unwrap();
        }
        for at in 11..=80_u64 {
            let next = p.a.rollback().unwrap().tick().saturating_add(1);
            let ticks = u64::from(p.a.rollback().unwrap().waiting_for(next).is_empty());
            p.a.run("sim.step", &json!({"ticks": ticks})).unwrap();
            to_b(&mut p);
            if at.is_multiple_of(10) {
                let catch_up = p.b.rollback().unwrap().catch_up_ticks();
                p.b.run(
                    "sim.step",
                    &json!({"ticks": 1 + catch_up, "frame_ticks": 10}),
                )
                .unwrap();
            }
            to_a(&mut p);
        }
        catch_up_to_a(&mut p);
        assert!(
            counted(&p.b, "ungiven_ticks") > 0,
            "the peer never fell behind: the test tries nothing"
        );
        for (who, s) in [("a", &p.a), ("b", &p.b)] {
            let rollback = s.rollback().unwrap();
            assert!(
                rollback.desync().is_none(),
                "{who} calls the session parted: {:?}",
                rollback.desync()
            );
            assert!(counted(s, "hash_checks") > 0, "{who} compared nothing");
        }
        assert_eq!(hash_of(&mut p.a), hash_of(&mut p.b));
    }

    /// What a peer that was behind gave and what the other saw of it, after [`stall`] and
    /// [`catch_up_to_a`]: the peer counts every tick it stepped without input, the other the
    /// ticks it stepped on a repeat of the peer's last record that the empty records then
    /// rolled back, and each says it in a sentence an agent can act on.
    #[test]
    fn the_ungiven_ticks_are_counted_per_peer_and_said_in_a_sentence() {
        let mut p = peers(unpaced(2));
        stall(&mut p, 80);
        // While it is behind, the stalled peer says that it catches up without input.
        let said =
            p.b.rollback()
                .unwrap()
                .warning()
                .expect("the stalled peer says it");
        assert!(
            said.starts_with("this peer is")
                && said.contains("behind the present of the others and catches up without input")
                && said.contains("pace_ticks"),
            "{said}"
        );
        let end = catch_up_to_a(&mut p);
        // `b` gave its own records through tick 12 (the two it sampled ahead while it
        // walked to 10) and the empty record from 13 on: for every tick it stepped while
        // behind, the one a playing host would have sampled for (the tick and the input
        // delay). It plays again within two of where `a` is taken to stand (its tick and
        // half the round trip in ticks, rounded: a peer steps whole ticks), tick
        // `end - 3` here; the steps before it still gave the empty record through the
        // horizon of their last tick, `end + 2`. In between it once stood close enough to
        // play and its host gave nothing: its packet called the tick `end + 1` final, so no
        // empty record goes for that one. So every tick from 13 to `end + 2` but one:
        // `end - 11`.
        assert_eq!(counted(&p.b, "ungiven_ticks"), end - 11);
        assert_eq!(
            counted(&p.b, "rollbacks"),
            0,
            "the stalled peer rolled nothing back"
        );
        assert_eq!(counted(&p.a, "ungiven_ticks"), 0, "the peer that kept up");
        let shown = p.a.rollback().unwrap().json();
        assert_eq!(shown["links"][1]["seat"], 1);
        assert!(
            shown["links"][1]["repeats"].as_u64().unwrap() >= 3,
            "the repeats of the walker's record were not counted: {}",
            shown["links"][1]
        );
        assert!(
            shown["warning"]
                .as_str()
                .is_some_and(|said| said.starts_with("peer 1 gave no input for")),
            "{}",
            shown["warning"]
        );
        let said =
            p.b.rollback()
                .unwrap()
                .warning()
                .expect("the stalled peer says it");
        // Caught up, it still says what was let go.
        assert!(
            said.starts_with("this peer was behind the present of the others")
                && said.contains("empty record for")
                && said.contains("pace_ticks"),
            "{said}"
        );
        // The session was not paced (`pace_ticks` 0): nobody waited by the pace.
        assert_eq!(counted(&p.a, "pace_waits"), 0);
        assert_eq!(p.a.rollback().unwrap().settings().pace_ticks, 0);
    }

    /// Two peers over a link of `delay` frames each way, both walking north when they step.
    struct Delayed {
        p: Peers,
        to_a: VecDeque<(u64, PeerPacket)>,
        to_b: VecDeque<(u64, PeerPacket)>,
        delay: u64,
        frame: u64,
    }

    impl Delayed {
        fn new(delay: u64) -> Delayed {
            Delayed {
                p: peers(settings(2)),
                to_a: VecDeque::new(),
                to_b: VecDeque::new(),
                delay,
                frame: 0,
            }
        }

        /// One frame: what is due is delivered; `a` and `b` step a tick each when asked to
        /// (with the walk's record), or pump without stepping; the packets go on the wire.
        fn frame(&mut self, a_steps: bool, b_steps: bool) {
            self.frame += 1;
            while self.to_a.front().is_some_and(|(due, _)| *due <= self.frame) {
                let (_, packet) = self.to_a.pop_front().unwrap();
                self.p.a.rollback_deliver(1, packet);
            }
            while self.to_b.front().is_some_and(|(due, _)| *due <= self.frame) {
                let (_, packet) = self.to_b.pop_front().unwrap();
                self.p.b.rollback_deliver(0, packet);
            }
            for (who, steps) in [('a', a_steps), ('b', b_steps)] {
                let session = if who == 'a' {
                    &mut self.p.a
                } else {
                    &mut self.p.b
                };
                let id = if who == 'a' {
                    self.p.scout
                } else {
                    self.p.walker
                };
                // A host gives a record when the peer steps and plays (a peer that is behind
                // has its input refused, and gives the empty record instead).
                if steps && session.rollback().unwrap().plays_now() {
                    session
                        .run("sim.input", &with_entity(json!({"forward": 1}), id))
                        .unwrap();
                }
                session
                    .run("sim.step", &json!({"ticks": u64::from(steps)}))
                    .unwrap();
                let due = self.frame + self.delay;
                for (_, packet) in session.rollback_take_outbox() {
                    if who == 'a' {
                        self.to_b.push_back((due, packet));
                    } else {
                        self.to_a.push_back((due, packet));
                    }
                }
            }
        }

        /// Frames in which nothing steps until the wire is empty and the last ticks confirm.
        fn settle(&mut self) {
            for _ in 0..2 * self.delay + 6 {
                self.frame(false, false);
            }
        }
    }

    /// Two peers starved the way two command line peers on two loaded cores are: each host's
    /// frames cost unevenly many ticks of the clock, and a frame steps what its host owes, at
    /// most four. Over a link of two ticks each way neither falls behind the present: both
    /// give their record every tick and end on the hash of one session in which both walk
    /// every tick (2026-12-20: under the load recipe a command line peer did give the empty
    /// record for ticks of its script, and both ended on another hash than the scene's).
    #[test]
    fn two_starved_peers_over_a_link_never_fall_behind_the_present() {
        starved_pair([0, 0], false);
    }

    /// The same with hosts that make up what they waited, as a window does (it steps the
    /// ticks its frame owes, four at most, also after the pace held it): a peer that caught
    /// up is measured at a tick a tick, and must not take the other, level with it, for
    /// behind the present.
    #[test]
    fn two_starved_peers_whose_hosts_make_up_the_wait_never_fall_behind_the_present() {
        starved_pair([0, 0], true);
    }

    /// A page (a frame every thirty ticks, four ticks a frame at most) beside a starved
    /// command line peer: the same, at the page's pace.
    #[test]
    fn a_starved_native_beside_a_page_never_falls_behind_the_present() {
        starved_pair([30, 0], true);
    }

    /// Two peers on one wall clock, stepping once the start is sixty ticks in (the relay's
    /// start wait: by then each measured the other). Each host frames when its own frame ends
    /// (a frame costs `cost[seat]` ticks of the clock; zero means one to six, unevenly, a
    /// fixed series), steps what it owes since its last frame, a tick a step as a window's
    /// loop does, at most four, and says its time with the first step. A frame the pace or
    /// the window holds steps nothing; what it owed is dropped, unless the host makes it up
    /// (`make_up`). A host gives its record when the peer steps and plays. Neither peer may
    /// fall behind the present (`ungiven_ticks`), nor desync, and both end on the hash of
    /// one session walking both.
    fn starved_pair(cost: [u64; 2], make_up: bool) {
        const START: u64 = 60;
        const END: u64 = 120;
        let mut d = Delayed::new(2);
        let series = |seed: u64| -> [u64; 64] {
            let mut x = seed;
            std::array::from_fn(|_| {
                x = x
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (x >> 33) % 6 + 1
            })
        };
        let series = [series(1), series(7)];
        let frame_cost = |seat: usize, frame: u64| -> u64 {
            if cost[seat] > 0 {
                cost[seat]
            } else {
                series[seat][(frame % 64) as usize]
            }
        };
        let mut owed = [0_u64; 2];
        let mut next_frame = [0_u64; 2];
        let mut frames = [0_u64; 2];
        let mut wall = 0_u64;
        while wall <= 4000
            && !(d.p.a.rollback().unwrap().tick() >= END && d.p.b.rollback().unwrap().tick() >= END)
        {
            let seat = usize::from(next_frame[1] < next_frame[0]);
            let who = ["a", "b"][seat];
            wall = next_frame[seat];
            // The wall clock is the clock of both hosts.
            d.frame = wall;
            while d.to_a.front().is_some_and(|(due, _)| *due <= d.frame) {
                let (_, packet) = d.to_a.pop_front().unwrap();
                d.p.a.rollback_deliver(1, packet);
            }
            while d.to_b.front().is_some_and(|(due, _)| *due <= d.frame) {
                let (_, packet) = d.to_b.pop_front().unwrap();
                d.p.b.rollback_deliver(0, packet);
            }
            let time = frame_cost(seat, frames[seat]);
            frames[seat] += 1;
            next_frame[seat] = wall + time;
            owed[seat] += time;
            if cost[seat] > 0 && wall < START {
                // A page frames from the start on: before it the window draws, and `sim.step`
                // is not run, so it sends nothing.
                continue;
            }
            let budget = owed[seat].min(4);
            let outbox = {
                let session = if seat == 0 { &mut d.p.a } else { &mut d.p.b };
                let id = if seat == 0 { d.p.scout } else { d.p.walker };
                for n in 0..budget.max(1) {
                    let (tick, waiting, plays) = {
                        let rollback = session.rollback().unwrap();
                        let next = rollback.tick().saturating_add(1);
                        (
                            rollback.tick(),
                            !rollback.waiting_for(next).is_empty(),
                            rollback.plays_now(),
                        )
                    };
                    let ticks = u64::from(n < budget && tick < END && !waiting && wall >= START);
                    // A host gives a record when the peer steps and plays: refused, that is
                    // the peer behind the present, said by `ungiven_ticks` below.
                    if ticks == 1 && plays {
                        session
                            .run("sim.input", &with_entity(json!({"forward": 1}), id))
                            .unwrap_or_else(|e| panic!("{who} at wall {wall}: {e}"));
                    }
                    let frame_ticks = if n == 0 { time } else { 0 };
                    session
                        .run(
                            "sim.step",
                            &json!({"ticks": ticks, "frame_ticks": frame_ticks}),
                        )
                        .unwrap_or_else(|e| panic!("{who} at wall {wall}: the step: {e}"));
                    if ticks == 0 || session.rollback().unwrap().tick() == tick {
                        // Held by the pace or the window: the frame is waited out. Before
                        // the start nothing is owed either way.
                        if !make_up || wall < START {
                            owed[seat] = 0;
                        }
                        break;
                    }
                    owed[seat] -= 1;
                }
                session.rollback_take_outbox()
            };
            let due = d.frame + d.delay;
            for (_, packet) in outbox {
                if seat == 0 {
                    d.to_b.push_back((due, packet));
                } else {
                    d.to_a.push_back((due, packet));
                }
            }
        }
        for (who, peer) in [("a", &d.p.a), ("b", &d.p.b)] {
            assert!(
                peer.rollback().unwrap().tick() >= END,
                "{who} did not reach tick {END} by wall {wall}: {}",
                peer.rollback().unwrap().json()
            );
        }
        d.settle();
        for (who, peer) in [("a", &d.p.a), ("b", &d.p.b)] {
            let state = peer.rollback().unwrap().json();
            assert!(state["desync"].is_null(), "{who}: {state}");
            assert_eq!(
                state["ungiven_ticks"],
                json!(0),
                "{who} fell behind the present and gave the empty record: {state}"
            );
        }
        let mut one = peers(settings(2));
        for _ in 0..END {
            frame(
                &mut one,
                Some(json!({"forward": 1})),
                Some(json!({"forward": 1})),
            )
            .unwrap();
        }
        assert_eq!(
            hash_of(&mut d.p.a),
            hash_of(&mut one.a),
            "a: {}",
            d.p.a.rollback().unwrap().json()
        );
        assert_eq!(
            hash_of(&mut d.p.b),
            hash_of(&mut one.a),
            "b: {}",
            d.p.b.rollback().unwrap().json()
        );
    }

    /// The pace does not slow peers that keep up: over a link of three frames each way two
    /// peers stepping a tick a frame never wait, and end on the hash of one session walking
    /// both. (Counted from the packets alone, each stood four ticks behind the other, and two
    /// peers pacing themselves at two ticks stepped one frame in two.)
    #[test]
    fn two_peers_that_keep_up_are_never_behind_each_other_whatever_the_links_delay() {
        let mut d = Delayed::new(3);
        assert_eq!(d.p.a.rollback().unwrap().settings().pace_ticks, 2);
        for _ in 0..60 {
            d.frame(true, true);
        }
        // Once their packets flow (the link's delay, and a rate measured over two of them)
        // neither waits: over sixty frames each stepped all but those first few.
        assert!(
            d.p.a.rollback().unwrap().tick() >= 56,
            "{}",
            d.p.a.rollback().unwrap().json()
        );
        assert!(d.p.b.rollback().unwrap().tick() >= 56);
        assert!(
            counted(&d.p.a, "pace_waits") <= 4,
            "{}",
            d.p.a.rollback().unwrap().json()
        );
        assert!(counted(&d.p.b, "pace_waits") <= 4);
        // From here on, with the pipeline full, no frame is waited: forty more frames step
        // forty ticks.
        let before = d.p.a.rollback().unwrap().tick();
        for _ in 0..40 {
            d.frame(true, true);
        }
        assert_eq!(d.p.a.rollback().unwrap().tick(), before + 40);
        assert_eq!(d.p.b.rollback().unwrap().tick(), before + 40);
        let waits = counted(&d.p.a, "pace_waits");
        for _ in 0..20 {
            d.frame(true, true);
        }
        assert_eq!(
            counted(&d.p.a, "pace_waits"),
            waits,
            "no wait once the pipeline is full"
        );
        // Neither is behind by more than the rounding of the delay, whatever the link's
        // delay, nor held.
        let now = d.p.a.rollback().unwrap().tick();
        assert!(
            d.p.a.rollback().unwrap().furthest_behind(now) <= 1,
            "{}",
            d.p.a.rollback().unwrap().json()
        );
        assert!(d.p.b.rollback().unwrap().furthest_behind(now) <= 1);
        assert!(d.p.a.rollback().unwrap().pacing_for(now + 1).is_empty());
        assert!(d.p.a.rollback().unwrap().warning().is_none());
        d.settle();
        let inputs: Vec<(u64, char, Value)> = (1..=now)
            .flat_map(|at| {
                [
                    (at, 'a', json!({"forward": 1})),
                    (at, 'b', json!({"forward": 1})),
                ]
            })
            .collect();
        let mut one = reference(&inputs, now, 2);
        assert_eq!(hash_of(&mut d.p.a), hash_of(&mut one));
        assert_eq!(hash_of(&mut d.p.b), hash_of(&mut one));
        assert_eq!(
            d.p.a.rollback().unwrap().confirmed_tick(),
            Some(now),
            "{}",
            d.p.a.rollback().unwrap().json()
        );
    }

    /// The pace makes a peer that steps a tick every frame wait for one that steps a tick
    /// every four frames: the slow one is never more than the pace behind the present (so
    /// its input is never refused), gives every record for its tick itself, and both end on
    /// the hash of one session given them all. The fast one counts the frames it waited and
    /// says why.
    #[test]
    fn a_peer_that_steps_less_often_is_waited_for_by_the_pace_and_gives_every_record() {
        let mut d = Delayed::new(1);
        let mut waited = false;
        // The slow peer steps in the first frame too: before the first round trip of packets
        // (a frame or two) the pace does not hold yet, and the window's rule runs the fast
        // one ahead as it always did.
        for at in 1_u64..=80 {
            d.frame(true, (at + 3).is_multiple_of(4));
            waited |= d.p.a.rollback().unwrap().json()["pacing_for"] == json!([1]);
        }
        assert!(waited, "the fast peer never waited for the slow one");
        assert!(
            counted(&d.p.a, "pace_waits") >= 10,
            "{}",
            d.p.a.rollback().unwrap().json()
        );
        assert_eq!(counted(&d.p.b, "pace_waits"), 0);
        assert_eq!(
            counted(&d.p.b, "ungiven_ticks"),
            0,
            "the slow peer's input was let go: {}",
            d.p.b.rollback().unwrap().json()
        );
        assert_eq!(counted(&d.p.a, "ungiven_ticks"), 0);
        let (fast, slow) = (
            d.p.a.rollback().unwrap().tick(),
            d.p.b.rollback().unwrap().tick(),
        );
        assert!(
            (1..=3).contains(&fast.saturating_sub(slow)),
            "the fast peer stands {} ahead of the slow one at {slow}",
            fast.saturating_sub(slow)
        );
        assert!(
            d.p.a
                .rollback()
                .unwrap()
                .warning()
                .is_some_and(|said| said.starts_with("this peer waits:") && said.contains("peer 1")),
            "{}",
            d.p.a.rollback().unwrap().json()
        );
        // Both walked all the time: each is the one session of the records at its own tick
        // (the fast peer stands at most three ahead, all of them known).
        d.settle();
        let inputs: Vec<(u64, char, Value)> = (1..=60)
            .flat_map(|at| {
                [
                    (at, 'a', json!({"forward": 1})),
                    (at, 'b', json!({"forward": 1})),
                ]
            })
            .collect();
        let mut one = reference(&inputs, fast, 2);
        assert_eq!(hash_of(&mut d.p.a), hash_of(&mut one), "the fast peer");
        let mut one = reference(&inputs, slow, 2);
        assert_eq!(hash_of(&mut d.p.b), hash_of(&mut one), "the slow peer");
    }

    /// A peer that waits is not waited for by the pace: over a link's delay two peers that
    /// stood still a moment each take the other for behind when they step again, as their
    /// old packets say; each says in its packets that it waits, and the other steps on
    /// instead of standing still for good (2026-12-20: two peers over a lossy loopback did
    /// stand still for good at the end of a script, each giving the empty record).
    #[test]
    fn a_peer_that_waits_is_not_waited_for_by_the_pace() {
        let mut p = peers(settings(2));
        frame(&mut p, None, None).unwrap();
        // `b`'s next packet saw `a`'s clock: the round trip is measured, and the pace holds.
        p.b.run("sim.step", &json!({"ticks": 0})).unwrap();
        to_a(&mut p);
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        // `a` goes on alone: `b` sends nothing, and `a` is held by the pace.
        let held = |p: &Peers| {
            p.a.rollback()
                .unwrap()
                .pacing_for(p.a.rollback().unwrap().tick() + 1)
        };
        let mut waits = false;
        for _ in 0..10 {
            if held(&p) == vec![1] {
                waits = true;
                break;
            }
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        assert!(waits, "{}", p.a.rollback().unwrap().json());
        let tick = p.a.rollback().unwrap().tick();
        // `b`'s packet says it waits the frame out: `a` does not wait for it by the pace.
        p.a.rollback_deliver(
            1,
            PeerPacket {
                tick: tick - 1,
                epoch: 1,
                final_tick: tick - 1,
                clock: p.a.rollback().unwrap().clock(),
                seen: Some(p.a.rollback().unwrap().clock()),
                held: true,
                paced: true,
                frame: 12,
                waited: 0,
                ack: tick,
                inputs: Vec::new(),
                confirmed: None,
                holders: 3,
            },
        );
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(
            held(&p),
            Vec::<usize>::new(),
            "{}",
            p.a.rollback().unwrap().json()
        );
        assert_eq!(
            p.a.rollback().unwrap().furthest_behind(tick + 1),
            2,
            "still behind, by its tick"
        );
        // It steps on, past the peer that waits.
        for _ in 0..3 {
            assert_eq!(held(&p), Vec::<usize>::new());
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        assert_eq!(p.a.rollback().unwrap().tick(), tick + 3);
        // A packet that says it steps again has it waited for again.
        p.a.rollback_deliver(
            1,
            PeerPacket {
                tick,
                epoch: 1,
                final_tick: tick,
                clock: p.a.rollback().unwrap().clock(),
                seen: Some(p.a.rollback().unwrap().clock()),
                held: false,
                paced: false,
                frame: 13,
                waited: 0,
                ack: tick,
                inputs: Vec::new(),
                confirmed: None,
                holders: 3,
            },
        );
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(held(&p), vec![1], "{}", p.a.rollback().unwrap().json());
        assert_eq!(
            p.a.rollback().unwrap().json()["links"][1]["held"],
            json!(false)
        );
    }

    /// Two peers that each said they wait step again: over a link of three frames two peers
    /// that stood still six frames take each other for behind by their old packets when they
    /// step again, and each says it waits. Within a round trip each saw where the other
    /// stands, and both step on, level (2026-12-20: two such peers over a lossy loopback once
    /// stood still for good).
    #[test]
    fn two_peers_that_each_said_they_wait_step_again_within_a_round_trip() {
        let mut d = Delayed::new(3);
        for _ in 0..20 {
            d.frame(true, true);
        }
        for _ in 0..6 {
            d.frame(false, false);
        }
        let (was_a, was_b) = (
            d.p.a.rollback().unwrap().tick(),
            d.p.b.rollback().unwrap().tick(),
        );
        let mut said_it = false;
        for _ in 0..2 * (3 + 1) {
            d.frame(true, true);
            said_it |= d.p.a.rollback().unwrap().json()["pacing_for"] == json!([1])
                && d.p.b.rollback().unwrap().json()["pacing_for"] == json!([0]);
        }
        let (now_a, now_b) = (
            d.p.a.rollback().unwrap().tick(),
            d.p.b.rollback().unwrap().tick(),
        );
        assert!(
            now_a > was_a + 1 && now_b > was_b + 1,
            "they did not step on within a round trip: a {}\nb {}",
            d.p.a.rollback().unwrap().json(),
            d.p.b.rollback().unwrap().json()
        );
        assert!(
            now_a.abs_diff(now_b) <= 3,
            "not level: a {now_a}, b {now_b}; said it {said_it}"
        );
    }

    /// A packet that says the peer saw a tick of this peer beyond where it stands is not a
    /// packet: counted bad, nothing taken.
    #[test]
    fn a_packet_that_saw_a_tick_of_this_peer_beyond_where_it_stands_is_bad() {
        let mut p = peers(settings(2));
        frame(&mut p, None, None).unwrap();
        p.a.rollback_deliver(
            1,
            PeerPacket {
                tick: 1,
                epoch: 1,
                final_tick: 1,
                clock: 0,
                seen: Some(100),
                held: false,
                paced: false,
                frame: 12,
                waited: 0,
                ack: 0,
                inputs: Vec::new(),
                confirmed: None,
                holders: 3,
            },
        );
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(counted(&p.a, "bad_packets"), 1);
        assert_eq!(p.a.rollback().unwrap().tick(), 1);
    }

    #[test]
    fn the_log_keeps_ten_minutes_and_a_join_past_them_is_refused() {
        assert!(log_keeps(MAX_LATE_JOIN_TICKS));
        assert!(!log_keeps(MAX_LATE_JOIN_TICKS + 1));
        assert_eq!(MAX_LATE_JOIN_TICKS, 36_000);
        // A session not at tick 0 cannot replay a snapshot.
        let mut t = three(
            RollbackSettings {
                peers: 3,
                input_delay_ticks: 2,
                ..RollbackSettings::default()
            },
            true,
        );
        frame_three(&mut t, true);
        let head = ConfirmedHash { tick: 0, hash: 0 };
        let e = t.c.rollback_catch_up(Vec::new(), head).unwrap_err();
        assert!(e.contains("tick 1") && e.contains("tick 0"), "{e}");
    }

    #[test]
    fn the_packet_round_trips_as_json() {
        let packet = PeerPacket {
            tick: 12,
            epoch: 1,
            final_tick: 12,
            clock: 0,
            seen: Some(9),
            held: true,
            paced: false,
            frame: 12,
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
            holders: 3,
        };
        let text = serde_json::to_string(&packet).unwrap();
        let back: PeerPacket = serde_json::from_str(&text).unwrap();
        assert_eq!(back, packet);
        // A packet with a field the engine does not know is not one.
        assert!(
            serde_json::from_str::<PeerPacket>(
                r#"{"tick": 1, "ack": 0, "inputs": [], "confirmed": null, "extra": 1}"#
            )
            .is_err()
        );
        // A frame of a build without `seen` and `held` still reads: the sender then saw
        // nothing and stepped.
        let old: PeerPacket = serde_json::from_str(
            r#"{"tick": 12, "final_tick": 12, "ack": 9, "inputs": [], "confirmed": null}"#,
        )
        .unwrap();
        assert_eq!(old.seen, None);
        assert!(!old.held);
        // Settings: the defaults, and a field left out.
        let s: RollbackSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, RollbackSettings::default());
        let s: RollbackSettings = serde_json::from_str("{\"peers\": 3}").unwrap();
        assert_eq!(s.peers, 3);
        assert_eq!(s.input_delay_ticks, INPUT_DELAY_TICKS);
        assert_eq!(s.pace_ticks, PACE_TICKS);
        assert_eq!(PACE_TICKS, CATCH_UP_BEHIND_TICKS as u8);
        let s: RollbackSettings = serde_json::from_str("{\"pace_ticks\": 0}").unwrap();
        assert_eq!(s.pace_ticks, 0);
        s.validate().unwrap();
        // The pace is at most the window.
        let too_much = RollbackSettings {
            pace_ticks: MAX_PACE_TICKS + 1,
            ..RollbackSettings::default()
        };
        let e = too_much.validate().unwrap_err();
        assert!(
            e.contains("`pace_ticks` is 9") && e.contains("0 to 8"),
            "{e}"
        );
    }

    /// The records of `log` for the character `id`, with their ticks.
    fn records_of(log: &[TickInputs], id: EntityId) -> Vec<(u64, &EntityInput)> {
        log.iter()
            .flat_map(|changes| {
                changes
                    .records
                    .iter()
                    .map(move |record| (changes.tick, record))
            })
            .filter(|(_, record)| record.entity == id)
            .collect()
    }

    /// A host that gives the same record every frame, as a window does, puts one record on
    /// the wire: a peer keeps the record as the simulation stores it, within its ranges (a
    /// yaw beyond 360 wrapped, an action of 0 off), so given again it is what the tick would
    /// have anyway. Until 2026-12-21 a peer kept the record as it was given while the
    /// simulation stored it tidied, and from the tick that stored it on, the record given
    /// again differed from the stored one every time: a record every `1 + d` ticks for a
    /// record that never changed (a seated driver's dig: 169 records for a script of 12).
    #[test]
    fn a_record_given_again_each_frame_is_one_record_on_the_wire() {
        let mut p = peers(settings(2));
        let given = json!({"forward": 1, "yaw_deg": 370.0, "actions": {"radio": 0.0}});
        for _ in 1..=20 {
            frame(&mut p, Some(given.clone()), None).unwrap();
        }
        for _ in 1..=4 {
            frame(&mut p, None, None).unwrap();
        }
        let log = p.a.rollback().unwrap().log_since(1);
        let sent = records_of(&log, p.scout);
        assert_eq!(sent.len(), 1, "{sent:#?}");
        assert_eq!(sent[0].0, 3, "the first record is for tick 3, the delay");
        assert_eq!(sent[0].1.input.yaw_deg, 10.0, "{}", sent[0].1.input.yaw_deg);
        assert!(sent[0].1.input.actions.is_empty(), "an action of 0 is off");
        // Both step what one session steps, given the record at the tick it is for.
        let mut expected = reference(&[(1, 'a', given)], 24, 2);
        let hash_a = hash_of(&mut p.a);
        let hash_b = hash_of(&mut p.b);
        assert_eq!(hash_a, hash_b);
        assert_eq!(hash_a, hash_of(&mut expected));
    }

    /// The look a host does not give is the character's facing when the record's tick steps,
    /// on every peer alike: a character without a record faces where the world put it, and a
    /// seat turns it as its machine turns. A peer samples a record `1 + d` ticks before it
    /// steps; until 2026-12-21 the look was seeded from the facing of that moment, and the
    /// stored record, which the state hash writes, differed from the one a session alone
    /// stores whenever the facing moved in between (a seated driver's dig: another hash than
    /// the script on one session). Here a script of tick 1 turns the scout, as every peer's
    /// does, between the sampling and the tick.
    #[test]
    fn a_look_the_host_did_not_give_is_the_facing_of_the_tick_the_record_steps() {
        let mut p = peers(settings(2));
        let scout = p.scout;
        frame(&mut p, Some(json!({"forward": 1})), None).unwrap();
        let turn = json!({"id": scout.0, "rotation_y_deg": 90.0});
        for s in [&mut p.a, &mut p.b] {
            s.nested(|s| s.run("entity.set", &turn).unwrap());
        }
        for _ in 1..=8 {
            frame(&mut p, None, None).unwrap();
        }
        for s in [&p.a, &p.b] {
            let input = s.live().unwrap().input(scout).unwrap();
            assert_eq!(input.yaw_deg, 90.0, "{}", input.yaw_deg);
            assert_eq!(input.forward, 1.0);
        }
        // The log says what was stepped: the record of tick 3 looks east.
        let log = p.a.rollback().unwrap().log_since(1);
        let stepped = records_of(&log, scout);
        assert_eq!(stepped.len(), 1, "{stepped:#?}");
        assert_eq!(stepped[0].0, 3);
        assert_eq!(stepped[0].1.input.yaw_deg, 90.0);
        // One session that turns the scout as the scripts did and gives the record at the
        // tick it is for.
        let mut expected = Session::new(two_characters());
        expected.run("sim.start", &Value::Null).unwrap();
        expected.run("sim.step", &json!({"ticks": 1})).unwrap();
        expected.run("entity.set", &turn).unwrap();
        expected.run("sim.step", &json!({"ticks": 1})).unwrap();
        expected
            .run("sim.input", &with_entity(json!({"forward": 1}), scout))
            .unwrap();
        for _ in 3..=9 {
            expected.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        let hash_a = hash_of(&mut p.a);
        let hash_b = hash_of(&mut p.b);
        assert_eq!(hash_a, hash_b);
        assert_eq!(hash_a, hash_of(&mut expected));
    }
    /// A late joiner's log is an original's, entry for entry, at a tick both confirmed: the
    /// records it replayed are kept as every peer keeps a confirmed tick's (2026-12-27), its own
    /// from its start tick on, and those of a peer that left, and in id order on every peer
    /// (until 2026-12-27 `inputs_for` put a peer's own records first, so a late joiner's log was
    /// another's with the order of a tick's records turned). That a late joiner may serve the
    /// next one is `gamecraft-net`'s `tests/relay.rs`.
    #[test]
    fn a_late_joiner_holds_the_log_of_an_original_entry_for_entry() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three_in(three_characters(), settings, false);
        let mut wire: Wire = Vec::new();
        let mut frame = 0_u64;
        let record = |who: char, at: u64| match who {
            'a' => Some(records(at).0),
            'b' => records(at).1,
            'c' => Some(record_c(at)),
            _ => panic!("no such peer"),
        };
        for _ in 1..=30 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, false, u64::MAX, &record);
        }
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        let mut c = Session::new(t.world.clone());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_peer_joined(1, None).unwrap();
        c.rollback_catch_up(log, head)
            .expect("the snapshot replays to its hash");
        t.a.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.b.rollback_peer_joined(2, Some(vec![t.cara])).unwrap();
        t.a.rollback_known_through(2, head.tick).unwrap();
        t.b.rollback_known_through(2, head.tick).unwrap();
        t.c = c;
        t.c_plays = true;
        const UNTIL: u64 = 100;
        for _ in 31..=37 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, false, u64::MAX, &record);
        }
        while t.a.rollback().unwrap().tick() < UNTIL
            || t.b.rollback().unwrap().tick() < UNTIL
            || t.c.rollback().unwrap().tick() < UNTIL
        {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, true, UNTIL, &record);
        }
        for _ in 0..12 {
            frame += 1;
            for which in ['a', 'b', 'c'] {
                let mut own = match which {
                    'a' => std::mem::replace(&mut t.a, Session::new(three_characters())),
                    'b' => std::mem::replace(&mut t.b, Session::new(three_characters())),
                    'c' => std::mem::replace(&mut t.c, Session::new(three_characters())),
                    _ => panic!("no such peer"),
                };
                own.run("sim.step", &json!({"ticks": 0})).unwrap();
                let from = own.rollback().unwrap().seat();
                for (seat, packet) in own.rollback_take_outbox() {
                    push_wired(&mut wire, frame, from, seat, packet);
                }
                match which {
                    'a' => t.a = own,
                    'b' => t.b = own,
                    'c' => t.c = own,
                    _ => {}
                }
            }
            deliver_wired(&mut t, &mut wire, frame);
        }
        // The late joiner's log is the original's, entry for entry, to the tick both confirmed,
        // the records of a tick in id order on both.
        let head_a = t.a.rollback().unwrap().confirmed().expect("a confirmed");
        let head_c = t.c.rollback().unwrap().confirmed().expect("c confirmed");
        let both = head_a.tick.min(head_c.tick);
        let a_log: Vec<TickInputs> =
            t.a.rollback()
                .unwrap()
                .log_since(0)
                .into_iter()
                .filter(|kept| kept.tick <= both)
                .collect();
        let c_log: Vec<TickInputs> =
            t.c.rollback()
                .unwrap()
                .log_since(0)
                .into_iter()
                .filter(|kept| kept.tick <= both)
                .collect();
        assert!(
            a_log.iter().any(|kept| kept.records.len() > 1),
            "a tick with two records"
        );
        assert_eq!(
            a_log.len(),
            c_log.len(),
            "entry for entry: a {:?} against c {:?}",
            a_log.iter().map(|kept| kept.tick).collect::<Vec<_>>(),
            c_log.iter().map(|kept| kept.tick).collect::<Vec<_>>()
        );
        for (a, c) in a_log.iter().zip(c_log.iter()) {
            assert_eq!(a.tick, c.tick);
            assert_eq!(a.records.len(), c.records.len(), "tick {}", a.tick);
            for (x, y) in a.records.iter().zip(c.records.iter()) {
                assert_eq!(x.entity, y.entity, "tick {}", a.tick);
                assert_eq!(x.input, y.input, "tick {}", a.tick);
            }
        }
    }
    /// A tick that was confirmed and then stepped again on a record that came after all the same
    /// — a peer's last packets, arriving once it left and nothing waits for it — is kept in the
    /// log as it stepped the last time. Until 2026-12-28 the first entry stayed, and a late
    /// joiner's replay of the log ended on another hash than the peer that served it (8 runs of
    /// 10 in `gamecraft-net`'s `tests/relay.rs`, once the originals left).
    #[test]
    fn a_tick_stepped_again_after_it_was_confirmed_is_kept_in_the_log_as_it_stepped_the_last_time()
    {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three_in(three_characters(), settings, true);
        let mut wire: Wire = Vec::new();
        let mut frame = 0_u64;
        let record = |who: char, at: u64| match who {
            'a' => Some(records(at).0),
            'b' => records(at).1,
            'c' => Some(record_c(at)),
            _ => panic!("no such peer"),
        };
        for _ in 1..=25 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, true, u64::MAX, &record);
        }
        // Every packet due is delivered: `b` holds `c`'s record for the tick it is about to step.
        deliver_wired(&mut t, &mut wire, frame + 10);
        // `a`'s last packet, with its record for the tick `b` is about to step: still on the way
        // when `a` leaves (the relay's telling of the leaving goes one leg, a peer's packet two).
        let tick = t.b.rollback().unwrap().tick() + 1;
        let last = said(
            tick - 3,
            tick,
            frame + 1,
            false,
            vec![scout_at(
                tick,
                t.scout,
                Input {
                    forward: 1.0,
                    right: 0.5,
                    yaw_deg: 15.0,
                    ..Input::default()
                },
            )],
        );
        t.b.rollback_peer_left(0).unwrap();
        // `b` steps the tick without `a`'s record, and confirms and logs it: nothing waits for `a`.
        t.b.run("sim.step", &json!({"ticks": 1})).unwrap();
        let head = t.b.rollback().unwrap().confirmed().expect("b confirmed");
        assert_eq!(
            head.tick,
            tick,
            "the tick is final at once: {}",
            t.b.rollback().unwrap().json()
        );
        let before = t.b.rollback().unwrap().hash_of_tick(tick).expect("hashed");
        let logged = t.b.rollback().unwrap().log_since(tick);
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert!(
            logged[0].records.iter().any(|kept| kept.entity == t.cara),
            "stepped on c's record: {logged:?}"
        );
        assert!(
            !logged[0].records.iter().any(|kept| kept.entity == t.scout),
            "stepped without a's record: {logged:?}"
        );
        // Then `a`'s last packet comes: the record is late within the window, and the tick steps
        // again on it.
        t.b.rollback_deliver(0, last);
        t.b.run("sim.step", &json!({"ticks": 1})).unwrap();
        let after =
            t.b.rollback()
                .unwrap()
                .hash_of_tick(tick)
                .expect("hashed again");
        assert_ne!(before, after, "the tick stepped again on a's record");
        // The log says so: a fresh session replays it to the hash `b` holds of its head.
        let rollback = t.b.rollback().unwrap();
        let head = rollback.confirmed().expect("b confirmed");
        let log = rollback.log_since(0);
        let kept = log
            .iter()
            .find(|kept| kept.tick == tick)
            .expect("the tick is in the log");
        assert!(
            kept.records.iter().any(|kept| kept.entity == t.scout),
            "the log keeps the record the tick stepped with the last time: {kept:?}"
        );
        let mut fresh = Session::new(t.world.clone());
        fresh.run("sim.start", &Value::Null).unwrap();
        fresh
            .join_rollback(settings, 2, Some(vec![t.cara]))
            .unwrap();
        fresh.rollback_peer_joined(0, None).unwrap();
        fresh.rollback_peer_joined(1, None).unwrap();
        fresh
            .rollback_catch_up(log, head)
            .expect("the log replays to the hash of the head");
    }

    /// What a relay says of a seat that leaves (the `last` of its `Left`): the seat's newest
    /// packet, as it was, with the records of its newest packet to each receiver in the place
    /// of its own (the records a seat sends are the same to every receiver; only the
    /// acknowledged part differs, and where two say another record for one tick the later
    /// sampled one counts, as [`Rollback::take_packet`] does). `None` when the seat said
    /// nothing yet.
    fn last_word(wire: &Wire, leaver: usize) -> Option<PeerPacket> {
        let mut newest: Option<&PeerPacket> = None;
        let mut records: BTreeMap<u64, (u64, Vec<EntityInput>)> = BTreeMap::new();
        for (_, _, _, packet) in wire.iter().filter(|(_, from, _, _)| *from == leaver) {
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
        last.inputs = records
            .into_iter()
            .map(|(tick, (_, records))| TickInputs { tick, records })
            .collect();
        Some(last)
    }

    /// A peer leaves and its last frames reach the two survivors unevenly (one leg loses
    /// a packet, the other does not): until 2026-12-28 each stepped on the last record it
    /// happened to hold, and never heard it differed (a tick of a left peer is confirmed
    /// without asking it, and a packet tells one hash). With the seat's last word, the same
    /// for everybody, the survivors end on one hash and keep one log; a peer that comes
    /// back on the seat replays that log and stays on it.
    #[test]
    fn the_survivors_of_a_peer_whose_last_frames_reach_them_unevenly_end_on_one_hash_with_its_last_word()
     {
        let settings = again_settings();
        let mut t = three_in(three_characters(), settings, true);
        let mut wire: Wire = Vec::new();
        let mut frame = 0_u64;
        let record = |who: char, at: u64| match who {
            'a' => Some(records(at).0),
            'b' => records(at).1,
            'c' => Some(record_c(at)),
            _ => panic!("no such peer"),
        };
        for _ in 1..=40 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, true, u64::MAX, &record);
        }
        let show = |inputs: &[EntityInput]| {
            inputs
                .iter()
                .map(|kept| {
                    let all = serde_json::to_value(&kept.input).unwrap_or(Value::Null);
                    (
                        kept.entity.0,
                        all["forward"].clone(),
                        all["right"].clone(),
                        all["jump"].clone(),
                        all["run"].clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        // The leaver's last word, as the relay makes it.
        let last = last_word(&wire, 2).expect("the leaver said something");
        // What the leaver's frames under way would tell each survivor (delivered in the
        // frames to come): the test's case stands only if that is uneven, as a lossy link
        // tells, and differs from the word for at least one. `Left` comes first, with the
        // last word.
        let told = |to: usize| -> BTreeMap<u64, Vec<EntityInput>> {
            wire.iter()
                .filter(|(_, from, seat, _)| *from == 2 && *seat == to)
                .flat_map(|(.., packet)| packet.inputs.iter())
                .map(|changes| (changes.tick, changes.records.clone()))
                .collect()
        };
        let (told_a, told_b) = (told(0), told(1));
        let word: BTreeMap<u64, Vec<EntityInput>> = last
            .inputs
            .iter()
            .map(|changes| (changes.tick, changes.records.clone()))
            .collect();
        assert_ne!(
            told_a, told_b,
            "the link told the survivors evenly; a weaker case"
        );
        assert!(
            told_a != word || told_b != word,
            "the frames under way say what the word says; a weaker case"
        );
        goes_away(&mut t, &wire);
        for _ in 41..=70 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, false, u64::MAX, &record);
        }
        // Every frame due is delivered, and both read what came. Over a link that loses
        // frames the two need not stand on the same tick (a lost packet makes one wait a
        // frame, and the pace holds one tick behind as caught up): every tick both hold
        // must have the same hash, and the logs must be the same.
        deliver_wired(&mut t, &mut wire, frame + 10);
        for own in [&mut t.a, &mut t.b] {
            own.run("sim.step", &json!({"ticks": 0})).unwrap();
        }
        let ticks =
            t.a.rollback()
                .unwrap()
                .tick()
                .min(t.b.rollback().unwrap().tick());
        let mut compared = 0_u64;
        for at in 1..=ticks {
            let (mine, theirs) = (
                t.a.rollback().unwrap().hash_of_tick(at),
                t.b.rollback().unwrap().hash_of_tick(at),
            );
            // A hash the cache forgot on one and keeps on the other is no parting: what
            // both still hold must agree.
            if let (Some(mine), Some(theirs)) = (mine, theirs) {
                assert_eq!(
                    mine,
                    theirs,
                    "tick {at}: the survivors part; a steps {:?}, b steps {:?}",
                    show(&t.a.rollback().unwrap().inputs_for(at)),
                    show(&t.b.rollback().unwrap().inputs_for(at)),
                );
                compared += 1;
            }
        }
        assert!(compared >= 30, "only {compared} ticks compared");
        let log = |own: &Session| -> BTreeMap<u64, Vec<EntityInput>> {
            own.rollback()
                .unwrap()
                .log_since(0)
                .into_iter()
                .map(|kept| (kept.tick, kept.records))
                .collect()
        };
        let (log_a, log_b) = (log(&t.a), log(&t.b));
        let logged = *log_a
            .keys()
            .max()
            .unwrap_or(&0)
            .min(log_b.keys().max().unwrap_or(&0));
        for at in 1..=logged {
            assert_eq!(
                log_a.get(&at),
                log_b.get(&at),
                "tick {at}: the survivors log it differently"
            );
        }
        assert!(t.a.rollback().unwrap().desync().is_none());
        assert!(t.b.rollback().unwrap().desync().is_none());
        // The seat is given again: the returning peer replays `a`'s log and stays on it.
        let log = t.a.rollback().unwrap().log_since(0);
        let mut back = Session::new(t.world.clone());
        back.run("sim.start", &Value::Null).unwrap();
        back.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        for seat in [0, 1] {
            back.rollback_peer_joined(seat, None).unwrap();
        }
        let head = t.a.rollback().unwrap().confirmed().expect("a confirmed");
        back.rollback_catch_up(log, head)
            .expect("the log replays to the hash of the head");
    }

    /// The word at the longest lag the window allows: it comes to a survivor when that
    /// stands `RESIM_BUDGET_TICKS - 1` ticks past the tick the seat lets go on, the last lag
    /// at which the tick is still stepped again. Before `Left` such a tick cannot have been
    /// confirmed (the seat's `final_tick` held it back), so the ring still holds it: the tick
    /// steps again on the released record, the rollback is counted, and the survivor ends on
    /// the hash of one that had the word at once. One tick later it is beyond the window, and
    /// said so (`beyond_window`): the window's promise, kept to the tick.
    #[test]
    fn the_word_at_the_longest_lag_the_window_allows_still_lets_the_tick_step_again() {
        for lag in [RESIM_BUDGET_TICKS - 1, RESIM_BUDGET_TICKS] {
            let settings = again_settings();
            let mut t = three(settings, true);
            for _ in 1..=30 {
                frame_three(&mut t, true);
            }
            let word = {
                // The word as the relay makes it: `c`'s newest packet, with its records.
                let at = t.c.rollback().unwrap().tick();
                let records = (at.saturating_sub(3)..=at.saturating_add(2))
                    .filter_map(|tick| {
                        t.c.rollback()
                            .unwrap()
                            .log_since(tick)
                            .into_iter()
                            .find(|kept| kept.tick == tick)
                            .map(|kept| TickInputs {
                                tick,
                                records: kept
                                    .records
                                    .iter()
                                    .filter(|record| record.entity == t.cara)
                                    .cloned()
                                    .collect(),
                            })
                    })
                    .filter(|kept| !kept.records.is_empty())
                    .collect();
                PeerPacket {
                    tick: at,
                    epoch: 1,
                    final_tick: at + 2,
                    frame: 100,
                    clock: 100,
                    seen: None,
                    held: false,
                    paced: false,
                    waited: 0,
                    ack: 0,
                    inputs: records,
                    confirmed: None,
                    holders: 3,
                }
            };
            let let_go = word.final_tick + 1;
            // Both are told the seat left; `b` gets the word at once, `a` steps the released
            // tick without it and `lag` ticks more: the word comes when `a` stands `lag` ticks
            // past it (a relay's Left reaches the two on different legs).
            t.b.rollback_peer_left_with(2, Some(word.clone())).unwrap();
            t.a.rollback_peer_left(2).unwrap();
            t.c_plays = false;
            while t.a.rollback().unwrap().tick() < let_go {
                stepped!(t, a, 1);
                stepped!(t, b, 1);
            }
            let before = t.a.rollback().unwrap().hash_of_tick(let_go);
            for _ in 1..=lag {
                stepped!(t, a, 1);
                stepped!(t, b, 1);
            }
            let rollbacks = counted(&t.a, "rollbacks");
            assert_eq!(
                t.a.rollback().unwrap().tick(),
                let_go + lag,
                "a stands `lag` ticks past the released tick"
            );
            t.a.rollback_peer_left_with(2, Some(word)).unwrap();
            // The frame that reads the word asks for the rollback; the next step runs it.
            stepped!(t, a, 0);
            assert!(
                before.is_some(),
                "lag {lag}: the ring holds the released tick"
            );
            let late = counted(&t.a, "late_inputs");
            let beyond = t.a.rollback().unwrap().beyond_window();
            stepped!(t, a, 1);
            let after = t.a.rollback().unwrap().hash_of_tick(let_go);
            if lag < RESIM_BUDGET_TICKS {
                assert!(
                    counted(&t.a, "rollbacks") > rollbacks,
                    "lag {lag}: the tick steps again: late {late} asked {:?}",
                    t.a.rollback().unwrap().asked(),
                );
                assert!(
                    late > 0,
                    "lag {lag}: the released record was a late input: {}",
                    t.a.rollback().unwrap().json()
                );
                assert_ne!(before, after, "lag {lag}: on the released record");
                assert_eq!(
                    after,
                    t.b.rollback().unwrap().hash_of_tick(let_go),
                    "lag {lag}: as `b` did"
                );
                assert!(beyond.is_none(), "lag {lag}: {beyond:?}");
            } else {
                assert!(
                    beyond.is_some(),
                    "lag {lag}: the tick is beyond the window, and said so"
                );
            }
        }
    }

    /// The word says nothing after the tick the seat lets go on: a record of it above that
    /// tick (which would set the character going again) is dropped. The holder's last
    /// packet can carry one, for the ticks to come (its own input delay), and those count
    /// no more once the seat is gone.
    #[test]
    fn a_record_of_the_word_above_the_tick_the_seat_lets_go_on_is_dropped() {
        let mut p = peers(settings(2));
        for _ in 1..=20 {
            frame(
                &mut p,
                Some(json!({"forward": 1})),
                Some(json!({"forward": 1, "yaw_deg": 137})),
            )
            .unwrap();
        }
        let stood_before = stands(&p.a, p.walker);
        let at = p.b.rollback().unwrap().tick();
        // The word with a record for the tick after the let-go one: a stride, not released.
        let word = said(
            at,
            at + 2,
            100,
            false,
            vec![TickInputs {
                tick: at + 4,
                records: vec![EntityInput {
                    entity: p.walker,
                    input: Input {
                        forward: 1.0,
                        yaw_deg: 137.0,
                        ..Input::default()
                    },
                    look_follows: false,
                }],
            }],
        );
        p.a.rollback_peer_left_with(1, Some(word)).unwrap();
        for _ in 1..=30 {
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        let after = stands(&p.a, p.walker);
        let (dx, dz) = (after[0] - stood_before[0], after[2] - stood_before[2]);
        let moved = (dx * dx + dz * dz).sqrt();
        assert!(moved < 1.0, "the character went on walking: {moved}");
        let beyond = at + 4;
        assert!(
            p.a.rollback()
                .unwrap()
                .log_since(beyond)
                .iter()
                .all(|kept| kept
                    .records
                    .iter()
                    .all(|record| record.entity != p.walker || record.input.forward == 0.0)),
            "the record above the let-go tick was taken"
        );
    }

    /// A player who looks at 137 degrees, changes nothing for a hundred ticks (every record
    /// acknowledged, so the seat's last word carries none), and drops out: the character
    /// still looks there, standing still, on both survivors, and they end on one hash. The
    /// let-go record is the newest the link kept at or before the word's final tick, which
    /// every survivor holds since the holder's packets acknowledged it; else what the
    /// simulation stored at that tick. Until 2026-12-28 a character the word said nothing of
    /// let go on `Input::default()`: yaw 0, and who dropped out turned to the north at once.
    #[test]
    fn a_player_who_changed_nothing_for_a_while_drops_out_and_still_looks_where_it_looked() {
        let mut p = peers(settings(2));
        // Ten ticks walking and looking at 137 degrees, then a hundred ticks standing, still
        // looking there: the same record, so the host samples nothing new and all is
        // acknowledged.
        for _ in 1..=10 {
            frame(
                &mut p,
                Some(json!({"forward": 1})),
                Some(json!({"forward": 1, "yaw_deg": 137})),
            )
            .unwrap();
        }
        for _ in 11..=110 {
            frame(
                &mut p,
                Some(json!({"forward": 1})),
                Some(json!({"forward": 0, "yaw_deg": 137})),
            )
            .unwrap();
        }
        let looked = |own: &Session| {
            own.live()
                .and_then(|sim| sim.character_state(p.walker))
                .map_or(0.0, |kept| kept.rotation_y_deg)
        };
        let stood = |own: &Session| stands(own, p.walker);
        assert!((looked(&p.a) - 137.0).abs() < 0.5, "{}", looked(&p.a));
        assert_eq!(looked(&p.b), looked(&p.a));
        let stood_before = stood(&p.a);
        // The word: the holder's newest packet, which carries nothing, since all was
        // acknowledged (a player who changed nothing for a while).
        let at = p.b.rollback().unwrap().tick();
        let word = said(at, at + 2, 100, false, Vec::new());
        p.a.rollback_peer_left_with(1, Some(word)).unwrap();
        for _ in 1..=30 {
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
        }
        assert!(
            (looked(&p.a) - 137.0).abs() < 0.5,
            "the character turned: {}",
            looked(&p.a)
        );
        assert_eq!(stood(&p.a), stood_before, "the character moved");
        assert!(
            p.a.rollback().unwrap().desync().is_none(),
            "{}",
            p.a.rollback().unwrap().json()
        );
        // The let-go record is in the log as a peer's record is: the yaw it kept.
        let let_go = at + 2 + 1;
        let record =
            p.a.rollback()
                .unwrap()
                .log_since(let_go)
                .into_iter()
                .find(|kept| kept.tick == let_go)
                .and_then(|kept| {
                    kept.records
                        .into_iter()
                        .find(|record| record.entity == p.walker)
                })
                .expect("the let-go record is logged");
        assert!(
            (record.input.yaw_deg - 137.0).abs() < 0.5,
            "the let-go record's yaw: {record:?}"
        );
        assert!(record.input.is_idle(), "{record:?}");
    }

    /// The let-go record is the same on two survivors that stand ten ticks apart. A player
    /// whose records keep no look of their own (`look_follows`: where the character looks is
    /// its facing when the tick steps) is silent for longer than the ring holds, so one
    /// survivor's link still keeps its acknowledged record and the other's does not: the one
    /// releases that record, the other what the simulation stored. Both must be the same
    /// record, or the two part at the let-go tick: one hash for three hundred ticks, equal
    /// logs, and the character stands still looking where it looked, on both.
    #[test]
    fn the_let_go_record_is_the_same_on_two_survivors_ten_ticks_apart() {
        let settings = again_settings();
        let mut t = three(settings, true);
        // `c` walks twenty ticks with no look of its own, then stands still for forty with
        // the same record, a released one, given again each frame: the host that gives the
        // same record says nothing new, so every record is acknowledged and the ring (eight
        // ticks) no longer holds the last one that changed.
        let still = json!({"forward": 0, "right": 0});
        for _ in 1..=40 {
            let (ticks_c, _) = host_step(&t.c, t.c.rollback().unwrap().tick() + 1, u64::MAX);
            let (ticks_a, plays_a) = host_step(&t.a, t.a.rollback().unwrap().tick() + 1, u64::MAX);
            let (ticks_b, plays_b) = host_step(&t.b, t.b.rollback().unwrap().tick() + 1, u64::MAX);
            t.c.run("sim.input", &with_entity(still.clone(), t.cara))
                .unwrap();
            t.inputs
                .push((t.c.rollback().unwrap().tick() + 1, 'c', still.clone()));
            for (which, ticks, plays) in [('a', ticks_a, plays_a), ('b', ticks_b, plays_b)] {
                if !plays || ticks == 0 {
                    continue;
                }
                let own: &mut Session = if which == 'a' { &mut t.a } else { &mut t.b };
                let at = own.rollback().unwrap().tick() + 1;
                let (given, id) = if which == 'a' {
                    (Some(records(at).0), t.scout)
                } else {
                    (records(at).1, t.walker)
                };
                if let Some(given) = given {
                    own.run("sim.input", &with_entity(given.clone(), id))
                        .unwrap();
                    t.inputs.push((at, which, given));
                }
            }
            stepped!(t, a, ticks_a.min(1));
            stepped!(t, b, ticks_b.min(1));
            stepped!(t, c, ticks_c.min(1));
        }
        let cara = t.cara;
        let looked = |own: &Session| {
            own.live()
                .and_then(|sim| sim.character_state(cara))
                .map_or(0.0, |kept| kept.rotation_y_deg)
        };
        let (looked_a, looked_b) = (looked(&t.a), looked(&t.b));
        assert!(
            (looked_a - looked_b).abs() < 1e-9,
            "the character looked the same way on both before the leave: {looked_a} {looked_b}"
        );
        // The leave with a word that carries nothing of the character (all was
        // acknowledged), as a relay says it to both: the same word, on the same frame.
        let word = {
            let at = t.a.rollback().unwrap().tick();
            said(at, at + 2, 100, false, Vec::new())
        };
        for s in [&mut t.a, &mut t.b] {
            s.rollback_peer_left_with(2, Some(word.clone())).unwrap();
        }
        t.c_plays = false;
        // What the reference steps from the let-go tick on: the character lets go, looking
        // where it faces (the record keeps no look of its own), as the word says.
        t.inputs.push((
            word.final_tick + 1 - 2,
            'c',
            json!({"forward": 0, "right": 0}),
        ));
        // `a` is ten ahead of `b`: both step until each stands at 300, `b` catching up on
        // the records it was given.
        run_three_to(&mut t, 300);
        for s in [&mut t.a, &mut t.b] {
            assert_eq!(s.rollback().unwrap().tick(), 300, "both stand at 300");
        }
        let hash = hash_of(&mut reference_three(&t.inputs, 300, 2));
        for (who, s) in [("a", &mut t.a), ("b", &mut t.b)] {
            assert_eq!(hash_of(s), hash, "peer {who}: one hash, the reference's");
        }
        let (looked_a, looked_b) = (looked(&t.a), looked(&t.b));
        assert!(
            (looked_a - looked_b).abs() < 1e-9,
            "the character looks the same way on both: {looked_a} {looked_b}"
        );
        // The let-go record, in both logs, the same one: `look_follows` and all.
        let let_go = word.final_tick + 1;
        let record = |own: &Session| -> Option<EntityInput> {
            own.rollback()
                .unwrap()
                .log_since(let_go)
                .into_iter()
                .find(|kept| kept.tick == let_go)
                .and_then(|kept| {
                    kept.records
                        .into_iter()
                        .find(|record| record.entity == cara)
                })
        };
        let (record_a, record_b) = (record(&t.a), record(&t.b));
        assert!(
            record_a.is_some() && record_b.is_some(),
            "the let-go tick is logged on both"
        );
        assert_eq!(record_a, record_b, "the same let-go record on both");
        let log_a = t.a.rollback().unwrap().log_since(0);
        let log_b = t.b.rollback().unwrap().log_since(0);
        assert_eq!(
            log_a.len(),
            log_b.len(),
            "equal logs: {} {}",
            log_a.len(),
            log_b.len()
        );
        for (kept_a, kept_b) in log_a.iter().zip(log_b.iter()) {
            assert_eq!(
                (kept_a.tick, kept_a.records.len()),
                (kept_b.tick, kept_b.records.len())
            );
        }
    }

    fn again_settings() -> RollbackSettings {
        RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        }
    }

    /// The peer of seat 2 comes back on the seat it left, as a relay seats it again: a fresh
    /// session at tick 0 replays `a`'s log to `a`'s confirmed tick (the head), told by its
    /// welcome that it is the seat's `epoch`th holder; the others are told it joined again at
    /// the head, with the epoch, and know its inputs through the head. The answer is the head.
    fn comes_back(t: &mut Three, settings: RollbackSettings, epoch: u64) -> ConfirmedHash {
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        let mut c = Session::new(t.world.clone());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_peer_joined(1, None).unwrap();
        c.rollback_catch_up(log, head)
            .expect("the snapshot replays to its hash");
        c.rollback_at_epoch(epoch);
        assert_eq!(c.rollback().unwrap().epoch(), epoch);
        for other in [&mut t.a, &mut t.b] {
            other
                .rollback_peer_joined(2, Some(vec![t.cara]))
                .expect("the seat that left is given again to its holder");
            other.rollback_peer_epoch(2, epoch).unwrap();
            other.rollback_known_through(2, head.tick).unwrap();
            let state = other.rollback().unwrap().json();
            assert_eq!(state["links"][2]["epoch"], epoch, "{state}");
            assert_eq!(state["links"][2]["joined"], true, "{state}");
            assert_eq!(state["links"][2]["left"], false, "{state}");
            // The new holder replayed to its head, so it acknowledged everything through it:
            // the first packet to it begins at the head (until 2026-12-29 the link said 0,
            // and the packets began at the oldest record kept, 120 ticks back).
            assert_eq!(
                state["links"][2]["acked_tick"],
                json!(head.tick),
                "the new holder acknowledged its head: {state}"
            );
        }
        t.c = c;
        t.c_plays = true;
        head
    }

    /// The peer of seat 2 leaves, told as a host without a relay tells it: every frame was
    /// delivered ([`frame_three`]'s links lose nothing), so there is no word to say.
    fn goes_away_said(t: &mut Three) {
        t.a.rollback_peer_left(2).unwrap();
        t.b.rollback_peer_left(2).unwrap();
        t.c_plays = false;
    }

    /// The peer of seat 2 leaves, as a relay tells it: the others hear its last word, the
    /// same one ([`last_word`]), and it steps no more. The frames of it still on the wire
    /// come as they come: a relay forwards them, and the engine refuses them as a left
    /// seat's word beyond its last.
    fn goes_away(t: &mut Three, wire: &Wire) {
        let last = last_word(wire, 2);
        t.a.rollback_peer_left_with(2, last.clone()).unwrap();
        t.b.rollback_peer_left_with(2, last).unwrap();
        t.c_plays = false;
    }

    fn all_three_on_one_hash(t: &mut Three, ticks: u64) {
        let mut expected = reference_three(&t.inputs, ticks, 2);
        let hash = hash_of(&mut expected);

        for (who, s) in [("a", &mut t.a), ("b", &mut t.b), ("c", &mut t.c)] {
            assert_eq!(s.rollback().unwrap().tick(), ticks, "peer {who}");
            if hash_of(s) != hash {
                // The first tick the peer and the reference differ on, and what each stepped there.
                let mut first = None;
                for tick in 1..=ticks {
                    let theirs = s.rollback().and_then(|r| r.hash_of_tick(tick));
                    if theirs.is_some()
                        && theirs != expected.rollback().and_then(|r| r.hash_of_tick(tick))
                    {
                        first = Some(tick);
                        break;
                    }
                }
                let around = |s: &mut Session, at: u64| {
                    s.rollback()
                        .map(|r| r.log_since(at.saturating_sub(2)))
                        .map(|log| {
                            log.into_iter()
                                .take_while(|k| k.tick <= at)
                                .map(|k| (k.tick, k.records.clone()))
                                .collect::<Vec<_>>()
                        })
                };
                let at = first.unwrap_or(ticks);
                panic!(
                    "peer {who} differs from the reference, first at {first:?}: peer {:#?} reference {:#?}",
                    around(s, at),
                    around(&mut expected, at),
                );
            }
            assert_eq!(hash_of(s), hash, "peer {who}");
            assert!(
                s.rollback().unwrap().desync().is_none(),
                "peer {who}: {:?}",
                s.rollback().unwrap().desync()
            );
            assert!(
                s.rollback().unwrap().beyond_window().is_none(),
                "peer {who}: {:?}",
                s.rollback().unwrap().beyond_window()
            );
            assert_eq!(
                s.rollback().unwrap().confirmed_tick(),
                Some(ticks),
                "peer {who}"
            );
        }
    }

    /// A seat that left is given again to the same player, as a late joiner on a seat that
    /// was used before: `c` plays thirty frames, leaves (told to the others, who go on
    /// without it: its character keeps its record), and comes back on the head `a`
    /// confirmed, as the seat's second holder. The three end on the hash of one session
    /// that played the same records, 300 ticks after the start. Until 2026-12-28
    /// `peer_joined` refused a seat that joined already, since `joined` stays true for ever
    /// after a `Left`, and the design said the seat is not given again.
    #[test]
    fn a_seat_that_left_is_given_again_to_its_holder_as_a_late_joiner_and_all_end_on_one_hash() {
        let settings = again_settings();
        let mut t = three(settings, true);
        for _ in 1..=30 {
            frame_three(&mut t, true);
        }
        goes_away_said(&mut t);
        run_three_to(&mut t, 60);
        assert_eq!(counted(&t.a, "former_packets"), 0);
        let head = comes_back(&mut t, settings, 2);
        assert_eq!(
            head.tick, 60,
            "nobody else lags: the head is where `a` stands"
        );
        run_three_to(&mut t, 300);
        all_three_on_one_hash(&mut t, 300);
        assert_eq!(t.c.rollback().unwrap().epoch(), 2);
    }

    /// Twice: the holder leaves and comes back again, the seat's third holder.
    #[test]
    fn a_seat_is_given_again_twice_and_all_end_on_one_hash() {
        let settings = again_settings();
        let mut t = three(settings, true);
        for _ in 1..=30 {
            frame_three(&mut t, true);
        }
        goes_away_said(&mut t);
        run_three_to(&mut t, 60);
        comes_back(&mut t, settings, 2);
        run_three_to(&mut t, 90);
        goes_away_said(&mut t);
        run_three_to(&mut t, 120);
        comes_back(&mut t, settings, 3);
        run_three_to(&mut t, 300);
        all_three_on_one_hash(&mut t, 300);
        assert_eq!(t.c.rollback().unwrap().epoch(), 3);
    }

    /// A packet of the seat's former holder that comes once the seat was given again says
    /// the seat and not the holder: nothing of it is taken, and it is counted
    /// (`former_packets`). The same packet of the new holder is taken. Until 2026-12-28 the
    /// two were not told apart, and a last packet under way could give the new holder's
    /// character the former one's record (or put an older sample back over a newer one).
    #[test]
    fn a_packet_of_a_former_holder_under_way_is_refused_and_counted_and_one_of_the_new_holder_is_taken()
     {
        let settings = again_settings();
        let mut t = three(settings, true);
        for _ in 1..=30 {
            frame_three(&mut t, true);
        }
        goes_away_said(&mut t);
        run_three_to(&mut t, 60);
        comes_back(&mut t, settings, 2);
        // The others go on a frame; the former holder's last packet would have come now.
        run_three_to(&mut t, 62);
        // What the last settle brought is read first, as a frame would.
        stepped!(t, a, 0);
        let at = t.a.rollback().unwrap().tick();
        let packet = |epoch: u64| PeerPacket {
            tick: at,
            epoch,
            final_tick: at,
            clock: 0,
            seen: None,
            held: false,
            paced: false,
            frame: 500,
            waited: 0,
            ack: 0,
            inputs: vec![TickInputs {
                tick: at + 3,
                records: vec![EntityInput {
                    entity: t.cara,
                    input: gamecraft_sim::Input {
                        forward: 1.0,
                        ..gamecraft_sim::Input::default()
                    },
                    look_follows: false,
                }],
            }],
            confirmed: None,
            holders: 3,
        };
        let before = counted(&t.a, "former_packets");
        let received = counted(&t.a, "packets_received");
        let late = counted(&t.a, "late_inputs");
        t.a.rollback_deliver(2, packet(1));
        t.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(counted(&t.a, "former_packets"), before + 1);
        assert_eq!(counted(&t.a, "packets_received"), received + 1);
        assert_eq!(
            counted(&t.a, "late_inputs"),
            late,
            "nothing of it was taken"
        );
        assert_eq!(
            counted(&t.a, "bad_packets"),
            0,
            "it was a packet, of another holder"
        );
        assert!(
            t.a.rollback()
                .unwrap()
                .inputs_for(at + 3)
                .iter()
                .all(|kept| kept.entity != t.cara),
            "the former holder's record is not the new one's"
        );
        // The same packet of the seat's second holder is the new holder's: taken.
        t.a.rollback_deliver(2, packet(2));
        t.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert_eq!(counted(&t.a, "former_packets"), before + 1);
        assert!(
            t.a.rollback()
                .unwrap()
                .inputs_for(at + 3)
                .iter()
                .any(|kept| kept.entity == t.cara),
            "the new holder's record is taken"
        );
    }

    /// What the former holder sent for ticks above the head the new holder replayed to
    /// counts no more: the new holder steps those ticks on the record its replay stored at
    /// the head, so the others step them again without the former holder's records. Here
    /// `b`'s last packets are under way when it leaves, and come after the `Left` as a left
    /// peer's last packets do (`a` steps the ticks again on them, and the log says so); the
    /// head the returning peer replays to is 30, below the ticks `a` stepped with them, so
    /// `a` asks a rollback to 31 and steps 31 to 33 on the record stored at 30, as `b`
    /// does. Until 2026-12-28 the former holder's records above the head stayed, and the
    /// two peers stepped those ticks on another record.
    #[test]
    fn the_former_holder_s_records_above_the_head_count_no_more_and_the_ticks_step_again_as_the_returning_peer_did()
     {
        let settings = settings(2);
        let mut p = peers(settings);
        // `b`'s packets from frame 28 on are under way: the test holds them. Its record
        // changes each of those frames, so each is a record of a tick to come.
        let mut under_way: Vec<PeerPacket> = Vec::new();
        for at in 1..=30 {
            let a = records(at).0;
            let b = if at >= 28 {
                Some(json!({"forward": 1.0, "right": 0.1 * at as f64}))
            } else {
                records(at).1
            };
            p.a.run("sim.input", &with_entity(a, p.scout)).unwrap();
            if let Some(b) = b {
                p.b.run("sim.input", &with_entity(b, p.walker)).unwrap();
            }
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
            to_b(&mut p);
            p.b.run("sim.step", &json!({"ticks": 1})).unwrap();
            let out = p.b.rollback_take_outbox();
            if at >= 28 {
                under_way.extend(out.into_iter().map(|(_, packet)| packet));
            } else {
                for (_, packet) in out {
                    p.a.rollback_deliver(1, packet);
                }
            }
        }
        assert_eq!(under_way.len(), 3, "three packets under way");
        // `b` leaves at 30: `a` is told, and goes on alone.
        // `b`'s packets held from frame 28 make `a` wait for it by the pace for a frame, so
        // `a` stands at 29 or 30; `b` sampled at frames 28 to 30 for the ticks 31 to 33.
        let stood = p.a.rollback().unwrap().tick();
        assert!(stood >= 29, "a stands at {stood}");
        p.a.rollback_peer_left(1).unwrap();
        for at in stood + 1..=stood + 3 {
            let (a, _) = records(at);
            p.a.run("sim.input", &with_entity(a, p.scout)).unwrap();
            p.a.run("sim.step", &json!({"ticks": 1})).unwrap();
            let _ = p.a.rollback_take_outbox();
        }
        assert_eq!(p.a.rollback().unwrap().tick(), stood + 3);
        // `b`'s last packets come: the ticks 31 and 32 are within the window and stepped
        // again on `b`'s records (as a left peer's last packets are), 33 gets `b`'s sample
        // for it.
        for packet in under_way {
            p.a.rollback_deliver(1, packet);
        }
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        // (The ask ran in that step: a frame of no tick steps the ticks a waiting ask is for.)
        assert_eq!(
            counted(&p.a, "rollbacks"),
            1,
            "{}",
            p.a.rollback().unwrap().json()
        );
        assert!(
            p.a.rollback().unwrap().json()["last_rollback"]["to_tick"]
                .as_u64()
                .is_some_and(|to| to <= 31),
            "a steps the ticks again on the former holder's records: {}",
            p.a.rollback().unwrap().json()
        );
        // The head the returning peer replays to is 30, where `a`'s confirmed tick stood
        // when the relay asked (the link's delay keeps it behind `a`'s tick).
        let head = ConfirmedHash {
            tick: 30,
            hash: p
                .a
                .rollback()
                .unwrap()
                .hash_of_tick(30)
                .expect("the hash of 30 is kept"),
        };
        let log = p.a.rollback().unwrap().log_since(0);
        let mut b = Session::new(two_characters());
        b.run("sim.start", &Value::Null).unwrap();
        b.join_rollback(settings, 1, None).unwrap();
        b.rollback_peer_joined(0, None).unwrap();
        b.rollback_catch_up(
            log.into_iter().filter(|kept| kept.tick <= 30).collect(),
            head,
        )
        .expect("the log replays to the hash of the head");
        b.rollback_at_epoch(2);
        // The returning peer is the peer of seat 1 now: the one before is gone.
        p.b = b;
        p.a.rollback_peer_joined(1, None)
            .expect("the seat that left is given again to its holder");
        p.a.rollback_peer_epoch(1, 2).unwrap();
        p.a.rollback_known_through(1, 30).unwrap();
        let asked = p.a.rollback().unwrap().asked();
        assert_eq!(
            asked,
            Some(Asked { tick: 31, peer: 1 }),
            "the ticks above the head step again without the former holder's records"
        );
        // `a` runs the rollback, and `b` steps 31 to 33 on the record stored at 30, with
        // `a`'s records of those ticks as they come.
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        assert!(p.a.rollback().unwrap().asked().is_none());
        for _ in 31..=stood + 4 {
            for (_, packet) in p.a.rollback_take_outbox() {
                p.b.rollback_deliver(0, packet);
            }
            p.b.run("sim.step", &json!({"ticks": 1})).unwrap();
            for (_, packet) in p.b.rollback_take_outbox() {
                p.a.rollback_deliver(1, packet);
            }
            p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        }
        for tick in 31..=stood + 3 {
            let mine = p.a.rollback().unwrap().hash_of_tick(tick);
            let theirs = p.b.rollback().unwrap().hash_of_tick(tick);
            assert_eq!(mine, theirs, "tick {tick}: the returning peer and `a`");
            assert!(mine.is_some(), "tick {tick} is kept");
        }
        assert!(p.a.rollback().unwrap().desync().is_none());
        assert!(p.b.rollback().unwrap().desync().is_none());
    }

    /// Over a link of three frames with loss: `c` plays forty frames, leaves, and comes back
    /// while the others roll back on late records. Its last packets under way come after the
    /// seat was given again, and are refused; the three end on the hash of a session alone
    /// replaying `a`'s log.
    #[test]
    fn a_peer_comes_back_while_the_others_roll_back_and_all_end_on_one_hash() {
        let settings = again_settings();
        let mut t = three_in(three_characters(), settings, true);
        let mut wire: Wire = Vec::new();
        let mut frame = 0_u64;
        let record = |who: char, at: u64| match who {
            'a' => Some(records(at).0),
            'b' => records(at).1,
            'c' => Some(record_c(at)),
            _ => panic!("no such peer"),
        };
        for _ in 1..=40 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, true, u64::MAX, &record);
        }
        goes_away(&mut t, &wire);
        for _ in 41..=43 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, false, u64::MAX, &record);
        }
        let rollbacks = counted(&t.a, "rollbacks");
        comes_back(&mut t, settings, 2);
        const UNTIL: u64 = 150;
        let mut former_at_rejoin = 0;
        // Bounded: a session in which nobody reaches `UNTIL` is stuck, and the test says who
        // waits for whom.
        let mut reached = false;
        for _ in 0..600 {
            frame += 1;
            frame_all(&mut t, &mut wire, frame, true, UNTIL, &record);
            if former_at_rejoin == 0 && counted(&t.a, "former_packets") > 0 {
                former_at_rejoin = frame;
            }
            if t.a.rollback().unwrap().tick() >= UNTIL && t.c.rollback().unwrap().tick() >= UNTIL {
                reached = true;
                break;
            }
        }
        assert!(
            reached,
            "the peers did not reach tick {UNTIL}: a [{}] b [{}] c [{}]",
            t.a.rollback().unwrap().json(),
            t.b.rollback().unwrap().json(),
            t.c.rollback().unwrap().json()
        );
        for _ in 0..12 {
            frame += 1;
            for which in ['a', 'b', 'c'] {
                let mut own = match which {
                    'a' => std::mem::replace(&mut t.a, Session::new(three_characters())),
                    'b' => std::mem::replace(&mut t.b, Session::new(three_characters())),
                    _ => std::mem::replace(&mut t.c, Session::new(three_characters())),
                };
                own.run("sim.step", &json!({"ticks": 0})).unwrap();
                let from = own.rollback().unwrap().seat();
                for (seat, packet) in own.rollback_take_outbox() {
                    push_wired(&mut wire, frame, from, seat, packet);
                }
                match which {
                    'a' => t.a = own,
                    'b' => t.b = own,
                    _ => t.c = own,
                }
            }
            deliver_wired(&mut t, &mut wire, frame);
        }
        let ticks = t.a.rollback().unwrap().tick();
        assert_eq!(t.b.rollback().unwrap().tick(), ticks);
        assert_eq!(t.c.rollback().unwrap().tick(), ticks);
        let log = t.a.rollback().unwrap().log_since(1);
        let mut expected = reference_of_log_in(t.world.clone(), &log, ticks);
        let hash = hash_of(&mut expected);

        for (who, s) in [("a", &mut t.a), ("b", &mut t.b), ("c", &mut t.c)] {
            assert_eq!(hash_of(s), hash, "peer {who}");
            assert!(s.rollback().unwrap().desync().is_none(), "peer {who}");
            assert!(
                s.rollback().unwrap().beyond_window().is_none(),
                "peer {who}"
            );
        }
        assert!(
            counted(&t.a, "rollbacks") > rollbacks,
            "the others rolled back after the seat was given again"
        );
        assert!(
            counted(&t.a, "former_packets") >= 1,
            "the former holder's last packets under way came after the seat was given again: {}",
            t.a.rollback().unwrap().json()
        );
        assert!(former_at_rejoin > 0);
    }
    /// A seat that leaves lets go, whatever its last word says. A word the packet's rules
    /// refuse (a record of a character the seat does not play, a hostile relay's) is refused
    /// by every receiver the same way: the seat is left all the same, and the pace holds no
    /// frame for it. Until 2026-12-29 the refusal came back as an error, `left` stayed false,
    /// and a paced peer stood still for good (the hostile-frames test of the relay met it).
    #[test]
    fn a_seat_that_leaves_lets_go_though_its_last_word_is_refused() {
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let (scout, walker, cara) = (ids[0], ids[1], ids[2]);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![scout])).unwrap();
        a.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        for tick in 1..=30_u64 {
            for peer in [1, 2] {
                let packet = word(tick, tick + 2, tick, 1, vec![], None, a_holders(&a));
                a.rollback_deliver(peer, packet);
            }
            step_one(&mut a);
        }
        assert_eq!(a.rollback().unwrap().confirmed_tick(), Some(30));
        // `b`'s last word carries a record of a character `b` does not play: refused.
        let stranger = EntityInput {
            entity: EntityId(99),
            input: Input::default(),
            look_follows: false,
        };
        let mut last = word(31, 33, 31, 1, vec![], None, a_holders(&a));
        last.inputs = vec![TickInputs {
            tick: 31,
            records: vec![stranger],
        }];
        a.rollback_peer_left_with(1, Some(last))
            .expect("the seat leaves");
        let rollback = a.rollback().unwrap();
        assert_eq!(
            rollback.json()["links"][1]["left"],
            Value::Bool(true),
            "the seat is left though its word was refused: {}",
            rollback.json()
        );
        assert_eq!(rollback.stats().refused_words, 1);
        assert!(
            rollback.pacing_for(31).is_empty(),
            "the pace holds no frame for it"
        );
    }

    /// A seat the welcome named in neither list is left for the newcomer as the survivors
    /// were told it left at the start; taken later, it is taken up like any seat, with the
    /// epoch the survivors count. Until 2026-12-29 the newcomer waited for such a seat's
    /// packet for good (nobody was coming on it), and stepped its first ticks late.
    #[test]
    fn a_seat_a_newcomer_let_go_is_taken_up_when_it_joins_later_with_the_survivors_epoch() {
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let (scout, walker, cara) = (ids[0], ids[1], ids[2]);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![scout])).unwrap();
        a.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        // Seat 2: in neither list of the welcome, so left without a word.
        a.rollback_peer_left_with(2, None).unwrap();
        assert_eq!(a.rollback().unwrap().holders(), 2);
        assert!(a.rollback().unwrap().waiting_for(1).is_empty());
        for tick in 1..=30_u64 {
            let packet = word(tick, tick + 2, tick, 1, vec![], None, a_holders(&a));
            a.rollback_deliver(1, packet);
            step_one(&mut a);
        }
        // The seat is taken later, as the relay says in a `Joined`: taken up like any seat.
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        a.rollback_peer_epoch(2, 1).unwrap();
        let rollback = a.rollback().unwrap();
        assert_eq!(rollback.holders(), 3, "{}", rollback.json());
        assert_eq!(rollback.json()["links"][2]["left"], Value::Bool(false));
        assert_eq!(rollback.json()["links"][2]["joined"], Value::Bool(true));
        assert_eq!(rollback.json()["links"][2]["epoch"], 1);
    }

    /// A told hash is a word about a tick under the holders the teller counted when it
    /// **confirmed** it, not those it counts when it tells it. `a` confirms 1..10 beside an
    /// empty seat 2, then `d` takes seat 2 and gives input for ticks `a` confirmed already:
    /// `a` steps them again with it and confirms them anew. `b`'s packet, sent after it heard
    /// of `d` (its holders are 3, as `a`'s), still tells the hash of tick 4 it confirmed
    /// **before** `d` came, about a world without `d`'s input: under two holders. Until
    /// 2026-12-29 the word was filed under the sender's holders of now, compared, and the
    /// peers were told parted while their worlds were one (the relay's newcomer test at a
    /// head near the start, 25 of 40 runs with the cores busy: the same hashes and the same
    /// logs on both, and a parting at tick 4).
    #[test]
    fn a_hash_confirmed_under_other_holders_than_the_teller_counts_now_is_no_word() {
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let (scout, walker, cara) = (ids[0], ids[1], ids[2]);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![scout])).unwrap();
        a.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        // Seat 2 is empty for `a` (left without a word): ten ticks confirmed without it.
        a.rollback_peer_left_with(2, None).unwrap();
        for tick in 1..=10_u64 {
            let packet = word(tick, tick + 2, tick, 1, vec![], None, 2);
            a.rollback_deliver(1, packet);
            step_one(&mut a);
        }
        assert_eq!(a.rollback().unwrap().confirmed_tick(), Some(10));
        let before = a.rollback().unwrap().hash_of_tick(4);
        // `d` takes seat 2 and gives input for tick 4: `a` steps 4 again with it.
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        assert_eq!(a_holders(&a), 3);
        let record = EntityInput {
            entity: cara,
            input: Input {
                forward: 1.0,
                ..Input::default()
            },
            look_follows: false,
        };
        let mut packet = word(4, 6, 4, 1, vec![], None, 3);
        packet.inputs = vec![TickInputs {
            tick: 4,
            records: vec![record],
        }];
        a.rollback_deliver(2, packet);
        step_one(&mut a);
        for tick in 5..=12_u64 {
            let packet = word(tick, tick + 2, tick, 1, vec![], None, 3);
            a.rollback_deliver(2, packet);
            step_one(&mut a);
        }
        let after = a.rollback().unwrap().hash_of_tick(4);
        assert_ne!(before, after, "tick 4 stepped again with d's input");
        assert!(
            a.rollback()
                .unwrap()
                .confirmed_tick()
                .is_some_and(|kept| kept > 4)
        );
        // `b`'s packet: holders 3 (it heard of `d`), the word of tick 4 confirmed under 2.
        let old_word = ConfirmedHash {
            tick: 4,
            hash: before.unwrap_or(0),
        };
        let packet = word(12, 14, 12, 1, vec![], Some(old_word), 2);
        a.rollback_deliver(1, packet);
        step_one(&mut a);
        assert!(
            a.rollback().unwrap().desync().is_none(),
            "a was told parted by a word confirmed under other holders: {:?}",
            a.rollback().unwrap().desync()
        );
        assert_eq!(a.rollback().unwrap().stats().stale_told, 1);
    }

    /// The records of a seat that left above the head a late joiner replays to. `a` and `b`
    /// confirm 1..61 beside `c`, whose input changes every tick; `c` leaves, and `d` joins on
    /// a head of 60. The served log ends at 60, and a word carries what no survivor
    /// acknowledged: so the relay keeps each seat's records from the lowest head a joiner
    /// still needs on, and puts them in the word (`net.relay`). The word here is as the relay
    /// makes it: final through 61, the records of 56..61 in it. Without them `d` stepped 61
    /// without `c`'s record, and the ticks after it were another world (the relay's newcomer
    /// test, 1 of 300 runs at load: parted at 65, the same records on all but `c`'s at 63).
    #[test]
    fn a_late_joiner_steps_the_ticks_above_its_head_on_the_records_the_leaver_s_word_carries() {
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let (scout, walker, cara) = (ids[0], ids[1], ids[2]);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![scout])).unwrap();
        a.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        let c_record = |tick: u64| EntityInput {
            entity: cara,
            input: Input {
                forward: 0.5 + (tick % 7) as f64 / 10.0,
                right: (tick % 5) as f64 / 10.0,
                yaw_deg: 180.0,
                ..Input::default()
            },
            look_follows: false,
        };
        for tick in 1..=61_u64 {
            let mut packet = word(tick, tick + 2, tick, 1, vec![], None, 3);
            packet.inputs = vec![TickInputs {
                tick,
                records: vec![c_record(tick)],
            }];
            a.rollback_deliver(2, packet);
            let packet = word(tick, tick + 2, tick, 1, vec![], None, 3);
            a.rollback_deliver(1, packet);
            step_one(&mut a);
        }
        assert_eq!(a.rollback().unwrap().confirmed_tick(), Some(61));
        // `c`'s packets say final through the tick they carry (`word(tick, tick, ..)`): until
        // 2026-12-29 they said final through tick + 2 and carried tick's record only, so the
        // records of the two ticks after came later than the packet vouched there were none
        // (no sender does that), and the newcomer, taking news since the final tick, dropped
        // them. `c` leaves; its word, as the relay makes it: final through 62 (the let-go falls
        // on 63), and the records of its last ticks, the ones every survivor acknowledged too.
        let mut last = word(61, 61, 61, 1, vec![], None, 3);
        last.inputs = (56..=61)
            .map(|tick| TickInputs {
                tick,
                records: vec![c_record(tick)],
            })
            .collect();
        a.rollback_peer_left_with(2, Some(last.clone())).unwrap();
        // `d` joins on a head of 60: the welcome's word, then the served log.
        let mut d = Session::new(world.clone());
        d.run("sim.start", &Value::Null).unwrap();
        d.open_rollback(settings, Some(vec![scout])).unwrap();
        d.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        d.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        d.rollback_peer_epoch(2, 1).unwrap();
        d.rollback_peer_left_with(2, Some(last)).unwrap();
        let head = ConfirmedHash {
            tick: 60,
            hash: a.rollback().unwrap().hash_of_tick(60).unwrap_or(0),
        };
        let log: Vec<TickInputs> = a
            .rollback()
            .unwrap()
            .log_chunk(1, usize::MAX)
            .into_iter()
            .take_while(|kept| kept.tick <= head.tick)
            .collect();
        d.rollback_catch_up(log, head)
            .expect("the replay of the head");
        // Both step 61..66 on `b`'s records and the word's: one hash each.
        for tick in 61..=66_u64 {
            let packet = word(tick, tick + 2, tick, 1, vec![], None, 3);
            a.rollback_deliver(1, packet);
            let packet = word(tick, tick + 2, tick, 1, vec![], None, 3);
            d.rollback_deliver(1, packet);
            step_one(&mut a);
            step_one(&mut d);
            assert_eq!(
                a.rollback().unwrap().hash_of_tick(tick),
                d.rollback().unwrap().hash_of_tick(tick),
                "tick {tick}: a and d step the tick on other records"
            );
        }
    }

    /// Cara's record of `tick` as her peer says it: she changes her input every tick.
    fn cara_record(cara: EntityId, tick: u64) -> EntityInput {
        EntityInput {
            entity: cara,
            input: Input {
                forward: 0.5 + (tick % 7) as f64 / 10.0,
                right: (tick % 5) as f64 / 10.0,
                yaw_deg: 180.0,
                ..Input::default()
            },
            look_follows: false,
        }
    }

    /// A holder that waits a frame samples the tick its host aims at again, and its last
    /// packet carries that record above what it vouches for (tick 61, final 63, a record of
    /// 64, which it may sample again). The relay keeps that packet as the seat's newest, so
    /// its word has the packet's `frame`. Until 2026-12-29 a survivor that held the record
    /// read the word's let-go of 64 in `take_packet` as the sample it had already (`packet
    /// .frame > sampled_at` was false) and dropped it, and a survivor that had not taken the
    /// packet took it: the two stepped 64 on other records and never agreed again (the
    /// relay's whole test file under load, 1 of 60). Now what the link holds at or above the
    /// let-go goes before the word is taken, in every order the packet and the word come
    /// in; a tick stepped on the real record, or on the repeat of the one before, steps
    /// again; and a newcomer beside the empty seat stands with the survivors.
    #[test]
    fn the_let_go_of_a_word_stands_where_the_survivor_took_the_packet_and_stepped_the_tick() {
        let_go_case(true, true);
    }

    #[test]
    fn the_let_go_of_a_word_stands_where_the_survivor_took_the_packet_and_did_not_step_the_tick() {
        let_go_case(true, false);
    }

    #[test]
    fn the_let_go_of_a_word_stands_where_no_survivor_took_the_packet_and_stepped_the_tick() {
        let_go_case(false, true);
    }

    #[test]
    fn the_let_go_of_a_word_stands_where_no_survivor_took_the_packet_and_did_not_step_the_tick() {
        let_go_case(false, false);
    }

    /// The tests *the let-go of a word stands ...*, each in one of the four orders: whether
    /// `b` took the leaver's last packet (the record of 64) before the word came, and whether
    /// the survivors stepped 64 before it did. `a` never takes that packet. `d` is the
    /// newcomer, welcomed beside the empty seat.
    fn let_go_case(packet_taken: bool, stepped_64: bool) {
        let case = format!(
            "the packet {} and 64 {}",
            if packet_taken {
                "taken by b"
            } else {
                "taken by nobody"
            },
            if stepped_64 { "stepped" } else { "not stepped" }
        );
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let (scout, walker, cara) = (ids[0], ids[1], ids[2]);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![scout])).unwrap();
        a.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        let mut b = Session::new(world.clone());
        b.run("sim.start", &Value::Null).unwrap();
        b.join_rollback(settings, 1, Some(vec![walker])).unwrap();
        b.rollback_peer_joined(0, Some(vec![scout])).unwrap();
        b.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        // `c`'s packet as a stepping sender makes it at `tick`: it sampled the tick three
        // ahead (the delay), vouches through it and carries its record.
        let c_packet = |tick: u64| {
            word(
                tick,
                tick + 3,
                tick,
                1,
                vec![TickInputs {
                    tick: tick + 3,
                    records: vec![cara_record(cara, tick + 3)],
                }],
                None,
                3,
            )
        };
        // What `a` and `b` say of themselves: where they stand, nothing of any record.
        let idle = |tick: u64| word(tick, tick + 3, tick, 1, vec![], None, 3);
        for tick in 0..=60_u64 {
            a.rollback_deliver(2, c_packet(tick));
            b.rollback_deliver(2, c_packet(tick));
            b.rollback_deliver(0, idle(tick));
            a.rollback_deliver(1, idle(tick));
            step_one(&mut a);
            step_one(&mut b);
        }
        assert_eq!(a.rollback().unwrap().tick(), 61, "{case}");
        assert_eq!(b.rollback().unwrap().tick(), 61, "{case}");
        // `c` waits the frame at 61: its packet vouches through 63 and carries the record
        // of 64 it sampled, which it may sample again. The relay keeps it as the seat's
        // newest; its word is that packet's head with the seat's records.
        let last = word(
            61,
            63,
            61,
            1,
            vec![TickInputs {
                tick: 64,
                records: vec![cara_record(cara, 64)],
            }],
            None,
            3,
        );
        if packet_taken {
            b.rollback_deliver(2, last.clone());
            if !stepped_64 {
                // Read by the frame that waits, as a host at the window does: 64 is not stepped.
                read_one(&mut b);
            }
        }
        if stepped_64 {
            for tick in 61..=63_u64 {
                b.rollback_deliver(0, idle(tick));
                a.rollback_deliver(1, idle(tick));
                step_one(&mut a);
                step_one(&mut b);
            }
            assert_eq!(a.rollback().unwrap().tick(), 64, "{case}");
            assert_eq!(b.rollback().unwrap().tick(), 64, "{case}");
        }
        let mut last_word = last;
        last_word.inputs = (47..=64)
            .map(|tick| TickInputs {
                tick,
                records: vec![cara_record(cara, tick)],
            })
            .collect();
        let head = a
            .rollback()
            .unwrap()
            .confirmed()
            .expect("a confirmed a tick");
        let log: Vec<TickInputs> = a
            .rollback()
            .unwrap()
            .log_chunk(1, usize::MAX)
            .into_iter()
            .take_while(|kept| kept.tick <= head.tick)
            .collect();
        a.rollback_peer_left_with(2, Some(last_word.clone()))
            .unwrap();
        b.rollback_peer_left_with(2, Some(last_word.clone()))
            .unwrap();
        // The newcomer `d`: welcomed beside the empty seat, it takes the word and replays
        // `a`'s log to `a`'s head.
        let mut d = Session::new(world.clone());
        d.run("sim.start", &Value::Null).unwrap();
        d.open_rollback(settings, Some(vec![scout])).unwrap();
        d.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        d.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        d.rollback_peer_epoch(2, 1).unwrap();
        d.rollback_peer_left_with(2, Some(last_word.clone()))
            .unwrap();
        let head = ConfirmedHash {
            tick: head.tick,
            hash: a.rollback().unwrap().hash_of_tick(head.tick).unwrap_or(0),
        };
        d.rollback_catch_up(log, head)
            .expect("the replay of the head");
        // One record of 64 on the three: the released one.
        for (who, session) in [("a", &a), ("b", &b), ("d", &d)] {
            let held = session.rollback().unwrap().links[2]
                .changes
                .get(&64)
                .cloned();
            assert_eq!(
                held,
                Some(vec![cara_record(cara, 64).released()]),
                "{case}: {who} holds another record of 64"
            );
        }
        // On to 69, each on the other's word that it goes on; the newcomer on `b`'s.
        for _ in 0..20 {
            if a.rollback().unwrap().tick() < 69 {
                let tick = a.rollback().unwrap().tick();
                a.rollback_deliver(1, idle(tick));
                step_one(&mut a);
            }
            if b.rollback().unwrap().tick() < 69 {
                let tick = b.rollback().unwrap().tick();
                b.rollback_deliver(0, idle(tick));
                step_one(&mut b);
            }
            if d.rollback().unwrap().tick() < 69 {
                let tick = d.rollback().unwrap().tick();
                d.rollback_deliver(1, idle(tick));
                step_one(&mut d);
            }
        }
        for tick in 61..=69_u64 {
            let hash = a.rollback().unwrap().hash_of_tick(tick);
            assert!(hash.is_some(), "{case}: a's hash of {tick} is gone");
            assert_eq!(
                hash,
                b.rollback().unwrap().hash_of_tick(tick),
                "{case}: tick {tick}, a and b parted"
            );
            assert_eq!(
                hash,
                d.rollback().unwrap().hash_of_tick(tick),
                "{case}: tick {tick}, a and the newcomer parted"
            );
        }
    }

    /// A packet is cut by bytes for the receiver that acknowledged least, and vouches for
    /// less than the seat said to another in the same frame (final 60 to `a`, which holds
    /// nothing of 61 on; final 63 to `b`, which holds 61..=63). Until 2026-12-29 the relay's
    /// word took the final tick of one packet of the newest frame, and a word that said 60
    /// let `a` go at 61 while `b` dropped the let-go (the drop of the record of 64: the
    /// word's frame was the packet's) and went on on the real records: the two parted. Now
    /// a word lets go on every survivor on one tick, whatever final tick it says. Below
    /// what `b` holds, `b` steps 61.. again on the released record, and the word's lie is
    /// counted as a broken one; the highest final tick (what the relay says now) lets both
    /// go at 64, on the real records through 63.
    #[test]
    fn a_word_lets_go_on_every_survivor_on_one_tick_whatever_final_tick_it_says() {
        let cara = characters(&three_characters())[2];
        // The word as the relay made it: the cut packet's final tick.
        let (mut a, mut b, _) = cut_packet_case(60);
        for who in ["a", "b"] {
            let session = if who == "a" { &a } else { &b };
            let held = session.rollback().unwrap().links[2]
                .changes
                .get(&61)
                .cloned();
            assert_eq!(
                held,
                Some(vec![cara_record(cara, 61).released()]),
                "a word of final 60: {who} holds another record of 61"
            );
        }
        assert_eq!(
            b.rollback().unwrap().stats.broken_word,
            1,
            "a word of final 60 below what b holds is a broken word, said"
        );
        assert_eq!(a.rollback().unwrap().stats.broken_word, 0);
        one_hash_on(&mut a, &mut b, "a word of final 60");
        // The word as the relay makes it now: the highest final tick the seat said.
        let (mut a, mut b, _) = cut_packet_case(63);
        for who in ["a", "b"] {
            let session = if who == "a" { &a } else { &b };
            let held = session.rollback().unwrap().links[2]
                .changes
                .get(&64)
                .cloned();
            assert_eq!(
                held,
                Some(vec![cara_record(cara, 64).released()]),
                "a word of final 63: {who} holds another record of 64"
            );
        }
        assert_eq!(a.rollback().unwrap().stats.broken_word, 0);
        assert_eq!(b.rollback().unwrap().stats.broken_word, 0);
        one_hash_on(&mut a, &mut b, "a word of final 63");
    }

    /// The two survivors of [`a_word_lets_go_on_every_survivor_on_one_tick_whatever_final_tick_it_says`]
    /// after the word: `c`'s packets of tick 0..=57 as a stepping sender makes them, to both;
    /// those of 58 and 59 to neither; and its packet of tick 60 to `b` whole (final 63, the
    /// records of 61..=63) and to `a` cut (final 60, nothing new): two packets of one frame.
    /// Both stand on 60.
    /// `c` leaves, and the relay's word says `word_final`, with the seat's records through 63.
    fn cut_packet_case(word_final: u64) -> (Session, Session, EntityId) {
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let (scout, walker, cara) = (ids[0], ids[1], ids[2]);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![scout])).unwrap();
        a.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        let mut b = Session::new(world.clone());
        b.run("sim.start", &Value::Null).unwrap();
        b.join_rollback(settings, 1, Some(vec![walker])).unwrap();
        b.rollback_peer_joined(0, Some(vec![scout])).unwrap();
        b.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        let c_packet = |tick: u64, final_tick: u64| {
            word(
                tick,
                final_tick,
                tick,
                1,
                vec![TickInputs {
                    tick: tick + 3,
                    records: vec![cara_record(cara, tick + 3)],
                }],
                None,
                3,
            )
        };
        let idle = |tick: u64| word(tick, tick + 3, tick, 1, vec![], None, 3);
        for tick in 0..=57_u64 {
            a.rollback_deliver(2, c_packet(tick, tick + 3));
            b.rollback_deliver(2, c_packet(tick, tick + 3));
            b.rollback_deliver(0, idle(tick));
            a.rollback_deliver(1, idle(tick));
            step_one(&mut a);
            step_one(&mut b);
        }
        for tick in 58..=59_u64 {
            // `c`'s packets of 58 and 59 reach neither.
            b.rollback_deliver(0, idle(tick));
            a.rollback_deliver(1, idle(tick));
            step_one(&mut a);
            step_one(&mut b);
        }
        // Of one frame, the packet to `b` whole (final 63, the records of 61..=63) and the
        // packet to `a` cut (final 60, nothing new); read by the frame that waits.
        let whole = word(
            60,
            63,
            60,
            1,
            (61..=63)
                .map(|tick| TickInputs {
                    tick,
                    records: vec![cara_record(cara, tick)],
                })
                .collect(),
            None,
            3,
        );
        let cut = word(60, 60, 60, 1, Vec::new(), None, 3);
        a.rollback_deliver(2, cut);
        b.rollback_deliver(2, whole);
        read_one(&mut a);
        read_one(&mut b);
        assert_eq!(a.rollback().unwrap().tick(), 60);
        assert_eq!(b.rollback().unwrap().tick(), 60);
        assert_eq!(a.rollback().unwrap().final_tick(2), 60);
        assert_eq!(b.rollback().unwrap().final_tick(2), 63);
        let last_word = word(
            60,
            word_final,
            60,
            1,
            (47..=63)
                .map(|tick| TickInputs {
                    tick,
                    records: vec![cara_record(cara, tick)],
                })
                .collect(),
            None,
            3,
        );
        a.rollback_peer_left_with(2, Some(last_word.clone()))
            .unwrap();
        b.rollback_peer_left_with(2, Some(last_word)).unwrap();
        (a, b, cara)
    }

    /// Steps `a` and `b` on to 69, each on the other's word that it goes on, and compares
    /// the hash of every tick from 61 on.
    fn one_hash_on(a: &mut Session, b: &mut Session, case: &str) {
        let idle = |tick: u64| word(tick, tick + 3, tick, 1, vec![], None, 3);
        for _ in 0..20 {
            if a.rollback().unwrap().tick() < 69 {
                let tick = a.rollback().unwrap().tick();
                a.rollback_deliver(1, idle(tick));
                step_one(a);
            }
            if b.rollback().unwrap().tick() < 69 {
                let tick = b.rollback().unwrap().tick();
                b.rollback_deliver(0, idle(tick));
                step_one(b);
            }
        }
        for tick in 61..=69_u64 {
            let hash = a.rollback().unwrap().hash_of_tick(tick);
            assert!(hash.is_some(), "{case}: a's hash of {tick} is gone");
            assert_eq!(
                hash,
                b.rollback().unwrap().hash_of_tick(tick),
                "{case}: tick {tick}, a and b parted"
            );
        }
    }

    /// One frame of `session` that steps nothing and reads the inbox (`sim.step {ticks: 0}`),
    /// as a host that waits does.
    fn read_one(session: &mut Session) {
        session.run("sim.step", &json!({"ticks": 0})).unwrap();
        let _ = session.rollback_take_outbox();
    }

    /// The catch-up cap: never more than the barrier leaves room for (review 18).
    #[test]
    fn the_catch_up_cap_is_the_lesser_of_what_is_due_and_the_barrier_s_room() {
        assert_eq!(
            catch_up_within(29, 8, 30, 3),
            3,
            "the frame steps 31, room to 37: all three"
        );
        assert_eq!(
            catch_up_within(29, 8, 36, 3),
            0,
            "the frame steps 37, the barrier: nothing more"
        );
        assert_eq!(catch_up_within(29, 8, 37, 3), 0, "on the barrier: nothing");
        assert_eq!(
            catch_up_within(u64::MAX, 8, 100, 3),
            3,
            "nothing waited for: all three"
        );
        assert_eq!(catch_up_within(29, 8, 30, 0), 0, "nothing due");
    }

    /// How long the replay of a long session takes (review 27): the joiner's one blocking
    /// call over every confirmed tick, for 3600 and 36000 ticks, with three walkers on a
    /// terrain that change their input every tick. A measurement, not a test: run it in a
    /// release build and write the two figures in the report.
    #[test]
    #[ignore = "a measurement: run it in a release build"]
    fn the_replay_of_a_long_session_takes_the_time_it_takes() {
        for ticks in [3600_u64, 36_000] {
            let settings = RollbackSettings {
                peers: 3,
                input_delay_ticks: 2,
                ..RollbackSettings::default()
            };
            let mut world = World::new("replay-timing", 9);
            world.terrain = Some(gamecraft_world::Terrain {
                size_m: 128.0,
                cell_m: 2.0,
                source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
                ..Default::default()
            });
            for (name, x) in [("ana", 60.0), ("ben", 66.0), ("cyd", 72.0)] {
                world
                    .add_entity(EntityDraft {
                        name: name.into(),
                        position: [x, 0.0, 60.0],
                        components: vec![Component::Character(Character::default())],
                        ..EntityDraft::default()
                    })
                    .unwrap();
            }
            world.validate().unwrap();
            let ids: Vec<EntityId> = world.entities().map(|e| e.id).collect();
            let mut reference = Session::new(world.clone());
            reference.run("sim.start", &Value::Null).unwrap();
            let mut log: Vec<TickInputs> = Vec::new();
            let mut tick = 0;
            while tick < ticks {
                for (at, id) in ids.iter().enumerate() {
                    let _ = reference.run(
                        "sim.input",
                        &json!({"entity": id, "forward": 1, "right": (tick % 3) as f64 + at as f64 * 0.1, "yaw_deg": at * 90}),
                    );
                }
                reference.run("sim.step", &json!({"ticks": 1})).unwrap();
                tick += 1;
                let records = ids
                    .iter()
                    .filter_map(|id| {
                        reference.live().and_then(|sim| {
                            sim.input(*id).map(|input| EntityInput {
                                entity: *id,
                                input: input.clone(),
                                look_follows: false,
                            })
                        })
                    })
                    .collect();
                log.push(TickInputs { tick, records });
            }
            let head = ConfirmedHash {
                tick,
                hash: reference.live().map_or(0, |sim| sim.state_hash()),
            };
            let mut joiner = Session::new(world.clone());
            joiner.run("sim.start", &Value::Null).unwrap();
            joiner
                .join_rollback(settings, 2, Some(vec![ids[2]]))
                .unwrap();
            let began = std::time::Instant::now();
            joiner
                .rollback_catch_up(log, head)
                .expect("the snapshot replays to its hash");
            eprintln!("replay of {ticks} ticks took {:?}", began.elapsed());
        }
    }

    /// A newcomer told of a leaving while its records are served (its links are no seat's
    /// yet): the word is kept, not refused, and taken once the replay ended, so that nothing
    /// waits for the empty seat and the seat's character lets go on the same tick as on the
    /// survivors. Until 2026-12-29 the word was refused and the error swallowed, and the
    /// newcomer stood at its head for ever. A word for a seat that never joined after a first
    /// tick stays an error.
    #[test]
    fn a_newcomer_keeps_the_word_of_a_seat_that_leaves_while_its_records_are_served() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three(settings, false);
        for _ in 1..=30 {
            frame_three(&mut t, false);
        }
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        // `b`'s word, as a relay makes it of its newest packet.
        let newest = t.a.rollback().unwrap().json()["links"][1]["final_tick"]
            .as_u64()
            .unwrap_or(0);
        let word = word(30, newest.max(30), newest.max(30), 1, Vec::new(), None, 2);
        let mut c = Session::new(three_characters());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        c.rollback_peer_joined(0, None).unwrap();
        c.rollback_peer_joined(1, None).unwrap();
        // Before any tick is stepped: kept, and the seat is left from now on.
        c.rollback_peer_left_with(1, Some(word.clone()))
            .expect("a word for a seat not joined yet is kept while no tick is stepped");
        assert!(
            c.rollback().unwrap().waiting_for(1).is_empty(),
            "nothing waits for seat 1"
        );
        c.rollback_catch_up(log.clone(), head)
            .expect("the snapshot replays to its hash");
        assert_eq!(c.rollback().unwrap().tick(), head.tick);
        let link = c.rollback().unwrap().json()["links"][1].clone();
        assert_eq!(link["left"], Value::Bool(true), "{link}");
        // Nothing waits for the seat that left (the seat that stayed may be waited for until
        // its first packet says where it stands: that is a newcomer's normal state).
        assert!(
            !c.rollback()
                .unwrap()
                .waiting_for(head.tick + 1)
                .contains(&1),
            "nothing waits for the seat that left: {:?}",
            c.rollback().unwrap().waiting_for(head.tick + 1)
        );
        // After a first tick a word for a seat that never joined is an error, said.
        let mut other = Session::new(three_characters());
        other.run("sim.start", &Value::Null).unwrap();
        other
            .join_rollback(settings, 2, Some(vec![t.cara]))
            .unwrap();
        other.rollback_catch_up(log.clone(), head).unwrap();
        assert!(other.rollback().unwrap().tick() > 0);
        let refused = other.rollback_peer_left_with(1, Some(word));
        assert!(
            refused.is_err(),
            "a word after a first tick is an error: {refused:?}"
        );
    }

    /// A kept word the session refuses once the replay ended is counted and named, never a
    /// stop of the join: the joiner stands on its head with the others' hash, the seat is
    /// left, and nothing waits for it (review 34).
    #[test]
    fn a_kept_word_the_session_refuses_is_counted_and_named_and_the_join_stands() {
        let settings = RollbackSettings {
            peers: 3,
            input_delay_ticks: 2,
            ..RollbackSettings::default()
        };
        let mut t = three(settings, false);
        for _ in 1..=30 {
            frame_three(&mut t, false);
        }
        let head =
            t.a.rollback()
                .unwrap()
                .confirmed()
                .expect("a confirmed tick");
        let log = t.a.rollback().unwrap().log_since(0);
        // A word that acknowledges more than the joiner ever gave: refused as any packet
        // that does is.
        let bad = word(30, 30, 900, 1, Vec::new(), None, 2);
        let mut c = Session::new(three_characters());
        c.run("sim.start", &Value::Null).unwrap();
        c.join_rollback(settings, 2, Some(vec![t.cara])).unwrap();
        c.rollback_peer_joined(0, None).unwrap();
        // The word is kept for a seat the replay will not make a joined one (a seat whose
        // records the log holds none of): once the replay ended the word is refused.
        let seats_in_log: Vec<usize> = log
            .iter()
            .flat_map(|kept| kept.records.iter())
            .filter_map(|record| c.rollback().and_then(|r| r.peer_of(record.entity)))
            .collect();
        let stranger = (0..3)
            .find(|seat| *seat != 2 && !seats_in_log.contains(seat))
            .expect("a seat the log holds no records of");
        c.rollback_peer_left_with(stranger, Some(bad)).unwrap();
        c.rollback_catch_up(log, head)
            .expect("the snapshot replays to its hash");
        assert_eq!(c.rollback().unwrap().tick(), head.tick);
        assert_eq!(c.live().unwrap().state_hash(), head.hash);
        let state = c.rollback().unwrap().json();
        assert_eq!(state["refused_kept_words"], 1, "{state}");
        assert!(
            state["kept_word_error"]
                .as_str()
                .is_some_and(|why| why.contains(&format!("seat {stranger}"))),
            "{state}"
        );
        assert!(
            c.rollback()
                .unwrap()
                .warning()
                .is_some_and(|why| why.contains("The join stands")),
            "{:?}",
            c.rollback().unwrap().warning()
        );
        assert!(
            !c.rollback()
                .unwrap()
                .waiting_for(head.tick + 1)
                .contains(&stranger),
            "nothing waits for the seat whose word was refused"
        );
    }

    /// A peer confirms no tick it does not stand on. On tick 61, told by its only other seat
    /// that the seat's input is final through 300 and that it stood on 300, the peer confirms
    /// 61 and not one tick more (review 28: `confirmed <= own tick`, whatever the others say).
    #[test]
    fn a_peer_confirms_no_tick_it_does_not_stand_on() {
        let mut p = peers(unpaced(2));
        for tick in 1..=61_u64 {
            let at = p.a.rollback().unwrap().tick() + 1;
            p.a.rollback_deliver(1, word(at, at, at.saturating_sub(1), 1, vec![], None, 2));
            step_one(&mut p.a);
            let _ = tick;
        }
        assert_eq!(p.a.rollback().unwrap().tick(), 61);
        p.a.rollback_deliver(1, word(300, 300, 61, 1, vec![], None, 2));
        p.a.run("sim.step", &json!({"ticks": 0})).unwrap();
        let rollback = p.a.rollback().unwrap();
        assert_eq!(rollback.final_tick(1), 300);
        assert_eq!(rollback.tick(), 61);
        assert_eq!(
            rollback.confirmed_tick(),
            Some(61),
            "a peer confirms at most the tick it stands on"
        );
    }

    /// The cap through its caller: a peer on tick 36 whose only other seat is final through 29
    /// gets no catch-up, for the frame's own tick steps 37, the barrier (review 22).
    #[test]
    fn a_peer_on_the_barrier_gets_no_catch_up() {
        let mut p = peers(unpaced(2));
        for _ in 1..=36 {
            let at = p.a.rollback().unwrap().tick() + 1;
            p.a.rollback_deliver(
                1,
                word(at, at.min(29), at.saturating_sub(1), 1, vec![], None, 2),
            );
            step_one(&mut p.a);
        }
        assert_eq!(p.a.rollback().unwrap().tick(), 36);
        assert_eq!(p.a.rollback().unwrap().final_tick(1), 29);
        assert!(
            p.a.rollback().unwrap().waiting_for(37).is_empty(),
            "on the barrier itself"
        );
        assert_eq!(p.a.rollback().unwrap().catch_up_ticks(), 0);
    }

    /// The holders a peer counts fold, whatever a relay says of a seat: an epoch near the
    /// top of the range adds nothing it can overflow on (never panic, on any build).
    #[test]
    fn the_holders_a_peer_counts_do_not_overflow() {
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![ids[0]])).unwrap();
        a.rollback_peer_joined(1, Some(vec![ids[1]])).unwrap();
        a.rollback_peer_joined(2, Some(vec![ids[2]])).unwrap();
        a.rollback_at_epoch(u64::MAX);
        a.rollback_peer_epoch(1, u64::MAX - 1).unwrap();
        a.rollback_peer_epoch(2, u64::MAX - 2).unwrap();
        assert_eq!(a.rollback().unwrap().holders(), u64::MAX);
        assert_eq!(a.rollback().unwrap().json()["holders"], u64::MAX);
    }

    /// One peer, `a`, and the packets of its peers made by hand: a told hash is a word
    /// about a tick under the holders of seats the teller counted
    /// ([`PeerPacket::holders`]). A seat that is left is skipped when ticks are called final,
    /// so `b`, which did not hear of the seat's giving again, confirms and tells ticks above
    /// the head the seat was given on; `a`, which heard of it, withdrew its own hashes of
    /// them ([`Rollback::known_through`]). `b`'s word of such a tick, told under the former
    /// holder, counts for nothing once `a` counts the new one: not kept, not compared
    /// (`stale_told` says it), and `a` goes on to confirm the tick on the new holder's records
    /// without being told parted. The same hash told under the new holders is a word, and a
    /// wrong one is a parting still. Until 2026-12-29 the word was compared, and a peer was
    /// told parted while both held one world (`out/captures/run-238`).
    #[test]
    fn a_hash_told_before_the_teller_heard_of_the_return_counts_for_nothing_once_it_did() {
        let world = three_characters();
        let settings = again_settings();
        let ids = characters(&world);
        let (scout, walker, cara) = (ids[0], ids[1], ids[2]);
        let mut a = Session::new(world.clone());
        a.run("sim.start", &Value::Null).unwrap();
        a.open_rollback(settings, Some(vec![scout])).unwrap();
        a.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        // Sixty ticks, every peer's record final for every tick: `a` confirms through 60 and
        // tells it.
        for tick in 1..=60_u64 {
            for peer in [1, 2] {
                let packet = word(tick, tick + 2, tick, 1, vec![], None, a_holders(&a));
                a.rollback_deliver(peer, packet);
            }
            step_one(&mut a);
        }
        assert_eq!(a.rollback().unwrap().confirmed_tick(), Some(60));
        // Seat 2 leaves, is given again on head 40, and `a` hears of it: its confirmed ticks
        // above the head are withdrawn, with the hashes it held of them.
        a.rollback_peer_left(2).unwrap();
        a.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        a.rollback_peer_epoch(2, 2).unwrap();
        a.rollback_known_through(2, 40).unwrap();
        assert!(a.rollback().unwrap().confirmed_tick().unwrap_or(0) <= 40);
        let now_holders = a_holders(&a);
        // `b`'s packet, sent before it heard of the giving again: it stepped to 61 and
        // confirms 55, with a hash that is not `a`'s, told under the former holders.
        let old_holders = now_holders - 1;
        let wrong = ConfirmedHash {
            tick: 55,
            hash: 0xabcd_1234_5678_9abc,
        };
        assert_ne!(Some(wrong.hash), a.rollback().unwrap().hash_of_tick(55));
        a.rollback_deliver(1, word(61, 63, 61, 1, vec![], Some(wrong), old_holders));
        // The new holder speaks: its records are final through 61, and `a` confirms to 55
        // and past it on them.
        for tick in 61..=66_u64 {
            let packet = word(tick, tick, tick, 2, vec![], None, now_holders);
            a.rollback_deliver(2, packet);
            let final_tick = tick + 2;
            let packet = word(tick, final_tick, tick, 1, vec![], None, now_holders);
            a.rollback_deliver(1, packet);
            step_one(&mut a);
        }
        assert!(
            a.rollback()
                .unwrap()
                .confirmed_tick()
                .is_some_and(|kept| kept > 55),
            "a confirmed {:?}, not past the told tick",
            a.rollback().unwrap().confirmed_tick()
        );
        assert!(
            a.rollback().unwrap().desync().is_none(),
            "a was told parted: {:?}",
            a.rollback().unwrap().desync()
        );
        assert_eq!(
            a.rollback().unwrap().stats().stale_told,
            1,
            "the word told under the former holder counts for nothing, and is said so"
        );

        // The mirror: the same wrong hash told under the holders `a` counts is a word, and
        // a wrong one: a parting.
        let mut b = Session::new(world.clone());
        b.run("sim.start", &Value::Null).unwrap();
        b.open_rollback(settings, Some(vec![scout])).unwrap();
        b.rollback_peer_joined(1, Some(vec![walker])).unwrap();
        b.rollback_peer_joined(2, Some(vec![cara])).unwrap();
        for tick in 1..=60_u64 {
            for peer in [1, 2] {
                let packet = word(tick, tick + 2, tick, 1, vec![], None, a_holders(&b));
                b.rollback_deliver(peer, packet);
            }
            step_one(&mut b);
        }
        let wrong = ConfirmedHash {
            tick: 55,
            hash: 0xabcd_1234_5678_9abc,
        };
        b.rollback_deliver(1, word(61, 63, 61, 1, vec![], Some(wrong), a_holders(&b)));
        for tick in 61..=63_u64 {
            b.rollback_deliver(
                2,
                word(tick, tick + 2, tick, 1, vec![], None, a_holders(&b)),
            );
            step_one(&mut b);
        }
        assert!(
            b.rollback().unwrap().desync().is_some(),
            "the same wrong hash under the same holders is a parting still"
        );
    }

    /// A peer's packet as a test makes it: stepped to `tick`, inputs final through
    /// `final_tick`, of the seat's `epoch`th holder, acknowledging `ack`, carrying `inputs`,
    /// telling `confirmed` under `holders`.
    #[allow(clippy::too_many_arguments)]
    fn word(
        tick: u64,
        final_tick: u64,
        ack: u64,
        epoch: u64,
        inputs: Vec<TickInputs>,
        confirmed: Option<ConfirmedHash>,
        holders: u64,
    ) -> PeerPacket {
        PeerPacket {
            tick,
            epoch,
            final_tick,
            frame: tick,
            clock: tick,
            seen: None,
            held: false,
            paced: false,
            waited: 0,
            ack,
            inputs,
            confirmed,
            holders,
        }
    }

    /// The holders `session` counts: its epoch and its links', as a packet of it says.
    fn a_holders(session: &Session) -> u64 {
        session.rollback().map_or(0, |rollback| rollback.holders())
    }

    /// One tick of `session` as its host steps it: the frame ends, what was said is compared.
    fn step_one(session: &mut Session) {
        session.run("sim.step", &json!({"ticks": 1})).unwrap();
        let _ = session.rollback_take_outbox();
    }
}
