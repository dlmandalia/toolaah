//! A fresh database per test: created from the admin URL in `TOOLAAH_TEST_PG_URL`, every
//! `contracts/sql/*.sql` applied in file-name order by the admin, statements under test on
//! `toolaah_app` sessions, and `DROP DATABASE … WITH (FORCE)` on drop, panic included.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, Executor, PgConnection, PgPool};

/// Admin URL on PostgreSQL 16 (test code only).
pub const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";

/// Every test database starts with this; the leftover check counts it.
pub const DB_PREFIX: &str = "toolaah_u331_";

/// `pg_advisory_lock` key that serialises migration apply (0014 creates cluster-wide roles).
const MIGRATE_LOCK: i64 = 331_001;

/// The role every statement under test runs as.
pub const APP_ROLE: &str = "toolaah_app";

/// Held by each database test for its whole run (`db_test!` in main.rs).
pub static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// One test database. Dropping it drops the database.
pub struct TestDb {
    pub name: String,
    server: PgConnectOptions,
    admin: PgConnectOptions,
    app: PgConnectOptions,
}

/// The admin URL, or a panic naming [`URL_VAR`] and the cause (never the URL itself).
fn server_opts() -> PgConnectOptions {
    let url = match std::env::var(URL_VAR) {
        Ok(u) if !u.trim().is_empty() => u,
        Ok(_) => panic!("{URL_VAR} is empty: set it to an admin URL on PostgreSQL 16"),
        Err(_) => panic!("{URL_VAR} is unset: set it to an admin URL on PostgreSQL 16"),
    };
    PgConnectOptions::from_str(&url)
        .unwrap_or_else(|_| panic!("{URL_VAR} is not a postgres:// URL"))
}

/// A database name no other test or process uses: pid, a counter and a process-random suffix.
fn unique_name() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut h = RandomState::new().build_hasher();
    h.write_u32(n);
    format!(
        "{DB_PREFIX}{}_{n}_{:08x}",
        std::process::id(),
        h.finish() as u32
    )
}

/// `contracts/sql/*.sql` in file-name order.
fn migrations() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no migrations in {}", dir.display());
    files
}

impl TestDb {
    /// Creates the database and applies every migration as the admin.
    pub async fn new() -> TestDb {
        let server = server_opts();
        let mut admin_server = PgConnection::connect_with(&server)
            .await
            .unwrap_or_else(|e| panic!("{URL_VAR}: cannot connect to the server: {e}"));
        let name = unique_name();
        admin_server
            .execute(AssertSqlSafe(format!(
                "CREATE DATABASE {name} TEMPLATE template0"
            )))
            .await
            .unwrap_or_else(|e| panic!("create database {name}: {e}"));
        let admin = server.clone().database(&name);
        let app = PgConnectOptions::new_without_pgpass()
            .host(server.get_host())
            .port(server.get_port())
            .ssl_mode(server.get_ssl_mode())
            .database(&name)
            .username(APP_ROLE)
            .application_name("toolaah_u331");
        // From here on, a panic drops the database.
        let db = TestDb {
            name,
            server,
            admin,
            app,
        };
        sqlx::query("SELECT pg_advisory_lock($1)")
            .bind(MIGRATE_LOCK)
            .execute(&mut admin_server)
            .await
            .unwrap();
        let mut c = db.admin_conn().await;
        for f in migrations() {
            let sql = std::fs::read_to_string(&f).unwrap();
            sqlx::raw_sql(AssertSqlSafe(sql))
                .execute(&mut c)
                .await
                .unwrap_or_else(|e| panic!("apply {}: {e}", f.display()));
        }
        sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(MIGRATE_LOCK)
            .execute(&mut admin_server)
            .await
            .unwrap();
        c.close().await.unwrap();
        admin_server.close().await.unwrap();
        db
    }

    /// An admin connection on this database (fixture writes, catalog reads, locks).
    pub async fn admin_conn(&self) -> PgConnection {
        PgConnection::connect_with(&self.admin).await.unwrap()
    }

    /// An admin pool on this database.
    pub async fn admin_pool(&self) -> PgPool {
        PgPoolOptions::new()
            .max_connections(4)
            .connect_with(self.admin.clone())
            .await
            .unwrap()
    }

    /// A pool of at most `max` `toolaah_app` sessions; the first one is checked with
    /// [`assert_app_session`].
    pub async fn app_pool(&self, max: u32) -> PgPool {
        let pool = PgPoolOptions::new()
            .max_connections(max)
            .connect_with(self.app.clone())
            .await
            .unwrap_or_else(|e| panic!("connect as {APP_ROLE} (trust auth expected): {e}"));
        let mut c = pool.acquire().await.unwrap();
        assert_app_session(&mut c).await;
        drop(c);
        pool
    }

    /// One `toolaah_app` session outside any pool, checked with [`assert_app_session`].
    pub async fn app_conn(&self) -> PgConnection {
        let mut c = PgConnection::connect_with(&self.app)
            .await
            .unwrap_or_else(|e| panic!("connect as {APP_ROLE} (trust auth expected): {e}"));
        assert_app_session(&mut c).await;
        c
    }
}

/// `current_user = session_user = 'toolaah_app'` on `c`.
pub async fn assert_app_session(c: &mut PgConnection) {
    let (current, session): (String, String) =
        sqlx::query_as("SELECT current_user::text, session_user::text")
            .fetch_one(&mut *c)
            .await
            .unwrap();
    assert_eq!(current, APP_ROLE, "current_user");
    assert_eq!(session, APP_ROLE, "session_user");
}

impl Drop for TestDb {
    /// `DROP DATABASE … WITH (FORCE)` on its own thread and runtime, so it also runs while a
    /// test unwinds inside the test runtime.
    fn drop(&mut self) {
        let server = self.server.clone();
        let sql = format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.name);
        let dropped = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            rt.block_on(async move {
                let mut c = PgConnection::connect_with(&server)
                    .await
                    .map_err(|e| e.to_string())?;
                c.execute(AssertSqlSafe(sql))
                    .await
                    .map_err(|e| e.to_string())?;
                c.close().await.map_err(|e| e.to_string())
            })
        })
        .join();
        match dropped {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("drop database {}: {e}", self.name),
            Err(_) => eprintln!("drop database {}: teardown thread panicked", self.name),
        }
    }
}
