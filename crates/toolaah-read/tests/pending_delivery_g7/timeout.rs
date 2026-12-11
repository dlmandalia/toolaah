//! R12 (n2): a statement timeout and a missed semaphore permit are each 3007 with no totals, and
//! the report transaction is rolled back (data.md §5; api.md §3).

use std::time::Duration;

use sqlx::Connection;
use tokio::sync::watch;
use tokio::time::Instant;
use toolaah_read::pending_delivery::{
    ACQUIRE_WAIT, ActorResolver, Entry, PendingDelivery, REPORT_PERMITS, ReportError, ReportTx,
    STATEMENT_TIMEOUT, Scope, WaReply,
};
use toolaah_read::pg::PgReportStore;

use crate::fixture::{Short, seed};
use crate::harness::{APP_ROLE, TestDb};
use crate::support::Audits;

/// Open `toolaah_app` transactions in `db` (none once a report is rolled back or committed).
async fn open_app_txns(admin: &sqlx::PgPool, db: &TestDb) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity \
         WHERE datname = $1 AND usename = $2 AND state LIKE 'idle in transaction%'",
    )
    .bind(&db.name)
    .bind(APP_ROLE)
    .fetch_one(admin)
    .await
    .unwrap()
}

pub async fn r12a_statement_timeout_3007() {
    let db = TestDb::new().await;
    let admin = db.admin_pool().await;
    let mut app = db.app_conn().await;
    seed(&admin, &mut app, Short::With).await;
    let pool = db.app_pool(1).await;
    let audits = Audits::default();
    let service = PendingDelivery::new(PgReportStore::new(pool.clone()), audits.clone());

    // The admin holds ACCESS EXCLUSIVE on trade past the 2 s statement timeout.
    let mut holder = db.admin_conn().await;
    let mut lock = holder.begin().await.unwrap();
    sqlx::query("LOCK TABLE trade IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await
        .unwrap();

    let start = Instant::now();
    let res = service.http("", &[], b"").await;
    let took = start.elapsed();
    let err = res.expect_err("a blocked report must not return a body");
    assert!(matches!(err, ReportError::Timeout), "{err:?}");
    assert_eq!((err.code_num(), err.http_status()), (3007, 503));
    assert!(
        // The lock is never released before the report returns, so only the timeout ends it.
        took >= STATEMENT_TIMEOUT && took < Duration::from_secs(10),
        "{took:?}"
    );
    assert_eq!(*audits.0.lock().unwrap(), vec![(Entry::Http, 3007)]);
    // Rolled back: no open app transaction while the lock is still held.
    assert_eq!(open_app_txns(&admin, &db).await, 0);

    lock.rollback().await.unwrap();
    // The pool's one connection serves the next report in full.
    let body = service.http("", &[], b"").await.unwrap();
    assert!(body.contains("\"grand\""), "{body}");
    assert_eq!(audits.0.lock().unwrap().len(), 1);
}

/// Holds its permit and transaction until `release` turns true.
struct Hold {
    release: watch::Receiver<bool>,
}

impl<T: ReportTx> ActorResolver<T> for Hold {
    async fn resolve(&self, _: &mut T, _: &str, _: &str) -> Result<Scope, ReportError> {
        let mut rx = self.release.clone();
        rx.wait_for(|go| *go).await.unwrap();
        Ok(Scope::AllParties)
    }
}

pub async fn r12b_acquire_miss_3007() {
    let db = TestDb::new().await;
    let admin = db.admin_pool().await;
    let mut app = db.app_conn().await;
    seed(&admin, &mut app, Short::With).await;
    let pool = db.app_pool(3).await;
    let audits = Audits::default();
    let service = PendingDelivery::new(PgReportStore::new(pool.clone()), audits.clone());
    assert_eq!(service.acquire_wait(), ACQUIRE_WAIT);
    assert_eq!(service.available_permits(), REPORT_PERMITS);
    let (go, release) = watch::channel(false);
    let hold = Hold { release };

    let holders = async {
        tokio::join!(
            service.wa(&hold, "pending", "919800000001@s.whatsapp.net", "a@g.us"),
            service.wa(
                &hold,
                "pending delivery",
                "919800000002@s.whatsapp.net",
                "b@g.us"
            ),
        )
    };
    let third = async {
        while service.available_permits() > 0 {
            tokio::task::yield_now().await;
        }
        let start = Instant::now();
        let res = service.http("", &[], b"").await;
        let took = start.elapsed();
        go.send(true).unwrap();
        (res, took)
    };
    let ((first, second), (res, took)) = tokio::join!(holders, third);

    let err = res.expect_err("a missed permit must not return a body");
    assert!(matches!(err, ReportError::Timeout), "{err:?}");
    assert_eq!((err.code_num(), err.http_status()), (3007, 503));
    assert!(
        took >= Duration::from_secs(2) && took < Duration::from_secs(3),
        "{took:?}"
    );
    for held in [first, second] {
        match held {
            Ok(WaReply::Report(r)) => assert_eq!(r.grand.len(), 2),
            other => panic!("a permit holder must get its report: {other:?}"),
        }
    }
    assert_eq!(*audits.0.lock().unwrap(), vec![(Entry::Http, 3007)]);
    assert_eq!(service.available_permits(), REPORT_PERMITS);
    assert_eq!(open_app_txns(&admin, &db).await, 0);
}
