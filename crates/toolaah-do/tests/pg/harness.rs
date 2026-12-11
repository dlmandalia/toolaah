//! Test database harness (copied from `toolaah-core-bin/tests/common/mod.rs` `test_db`) and plain
//! bound seed inserts.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;
use std::sync::atomic::{AtomicI32, Ordering};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";
/// Serialises the schema drops (one `DROP SCHEMA … CASCADE` locks every object of the schema).
const DROP_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_drop'))";

/// A fresh schema on the test database and a pool whose connections use it.
pub struct TestDb {
    pub opts: PgConnectOptions,
    pub schema: String,
    pub pool: PgPool,
}

impl TestDb {
    pub async fn drop_schema(self) {
        self.pool.close().await;
        let mut c = PgConnection::connect_with(&self.opts).await.unwrap();
        // The session lock is released when `c` closes.
        sqlx::raw_sql(DROP_LOCK).execute(&mut c).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }

    /// `select count(*) from <table>` for the three DO tables.
    pub async fn counts(&self) -> (i64, i64, i64) {
        let doc: i64 = sqlx::query_scalar("SELECT count(*) FROM doc")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let ver: i64 = sqlx::query_scalar("SELECT count(*) FROM doc_version")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let num: i64 = sqlx::query_scalar("SELECT count(*) FROM do_number")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        (doc, ver, num)
    }

    /// `(doc, doc_version, do_number, asset, asset_chunk, event)` row counts (CR-094).
    pub async fn pack_counts(&self) -> (i64, i64, i64, i64, i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM doc), (SELECT count(*) FROM doc_version), \
             (SELECT count(*) FROM do_number), (SELECT count(*) FROM asset), \
             (SELECT count(*) FROM asset_chunk), (SELECT count(*) FROM event)",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// `doc.version` of every doc, by id.
    pub async fn doc_versions(&self) -> Vec<(i64, i32)> {
        sqlx::query_as("SELECT id, version FROM doc ORDER BY id")
            .fetch_all(&self.pool)
            .await
            .unwrap()
    }

    /// Counts plus every `doc.version`: equal before and after an error path means nothing was written.
    pub async fn snapshot(&self) -> ((i64, i64, i64), Vec<(i64, i32)>) {
        (self.counts().await, self.doc_versions().await)
    }

    pub async fn seed_issuer(&self) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind("Trade Co")
        .bind("24AAAAA0000A1Z5")
        .bind("26-27")
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn seed_party(&self) -> i64 {
        let n = next();
        let le: i64 = sqlx::query_scalar(
            "INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id",
        )
        .bind(format!("LE {n}"))
        .bind("24BBBBB0000B1Z5")
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query_scalar(
            "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(format!("P{n}"))
        .bind(format!("Party {n}"))
        .bind(le)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A FIXED_MCX silver trade with the given price state and `tax_profile` JSON text.
    pub async fn seed_trade(&self, party: i64, price_state: &str, tax_profile: &str) -> i64 {
        let n = next();
        sqlx::query_scalar(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             premium_paise, mcx_paise, tax_profile, price_state, serial, ref, source, trade_day) \
             VALUES ('sell', 'normal', 'FIXED_MCX', $1, 1, 300000, 1500, 9000000, $2::jsonb, $3, \
             $4, $5, 'ui', DATE '2026-12-05') RETURNING id",
        )
        .bind(party)
        .bind(tax_profile)
        .bind(price_state)
        .bind(n)
        .bind(format!("T{n}"))
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    pub async fn void_trade(&self, id: i64) {
        sqlx::query("UPDATE trade SET void = true WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// A bar of `weight` allotted to `trade` with allocation `state`; returns the bar id.
    pub async fn seed_alloc(&self, trade: i64, weight: i64, state: &str) -> i64 {
        let n = next();
        let receipt: i64 = sqlx::query_scalar(
            "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        // 0007: brand and supplier are required; a brand per bar keeps `bar_dup_key_uq` clear.
        let bar: i64 = sqlx::query_scalar(
            "INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id) \
             VALUES (1, $1, 1, $2, $3, $1, (SELECT counterparty_id FROM trade WHERE id = $4)) \
             RETURNING id",
        )
        .bind(format!("L{n}"))
        .bind(weight)
        .bind(receipt)
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO allocation (bar_id, trade_id, state, delivery_date) \
             VALUES ($1, $2, $3, DATE '2026-12-06')",
        )
        .bind(bar)
        .bind(trade)
        .bind(state)
        .execute(&self.pool)
        .await
        .unwrap();
        bar
    }

    /// A doc of `kind` at v1 in `state`, on a one-chunk asset; returns the doc id.
    pub async fn seed_doc(&self, kind: &str, state: &str) -> i64 {
        let body = format!("{{\"seed\":{}}}", next());
        sqlx::query(
            "INSERT INTO asset (sha256, size, chunks, mime, state) \
             VALUES (sha256(convert_to($1, 'UTF8')), octet_length($1), 1, 'application/json', 'COMPLETE')",
        )
        .bind(&body)
        .execute(&self.pool)
        .await
        .unwrap();
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO doc (kind, vault_id, current_ver) VALUES ($1, 1, 1) RETURNING id",
        )
        .bind(kind)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO doc_version (doc_id, ver, asset_sha256, state, template_ver, snapshot) \
             VALUES ($1, 1, sha256(convert_to($2, 'UTF8')), $3, 0, $2::jsonb)",
        )
        .bind(id)
        .bind(&body)
        .bind(state)
        .execute(&self.pool)
        .await
        .unwrap();
        id
    }

    /// A CURRENT, issued invoice `no` on `party`, linked to `booking` (or not), with `payload`
    /// JSON text; returns its id. Seeded as the owner: RECEIVED, then the R-6 first-CURRENT CAS.
    pub async fn seed_invoice(
        &self,
        no: &str,
        party: i64,
        booking: Option<i64>,
        payload: &str,
    ) -> i64 {
        self.seed_invoice_bars(no, party, booking, payload, &[])
            .await
    }

    /// As [`TestDb::seed_invoice`], with `invoice_bar` rows `(bar_no, weight_e4)` inserted while the
    /// row is still RECEIVED (the 0221 guard refuses bars on an issued invoice).
    pub async fn seed_invoice_bars(
        &self,
        no: &str,
        party: i64,
        booking: Option<i64>,
        payload: &str,
        bars: &[(&str, i64)],
    ) -> i64 {
        self.seed_issuer_invoice(1, no, party, booking, payload, bars)
            .await
    }

    /// As [`TestDb::seed_invoice_bars`], on issuer `issuer` (CR-103).
    pub async fn seed_issuer_invoice(
        &self,
        issuer: i64,
        no: &str,
        party: i64,
        booking: Option<i64>,
        payload: &str,
        bars: &[(&str, i64)],
    ) -> i64 {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, \
             booking_id, payload) VALUES ($5, $1, '2026-27', 'RECEIVED', false, $2, $3, $4::jsonb) \
             RETURNING id",
        )
        .bind(no)
        .bind(party)
        .bind(booking)
        .bind(payload)
        .bind(issuer)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        for (bar_no, weight) in bars {
            self.seed_invoice_bar(id, bar_no, *weight).await;
        }
        sqlx::query(
            "UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, \
             issued_at = clock_timestamp(), version = version + 1 WHERE id = $1",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .unwrap();
        id
    }

    /// A RECEIVED invoice `no` (not issued) on `party`, no booking; returns its id.
    pub async fn seed_received_invoice(&self, no: &str, party: i64, payload: &str) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, payload) \
             VALUES (1, $1, '2026-27', 'RECEIVED', false, $2, $3::jsonb) RETURNING id",
        )
        .bind(no)
        .bind(party)
        .bind(payload)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A per-trade `invoice_line` of `trade` on `invoice`.
    pub async fn seed_invoice_line(&self, invoice: i64, trade: i64) {
        sqlx::query(
            "INSERT INTO invoice_line (invoice_id, trade_id, rate_paise) VALUES ($1, $2, 100)",
        )
        .bind(invoice)
        .bind(trade)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// One `invoice_bar` row (the invoice must not be issued yet: 0221 guard).
    pub async fn seed_invoice_bar(&self, invoice: i64, bar_no: &str, weight: i64) {
        sqlx::query("INSERT INTO invoice_bar (invoice_id, bar_no, weight_e4) VALUES ($1, $2, $3)")
            .bind(invoice)
            .bind(bar_no)
            .bind(weight)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// Sets `bar.bar_no` of a seeded bar.
    pub async fn set_bar_no(&self, bar: i64, bar_no: &str) {
        sqlx::query("UPDATE bar SET bar_no = $2 WHERE id = $1")
            .bind(bar)
            .bind(bar_no)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// `(do_id, version)` of an invoice.
    pub async fn invoice_link(&self, id: i64) -> (Option<i64>, i32) {
        sqlx::query_as("SELECT do_id, version FROM invoice WHERE id = $1")
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    /// `(event rows with action do_invoice_conflict, every event row, outbox rows to the LKS group)`.
    pub async fn alerts(&self) -> (i64, i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM event WHERE action = 'do_invoice_conflict'), \
             (SELECT count(*) FROM event), \
             (SELECT count(*) FROM outbox WHERE kind = 'wa_reply' AND dest_class = 'lks_group')",
        )
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// `doc_version.state` of `(doc, ver)`.
    pub async fn version_state(&self, doc: i64, ver: i32) -> String {
        sqlx::query_scalar("SELECT state FROM doc_version WHERE doc_id = $1 AND ver = $2")
            .bind(doc)
            .bind(ver)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

/// A process-unique counter for serials, refs, lots and codes.
fn next() -> i32 {
    static N: AtomicI32 = AtomicI32::new(1);
    N.fetch_add(1, Ordering::Relaxed)
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `u2_00f_<name>_<pid>`, then every
/// `contracts/sql/*.sql` in name order (CR-082 needs invoice, invoice_line, invoice_bar, outbox,
/// event and ledger_head); `None` (after printing the SKIP line) when the variable is unset. The
/// URL's role must be able to apply the migrations (the owner / superuser).
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("u2_00f_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut lock = PgConnection::connect_with(&base).await.unwrap();
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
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
        let applied = sqlx::raw_sql(AssertSqlSafe(sql)).execute(&mut c).await;
        if roles {
            sqlx::raw_sql(APPLY_UNLOCK)
                .execute(&mut lock)
                .await
                .unwrap();
        }
        if let Err(e) = applied {
            panic!("apply {}: {e}", f.display());
        }
    }
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts.clone())
        .await
        .unwrap();
    Some(TestDb { opts, schema, pool })
}
