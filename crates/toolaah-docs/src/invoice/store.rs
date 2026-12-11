//! Store seams for the invoice txns. Every method runs in the caller's txn and names the
//! [`super::sql`] constant(s) it runs. No method deletes an invoice, updates `invoice_adjust`, or
//! writes amounts on `note`, `settlement`, the ledger or the sheet; the only invoice UPDATEs are the
//! three CAS statements (CR-082: the confirm CAS 2 also carries the old row's `do_id` to the new row;
//! the pack stamp of `do_id` is M16's, in toolaah-do).

use std::future::Future;

use toolaah_ports::{IstDate, Tx};

use super::error::{InvoiceError, StoreError};

/// `invoice.status` (data.md §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InvoiceStatus {
    Received,
    Current,
    Superseded,
}

impl InvoiceStatus {
    /// The column value.
    pub const fn as_str(self) -> &'static str {
        match self {
            InvoiceStatus::Received => "RECEIVED",
            InvoiceStatus::Current => "CURRENT",
            InvoiceStatus::Superseded => "SUPERSEDED",
        }
    }
}

/// Unlocked read of one invoice ([`super::sql::INVOICE_READ`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvoiceHead {
    pub id: i64,
    pub booking_id: Option<i64>,
    pub invoice_no: String,
}

/// One locked invoice row. `net_paise` and `sheet_posted` are parsed from `payload` by the adapter.
/// Every statement that returns it ends its column list with `do_id`, which confirm reads from the
/// locked old row for the CR-104 DO block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvoiceRow {
    pub id: i64,
    pub status: InvoiceStatus,
    pub version: i32,
    pub invoice_no: String,
    pub booking_id: Option<i64>,
    pub chain_root_id: Option<i64>,
    pub supersedes_id: Option<i64>,
    /// Invoice net in paise (api.md §3 net-rate unit).
    pub net_paise: i64,
    /// The sheet row of this invoice was already posted (txn.md §3 sheet mirror).
    pub sheet_posted: bool,
    /// The linked DO (`doc.id`, CR-082); kept across a `-Rk` reissue.
    pub do_id: Option<i64>,
}

/// Ingest request (api.md §1 `POST /v1/invoices`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IngestRequest {
    pub issuer_id: i64,
    pub invoice_no: String,
    /// `None`: derived from `document_date`, else `Clock::today_ist`, and frozen.
    pub fy: Option<String>,
    pub document_date: Option<IstDate>,
    pub party_id: Option<i64>,
    pub booking_id: Option<i64>,
    pub do_id: Option<i64>,
    /// `payload` as JSON object text.
    pub payload: String,
    pub actor: String,
}

/// An LKS group notice; the adapter renders the outbox payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LksNotice {
    /// First-CURRENT loser (txn.md §2): the invoice stays RECEIVED and needs an FR-156 bind.
    BindNeeded { invoice_id: i64 },
    /// FR-156 prompt (txn.md §6).
    Prompt {
        token: String,
        old_invoice_id: i64,
        new_invoice_id: i64,
        text: String,
    },
    /// Confirmed supersede (txn.md §3).
    Superseded {
        old_invoice_id: i64,
        new_invoice_id: i64,
    },
}

/// One FR-2 event appended after the `ledger_head` lock (contracts/events/invoice.yaml).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvoiceEvent {
    pub action: &'static str,
    pub object_type: &'static str,
    pub object_id: String,
    pub actor: String,
}

/// Invoice rows, links, outbox rows and the ledger head, inside the caller's txn.
pub trait InvoiceStore: Sync {
    /// Runs [`super::sql::INVOICE_READ`]: the existing rows among `ids`, by id.
    fn read_invoices(
        &self,
        tx: &mut Box<dyn Tx>,
        ids: &[i64],
    ) -> impl Future<Output = Result<Vec<InvoiceHead>, StoreError>> + Send;

    /// Runs [`super::sql::TRADE_SHARE`] for the linked bookings `ids` (ascending).
    fn lock_trades(
        &self,
        tx: &mut Box<dyn Tx>,
        ids: &[i64],
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_INSERT`]; returns the new id.
    fn insert_received(
        &self,
        tx: &mut Box<dyn Tx>,
        req: &IngestRequest,
        fy: &str,
    ) -> impl Future<Output = Result<i64, StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_BAR_INSERT`] with the new invoice id and `payload` (the ingest
    /// request's JSON text); returns the rows inserted.
    fn insert_bars(
        &self,
        tx: &mut Box<dyn Tx>,
        invoice_id: i64,
        payload: &str,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_LOCK_RECEIVED`]; `None` when the row is not RECEIVED.
    fn lock_received(
        &self,
        tx: &mut Box<dyn Tx>,
        id: i64,
    ) -> impl Future<Output = Result<Option<InvoiceRow>, StoreError>> + Send;

    /// Runs [`super::sql::SAVEPOINT_FIRST_CURRENT`].
    fn savepoint_first_current(
        &self,
        tx: &mut Box<dyn Tx>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_FIRST_CURRENT_CAS`]; returns the rows updated.
    fn cas_first_current(
        &self,
        tx: &mut Box<dyn Tx>,
        id: i64,
        expected_version: i32,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Runs [`super::sql::ROLLBACK_FIRST_CURRENT`].
    fn rollback_first_current(
        &self,
        tx: &mut Box<dyn Tx>,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Runs [`super::sql::OUTBOX_NOTIFY_LKS`].
    fn enqueue_lks(
        &self,
        tx: &mut Box<dyn Tx>,
        notice: &LksNotice,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Runs [`super::sql::LEDGER_HEAD`], then appends `events` in order (none: lock only).
    fn append_events(
        &self,
        tx: &mut Box<dyn Tx>,
        events: &[InvoiceEvent],
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Runs [`super::sql::MSG_CLAIM_LOCK`]; `false` when there is no live claim for `key`.
    fn lock_msg_claim(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
    ) -> impl Future<Output = Result<bool, StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_LOCK_PAIR`] for `low < high`; the rows found, by id.
    fn lock_pair(
        &self,
        tx: &mut Box<dyn Tx>,
        low: i64,
        high: i64,
    ) -> impl Future<Output = Result<Vec<InvoiceRow>, StoreError>> + Send;

    /// Runs [`super::sql::BIND_PROMPT_SHARE`]; the `(old, new)` pair the token names, if any.
    fn share_bind_prompt(
        &self,
        tx: &mut Box<dyn Tx>,
        token: &str,
    ) -> impl Future<Output = Result<Option<(i64, i64)>, StoreError>> + Send;

    /// Runs [`super::sql::DO_CURRENT_REV`]: the current ISSUED revision of DO `do_id`; `None` when
    /// no row matches (CR-104).
    fn do_current_rev(
        &self,
        tx: &mut Box<dyn Tx>,
        do_id: i64,
    ) -> impl Future<Output = Result<Option<i16>, StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_SUPERSEDE_OLD_CAS`]; returns the rows updated.
    fn cas_supersede_old(
        &self,
        tx: &mut Box<dyn Tx>,
        old_id: i64,
        new_id: i64,
        expected_version: i32,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_CURRENT_NEW_CAS`]; returns the rows updated.
    fn cas_current_new(
        &self,
        tx: &mut Box<dyn Tx>,
        new_id: i64,
        old_id: i64,
        chain_root_id: i64,
        expected_version: i32,
    ) -> impl Future<Output = Result<u64, StoreError>> + Send;

    /// Runs [`super::sql::SETTLEMENT_SHARE`] for the linked bookings `trade_ids`.
    fn share_settlements(
        &self,
        tx: &mut Box<dyn Tx>,
        trade_ids: &[i64],
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Runs [`super::sql::OUTBOX_SHEET_MIRROR`] with `idem_key`.
    fn enqueue_sheet_mirror(
        &self,
        tx: &mut Box<dyn Tx>,
        idem_key: &str,
        old_id: i64,
        new_id: i64,
    ) -> impl Future<Output = Result<(), StoreError>> + Send;

    /// Runs [`super::sql::INVOICE_SHARE_RECEIVED`]; `None` when the row is not RECEIVED.
    fn share_received(
        &self,
        tx: &mut Box<dyn Tx>,
        id: i64,
    ) -> impl Future<Output = Result<Option<InvoiceRow>, StoreError>> + Send;

    /// Runs [`super::sql::BIND_PROMPT_INSERT`]; `None` when the pair already has a token.
    fn insert_bind_prompt(
        &self,
        tx: &mut Box<dyn Tx>,
        token: &str,
        old_id: i64,
        new_id: i64,
    ) -> impl Future<Output = Result<Option<String>, StoreError>> + Send;

    /// Runs [`super::sql::BIND_PROMPT_READ_TOKEN`].
    fn read_bind_token(
        &self,
        tx: &mut Box<dyn Tx>,
        old_id: i64,
        new_id: i64,
    ) -> impl Future<Output = Result<Option<String>, StoreError>> + Send;
}

/// Input of the DN adjust step (txn.md §3, api.md §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdjustInput {
    pub old_invoice_id: i64,
    pub new_invoice_id: i64,
    pub old_net_paise: i64,
    pub new_net_paise: i64,
    pub actor: String,
}

/// The DN adjust step confirm calls (toolaah-notes `invoice_adjust`; U2.53 bridges the crates).
/// It runs [`super::sql::ADJUST_READ`], [`super::sql::NOTE_LOCK_BY_REF`],
/// [`super::sql::NOTE_ADJUST`] and [`super::sql::ADJUST_INSERT`] in the caller's txn.
pub trait InvoiceAdjust: Sync {
    /// Adjusts the old invoice's ISSUED DNs and inserts the pair's `invoice_adjust` row, or returns
    /// the pair's first row (NFR-17). Returns the `invoice_adjust` id.
    fn adjust(
        &self,
        tx: &mut Box<dyn Tx>,
        input: &AdjustInput,
    ) -> impl Future<Output = Result<i64, InvoiceError>> + Send;

    /// Runs only [`super::sql::ADJUST_READ`]: the pair's `invoice_adjust` id, if any.
    fn existing(
        &self,
        tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
        new_invoice_id: i64,
    ) -> impl Future<Output = Result<Option<i64>, InvoiceError>> + Send;
}

/// FR-156 token source; the real one is random, tests inject a fixed sequence.
pub trait TokenSource: Sync {
    /// A fresh token.
    fn token(&self) -> String;
}
