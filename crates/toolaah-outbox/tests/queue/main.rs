//! U1.46 M21 `queue` tests: `Queue` over `MemStore` with a `FakeClock` and fixed jitter (AT-FR-11-a).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); helper signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_11;
mod complete_kinds;
mod errors;
mod lapse;
mod port;

use std::sync::Arc;
use std::time::Duration;

use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::queue::{Jitter, MemStore, OutboxStore, Queue};
use toolaah_ports::{Error, ErrorCode, MockTx, Tx};

/// Fake clock start: 2026-11-27T00:00:00Z.
pub const T0: UtcTime = UtcTime::from_unix_micros(1_795_737_600_000_000);

/// Jitter source that always returns the same fraction of `max`: 0 or 100 %.
pub struct FixedJitter {
    pub full: bool,
}

impl Jitter for FixedJitter {
    fn sample(&self, max: Duration) -> Duration {
        if self.full { max } else { Duration::ZERO }
    }
}

pub fn clock() -> FakeClock {
    FakeClock::new(T0)
}

pub fn at(after: Duration) -> UtcTime {
    T0.checked_add(after).unwrap()
}

pub fn mem(clock: &FakeClock) -> Arc<MemStore> {
    Arc::new(MemStore::new(Arc::new(clock.clone())))
}

pub fn queue(store: Arc<dyn OutboxStore>, clock: &FakeClock) -> Queue {
    Queue::new(
        store,
        Arc::new(clock.clone()),
        Arc::new(FixedJitter { full: false }),
    )
}

/// A `MockTx` whose commit succeeds, wrapped by `store` so staged rows publish on commit.
pub fn tx(store: &MemStore) -> Box<dyn Tx> {
    let mut inner = MockTx::new();
    inner.expect_commit().returning(|| Ok(()));
    store.begin(Box::new(inner))
}

/// Asserts `err` is `code` and, when given, names `field` in `fields`.
pub fn assert_err(err: &Error, code: ErrorCode, field: Option<&str>) {
    assert_eq!(err.code, code, "{err:?}");
    if let Some(field) = field {
        assert!(
            err.fields.iter().any(|f| f.path == field),
            "expected field {field} in {err:?}"
        );
    }
}
