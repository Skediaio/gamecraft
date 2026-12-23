//! Where a tick goes, stage by stage: marks in the step that a test can time.
//!
//! The simulation reads no clock (AGENTS.md rule 9), so it cannot say how long a stage of
//! its tick took. What it can say is where one stage ends and the next begins: [`mark`]
//! names the stage that just ended. Without the `profile` feature a mark is nothing at all;
//! with it, a mark calls the hook the test of this thread set with [`set_hook`], and the
//! test, which may read a clock, adds up the time between two marks under the name given.
//! A mark changes no state of the simulation and no result, with the feature or without.

#[cfg(feature = "profile")]
use std::cell::RefCell;

/// What a test hands to [`set_hook`]: called with the name of each stage as it ends.
#[cfg(feature = "profile")]
pub type Hook = Box<dyn FnMut(&'static str)>;

#[cfg(feature = "profile")]
thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

/// Sets, or with `None` takes away, the hook of this thread: it is called at every
/// [`mark`] with the name of the stage that ended there.
#[cfg(feature = "profile")]
pub fn set_hook(hook: Option<Hook>) {
    HOOK.with(|kept| {
        if let Ok(mut kept) = kept.try_borrow_mut() {
            *kept = hook;
        }
    });
}

/// The stage `stage` of the tick ends here. Nothing without the `profile` feature; with it,
/// the hook of this thread hears of it (a mark made from within the hook is dropped).
#[inline(always)]
pub fn mark(stage: &'static str) {
    #[cfg(feature = "profile")]
    HOOK.with(|kept| {
        if let Ok(mut kept) = kept.try_borrow_mut()
            && let Some(hook) = kept.as_mut()
        {
            hook(stage);
        }
    });
    #[cfg(not(feature = "profile"))]
    let _ = stage;
}
