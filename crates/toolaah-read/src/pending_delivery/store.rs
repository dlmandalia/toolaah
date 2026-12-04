//! Read-transaction seam for the pending-delivery report (data.md §5; api.md §2 m2). It has no
//! write method.

use std::future::Future;

use toolaah_ports::Error;

/// Opens the report transaction; the adapter runs it right after `BEGIN`.
pub const BEGIN_SQL: &str = "SET TRANSACTION READ ONLY, ISOLATION LEVEL REPEATABLE READ";

/// The adapter runs this after [`BEGIN_SQL`], so every statement in the transaction has 2 s.
pub const STATEMENT_TIMEOUT_SQL: &str = "SET LOCAL statement_timeout = '2s'";

/// The FR-157 report statement; `$1` is the party id or null. One statement, no row-lock clause.
pub const REPORT_SQL: &str = include_str!("report.sql");

/// One row of [`REPORT_SQL`]. The `g_*` flags are `GROUPING(...)` = 1 (rolled up).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupRow {
    /// `GROUPING(counterparty_id)`.
    pub g_party: bool,
    /// `GROUPING(promised_date)`.
    pub g_date: bool,
    /// `GROUPING(commodity_id)`.
    pub g_commodity: bool,
    /// `trade.counterparty_id`, `None` when rolled up.
    pub party_id: Option<i64>,
    /// `"buy"` or `"sell"`; never rolled up.
    pub side: String,
    /// `trade.commodity_id`, `None` when rolled up.
    pub commodity_id: Option<i64>,
    /// `"YYYY-MM-DD"`; `None` when rolled up or, with `g_date = false`, the 'No date' row.
    pub promised_date: Option<String>,
    /// `SUM(qty)`, 1e-4 base unit.
    pub booked: i64,
    /// `SUM(LEAST(delivered_qty, qty))`.
    pub delivered: i64,
    /// `SUM(pending)`.
    pub pending: i64,
    /// `SUM(pending)` over `trade_type = 'INCOMPLETE'` (m1).
    pub incomplete_qty: i64,
    /// Any trade in the group has an OPEN `carry_settle` ask (FR-56).
    pub short_awaiting_decision: bool,
}

/// A store failure. `StatementTimeout` is Postgres 57014 (`statement_timeout`); anything else is
/// `Other`.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // `Other` carries `toolaah_ports::Error` by value.
pub enum StoreError {
    /// SQLSTATE 57014.
    StatementTimeout,
    /// Any other failure, passed through unchanged.
    Other(Error),
}

/// Opens report transactions.
pub trait ReportStore: Send + Sync {
    /// The open transaction handle.
    type Tx: ReportTx;

    /// `BEGIN`, then [`BEGIN_SQL`] and [`STATEMENT_TIMEOUT_SQL`]. Dropping the handle without
    /// [`ReportTx::commit`] rolls it back.
    fn begin(&self) -> impl Future<Output = Result<Self::Tx, StoreError>> + Send;
}

/// One READ ONLY REPEATABLE READ transaction: the actor reads and the report query share it (m2).
pub trait ReportTx: Send {
    /// [`REPORT_SQL`] with `$1 = party_id`.
    fn report_rows(
        &mut self,
        party_id: Option<i64>,
    ) -> impl Future<Output = Result<Vec<GroupRow>, StoreError>> + Send;

    /// Distinct `party_contact.party_id`s for a normalised number
    /// (`toolaah_party::jid_lookup::PARTY_IDS_FOR_NUMBER_SQL`).
    fn party_ids_for_number(
        &mut self,
        number: &str,
    ) -> impl Future<Output = Result<Vec<i64>, StoreError>> + Send;

    /// `dest_jid.class` for a chat JID (`toolaah_party::jid_lookup::DEST_CLASS_SQL`).
    fn dest_class(
        &mut self,
        chat_jid: &str,
    ) -> impl Future<Output = Result<Option<String>, StoreError>> + Send;

    /// `COMMIT` of the read-only transaction.
    fn commit(self) -> impl Future<Output = Result<(), StoreError>> + Send;
}
