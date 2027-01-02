//! U1.1 M01 integration tests: `PgDb` against the port, mocks and the `compose.test.yml` db stack
//! (04-lld/00-contracts-db-ledger.md §3), or a standalone PG16 run single_node when no standby URL
//! is set; the quorum-loss cases stay vps. DB tests skip when `TOOLAAH_TEST_DB_URL` is unset
//! (fails under `TOOLAAH_REQUIRE_PG=1`).
#![allow(clippy::result_large_err)]

#[path = "../support/require_pg.rs"]
mod require_pg;

mod db {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::time::Duration;

    use sqlx::{AssertSqlSafe, Connection, PgConnection};
    use toolaah_db::db::{DbConfig, PgDb, TxOpts};
    use toolaah_ports::{
        Clock, Db, Error, ErrorCode, IstDate, MockDb, MockTx, Mono, Param, Tx, UtcTime,
    };

    /// Real-time test clock on tokio's timer; production uses `toolaah_clock::SystemClock`.
    struct TestClock {
        origin: tokio::time::Instant,
    }

    impl TestClock {
        fn shared() -> Arc<dyn Clock> {
            Arc::new(TestClock {
                origin: tokio::time::Instant::now(),
            })
        }
    }

    impl Clock for TestClock {
        fn now_utc(&self) -> UtcTime {
            UtcTime::from_unix_micros(0)
        }

        fn today_ist(&self) -> IstDate {
            IstDate::from_utc(self.now_utc())
        }

        fn monotonic(&self) -> Mono {
            Mono::from_duration(self.origin.elapsed())
        }

        fn sleep_until(
            &self,
            deadline: Mono,
        ) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
            let at = self.origin + deadline.as_duration();
            Box::pin(tokio::time::sleep_until(at))
        }
    }

    struct Env {
        url: String,
        standby_url: Option<String>,
        standby_name: String,
    }

    fn env() -> Option<Env> {
        match std::env::var("TOOLAAH_TEST_DB_URL") {
            Ok(url) if !url.is_empty() => Some(Env {
                url,
                standby_url: std::env::var("TOOLAAH_TEST_DB_STANDBY_URL")
                    .ok()
                    .filter(|s| !s.is_empty()),
                standby_name: std::env::var("TOOLAAH_TEST_DB_STANDBY_NAME")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "vps".to_owned()),
            }),
            _ => {
                crate::require_pg::skip("SKIP db: TOOLAAH_TEST_DB_URL unset");
                None
            }
        }
    }

    /// With a standby configured (the `compose.test.yml` pair) this is vps (`DbConfig::new`);
    /// on a standalone PG16 it is single_node (`standbys_needed = 0`), as in the PC-only product.
    fn config(env: &Env) -> DbConfig {
        let mut cfg = DbConfig::new(env.url.clone());
        cfg.standby_name = env.standby_name.clone();
        if env.standby_url.is_none() {
            cfg.standbys_needed = 0;
        }
        cfg
    }

    /// Scratch table owned by one test; dropped at the end so tests need no migrations.
    struct Scratch {
        conn: PgConnection,
        table: String,
    }

    impl Scratch {
        async fn create(url: &str, name: &str) -> Scratch {
            let mut conn = PgConnection::connect(url).await.unwrap();
            let table = format!("u1_1_{name}_{}", std::process::id());
            sqlx::raw_sql(AssertSqlSafe(format!(
                "DROP TABLE IF EXISTS {table}; CREATE TABLE {table} (id bigint PRIMARY KEY, v text)"
            )))
            .execute(&mut conn)
            .await
            .unwrap();
            Scratch { conn, table }
        }

        async fn count(&mut self) -> i64 {
            sqlx::query_scalar(AssertSqlSafe(format!(
                "SELECT count(*) FROM {}",
                self.table
            )))
            .fetch_one(&mut self.conn)
            .await
            .unwrap()
        }

        fn insert_sql(&self) -> &'static str {
            Box::leak(
                format!("INSERT INTO {} (id, v) VALUES ($1, $2)", self.table).into_boxed_str(),
            )
        }

        fn count_sql(&self) -> &'static str {
            Box::leak(format!("SELECT count(*) FROM {}", self.table).into_boxed_str())
        }

        async fn drop_table(mut self) {
            sqlx::raw_sql(AssertSqlSafe(format!(
                "DROP TABLE IF EXISTS {}",
                self.table
            )))
            .execute(&mut self.conn)
            .await
            .unwrap();
        }
    }

    fn text(s: &'static str) -> Param {
        Param::Text(s.into())
    }

    fn code<T>(r: Result<T, Error>) -> ErrorCode {
        match r {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.code,
        }
    }

    /// A caller written against the port only, as later modules are.
    async fn save(db: &dyn Db) -> Result<(), Error> {
        let tx = db.tx().await?;
        tx.commit().await
    }

    #[test]
    fn db_implements_port_compiles() {
        fn as_port(db: PgDb) -> Arc<dyn Db> {
            Arc::new(db)
        }
        let _ = as_port;
    }

    #[tokio::test]
    async fn db_implements_port_against_mock() {
        // Commit OK.
        let mut db = MockDb::new();
        db.expect_tx().times(1).returning(|| {
            let mut tx = MockTx::new();
            tx.expect_commit().times(1).returning(|| Ok(()));
            Ok(Box::new(tx))
        });
        assert!(save(&db).await.is_ok());

        // Quorum lost before BEGIN: no Tx is handed out.
        let mut db = MockDb::new();
        db.expect_tx()
            .times(1)
            .returning(|| Err(Error::new(ErrorCode::QuorumLost, "vps not streaming")));
        assert_eq!(code(save(&db).await), ErrorCode::QuorumLost);

        // COMMIT outcome unknown at the deadline.
        let mut db = MockDb::new();
        db.expect_tx().times(1).returning(|| {
            let mut tx = MockTx::new();
            tx.expect_commit()
                .times(1)
                .returning(|| Err(Error::new(ErrorCode::Held, "commit outcome unknown")));
            Ok(Box::new(tx))
        });
        assert_eq!(code(save(&db).await), ErrorCode::Held);
    }

    #[tokio::test]
    async fn at_nfr_8_a() {
        let Some(env) = env() else { return };
        let mut scratch = Scratch::create(&env.url, "nfr8").await;
        let insert = scratch.insert_sql();
        let clock = TestClock::shared();

        // Committed through the port (`Box<dyn Tx>`, CR-008): the row is readable on the sync standby.
        let db = PgDb::new(config(&env), clock.clone()).unwrap();
        let mut tx = db.tx().await.unwrap();
        assert_eq!(
            tx.execute(insert, &[Param::I64(1), text("a")])
                .await
                .unwrap(),
            1
        );
        tx.commit().await.unwrap();
        assert_eq!(scratch.count().await, 1);
        let mut tx = db.tx().await.unwrap();
        assert_eq!(
            tx.fetch_i64(scratch.count_sql(), &[]).await.unwrap(),
            Some(1)
        );
        drop(tx);
        if let Some(standby) = &env.standby_url {
            let mut sb = PgConnection::connect(standby).await.unwrap();
            let n: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
                "SELECT count(*) FROM {} WHERE id = 1",
                scratch.table
            )))
            .fetch_one(&mut sb)
            .await
            .unwrap();
            assert_eq!(n, 1, "committed row is on the sync standby");
        }

        // Standby name not replicating: QUORUM_LOST before BEGIN, nothing written.
        let mut lost = config(&env);
        lost.standby_name = "not_a_standby".to_owned();
        lost.standbys_needed = 1;
        let db = PgDb::new(lost, clock).unwrap();
        assert_eq!(
            db.quorum_probe().await.err().map(|e| e.code),
            Some(ErrorCode::QuorumLost)
        );
        assert_eq!(code(db.tx().await), ErrorCode::QuorumLost);
        assert_eq!(scratch.count().await, 1);
        scratch.drop_table().await;
    }

    #[tokio::test]
    async fn at_nfr_18_a() {
        let Some(env) = env() else { return };
        let mut scratch = Scratch::create(&env.url, "nfr18").await;
        let insert = scratch.insert_sql();
        let db = PgDb::new(config(&env), TestClock::shared()).unwrap();

        // Dropped without commit: rolled back.
        let mut tx = db.begin_with(db.default_opts()).await.unwrap();
        for id in 1..=3 {
            tx.execute(insert, &[Param::I64(id), text("x")])
                .await
                .unwrap();
        }
        drop(tx);
        assert_eq!(scratch.count().await, 0);

        // Statement error mid-write: nothing it wrote is ever committed.
        let mut tx = db.begin_with(db.default_opts()).await.unwrap();
        tx.execute(insert, &[Param::I64(1), text("x")])
            .await
            .unwrap();
        let dup = tx.execute(insert, &[Param::I64(1), text("y")]).await;
        assert_eq!(code(dup), ErrorCode::Internal);
        assert!(Box::new(tx).commit().await.is_err());
        assert_eq!(scratch.count().await, 0);
        scratch.drop_table().await;
    }

    #[tokio::test]
    async fn db_errors_typed_zero_writes() {
        let Some(env) = env() else { return };
        let mut scratch = Scratch::create(&env.url, "errs").await;
        let insert = scratch.insert_sql();
        let clock = TestClock::shared();

        // DEADLINE: the deadline has already passed; no BEGIN.
        let db = PgDb::new(config(&env), clock.clone()).unwrap();
        let past = TxOpts {
            deadline: Mono::from_duration(Duration::ZERO),
            acquire_timeout: Duration::from_millis(250),
        };
        assert_eq!(code(db.begin_with(past).await), ErrorCode::Deadline);
        assert_eq!(scratch.count().await, 0);

        // QUORUM_LOST.
        let mut lost = config(&env);
        lost.standby_name = "not_a_standby".to_owned();
        lost.standbys_needed = 1;
        let lost = PgDb::new(lost, clock.clone()).unwrap();
        assert_eq!(
            code(lost.begin_with(lost.default_opts()).await),
            ErrorCode::QuorumLost
        );
        assert_eq!(scratch.count().await, 0);

        // BUSY: writes class exhausted, claim-path acquire timeout.
        let mut one = config(&env);
        one.writes.max = 1;
        let one = PgDb::new(one, clock.clone()).unwrap();
        let held = one.begin_with(one.default_opts()).await.unwrap();
        let claim = TxOpts {
            deadline: clock
                .monotonic()
                .checked_add(Duration::from_secs(5))
                .unwrap(),
            acquire_timeout: Duration::from_millis(100),
        };
        assert_eq!(code(one.begin_with(claim).await), ErrorCode::Busy);
        drop(held);
        assert_eq!(scratch.count().await, 0);

        // INTERNAL: statement error, nothing committed.
        let mut tx = db.begin_with(db.default_opts()).await.unwrap();
        let bad = tx
            .execute("INSERT INTO u1_1_no_such_table VALUES (1)", &[])
            .await;
        assert_eq!(code(bad), ErrorCode::Internal);
        drop(tx);
        assert_eq!(scratch.count().await, 0);

        // HELD: a COMMIT that outlives the deadline (a deferred trigger stalls it, then fails it).
        sqlx::raw_sql(AssertSqlSafe(format!(
            "CREATE OR REPLACE FUNCTION {t}_stall() RETURNS trigger LANGUAGE plpgsql AS $$ \
             BEGIN PERFORM pg_sleep(0.6); RAISE EXCEPTION 'stalled commit'; END $$; \
             CREATE CONSTRAINT TRIGGER {t}_stall AFTER INSERT ON {t} DEFERRABLE INITIALLY DEFERRED \
             FOR EACH ROW EXECUTE FUNCTION {t}_stall()",
            t = scratch.table
        )))
        .execute(&mut scratch.conn)
        .await
        .unwrap();
        let short = TxOpts {
            deadline: clock
                .monotonic()
                .checked_add(Duration::from_millis(300))
                .unwrap(),
            acquire_timeout: Duration::from_millis(250),
        };
        let mut tx = db.begin_with(short).await.unwrap();
        tx.execute(insert, &[Param::I64(7), text("h")])
            .await
            .unwrap();
        assert_eq!(code(Box::new(tx).commit().await), ErrorCode::Held);
        // Let the detached COMMIT finish; its late failure is never reported and wrote nothing.
        tokio::time::sleep_until(tokio::time::Instant::now() + Duration::from_millis(800)).await;
        assert_eq!(scratch.count().await, 0);
        let table = scratch.table.clone();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP FUNCTION IF EXISTS {table}_stall() CASCADE"
        )))
        .execute(&mut scratch.conn)
        .await
        .unwrap();
        scratch.drop_table().await;
    }

    /// CR-205: `DbConfig::new` needs one standby (`vps`).
    #[test]
    fn cr_205_default_needs_one_standby() {
        assert_eq!(DbConfig::new("postgres://x/y").standbys_needed, 1);
    }

    /// CR-205: `standbys_needed = 0` (`single_node`) skips the quorum probe, so a write commits
    /// with no standby; the same config needing 1 is `QUORUM_LOST` before BEGIN, nothing written.
    #[tokio::test]
    async fn cr_205_single_node_skips_quorum() {
        let Some(env) = env() else { return };
        let mut scratch = Scratch::create(&env.url, "cr205").await;
        let insert = scratch.insert_sql();
        let clock = TestClock::shared();

        let mut single = config(&env);
        single.standby_name = "not_a_standby".to_owned();
        single.standbys_needed = 0;
        let db = PgDb::new(single.clone(), clock.clone()).unwrap();
        assert!(db.quorum_probe().await.is_ok(), "single_node probe");
        let mut tx = db.tx().await.unwrap();
        assert_eq!(
            tx.execute(insert, &[Param::I64(1), text("s")])
                .await
                .unwrap(),
            1
        );
        tx.commit().await.unwrap();
        assert_eq!(scratch.count().await, 1, "single_node write committed");

        let mut vps = single;
        vps.standbys_needed = 1;
        let db = PgDb::new(vps, clock).unwrap();
        assert_eq!(
            db.quorum_probe().await.err().map(|e| e.code),
            Some(ErrorCode::QuorumLost)
        );
        assert_eq!(code(db.tx().await), ErrorCode::QuorumLost);
        assert_eq!(scratch.count().await, 1, "no row written without quorum");
        scratch.drop_table().await;
    }

    /// CR-157: `PgTx::fetch_text` reads column 0 as text; NULL or a wrong type is `INTERNAL` and
    /// marks the txn failed.
    #[tokio::test]
    async fn cr_157_fetch_text() {
        let Some(env) = env() else { return };
        let db = PgDb::new(config(&env), TestClock::shared()).unwrap();

        let mut tx = db.begin_with(db.default_opts()).await.unwrap();
        assert_eq!(
            tx.fetch_text("SELECT 'abc'::text", &[]).await.unwrap(),
            Some("abc".to_owned())
        );
        assert_eq!(
            tx.fetch_text("SELECT 'abc'::text WHERE false", &[])
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            code(tx.fetch_text("SELECT NULL::text", &[]).await),
            ErrorCode::Internal
        );
        drop(tx);

        let mut tx = db.begin_with(db.default_opts()).await.unwrap();
        assert_eq!(
            code(tx.fetch_text("SELECT 1::int", &[]).await),
            ErrorCode::Internal
        );
        assert_eq!(code(tx.execute("SELECT 1", &[]).await), ErrorCode::Internal);
        assert!(Box::new(tx).commit().await.is_err());
    }
}

/// CR-092: only `TOOLAAH_REQUIRE_PG=1` turns require mode on.
#[test]
fn require_pg_required_only_for_exactly_one() {
    assert!(require_pg::required(Some("1")));
    assert!(!require_pg::required(None));
    assert!(!require_pg::required(Some("")));
    assert!(!require_pg::required(Some("0")));
}
