//! Per-test database, the owner and `toolaah_app` connections, and the rejection asserts.

use std::future::Future;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgDatabaseError};
use sqlx::{AssertSqlSafe, Connection, PgConnection, Row};

/// The one input: a `postgres://` URL for a role that may CREATE and DROP DATABASE and owns the
/// migrations (a superuser on a throwaway PostgreSQL 16 cluster).
pub const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";
/// Alias read only when `URL_VAR` is unset or empty.
const ALIAS_VAR: &str = "TOOLAAH_TEST_DB_URL";
const README: &str = "crates/toolaah-outbox/tests/raw_sql_query_escalate/README.md";
/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs. Same key as the U3.28 raw-SQL target, so runs of both never race on the roles.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// Owner options for the URL's admin database. Panics with one message naming the variable.
fn admin_opts() -> PgConnectOptions {
    let url = [URL_VAR, ALIAS_VAR]
        .into_iter()
        .map(|v| std::env::var(v).unwrap_or_default())
        .find(|u| !u.is_empty())
        .unwrap_or_else(|| {
            panic!(
                "{URL_VAR} (and {ALIAS_VAR}) is unset or empty: set it to a postgres:// URL of a \
                 role that may CREATE DATABASE, on PostgreSQL 16 (see {README})"
            )
        });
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

/// Creates `toolaah_u330_<pid>_<rule>_<n>`, applies the migrations, runs `body`, then drops the
/// database whether `body` passed or panicked.
pub async fn run<F, Fut>(rule: &str, body: F)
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

/// Inserts an ask in `state` with `q_no` `Q<n>`; returns its id.
pub async fn ask(c: &mut PgConnection, n: i32, state: &str) -> i64 {
    scalar(
        c,
        &format!(
            "insert into ask (q_no, kind, chat_jid, payload, state) \
             values ('Q{n}', 'ambiguous', 'clerk@s.whatsapp.net', '{{}}', '{state}') returning id"
        ),
    )
    .await
}

/// SQL of the escalate outbox INSERT for `ask` (txn §4): `dipen_admin`, no lease, no stamp.
pub fn escalate_sql(ask: i64) -> String {
    format!(
        "insert into outbox (kind, payload, ask_id, dest_class) \
         values ('query_escalate', '{{}}', {ask}, 'dipen_admin')"
    )
}

/// SQL of the handoff CLAIM of outbox row `id` (txn §5): one UPDATE with the lease and both stamps.
pub fn claim_sql(id: i64) -> String {
    format!(
        "update outbox set state = 'CLAIMED', allowlist_version = 1, dest_jid = 'dipen@s.whatsapp.net', \
         claim_until = clock_timestamp() + interval '10 seconds' where id = {id}"
    )
}

/// The escalate txn as it commits (txn §4): ask OPEN -> ESCALATED, its banner, one NEW
/// `query_escalate` row. Returns `(ask_id, outbox_id)`.
pub async fn escalated(c: &mut PgConnection, n: i32) -> (i64, i64) {
    let a = ask(c, n, "OPEN").await;
    exec(
        c,
        &format!(
            "begin; \
             update ask set state = 'ESCALATED', version = version + 1 where id = {a}; \
             insert into banner (ask_id, at, actor) values ({a}, now(), 'clerk'); \
             {}; \
             commit",
            escalate_sql(a)
        ),
    )
    .await
    .unwrap();
    let id = scalar(
        c,
        &format!("select id from outbox where kind = 'query_escalate' and ask_id = {a}"),
    )
    .await;
    (a, id)
}

/// Returns the state of outbox row `id`.
pub async fn state(c: &mut PgConnection, id: i64) -> String {
    sqlx::query(AssertSqlSafe(format!(
        "select state from outbox where id = {id}"
    )))
    .fetch_one(c)
    .await
    .unwrap()
    .get::<String, _>(0)
}
