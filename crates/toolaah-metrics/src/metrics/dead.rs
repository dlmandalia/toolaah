//! CR-168 (D-648): the count of outbox rows that became `DEAD`, `outbox_dead_total`. It is an
//! in-process monotonic counter: it starts at 0 on each start and never goes down (a requeue does
//! not lower it). The M21 `Queue` records each row it reports `DEAD` on [`DEAD_ROWS`].

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

/// Outbox rows made `DEAD` so far.
#[derive(Debug, Default)]
pub struct DeadRows(AtomicU64);

impl DeadRows {
    /// A counter at 0.
    pub const fn new() -> DeadRows {
        DeadRows(AtomicU64::new(0))
    }

    /// Adds 1; the new total.
    pub fn record(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed).saturating_add(1)
    }

    /// The total so far.
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

/// The process-wide counter `Queue::new` reports to.
pub static DEAD_ROWS: LazyLock<Arc<DeadRows>> = LazyLock::new(|| Arc::new(DeadRows::new()));
