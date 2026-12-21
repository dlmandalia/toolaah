//! Per-test database, the owner and `toolaah_app` logins, and the 42501 assert. Copies the shape of
//! `crates/toolaah-docs/tests/raw_sql_invoice/harness.rs`.

use std::future::Future;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgDatabaseError, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Row};

/// The one input: a `postgres://` URL for a role that may CREATE and DROP DATABASE and owns the
/// migrations (a superuser on a throwaway PostgreSQL 16 cluster).
pub const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";
const README: &str = "crates/toolaah-party/tests/cr201_grants/README.md";
/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs. Same key as the raw-SQL targets of toolaah-outbox and toolaah-docs, so runs of
/// those never race this one on the roles.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";
const WHO: &str = "select current_user::text, session_user::text, \
     (select rolsuper from pg_roles where rolname = current_user)";

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// Owner options for the URL's admin database. Panics with one message naming the variable.
fn admin_opts() -> PgConnectOptions {
    let url = std::env::var(URL_VAR).unwrap_or_default();
    if url.is_empty() {
        panic!(
            "{URL_VAR} is unset or empty: set it to a postgres:// URL of a role that may CREATE \
             DATABASE, on PostgreSQL 16 (see {README})"
        );
    }
    PgConnectOptions::from_str(&url)
        .unwrap_or_else(|_| panic!("{URL_VAR} is not a valid postgres:// URL (see {README})"))
}

async fn connect(opts: &PgConnectOptions, who: &str) -> PgConnection {
    PgConnection::connect_with(opts).await.unwrap_or_else(|e| {
        panic!(
            "cannot connect as {who} to {}:{} from {URL_VAR}: {e} (see {README})",
            opts.get_host(),
            opts.get_port()
        )
    })
}

/// A per-test database and the logins that use it.
pub struct TestDb {
    owner: PgConnectOptions,
    name: String,
}

impl TestDb {
    /// Owner connection: migrations and fixtures only, never the writes under test.
    pub async fn su(&self) -> PgConnection {
        connect(&self.owner, "the owner").await
    }

    /// Same host and port, logged in as `toolaah_app` with no password.
    fn app_opts(&self) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .host(self.owner.get_host())
            .port(self.owner.get_port())
            .ssl_mode(self.owner.get_ssl_mode())
            .username("toolaah_app")
            .database(&self.name)
    }

    /// A `toolaah_app` connection, checked by [`assert_app`] before any write runs on it.
    pub async fn app(&self) -> PgConnection {
        let mut c = connect(&self.app_opts(), "toolaah_app").await;
        assert_app(&mut c).await;
        c
    }

    /// A one-connection `toolaah_app` pool for the stores; the connection is checked by
    /// [`assert_app`] when it opens, so every store statement runs on it.
    pub async fn app_pool(&self) -> PgPool {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .after_connect(|c, _| {
                Box::pin(async move {
                    assert_app(c).await;
                    Ok(())
                })
            })
            .connect_with(self.app_opts())
            .await
            .unwrap_or_else(|e| {
                panic!("cannot open a toolaah_app pool from {URL_VAR}: {e} (see {README})")
            });
        let mut c = pool.acquire().await.unwrap();
        assert_app(&mut c).await;
        drop(c);
        pool
    }

    /// Applies every `contracts/sql/*.sql` in name order.
    async fn apply(&self) {
        let mut lock = connect(&admin_opts(), "the owner").await;
        let mut c = self.su().await;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "sql"))
            .collect();
        files.sort();
        for f in files {
            let sql = std::fs::read_to_string(&f).unwrap();
            let lower = sql.to_lowercase();
            let roles = lower.contains("create role") || lower.contains("alter role");
            if roles {
                sqlx::raw_sql(APPLY_LOCK).execute(&mut lock).await.unwrap();
            }
            sqlx::raw_sql(AssertSqlSafe(sql))
                .execute(&mut c)
                .await
                .unwrap_or_else(|e| panic!("apply {}: {e}", f.display()));
            if roles {
                sqlx::raw_sql(APPLY_UNLOCK)
                    .execute(&mut lock)
                    .await
                    .unwrap();
            }
        }
    }
}

/// Asserts that `current_user` and `session_user` are both `toolaah_app` and that it is not a
/// superuser.
async fn assert_app(c: &mut PgConnection) {
    let row = sqlx::query(WHO).fetch_one(&mut *c).await.unwrap();
    let (current, session, superuser): (String, String, bool) =
        (row.get(0), row.get(1), row.get(2));
    assert_eq!(
        (current.as_str(), session.as_str()),
        ("toolaah_app", "toolaah_app"),
        "the writes must run with current_user = session_user = toolaah_app"
    );
    assert!(!superuser, "toolaah_app must not be a superuser");
}

/// Creates `toolaah_cr201_<pid>_<rule>_<n>`, applies the migrations, runs `body`, then drops the
/// database whether `body` passed or panicked.
pub async fn run<F, Fut>(rule: &str, body: F)
where
    F: FnOnce(TestDb) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let admin = admin_opts();
    let name = format!(
        "toolaah_cr201_{}_{rule}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let mut a = connect(&admin, "the owner").await;
    sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut a)
        .await
        .unwrap();
    let db = TestDb {
        owner: admin.clone().database(&name),
        name: name.clone(),
    };
    let res = tokio::spawn(async move {
        db.apply().await;
        body(db).await;
    })
    .await;
    let drop_sql = format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)");
    let mut retries = 0;
    loop {
        match exec(&mut a, &drop_sql).await {
            Ok(()) => break,
            // FORCE waits 5 s for the backends it terminated; a stalled host can need longer (55006).
            Err(sqlx::Error::Database(e))
                if e.code().as_deref() == Some("55006") && retries < 12 =>
            {
                retries += 1;
            }
            Err(e) => panic!("teardown of {name}: {e}"),
        }
    }
    if let Err(e) = res {
        std::panic::resume_unwind(e.into_panic());
    }
}

/// Asserts `res` failed with `42501` (insufficient privilege).
#[track_caller]
pub fn expect_denied<T: std::fmt::Debug>(res: Result<T, sqlx::Error>) {
    let e = res.expect_err("statement must be rejected");
    let sqlx::Error::Database(db) = &e else {
        panic!("expected a database error, got {e}");
    };
    let pg = db.downcast_ref::<PgDatabaseError>();
    assert_eq!(pg.code(), "42501", "SQLSTATE: {}", pg.message());
    assert!(
        pg.message().contains("permission denied"),
        "{}",
        pg.message()
    );
}

/// Runs `sql` (one or more statements) and returns the error, if any.
pub async fn exec(c: &mut PgConnection, sql: &str) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
        .execute(c)
        .await
        .map(|_| ())
}

/// Seeds one `legal_entity`, one `party`, its contact `+910000000001` and its switch (OFF,
/// version 1) on the owner connection; returns the party id.
pub async fn seed(c: &mut PgConnection) -> i64 {
    let party: i64 = sqlx::query_scalar(
        "with le as (insert into legal_entity (name, gstin) values ('LKS', '24AAAAA0000A1Z5') \
         returning id) \
         insert into party (code, display_name, legal_entity_id) \
         select 'P1', 'Party 1', id from le returning id",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    sqlx::query(
        "insert into party_contact (party_id, number, nickname, source_msg_id) \
         values ($1, '+910000000001', 'seed', 'msg-0')",
    )
    .bind(party)
    .execute(&mut *c)
    .await
    .unwrap();
    sqlx::query("insert into party_send_switch (party_id) values ($1)")
        .bind(party)
        .execute(&mut *c)
        .await
        .unwrap();
    party
}

/// Inserts a second `party` with no contact and no switch on the owner connection; returns its id.
pub async fn seed_bare_party(c: &mut PgConnection) -> i64 {
    sqlx::query_scalar(
        "insert into party (code, display_name, legal_entity_id) \
         select 'P2', 'Party 2', id from legal_entity limit 1 returning id",
    )
    .fetch_one(c)
    .await
    .unwrap()
}
