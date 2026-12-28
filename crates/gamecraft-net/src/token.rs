//! The tokens that bring a player back to a seat they held: at a relay (`relay.rs`) and in a
//! server's sessions (`session.rs`). A token proves nothing unless nobody can guess it: who
//! holds one must not be able to compute another, nor the state of the source. So a token is
//! a draw from real entropy, one draw a token, with nothing derivable from another token.
//!
//! Until 2026-12-28 both drew their tokens from the engine's seeded `Rng` (seed 1, and no
//! host set another): the first seat's token was the same number on every relay in the world,
//! and as the generator runs backwards, who held one token could compute everybody else's.
//!
//! The engine's core stays deterministic (AGENTS.md rule 3): the source of tokens is given by
//! the host, and neither a state hash nor a replay depends on a token (`tests/relay.rs`,
//! `two_runs_with_other_tokens_end_on_the_same_hashes`). A host that gives none gets the real
//! one; the seeded one is for tests only and is named so that nobody takes it for a host's.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::{Arc, Mutex};

/// Draws the next token: never 0 (0 says a hello holds none).
pub type TokenSource = Box<dyn FnMut() -> u64 + Send>;

/// A source of tokens as a relay and a server hold it: shared, so a clone of either draws
/// from the same source (a server is cloned by its hosts every tick, `networking.md`).
#[derive(Clone)]
pub struct Tokens(Arc<Mutex<TokenSource>>);

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Tokens(..)")
    }
}

impl Tokens {
    /// The system's randomness ([`system_tokens`]).
    pub fn system() -> Tokens {
        Tokens::from(system_tokens())
    }

    /// The engine's seeded generator ([`seeded_tokens_for_tests`]): for tests only.
    pub fn seeded_for_tests(seed: u64) -> Tokens {
        Tokens::from(seeded_tokens_for_tests(seed))
    }

    /// From a source a host gives.
    pub fn from(source: TokenSource) -> Tokens {
        Tokens(Arc::new(Mutex::new(source)))
    }

    /// The next token: a `u64` that is never 0. A source that cannot be locked (its thread
    /// panicked while drawing) gives the engine's generator's next number, which is still
    /// never 0: a token is drawn, whatever happens.
    pub fn draw(&mut self) -> u64 {
        self.0
            .lock()
            .map(|mut source| source())
            .unwrap_or_else(|poisoned| {
                let mut source = poisoned.into_inner();
                source()
            })
            | 1
    }
}

/// A token from the system's randomness: `RandomState`'s hasher is keyed with the system's
/// own randomness when it is made, gives 64 bits out and cannot be run backwards from one
/// output; each draw hashes a counter with that key, so one token tells nothing of another
/// (`std::collections::HashMap` relies on the same against a hostile key: the keys come from
/// the system, on Linux `getrandom`). Without a new dependency, which is why not `getrandom`.
pub fn system_tokens() -> TokenSource {
    let keys = RandomState::new();
    let mut counter: u64 = 0;
    Box::new(move || {
        counter = counter.wrapping_add(1);
        let mut hasher = keys.build_hasher();
        hasher.write_u64(counter);
        hasher.finish() | 1
    })
}

/// The tokens of the engine's seeded generator, from `seed`: for tests only, who need the same
/// tokens twice; a host that wants tokens nobody can guess gives [`system_tokens`], which a
/// host that gives none gets. Not for a host: the generator runs backwards.
pub fn seeded_tokens_for_tests(seed: u64) -> TokenSource {
    let mut rng = gamecraft_math::Rng::new(seed);
    Box::new(move || rng.next_u64() | 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two sources of the system give other tokens, and the second does not follow from the
    /// first by the engine's generator.
    #[test]
    fn two_sources_give_other_tokens_none_of_them_zero() {
        let mut one = system_tokens();
        let mut two = system_tokens();
        let first = one();
        let mut different = 0;
        for _ in 0..64 {
            let drawn = two();
            assert_ne!(drawn, 0);
            assert_ne!(drawn, first, "the same token from another source");
            if drawn != first {
                different += 1;
            }
        }
        assert_eq!(different, 64);
        let mut next = one();
        for _ in 0..64 {
            let drawn = next;
            assert_ne!(drawn, 0);
            next = one();
            assert_ne!(drawn, next, "a token twice from one source");
        }
    }

    /// Two holders draw tokens that do not follow from each other by the engine's generator:
    /// the hole of 2026-12-28, shown by the seeded source, which is what a relay and a server
    /// gave until then (seed 1): there the second token is the generator's next number after
    /// the first, and two relays of the world drew the same first token.
    #[test]
    fn two_holders_tokens_follow_from_each_other_only_by_the_seeded_source() {
        let mut relay_one = seeded_tokens_for_tests(1);
        let mut relay_two = seeded_tokens_for_tests(1);
        let mut rng = gamecraft_math::Rng::new(1);
        let (first, second) = (relay_one(), relay_one());
        assert_eq!(
            first,
            rng.next_u64() | 1,
            "the seeded first token, as every relay gave it"
        );
        assert_eq!(
            second,
            rng.next_u64() | 1,
            "the second follows from the first"
        );
        assert_eq!(relay_two(), first, "and every relay's first was the same");
        // The system's: two relays, two seats, nothing alike, nothing the generator says.
        let mut relay_one = system_tokens();
        let mut relay_two = system_tokens();
        let (first, second) = (relay_one(), relay_one());
        let other = relay_two();
        assert_ne!(first, second);
        assert_ne!(first, other);
        assert_ne!(second, other);
        let mut rng = gamecraft_math::Rng::new(1);
        let mut follows = false;
        for _ in 0..1_000 {
            if rng.next_u64() | 1 == second {
                follows = true;
            }
        }
        assert!(
            !follows,
            "the second token is one of the generator's first thousand"
        );
    }

    /// The seeded source is the engine's generator, for tests: the same seed gives the same
    /// tokens, and another token is what the generator's next number is.
    #[test]
    fn the_seeded_source_is_the_engine_s_generator() {
        let mut one = seeded_tokens_for_tests(7);
        let mut two = seeded_tokens_for_tests(7);
        let mut rng = gamecraft_math::Rng::new(7);
        for _ in 0..8 {
            let expected = rng.next_u64() | 1;
            assert_eq!(one(), expected);
            assert_eq!(two(), expected);
        }
    }
}
