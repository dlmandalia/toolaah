//! Per-test database, the owner and `toolaah_app` connections, and the rejection asserts.

use std::future::Future;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgDatabaseError};
use sqlx::{AssertSqlSafe, Connection, PgConnection, Row};

/// The one input: a `postgres://` URL for a role that may CREATE and DROP DATABASE and owns the
/// migrations (a superuser on a throwaway PostgreSQL 16 cluster).
pub const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";
const README: &str = "crates/toolaah-docs/tests/raw_sql_invoice/README.md";
/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs. Same key as the U3.28 raw-SQL target, so runs of both never race on the roles.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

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
    /// Owner connection: migrations and fixtures only, never attacks.
    pub async fn su(&self) -> PgConnection {
        connect(&self.owner, "the owner").await
    }

    /// Same host and port, logged in as `toolaah_app` with no password. Asserts that
    /// `current_user` and `session_user` are both `toolaah_app` and that it is not a superuser
    /// before any attack runs on it.
    pub async fn app(&self) -> PgConnection {
        let opts = PgConnectOptions::new_without_pgpass()
            .host(self.owner.get_host())
            .port(self.owner.get_port())
            .ssl_mode(self.owner.get_ssl_mode())
            .username("toolaah_app")
            .database(&self.name);
        let mut c = connect(&opts, "toolaah_app").await;
        let row = sqlx::query(
            "select current_user::text, session_user::text, \
             (select rolsuper from pg_roles where rolname = current_user)",
        )
        .fetch_one(&mut c)
        .await
        .unwrap();
        let (current, session, superuser): (String, String, bool) =
            (row.get(0), row.get(1), row.get(2));
        assert_eq!(
            (current.as_str(), session.as_str()),
            ("toolaah_app", "toolaah_app"),
            "attacks must run with current_user = session_user = toolaah_app"
        );
        assert!(!superuser, "toolaah_app must not be a superuser");
        c
    }

    /// Applies the `contracts/sql/*.sql` files in name order; with `before`, only the files whose
    /// name sorts below it.
    async fn apply(&self, before: Option<&str>) {
        let mut lock = connect(&admin_opts(), "the owner").await;
        let mut c = self.su().await;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "sql"))
            .filter(|p| {
                before.is_none_or(|b| {
                    p.file_name()
                        .is_some_and(|n| n.to_string_lossy().as_ref() < b)
                })
            })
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

/// Creates `toolaah_u330_<pid>_<rule>_<n>`, applies the migrations, runs `body`, then drops the
/// database whether `body` passed or panicked.
pub async fn run<F, Fut>(rule: &str, body: F)
where
    F: FnOnce(TestDb) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    run_before(rule, None, body).await;
}

/// As [`run`], but with `before` only the migration files whose name sorts below it are applied
/// (CR-082 precheck: seed the state 0221 must refuse, then apply 0221 in the test).
pub async fn run_before<F, Fut>(rule: &str, before: Option<&'static str>, body: F)
where
    F: FnOnce(TestDb) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let admin = admin_opts();
    let name = format!(
        "toolaah_u330_{}_{rule}_{}",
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
        db.apply(before).await;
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

/// The SQLSTATE and the PostgreSQL error of a rejected statement.
#[track_caller]
fn pg_error<T: std::fmt::Debug>(res: Result<T, sqlx::Error>) -> (String, String, Option<String>) {
    let e = res.expect_err("statement must be rejected");
    let sqlx::Error::Database(db) = &e else {
        panic!("expected a database error, got {e}");
    };
    let pg = db.downcast_ref::<PgDatabaseError>();
    (
        pg.code().to_owned(),
        pg.message().to_owned(),
        pg.constraint().map(str::to_owned),
    )
}

/// Asserts `res` failed with `sqlstate` and that `token` is the trigger rule in the message
/// (`toolaah:<rule>`) or the violated constraint's name.
#[track_caller]
pub fn expect_err<T: std::fmt::Debug>(res: Result<T, sqlx::Error>, sqlstate: &str, token: &str) {
    let (code, message, constraint) = pg_error(res);
    assert_eq!(code, sqlstate, "SQLSTATE: {message}");
    assert!(
        message.contains(token) || constraint.as_deref() == Some(token),
        "expected {token}, got message {message:?} constraint {constraint:?}"
    );
}

/// Asserts `res` failed with `42501` (insufficient privilege).
#[track_caller]
pub fn expect_denied<T: std::fmt::Debug>(res: Result<T, sqlx::Error>) {
    let (code, message, _) = pg_error(res);
    assert_eq!(code, "42501", "SQLSTATE: {message}");
    assert!(
        message.contains("permission denied") || message.contains("must be owner"),
        "{message}"
    );
}

/// Asserts `res` failed with one of `allowed` (`(sqlstate, token)`, as in `expect_err`) and returns
/// the one seen, for rules where the merged guards may hit either first.
#[track_caller]
pub fn expect_one_of<T: std::fmt::Debug>(
    res: Result<T, sqlx::Error>,
    allowed: &[(&'static str, &'static str)],
) -> (&'static str, &'static str) {
    let (code, message, constraint) = pg_error(res);
    *allowed
        .iter()
        .find(|(s, t)| *s == code && (message.contains(t) || constraint.as_deref() == Some(t)))
        .unwrap_or_else(|| {
            panic!("expected one of {allowed:?}, got {code} {message:?} constraint {constraint:?}")
        })
}

/// Runs `sql` (one or more statements) and returns the error, if any.
pub async fn exec(c: &mut PgConnection, sql: &str) -> Result<(), sqlx::Error> {
    sqlx::raw_sql(AssertSqlSafe(sql.to_owned()))
        .execute(c)
        .await
        .map(|_| ())
}

/// Returns the first column of the first row of `sql` as `i64`.
pub async fn scalar(c: &mut PgConnection, sql: &str) -> i64 {
    sqlx::query(AssertSqlSafe(sql.to_owned()))
        .fetch_one(c)
        .await
        .unwrap()
        .get::<i64, _>(0)
}

/// Inserts a RECEIVED invoice `no` of issuer 1, FY 2026-27, with the given party and keys; returns
/// its id.
pub async fn received(
    c: &mut PgConnection,
    no: &str,
    party: Option<i64>,
    booking: Option<i64>,
    do_id: Option<i64>,
) -> i64 {
    let n = |v: Option<i64>| v.map_or("null".to_owned(), |v| v.to_string());
    scalar(
        c,
        &format!(
            "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id, booking_id, \
             do_id) values (1, '{no}', '2026-27', 'RECEIVED', false, {}, {}, {}) returning id",
            n(party),
            n(booking),
            n(do_id)
        ),
    )
    .await
}

/// SQL of the first-CURRENT CAS on `id` (txn §2): RECEIVED -> CURRENT, `chain_root_id = id`.
pub fn first_current_sql(id: i64) -> String {
    format!(
        "update invoice set status = 'CURRENT', is_current = true, chain_root_id = id, \
         version = version + 1 where id = {id}"
    )
}

/// Inserts a RECEIVED invoice with the given party and keys and makes it the first CURRENT.
pub async fn current(
    c: &mut PgConnection,
    no: &str,
    party: i64,
    booking: Option<i64>,
    do_id: Option<i64>,
) -> i64 {
    let id = received(c, no, Some(party), booking, do_id).await;
    exec(c, &first_current_sql(id)).await.unwrap();
    id
}

/// The supersede of `old` (CURRENT) by `new` (RECEIVED, same key), as the confirm txn commits it
/// (txn §3): both CAS, the adjust row. Returns nothing; both rows are then SUPERSEDED / CURRENT.
pub async fn supersede(c: &mut PgConnection, old: i64, new: i64) {
    exec(
        c,
        &format!(
            "begin; \
             update invoice set status = 'SUPERSEDED', is_current = false, superseded_by_id = {new}, \
             version = version + 1 where id = {old}; \
             update invoice set status = 'CURRENT', is_current = true, supersedes_id = {old}, \
             chain_root_id = (select chain_root_id from invoice where id = {old}), \
             version = version + 1 where id = {new}; \
             insert into invoice_adjust (old_invoice_id, new_invoice_id, delta_paise, actor, at) \
             values ({old}, {new}, 100, 'clerk', now()); \
             commit"
        ),
    )
    .await
    .unwrap();
}

/// One issuer (id 1) for notes.
pub async fn seed_issuer(c: &mut PgConnection) {
    exec(
        c,
        "insert into issuer (legal_co, gstin, fy_series) values ('LKS', 'G1', '2026-27')",
    )
    .await
    .unwrap();
}

/// Inserts an ISSUED DN of issuer 1 with no settlement; returns its id.
pub async fn dn(c: &mut PgConnection) -> i64 {
    scalar(
        c,
        "insert into note (issuer_id, fy, kind, status, amount_rupee) \
         values (1, '2026-27', 'DN', 'ISSUED', 500) returning id",
    )
    .await
}
