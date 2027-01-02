//! Per-test database, the owner and `toolaah_app` logins, and the monitor reads (as
//! `raw_sql_query_escalate/harness.rs`, which this copies in the parts the target uses).

use std::future::Future;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Row};

/// The one input: a `postgres://` URL for a role that may CREATE and DROP DATABASE and owns the
/// migrations (a superuser on a throwaway PostgreSQL 16 cluster).
const URL_VAR: &str = "TOOLAAH_TEST_PG_URL";
/// Alias read only when `URL_VAR` is unset or empty.
const ALIAS_VAR: &str = "TOOLAAH_TEST_DB_URL";
const README: &str = "crates/toolaah-outbox/tests/m21_handoff_bench/README.md";
/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs. Same key as the raw-SQL targets, so runs of both never race on the roles.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// Held by `run` for each test's whole run, CREATE DATABASE to DROP, so a timed bench never
/// overlaps another test of this binary under libtest's default threads (evidence/CR-223/README.md).
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Set while a test holds `SERIAL`; `run` fails if it finds it already set.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// Sets `RUNNING` for one test, clears it on drop (also when the test panics).
struct Running;

impl Running {
    fn enter(test: &str) -> Running {
        assert!(
            !RUNNING.swap(true, Ordering::SeqCst),
            "{test}: another m21_handoff_bench test is running; every test must hold SERIAL \
             (evidence/CR-223/README.md)"
        );
        Running
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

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
    /// Owner connection: migrations, seed rows and the `pg_locks` / `pg_stat_activity` monitor.
    pub async fn su(&self) -> PgConnection {
        connect(&self.owner, "the owner").await
    }

    fn app_opts(&self) -> PgConnectOptions {
        PgConnectOptions::new_without_pgpass()
            .host(self.owner.get_host())
            .port(self.owner.get_port())
            .ssl_mode(self.owner.get_ssl_mode())
            .username("toolaah_app")
            .database(&self.name)
    }

    /// A pool of up to `size` connections logged in as `toolaah_app` with no password, opened
    /// eagerly. Asserts once that `current_user` and `session_user` are both `toolaah_app` and that
    /// it is not a superuser before any measured statement runs on it.
    pub async fn app_pool(&self, size: u32) -> PgPool {
        let pool = PgPoolOptions::new()
            .max_connections(size)
            .min_connections(size)
            .connect_with(self.app_opts())
            .await
            .unwrap_or_else(|e| panic!("cannot connect as toolaah_app from {URL_VAR}: {e}"));
        let row = sqlx::query(
            "select current_user::text, session_user::text, \
             (select rolsuper from pg_roles where rolname = current_user)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let (current, session, superuser): (String, String, bool) =
            (row.get(0), row.get(1), row.get(2));
        assert_eq!(
            (current.as_str(), session.as_str()),
            ("toolaah_app", "toolaah_app"),
            "measured statements must run with current_user = session_user = toolaah_app"
        );
        assert!(!superuser, "toolaah_app must not be a superuser");
        pool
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

/// Creates `toolaah_cr194_<pid>_<test>_<n>`, applies the migrations, runs `body`, then drops the
/// database whether `body` passed or panicked. Holds `SERIAL` throughout: run alongside each other
/// the tests tripled the bench p99s and pushed them over their caps (evidence/CR-223/README.md).
pub async fn run<F, Fut>(test: &str, body: F)
where
    F: FnOnce(TestDb) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send,
{
    let _serial = SERIAL.lock().await;
    let _running = Running::enter(test);
    let admin = admin_opts();
    let name = format!(
        "toolaah_cr194_{}_{test}_{}",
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
        match sqlx::raw_sql(AssertSqlSafe(drop_sql.clone()))
            .execute(&mut a)
            .await
        {
            Ok(_) => break,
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

/// True while backend `pid` waits on a heavyweight lock (`pg_stat_activity.wait_event_type`).
pub async fn waits_on_lock(mon: &mut PgConnection, pid: i32) -> bool {
    sqlx::query_scalar::<_, bool>(
        "select coalesce(wait_event_type = 'Lock', false) from pg_stat_activity where pid = $1",
    )
    .bind(pid)
    .fetch_optional(mon)
    .await
    .unwrap()
    .unwrap_or(false)
}

/// Backends of this database waiting on a heavyweight lock.
pub async fn lock_waiters(mon: &mut PgConnection) -> i64 {
    sqlx::query_scalar(
        "select count(*) from pg_stat_activity \
         where datname = current_database() and wait_event_type = 'Lock'",
    )
    .fetch_one(mon)
    .await
    .unwrap()
}

/// The `pg_locks` rows of `pids` as text lines, between `CR194-PG_LOCKS-BEGIN <label>` and
/// `CR194-PG_LOCKS-END`; relation locks name their `pg_class` relation.
pub async fn pg_locks_block(mon: &mut PgConnection, label: &str, pids: &[i32]) -> String {
    let rows = sqlx::query(
        "select l.pid, l.locktype, coalesce(c.relname::text, ''), l.mode, l.granted \
         from pg_locks l left join pg_class c on c.oid = l.relation \
         where l.pid = any($1) \
         order by l.pid, l.locktype, coalesce(c.relname::text, ''), l.mode",
    )
    .bind(pids)
    .fetch_all(mon)
    .await
    .unwrap();
    let mut out = format!("CR194-PG_LOCKS-BEGIN {label}\n");
    out.push_str("pid\tlocktype\trelation\tmode\tgranted\n");
    for r in rows {
        let (pid, locktype, rel, mode, granted): (i32, String, String, String, bool) =
            (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4));
        out.push_str(&format!("{pid}\t{locktype}\t{rel}\t{mode}\t{granted}\n"));
    }
    out.push_str("CR194-PG_LOCKS-END");
    out
}

/// The granted relation-lock modes backend `pid` holds on table `rel`.
pub async fn rel_modes(mon: &mut PgConnection, pid: i32, rel: &str) -> Vec<String> {
    sqlx::query_scalar(
        "select l.mode from pg_locks l join pg_class c on c.oid = l.relation \
         where l.locktype = 'relation' and l.pid = $1 and c.relname = $2 and l.granted \
         order by l.mode",
    )
    .bind(pid)
    .bind(rel)
    .fetch_all(mon)
    .await
    .unwrap()
}
