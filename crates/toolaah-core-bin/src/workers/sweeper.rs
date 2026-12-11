//! ORDER: 20
//! Worker `sweeper`: runs M03 `Idem::sweep()` every 10 s (04-lld/02-w2-core-bin §2 `sweeper`, §4
//! "sweeper tick"; 04-lld/00-claim-state timeout order 9).
//!
//! - **Trigger.** `Clock::sleep_until` the next 10 s boundary, with skip semantics: a late tick does
//!   not cause catch-up ticks.
//! - **DB class.** outbox+sweep, `lock_timeout 1 s`, inside M03's `sweep`.
//! - **Concurrency.** 1.
//! - **Contract.** One `sweep()` per tick. Re-running expired claims and writing the FAILED note when
//!   attempts >= 3 are M03's rules; none is re-implemented here. A `sweep` error is a failed tick:
//!   it is logged and the next tick runs.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Duration;

use tokio::task::JoinHandle;
use toolaah_clock::Mono;

use super::outbox::supervise;
use crate::state::{AppState, Shutdown};

/// Sweep period (04-lld/02-w2-core-bin §2 `sweeper`).
pub const TICK: Duration = Duration::from_secs(10);

/// The first 10 s boundary strictly after `now`.
pub fn next_tick(now: Mono) -> Mono {
    let tick = TICK.as_millis();
    let next = (now.as_duration().as_millis() / tick)
        .saturating_add(1)
        .saturating_mul(tick);
    Mono::from_duration(Duration::from_millis(
        u64::try_from(next).unwrap_or(u64::MAX),
    ))
}

/// The registered worker: sweeps through the `Idem` slot (no-op while it is unset).
pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    let idem = s.ports.idem.clone();
    let clock = s.clock.clone();
    let stop = sd.clone();
    supervise(s, sd, "sweeper", move |health| {
        let (idem, clock, sd) = (idem.clone(), clock.clone(), stop.clone());
        async move {
            loop {
                tokio::select! {
                    () = clock.sleep_until(next_tick(clock.monotonic())) => {}
                    () = sd.wait() => return,
                }
                if let Some(idem) = &idem
                    && let Err(e) = idem.sweep().await
                {
                    eprintln!("toolaah-core-bin: sweeper: sweep failed: {e}");
                }
                health.clean_tick();
            }
        }
    })
}
