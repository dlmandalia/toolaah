#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::arithmetic_side_effects
)]
// `AdjustError::Port` and `AdjustStoreError::Port` carry `toolaah_ports::Error`, which is >= 256
// bytes by contract (04-lld/00-error-codes §1), so result_large_err is allowed here.
#![allow(clippy::result_large_err)]
//! U2.52 M38 DN adjust step of the invoice confirm txn (FR-153, FR-154; 04-lld/09-delta-v048-txn.md
//! §3, 09-delta-v048-data.md T4/T5/T5b, 09-delta-v048-api.md §3).
//!
//! In the caller's confirm txn, after `settlement FOR SHARE` (F8 `note` then `invoice_adjust`;
//! `note_number` is not taken):
//! - A pair that already has its `invoice_adjust` row returns that row with zero writes (NFR-17).
//! - `delta_paise = new_net_paise - old_net_paise`, `i64` computed in `i128`; an overflow is an
//!   error before any write. No floats.
//! - The ISSUED DNs whose **stored** invoice ref is the old invoice are locked `FOR UPDATE ORDER BY
//!   id` (never "all DNs on the booking") and move ISSUED -> ADJUSTED with
//!   `adjusted_in_invoice_id = new_invoice_id`, the invoice they are adjusted in (T5b, ADR-038
//!   A1). A DN already ADJUSTED is never selected, so its pointer is never rewritten.
//! - One `invoice_adjust` row is inserted with `ON CONFLICT (old_invoice_id, new_invoice_id)`; a
//!   conflict returns the first row.
//!
//! No store method updates or deletes `invoice_adjust`, writes an amount on `note`, `settlement`,
//! the ledger or the sheet, or deletes an invoice. The `impl InvoiceAdjust` that lets toolaah-docs
//! call [`adjust`] is U2.53's. The SQL constants are byte-for-byte the copies in
//! `toolaah_docs::invoice::sql`. Nothing here opens, commits or rolls back a txn.

use std::fmt;
use std::future::Future;

use toolaah_ports::{Error, Tx};

/// Unlocked read of the pair's `invoice_adjust` row (NFR-17 replay).
pub const ADJUST_READ: &str =
    "SELECT id, delta_paise FROM invoice_adjust WHERE old_invoice_id = $1 AND new_invoice_id = $2";

/// The ISSUED DNs whose stored invoice ref is the old invoice, exclusive, `ORDER BY id`.
pub const NOTE_LOCK_BY_REF: &str = "SELECT id FROM note WHERE kind = 'DN' AND status = 'ISSUED' AND invoice_id = $1 ORDER BY id FOR UPDATE";

/// ISSUED -> ADJUSTED with the pointer set once (T5).
pub const NOTE_ADJUST: &str = "UPDATE note SET status = 'ADJUSTED', adjusted_in_invoice_id = $1, version = version + 1, updated_at = now() WHERE id = ANY($2) AND status = 'ISSUED' AND adjusted_in_invoice_id IS NULL";

/// One append-only row per pair (T4); a conflict returns no row.
pub const ADJUST_INSERT: &str = "INSERT INTO invoice_adjust (old_invoice_id, new_invoice_id, delta_paise, actor, at) VALUES ($1, $2, $3, $4, now()) ON CONFLICT (old_invoice_id, new_invoice_id) DO NOTHING RETURNING id";

/// Every statement of the step, in the order it runs.
pub const ADJUST_STEPS: [&str; 4] = [ADJUST_READ, NOTE_LOCK_BY_REF, NOTE_ADJUST, ADJUST_INSERT];

/// The T1 rule; its P0001 maps to 2020 like a CHECK violation (00-error-codes-2.md 2020).
const INV_TRANSITION_RULE: &str = "inv_transition";

/// What the database did, as the store reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum AdjustStoreError {
    /// SQLSTATE 23505.
    Unique,
    /// SQLSTATE 23514.
    Check,
    /// SQLSTATE P0001 raised as `toolaah:<rule>`; `rule` is the text after `toolaah:`.
    Raise { rule: String },
    /// Any other store or port failure, unchanged.
    Port(Error),
}

/// Errors of the adjust step, with the invoice module's codes (00-error-codes-2.md).
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum AdjustError {
    /// 2019 `INVOICE_STATE`: unique violation, or the pair's row is missing after a conflict.
    State(&'static str),
    /// 2020 `INVOICE_CHECK`: CHECK violation, the T1 rule, or `delta_paise` overflows `i64`.
    Check(&'static str),
    /// 2024 `INVOICE_QUERY_GUARD_TRIPPED`: any other `toolaah:<rule>` (T4, T5, T5b).
    GuardTripped { rule: String },
    /// A store or port failure, unchanged.
    Port(Error),
}

impl AdjustError {
    /// Code number (00-error-codes-2.md; `Port` keeps its own code).
    pub fn code(&self) -> u16 {
        match self {
            AdjustError::State(_) => 2019,
            AdjustError::Check(_) => 2020,
            AdjustError::GuardTripped { .. } => 2024,
            AdjustError::Port(e) => e.code.num(),
        }
    }

    /// Code name (00-error-codes-2.md; `Port` keeps its own name).
    pub fn name(&self) -> &'static str {
        match self {
            AdjustError::State(_) => "INVOICE_STATE",
            AdjustError::Check(_) => "INVOICE_CHECK",
            AdjustError::GuardTripped { .. } => "INVOICE_QUERY_GUARD_TRIPPED",
            AdjustError::Port(e) => e.code.as_str(),
        }
    }

    /// HTTP status (00-error-codes-2.md); `None` for `Port` (the wrapped code's own status).
    pub fn http(&self) -> Option<u16> {
        match self {
            AdjustError::State(_) | AdjustError::GuardTripped { .. } => Some(409),
            AdjustError::Check(_) => Some(400),
            AdjustError::Port(_) => None,
        }
    }

    /// Maps a store outcome the same way as `toolaah_docs::invoice::InvoiceError::from_store`.
    pub fn from_store(e: AdjustStoreError) -> AdjustError {
        match e {
            AdjustStoreError::Unique => AdjustError::State("unique violation"),
            AdjustStoreError::Check => AdjustError::Check("check violation"),
            AdjustStoreError::Raise { rule } if rule == INV_TRANSITION_RULE => {
                AdjustError::Check("invoice transition rejected")
            }
            AdjustStoreError::Raise { rule } => AdjustError::GuardTripped { rule },
            AdjustStoreError::Port(e) => AdjustError::Port(e),
        }
    }
}

impl From<AdjustStoreError> for AdjustError {
    fn from(e: AdjustStoreError) -> AdjustError {
        AdjustError::from_store(e)
    }
}

impl fmt::Display for AdjustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AdjustError::State(d) | AdjustError::Check(d) => {
                write!(f, "{} ({}): {d}", self.name(), self.code())
            }
            AdjustError::GuardTripped { rule } => {
                write!(f, "{} ({}): toolaah:{rule}", self.name(), self.code())
            }
            AdjustError::Port(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for AdjustError {}

/// Input of the step (txn.md §3, api.md §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdjustRequest {
    pub old_invoice_id: i64,
    pub new_invoice_id: i64,
    pub old_net_paise: i64,
    pub new_net_paise: i64,
    pub actor: String,
}

/// The pair's `invoice_adjust` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdjustRow {
    pub id: i64,
    pub delta_paise: i64,
}

/// `note` and `invoice_adjust` rows inside the caller's txn. Every method names its constant.
pub trait AdjustStore: Sync {
    /// Runs [`ADJUST_READ`].
    fn read_adjust(
        &self,
        tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
        new_invoice_id: i64,
    ) -> impl Future<Output = Result<Option<AdjustRow>, AdjustStoreError>> + Send;

    /// Runs [`NOTE_LOCK_BY_REF`]: ids of the ISSUED DNs whose stored ref is `old_invoice_id`.
    fn lock_issued_dns(
        &self,
        tx: &mut Box<dyn Tx>,
        old_invoice_id: i64,
    ) -> impl Future<Output = Result<Vec<i64>, AdjustStoreError>> + Send;

    /// Runs [`NOTE_ADJUST`] for `note_ids`; returns the rows updated.
    fn mark_adjusted(
        &self,
        tx: &mut Box<dyn Tx>,
        note_ids: &[i64],
        adjusted_in_invoice_id: i64,
    ) -> impl Future<Output = Result<u64, AdjustStoreError>> + Send;

    /// Runs [`ADJUST_INSERT`]; `None` when the pair already has a row.
    fn insert_adjust(
        &self,
        tx: &mut Box<dyn Tx>,
        req: &AdjustRequest,
        delta_paise: i64,
    ) -> impl Future<Output = Result<Option<i64>, AdjustStoreError>> + Send;
}

/// `new_net_paise - old_net_paise` in `i128`, narrowed to `i64` (api.md §3; NFR-16).
pub fn delta_paise(old_net_paise: i64, new_net_paise: i64) -> Result<i64, AdjustError> {
    let delta = i128::from(new_net_paise)
        .checked_sub(i128::from(old_net_paise))
        .ok_or(AdjustError::Check("delta_paise overflow"))?;
    i64::try_from(delta).map_err(|_| AdjustError::Check("delta_paise overflow"))
}

/// Result of the step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adjusted {
    pub adjust_id: i64,
    pub delta_paise: i64,
    /// DNs moved ISSUED -> ADJUSTED by this call (empty on a replay).
    pub adjusted_note_ids: Vec<i64>,
}

/// The pair's existing row, read only.
pub async fn existing<S: AdjustStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    old_invoice_id: i64,
    new_invoice_id: i64,
) -> Result<Option<AdjustRow>, AdjustError> {
    Ok(store
        .read_adjust(tx, old_invoice_id, new_invoice_id)
        .await?)
}

/// The DN adjust step ([`ADJUST_STEPS`] order). A replay returns the first row with zero writes;
/// an overflowing delta returns 2020 with zero writes.
pub async fn adjust<S: AdjustStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    req: &AdjustRequest,
) -> Result<Adjusted, AdjustError> {
    if let Some(row) = store
        .read_adjust(tx, req.old_invoice_id, req.new_invoice_id)
        .await?
    {
        return Ok(Adjusted {
            adjust_id: row.id,
            delta_paise: row.delta_paise,
            adjusted_note_ids: Vec::new(),
        });
    }
    let delta = delta_paise(req.old_net_paise, req.new_net_paise)?;
    let note_ids = store.lock_issued_dns(tx, req.old_invoice_id).await?;
    if !note_ids.is_empty() {
        let n = store
            .mark_adjusted(tx, &note_ids, req.new_invoice_id)
            .await?;
        if usize::try_from(n).ok() != Some(note_ids.len()) {
            return Err(AdjustError::State("locked DN is no longer ISSUED"));
        }
    }
    match store.insert_adjust(tx, req, delta).await? {
        Some(id) => Ok(Adjusted {
            adjust_id: id,
            delta_paise: delta,
            adjusted_note_ids: note_ids,
        }),
        None => {
            let row = store
                .read_adjust(tx, req.old_invoice_id, req.new_invoice_id)
                .await?
                .ok_or(AdjustError::State(
                    "invoice_adjust row missing after conflict",
                ))?;
            Ok(Adjusted {
                adjust_id: row.id,
                delta_paise: row.delta_paise,
                adjusted_note_ids: note_ids,
            })
        }
    }
}
