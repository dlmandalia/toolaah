//! Invoice errors: codes 2019, 2020, 2023, 2024, 2025 from 04-lld/00-error-codes-2.md, and the
//! mapping from what the database did (09-delta-v048-api.md §1-§2). 2019 is the shared
//! `ErrorCode::InvoiceState` (CR-095); the others are not in `ErrorCode` yet.

use std::fmt;

use toolaah_ports::{Error, ErrorCode};

/// The T1 rule; its P0001 maps to 2020 like a CHECK violation (00-error-codes-2.md 2020).
pub const INV_TRANSITION_RULE: &str = "inv_transition";

/// The CR-082 `invoice_bar` 128-row cap (0221 `trg_inv_bar_ins`); its P0001 maps to 2020, a bad
/// payload like a duplicate `bar_no`.
pub const INVOICE_BAR_CAP_RULE: &str = "invoice_bar_cap";

/// What the database did, as the store reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum StoreError {
    /// SQLSTATE 23505, unique violation.
    Unique,
    /// SQLSTATE 23514, CHECK violation.
    Check,
    /// SQLSTATE P0001 raised as `toolaah:<rule>`; `rule` is the text after `toolaah:`.
    Raise { rule: String },
    /// Any other store or port failure, unchanged.
    Port(Error),
}

/// Every error of the invoice module.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum InvoiceError {
    /// 2019 `INVOICE_STATE`: unique violation, 0-row CAS, or first-CURRENT loser.
    State(&'static str),
    /// 2020 `INVOICE_CHECK`: CHECK violation or the T1 transition trigger.
    Check(&'static str),
    /// 2023 `BIND_TOKEN_STALE`: the token is absent or names another old/new pair.
    BindTokenStale,
    /// 2024 `INVOICE_QUERY_GUARD_TRIPPED`: any other `toolaah:<rule>` P0001.
    GuardTripped { rule: String },
    /// 2025 `MSG_CLAIM_REQUIRED`: WA confirm without a live `msg_claim`.
    MsgClaimRequired,
    /// Startup check failed: every listed trigger is missing or not `tgenabled = 'O'` (data.md §4).
    Triggers(Vec<String>),
    /// CR-064 N2: the net extra amount overflowed i64, or an input was <= 0 (500, internal).
    AmountOverflow,
    /// CR-064: an invoice line needs exactly one of `trade_id` / `net_id` and the matching amount
    /// kind (500, internal).
    LineTarget,
    /// A store or port failure, unchanged.
    Port(Error),
}

impl InvoiceError {
    /// Code number (00-error-codes-2.md; `Port` keeps its own code, `Triggers`, `AmountOverflow`
    /// and `LineTarget` are 9001).
    pub fn code(&self) -> u16 {
        match self {
            InvoiceError::State(_) => ErrorCode::InvoiceState.num(),
            InvoiceError::Check(_) => 2020,
            InvoiceError::BindTokenStale => 2023,
            InvoiceError::GuardTripped { .. } => 2024,
            InvoiceError::MsgClaimRequired => 2025,
            InvoiceError::Triggers(_) | InvoiceError::AmountOverflow | InvoiceError::LineTarget => {
                ErrorCode::Internal.num()
            }
            InvoiceError::Port(e) => e.code.num(),
        }
    }

    /// Code name (00-error-codes-2.md; `Port` keeps its own name, `Triggers`, `AmountOverflow` and
    /// `LineTarget` are `INTERNAL`).
    pub fn name(&self) -> &'static str {
        match self {
            InvoiceError::State(_) => ErrorCode::InvoiceState.as_str(),
            InvoiceError::Check(_) => "INVOICE_CHECK",
            InvoiceError::BindTokenStale => "BIND_TOKEN_STALE",
            InvoiceError::GuardTripped { .. } => "INVOICE_QUERY_GUARD_TRIPPED",
            InvoiceError::MsgClaimRequired => "MSG_CLAIM_REQUIRED",
            InvoiceError::Triggers(_) | InvoiceError::AmountOverflow | InvoiceError::LineTarget => {
                ErrorCode::Internal.as_str()
            }
            InvoiceError::Port(e) => e.code.as_str(),
        }
    }

    /// HTTP status (00-error-codes-2.md). `None` for `Port`: the caller uses the wrapped code's
    /// status from 00-error-codes.md.
    pub fn http(&self) -> Option<u16> {
        match self {
            InvoiceError::State(_)
            | InvoiceError::BindTokenStale
            | InvoiceError::GuardTripped { .. }
            | InvoiceError::MsgClaimRequired => Some(409),
            InvoiceError::Check(_) => Some(400),
            InvoiceError::Triggers(_) | InvoiceError::AmountOverflow | InvoiceError::LineTarget => {
                Some(500)
            }
            InvoiceError::Port(_) => None,
        }
    }

    /// Maps a store outcome: 23505 is 2019, 23514, the T1 rule and the `invoice_bar` cap are 2020,
    /// any other `toolaah:<rule>` is 2024, and a port failure is returned unchanged.
    pub fn from_store(e: StoreError) -> InvoiceError {
        match e {
            StoreError::Unique => InvoiceError::State("unique violation"),
            StoreError::Check => InvoiceError::Check("check violation"),
            StoreError::Raise { rule } if rule == INV_TRANSITION_RULE => {
                InvoiceError::Check("invoice transition rejected")
            }
            StoreError::Raise { rule } if rule == INVOICE_BAR_CAP_RULE => {
                InvoiceError::Check("invoice_bar over 128 rows")
            }
            StoreError::Raise { rule } => InvoiceError::GuardTripped { rule },
            StoreError::Port(e) => InvoiceError::Port(e),
        }
    }
}

impl From<StoreError> for InvoiceError {
    fn from(e: StoreError) -> InvoiceError {
        InvoiceError::from_store(e)
    }
}

impl fmt::Display for InvoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InvoiceError::State(d) | InvoiceError::Check(d) => {
                write!(f, "{} ({}): {d}", self.name(), self.code())
            }
            InvoiceError::GuardTripped { rule } => {
                write!(f, "{} ({}): toolaah:{rule}", self.name(), self.code())
            }
            InvoiceError::Triggers(bad) => write!(
                f,
                "{} ({}): invoice triggers not enabled: {}",
                self.name(),
                self.code(),
                bad.join(", ")
            ),
            InvoiceError::AmountOverflow => write!(
                f,
                "{} ({}): net extra amount overflow or non-positive input",
                self.name(),
                self.code()
            ),
            InvoiceError::LineTarget => write!(
                f,
                "{} ({}): invoice line needs exactly one of trade_id / net_id with its amount kind",
                self.name(),
                self.code()
            ),
            InvoiceError::Port(e) => e.fmt(f),
            InvoiceError::BindTokenStale | InvoiceError::MsgClaimRequired => {
                write!(f, "{} ({})", self.name(), self.code())
            }
        }
    }
}

impl std::error::Error for InvoiceError {}
