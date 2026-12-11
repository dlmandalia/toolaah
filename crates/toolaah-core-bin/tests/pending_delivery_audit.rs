//! CR-073 FR-2 audit sinks of the pending-delivery report (04-lld/10-delta-v053-api.md §3): one
//! ledger event per 2027 refusal and per 3007 timeout, each in its own short write transaction from
//! `Deps.db`; a failed write changes nothing for the caller.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use serde_json::Value;
use toolaah_core_bin::state::Deps;
use toolaah_core_bin::wire::pending_delivery::LedgerAudit;
use toolaah_party::jid_lookup::{Denial, DenialAudit};
use toolaah_ports::*;
use toolaah_read::pending_delivery::{Entry, ReportAudit};
use toolaah_types::{EventSeq, Version};

const SENDER: &str = "919876543210@s.whatsapp.net";
const CHAT: &str = "120363000000000002@g.us";

/// `Deps` whose db hands out one tx (committed `commits` times) and whose ledger records
/// each event and answers `append`.
fn mock_deps(append: Result<EventSeq, Error>, commits: usize) -> (Deps, Arc<Mutex<Vec<NewEvent>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut db = MockDb::new();
    db.expect_tx().times(1).returning(move || {
        let mut tx = MockTx::new();
        tx.expect_commit().times(commits).returning(|| Ok(()));
        Ok(Box::new(tx))
    });
    let mut ledger = MockLedger::new();
    let s = seen.clone();
    ledger.expect_append().times(1).returning(move |_, e| {
        s.lock().unwrap().push(e);
        append.clone()
    });
    let dp = deps_ports();
    let deps = Deps {
        db: Arc::new(db),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: Arc::new(ledger),
        pg: None,
        units: None,
    };
    (deps, seen)
}

fn after(e: &NewEvent) -> Value {
    serde_json::from_str(e.after.as_deref().unwrap()).unwrap()
}

#[tokio::test]
async fn audit_2027_appends_one_event() {
    for (denial, name) in [
        (Denial::NoParty, "no_party"),
        (Denial::ManyParties, "many_parties"),
    ] {
        let (deps, seen) = mock_deps(Ok(EventSeq::new(1)), 1);
        LedgerAudit::new(&deps)
            .actor_denied(SENDER, CHAT, denial)
            .await;
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let e = &seen[0];
        assert_eq!(e.source, Source::Wa);
        assert_eq!(e.actor, SENDER);
        assert_eq!(e.action, "pending_delivery_actor_denied");
        assert_eq!(e.object_type, "report");
        assert_eq!(e.object_id, "pending-delivery");
        assert_eq!(e.version, Version::INITIAL);
        assert_eq!(
            after(e),
            serde_json::json!({"code_num": 2027, "denial": name, "chat_jid": CHAT})
        );
    }
}

#[tokio::test]
async fn audit_3007_appends_one_event_per_entry() {
    for (entry, source, name) in [
        (Entry::Http, Source::Ui, "http"),
        (Entry::Wa, Source::Wa, "wa"),
    ] {
        let (deps, seen) = mock_deps(Ok(EventSeq::new(1)), 1);
        LedgerAudit::new(&deps).report_failed(entry, 3007).await;
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        let e = &seen[0];
        assert_eq!(e.source, source);
        assert_eq!(e.actor, "system");
        assert_eq!(e.action, "pending_delivery_timeout");
        assert_eq!(e.object_type, "report");
        assert_eq!(e.object_id, "pending-delivery");
        assert_eq!(e.version, Version::INITIAL);
        assert_eq!(
            after(e),
            serde_json::json!({"code_num": 3007, "entry": name})
        );
    }
}

#[tokio::test]
async fn audit_append_error_is_swallowed_and_not_committed() {
    let (deps, seen) = mock_deps(Err(Error::new(ErrorCode::Internal, "ledger down")), 0);
    let audit = LedgerAudit::new(&deps);
    audit.actor_denied(SENDER, CHAT, Denial::NoParty).await;
    assert_eq!(seen.lock().unwrap().len(), 1);
    let (deps, seen) = mock_deps(Err(Error::new(ErrorCode::Internal, "ledger down")), 0);
    LedgerAudit::new(&deps)
        .report_failed(Entry::Http, 3007)
        .await;
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn audit_tx_error_is_swallowed() {
    let mut db = MockDb::new();
    db.expect_tx()
        .times(1)
        .returning(|| Err(Error::new(ErrorCode::Internal, "db down")));
    let mut ledger = MockLedger::new();
    ledger.expect_append().never();
    let dp = deps_ports();
    let deps = Deps {
        db: Arc::new(db),
        clock: clock(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: Arc::new(ledger),
        pg: None,
        units: None,
    };
    LedgerAudit::new(&deps).report_failed(Entry::Wa, 3007).await;
}
