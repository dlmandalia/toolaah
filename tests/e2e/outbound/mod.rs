//! M36 outbound e2e (U3.25; `04-lld/06-delta-v032-layout.md`, annex
//! `07a-test-plan-annex.md`): FR-73 confirmations, FR-75 no-number ask,
//! FR-132 per-party switch, FR-133 global gate and FR-135 trading-day
//! expiry, run against the `compose.test.yml` stack with WA on the fake
//! bridge (`toolaah-gowa-stub`), whose send log is the only send count.
//!
//! Written by the holdout-writer role (ADR-009, ADR-024). Nothing here
//! skips: a missing stack, route or field is an `Err` and the test fails.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

#[macro_use]
pub mod json;
pub mod api;
pub mod http;

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::thread;
use std::time::Duration;

/// Port the e2e suites bind as a cross-process lock on the one shared
/// stack (same port as the U2.22 replay lock, so the suites never overlap).
/// No file is written; the OS frees it when the holder exits or panics.
pub const LOCK_PORT: u16 = 18_099;

#[derive(Debug)]
pub struct StackLock {
    _listener: TcpListener,
}

impl StackLock {
    pub fn acquire(wait: Duration, pause: Duration) -> io::Result<Self> {
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, LOCK_PORT);
        let mut waited = Duration::ZERO;
        loop {
            match TcpListener::bind(addr) {
                Ok(listener) => {
                    return Ok(Self {
                        _listener: listener,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AddrInUse && waited < wait => {
                    thread::sleep(pause);
                    waited += pause;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(test)]
mod tests;
