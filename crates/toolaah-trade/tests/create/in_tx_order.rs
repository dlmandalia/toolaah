//! CR-157: the WA write txn statement order around `create_in_tx` on a recording `Tx`, checked
//! against the ADR-049 order and the ranks of `contracts/sql/lock_order.txt`. No database.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_ports::{
    Clock, Error, ErrorCode, IstDate, Ledger, MockIdem, Mono, NewEvent, Param, PricingType, Side,
    Source, Tx, UtcTime,
};
use toolaah_trade::create::create_in_tx;
use toolaah_types::{EventSeq, Qty};

use crate::{T1, assert_err, block_on, body, ctx};

const CLAIM_SQL: &str = "INSERT INTO msg_claim (key, state) VALUES ($1, 'IN_PROGRESS')";
const OUTBOX_SQL: &str = "INSERT INTO outbox (kind, body) VALUES ($1, $2)";
const HEAD_SQL: &str =
    "UPDATE ledger_head SET last_seq = last_seq + 1 WHERE id = 1 RETURNING last_seq";
const CLAIM_DONE_SQL: &str = "UPDATE msg_claim SET state = 'DONE' WHERE key = $1";
const AFTER: &str = "{\"id\": 41}";

/// A `Tx` that records every SQL text and returns canned values.
struct RecordingTx {
    log: Arc<Mutex<Vec<&'static str>>>,
}

#[async_trait]
impl Tx for RecordingTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(&mut self, sql: &'static str, _params: &[Param]) -> Result<u64, Error> {
        self.log.lock().unwrap().push(sql);
        Ok(1)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        _params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.log.lock().unwrap().push(sql);
        let v = if sql.starts_with("INSERT INTO trade") {
            T1.get()
        } else if sql.contains("FROM party") {
            25
        } else {
            1
        };
        Ok(Some(v))
    }

    async fn fetch_text(
        &mut self,
        sql: &'static str,
        _params: &[Param],
    ) -> Result<Option<String>, Error> {
        self.log.lock().unwrap().push(sql);
        let v = if sql.contains("base_unit") {
            "KG"
        } else if sql.contains("SET ref") {
            "T-0041"
        } else {
            AFTER
        };
        Ok(Some(v.to_owned()))
    }
}

/// A `Ledger` whose `append` bumps `ledger_head` on the given `Tx`.
struct HeadLedger;

#[async_trait]
impl Ledger for HeadLedger {
    async fn append(&self, tx: &mut Box<dyn Tx>, _event: NewEvent) -> Result<EventSeq, Error> {
        let seq = tx.fetch_i64(HEAD_SQL, &[]).await?.unwrap_or(0);
        Ok(EventSeq::new(seq))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(1_800_000_000_000_000)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

fn idem() -> MockIdem {
    let mut m = MockIdem::new();
    m.expect_dup_key().returning(|_, _, _, _, _| [0xab; 32]);
    m
}

/// The table a statement reads or writes, or `None` for one that names no table.
fn table(sql: &str) -> Option<&str> {
    let after = |kw: &str| {
        sql.split_once(kw)
            .and_then(|(_, rest)| rest.split_whitespace().next())
    };
    if sql.starts_with("INSERT INTO ") {
        after("INSERT INTO ")
    } else if sql.starts_with("UPDATE ") {
        after("UPDATE ")
    } else {
        after(" FROM ")
    }
}

/// Whether a statement locks rows of its table (a write or `FOR UPDATE`).
fn locks(sql: &str) -> bool {
    sql.starts_with("INSERT ")
        || sql.starts_with("UPDATE ")
        || sql.starts_with("DELETE ")
        || sql.contains("FOR UPDATE")
}

fn lock_order() -> Vec<String> {
    // Runtime path first: a shared CARGO_TARGET_DIR can reuse a binary built in another worktree.
    let dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    std::fs::read_to_string(dir.join("../../contracts/sql/lock_order.txt"))
        .unwrap()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn create_in_tx_wa_txn_statement_order() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut tx: Box<dyn Tx> = Box::new(RecordingTx {
        log: Arc::clone(&log),
    });
    let ctx = ctx(Source::Wa);
    let created = block_on(async {
        tx.execute(CLAIM_SQL, &[Param::Text("m-1".into())])
            .await
            .unwrap();
        let created = create_in_tx(
            &mut *tx,
            &ctx,
            body(Side::Buy, PricingType::FixedMcx),
            &idem(),
            &FixedClock,
        )
        .await
        .unwrap();
        tx.execute(
            OUTBOX_SQL,
            &[Param::Text("reply".into()), Param::Text("ok".into())],
        )
        .await
        .unwrap();
        HeadLedger
            .append(&mut tx, created.event.clone())
            .await
            .unwrap();
        tx.execute(CLAIM_DONE_SQL, &[Param::Text("m-1".into())])
            .await
            .unwrap();
        tx.commit().await.unwrap();
        created
    });

    let log = log.lock().unwrap().clone();
    let seq: Vec<(Option<&str>, bool)> = log.iter().map(|s| (table(s), locks(s))).collect();
    assert_eq!(
        seq,
        vec![
            (Some("msg_claim"), true),
            // create_in_tx: advisory lock, party TDS, base unit, next serial, INSERT, ref, after-image.
            (None, false),
            (Some("party"), false),
            (Some("commodity"), false),
            (Some("trade"), false),
            (Some("trade"), true),
            (Some("trade"), true),
            (Some("trade"), false),
            (Some("outbox"), true),
            (Some("ledger_head"), true),
            (Some("msg_claim"), true),
        ],
        "{log:#?}"
    );
    assert!(
        log[1].starts_with("SELECT pg_advisory_xact_lock"),
        "{}",
        log[1]
    );
    assert!(log[4].contains("max(serial)"), "{}", log[4]);
    assert!(log[5].starts_with("INSERT INTO trade"), "{}", log[5]);
    assert!(log[6].contains("SET ref"), "{}", log[6]);
    assert!(log[7].contains("to_jsonb(t)::text"), "{}", log[7]);

    // Ranks of the table-locking statements, the final re-touch of the held claim row excluded.
    let order = lock_order();
    let ranks: Vec<usize> = log[..log.len() - 1]
        .iter()
        .filter(|s| locks(s))
        .map(|s| {
            let t = table(s).unwrap();
            order
                .iter()
                .position(|o| o == t)
                .unwrap_or_else(|| panic!("{t} is not in lock_order.txt"))
        })
        .collect();
    assert_eq!(ranks.len(), 5, "{log:#?}");
    assert!(ranks.windows(2).all(|w| w[0] <= w[1]), "ranks {ranks:?}");
    assert_eq!(order.last().map(String::as_str), Some("ledger_head"));

    assert_eq!(created.trade.id, T1);
    assert_eq!(created.trade.r#ref, "T-0041");
    assert_eq!(created.event.action, "trade.create");
    assert_eq!(created.event.object_type, "trade");
    assert_eq!(created.event.object_id, "41");
    assert_eq!(created.event.before, None);
    assert_eq!(created.event.after.as_deref(), Some(AFTER));
    assert_eq!(created.event.msg_id.as_deref(), Some("m-1"));
}

#[test]
fn create_in_tx_validation_runs_no_statement() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut tx = RecordingTx {
        log: Arc::clone(&log),
    };
    let mut b = body(Side::Buy, PricingType::FixedMcx);
    b.qty.value = Qty::from_e4(0);
    let err = block_on(create_in_tx(
        &mut tx,
        &ctx(Source::Wa),
        b,
        &idem(),
        &FixedClock,
    ))
    .unwrap_err();
    assert_err(&err, ErrorCode::Validation, "qty");
    assert!(log.lock().unwrap().is_empty());
}
