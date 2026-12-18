//! The round trip of a link, measured with echo packets. Each side sends a request every
//! [`ECHO_EVERY_TICKS`], naming its own tick, and answers the other side's request as soon as
//! it arrives, naming the tick that request had. The ticks between a request and its answer
//! are the round trip (`rtt_ms` of `net.state` and `net.profile`). An answer is never answered:
//! each side asks on its own.
//!
//! The ticks are those of the clock of the side that asked. A server's is the tick it steps; a
//! client's is its estimate of that tick, so its count is the round trip in the server's
//! ticks, which is what its lead needs. `rtt_ms` is the count at
//! [`TICK_HZ`](gamecraft_sim::TICK_HZ) a second: wall time for as long as that clock steps
//! sixty ticks a second, as a server's does that is driven by the clock of its host.
//!
//! A side that steps several ticks between two of its frames (a window's client) cannot be at
//! a tick when the answer comes between its frames: its round trip is measured at the tick it
//! is at when it next sends ([`Echo::arrived_between_frames`], [`Echo::sending`]), so a frame's
//! time is never left out of it.
//!
//! An echo is a packet of the protocol like any other ([`crate::packet`]), so it crosses the
//! same socket in a browser as anywhere else, where a WebSocket's own ping frames cannot be
//! sent.

use serde_json::{Value, json};

use crate::PROTOCOL_VERSION;
use crate::packet::{TYPE_ECHO, packet_type};
use crate::wire::{Reader, Writer};

/// How often each side sends an echo request, ticks: twice a second at sixty.
pub const ECHO_EVERY_TICKS: u64 = 30;

/// The most ticks a round trip counts: an answer that comes later is not measured.
const MAX_RTT_TICKS: u64 = 600;

/// An echo packet: the tick `tick` the sender was at, and the tick of the request it answers,
/// if any.
pub fn encode(tick: u64, answer: Option<u64>) -> Vec<u8> {
    let answers = answer;
    let mut w = Writer::new();
    w.u8(PROTOCOL_VERSION);
    w.u8(TYPE_ECHO);
    w.var_u64(tick);
    w.var_u64(answers.map_or(0, |at| at.saturating_add(1)));
    w.into_bytes()
}

/// Whether `bytes` are an echo packet: the tick its sender was at, and the request it
/// answers, if any.
pub fn read(bytes: &[u8]) -> Option<(u64, Option<u64>)> {
    if packet_type(bytes) != Ok(TYPE_ECHO) {
        return None;
    }
    let mut r = Reader::new(bytes);
    let _ = r.u8("protocol version");
    let _ = r.u8("packet type");
    let tick = r.var_u64("echo tick").ok()?;
    let answered = r.var_u64("echo answer").ok()?;
    r.finish("echo").ok()?;
    Some((tick, answered.checked_sub(1)))
}

/// One side's echoes: the request in flight, the answer it owes, and the last round trip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Echo {
    /// The tick the last request was sent at: the next is due thirty later, whether or not
    /// the last came back.
    last: Option<u64>,
    /// The tick the request in flight named.
    sent_at: Option<u64>,
    /// The request that came and is not answered yet.
    owes: Option<u64>,
    /// The ticks the last round trip took.
    rtt_ticks: Option<u64>,
    /// The request an answer came for between two of this side's frames: measured at the
    /// tick it is at when it next sends.
    unmeasured: Option<u64>,
    /// How many requests were sent, how many came back, and how many were answered.
    sent: u64,
    measured: u64,
    answered: u64,
}

impl Echo {
    /// The packets to send at tick `now`: the answer owed, then a request, one every
    /// [`ECHO_EVERY_TICKS`], the one in flight having come back or not.
    pub fn outgoing(&mut self, now: u64) -> Vec<Vec<u8>> {
        self.sending(now);
        let mut out = Vec::new();
        out.extend(self.take_answer(now));
        out.extend(self.request(now));
        out
    }

    /// The answer owed to a request that came, once.
    pub fn take_answer(&mut self, now: u64) -> Option<Vec<u8>> {
        let owed = self.owes.take()?;
        self.answered = self.answered.saturating_add(1);
        Some(encode(now, Some(owed)))
    }

    /// A request, when one is due: one every [`ECHO_EVERY_TICKS`], whether or not the one
    /// before it came back.
    pub fn request(&mut self, now: u64) -> Option<Vec<u8>> {
        if self
            .last
            .is_some_and(|at| now.saturating_sub(at) < ECHO_EVERY_TICKS)
        {
            return None;
        }
        self.last = Some(now);
        self.sent_at = Some(now);
        self.sent = self.sent.saturating_add(1);
        Some(encode(now, None))
    }

    /// Forgets the request in flight: one sent before this side heard the clock it counts in
    /// named a tick of another clock, and its answer would be counted across the two. Its
    /// answer measures nothing, the next send asks again at once, and what was measured
    /// before stands.
    pub fn forget_request(&mut self) {
        self.last = None;
        self.sent_at = None;
        self.unmeasured = None;
    }

    /// The echo `bytes` arrived at tick `now`: whether it answers this side's request, which
    /// measures the round trip. A request that came is answered by the next
    /// [`Echo::take_answer`]; an answer to a request this side no longer waits for changes
    /// nothing, and an answer is never answered.
    pub fn arrived(&mut self, bytes: &[u8], now: u64) -> bool {
        self.came(bytes, now, false)
    }

    /// The echo `bytes` arrived for a side that steps several ticks between two of its
    /// frames (a window's client), when it is at `now`, the tick its last frame ended at: as
    /// [`Echo::arrived`], but an answer to its own request measures the round trip at the tick
    /// it is at when it next sends ([`Echo::sending`]), not at `now`. Measured at `now` alone,
    /// a frame's time would be left out of every round trip, and the window's lead with it;
    /// until that send, the last round trip measured stands.
    pub fn arrived_between_frames(&mut self, bytes: &[u8], now: u64) -> bool {
        self.came(bytes, now, true)
    }

    /// This side sends at tick `now`: the round trip of the answer that came between two of
    /// its frames is measured at it. A side that steps one tick between two sends needs none
    /// of this ([`Echo::arrived`] measures as the answer comes); one that steps several
    /// answers requests as they come ([`Echo::take_answer`]) and asks in its own course
    /// ([`Echo::request`]), and calls this at every send.
    pub fn sending(&mut self, now: u64) {
        self.measure(now);
    }

    fn came(&mut self, bytes: &[u8], now: u64, again: bool) -> bool {
        let Some((tick, answers)) = read(bytes) else {
            return false;
        };
        let Some(answers) = answers else {
            if let Some(owed) = self.owes {
                // A request older than the last one that came needs no second answer.
                self.owes = Some(owed.max(tick));
            } else {
                self.owes = Some(tick);
            }
            return false;
        };
        if self.sent_at != Some(answers) {
            return false;
        }
        self.sent_at = None;
        if again {
            // Not at `now`, the tick this side's last frame ended at: that leaves the time
            // since out. The last round trip measured stands until the next send.
            self.unmeasured = Some(answers);
        } else {
            self.measure_at(answers, now);
        }
        self.measured = self.measured.saturating_add(1);
        true
    }

    /// The round trip of the request sent at `answers`: `now` less it, at most
    /// [`MAX_RTT_TICKS`].
    fn measure_at(&mut self, answers: u64, now: u64) {
        self.rtt_ticks = Some(now.saturating_sub(answers).min(MAX_RTT_TICKS));
    }

    fn measure(&mut self, now: u64) {
        if let Some(answers) = self.unmeasured.take() {
            self.measure_at(answers, now);
        }
    }

    /// The ticks the last round trip took, once one was measured.
    pub fn rtt_ticks(&self) -> Option<u64> {
        self.rtt_ticks
    }

    /// The last round trip in milliseconds (its ticks at
    /// [`TICK_HZ`](gamecraft_sim::TICK_HZ) a second), once one was measured, else null.
    pub fn rtt_ms(&self) -> Value {
        self.rtt_ticks.map_or(Value::Null, |ticks| {
            json!(ticks.saturating_mul(1000) / u64::from(gamecraft_sim::TICK_HZ))
        })
    }

    /// How many requests were sent, how many came back, and how many of the other side's
    /// were answered.
    pub fn counts(&self) -> (u64, u64, u64) {
        (self.sent, self.measured, self.answered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sides over a link that takes six ticks each way.
    #[derive(Default)]
    struct Two {
        a: Echo,
        b: Echo,
        /// What is on its way: the tick it arrives, which side it is for, and the packet.
        flying: Vec<(u64, bool, Vec<u8>)>,
        packets: usize,
    }

    impl Two {
        /// Both sides send at tick `now`, and what arrives at `now` is taken.
        fn tick(&mut self, now: u64) {
            // What arrives is taken before anything is sent, so an answer goes out in the
            // tick its request came.
            let mut i = 0;
            while i < self.flying.len() {
                if self.flying[i].0 == now {
                    let (_, to_b, packet) = self.flying.swap_remove(i);
                    // Each side's request is in flight when the answer comes.
                    let is_answer = read(&packet).is_some_and(|(_, answer)| answer.is_some());
                    if to_b {
                        assert_eq!(self.b.arrived(&packet, now), is_answer);
                    } else {
                        assert_eq!(self.a.arrived(&packet, now), is_answer);
                    }
                } else {
                    i += 1;
                }
            }
            for packet in self.a.outgoing(now) {
                self.flying.push((now + 6, true, packet));
                self.packets += 1;
            }
            for packet in self.b.outgoing(now) {
                self.flying.push((now + 6, false, packet));
                self.packets += 1;
            }
        }
    }

    #[test]
    fn two_sides_measure_the_round_trip_of_their_link_with_four_packets_half_a_second() {
        let mut two = Two::default();
        for now in 0..=12 {
            two.tick(now);
        }
        // Asked at 0, answered at 6, the answer back at 12.
        assert_eq!(two.a.rtt_ticks(), Some(12));
        assert_eq!(two.b.rtt_ticks(), Some(12));
        assert_eq!(two.a.rtt_ms(), json!(200));
        assert_eq!(two.a.counts(), (1, 1, 1));
        // A request each, and an answer each.
        assert_eq!(two.packets, 4);
        for now in 13..=72 {
            two.tick(now);
        }
        // Asked at 0, 30 and 60; the last answer came back at 72.
        assert_eq!(two.a.counts(), (3, 3, 3));
        assert_eq!(two.b.counts(), (3, 3, 3));
        assert_eq!(two.packets, 12);
        assert_eq!(two.a.rtt_ticks(), Some(12));
    }

    /// A client that steps ten ticks between two frames measures those ten: the tick it is
    /// at when it next sends, not the one its last frame ended at.
    #[test]
    fn a_round_trip_between_frames_is_measured_at_the_next_tick_the_side_is_at() {
        let mut server = Echo::default();
        let mut client = Echo::default();
        let request = client.request(5).expect("a request at 5");
        assert!(
            !server.arrived(&request, 7),
            "a request measures nothing on the side that got it"
        );
        let answer = server.take_answer(7).expect("the server owes an answer");
        assert!(client.arrived_between_frames(&answer, 5));
        assert_eq!(
            client.rtt_ticks(),
            None,
            "not at the tick its frame ended at"
        );
        let outgoing = client.outgoing(15);
        assert!(outgoing.is_empty(), "no request is due at 15: {outgoing:?}");
        assert_eq!(client.rtt_ticks(), Some(10));
        assert_eq!(client.rtt_ms(), json!(166));
        // Measured once: the next send, with nothing new that came, keeps it.
        client.sending(25);
        assert_eq!(client.rtt_ticks(), Some(10));
    }

    /// The last round trip measured stands from the answer's arrival to the next send: it is
    /// not replaced by one a frame short in between. A window's lead is the round trip and
    /// two ticks, so a count that dipped at each answer would drop the lead with it, and
    /// stamp the window's inputs too late until the next count.
    #[test]
    fn the_last_round_trip_stands_from_an_answer_to_the_next_send() {
        let mut a = Echo::default();
        let mut b = Echo::default();
        // `a` sends at 0, 20, 40, ...; the link takes seven ticks each way.
        let ask = |a: &mut Echo, b: &mut Echo, at: u64| {
            let request = a.request(at).expect("a request is due");
            assert!(!b.arrived(&request, at + 7));
            let answer = b.take_answer(at + 7).expect("the answer");
            a.arrived_between_frames(&answer, at);
        };
        ask(&mut a, &mut b, 0);
        assert_eq!(a.rtt_ticks(), None);
        a.sending(20);
        // Asked at 0, back at 14, read at the frame of 20: twenty.
        assert_eq!(a.rtt_ticks(), Some(20));
        ask(&mut a, &mut b, 40);
        // The answer to the request of 40 is back at 54, between the frames of 40 and 60.
        assert_eq!(
            a.rtt_ticks(),
            Some(20),
            "at its arrival: the last one stands"
        );
        a.sending(60);
        assert_eq!(a.rtt_ticks(), Some(20));
    }

    #[test]
    fn an_answer_to_a_request_nobody_waits_for_measures_nothing() {
        let mut a = Echo::default();
        let out = a.outgoing(0);
        assert_eq!(out.len(), 1);
        assert_eq!(read(&out[0]), Some((0, None)));
        assert!(a.outgoing(5).is_empty());
        assert_eq!(a.counts(), (1, 0, 0));
        // A request from the other side at its tick 3: owed an answer with the next packet.
        assert!(!a.arrived(&encode(3, None), 7));
        assert_eq!(a.rtt_ticks(), None);
        let out = a.outgoing(8);
        assert_eq!(out.len(), 1);
        assert_eq!(read(&out[0]), Some((8, Some(3))));
        assert_eq!(a.counts(), (1, 0, 1));
        // The answer to a's own request of tick 0: twelve ticks.
        assert!(a.arrived(&encode(9, Some(0)), 12));
        assert_eq!(a.rtt_ticks(), Some(12));
        assert_eq!(a.rtt_ms(), json!(200));
        assert_eq!(a.counts(), (1, 1, 1));
        // The same answer again, and one to a request this side never made: nothing.
        assert!(!a.arrived(&encode(9, Some(0)), 40));
        assert!(!a.arrived(&encode(9, Some(77)), 40));
        assert_eq!(a.rtt_ticks(), Some(12));
        assert_eq!(a.counts(), (1, 1, 1));
        // Not this side's packet at all.
        assert!(!a.arrived(&[PROTOCOL_VERSION, TYPE_ECHO, 1, 0, 9], 41));
        // A round trip too long to be one is capped.
        let out = a.outgoing(41);
        assert_eq!(out.len(), 1);
        assert_eq!(read(&out[0]), Some((41, None)));
        assert!(a.arrived(&encode(99, Some(41)), 99_999));
        assert_eq!(a.rtt_ticks(), Some(MAX_RTT_TICKS));
    }

    /// A request sent before the server's clock was heard named a tick of another clock: it
    /// is forgotten, its answer measures nothing, and the next send asks again at once.
    #[test]
    fn a_forgotten_request_is_asked_again_and_its_answer_measures_nothing() {
        let mut client = Echo::default();
        let request = client.request(400).expect("a request is due");
        assert_eq!(read(&request), Some((400, None)));
        client.forget_request();
        let again = client
            .request(11)
            .expect("the next send asks again, in the server's ticks");
        assert_eq!(read(&again), Some((11, None)));
        let answer = encode(414, Some(400));
        assert!(
            !client.arrived(&answer, 25),
            "an answer to the forgotten request measures nothing"
        );
        assert_eq!(client.rtt_ticks(), None);
        assert_eq!(client.counts(), (2, 0, 0));
        // The request that was asked again is measured as any other.
        assert!(client.arrived(&encode(25, Some(11)), 25));
        assert_eq!(client.rtt_ticks(), Some(14));
    }

    #[test]
    fn only_an_echo_packet_is_an_echo() {
        for bytes in [
            Vec::new(),
            vec![PROTOCOL_VERSION],
            vec![PROTOCOL_VERSION, TYPE_ECHO],
            vec![PROTOCOL_VERSION, TYPE_ECHO, 3],
            // Another version, another type, and a tick followed by more.
            vec![PROTOCOL_VERSION + 1, TYPE_ECHO, 3, 0],
            vec![PROTOCOL_VERSION, TYPE_ECHO + 1, 3, 0],
            vec![PROTOCOL_VERSION, TYPE_ECHO, 3, 0, 0],
        ] {
            assert_eq!(read(&bytes), None, "{bytes:?}");
        }
        assert_eq!(read(&encode(u64::MAX, None)), Some((u64::MAX, None)));
        assert_eq!(
            read(&encode(5, Some(u64::MAX - 1))),
            Some((5, Some(u64::MAX - 1)))
        );
        // The answer is one more than the tick, as a varint: none is 0.
        assert_eq!(encode(5, Some(0)), vec![PROTOCOL_VERSION, TYPE_ECHO, 5, 1]);
        assert_eq!(encode(5, None), vec![PROTOCOL_VERSION, TYPE_ECHO, 5, 0]);
    }
}
