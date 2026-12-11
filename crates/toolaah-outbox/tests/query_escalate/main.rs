//! U2.51 M21 `query_escalate` tests: the kind rule (`/fail`, `/unknown`, ack, expiry sweep, retry,
//! FR-150 dest class, `tgenabled`) and the handoff over `MemQeStore` with a `FakeClock` and
//! `MockDb`/`MockTx` (04-lld/09-delta-v048-txn.md §5; 09-delta-v048-data.md §1-§2).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); helper signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

// U2.44's tests/handoff/main.rs does not declare `query_escalate`, so the handoff tests are
// included here (spec Requirement 4; evidence/U2.51/defects.md).
#[path = "../handoff/query_escalate/mod.rs"]
mod handoff;
mod kind_rule;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::query_escalate::handoff::QeHandoff;
use toolaah_outbox::query_escalate::{
    AskState, DestClass, LockEntry, LockMode, MemQeStore, QeRow, QeState, QueryEscalate,
};
use toolaah_ports::{MockDb, MockTx, Tx};
use toolaah_types::{AskId, OutboxId};

/// Fake clock start: 2026-11-27T00:00:00Z.
pub const T0: UtcTime = UtcTime::from_unix_micros(1_795_737_600_000_000);
/// The one `dipen_admin` JID the rig seeds.
pub const ADMIN: &str = "919800000099@s.whatsapp.net";
/// The LKS group JID.
pub const GROUP: &str = "120363000000000001@g.us";
/// The seeded `gowa_presend_class` class (contracts/sql/0204_booking_post.sql).
pub const PRESEND: &str = "local_log";

/// F8 order of the tables this unit locks; `dest_jid` takes the `setting` slot (txn F8 note).
pub const F8: [&str; 6] = [
    "booking_post",
    "ask",
    "banner",
    "outbox",
    "dest_jid",
    "ledger_head",
];

pub fn at(after: Duration) -> UtcTime {
    T0.checked_add(after).unwrap()
}

pub fn aid(id: i64) -> AskId {
    AskId::new(id)
}

pub fn oid(id: i64) -> OutboxId {
    OutboxId::new(id)
}

/// A `MockTx` whose commit succeeds.
pub fn ok_tx() -> Box<dyn Tx> {
    let mut inner = MockTx::new();
    inner.expect_commit().returning(|| Ok(()));
    Box::new(inner)
}

/// A `MockDb` whose txns are `store` txns around a committing `MockTx`.
pub fn ok_db(store: &Arc<MemQeStore>) -> MockDb {
    let store = Arc::clone(store);
    let mut db = MockDb::new();
    db.expect_tx().returning(move || Ok(store.begin(ok_tx())));
    db
}

pub struct Rig {
    pub clock: FakeClock,
    pub store: Arc<MemQeStore>,
    pub qe: QueryEscalate,
    pub handoff: QeHandoff,
}

/// Store with ask 1 `ESCALATED` and its banner, the `PRESEND` class, the four triggers `'O'` and
/// `ADMIN` as the one `dipen_admin` JID (version 3); clock at `T0`.
pub fn store() -> Arc<MemQeStore> {
    let store = Arc::new(MemQeStore::new());
    store.seed_ask(aid(1), AskState::Escalated);
    store.seed_banner(aid(1));
    store.seed_presend_class(PRESEND);
    for name in toolaah_outbox::query_escalate::TRIGGERS {
        store.set_trigger(name, 'O');
    }
    store.seed_dest_jid(ADMIN, DestClass::DipenAdmin, 3);
    store.seed_dest_jid(GROUP, DestClass::LksGroup, 1);
    store
}

pub fn rig() -> Rig {
    rig_with(store())
}

pub fn rig_with(store: Arc<MemQeStore>) -> Rig {
    let clock = FakeClock::new(T0);
    let qe = QueryEscalate::new(
        Arc::new(ok_db(&store)),
        store.clone(),
        Arc::new(clock.clone()),
    );
    let handoff = QeHandoff::new(
        Arc::new(ok_db(&store)),
        store.clone(),
        Arc::new(clock.clone()),
    );
    Rig {
        clock,
        store,
        qe,
        handoff,
    }
}

/// A `query_escalate` row of ask `ask` in `state`; `CLAIMED`/`UNKNOWN` rows carry the `ADMIN`
/// stamps with a lease to `T0 + 10 s`.
pub fn row(id: i64, ask: i64, state: QeState, auto_attempts: u32) -> QeRow {
    let stamped = !matches!(state, QeState::New);
    QeRow {
        id: oid(id),
        ask_id: aid(ask),
        state,
        dest_class: DestClass::DipenAdmin,
        dest_jid: stamped.then(|| ADMIN.to_string()),
        allowlist_version: stamped.then_some(3),
        claim_until: stamped.then(|| at(Duration::from_secs(10))),
        auto_attempts,
    }
}

impl Rig {
    pub fn row(&self, id: i64) -> QeRow {
        self.store.row(oid(id)).unwrap()
    }

    pub fn state(&self, id: i64) -> QeState {
        self.row(id).state
    }

    pub fn advance(&self, secs: u64) {
        self.clock.advance(Duration::from_secs(secs));
    }
}

/// The log as `(table, mode, row)` tuples.
pub fn log_of(store: &MemQeStore) -> Vec<(&'static str, LockMode, String)> {
    store
        .lock_log()
        .into_iter()
        .map(|LockEntry { table, mode, row }| (table, mode, row))
        .collect()
}

/// Asserts the locks in `log` never go backwards in F8; tables outside F8 are not ordered. A write
/// to a row the txn already holds takes no new lock, so only the first entry per row counts.
pub fn assert_f8(log: &[LockEntry]) {
    let mut seen = Vec::new();
    let slots: Vec<usize> = log
        .iter()
        .filter(|e| e.mode != LockMode::Read)
        .filter(|e| {
            let key = (e.table, e.row.clone());
            let first = !seen.contains(&key);
            seen.push(key);
            first
        })
        .filter_map(|e| F8.iter().position(|t| *t == e.table))
        .collect();
    assert!(slots.is_sorted(), "F8 order broken: {log:?}");
}

/// Repo root at run time (ADR-024 R9: a shared target dir may reuse a binary built elsewhere).
pub fn root() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
        .join("../..")
}

/// The owned `src` dirs of U2.51 (spec Requirement 1).
pub const OWNED_SRC: [&str; 4] = [
    "crates/toolaah-outbox/src/query_escalate",
    "crates/toolaah-outbox/src/handoff/query_escalate",
    "crates/toolaah-asks/src/query_escalate",
    "crates/toolaah-settings/src/dest_jid",
];

/// Every `.rs` file under the owned `src` dirs as `(relative path, text with LF endings)`.
pub fn owned_sources() -> Vec<(String, String)> {
    let root = root();
    let mut out = Vec::new();
    for dir in OWNED_SRC {
        let mut dirs = vec![root.join(dir)];
        while let Some(d) = dirs.pop() {
            for entry in fs::read_dir(&d).unwrap_or_else(|e| panic!("{}: {e}", d.display())) {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push((rel(&root, &path), fs::read_to_string(&path).unwrap()));
                }
            }
        }
    }
    assert!(out.len() >= 8, "owned sources not found: {out:?}");
    out.into_iter()
        .map(|(p, t)| (p, t.replace("\r\n", "\n")))
        .collect()
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}
