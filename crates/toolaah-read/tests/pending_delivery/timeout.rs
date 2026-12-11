//! 3007: a statement timeout or a semaphore wait past the acquire cap aborts with no rows, no commit
//! and one FR-2 audit (api.md §3; data.md §5; R12).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;
use toolaah_read::pending_delivery::{
    ACQUIRE_WAIT, Entry, PendingDelivery, REPORT_PERMITS, ReportError, STATEMENT_TIMEOUT, Scope,
};

use crate::{FakeAudit, FakeStore, Plan, fixture_rows, resolver, service};

fn assert_3007(err: &ReportError) {
    assert!(matches!(err, ReportError::Timeout), "{err:?}");
    assert_eq!(
        (err.code_num(), err.code(), err.http_status()),
        (3007, "STATEMENT_TIMEOUT", 503)
    );
}

#[test]
fn pending_delivery_defaults_two_permits_two_seconds() {
    assert_eq!(REPORT_PERMITS, 2);
    assert_eq!(ACQUIRE_WAIT, Duration::from_secs(2));
    assert_eq!(STATEMENT_TIMEOUT, Duration::from_secs(2));
    let store = FakeStore::new(Plan::default());
    let audit = FakeAudit {
        log: store.log.clone(),
    };
    let svc = PendingDelivery::new(store, audit);
    assert_eq!(svc.acquire_wait(), ACQUIRE_WAIT);
    assert_eq!(svc.available_permits(), 2);
}

#[tokio::test]
async fn pending_delivery_statement_timeout_is_3007_no_partial() {
    let plan = Plan {
        rows: fixture_rows(),
        query_timeout: true,
        ..Plan::default()
    };
    let (svc, log) = service(plan.clone(), ACQUIRE_WAIT);
    let err = svc.http("", &[], b"").await.unwrap_err();
    assert_3007(&err);
    {
        let log = log.lock().unwrap();
        assert_eq!((log.begins, log.commits, log.aborts), (1, 0, 1));
        assert_eq!(log.audits, [(Entry::Http, 3007)]);
    }

    let (svc, log) = service(plan, ACQUIRE_WAIT);
    let r = resolver(&log, || Ok(Scope::Party(1)));
    let err = svc
        .wa(&r, "pending", "1@s.whatsapp.net", "c@g.us")
        .await
        .unwrap_err();
    assert_3007(&err);
    let log = log.lock().unwrap();
    assert_eq!((log.begins, log.commits, log.aborts), (1, 0, 1));
    assert_eq!(log.audits, [(Entry::Wa, 3007)]);
}

#[tokio::test]
async fn pending_delivery_resolver_timeout_is_3007_with_one_audit() {
    let (svc, log) = service(Plan::default(), ACQUIRE_WAIT);
    let r = resolver(&log, || Err(ReportError::Timeout));
    let err = svc
        .wa(&r, "pending", "1@s.whatsapp.net", "c@g.us")
        .await
        .unwrap_err();
    assert_3007(&err);
    let log = log.lock().unwrap();
    assert!(log.queries.is_empty());
    assert_eq!((log.commits, log.aborts), (0, 1));
    assert_eq!(log.audits, [(Entry::Wa, 3007)]);
}

#[tokio::test]
async fn pending_delivery_third_caller_past_acquire_wait_is_3007() {
    let gate = Arc::new(Semaphore::new(0));
    let (svc, log) = service(
        Plan {
            rows: fixture_rows(),
            gate: Some(gate.clone()),
            ..Plan::default()
        },
        Duration::from_millis(50),
    );
    let (a, b, c) = tokio::join!(svc.http("", &[], b""), svc.http("", &[], b""), async {
        let third = svc.http("", &[], b"").await;
        gate.add_permits(2);
        third
    });
    assert!(a.is_ok() && b.is_ok());
    assert_3007(&c.unwrap_err());
    let log = log.lock().unwrap();
    assert_eq!((log.begins, log.commits, log.aborts), (2, 2, 0));
    assert_eq!(log.audits, [(Entry::Http, 3007)]);
    drop(log);
    assert_eq!(svc.available_permits(), 2);
}
