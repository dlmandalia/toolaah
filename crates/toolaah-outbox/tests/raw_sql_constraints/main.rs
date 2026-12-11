#![cfg(feature = "pg-tests")]
//! U3.28 M09+M21 raw-SQL attacks R1-R25 on the booking_post guards (04-lld/08-delta-v042-data.md
//! §2-4; contracts/sql/0204, 0205). Each test creates its own database `toolaah_rsc_*` from the
//! superuser URL in `TOOLAAH_TEST_PG_URL` (else `TOOLAAH_TEST_DB_URL`), applies every
//! `contracts/sql/*.sql` in filename order, attacks it on a connection logged in as `toolaah_app`
//! (or `toolaah_ops` for R18), then drops it with `DROP DATABASE … WITH (FORCE)`. The target builds
//! only with `--features pg-tests`; then a missing variable or server fails every test (no skip).
//! See README.md.

mod raw_sql_constraints;

use std::future::Future;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgDatabaseError};
use sqlx::{AssertSqlSafe, Connection, PgConnection, Row};

/// The one input: a `postgres://` URL for a superuser (the migration role) on PostgreSQL 16.
pub const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";
/// Alias read only when `URL_VAR` is unset or empty.
const ALIAS_VAR: &str = "TOOLAAH_TEST_DB_URL";
const README: &str = "crates/toolaah-outbox/tests/raw_sql_constraints/README.md";
/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; every other file applies in parallel in its own database.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// Superuser options for the URL's admin database. Panics with one message naming the variable.
fn admin_opts() -> PgConnectOptions {
    let url = [URL_VAR, ALIAS_VAR]
        .into_iter()
        .map(|v| std::env::var(v).unwrap_or_default())
        .find(|u| !u.is_empty())
        .unwrap_or_else(|| {
            panic!(
                "{URL_VAR} (and {ALIAS_VAR}) is unset or empty: set it to a postgres:// superuser \
                 URL on PostgreSQL 16 (see {README})"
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
    su: PgConnectOptions,
    name: String,
}

impl TestDb {
    /// Superuser connection: fixtures only, never attacks.
    pub async fn su(&self) -> PgConnection {
        connect(&self.su, "the superuser").await
    }

    /// Same host and port, user `toolaah_app`, no password.
    pub async fn app(&self) -> PgConnection {
        connect(&self.login("toolaah_app"), "toolaah_app").await
    }

    /// Same host and port, user `toolaah_ops`, no password (R18 second case).
    pub async fn ops(&self) -> PgConnection {
        connect(&self.login("toolaah_ops"), "toolaah_ops").await
    }

    fn login(&self, user: &str) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .host(self.su.get_host())
            .port(self.su.get_port())
            .ssl_mode(self.su.get_ssl_mode())
            .username(user)
            .database(&self.name)
    }

    async fn apply(&self) {
        let mut lock = connect(&admin_opts(), "the superuser").await;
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

/// Creates `toolaah_rsc_<pid>_<rule>_<n>`, applies the migrations, runs `body`, then drops the
/// database whether `body` passed or panicked.
pub async fn run<F, Fut>(rule: &str, body: F)
where
    F: FnOnce(TestDb) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let admin = admin_opts();
    let name = format!(
        "toolaah_rsc_{}_{rule}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let mut a = connect(&admin, "the superuser").await;
    sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut a)
        .await
        .unwrap();
    let db = TestDb {
        su: admin.clone().database(&name),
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

/// Asserts `res` failed with `sqlstate` and that `token` is the trigger rule in the message
/// (`toolaah:<rule>`) or the violated constraint's name.
#[track_caller]
pub fn expect_err<T: std::fmt::Debug>(res: Result<T, sqlx::Error>, sqlstate: &str, token: &str) {
    let e = res.expect_err("statement must be rejected");
    let sqlx::Error::Database(db) = &e else {
        panic!("expected a database error, got {e}");
    };
    let pg = db.downcast_ref::<PgDatabaseError>();
    assert_eq!(pg.code(), sqlstate, "SQLSTATE: {e}");
    assert!(
        pg.message().contains(token) || pg.constraint() == Some(token),
        "expected {token}, got message {:?} constraint {:?}",
        pg.message(),
        pg.constraint()
    );
}

/// Asserts `res` failed with `42501` (insufficient privilege).
#[track_caller]
pub fn expect_denied<T: std::fmt::Debug>(res: Result<T, sqlx::Error>) {
    let e = res.expect_err("statement must be denied");
    let sqlx::Error::Database(db) = &e else {
        panic!("expected a database error, got {e}");
    };
    let pg = db.downcast_ref::<PgDatabaseError>();
    assert_eq!(pg.code(), "42501", "SQLSTATE: {e}");
    assert!(pg.message().contains("permission denied"), "{e}");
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

/// Trade day every fixture booking is frozen at.
pub const DAY: &str = "2026-12-05";
/// The pinned Bullion JID (T6).
pub const BULLION: &str = "bullion@g.us";

/// Inserts a booking_post with `dup_key` `\x<dup>` and `dup_seq` 0 in `state` as the superuser,
/// at attempt 1 with `auto` auto attempts. POSTED rows carry a clerk ack so the CHECKs hold.
pub async fn bp(c: &mut PgConnection, idem: &str, dup: &str, state: &str, auto: i16) -> i64 {
    let ack = if state == "POSTED" {
        "'clerk', 'clerk1', true, now()"
    } else {
        "null, null, null, null"
    };
    scalar(
        c,
        &format!(
            "insert into booking_post (idem_key, dup_key, state, auto_attempts, attempt_seq, chat_jid, \
             trade_day, payload, payload_sha256, ack_kind, acked_by, seen_in_group, posted_at) \
             values ('{idem}', '\\x{dup}', '{state}', {auto}, 1, '{BULLION}', '{DAY}', '{{}}', '\\x00', \
             {ack}) returning id"
        ),
    )
    .await
}

/// Inserts the booking outbox row of attempt `attempt` for `bp` in `state` as the superuser (the
/// parent must be SENDING at that attempt, T1).
pub async fn ob(c: &mut PgConnection, bp: i64, attempt: i32, idem: &str, state: &str) -> i64 {
    scalar(
        c,
        &format!(
            "insert into outbox (kind, payload, state, booking_post_id, attempt_no, idem_key) \
             values ('booking_post', '{{}}', '{state}', {bp}, {attempt}, '{idem}') returning id"
        ),
    )
    .await
}

/// SQL inserting a trade on `day` with `dup_key` `\x<dup>` / `dup_ord` 0, linked to `bp` if given.
/// Needs `party` from `seed_party`.
pub fn trade_sql(serial: i32, day: &str, dup: &str, bp: Option<i64>) -> String {
    let bp = bp.map_or("null".to_owned(), |id| id.to_string());
    format!(
        "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile, \
         price_state, serial, ref, source, trade_day, dup_key, booking_post_id) \
         select 'buy', 'bullion', 'OUTRIGHT', (select id from party where code = 'p1'), \
         (select id from commodity where code = 'silver'), 10000, '{{}}', 'OPEN_PRICED', {serial}, \
         'T{serial}', 'wa', '{day}', '\\x{dup}', {bp}"
    )
}

/// One legal entity and party `p1` for trade fixtures.
pub async fn seed_party(c: &mut PgConnection) {
    exec(
        c,
        "insert into legal_entity (name, gstin) values ('LE', 'G1'); \
         insert into party (code, display_name, legal_entity_id) \
         select 'p1', 'P1', id from legal_entity",
    )
    .await
    .unwrap();
}

/// Pins `BULLION` as `fr60_bullion_jid` and lists it (with another JID) in `lks_jid_allowlist` v2.
pub async fn seed_pin(c: &mut PgConnection) {
    exec(
        c,
        &format!(
            "insert into setting (key, ver, value, set_by) values \
             ('fr60_bullion_jid', 1, '\"{BULLION}\"', 'system'), \
             ('lks_jid_allowlist', 2, '[\"{BULLION}\", \"other@g.us\"]', 'system')"
        ),
    )
    .await
    .unwrap();
}
