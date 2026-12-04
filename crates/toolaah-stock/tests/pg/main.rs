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
    use toolaah_ports::{Bar, BarIn, BarPatch, ErrorCode, StockService, UnitQty, UtcTime};
    use toolaah_stock::dup_bar::{DupBarRow, DupBarStore};
    use toolaah_stock::pg::{PgDupBarStore, PgReceiptStore, PgStockService};
    use toolaah_stock::receipt::{NewBar, NewReceipt, ReceiptStore};
    use toolaah_types::{BarId, CommodityId, PartyId, Qty, TradeId, Version};

    use crate::support::{FixedClock, NOW, NewBarRow, TestDb, ctx, ledger, test_db};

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
            PgReceiptStore::load(self.db.pool.clone()).await.unwrap()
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

    #[tokio::test]
    async fn context_is_internal_d1() {
        let Some(w) = world("context_internal").await else {
            return;
        };
        let store = w.receipts().await;
        let before = w.counts().await;
        let err = store.context(&ctx(), 2).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        assert!(err.detail.contains("D-1"), "{}", err.detail);
        assert_eq!(w.counts().await, before);
    }

    #[tokio::test]
    async fn save_is_internal_d2() {
        let Some(w) = world("save_internal").await else {
            return;
        };
        let store = w.receipts().await;
        let before = w.counts().await;
        let receipt = NewReceipt {
            trade_id: TradeId::new(1),
            bars: SmallVec::from_iter([NewBar {
                commodity_id: CommodityId::new(w.silver),
                lot: "L9".to_string(),
                seq: 1,
                bar_no: "B1".to_string(),
                weight: Qty::from_e4(10_000_000),
            }]),
        };
        let err = store.save(receipt).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal);
        assert!(err.detail.contains("D-2"), "{}", err.detail);
        assert_eq!(w.counts().await, before);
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
