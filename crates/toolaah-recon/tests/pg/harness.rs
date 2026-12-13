//! Test database harness (copied from `toolaah-do/tests/pg/harness.rs`) and plain bound seed
//! inserts for the EOD day and the nightly figures.

#[path = "../../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::str::FromStr;
use std::sync::atomic::{AtomicI64, Ordering};

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool};
use toolaah_ports::IstDate;

/// Serialises the files that create or alter cluster-wide roles (0014, 0110) across tests and
/// concurrent runs; same key as the other raw-SQL harnesses.
const APPLY_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const APPLY_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";
/// Serialises the schema drops (one `DROP SCHEMA … CASCADE` locks every object of the schema).
const DROP_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_drop'))";

/// The EOD day every day test reads.
pub const DAY: IstDate = IstDate {
    year: 2026,
    month: 12,
    day: 10,
};

/// A fresh schema on the test database and a pool whose connections use it.
pub struct TestDb {
    pub opts: PgConnectOptions,
    pub schema: String,
    pub pool: PgPool,
}

/// Ids the nightly seed returns.
pub struct NightlySeed {
    pub le_a: i64,
    pub le_b: i64,
    pub le_c: i64,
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

    /// A legal entity and a party on it named `name`; returns `(legal_entity_id, party_id)`.
    pub async fn seed_party(&self, name: &str) -> (i64, i64) {
        let le: i64 = sqlx::query_scalar(
            "INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id",
        )
        .bind(format!("LE {name}"))
        .bind("24BBBBB0000B1Z5")
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let party: i64 = sqlx::query_scalar(
            "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(format!("P-{name}"))
        .bind(name)
        .bind(le)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        (le, party)
    }

    /// A CURRENT invoice `no` dated `date` (`YYYY-MM-DD`) on `party` with `payload` JSON text and
    /// `invoice_bar` weights, linked to DO `do_id` or else to a booking; returns its id. The bars
    /// go in while the row is RECEIVED (0221 guard), then the R-6 first-CURRENT update.
    pub async fn seed_invoice(
        &self,
        no: &str,
        date: &str,
        party: i64,
        do_id: Option<i64>,
        payload: &str,
        bars: &[i64],
    ) -> i64 {
        // `uq_inv_live_booking`: one live invoice per (party, booking), so each gets its own.
        static BOOKING: AtomicI64 = AtomicI64::new(1);
        let booking = match do_id {
            Some(_) => None,
            None => Some(BOOKING.fetch_add(1, Ordering::Relaxed)),
        };
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, \
             booking_id, do_id, document_date, payload) VALUES (1, $1, '2026-27', 'RECEIVED', \
             false, $2, $3, $4, $5::date, $6::jsonb) RETURNING id",
        )
        .bind(no)
        .bind(party)
        .bind(booking)
        .bind(do_id)
        .bind(date)
        .bind(payload)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        for (n, weight) in bars.iter().enumerate() {
            sqlx::query(
                "INSERT INTO invoice_bar (invoice_id, bar_no, weight_e4) VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(format!("{no}-{n}"))
            .bind(*weight)
            .execute(&self.pool)
            .await
            .unwrap();
        }
        sqlx::query(
            "UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, \
             version = version + 1 WHERE id = $1",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .unwrap();
        id
    }

    /// Moves a CURRENT invoice to SUPERSEDED.
    pub async fn supersede_invoice(&self, id: i64) {
        sqlx::query(
            "UPDATE invoice SET status = 'SUPERSEDED', is_current = false, \
             version = version + 1 WHERE id = $1",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .unwrap();
    }

    /// A doc of `kind` numbered `number` with one version per `(state, created_at)`, the last one
    /// current; returns the doc id.
    pub async fn seed_doc(&self, kind: &str, number: &str, versions: &[(&str, &str)]) -> i64 {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO doc (kind, number, current_ver) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(kind)
        .bind(number)
        .bind(i32::try_from(versions.len()).unwrap())
        .fetch_one(&self.pool)
        .await
        .unwrap();
        for (ver, (state, created_at)) in (1_i32..).zip(versions) {
            let body = format!("{{\"doc\":\"{number}\",\"ver\":{ver}}}");
            sqlx::query(
                "INSERT INTO asset (sha256, size, chunks, mime, state) \
                 VALUES (sha256(convert_to($1, 'UTF8')), octet_length($1), 1, 'application/json', 'COMPLETE')",
            )
            .bind(&body)
            .execute(&self.pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO doc_version (doc_id, ver, asset_sha256, state, template_ver, snapshot, \
                 created_at) VALUES ($1, $2, sha256(convert_to($3, 'UTF8')), $4, 0, $3::jsonb, \
                 $5::timestamptz)",
            )
            .bind(id)
            .bind(ver)
            .bind(&body)
            .bind(*state)
            .bind(*created_at)
            .execute(&self.pool)
            .await
            .unwrap();
        }
        id
    }

    /// The EOD day of the day tests (see `day.rs` for what each row checks).
    pub async fn seed_day(&self) {
        let (_, a) = self.seed_party("Party A").await;
        let (_, b) = self.seed_party("Party B").await;
        let (_, c) = self.seed_party("Party C").await;

        self.seed_invoice(
            "INV-A",
            "2026-12-10",
            a,
            None,
            r#"{"net_paise": 123456}"#,
            &[10_000, 15_000],
        )
        .await;
        self.seed_invoice(
            "INV-B",
            "2026-12-10",
            b,
            None,
            r#"{"net_paise": -500}"#,
            &[],
        )
        .await;
        let s = self
            .seed_invoice("INV-S", "2026-12-10", a, None, r#"{"net_paise": 1}"#, &[1])
            .await;
        self.supersede_invoice(s).await;
        self.seed_invoice("INV-O", "2026-12-11", a, None, r#"{"net_paise": 2}"#, &[2])
            .await;

        // DO-1: v1 SUPERSEDED the day before, v2 ISSUED on the day; linked invoice dated earlier.
        let do1 = self
            .seed_doc(
                "DO",
                "DO-1",
                &[
                    ("SUPERSEDED", "2026-12-09T10:00:00+05:30"),
                    ("ISSUED", "2026-12-10T18:00:00+05:30"),
                ],
            )
            .await;
        self.seed_invoice(
            "INV-D",
            "2026-12-09",
            c,
            Some(do1),
            r#"{"net_paise": 999}"#,
            &[30_000],
        )
        .await;
        // DO-2: SENT at 00:10 IST on the day (still the 9th in UTC); no linked invoice.
        self.seed_doc("DO", "DO-2", &[("SENT", "2026-12-10T00:10:00+05:30")])
            .await;
        // Not listed: current version SUPERSEDED, created the next IST day, not a DO, or a DRAFT.
        let ds = self
            .seed_doc("DO", "DO-S", &[("SUPERSEDED", "2026-12-10T12:00:00+05:30")])
            .await;
        self.seed_invoice(
            "INV-DS",
            "2026-12-09",
            c,
            Some(ds),
            r#"{"net_paise": 5}"#,
            &[5],
        )
        .await;
        self.seed_doc("DO", "DO-LATE", &[("ISSUED", "2026-12-10T20:00:00Z")])
            .await;
        self.seed_doc(
            "PROFORMA",
            "PF-1",
            &[("ISSUED", "2026-12-10T12:00:00+05:30")],
        )
        .await;
        self.seed_doc("DO", "DO-DRAFT", &[("DRAFT", "2026-12-10T12:00:00+05:30")])
            .await;
    }

    /// A FIXED_MCX silver trade of `party`; returns its id.
    pub async fn seed_trade(&self, party: i64, serial: i32) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
             premium_paise, mcx_paise, tax_profile, price_state, serial, ref, source, trade_day) \
             VALUES ('sell', 'normal', 'FIXED_MCX', $1, 1, 900000, 1500, 9000000, '{}'::jsonb, \
             'OPEN_PRICED', $2, $3, 'ui', DATE '2026-12-05') RETURNING id",
        )
        .bind(party)
        .bind(serial)
        .bind(format!("T{serial}"))
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A receipt of `trade`; returns its id.
    pub async fn seed_receipt(&self, trade: i64) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO receipt (trade_id, received_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(trade)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// A bar of `commodity` in `lot` at `seq` on `receipt`, supplied by `supplier`; returns its id.
    pub async fn seed_bar(
        &self,
        receipt: i64,
        supplier: i64,
        commodity: i64,
        lot: &str,
        seq: i32,
        weight: i64,
    ) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, \
             supplier_party_id) VALUES ($1, $2, $3, $4, $5, $6, 'Brand', $7) RETURNING id",
        )
        .bind(commodity)
        .bind(lot)
        .bind(seq)
        .bind(format!("{lot}#{seq}"))
        .bind(weight)
        .bind(receipt)
        .bind(supplier)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// An allocation of `bar` to `trade` in `state` with `package_qty`; returns its id.
    pub async fn seed_alloc(
        &self,
        bar: i64,
        trade: i64,
        state: &str,
        package_qty: Option<i64>,
    ) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO allocation (bar_id, trade_id, state, delivery_date, package_qty) \
             VALUES ($1, $2, $3, DATE '2026-12-06', $4) RETURNING id",
        )
        .bind(bar)
        .bind(trade)
        .bind(state)
        .bind(package_qty)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// An `excess_entry` row; returns its id.
    pub async fn seed_excess(
        &self,
        le: i64,
        commodity: i64,
        qty_delta: i64,
        alloc: i64,
        reverses: Option<i64>,
    ) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO excess_entry (legal_entity_id, commodity_id, qty_delta, alloc_id, \
             reverses_id) VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(le)
        .bind(commodity)
        .bind(qty_delta)
        .bind(alloc)
        .bind(reverses)
        .fetch_one(&self.pool)
        .await
        .unwrap()
    }

    /// The nightly figures of the nightly tests (see `nightly.rs` for what each row checks).
    pub async fn seed_nightly(&self) -> NightlySeed {
        const PKG: Option<i64> = Some(300_000);
        let (le_a, a) = self.seed_party("Nightly A").await;
        let (le_b, b) = self.seed_party("Nightly B").await;
        let (le_c, c) = self.seed_party("Nightly C").await;
        let (ta, tb, tc) = (
            self.seed_trade(a, 1).await,
            self.seed_trade(b, 2).await,
            self.seed_trade(c, 3).await,
        );
        let (ra, rb, rc) = (
            self.seed_receipt(ta).await,
            self.seed_receipt(tb).await,
            self.seed_receipt(tc).await,
        );

        // Lot B-LOT (clean, seq 1..2) to A: excess 10000 + 5000; the ledger matches.
        let b1 = self.seed_bar(ra, a, 1, "B-LOT", 1, 310_000).await;
        let b2 = self.seed_bar(ra, a, 1, "B-LOT", 2, 305_000).await;
        let a1 = self.seed_alloc(b1, ta, "COMMITTED", PKG).await;
        let a2 = self.seed_alloc(b2, ta, "BILLED", PKG).await;
        self.seed_excess(le_a, 1, 10_000, a1, None).await;
        self.seed_excess(le_a, 1, 5_000, a2, None).await;
        // A gold ledger row with no allocations of its own: balance 0 against 0.
        self.seed_excess(le_a, 2, 0, a1, None).await;

        // Lot Z-GAP (seq 1, 3) to B: the seq 3 bar's allocation is REVERSED and its ledger entry
        // reversed, so B balances only if REVERSED is excluded.
        let z1 = self.seed_bar(rb, b, 1, "Z-GAP", 1, 300_000).await;
        let z3 = self.seed_bar(rb, b, 1, "Z-GAP", 3, 302_000).await;
        self.seed_alloc(z1, tb, "COMMITTED", PKG).await;
        let rev = self.seed_alloc(z3, tb, "REVERSED", PKG).await;
        let e = self.seed_excess(le_b, 1, 2_000, rev, None).await;
        self.seed_excess(le_b, 1, -2_000, rev, Some(e)).await;

        // Lot a-lot (clean) to C: excess 500 against a ledger of 700.
        let l1 = self.seed_bar(rc, c, 1, "a-lot", 1, 300_500).await;
        let cl = self.seed_alloc(l1, tc, "COMMITTED", PKG).await;
        self.seed_excess(le_c, 1, 700, cl, None).await;

        NightlySeed { le_a, le_b, le_c }
    }
}

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `cr130_<name>_<pid>`, then every
/// `contracts/sql/*.sql` in name order; `None` (after printing the SKIP line) when the variable is
/// unset. The URL's role must be able to apply the migrations (the owner / superuser).
pub async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr130_{name}_{}", std::process::id());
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
