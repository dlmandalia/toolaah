#![cfg(feature = "postgres")]
// U2.00c DB-backed tests for the M10 Postgres stores and `PgStockService` (compose.test.yml `db`
// profile; run with `--features postgres`). Each test skips when `TOOLAAH_TEST_DB_URL` is unset.
// Full names are `pg::<name>`.

mod support;

mod pg {
    // The Error shape is fixed (04-lld/00-error-codes §1).
    #![allow(clippy::result_large_err)]

    use std::sync::Arc;

    use smallvec::SmallVec;
    use std::time::Duration;

    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use toolaah_ports::{Bar, BarIn, BarPatch, Error, ErrorCode, StockService, UnitQty, UtcTime};
    use toolaah_stock::dup_bar::{DupBarRow, DupBarStore};
    use toolaah_stock::pg::{LazyPgStockService, PgDupBarStore, PgReceiptStore, PgStockService};
    use toolaah_stock::receipt::{NewBar, NewReceipt, ReceiptContext, ReceiptStore};
    use toolaah_types::{BarId, CommodityId, PartyId, Qty, ReceiptId, TradeId, Version};

    use crate::support::{
        BarRow, FixedClock, NOW, NewBarRow, TestDb, ctx, db_on, empty_schema, ledger, migrate,
        test_db,
    };

    /// Silver (kg, tolerance 10 at 1e-4), two suppliers and one receipt.
    struct World {
        db: TestDb,
        silver: i64,
        sup_a: i64,
        sup_b: i64,
        rcpt: i64,
    }

    async fn world(name: &str) -> Option<World> {
        let db = test_db(name).await?;
        let silver = db.commodity_id("silver").await;
        let sup_a = db.party("SUP-A").await;
        let sup_b = db.party("SUP-B").await;
        let rcpt = db.receipt(sup_a, silver).await;
        Some(World {
            db,
            silver,
            sup_a,
            sup_b,
            rcpt,
        })
    }

    impl World {
        /// A silver bar of 1000 kg on the world receipt; `seq` keeps `(lot, seq)` unique.
        async fn bar(
            &self,
            seq: i32,
            supplier: i64,
            brand: &str,
            bar_no: Option<&str>,
            distinct_of: Option<i64>,
        ) -> i64 {
            self.db
                .bar(NewBarRow {
                    commodity_id: self.silver,
                    lot: "L1",
                    seq,
                    bar_no,
                    weight: 10_000_000,
                    receipt_id: self.rcpt,
                    distinct_of,
                    brand,
                    supplier,
                })
                .await
        }

        async fn receipts(&self) -> PgReceiptStore {
            PgReceiptStore::load(self.db.db(), Arc::new(FixedClock), self.db.pool.clone())
                .await
                .unwrap()
        }

        fn dup_bars(&self) -> PgDupBarStore {
            PgDupBarStore::new(self.db.pool.clone())
        }

        async fn service(
            &self,
            appends: bool,
        ) -> (
            PgStockService,
            Arc<std::sync::Mutex<Vec<toolaah_ports::NewEvent>>>,
        ) {
            let (ledger, seen) = ledger(appends);
            let svc = PgStockService::load(
                self.db.db(),
                ledger,
                Arc::new(FixedClock),
                self.db.pool.clone(),
            )
            .await
            .unwrap();
            (svc, seen)
        }

        async fn counts(&self) -> (i64, i64) {
            (
                self.db.count("select count(*) from receipt").await,
                self.db.count("select count(*) from bar").await,
            )
        }
    }

    fn row(id: i64, supplier: i64, brand_norm: &str, bar_no: Option<&str>) -> DupBarRow {
        DupBarRow {
            id: BarId::new(id),
            commodity_id: CommodityId::new(1),
            supplier_party_id: PartyId::new(supplier),
            brand: brand_norm.to_string(),
            brand_norm: brand_norm.to_string(),
            bar_no: bar_no.map(str::to_string),
            distinct_of: None,
            version: Version::INITIAL,
        }
    }

    fn kg(e4: i64) -> UnitQty {
        UnitQty::new(Qty::from_e4(e4), "kg")
    }

    // ---- PgReceiptStore -------------------------------------------------------------------

    #[tokio::test]
    async fn commodity_seeded_returns_row() {
        let Some(w) = world("commodity_seeded").await else {
            return;
        };
        let store = w.receipts().await;
        let c = store.commodity(CommodityId::new(w.silver)).unwrap();
        assert_eq!(c.id, CommodityId::new(w.silver));
        assert_eq!(c.code, "silver");
        assert_eq!(c.name, "Silver");
        assert_eq!(c.base_unit, "kg");
        assert_eq!(c.display_dp, Some(4));
        assert_eq!(c.package_name.as_deref(), Some("peti"));
        assert_eq!(c.package_qty, Some(Qty::from_e4(300_000)));
        assert_eq!(c.weight_tolerance, Qty::from_e4(10));
        assert_eq!(c.spot_const_a, None);
        assert!(c.active);
        assert_eq!(c.version, Version::INITIAL);
        let gold = store
            .commodity(CommodityId::new(w.db.commodity_id("gold").await))
            .unwrap();
        assert_eq!(gold.base_unit, "g");
        assert_eq!(gold.weight_tolerance, Qty::from_e4(10_000));
    }

    #[tokio::test]
    async fn commodity_unknown_is_none() {
        let Some(w) = world("commodity_unknown").await else {
            return;
        };
        let store = w.receipts().await;
        assert_eq!(store.commodity(CommodityId::new(999_999)), None);
    }

    #[tokio::test]
    async fn is_received_true_for_saved_bar() {
        let Some(w) = world("is_received_true").await else {
            return;
        };
        w.bar(1, w.sup_a, "ACME", Some("007"), None).await;
        let store = w.receipts().await;
        assert!(
            store
                .is_received(CommodityId::new(w.silver), "007")
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn is_received_false_without_bar() {
        let Some(w) = world("is_received_false").await else {
            return;
        };
        let store = w.receipts().await;
        assert!(
            !store
                .is_received(CommodityId::new(w.silver), "007")
                .await
                .unwrap()
        );
        let gold = w.db.commodity_id("gold").await;
        w.bar(1, w.sup_a, "ACME", Some("007"), None).await;
        assert!(
            !store
                .is_received(CommodityId::new(gold), "007")
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn is_received_bar_no_is_exact() {
        let Some(w) = world("is_received_exact").await else {
            return;
        };
        w.bar(1, w.sup_a, "ACME", Some("007"), None).await;
        let store = w.receipts().await;
        let silver = CommodityId::new(w.silver);
        assert!(!store.is_received(silver, "7").await.unwrap());
        assert!(!store.is_received(silver, " 007").await.unwrap());
        assert!(store.is_received(silver, "007").await.unwrap());
    }

    /// A receipt bar of silver: received `e4` kg against `declared_e4` kg.
    fn rx(bar_no: &str, e4: i64, brand: &str, declared_e4: i64) -> BarIn {
        let mut b = BarIn::new(bar_no, kg(e4));
        b.brand = Some(brand.to_string());
        b.declared_weight = Some(kg(declared_e4));
        b
    }

    fn new_bar(commodity_id: i64, seq: i32, bar_no: &str, brand: &str) -> NewBar {
        NewBar {
            commodity_id: CommodityId::new(commodity_id),
            seq,
            bar_no: bar_no.to_string(),
            weight: Qty::from_e4(10_000_000),
            brand: brand.to_string(),
        }
    }

    /// `trade_id`, `received_at` (unix micros) of one receipt.
    async fn receipt_row(db: &TestDb, id: i64) -> (i64, i64) {
        sqlx::query_as(
            "select trade_id, (extract(epoch from received_at) * 1000000)::bigint from receipt \
             where id = $1",
        )
        .bind(id)
        .fetch_one(&db.pool)
        .await
        .unwrap()
    }

    fn assert_trade_id_validation(err: &Error) {
        assert_eq!(err.code, ErrorCode::Validation, "{err}");
        assert_eq!(err.code.num(), 1001);
        assert_eq!(err.fields.len(), 1, "{err}");
        assert_eq!(err.fields[0].path, "trade_id");
    }

    // D-1 closed by CR-067 (was `context_is_internal_d1`): the context is read from the trade.
    #[tokio::test]
    async fn context_reads_buy_trade_d1() {
        let Some(w) = world("context_d1").await else {
            return;
        };
        let trade = w.db.trade(w.sup_b, w.silver, "buy").await;
        let store = w.receipts().await;
        let before = w.counts().await;
        let got = store.context(&ctx(), TradeId::new(trade)).await.unwrap();
        assert_eq!(
            got,
            ReceiptContext {
                trade_id: TradeId::new(trade),
                commodity_id: CommodityId::new(w.silver),
                first_seq: 1,
            }
        );
        assert_eq!(w.counts().await, before);
    }

    // D-2 closed by CR-067 (was `save_is_internal_d2`): one receipt and its bars in one txn, lot
    // `R<receipt id>`, brand as sent, supplier from the trade.
    #[tokio::test]
    async fn save_writes_receipt_and_bars_d2() {
        let Some(w) = world("save_d2").await else {
            return;
        };
        let trade = w.db.trade(w.sup_b, w.silver, "buy").await;
        let store = w.receipts().await;
        let (receipts, bars) = w.counts().await;
        let receipt = NewReceipt {
            trade_id: TradeId::new(trade),
            bars: SmallVec::from_iter([
                new_bar(w.silver, 1, "B1", " Acme "),
                new_bar(w.silver, 2, "007", "MMTC"),
            ]),
        };
        let id = store.save(receipt).await.unwrap().get();
        assert_eq!(w.counts().await, (receipts + 1, bars + 2));
        assert_eq!(receipt_row(&w.db, id).await, (trade, NOW));
        let lot = format!("R{id}");
        let row = |seq, no: &str, brand: &str| BarRow {
            lot: lot.clone(),
            seq,
            bar_no: Some(no.to_string()),
            weight: 10_000_000,
            commodity_id: w.silver,
            brand: brand.to_string(),
            supplier: w.sup_b,
        };
        assert_eq!(
            w.db.receipt_bars(id).await,
            [row(1, "B1", " Acme "), row(2, "007", "MMTC")]
        );
    }

    #[tokio::test]
    async fn context_unknown_trade_is_1003() {
        let Some(w) = world("context_unknown").await else {
            return;
        };
        let store = w.receipts().await;
        let before = w.counts().await;
        let err = store
            .context(&ctx(), TradeId::new(999_999))
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        assert_eq!(err.code.num(), 1003);
        assert_eq!(w.counts().await, before);
    }

    #[tokio::test]
    async fn context_sell_or_void_trade_is_validation() {
        let Some(w) = world("context_sell").await else {
            return;
        };
        let sell = w.db.trade(w.sup_a, w.silver, "sell").await;
        let void = w.db.trade(w.sup_a, w.silver, "buy").await;
        sqlx::query("update trade set void = true where id = $1")
            .bind(void)
            .execute(&w.db.pool)
            .await
            .unwrap();
        let store = w.receipts().await;
        let before = w.counts().await;
        for trade in [sell, void] {
            let err = store
                .context(&ctx(), TradeId::new(trade))
                .await
                .unwrap_err();
            assert_trade_id_validation(&err);
        }
        assert_eq!(w.counts().await, before);
    }

    #[tokio::test]
    async fn save_unknown_or_sell_trade_writes_nothing() {
        let Some(w) = world("save_not_buy").await else {
            return;
        };
        let sell = w.db.trade(w.sup_a, w.silver, "sell").await;
        let store = w.receipts().await;
        let before = w.counts().await;
        for trade in [999_999, sell] {
            let receipt = NewReceipt {
                trade_id: TradeId::new(trade),
                bars: SmallVec::from_iter([new_bar(w.silver, 1, "B1", "ACME")]),
            };
            let err = store.save(receipt).await.unwrap_err();
            assert_eq!(err.code, ErrorCode::NotFound, "{trade}: {err}");
            assert_eq!(err.code.num(), 1003);
        }
        assert_eq!(w.counts().await, before);
    }

    #[tokio::test]
    async fn save_commodity_changed_writes_nothing() {
        let Some(w) = world("save_commodity").await else {
            return;
        };
        let trade = w.db.trade(w.sup_a, w.silver, "buy").await;
        let gold = w.db.commodity_id("gold").await;
        let store = w.receipts().await;
        let before = w.counts().await;
        let receipt = NewReceipt {
            trade_id: TradeId::new(trade),
            bars: SmallVec::from_iter([new_bar(gold, 1, "B1", "ACME")]),
        };
        let err = store.save(receipt).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::VersionStale, "{err}");
        assert_eq!(w.counts().await, before);
    }

    #[tokio::test]
    async fn save_takes_trade_for_share() {
        let Some(w) = world("save_lock").await else {
            return;
        };
        let trade = w.db.trade(w.sup_a, w.silver, "buy").await;
        let mut other = w.db.connect().await;
        let mut held = sqlx::Connection::begin(&mut other).await.unwrap();
        let holder: i32 = sqlx::query_scalar("select pg_backend_pid()")
            .fetch_one(&mut *held)
            .await
            .unwrap();
        sqlx::query("select id from trade where id = $1 for update")
            .bind(trade)
            .execute(&mut *held)
            .await
            .unwrap();
        let store = w.receipts().await;
        let receipt = NewReceipt {
            trade_id: TradeId::new(trade),
            bars: SmallVec::from_iter([new_bar(w.silver, 1, "B1", "ACME")]),
        };
        let save = tokio::spawn(async move { store.save(receipt).await });
        // The save's first statement waits on the trade row lock held above.
        let blocked = async {
            loop {
                let n: i64 = sqlx::query_scalar(
                    "select count(*) from pg_stat_activity where $1 = any(pg_blocking_pids(pid))",
                )
                .bind(holder)
                .fetch_one(&w.db.pool)
                .await
                .unwrap();
                if n > 0 {
                    break;
                }
                tokio::task::yield_now().await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), blocked)
            .await
            .unwrap();
        assert!(!save.is_finished(), "save must wait for the trade lock");
        assert_eq!(w.counts().await.0, 1);
        held.rollback().await.unwrap();
        save.await.unwrap().unwrap();
        assert_eq!(w.counts().await.0, 2);
    }

    // ---- PgDupBarStore --------------------------------------------------------------------

    #[tokio::test]
    async fn load_for_update_returns_full_row() {
        let Some(w) = world("load_happy").await else {
            return;
        };
        let other = w.bar(1, w.sup_a, "X", Some("1"), None).await;
        let id = w.bar(2, w.sup_a, "  ACME ", Some("007"), Some(other)).await;
        let mut tx = w.db.tx().await;
        let got = w
            .dup_bars()
            .load_for_update(&mut tx, BarId::new(id))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            got,
            DupBarRow {
                id: BarId::new(id),
                commodity_id: CommodityId::new(w.silver),
                supplier_party_id: PartyId::new(w.sup_a),
                brand: "  ACME ".to_string(),
                brand_norm: "acme".to_string(),
                bar_no: Some("007".to_string()),
                distinct_of: Some(BarId::new(other)),
                version: Version::INITIAL,
            }
        );
    }

    #[tokio::test]
    async fn load_for_update_unknown_is_none() {
        let Some(w) = world("load_unknown").await else {
            return;
        };
        let mut tx = w.db.tx().await;
        let got = w
            .dup_bars()
            .load_for_update(&mut tx, BarId::new(999_999))
            .await
            .unwrap();
        assert_eq!(got, None);
    }

    #[tokio::test]
    async fn load_for_update_holds_row_lock() {
        let Some(w) = world("load_lock").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let mut tx = w.db.tx().await;
        w.dup_bars()
            .load_for_update(&mut tx, BarId::new(id))
            .await
            .unwrap()
            .unwrap();

        let mut other = w.db.connect().await;
        let err = sqlx::query("select id from bar where id = $1 for update nowait")
            .bind(id)
            .fetch_optional(&mut other)
            .await
            .unwrap_err();
        let code = err.as_database_error().and_then(|e| e.code()).unwrap();
        assert_eq!(code, "55P03");

        // A dropped sqlx txn rolls back lazily; commit (nothing was written) to end it now.
        tx.commit().await.unwrap();
        let got: Option<i64> =
            sqlx::query_scalar("select id from bar where id = $1 for update nowait")
                .bind(id)
                .fetch_optional(&mut other)
                .await
                .unwrap();
        assert_eq!(got, Some(id));
    }

    #[tokio::test]
    async fn list_matches_same_key_ascending() {
        let Some(w) = world("list_happy").await else {
            return;
        };
        // bar_dup_key_uq allows one null `distinct_of` per key, so the extra same-key bars point at b1.
        let b1 = w.bar(1, w.sup_a, "acme", Some("7"), None).await;
        let b2 = w.bar(2, w.sup_a, " ACME", Some("7"), Some(b1)).await;
        let b3 = w.bar(3, w.sup_a, "Acme ", Some("7"), Some(b1)).await;
        w.bar(4, w.sup_a, "ACME", Some("007"), None).await;
        w.bar(5, w.sup_b, "ACME", Some("7"), None).await;
        w.bar(6, w.sup_a, "OTHER", Some("7"), None).await;
        let store = w.dup_bars();
        let mut tx = w.db.tx().await;
        let target = store
            .load_for_update(&mut tx, BarId::new(b2))
            .await
            .unwrap()
            .unwrap();
        let got: Vec<BarId> = store
            .list_matches(&mut tx, &target)
            .await
            .unwrap()
            .iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(got, vec![BarId::new(b1), BarId::new(b3)]);
        let full = store.list_matches(&mut tx, &target).await.unwrap();
        assert_eq!(full[0].brand, "acme");
        assert_eq!(full[1].brand, "Acme ");
        assert_eq!(full[1].brand_norm, "acme");
        assert_eq!(full[1].distinct_of, Some(BarId::new(b1)));
    }

    #[tokio::test]
    async fn list_matches_no_match_is_empty() {
        let Some(w) = world("list_none").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        w.bar(2, w.sup_a, "ACME", Some("8"), None).await;
        let mut tx = w.db.tx().await;
        let got = w
            .dup_bars()
            .list_matches(&mut tx, &row(id, w.sup_a, "acme", Some("7")))
            .await
            .unwrap();
        assert!(got.is_empty());
    }

    #[tokio::test]
    async fn list_matches_without_bar_no_is_empty() {
        let Some(w) = world("list_null").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", None, None).await;
        w.bar(2, w.sup_a, "ACME", None, None).await;
        let mut tx = w.db.tx().await;
        let got = w
            .dup_bars()
            .list_matches(&mut tx, &row(id, w.sup_a, "acme", None))
            .await
            .unwrap();
        assert!(got.is_empty());
    }

    #[tokio::test]
    async fn set_distinct_of_writes_row() {
        let Some(w) = world("set_happy").await else {
            return;
        };
        let b1 = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let b2 = w.bar(2, w.sup_b, "ACME", Some("7"), None).await;
        let mut tx = w.db.tx().await;
        let done = w
            .dup_bars()
            .set_distinct_of(
                &mut tx,
                BarId::new(b2),
                BarId::new(b1),
                Version::INITIAL,
                Version::new(2),
                UtcTime::from_unix_micros(NOW),
            )
            .await
            .unwrap();
        assert!(done);
        tx.commit().await.unwrap();
        let s = w.db.bar_state(b2).await;
        assert_eq!(s.distinct_of, Some(b1));
        assert_eq!(s.version, 2);
        assert_eq!(s.updated_at, NOW);
    }

    #[tokio::test]
    async fn set_distinct_of_stale_is_false() {
        let Some(w) = world("set_stale").await else {
            return;
        };
        let b1 = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let b2 = w.bar(2, w.sup_b, "ACME", Some("7"), None).await;
        let before = w.db.bar_state(b2).await;
        let mut tx = w.db.tx().await;
        let done = w
            .dup_bars()
            .set_distinct_of(
                &mut tx,
                BarId::new(b2),
                BarId::new(b1),
                Version::new(5),
                Version::new(6),
                UtcTime::from_unix_micros(NOW),
            )
            .await
            .unwrap();
        assert!(!done);
        tx.commit().await.unwrap();
        let after = w.db.bar_state(b2).await;
        assert_eq!(after.distinct_of, None);
        assert_eq!(after.version, 1);
        assert_eq!(after, before);
    }

    #[tokio::test]
    async fn set_distinct_of_unknown_is_false() {
        let Some(w) = world("set_unknown").await else {
            return;
        };
        let b1 = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let mut tx = w.db.tx().await;
        let done = w
            .dup_bars()
            .set_distinct_of(
                &mut tx,
                BarId::new(999_999),
                BarId::new(b1),
                Version::INITIAL,
                Version::new(2),
                UtcTime::from_unix_micros(NOW),
            )
            .await
            .unwrap();
        assert!(!done);
    }

    // ---- PgStockService -------------------------------------------------------------------

    #[tokio::test]
    async fn patch_bar_updates_row_and_appends() {
        let Some(w) = world("patch_happy").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let (svc, seen) = w.service(true).await;
        let mut patch = BarPatch::default();
        patch.bar_no = Some(" B-9 ".to_string());
        patch.weight = Some(kg(10_000_010));
        let got = svc
            .patch_bar(&ctx(), BarId::new(id), Version::INITIAL, patch)
            .await
            .unwrap();
        assert_eq!(
            got,
            Bar::new(BarId::new(id), " B-9 ", kg(10_000_010), Version::new(2))
        );
        let s = w.db.bar_state(id).await;
        assert_eq!(s.bar_no.as_deref(), Some(" B-9 "));
        assert_eq!(s.weight, 10_000_010);
        assert_eq!(s.version, 2);
        assert_eq!(s.updated_at, NOW);

        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert_eq!(ev.action, "bar.patch");
        assert_eq!(ev.object_type, "bar");
        assert_eq!(ev.object_id, id.to_string());
        assert_eq!(ev.version, Version::new(2));
        assert_eq!(ev.at, UtcTime::from_unix_micros(NOW));
        assert_eq!(ev.msg_id.as_deref(), Some("wamid.u2-00c"));
        assert_eq!(
            ev.before.as_deref(),
            Some(r#"{"bar_no":"7","weight":10000000}"#)
        );
        assert_eq!(
            ev.after.as_deref(),
            Some(r#"{"bar_no":" B-9 ","weight":10000010}"#)
        );
    }

    #[tokio::test]
    async fn patch_bar_one_field_keeps_the_other() {
        let Some(w) = world("patch_one").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("007"), None).await;
        let (svc, seen) = w.service(true).await;
        let mut patch = BarPatch::default();
        patch.weight = Some(kg(9_999_990));
        let got = svc
            .patch_bar(&ctx(), BarId::new(id), Version::INITIAL, patch)
            .await
            .unwrap();
        assert_eq!(got.bar_no, "007");
        let s = w.db.bar_state(id).await;
        assert_eq!(s.bar_no.as_deref(), Some("007"));
        assert_eq!(s.weight, 9_999_990);
        let events = seen.lock().unwrap();
        assert_eq!(events[0].before.as_deref(), Some(r#"{"weight":10000000}"#));
        assert_eq!(events[0].after.as_deref(), Some(r#"{"weight":9999990}"#));
    }

    #[tokio::test]
    async fn patch_bar_stale_is_2001() {
        let Some(w) = world("patch_stale").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let before = w.db.bar_state(id).await;
        let (svc, _) = w.service(false).await;
        let mut patch = BarPatch::default();
        patch.bar_no = Some("8".to_string());
        let err = svc
            .patch_bar(&ctx(), BarId::new(id), Version::new(3), patch)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::VersionStale);
        assert_eq!(err.code.num(), 2001);
        assert_eq!(w.db.bar_state(id).await, before);
    }

    #[tokio::test]
    async fn patch_bar_unknown_is_1003() {
        let Some(w) = world("patch_unknown").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let before = w.db.bar_state(id).await;
        let (svc, _) = w.service(false).await;
        let mut patch = BarPatch::default();
        patch.bar_no = Some("8".to_string());
        let err = svc
            .patch_bar(&ctx(), BarId::new(999_999), Version::INITIAL, patch)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        assert_eq!(err.code.num(), 1003);
        assert_eq!(w.db.bar_state(id).await, before);
    }

    #[tokio::test]
    async fn patch_bar_allocated_is_2003() {
        let Some(w) = world("patch_allocated").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        w.db.allocate(id, w.rcpt, "COMMITTED").await;
        let before = w.db.bar_state(id).await;
        let (svc, _) = w.service(false).await;
        let mut patch = BarPatch::default();
        patch.bar_no = Some("8".to_string());
        let err = svc
            .patch_bar(&ctx(), BarId::new(id), Version::INITIAL, patch)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BarAllocated);
        assert_eq!(err.code.num(), 2003);
        assert_eq!(w.db.bar_state(id).await, before);
    }

    #[tokio::test]
    async fn patch_bar_reversed_allocation_is_not_live() {
        let Some(w) = world("patch_reversed").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        w.db.allocate(id, w.rcpt, "REVERSED").await;
        let (svc, _) = w.service(true).await;
        let mut patch = BarPatch::default();
        patch.bar_no = Some("8".to_string());
        let got = svc
            .patch_bar(&ctx(), BarId::new(id), Version::INITIAL, patch)
            .await
            .unwrap();
        assert_eq!(got.version, Version::new(2));
    }

    #[tokio::test]
    async fn patch_bar_weight_over_tolerance() {
        let Some(w) = world("patch_tolerance").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let before = w.db.bar_state(id).await;
        let (svc, _) = w.service(false).await;
        let mut patch = BarPatch::default();
        patch.weight = Some(kg(10_000_011));
        let err = svc
            .patch_bar(&ctx(), BarId::new(id), Version::INITIAL, patch)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::WeightTolerance);
        assert_eq!(w.db.bar_state(id).await, before);
    }

    #[tokio::test]
    async fn patch_bar_weight_wrong_unit_is_validation() {
        let Some(w) = world("patch_unit").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let before = w.db.bar_state(id).await;
        let (svc, _) = w.service(false).await;
        let mut patch = BarPatch::default();
        patch.weight = Some(UnitQty::new(Qty::from_e4(10_000_000), "g"));
        let err = svc
            .patch_bar(&ctx(), BarId::new(id), Version::INITIAL, patch)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "weight");
        assert_eq!(w.db.bar_state(id).await, before);
    }

    #[tokio::test]
    async fn patch_bar_blank_bar_no_is_validation() {
        let Some(w) = world("patch_blank").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let before = w.db.bar_state(id).await;
        let (svc, _) = w.service(false).await;
        let mut patch = BarPatch::default();
        patch.bar_no = Some("  ".to_string());
        let err = svc
            .patch_bar(&ctx(), BarId::new(id), Version::INITIAL, patch)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.fields[0].path, "bar_no");
        assert_eq!(w.db.bar_state(id).await, before);
    }

    #[tokio::test]
    async fn patch_bar_empty_patch_is_1001() {
        let Some(w) = world("patch_empty").await else {
            return;
        };
        let id = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let before = w.db.bar_state(id).await;
        let (svc, _) = w.service(false).await;
        let err = svc
            .patch_bar(
                &ctx(),
                BarId::new(id),
                Version::INITIAL,
                BarPatch::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        assert_eq!(err.code.num(), 1001);
        assert_eq!(w.db.bar_state(id).await, before);
    }

    #[tokio::test]
    async fn tolerance_through_service() {
        let Some(w) = world("svc_tolerance").await else {
            return;
        };
        let (svc, _) = w.service(false).await;
        let silver = CommodityId::new(w.silver);
        assert!(svc.tolerance(silver, &kg(10)).is_ok());
        let err = svc.tolerance(silver, &kg(11)).unwrap_err();
        assert_eq!(err.code, ErrorCode::WeightTolerance);
    }

    #[tokio::test]
    async fn dup_bar_marks_distinct_end_to_end() {
        let Some(w) = world("dup_bar_e2e").await else {
            return;
        };
        let b1 = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let b2 = w.bar(2, w.sup_a, " acme", Some("7"), Some(b1)).await;
        let (svc, seen) = w.service(true).await;
        svc.dup_bar(
            &ctx(),
            BarId::new(b1),
            vec![BarIn::new("7", kg(10_000_000))],
        )
        .await
        .unwrap();
        let s = w.db.bar_state(b1).await;
        assert_eq!(s.distinct_of, Some(b2));
        assert_eq!(s.version, 2);
        assert_eq!(s.updated_at, NOW);
        let events = seen.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, "bar.distinct");
    }

    // AC 1/2: a receipt through the service on a fresh schema.
    #[tokio::test]
    async fn receipt_creates_rows_through_service() {
        let Some(w) = world("svc_receipt").await else {
            return;
        };
        let trade = w.db.trade(w.sup_b, w.silver, "buy").await;
        let (svc, _) = w.service(false).await;
        let (receipts, bars) = w.counts().await;
        let id = svc
            .receipt(
                &ctx(),
                TradeId::new(trade),
                vec![
                    rx("S-2", 10_000_005, " Acme ", 10_000_000),
                    rx("007", 9_999_990, "ACME", 10_000_000),
                ],
            )
            .await
            .unwrap()
            .get();
        assert_eq!(w.counts().await, (receipts + 1, bars + 2));
        let n: i64 = sqlx::query_scalar("select count(*) from receipt where trade_id = $1")
            .bind(trade)
            .fetch_one(&w.db.pool)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(receipt_row(&w.db, id).await, (trade, NOW));
        let lot = format!("R{id}");
        assert_eq!(
            w.db.receipt_bars(id).await,
            [
                BarRow {
                    lot: lot.clone(),
                    seq: 1,
                    bar_no: Some("S-2".to_string()),
                    weight: 10_000_005,
                    commodity_id: w.silver,
                    brand: " Acme ".to_string(),
                    supplier: w.sup_b,
                },
                BarRow {
                    lot,
                    seq: 2,
                    bar_no: Some("007".to_string()),
                    weight: 9_999_990,
                    commodity_id: w.silver,
                    brand: "ACME".to_string(),
                    supplier: w.sup_b,
                },
            ]
        );
        let counterparty: i64 =
            sqlx::query_scalar("select counterparty_id from trade where id = $1")
                .bind(trade)
                .fetch_one(&w.db.pool)
                .await
                .unwrap();
        assert_eq!(counterparty, w.sup_b);
    }

    // AC 3: a bar on bar_dup_key_uq (same supplier, brand_norm, bar_no) rolls the whole receipt back.
    #[tokio::test]
    async fn receipt_duplicate_key_writes_nothing() {
        let Some(w) = world("svc_dup_key").await else {
            return;
        };
        w.bar(1, w.sup_a, "ACME", Some("007"), None).await;
        let trade = w.db.trade(w.sup_a, w.silver, "buy").await;
        let (svc, _) = w.service(false).await;
        let before = w.counts().await;
        let err = svc
            .receipt(
                &ctx(),
                TradeId::new(trade),
                vec![
                    rx("NEW-1", 10_000_000, "ACME", 10_000_000),
                    rx("007", 10_000_000, " acme ", 10_000_000),
                ],
            )
            .await
            .unwrap_err();
        // D-3: the 23505 still surfaces untyped; the detail names the index.
        assert!(err.detail.contains("bar_dup_key_uq"), "{err}");
        assert_eq!(w.counts().await, before);
    }

    // AC 4: unknown and sell trades through the service write nothing.
    #[tokio::test]
    async fn receipt_unknown_or_sell_trade_through_service() {
        let Some(w) = world("svc_not_buy").await else {
            return;
        };
        let sell = w.db.trade(w.sup_a, w.silver, "sell").await;
        let (svc, _) = w.service(false).await;
        let before = w.counts().await;
        let bars = || vec![rx("S-1", 10_000_000, "ACME", 10_000_000)];
        let err = svc
            .receipt(&ctx(), TradeId::new(999_999), bars())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
        assert_eq!(err.code.num(), 1003);
        let err = svc
            .receipt(&ctx(), TradeId::new(sell), bars())
            .await
            .unwrap_err();
        assert_trade_id_validation(&err);
        assert_eq!(w.counts().await, before);
    }

    // ---- LazyPgStockService ---------------------------------------------------------------

    fn lazy(pool: sqlx::PgPool) -> LazyPgStockService {
        let (ledger, _) = ledger(false);
        LazyPgStockService::new(db_on(pool.clone()), ledger, Arc::new(FixedClock), pool)
    }

    fn assert_busy(r: Result<(), Error>) {
        let err = r.unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy, "{err}");
        assert_eq!(err.code.num(), 3004);
    }

    // AC 6: the constructor runs no query, so it succeeds against a target nothing listens on.
    #[tokio::test]
    async fn lazy_new_runs_no_query_unreachable() {
        let opts = PgConnectOptions::new()
            .host("127.0.0.1")
            .port(1)
            .username("nobody")
            .database("nowhere");
        let pool = PgPoolOptions::new()
            .acquire_timeout(Duration::from_secs(2))
            .connect_lazy_with(opts);
        let svc = lazy(pool);
        assert_busy(svc.tolerance(CommodityId::new(1), &kg(0)));
        let err = svc
            .receipt(
                &ctx(),
                TradeId::new(1),
                vec![rx("S-1", 10_000_000, "ACME", 10_000_000)],
            )
            .await;
        assert!(err.is_err(), "{err:?}");
        assert_busy(svc.tolerance(CommodityId::new(1), &kg(0)));
    }

    // AC 6: a failed first load is not cached; once the schema is valid the next call loads.
    #[tokio::test]
    async fn lazy_load_failure_is_retried() {
        let Some(opts) = empty_schema("lazy_retry").await else {
            return;
        };
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_lazy_with(opts.clone());
        let svc = lazy(pool.clone());
        assert_busy(svc.tolerance(CommodityId::new(1), &kg(0)));
        let bars = || vec![rx("S-1", 10_000_000, "ACME", 10_000_000)];
        let err = svc
            .receipt(&ctx(), TradeId::new(1), bars())
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal, "{err}");
        assert_busy(svc.tolerance(CommodityId::new(1), &kg(0)));

        migrate(&opts).await;
        let db = TestDb { pool, opts };
        let silver = db.commodity_id("silver").await;
        let party = db.party("SUP-L").await;
        let trade = db.trade(party, silver, "buy").await;
        let id = svc
            .receipt(&ctx(), TradeId::new(trade), bars())
            .await
            .unwrap();
        assert_eq!(id, ReceiptId::new(1));
        assert_eq!(db.receipt_bars(1).await.len(), 1);
        let silver = CommodityId::new(silver);
        assert!(svc.tolerance(silver, &kg(10)).is_ok());
        assert_eq!(
            svc.tolerance(silver, &kg(11)).unwrap_err().code,
            ErrorCode::WeightTolerance
        );
    }

    #[tokio::test]
    async fn lazy_delegates_dup_bar_and_patch_bar() {
        let Some(w) = world("lazy_delegates").await else {
            return;
        };
        let b1 = w.bar(1, w.sup_a, "ACME", Some("7"), None).await;
        let b2 = w.bar(2, w.sup_a, " acme", Some("7"), Some(b1)).await;
        let (ledger, seen) = ledger(true);
        let svc =
            LazyPgStockService::new(w.db.db(), ledger, Arc::new(FixedClock), w.db.pool.clone());
        svc.dup_bar(
            &ctx(),
            BarId::new(b1),
            vec![BarIn::new("7", kg(10_000_000))],
        )
        .await
        .unwrap();
        assert_eq!(w.db.bar_state(b1).await.distinct_of, Some(b2));
        let mut patch = BarPatch::default();
        patch.bar_no = Some("8".to_string());
        let got = svc
            .patch_bar(&ctx(), BarId::new(b2), Version::INITIAL, patch)
            .await
            .unwrap();
        assert_eq!(got.bar_no, "8");
        assert_eq!(seen.lock().unwrap().len(), 2);
    }

    // AC 7.
    #[test]
    fn port_contract_arc_dyn_lazy_stock_service() {
        let erase: fn(LazyPgStockService) -> Arc<dyn StockService + Send + Sync> =
            |svc| Arc::new(svc);
        let _ = erase;
    }

    #[test]
    fn port_contract_arc_dyn_stock_service() {
        let erase: fn(PgStockService) -> Arc<dyn StockService + Send + Sync> = |svc| Arc::new(svc);
        let _ = erase;
    }

    #[tokio::test]
    async fn port_contract_arc_dyn_on_db() {
        let Some(w) = world("port_contract").await else {
            return;
        };
        let (svc, _) = w.service(false).await;
        let port: Arc<dyn StockService + Send + Sync> = Arc::new(svc);
        let err = port
            .patch_bar(
                &ctx(),
                BarId::new(999_999),
                Version::INITIAL,
                BarPatch::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
    }
}
