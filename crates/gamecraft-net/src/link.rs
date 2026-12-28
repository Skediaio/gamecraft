//! What a packet travels over, and a link in one process whose faults are data.
//!
//! A [`Link`] carries datagrams one way: a frame goes in, and a frame may come out, later,
//! twice, after one that was sent after it, or never. The protocol above is built for exactly
//! that, so the same packets run on every transport (`docs/design/networking.md`,
//! *Transport*). Time is not read from a clock: it is the tick the caller hands in.
//!
//! The [`Loopback`] is the link of the tests: a queue whose latency, jitter, loss and
//! duplication are a [`Profile`], drawn from a seeded generator, so a run is the same run
//! every time.

use gamecraft_math::Rng;

use crate::{MAX_PACKET_BYTES, NetError};

/// The most frames a loopback holds; one more is an error rather than memory without end.
pub const MAX_QUEUED_FRAMES: usize = 65_536;

/// Out of how many frames [`Profile::loss_per_mille`] and its like count.
const PER_MILLE: u64 = 1000;

/// One direction of a connection: datagrams that may be lost, repeated or overtaken.
pub trait Link {
    /// Hands a frame to the link at tick `now`.
    fn send(&mut self, now: u64, frame: Vec<u8>) -> Result<(), NetError>;

    /// A frame that has arrived by tick `now`, `None` when none has.
    fn receive(&mut self, now: u64) -> Option<Vec<u8>>;
}

/// Two one-way links as one [`Link`]: frames go out over `to` and come in from `from`. A
/// socket is one link both ways; two loopbacks (one each way, as the tests pair them) are one
/// behind this.
pub struct Duplex {
    to: Box<dyn Link>,
    from: Box<dyn Link>,
}

impl Duplex {
    /// A link that sends over `to` and receives from `from`.
    pub fn new(to: Box<dyn Link>, from: Box<dyn Link>) -> Duplex {
        Duplex { to, from }
    }
}

impl Link for Duplex {
    fn send(&mut self, now: u64, frame: Vec<u8>) -> Result<(), NetError> {
        self.to.send(now, frame)
    }

    fn receive(&mut self, now: u64) -> Option<Vec<u8>> {
        self.from.receive(now)
    }
}

/// What a loopback does to the frames it carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    /// Every frame takes at least this many ticks.
    pub latency_ticks: u32,
    /// And up to this many more, drawn per frame; frames overtake one another within it.
    pub jitter_ticks: u32,
    /// Of a thousand frames, this many are lost. Above 1000 is 1000.
    pub loss_per_mille: u32,
    /// Of a thousand frames that are not lost, this many arrive twice. Above 1000 is 1000.
    pub duplicate_per_mille: u32,
}

/// What a link counted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkStats {
    /// Frames handed to the link.
    pub sent: u64,
    /// Their bytes.
    pub bytes_sent: u64,
    /// Frames the link lost.
    pub lost: u64,
    /// Frames the link repeated.
    pub duplicated: u64,
    /// Frames handed out.
    pub delivered: u64,
}

/// What a socket counted: the packets and the bytes both ways. The loopback counts in
/// [`LinkStats`]; a socket's link counts here, and `net.profile` and `net.state` show it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Packets handed to the socket.
    pub packets_sent: u64,
    /// Their bytes, a packet's and not its frame's.
    pub bytes_sent: u64,
    /// Packets the socket handed out.
    pub packets_received: u64,
    /// Their bytes.
    pub bytes_received: u64,
}

impl Counters {
    /// A packet of `len` bytes was sent.
    pub fn sent(&mut self, len: usize) {
        self.packets_sent = self.packets_sent.saturating_add(1);
        self.bytes_sent = self.bytes_sent.saturating_add(len as u64);
    }

    /// A packet of `len` bytes arrived.
    pub fn received(&mut self, len: usize) {
        self.packets_received = self.packets_received.saturating_add(1);
        self.bytes_received = self.bytes_received.saturating_add(len as u64);
    }

    /// Adds what `other` counted, for a server's sockets together.
    pub fn add(&mut self, other: &Counters) {
        self.packets_sent = self.packets_sent.saturating_add(other.packets_sent);
        self.bytes_sent = self.bytes_sent.saturating_add(other.bytes_sent);
        self.packets_received = self.packets_received.saturating_add(other.packets_received);
        self.bytes_received = self.bytes_received.saturating_add(other.bytes_received);
    }

    /// As `net.profile` lists them.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "packets_sent": self.packets_sent,
            "bytes_sent": self.bytes_sent,
            "packets_received": self.packets_received,
            "bytes_received": self.bytes_received,
        })
    }
}

/// A frame on its way.
#[derive(Clone, Debug)]
struct Queued {
    due: u64,
    order: u64,
    frame: Vec<u8>,
}

/// A link in one process: a queue with a [`Profile`], a seed and no clock.
#[derive(Clone, Debug)]
pub struct Loopback {
    profile: Profile,
    rng: Rng,
    queue: Vec<Queued>,
    order: u64,
    stats: LinkStats,
}

impl Loopback {
    /// A link with this profile whose draws follow from `seed`.
    pub fn new(profile: Profile, seed: u64) -> Loopback {
        Loopback {
            profile,
            rng: Rng::new(seed),
            queue: Vec::new(),
            order: 0,
            stats: LinkStats::default(),
        }
    }

    /// The profile.
    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// Replaces the profile for the frames sent from now on.
    pub fn set_profile(&mut self, profile: Profile) {
        self.profile = profile;
    }

    /// What was counted.
    pub fn stats(&self) -> &LinkStats {
        &self.stats
    }

    /// How many frames are on their way.
    pub fn in_flight(&self) -> usize {
        self.queue.len()
    }

    /// Drops the frames on their way: they reach nobody. A relay uses it when a seat is
    /// given again to its holder: the frames on their way to the seat were for the one before,
    /// and are not the new holder's.
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    fn enqueue(&mut self, now: u64, frame: Vec<u8>) -> Result<(), NetError> {
        if self.queue.len() >= MAX_QUEUED_FRAMES {
            return Err(NetError::TooLarge {
                what: "the frames a loopback link holds",
                size: self.queue.len().saturating_add(1),
                max: MAX_QUEUED_FRAMES,
            });
        }
        let jitter = self
            .rng
            .below(u64::from(self.profile.jitter_ticks).saturating_add(1));
        let due = now
            .saturating_add(u64::from(self.profile.latency_ticks))
            .saturating_add(jitter);
        self.queue.push(Queued {
            due,
            order: self.order,
            frame,
        });
        self.order = self.order.saturating_add(1);
        Ok(())
    }
}

impl Link for Loopback {
    fn send(&mut self, now: u64, frame: Vec<u8>) -> Result<(), NetError> {
        if frame.len() > MAX_PACKET_BYTES {
            return Err(NetError::TooLarge {
                what: "a frame, in bytes,",
                size: frame.len(),
                max: MAX_PACKET_BYTES,
            });
        }
        self.stats.sent = self.stats.sent.saturating_add(1);
        self.stats.bytes_sent = self.stats.bytes_sent.saturating_add(frame.len() as u64);
        if self.rng.below(PER_MILLE) < u64::from(self.profile.loss_per_mille) {
            self.stats.lost = self.stats.lost.saturating_add(1);
            return Ok(());
        }
        if self.rng.below(PER_MILLE) < u64::from(self.profile.duplicate_per_mille) {
            self.stats.duplicated = self.stats.duplicated.saturating_add(1);
            self.enqueue(now, frame.clone())?;
        }
        self.enqueue(now, frame)
    }

    fn receive(&mut self, now: u64) -> Option<Vec<u8>> {
        let index = self
            .queue
            .iter()
            .enumerate()
            .filter(|(_, queued)| queued.due <= now)
            .min_by_key(|(_, queued)| (queued.due, queued.order))
            .map(|(index, _)| index)?;
        self.stats.delivered = self.stats.delivered.saturating_add(1);
        Some(self.queue.swap_remove(index).frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(link: &mut Loopback, now: u64) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        while let Some(frame) = link.receive(now) {
            out.push(frame);
        }
        out
    }

    #[test]
    fn a_frame_arrives_after_the_latency_and_not_before() {
        let mut link = Loopback::new(
            Profile {
                latency_ticks: 5,
                ..Profile::default()
            },
            1,
        );
        link.send(10, vec![1]).unwrap();
        link.send(10, vec![2]).unwrap();
        assert!(drain(&mut link, 14).is_empty());
        assert_eq!(drain(&mut link, 15), vec![vec![1], vec![2]]);
        assert!(drain(&mut link, 99).is_empty());
    }

    #[test]
    fn the_same_seed_is_the_same_run() {
        let profile = Profile {
            latency_ticks: 2,
            jitter_ticks: 6,
            loss_per_mille: 200,
            duplicate_per_mille: 100,
        };
        let run = |seed: u64| {
            let mut link = Loopback::new(profile, seed);
            let mut got = Vec::new();
            for tick in 0..250u64 {
                link.send(tick, vec![tick as u8]).unwrap();
                got.push(drain(&mut link, tick));
            }
            (got, link.stats().clone())
        };
        let (first, stats) = run(42);
        assert_eq!(run(42).0, first);
        assert_ne!(run(43).0, first);
        // About a fifth is lost and about a tenth of the rest repeated.
        assert!((25..=80).contains(&stats.lost), "{stats:?}");
        assert!((5..=45).contains(&stats.duplicated), "{stats:?}");
        // Jitter lets a later frame overtake an earlier one.
        let order: Vec<u8> = first.iter().flatten().map(|frame| frame[0]).collect();
        assert!(order.windows(2).any(|pair| pair[0] > pair[1]));
    }

    #[test]
    fn everything_is_lost_at_a_thousand_per_mille() {
        let mut link = Loopback::new(
            Profile {
                loss_per_mille: 5000,
                ..Profile::default()
            },
            3,
        );
        for tick in 0..50 {
            link.send(tick, vec![0]).unwrap();
        }
        assert!(drain(&mut link, 1000).is_empty());
        assert_eq!(link.stats().lost, 50);
    }

    #[test]
    fn a_frame_over_the_cap_and_a_full_queue_are_errors() {
        let mut link = Loopback::new(Profile::default(), 1);
        assert!(matches!(
            link.send(0, vec![0; MAX_PACKET_BYTES + 1]),
            Err(NetError::TooLarge { .. })
        ));
        for _ in 0..MAX_QUEUED_FRAMES {
            link.send(0, Vec::new()).unwrap();
        }
        assert!(matches!(
            link.send(0, Vec::new()),
            Err(NetError::TooLarge { .. })
        ));
        assert_eq!(link.in_flight(), MAX_QUEUED_FRAMES);
    }
}
