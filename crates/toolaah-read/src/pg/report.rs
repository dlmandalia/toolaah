//! `PgReportStore` / `PgReportTx`: `ReportStore` and `ReportTx` (pending_delivery/store.rs) on
//! Postgres, one READ ONLY REPEATABLE READ transaction per report with a 2 s statement timeout.

use std::sync::LazyLock;

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Postgres, Row, Transaction};

use super::error::map;
use crate::pending_delivery::{
    BEGIN_SQL, GroupRow, REPORT_SQL, ReportStore, ReportTx, STATEMENT_TIMEOUT_SQL, StoreError,
};

/// `toolaah_party::jid_lookup::PARTY_IDS_FOR_NUMBER_SQL`, restated: this crate does not depend on
/// `toolaah-party` (CR-056).
const PARTY_IDS_FOR_NUMBER_SQL: &str =
    "SELECT DISTINCT party_id FROM party_contact WHERE number = $1 ORDER BY party_id";

/// `toolaah_party::jid_lookup::DEST_CLASS_SQL`, restated for the same reason.
const DEST_CLASS_SQL: &str = "SELECT class FROM dest_jid WHERE jid = $1";

/// Wraps [`REPORT_SQL`] unchanged so every column decodes without a sqlx date feature: the
/// `grouping` integers become `= 1` booleans and `promised_date` becomes `"YYYY-MM-DD"` text. The
/// outer `ORDER BY` repeats the inner key on the inner columns, so row order is unchanged. `netted`
/// is the CR-062 column (0216, 0217; 04-lld/12-delta-v061-api.md §7).
const REPORT_HEAD: &str = "select r.g_party = 1 as g_party, r.g_date = 1 as g_date, \
     r.g_commodity = 1 as g_commodity, r.party_id, r.side, r.commodity_id, \
     to_char(r.promised_date, 'YYYY-MM-DD') as promised_date, r.booked, r.delivered, r.netted, \
     r.pending, r.incomplete_qty, r.short_awaiting_decision from (\n";

const REPORT_TAIL: &str = "\n) r order by r.g_party, r.party_id, r.side, r.g_commodity, \
     r.commodity_id, r.g_date, r.promised_date nulls last";

/// [`REPORT_HEAD`], [`REPORT_SQL`], [`REPORT_TAIL`]; constants only, no caller data.
static WRAPPED_REPORT_SQL: LazyLock<String> =
    LazyLock::new(|| [REPORT_HEAD, REPORT_SQL, REPORT_TAIL].concat());

/// `ReportStore` over a pool it owns.
#[derive(Clone, Debug)]
pub struct PgReportStore {
    pool: PgPool,
}

impl PgReportStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgReportStore {
        PgReportStore { pool }
    }
}

impl ReportStore for PgReportStore {
    type Tx = PgReportTx;

    /// `BEGIN` on the pool, then [`BEGIN_SQL`] and [`STATEMENT_TIMEOUT_SQL`]. On a failure the
    /// transaction is dropped, which rolls it back.
    async fn begin(&self) -> Result<PgReportTx, StoreError> {
        let mut tx = self.pool.begin().await.map_err(map)?;
        sqlx::query(BEGIN_SQL)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        sqlx::query(STATEMENT_TIMEOUT_SQL)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(PgReportTx { tx })
    }
}

/// One open report transaction. Dropping it without [`ReportTx::commit`] rolls back.
#[derive(Debug)]
pub struct PgReportTx {
    tx: Transaction<'static, Postgres>,
}

impl ReportTx for PgReportTx {
    async fn report_rows(&mut self, party_id: Option<i64>) -> Result<Vec<GroupRow>, StoreError> {
        let rows = sqlx::query(WRAPPED_REPORT_SQL.as_str())
            .bind(party_id)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(map)?;
        rows.iter()
            .map(group_row)
            .collect::<Result<_, _>>()
            .map_err(map)
    }

    async fn party_ids_for_number(&mut self, number: &str) -> Result<Vec<i64>, StoreError> {
        sqlx::query_scalar(PARTY_IDS_FOR_NUMBER_SQL)
            .bind(number)
            .fetch_all(&mut *self.tx)
            .await
            .map_err(map)
    }

    async fn dest_class(&mut self, chat_jid: &str) -> Result<Option<String>, StoreError> {
        sqlx::query_scalar(DEST_CLASS_SQL)
            .bind(chat_jid)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(map)
    }

    async fn commit(self) -> Result<(), StoreError> {
        self.tx.commit().await.map_err(map)
    }
}

/// One wrapped report row, field for field.
fn group_row(r: &PgRow) -> Result<GroupRow, sqlx::Error> {
    Ok(GroupRow {
        g_party: r.try_get("g_party")?,
        g_date: r.try_get("g_date")?,
        g_commodity: r.try_get("g_commodity")?,
        party_id: r.try_get("party_id")?,
        side: r.try_get("side")?,
        commodity_id: r.try_get("commodity_id")?,
        promised_date: r.try_get("promised_date")?,
        booked: r.try_get("booked")?,
        delivered: r.try_get("delivered")?,
        netted: r.try_get("netted")?,
        pending: r.try_get("pending")?,
        incomplete_qty: r.try_get("incomplete_qty")?,
        short_awaiting_decision: r.try_get("short_awaiting_decision")?,
    })
}
