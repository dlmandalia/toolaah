//! Cross-process lock on the one shared test stack. nextest runs each test
//! in its own process, and every replay resets the stub log and counts DB
//! rows, so replays must not overlap. The lock is a bound loopback port:
//! no file is written, and the OS frees it when the holder exits or panics.

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::thread;
use std::time::Duration;

/// Port no stack service publishes (03-hld-test.md §2 uses 18080-18083).
pub const LOCK_PORT: u16 = 18_099;

/// Held while alive.
#[derive(Debug)]
pub struct StackLock {
    _listener: TcpListener,
}

impl StackLock {
    /// Waits up to `wait` for the lock, polling every `pause`.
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
