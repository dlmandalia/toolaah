#![cfg(feature = "postgres")]
// CR-085 DB-backed tests for the M06 `PgUnits` loader (compose.test.yml `db` profile; run with
// `--features postgres`). Tests that need a database skip when `TOOLAAH_TEST_DB_URL` is unset.
// Full names are `pg::<name>`.

mod support;

mod pg {
    // The Error shape is fixed (04-lld/00-error-codes §1).
    #![allow(clippy::result_large_err)]

    use std::sync::Arc;
    use std::time::Duration;

    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use toolaah_commodity::pg::PgUnits;
    use toolaah_commodity::units::{CommodityUnits, UnitRow};
    use toolaah_ports::{Commodity, Error, ErrorCode, UnitQty, Units};
    use toolaah_types::{CommodityId, Qty, UnitFactor, Version};

    use crate::support::{commodity_id, empty_schema, test_db};

    /// sql/0001 `unit` rows: `g` 10000, `kg` 10000000 (1e-4 g); as `tests/units/units_fixtures.rs`.
    fn unit_rows() -> Vec<UnitRow> {
        vec![
            UnitRow::new("g", UnitFactor::new(10_000).unwrap()),
            UnitRow::new("kg", UnitFactor::new(10_000_000).unwrap()),
        ]
    }

    /// sql/0001 `commodity` rows with `gold` on `gold_base`; as `tests/units/units_fixtures.rs`.
    fn commodity_rows(gold_base: &str) -> Vec<Commodity> {
        let mut silver = Commodity::new(
            CommodityId::new(1),
            "silver",
            "Silver",
            "kg",
            Qty::from_e4(10),
            true,
            Version::INITIAL,
        );
        silver.display_dp = Some(4);
        silver.package_name = Some("peti".to_string());
        silver.package_qty = Some(Qty::from_e4(300_000));
        let gold = Commodity::new(
            CommodityId::new(2),
            "gold",
            "Gold",
            gold_base,
            Qty::from_e4(10_000),
            true,
            Version::INITIAL,
        );
        vec![silver, gold]
    }

    fn g(e4: i64) -> UnitQty {
        UnitQty::new(Qty::from_e4(e4), "g")
    }

    fn kg(e4: i64) -> UnitQty {
        UnitQty::new(Qty::from_e4(e4), "kg")
    }

    fn assert_busy<T: std::fmt::Debug>(r: Result<T, Error>) {
        let err = r.unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy, "{err}");
        assert_eq!(err.code.num(), 3004, "{err}");
    }

    fn assert_lookups_busy(units: &PgUnits) {
        assert_busy(units.commodity(CommodityId::new(1)));
        assert_busy(units.convert(&kg(10_000), "g"));
    }

    // AC 1: the loaded snapshot equals the hand-built 0001 seed and answers identically.
    #[tokio::test]
    async fn load_matches_seed_snapshot() {
        let Some(db) = test_db("load_matches_seed").await else {
            return;
        };
        let pool = db.pool().await;
        let units = PgUnits::new(pool.clone());
        units.load().await.unwrap();
        let expected = CommodityUnits::new(unit_rows(), commodity_rows("g"), vec![]).unwrap();
        assert_eq!(*units.snapshot().unwrap(), expected);

        let loaded: &dyn Units = &units;
        let seed: &dyn Units = &expected;
        for id in [1, 2] {
            let id = CommodityId::new(id);
            assert_eq!(loaded.commodity(id).unwrap(), seed.commodity(id).unwrap());
        }
        let missing = CommodityId::new(999);
        let (a, b) = (
            loaded.commodity(missing).unwrap_err(),
            seed.commodity(missing).unwrap_err(),
        );
        assert_eq!(a.code, ErrorCode::NotFound, "{a}");
        assert_eq!(a, b);
        assert_eq!(
            loaded.convert(&kg(10_000), "g").unwrap(),
            Qty::from_e4(10_000_000)
        );
        assert_eq!(
            seed.convert(&kg(10_000), "g").unwrap(),
            Qty::from_e4(10_000_000)
        );
        let (a, b) = (
            loaded.convert(&g(1), "kg").unwrap_err(),
            seed.convert(&g(1), "kg").unwrap_err(),
        );
        assert_eq!(a.code, ErrorCode::Validation, "{a}");
        assert_eq!(a, b);
        let (a, b) = (
            loaded.convert(&g(1), "oz").unwrap_err(),
            seed.convert(&g(1), "oz").unwrap_err(),
        );
        assert_eq!(a.code, ErrorCode::Validation, "{a}");
        assert_eq!(a, b);
        db.drop_schema(pool).await;
    }

    // AC 2: the `lock_trade` lookup resolves `base_unit` through `Arc<dyn Units>`.
    #[tokio::test]
    async fn loaded_snapshot_resolves_base_unit() {
        let Some(db) = test_db("base_unit").await else {
            return;
        };
        let pool = db.pool().await;
        let silver = CommodityId::new(commodity_id(&pool, "silver").await);
        let gold = CommodityId::new(commodity_id(&pool, "gold").await);
        let pg = PgUnits::new(pool.clone());
        pg.load().await.unwrap();
        let units: Arc<dyn Units> = Arc::new(pg);
        assert_eq!(units.commodity(silver).unwrap().base_unit, "kg");
        assert_eq!(units.commodity(gold).unwrap().base_unit, "g");
        db.drop_schema(pool).await;
    }

    // AC 3: construction and pre-load lookups open no connection.
    #[tokio::test]
    async fn new_opens_no_connection() {
        let Some(db) = test_db("new_no_conn").await else {
            return;
        };
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_lazy_with(db.opts.clone());
        let units = PgUnits::new(pool.clone());
        assert_eq!(pool.size(), 0);
        assert_lookups_busy(&units);
        assert_eq!(pool.size(), 0);
        db.drop_schema(pool).await;
    }

    // AC 3: no database needed; an unreachable pool fails only at `load`.
    #[tokio::test]
    async fn new_runs_no_query_unreachable() {
        let opts = PgConnectOptions::new()
            .host("127.0.0.1")
            .port(1)
            .username("nobody")
            .database("nowhere");
        let pool = PgPoolOptions::new()
            .acquire_timeout(Duration::from_secs(2))
            .connect_lazy_with(opts);
        let units = PgUnits::new(pool);
        assert_lookups_busy(&units);
        let err = units.load().await;
        assert!(err.is_err(), "{err:?}");
        assert!(units.snapshot().is_none());
        assert_lookups_busy(&units);
    }

    // AC 4: a failed load is not kept; once the schema is migrated the next load succeeds.
    #[tokio::test]
    async fn load_failure_is_retried() {
        let Some(db) = empty_schema("load_retry").await else {
            return;
        };
        let pool = db.pool().await;
        let units = PgUnits::new(pool.clone());
        let err = units.load().await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Internal, "{err}");
        assert!(units.snapshot().is_none());
        assert_lookups_busy(&units);

        db.migrate().await;
        units.load().await.unwrap();
        let silver = CommodityId::new(commodity_id(&pool, "silver").await);
        assert_eq!(units.commodity(silver).unwrap().code, "silver");
        db.drop_schema(pool).await;
    }

    // AC 5: a second load keeps the first snapshot.
    #[tokio::test]
    async fn second_load_is_noop() {
        let Some(db) = test_db("second_load").await else {
            return;
        };
        let pool = db.pool().await;
        let units = PgUnits::new(pool.clone());
        units.load().await.unwrap();
        let before = units.snapshot().unwrap();
        units.load().await.unwrap();
        let after = units.snapshot().unwrap();
        assert!(Arc::ptr_eq(&before, &after));
        db.drop_schema(pool).await;
    }

    // AC 6: `PgUnits` fits the `Arc<dyn Units>` slots of the consumers.
    #[test]
    fn port_contract_arc_dyn_units() {
        let erase: fn(PgUnits) -> Arc<dyn Units + Send + Sync> = |units| Arc::new(units);
        let _ = erase;
    }
}
