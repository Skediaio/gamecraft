//! How long a client waits for the server to answer, and what it says when it stops waiting
//! (`docs/design/networking.md`, *The handshake*).
//!
//! A client's hello was repeated until the server answered, and a client the server seated
//! then waited for the first state of the world as long as its host stepped it: a server that
//! is not there, or one that stalls after its welcome, held a window on its loading screen for
//! ever, with every key nobody's behind it (2026-12-27). So both waits have a limit
//! ([`Patience`]), counted in the ticks the client's host steps it
//! ([`crate::NetClient::send`]): this crate has no clock. At its limit the client ends
//! ([`crate::ClientState::TimedOut`]) with a sentence that names the address it joined, how
//! long it waited and what to try, for `net.state` and for the window's screen.
//!
//! A slow but living server is not cut off. While the first state is waited for, every packet
//! that comes starts that wait afresh: a part of the document that arrives is the server
//! saying it is there.

use crate::NetError;

/// The fewest and the most ticks a limit may be, as a server's `timeout_ticks`: ten hours at
/// sixty ticks a second.
pub const MAX_PATIENCE_TICKS: u64 = 2_160_000;

/// How long a client waits for the answer to its hello when nothing says otherwise: ten
/// seconds at sixty ticks a second, long enough for twenty repeats of the hello
/// ([`crate::session::HELLO_EVERY_TICKS`]).
pub const HELLO_PATIENCE_TICKS: u64 = 600;

/// How long a client waits for the first state of the world once it is seated, since the
/// last that came of the server: thirty seconds, the time a host takes to build a large world
/// on a slow machine.
pub const FIRST_STATE_PATIENCE_TICKS: u64 = 1_800;

/// The most bytes of the address a client was told it joins, as its sentences name it: an
/// address beyond it is cut, never refused, for it only goes into a sentence.
pub const MAX_ADDRESS_BYTES: usize = 256;

/// What a client was not told it joins: its sentences name the server so.
pub const NO_ADDRESS: &str = "the server";

/// How long a client waits for the server: two limits, in ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patience {
    /// How long the client waits for the answer to its hello (a welcome or a refusal), from
    /// its first step. 1 to [`MAX_PATIENCE_TICKS`]; default [`HELLO_PATIENCE_TICKS`].
    pub hello_ticks: u64,
    /// How long a client that is seated waits for the first state of the world (the server's
    /// clock), since the step after the last that came of the server. 1 to
    /// [`MAX_PATIENCE_TICKS`]; default [`FIRST_STATE_PATIENCE_TICKS`].
    pub first_state_ticks: u64,
}

impl Default for Patience {
    fn default() -> Patience {
        Patience {
            hello_ticks: HELLO_PATIENCE_TICKS,
            first_state_ticks: FIRST_STATE_PATIENCE_TICKS,
        }
    }
}

impl Patience {
    /// Whether both limits are within what they may be; the error names the field and the
    /// range.
    pub fn validate(&self) -> Result<(), NetError> {
        for (field, ticks) in [
            ("hello_ticks", self.hello_ticks),
            ("first_state_ticks", self.first_state_ticks),
        ] {
            if !(1..=MAX_PATIENCE_TICKS).contains(&ticks) {
                return Err(NetError::Config {
                    field,
                    detail: format!(
                        "{ticks}; it is a number of ticks from 1 to {MAX_PATIENCE_TICKS}"
                    ),
                });
            }
        }
        Ok(())
    }

    /// Why the client stopped waiting for the answer to its hello: it waited `waited_ticks`,
    /// and this is what to try.
    pub fn hello_timeout(&self, address: &str, waited_ticks: u64) -> String {
        let at = named(address);
        format!(
            "nobody answered the hello to {at} within {waited_ticks} ticks ({}): no server of \
             this engine and this game listens there, or its answer is lost on the way; check \
             the address and that a server serves there (net.host on a window that opened the \
             game, or `gamecraft-cli serve --net`), then join again (net.leave, then net.join)",
            seconds(waited_ticks)
        )
    }

    /// Why a seated client stopped waiting for the first state of the world.
    pub fn first_state_timeout(&self, address: &str, seat: u32, waited_ticks: u64) -> String {
        let at = named(address);
        format!(
            "the server at {at} gave this client seat {seat} but no state of the world came \
             within {waited_ticks} ticks ({}) after its last answer: the server stalls, or its \
             packets are lost on the way; leave and join again (net.leave, then net.join); if \
             it stays so, the server's own net.state says what became of the seat",
            seconds(waited_ticks)
        )
    }
}

/// The address as a sentence names it: at most [`MAX_ADDRESS_BYTES`] bytes, cut at a
/// character's edge; `the server` when none was given.
fn named(address: &str) -> &str {
    if address.is_empty() {
        return NO_ADDRESS;
    }
    let mut end = MAX_ADDRESS_BYTES.min(address.len());
    while end > 0 && !address.is_char_boundary(end) {
        end -= 1;
    }
    &address[..end]
}

/// The ticks as seconds at sixty a second, in words: `2 s`, `1.7 s`, `30 s`.
fn seconds(ticks: u64) -> String {
    // Tenths, rounded: no floating point for words.
    let tenths = ticks.saturating_mul(10).saturating_add(TICKS_PER_S / 2) / TICKS_PER_S;
    let whole = tenths / 10;
    match tenths % 10 {
        0 => format!("{whole} s"),
        rest => format!("{whole}.{rest} s"),
    }
}

/// The ticks of a second, as the simulation steps them.
const TICKS_PER_S: u64 = 60;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_are_whole_or_tenths_rounded() {
        assert_eq!(seconds(120), "2 s");
        assert_eq!(seconds(100), "1.7 s");
        assert_eq!(seconds(99), "1.7 s");
        assert_eq!(seconds(59), "1 s");
        assert_eq!(seconds(1), "0 s");
        assert_eq!(seconds(1_800), "30 s");
        assert_eq!(seconds(MAX_PATIENCE_TICKS), "36000 s");
        assert!(seconds(u64::MAX).ends_with(" s"), "never an overflow");
    }

    #[test]
    fn a_limit_outside_its_range_is_refused_naming_its_field() {
        assert!(Patience::default().validate().is_ok());
        assert_eq!(
            Patience::default().hello_ticks,
            crate::session::HELLO_EVERY_TICKS * 20
        );
        for (patience, field) in [
            (
                Patience {
                    hello_ticks: 0,
                    ..Patience::default()
                },
                "hello_ticks",
            ),
            (
                Patience {
                    first_state_ticks: MAX_PATIENCE_TICKS.saturating_add(1),
                    ..Patience::default()
                },
                "first_state_ticks",
            ),
        ] {
            match patience.validate() {
                Err(NetError::Config {
                    field: said,
                    detail,
                }) => {
                    assert_eq!(said, field);
                    assert!(detail.ends_with("from 1 to 2160000"), "{detail}");
                }
                other => panic!("not the error: {other:?}"),
            }
        }
        Patience {
            hello_ticks: 1,
            first_state_ticks: MAX_PATIENCE_TICKS,
        }
        .validate()
        .unwrap();
    }

    #[test]
    fn the_sentences_name_the_address_the_wait_and_what_to_try() {
        let patience = Patience::default();
        let hello = patience.hello_timeout("ws://127.0.0.1:9/", 600);
        for said in [
            "ws://127.0.0.1:9/",
            "600 ticks (10 s)",
            "net.leave, then net.join",
        ] {
            assert!(hello.contains(said), "{said} is not in: {hello}");
        }
        assert!(!hello.contains("seat"), "{hello}");
        let state = patience.first_state_timeout("ws://10.0.0.5:8080/", 3, 1_800);
        for said in [
            "ws://10.0.0.5:8080/",
            "seat 3",
            "no state",
            "1800 ticks (30 s)",
            "net.leave",
        ] {
            assert!(state.contains(said), "{said} is not in: {state}");
        }
        // Without an address, and with one beyond the cap: still a sentence, never a panic.
        assert!(patience.hello_timeout("", 1).contains(NO_ADDRESS));
        let long = "w".repeat(MAX_ADDRESS_BYTES * 2);
        let said = patience.hello_timeout(&long, 1);
        assert!(said.contains(&"w".repeat(MAX_ADDRESS_BYTES)), "{said}");
        let multi = "é".repeat(MAX_ADDRESS_BYTES);
        let said = patience.hello_timeout(&multi, 1);
        assert!(said.contains(&"é".repeat(MAX_ADDRESS_BYTES / 2)), "{said}");
        assert!(
            !said.contains(&"é".repeat(MAX_ADDRESS_BYTES / 2 + 1)),
            "{said}"
        );
    }
}
