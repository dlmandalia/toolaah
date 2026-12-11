//! Test-side faults on the compose stack, each behind a drop guard that
//! always restores the service and waits for health, even when the test
//! fails (spec req 5). No product hook is used:
//!
//! * standby **stop** -> no sync standby at BEGIN -> 3001 QUORUM_LOST;
//! * standby **pause** -> COMMIT waits on a connected, silent standby ->
//!   3006 HELD (`synchronous_commit=on`, 03-hld-test §2);
//! * `toolaah-wa-bridge` stop -> the test acts as the bridge;
//! * `toolaah-gowa-stub` stop -> WA down behind the real bridge;
//! * `dest_jid` removal -> empty `dipen_admin` destination.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::process::Command;
use std::time::Duration;

use super::api::{DestJid, Iq, repo_root};
use crate::outbound::api::{E2eError, R, fail};
use crate::stack::{COMPOSE_FILE, RetryPolicy, SERVICES, wait_healthy};

pub const STANDBY: &str = "toolaah-postgres-standby";
pub const BRIDGE: &str = "toolaah-wa-bridge";
pub const GOWA_STUB: &str = "toolaah-gowa-stub";
pub const CORE: &str = "toolaah-core";

/// `docker compose -f <repo>/compose.test.yml <verb> <service>` argv.
pub fn compose_args(verb: &str, service: &str) -> Vec<String> {
    vec![
        "compose".into(),
        "-f".into(),
        repo_root().join(COMPOSE_FILE).display().to_string(),
        verb.into(),
        service.into(),
    ]
}

pub fn compose(verb: &str, service: &str) -> R<()> {
    let args = compose_args(verb, service);
    let out = Command::new("docker")
        .args(&args)
        .output()
        .map_err(|e| E2eError(format!("docker {}: {e}", args.join(" "))))?;
    if out.status.success() {
        Ok(())
    } else {
        fail(format!(
            "docker {} -> {}: {}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

fn health_of(name: &str) -> Option<(SocketAddr, &'static str)> {
    SERVICES
        .iter()
        .find(|s| s.name == name)
        .and_then(|s| s.host_addr.zip(s.health_path))
}

/// Waits for `service` (or core, for services without a health path) and
/// then core, so the next request sees a ready stack.
pub fn wait_ready(service: &str) -> R<()> {
    let policy = RetryPolicy {
        attempts: NonZeroU32::new(120).ok_or_else(|| E2eError("attempts".into()))?,
        timeout: Duration::from_secs(1),
        pause: Duration::from_millis(500),
    };
    for name in [service, CORE] {
        if let Some((addr, path)) = health_of(name) {
            wait_healthy(addr, path, &policy)
                .map_err(|e| E2eError(format!("{name} not healthy after restore: {e}")))?;
        }
    }
    Ok(())
}

/// A stopped or paused service, restored by [`ServiceGuard::restore`] or,
/// failing that, on drop.
#[derive(Debug)]
pub struct ServiceGuard {
    service: &'static str,
    undo: &'static str,
    done: bool,
}

impl ServiceGuard {
    /// `docker compose stop <service>`; restore = `start`.
    pub fn stop(service: &'static str) -> R<Self> {
        let g = Self {
            service,
            undo: "start",
            done: false,
        };
        compose("stop", service)?;
        Ok(g)
    }

    /// `docker compose pause <service>`; restore = `unpause`.
    pub fn pause(service: &'static str) -> R<Self> {
        let g = Self {
            service,
            undo: "unpause",
            done: false,
        };
        compose("pause", service)?;
        Ok(g)
    }

    /// Restores now and waits for health; errors are the caller's.
    pub fn restore(mut self) -> R<()> {
        self.done = true;
        compose(self.undo, self.service)?;
        wait_ready(self.service)
    }
}

impl Drop for ServiceGuard {
    fn drop(&mut self) {
        if !self.done {
            self.done = true;
            let restored = compose(self.undo, self.service).and_then(|()| wait_ready(self.service));
            if let Err(e) = restored {
                eprintln!("RESTORE FAILED ({} {}): {e}", self.undo, self.service);
            }
        }
    }
}

/// `dest_jid` rows removed for a test, put back by
/// [`DestGuard::restore`] or on drop (INSERT starts at version 1; the
/// re-insert sends `expected_version: 0`, defects.md D6).
#[derive(Debug)]
pub struct DestGuard {
    iq: Iq,
    removed: Vec<DestJid>,
    done: bool,
}

impl DestGuard {
    /// Removes every row of `class` (`PUT /v1/dest-jid/{jid}` with empty
    /// class). Fails if there is none to remove.
    pub fn remove_class(iq: Iq, class: &str) -> R<Self> {
        let rows: Vec<DestJid> = iq.dest_jids()?.into_iter().filter(|r| r.class == class).collect();
        if rows.is_empty() {
            return fail(format!("no dest_jid row of class {class} to remove"));
        }
        let mut g = Self {
            iq,
            removed: Vec::new(),
            done: false,
        };
        for row in rows {
            iq.put_dest_jid(&row.jid, "", row.version)?.ok()?;
            g.removed.push(row);
        }
        Ok(g)
    }

    pub fn removed(&self) -> &[DestJid] {
        &self.removed
    }

    fn put_back(&self) -> R<()> {
        for row in &self.removed {
            self.iq.put_dest_jid(&row.jid, &row.class, 0)?.ok()?;
        }
        let now = self.iq.dest_jids()?;
        for row in &self.removed {
            if !now.iter().any(|r| r.jid == row.jid && r.class == row.class) {
                return fail(format!("dest_jid {} not restored as {}", row.jid, row.class));
            }
        }
        Ok(())
    }

    pub fn restore(mut self) -> R<()> {
        self.done = true;
        self.put_back()
    }
}

impl Drop for DestGuard {
    fn drop(&mut self) {
        if !self.done {
            self.done = true;
            if let Err(e) = self.put_back() {
                eprintln!("RESTORE FAILED (dest_jid {:?}): {e}", self.removed);
            }
        }
    }
}
