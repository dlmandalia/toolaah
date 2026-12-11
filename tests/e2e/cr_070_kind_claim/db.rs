//! Per-test Postgres sandbox for the CR-070 holdout tests: one schema per
//! test with its own copy of `outbox`, a store pool whose `search_path` is
//! that schema, and SELECT/INSERT helpers on the copy.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::hash::{BuildHasher, RandomState};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use sqlx::postgres::{PgConnectOptions, PgPool, PgPoolOptions};
use sqlx::{AssertSqlSafe, Row};

pub const URL_ENV: &str = "TOOLAAH_TEST_DB_URL";

/// The five kinds the core-bin outbox worker serves (spec Context; test
/// data only, not a production decision).
pub const OUTBOX_KINDS: [&str; 5] = [
    "render",
    "vault_deliver",
    "sheet_mirror",
    "digest",
    "reminder",
];
/// The ten 0012 kinds.
pub const ALL_KINDS: [&str; 10] = [
    "wa_reply",
    "wa_react",
    "wa_file",
    "holding",
    "render",
    "reallot",
    "vault_deliver",
    "sheet_mirror",
    "digest",
    "reminder",
];

static SEQ: AtomicU64 = AtomicU64::new(0);

pub struct Sandbox {
    /// Default `search_path`; every statement names `<schema>.outbox`.
    pub admin: PgPool,
    /// `search_path` = the sandbox schema; give this to the store.
    pub pool: PgPool,
    pub schema: String,
}

/// A row as read back from the sandbox table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowState {
    pub id: i64,
    pub kind: String,
    pub state: String,
    pub attempts: i32,
    /// `claim_until` in micros since the epoch, `None` for NULL.
    pub claim_until: Option<i64>,
    /// `due_at` in micros since the epoch.
    pub due_at: i64,
    pub xmin: String,
    pub xmax: String,
}

pub fn url() -> String {
    match std::env::var(URL_ENV) {
        Ok(u) if !u.trim().is_empty() => u,
        _ => panic!(
            "{URL_ENV} is not set: CR-070 Postgres holdout tests need a test database \
             (they fail rather than skip)"
        ),
    }
}

impl Sandbox {
    pub async fn new(name: &str) -> Sandbox {
        let url = url();
        let admin = PgPoolOptions::new()
            .max_connections(4)
            .connect(&url)
            .await
            .unwrap_or_else(|e| panic!("connect {URL_ENV}: {e}"));
        // Unique per run without the wall clock (clippy bans SystemTime::now).
        let salt = RandomState::new().hash_one(SEQ.load(Ordering::Relaxed));
        let schema = format!(
            "cr070_{name}_{}_{}_{}",
            std::process::id(),
            salt % 1_000_000_000,
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        sqlx::query(AssertSqlSafe(format!("create schema {schema}")))
            .execute(&admin)
            .await
            .unwrap_or_else(|e| panic!("create schema {schema} (role needs CREATE): {e}"));
        sqlx::query(AssertSqlSafe(format!(
            "create table {schema}.outbox (like outbox including all)"
        )))
        .execute(&admin)
        .await
        .unwrap_or_else(|e| panic!("copy outbox into {schema}: {e}"));
        let opts = PgConnectOptions::from_str(&url)
            .unwrap_or_else(|e| panic!("parse {URL_ENV}: {e}"))
            .options([("search_path", schema.as_str())]);
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(opts)
            .await
            .unwrap_or_else(|e| panic!("connect store pool: {e}"));
        // The store pool must see the sandbox copy, not the shared table.
        let seen: String = sqlx::query_scalar("select current_schema()::text")
            .fetch_one(&pool)
            .await
            .unwrap_or_else(|e| panic!("current_schema: {e}"));
        assert_eq!(seen, schema, "store pool search_path is not the sandbox");
        Sandbox {
            admin,
            pool,
            schema,
        }
    }

    pub async fn drop_schema(self) {
        self.pool.close().await;
        let _ = sqlx::query(AssertSqlSafe(format!(
            "drop schema {} cascade",
            self.schema
        )))
        .execute(&self.admin)
        .await;
        self.admin.close().await;
    }

    /// Inserts one row. `due_s` / `until_s` are seconds relative to the DB
    /// `now()` (negative = past). `dest_class` and `gate_version` feed the
    /// U2.00j gate rule.
    #[allow(clippy::too_many_arguments)]
    pub async fn insert(
        &self,
        kind: &str,
        state: &str,
        due_s: i64,
        until_s: Option<i64>,
        attempts: i32,
        dest_class: Option<&str>,
        gate_version: Option<i32>,
    ) -> i64 {
        let sql = format!(
            "insert into {}.outbox (kind, payload, due_at, state, attempts, claim_until, dest_class, gate_version) \
             values ($1, '{{}}'::jsonb, now() + $2::bigint * interval '1 second', $3, $4, \
                     now() + $5::bigint * interval '1 second', $6, $7) returning id",
            self.schema
        );
        sqlx::query_scalar::<_, i64>(AssertSqlSafe(sql))
            .bind(kind)
            .bind(due_s)
            .bind(state)
            .bind(attempts)
            .bind(until_s)
            .bind(dest_class)
            .bind(gate_version)
            .fetch_one(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("insert {kind}/{state}: {e}"))
    }

    /// A due `NEW` row of `kind`, `due_s` seconds from now (negative = due).
    pub async fn new_row(&self, kind: &str, due_s: i64) -> i64 {
        self.insert(kind, "NEW", due_s, None, 0, None, None).await
    }

    pub async fn row(&self, id: i64) -> RowState {
        let sql = format!(
            "select id, kind, state, attempts, \
                    floor(extract(epoch from claim_until) * 1000000)::bigint as cu, \
                    floor(extract(epoch from due_at) * 1000000)::bigint as du, \
                    xmin::text as xmin_t, xmax::text as xmax_t \
             from {}.outbox where id = $1",
            self.schema
        );
        let r = sqlx::query(AssertSqlSafe(sql))
            .bind(id)
            .fetch_one(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("read row {id}: {e}"));
        RowState {
            id: r.get("id"),
            kind: r.get("kind"),
            state: r.get("state"),
            attempts: r.get("attempts"),
            claim_until: r.get("cu"),
            due_at: r.get("du"),
            xmin: r.get("xmin_t"),
            xmax: r.get("xmax_t"),
        }
    }

    pub async fn rows(&self, ids: &[i64]) -> Vec<RowState> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            out.push(self.row(*id).await);
        }
        out
    }

    /// `(due_at, id)` of every row, for the sort check.
    pub async fn due_of(&self, id: i64) -> (i64, i64) {
        let r = self.row(id).await;
        (r.due_at, r.id)
    }
}
