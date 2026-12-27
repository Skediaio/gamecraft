//! Results handed out in the order they were asked for, whichever arrived first: the native
//! window's reader (`asset_reader`) and the page's late files ([`crate::late`]) both give the
//! view what came this way, so what is drawn never depends on which finished first.

use std::collections::BTreeMap;

/// Hands out what arrives in the order it was asked for, whatever order it arrives in.
#[derive(Debug)]
pub struct InOrder<T> {
    /// The number the next ask gets.
    issued: u64,
    /// The number of the next result to hand out.
    next: u64,
    /// What arrived before something asked earlier did.
    waiting: BTreeMap<u64, T>,
}

impl<T> Default for InOrder<T> {
    fn default() -> Self {
        Self {
            issued: 0,
            next: 0,
            waiting: BTreeMap::new(),
        }
    }
}

impl<T> InOrder<T> {
    /// The number of a new ask: its place in the order.
    pub fn ask(&mut self) -> u64 {
        let number = self.issued;
        self.issued = self.issued.saturating_add(1);
        number
    }

    /// How many asks were made so far.
    pub fn issued(&self) -> u64 {
        self.issued
    }

    /// The result of ask `number` arrived. One that was never asked, or that arrived before,
    /// is dropped.
    pub fn arrive(&mut self, number: u64, result: T) {
        if number >= self.next && number < self.issued {
            self.waiting.entry(number).or_insert(result);
        }
    }

    /// What can be handed out now: the results of the asks up to the first that has not
    /// arrived, in the order asked.
    pub fn ready(&mut self) -> Vec<T> {
        let mut out = Vec::new();
        while let Some(result) = self.waiting.remove(&self.next) {
            out.push(result);
            self.next = self.next.saturating_add(1);
        }
        out
    }

    /// How many asks have not been handed out yet.
    pub fn outstanding(&self) -> u64 {
        self.issued.saturating_sub(self.next)
    }
}
