//! CR-069: `PgDelivery` over `PgExtraShortStore` and `PgCarrySettleAskHook`, through the
//! `DeliveryService` port, on a fresh schema (exact, short, carry/settle ask, closed extra leg).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use sqlx::PgPool;
use toolaah_delivery::carry_settle_ask::ASK_SERIES_LOCK_SQL;
use toolaah_delivery::extra_short::ExtraShortStore;
use toolaah_delivery::pg::{
    ASK_SERIES_LOCK_BIGINT_SQL, DEFAULT_ISSUER_KEY, EXTRA_BILLING_CLOSED, EXTRA_BILLING_FIELD,
    EXTRA_BILLING_RULE, FR60_DELIVERY_JID_KEY, PgCarrySettleAskHook, PgDelivery, PgExtraShortStore,
};
use toolaah_ports::{
    Commodity, DeliveryService, Error, ErrorCode, Param, Setting, Settings, Side, Tx, UnitQty,
    Units, WriteCtx,
};
use toolaah_types::{CommodityId, Money, Qty, TradeId, Version};

use crate::support::{
    FINISH, FixedClock, RecordingLedger, TestDb, ctx, masters, test_db_extra, trade,
};

/// The LKS Delivery group the fake `Settings` names.
const JID: &str = "120363000000000001@g.us";
/// `trade.qty` the `trade` helper seeds: 1000 g at 1e-4.
const QTY: i64 = 10_000_000;

/// `Settings` over fixed JSON texts; an absent key is `NOT_FOUND`, as M04's snapshot.
struct FakeSettings(HashMap<&'static str, String>);

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.0
            .get(key)
            .map(|v| Setting::new(key, Version::INITIAL, v.clone()))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "setting not found"))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        _key: &str,
        _expected: Version,
        _value: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }
}

/// `Units` whose every commodity has base unit `g`; `fail` makes `commodity` an error.
struct FakeUnits {
    fail: bool,
}

impl Units for FakeUnits {
    fn convert(&self, _qty: &UnitQty, _to_unit: &str) -> Result<Qty, Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }

    fn commodity(&self, id: CommodityId) -> Result<Commodity, Error> {
        if self.fail {
            return Err(Error::new(ErrorCode::NotFound, "commodity not found"));
        }
        Ok(Commodity::new(
            id,
            "AU",
            "Gold",
            "g",
            Qty::from_e4(0),
            true,
            Version::INITIAL,
        ))
    }
}

/// Settings with `fr60_delivery_jid` and `default_issuer` as given (`None` leaves the key out).
fn settings(jid: Option<&str>, issuer: Option<&str>) -> Arc<dyn Settings> {
    let mut m = HashMap::new();
    if let Some(j) = jid {
        m.insert(FR60_DELIVERY_JID_KEY, j.to_owned());
    }
    if let Some(i) = issuer {
        m.insert(DEFAULT_ISSUER_KEY, i.to_owned());
    }
    Arc::new(FakeSettings(m))
}

/// Both keys set: the JID as a JSON string, the issuer as a JSON integer.
fn good_settings(issuer: i64) -> Arc<dyn Settings> {
    settings(Some(&format!("\"{JID}\"")), Some(&issuer.to_string()))
}

fn units() -> Arc<dyn Units> {
    Arc::new(FakeUnits { fail: false })
}

fn service(t: &TestDb, settings: Arc<dyn Settings>) -> Arc<dyn DeliveryService> {
    Arc::new(PgDelivery::new(
        t.db(),
        Arc::new(RecordingLedger::default()),
        Arc::new(FixedClock),
        PgExtraShortStore::new(units()),
        Arc::new(PgCarrySettleAskHook::new(settings)),
    ))
}

fn grams(e4: i64) -> UnitQty {
    UnitQty::new(Qty::from_e4(e4), "g")
}

async fn issuer(pool: &PgPool) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ('LKS', '24AAAAA0000A1Z5', 'LKS') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `(ask, outbox, series)` row counts.
async fn counts(pool: &PgPool) -> (i64, i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM ask), (SELECT count(*) FROM outbox), (SELECT count(*) FROM series)",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `(version, closed_short_at IS NULL)` of a trade.
async fn trade_state(pool: &PgPool, id: i64) -> (i32, bool) {
    sqlx::query_as("SELECT version, closed_short_at IS NULL FROM trade WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Adds a stand-in `delivery_net_trade` row: the trade is a net member.
async fn net_member(pool: &PgPool, trade: i64) {
    sqlx::query(
        "INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) \
         VALUES (1, $1, 1, $2, 0, 0)",
    )
    .bind(trade)
    .bind(QTY)
    .execute(pool)
    .await
    .unwrap();
}

/// 2. Exact weight, final: `Ok`, nothing written.
#[tokio::test]
async fn cr069_exact_weight_writes_nothing() {
    let Some(t) = test_db_extra("exact", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));

    svc.extra_short(&ctx(), TradeId::new(tr), grams(QTY), true)
        .await
        .unwrap();

    assert_eq!(trade_state(&t.pool, tr).await, (1, true));
    assert_eq!(counts(&t.pool).await, (0, 0, 0));
    t.drop_schema().await;
}

/// 3. Short and not final: `Ok`, nothing written.
#[tokio::test]
async fn cr069_short_not_final_writes_nothing() {
    let Some(t) = test_db_extra("short_open", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));

    svc.extra_short(&ctx(), TradeId::new(tr), grams(QTY - 1_000_000), false)
        .await
        .unwrap();

    assert_eq!(trade_state(&t.pool, tr).await, (1, true));
    assert_eq!(counts(&t.pool).await, (0, 0, 0));
    t.drop_schema().await;
}

/// 4, 5. Final short on a non-member opens one OPEN `carry_settle` ask and one `wa_reply`; a second
/// final short on the same trade adds nothing.
#[tokio::test]
async fn cr069_final_short_opens_one_ask() {
    let Some(t) = test_db_extra("final_short", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));
    let delivered = QTY - 1_000_000;

    svc.extra_short(&ctx(), TradeId::new(tr), grams(delivered), true)
        .await
        .unwrap();

    let ask: (String, String, String, String, String, String) = sqlx::query_as(
        "SELECT kind, state, q_no, chat_jid, payload->>'trade_id', payload->>'short_qty_e4' FROM ask",
    )
    .fetch_one(&t.pool)
    .await
    .unwrap();
    assert_eq!(
        ask,
        (
            "carry_settle".to_owned(),
            "OPEN".to_owned(),
            "Q-001".to_owned(),
            JID.to_owned(),
            tr.to_string(),
            (QTY - delivered).to_string(),
        )
    );
    let outbox: (String, String) = sqlx::query_as("SELECT kind, payload->>'chat_jid' FROM outbox")
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(outbox, ("wa_reply".to_owned(), JID.to_owned()));
    let next: i32 = sqlx::query_scalar("SELECT next_no FROM series WHERE kind = 'ASK'")
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(next, 2);
    assert_eq!(counts(&t.pool).await, (1, 1, 1));
    assert_eq!(trade_state(&t.pool, tr).await, (1, true));

    svc.extra_short(&ctx(), TradeId::new(tr), grams(delivered), true)
        .await
        .unwrap();

    let next: i32 = sqlx::query_scalar("SELECT next_no FROM series WHERE kind = 'ASK'")
        .fetch_one(&t.pool)
        .await
        .unwrap();
    assert_eq!(next, 2);
    assert_eq!(counts(&t.pool).await, (1, 1, 1));
    assert_eq!(trade_state(&t.pool, tr).await, (1, true));
    t.drop_schema().await;
}

/// 6. Final short on a net member: `Ok`, no per-trade ask.
#[tokio::test]
async fn cr069_final_short_net_member_opens_no_ask() {
    let Some(t) = test_db_extra("net_member", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    net_member(&t.pool, tr).await;
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));

    svc.extra_short(&ctx(), TradeId::new(tr), grams(QTY - 1_000_000), true)
        .await
        .unwrap();

    assert_eq!(counts(&t.pool).await, (0, 0, 0));
    assert_eq!(trade_state(&t.pool, tr).await, (1, true));
    t.drop_schema().await;
}

/// 7. Delivered above qty, final or not, is the pinned fail-closed `VALIDATION`; nothing written.
#[tokio::test]
async fn cr069_extra_leg_fails_closed() {
    let Some(t) = test_db_extra("extra_closed", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));

    for is_final in [true, false] {
        let e = svc
            .extra_short(&ctx(), TradeId::new(tr), grams(QTY + 500_000), is_final)
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Validation);
        assert_eq!(e.detail, EXTRA_BILLING_CLOSED);
        assert_eq!(e.fields.len(), 1);
        assert_eq!(e.fields[0].path, "delivered");
        assert_eq!(e.fields[0].rule, "extra_billing_unavailable");
    }
    assert_eq!(
        EXTRA_BILLING_CLOSED,
        "extra-weight billing is off until invoice_line lands (U2.61)"
    );
    assert_eq!(
        (EXTRA_BILLING_FIELD, EXTRA_BILLING_RULE),
        ("delivered", "extra_billing_unavailable")
    );
    assert_eq!(trade_state(&t.pool, tr).await, (1, true));
    assert_eq!(counts(&t.pool).await, (0, 0, 0));
    t.drop_schema().await;
}

/// 8. Unknown trade is `NOT_FOUND`; void is `VALIDATION` `void`; a stamped trade is `VALIDATION`
/// `already_settled`. None writes anything.
#[tokio::test]
async fn cr069_unknown_void_and_stamped_trades() {
    let Some(t) = test_db_extra("rejects", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let void = trade(&t.pool, m, 1).await;
    let stamped = trade(&t.pool, m, 2).await;
    sqlx::query("UPDATE trade SET void = true WHERE id = $1")
        .bind(void)
        .execute(&t.pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE trade SET closed_short_at = now(), short_closed_qty = 1000000 WHERE id = $1",
    )
    .bind(stamped)
    .execute(&t.pool)
    .await
    .unwrap();
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));
    let short = || grams(QTY - 1_000_000);

    let e = svc
        .extra_short(&ctx(), TradeId::new(stamped + 100), short(), true)
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);

    let e = svc
        .extra_short(&ctx(), TradeId::new(void), short(), true)
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.fields[0].rule, "void");

    let e = svc
        .extra_short(&ctx(), TradeId::new(stamped), short(), true)
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.fields[0].rule, "already_settled");

    assert_eq!(trade_state(&t.pool, void).await, (1, true));
    assert_eq!(trade_state(&t.pool, stamped).await, (1, false));
    assert_eq!(counts(&t.pool).await, (0, 0, 0));
    t.drop_schema().await;
}

/// 9. Delivered in a unit other than the commodity's base unit is `VALIDATION` `unit_mismatch`.
#[tokio::test]
async fn cr069_unit_mismatch() {
    let Some(t) = test_db_extra("unit", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));

    let e = svc
        .extra_short(
            &ctx(),
            TradeId::new(tr),
            UnitQty::new(Qty::from_e4(QTY - 1_000_000), "kg"),
            true,
        )
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.fields[0].rule, "unit_mismatch");
    assert_eq!(counts(&t.pool).await, (0, 0, 0));
    t.drop_schema().await;
}

/// 10. A missing or bad `fr60_delivery_jid` / `default_issuer` fails the final short with its fixed
/// detail before any statement of the hook runs.
#[tokio::test]
async fn cr069_missing_or_bad_settings_fail_closed() {
    let Some(t) = test_db_extra("settings", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let iss = issuer(&t.pool).await;
    let jid = format!("\"{JID}\"");
    let iss_text = iss.to_string();
    let cases: [(Option<&str>, Option<&str>, &str); 6] = [
        (None, Some(&iss_text), "fr60_delivery_jid is not set"),
        (
            Some("\"\""),
            Some(&iss_text),
            "fr60_delivery_jid is not set",
        ),
        (
            Some("null"),
            Some(&iss_text),
            "fr60_delivery_jid is not set",
        ),
        (Some(&jid), None, "default_issuer is not set"),
        (Some(&jid), Some("0"), "default_issuer is not an issuer id"),
        (
            Some(&jid),
            Some("\"abc\""),
            "default_issuer is not an issuer id",
        ),
    ];

    for (j, i, detail) in cases {
        let svc = service(&t, settings(j, i));
        let e = svc
            .extra_short(&ctx(), TradeId::new(tr), grams(QTY - 1_000_000), true)
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::Validation, "{j:?} {i:?}");
        assert_eq!(e.detail, detail, "{j:?} {i:?}");
        assert_eq!(counts(&t.pool).await, (0, 0, 0), "{j:?} {i:?}");
    }
    t.drop_schema().await;
}

/// `Tx` that records every statement before running it on the inner `Tx`.
struct Recording {
    inner: Box<dyn Tx>,
    sql: Arc<Mutex<Vec<&'static str>>>,
}

#[async_trait]
impl Tx for Recording {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.inner.commit().await
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.sql.lock().unwrap().push(sql);
        self.inner.execute(sql, params).await
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.sql.lock().unwrap().push(sql);
        self.inner.fetch_i64(sql, params).await
    }
}

/// 11. `lock_trade` holds the trade row lock until its tx ends; its first statement is its only
/// `FOR UPDATE`, and it fills `TradeRow` from the row and `Units`.
#[tokio::test]
async fn cr069_lock_trade_holds_the_trade_lock() {
    let Some(t) = test_db_extra("lock", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let store = PgExtraShortStore::new(units());
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut tx: Box<dyn Tx> = Box::new(Recording {
        inner: t.tx().await,
        sql: log.clone(),
    });

    let row = store
        .lock_trade(&mut tx, TradeId::new(tr))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.id, TradeId::new(tr));
    assert_eq!(row.side, Side::Sell);
    assert_eq!(row.qty, grams(QTY));
    assert_eq!(row.rate, None::<Money>);
    assert_eq!(row.rate_basis, Qty::from_e4(10_000));
    assert!(!row.void);
    assert!(!row.settled);
    assert_eq!(row.version, Version::INITIAL);

    let mut c = t.pool.acquire().await.unwrap();
    let e = sqlx::query("SELECT id FROM trade WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(tr)
        .fetch_optional(&mut *c)
        .await
        .unwrap_err();
    assert_eq!(
        e.as_database_error().and_then(|d| d.code()).as_deref(),
        Some("55P03")
    );

    {
        let log = log.lock().unwrap();
        assert_eq!(
            log.first().copied(),
            Some("SELECT version::bigint FROM trade WHERE id = $1 FOR UPDATE")
        );
        assert_eq!(log.iter().filter(|s| s.contains("FOR UPDATE")).count(), 1);
    }
    let src = include_str!("../../src/pg/extra_short_store.rs");
    assert_eq!(src.matches("FOR UPDATE\"").count(), 1);

    // Dropping the tx rolls back on the pool's next use; the row lock is then free.
    drop(tx);
    let relock = sqlx::query("SELECT id FROM trade WHERE id = $1 FOR UPDATE")
        .bind(tr)
        .fetch_optional(&mut *c);
    tokio::time::timeout(FINISH, relock).await.unwrap().unwrap();
    drop(c);
    t.drop_schema().await;
}

/// `lock_trade`: an unknown id runs only the lock; a `Units` error is returned unchanged.
#[tokio::test]
async fn cr069_lock_trade_unknown_and_units_error() {
    let Some(t) = test_db_extra("lock_err", true).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;

    let log = Arc::new(Mutex::new(Vec::new()));
    let mut tx: Box<dyn Tx> = Box::new(Recording {
        inner: t.tx().await,
        sql: log.clone(),
    });
    let store = PgExtraShortStore::new(units());
    assert_eq!(
        store
            .lock_trade(&mut tx, TradeId::new(tr + 100))
            .await
            .unwrap(),
        None
    );
    assert_eq!(log.lock().unwrap().len(), 1);
    drop(tx);

    let failing = PgExtraShortStore::new(Arc::new(FakeUnits { fail: true }));
    let mut tx = t.tx().await;
    let e = failing
        .lock_trade(&mut tx, TradeId::new(tr))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotFound);
    assert_eq!(e.detail, "commodity not found");
    drop(tx);
    t.drop_schema().await;
}

/// 12. With main's migrations only (no `delivery_net_trade`), a final short is `INTERNAL` and writes
/// nothing (defects.md (b)).
#[tokio::test]
async fn cr069_main_only_schema_final_short_is_internal() {
    let Some(t) = test_db_extra("main_only", false).await else {
        return;
    };
    let m = masters(&t.pool).await;
    let tr = trade(&t.pool, m, 1).await;
    let iss = issuer(&t.pool).await;
    let svc = service(&t, good_settings(iss));

    let e = svc
        .extra_short(&ctx(), TradeId::new(tr), grams(QTY - 1_000_000), true)
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Internal);
    assert_eq!(counts(&t.pool).await, (0, 0, 0));
    assert_eq!(trade_state(&t.pool, tr).await, (1, true));
    t.drop_schema().await;
}

/// The hook's series lock is `ASK_SERIES_LOCK_SQL` with only `next_no::bigint` changed (defects.md
/// (c)).
#[test]
fn cr069_series_lock_is_the_bigint_copy() {
    assert_eq!(
        ASK_SERIES_LOCK_BIGINT_SQL,
        ASK_SERIES_LOCK_SQL.replacen("SELECT next_no ", "SELECT next_no::bigint ", 1)
    );
}
