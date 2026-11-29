//! A few futures in flight at a time ([`map`]): what is slow, such as the requests of a
//! page, is waited for side by side, up to a bound, with plain `std`: no thread, no executor
//! and no dependency. The browser's page fetches the tiles of a heightmap with it
//! ([`crate::heightmap`]): eight at a time where it fetched them one after another. The
//! outputs keep the order of the inputs, whatever order the answers come in.

use std::future::Future;
use std::pin::Pin;
use std::task::Poll;

/// Maps `inputs` through `f`, which makes a future of each, with at most `limit` futures in
/// flight at any time (started and not finished), and gives their outputs in the order of
/// `inputs`, whatever order they finished in. Every input is mapped, also when an earlier
/// output is an error: what an error ends is the caller's. A `limit` of 0 is taken as 1. A
/// future is polled when it starts and again each time the awaiting future is polled: one
/// that finishes wakes it, as any future does, and what it made room for starts then.
pub async fn map<T, F, Fut>(inputs: Vec<T>, limit: usize, mut f: F) -> Vec<Fut::Output>
where
    F: FnMut(T) -> Fut,
    Fut: Future,
{
    let limit = limit.max(1);
    let mut waiting = inputs.into_iter();
    let mut running: Vec<(usize, Pin<Box<Fut>>)> = Vec::new();
    let mut done: Vec<(usize, Fut::Output)> = Vec::new();
    let mut next = 0;
    let mut done = std::future::poll_fn(|cx| {
        // What runs is polled first, in the order it started: what finished makes room.
        for (index, mut future) in std::mem::take(&mut running) {
            match future.as_mut().poll(cx) {
                Poll::Ready(output) => done.push((index, output)),
                Poll::Pending => running.push((index, future)),
            }
        }
        // Then others start while there is room. One that is ready at once was never in
        // flight and takes no room.
        while running.len() < limit
            && let Some(input) = waiting.next()
        {
            let mut future = Box::pin(f(input));
            match future.as_mut().poll(cx) {
                Poll::Ready(output) => done.push((next, output)),
                Poll::Pending => running.push((next, future)),
            }
            next += 1;
        }
        if running.is_empty() {
            Poll::Ready(std::mem::take(&mut done))
        } else {
            Poll::Pending
        }
    })
    .await;
    // The order of the inputs, not the order the answers came in.
    done.sort_unstable_by_key(|&(index, _)| index);
    done.into_iter().map(|(_, output)| output).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limited::slow::{Log, Slow, answered, asked, at, most_in_flight};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// The first byte of each answer (255 for an error or nothing): the tile it was made for.
    fn firsts(outs: Vec<Result<Vec<u8>, String>>) -> Vec<u8> {
        outs.iter()
            .map(|answer| {
                answer
                    .as_ref()
                    .ok()
                    .and_then(|bytes| bytes.first().copied())
                    .unwrap_or(255)
            })
            .collect()
    }

    /// Maps the tiles `0..count` through `waits`, with `limit` in flight: their first bytes,
    /// and the log.
    fn mapped(count: usize, limit: usize, waits: impl Fn(usize) -> usize) -> (Vec<u8>, Log) {
        let log: Log = Rc::new(RefCell::new(Vec::new()));
        let outs = pollster::block_on(map((0..count).collect(), limit, |tile| {
            Slow::new(tile, waits(tile), Ok(vec![tile as u8]), log.clone())
        }));
        (firsts(outs), log)
    }

    #[test]
    fn the_outputs_keep_their_order_and_a_bound_holds_however_the_answers_arrive() {
        // Ten futures, none ready at once: the outputs are in the order of the inputs, never
        // more than three are in flight, and the answers do not come in that order (tile 2
        // answered first; the fourth tile started only then).
        let (outs, log) = mapped(10, 3, |n| 10 - n);
        assert_eq!(outs, (0..10).collect::<Vec<u8>>());
        assert_eq!(asked(&log), (0..10).collect::<Vec<_>>());
        assert_eq!(answered(&log).first(), Some(&2), "{:?}", log.borrow());
        assert_eq!(most_in_flight(&log), 3, "{:?}", log.borrow());
        let (fourth, first) = (at(&log, "ask 3"), at(&log, "answer 2"));
        assert!(
            matches!((fourth, first), (Some(a), Some(b)) if a > b),
            "{:?}",
            log.borrow()
        );
    }

    #[test]
    fn a_bound_of_zero_is_one_and_nothing_waits_for_nothing() {
        // One at a time: the next starts only when the one before answered.
        let (outs, log) = mapped(4, 0, |n| n % 2);
        assert_eq!(outs, (0..4).collect::<Vec<u8>>());
        assert_eq!(most_in_flight(&log), 1, "{:?}", log.borrow());
        assert_eq!(at(&log, "answer 0"), Some(1));
        assert_eq!(at(&log, "ask 1"), Some(2));
        // A bound above the count: all start at once, and all are awaited.
        let (outs, log) = mapped(4, 8, |_| 1);
        assert_eq!(outs, (0..4).collect::<Vec<u8>>());
        assert_eq!(most_in_flight(&log), 4, "{:?}", log.borrow());
        // No input: ready at once, with nothing.
        let log: Log = Rc::new(RefCell::new(Vec::new()));
        let outs = pollster::block_on(map(Vec::<usize>::new(), 8, |n| {
            Slow::new(n, 0, Ok(Vec::new()), log.clone())
        }));
        assert!(outs.is_empty());
        assert!(log.borrow().is_empty());
        // Futures ready at once are mapped in order, each answered before the next was asked.
        let outs = pollster::block_on(map(vec![3, 1, 2], 8, |n| {
            Slow::new(n, 0, Ok(vec![n as u8]), log.clone())
        }));
        assert_eq!(firsts(outs), [3, 1, 2]);
        assert_eq!(
            log.borrow().as_slice(),
            [
                "ask 3", "answer 3", "ask 1", "answer 1", "ask 2", "answer 2"
            ]
            .map(String::from)
        );
    }
}

#[cfg(test)]
pub(crate) mod slow {
    //! A slow fetch, for tests: it answers `waits` polls after it was asked for (its first
    //! poll), and notes both moments in a log it shares with the other fetches ("ask <tile>"
    //! and "answer <tile>"), so a test sees which were in flight at once and in what order
    //! the answers came.
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;
    use std::task::{Context, Poll};

    /// What the slow fetches of a test noted, in order.
    pub type Log = Rc<RefCell<Vec<String>>>;

    /// A fetch of tile `tile` that answers late: see the module.
    pub struct Slow {
        /// Which tile, row-major from 0: what the log names it by.
        pub tile: usize,
        /// How many more polls it takes to answer after it was asked for.
        pub waits: usize,
        /// Its answer.
        pub answer: Option<Result<Vec<u8>, String>>,
        /// The log it notes in.
        pub log: Log,
        started: bool,
    }

    impl Slow {
        /// The fetch of `tile` answering `waits` polls after it was asked for.
        pub fn new(tile: usize, waits: usize, answer: Result<Vec<u8>, String>, log: Log) -> Slow {
            Slow {
                tile,
                waits,
                answer: Some(answer),
                log,
                started: false,
            }
        }
    }

    impl Future for Slow {
        type Output = Result<Vec<u8>, String>;

        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            if !self.started {
                self.started = true;
                self.log.borrow_mut().push(format!("ask {}", self.tile));
            }
            if self.waits == 0 {
                self.log.borrow_mut().push(format!("answer {}", self.tile));
                Poll::Ready(self.answer.take().unwrap_or_else(|| {
                    Err("the fetch was polled again after it answered".to_string())
                }))
            } else {
                self.waits -= 1;
                // Still not there, but it keeps the awaiting future coming back.
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    /// The tiles of the lines that start with `word`, in the log's order.
    fn tiles_of(log: &Log, word: &str) -> Vec<usize> {
        log.borrow()
            .iter()
            .filter(|line| line.starts_with(word))
            .filter_map(|line| line.split_whitespace().nth(1).and_then(|t| t.parse().ok()))
            .collect()
    }

    /// The tiles asked for, in order.
    pub fn asked(log: &Log) -> Vec<usize> {
        tiles_of(log, "ask ")
    }

    /// The tiles answered, in the order the answers came.
    pub fn answered(log: &Log) -> Vec<usize> {
        tiles_of(log, "answer ")
    }

    /// The most fetches that were asked for and not answered at the same time.
    pub fn most_in_flight(log: &Log) -> usize {
        let (mut in_flight, mut most) = (0_usize, 0_usize);
        for line in log.borrow().iter() {
            if line.starts_with("ask ") {
                in_flight += 1;
                most = most.max(in_flight);
            } else {
                in_flight = in_flight.saturating_sub(1);
            }
        }
        most
    }

    /// Where `line` is in the log (0 is first).
    pub fn at(log: &Log, line: &str) -> Option<usize> {
        log.borrow().iter().position(|l| l == line)
    }
}
