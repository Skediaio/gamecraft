//! How far the reading of a project is, for a window that shows it
//! (`docs/design/hud.md`, *The window opens first*): the thread that reads names a counter
//! ([`count_into`]), and the parts of the reading say what there is to do ([`expect`]) and
//! each thing done ([`step`]): a file parsed, a model measured. Nothing without a counter,
//! and nothing of it reaches a result.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// How much is done of how much, read from any thread.
#[derive(Debug, Default)]
pub struct Steps {
    done: AtomicU64,
    total: AtomicU64,
}

impl Steps {
    /// How much is done, and of how much; never more than that.
    pub fn progress(&self) -> (u64, u64) {
        let total = self.total.load(Ordering::Relaxed);
        (self.done.load(Ordering::Relaxed).min(total), total)
    }
}

thread_local! {
    static COUNTER: RefCell<Option<Arc<Steps>>> = const { RefCell::new(None) };
}

/// Counts what this thread reads into `steps` from now on; `None` counts nothing.
pub fn count_into(steps: Option<Arc<Steps>>) {
    COUNTER.set(steps);
}

/// There are `n` things more to do.
pub fn expect(n: u64) {
    add(n, |steps| &steps.total);
}

/// One thing more is done.
pub fn step() {
    add(1, |steps| &steps.done);
}

fn add(n: u64, to: fn(&Steps) -> &AtomicU64) {
    COUNTER.with_borrow(|counter| {
        if let Some(steps) = counter {
            to(steps).fetch_add(n, Ordering::Relaxed);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_counts_only_while_it_is_told_to_and_never_past_the_whole() {
        let steps = Arc::new(Steps::default());
        step();
        count_into(Some(Arc::clone(&steps)));
        expect(2);
        assert_eq!(steps.progress(), (0, 2));
        std::thread::spawn(step).join().unwrap();
        assert_eq!(steps.progress(), (0, 2), "another thread counts for itself");
        for _ in 0..3 {
            step();
        }
        assert_eq!(steps.progress(), (2, 2));
        count_into(None);
        expect(5);
        assert_eq!(steps.progress(), (2, 2));
    }
}
