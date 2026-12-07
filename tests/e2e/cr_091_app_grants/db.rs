//! Per-test Postgres database for the CR-091 holdout tests: a fresh
//! database with `contracts/sql/*.sql` applied in name order, an owner
//! connection for seeding, and a `toolaah_app` connection for the
//! statements under test.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};

use sqlx::postgres::{PgConnectOptions, PgConnection};
use sqlx::{AssertSqlSafe, Connection, Row};

use super::migration;

pub const URL_ENV: &str = "TOOLAAH_TEST_PG_URL";

static SEQ: AtomicU64 = AtomicU64::new(0);

pub fn url() -> String {
    match std::env::var(URL_ENV) {
        Ok(u) if !u.trim().is_empty() => u,
        _ => panic!(
            "{URL_ENV} is not set: CR-091 Postgres holdout tests need a PG16 superuser URL \
             (they fail rather than skip)"
        ),
    }
}

pub struct TestDb {
    pub name: String,
    admin_url: String,
    opts: PgConnectOptions,
    /// Owner / superuser connection to the test database (seeding).
    pub su: PgConnection,
}

/// SQLSTATE of a sqlx error, if it came from the server.
pub fn code(e: &sqlx::Error) -> Option<String> {
    e.as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.into_owned())
}

pub fn expect_code<T: std::fmt::Debug>(r: Result<T, sqlx::Error>, want: &str, what: &str) {
    match r {
        Ok(v) => panic!("{what}: expected SQLSTATE {want}, but it succeeded ({v:?})"),
        Err(e) => assert_eq!(
            code(&e).as_deref(),
            Some(want),
            "{what}: expected SQLSTATE {want}, got {e}"
        ),
    }
}

/// 42501, and the message names the table.
pub fn expect_denied<T: std::fmt::Debug>(r: Result<T, sqlx::Error>, table: &str, what: &str) {
    match r {
        Ok(v) => panic!("{what}: expected 42501 permission denied, but it succeeded ({v:?})"),
        Err(e) => {
            assert_eq!(code(&e).as_deref(), Some("42501"), "{what}: got {e}");
            let msg = e.to_string();
            assert!(
                msg.contains(table),
                "{what}: 42501 message should name `{table}`: {msg}"
            );
        }
    }
}

pub async fn apply_file(conn: &mut PgConnection, p: &Path) {
    let sql = std::fs::read_to_string(p).unwrap();
    sqlx::raw_sql(AssertSqlSafe(sql))
        .execute(&mut *conn)
        .await
        .unwrap_or_else(|e| panic!("apply {}: {e}", migration::name(p)));
}

impl TestDb {
    /// A fresh database with every migration applied.
    pub async fn full(tag: &str) -> TestDb {
        Self::new(tag, None).await
    }

    /// A fresh database with only the files that sort below `before`.
    pub async fn before(tag: &str, before: &Path) -> TestDb {
        Self::new(tag, Some(before.to_path_buf())).await
    }

    async fn new(tag: &str, before: Option<PathBuf>) -> TestDb {
        let admin_url = url();
        let salt = RandomState::new().hash_one(SEQ.load(Ordering::Relaxed)) % 1_000_000_000;
        let name = format!(
            "cr091_{tag}_{}_{}_{salt}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let mut admin = PgConnection::connect(&admin_url)
            .await
            .unwrap_or_else(|e| panic!("connect {URL_ENV}: {e}"));
        let su_role: bool =
            sqlx::query_scalar("select rolsuper from pg_roles where rolname = current_user")
                .fetch_one(&mut admin)
                .await
                .unwrap();
        assert!(
            su_role,
            "{URL_ENV} must be a superuser URL (CREATE DATABASE, SET ROLE)"
        );
        sqlx::query(AssertSqlSafe(format!("create database {name}")))
            .execute(&mut admin)
            .await
            .unwrap_or_else(|e| panic!("create database {name}: {e}"));
        admin.close().await.ok();

        let opts = PgConnectOptions::from_str(&admin_url)
            .unwrap_or_else(|e| panic!("parse {URL_ENV}: {e}"))
            .database(&name);
        let mut su = PgConnection::connect_with(&opts)
            .await
            .unwrap_or_else(|e| panic!("connect {name}: {e}"));
        let ver: i32 = sqlx::query_scalar("select current_setting('server_version_num')::int")
            .fetch_one(&mut su)
            .await
            .unwrap();
        assert!(
            ver >= 160_000,
            "CR-091 needs PostgreSQL 16+, server is {ver}"
        );
        for f in migration::all_files() {
            if let Some(b) = &before
                && f.file_name() >= b.file_name()
            {
                continue;
            }
            apply_file(&mut su, &f).await;
        }
        TestDb {
            name,
            admin_url,
            opts,
            su,
        }
    }

    /// A connection whose `current_user` is `toolaah_app`, not a superuser.
    pub async fn app(&self) -> PgConnection {
        let mut c = PgConnection::connect_with(&self.opts)
            .await
            .unwrap_or_else(|e| panic!("connect {}: {e}", self.name));
        sqlx::query("set role toolaah_app")
            .execute(&mut c)
            .await
            .unwrap_or_else(|e| panic!("set role toolaah_app: {e}"));
        let row = sqlx::query(
            "select current_user::text as u, \
                    (select rolsuper from pg_roles where rolname = current_user) as s, \
                    (select rolbypassrls from pg_roles where rolname = current_user) as b",
        )
        .fetch_one(&mut c)
        .await
        .unwrap();
        assert_eq!(row.get::<String, _>("u"), "toolaah_app");
        assert!(
            !row.get::<bool, _>("s"),
            "toolaah_app must not be a superuser"
        );
        assert!(!row.get::<bool, _>("b"), "toolaah_app must not bypass RLS");
        c
    }

    pub async fn drop(self) {
        let TestDb {
            name,
            admin_url,
            su,
            ..
        } = self;
        su.close().await.ok();
        if let Ok(mut admin) = PgConnection::connect(&admin_url).await {
            let _ = sqlx::query(AssertSqlSafe(format!(
                "drop database if exists {name} with (force)"
            )))
            .execute(&mut admin)
            .await;
            admin.close().await.ok();
        }
    }
}

/// Every explicit or default privilege on every relation and column in
/// `public`, for every grantee: (relation, column or "", grantee, privilege).
/// A NULL relacl is expanded with `acldefault`, so the owner's implicit
/// privileges never show up as a change when a first GRANT lands.
pub async fn priv_dump(c: &mut PgConnection) -> BTreeSet<(String, String, String, String)> {
    let rows = sqlx::query(
        "select c.relname::text as rel, ''::text as col, \
                case when a.grantee = 0 then 'PUBLIC' else a.grantee::regrole::text end as who, \
                a.privilege_type::text as p \
           from pg_class c \
           join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public' \
           cross join lateral aclexplode(coalesce(c.relacl, acldefault( \
                case when c.relkind = 'S' then 's'::\"char\" else 'r'::\"char\" end, c.relowner))) a \
          where c.relkind in ('r', 'v', 'm', 'S', 'p', 'f') \
         union all \
         select c.relname::text, at.attname::text, \
                case when a.grantee = 0 then 'PUBLIC' else a.grantee::regrole::text end, \
                a.privilege_type::text \
           from pg_class c \
           join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public' \
           join pg_attribute at on at.attrelid = c.oid and at.attnum > 0 and not at.attisdropped \
           cross join lateral aclexplode(at.attacl) a \
          where at.attacl is not null",
    )
    .fetch_all(&mut *c)
    .await
    .unwrap();
    rows.into_iter()
        .map(|r| (r.get("rel"), r.get("col"), r.get("who"), r.get("p")))
        .collect()
}

/// Seeded rows the statements under test reference.
pub struct Seed {
    pub do_series: i64,
    pub cn_series: i64,
    pub trade_id: i64,
    pub ask_id: i64,
    pub ask2_id: i64,
    pub note_id: i64,
}

/// Seeds an issuer, a DO and a CN series, a party, a trade, two
/// `settle_prem` asks and an ISSUED CN note, as the owner.
pub async fn seed(su: &mut PgConnection) -> Seed {
    let issuer: i64 = sqlx::query_scalar(
        "insert into issuer (legal_co, gstin, fy_series) values ('CR091 Co', '24AAAAA0000A1Z5', '26-27') returning id",
    )
    .fetch_one(&mut *su)
    .await
    .expect("seed issuer");
    let do_series: i64 = sqlx::query_scalar(
        "insert into series (issuer_id, kind, fy, next_no) values ($1, 'DO', '26-27', 1) returning id",
    )
    .bind(issuer)
    .fetch_one(&mut *su)
    .await
    .expect("seed DO series");
    let cn_series: i64 = sqlx::query_scalar(
        "insert into series (issuer_id, kind, fy, next_no) values ($1, 'CN', '26-27', 1) returning id",
    )
    .bind(issuer)
    .fetch_one(&mut *su)
    .await
    .expect("seed CN series");
    let le: i64 = sqlx::query_scalar(
        "insert into legal_entity (name, gstin) values ('CR091 Party', '24BBBBB0000B1Z5') returning id",
    )
    .fetch_one(&mut *su)
    .await
    .expect("seed legal_entity");
    let party: i64 = sqlx::query_scalar(
        "insert into party (code, display_name, legal_entity_id) values ('cr091p', 'CR091 Party', $1) returning id",
    )
    .bind(le)
    .fetch_one(&mut *su)
    .await
    .expect("seed party");
    let trade_id: i64 = sqlx::query_scalar(
        "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
                            tax_profile, price_state, serial, ref, source, trade_day) \
         values ('sell', 'normal', 'FIXED_MCX', $1, (select id from commodity where code = 'silver'), \
                 300000, '{}'::jsonb, 'OPEN_PRICED', 91, 'CR091-S-91', 'ui', date '2026-12-07') \
         returning id",
    )
    .bind(party)
    .fetch_one(&mut *su)
    .await
    .expect("seed trade");
    let mut asks = Vec::new();
    for q in ["Q-CR091-1", "Q-CR091-2"] {
        let id: i64 = sqlx::query_scalar(
            "insert into ask (q_no, kind, chat_jid, payload, state) \
             values ($1, 'settle_prem', '919800000000@s.whatsapp.net', '{}'::jsonb, 'OPEN') returning id",
        )
        .bind(q)
        .fetch_one(&mut *su)
        .await
        .expect("seed ask");
        asks.push(id);
    }
    let note_id: i64 = sqlx::query_scalar(
        "insert into note (issuer_id, fy, kind, status) values ($1, '26-27', 'CN', 'ISSUED') returning id",
    )
    .bind(issuer)
    .fetch_one(&mut *su)
    .await
    .expect("seed note");
    Seed {
        do_series,
        cn_series,
        trade_id,
        ask_id: asks[0],
        ask2_id: asks[1],
        note_id,
    }
}
