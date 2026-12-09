//! Service error model: `Error`, `ErrorCode`, `FieldErr` (04-lld/00-error-codes §1, §2; contracts/errors.toml).

use std::borrow::Cow;
use std::fmt;

use smallvec::SmallVec;
use toolaah_types::AskId;

macro_rules! error_codes {
    ($($(#[$doc:meta])* $name:ident = $num:literal, $code:literal;)*) => {
        /// Stable error code; the discriminant is `num` in `contracts/errors.toml` (04-lld/00-error-codes §1, §2).
        /// Numbers are never reused or renumbered (additive only, ADR-012). A later CR may move this
        /// type to `toolaah-types` and leave a re-export here.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u16)]
        #[non_exhaustive]
        pub enum ErrorCode {
            $($(#[$doc])* $name = $num,)*
        }

        impl ErrorCode {
            /// Every code in `contracts/errors.toml` order (04-lld/00-error-codes §2).
            pub const ALL: &'static [ErrorCode] = &[$(ErrorCode::$name,)*];

            /// The SCREAMING_SNAKE `code` from `contracts/errors.toml` (04-lld/00-error-codes §1: problem `code`).
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(ErrorCode::$name => $code,)*
                }
            }
        }
    };
}

error_codes! {
    /// 422: schema/business rule fails; `fields` lists each (errors.toml 1001).
    Validation = 1001, "VALIDATION";
    /// 422: two readings; ask opened, `ask_id` set, 0 writes (errors.toml 1002).
    Ambiguous = 1002, "AMBIGUOUS";
    /// 404: id unknown (errors.toml 1003).
    NotFound = 1003, "NOT_FOUND";
    /// 413: body/file > 10 MB (errors.toml 1004).
    PayloadTooLarge = 1004, "PAYLOAD_TOO_LARGE";
    /// 401: bridge bearer token wrong (errors.toml 1005).
    Unauthorized = 1005, "UNAUTHORIZED";
    /// 428: edit without If-Match (errors.toml 1006).
    PreconditionRequired = 1006, "PRECONDITION_REQUIRED";
    /// 409: stale If-Match/expected_version, 0 writes (errors.toml 2001).
    VersionStale = 2001, "VERSION_STALE";
    /// 409: 23505 on `trade_dup_key_uq`; ask opened, 0 writes (errors.toml 2002).
    DuplicateHeld = 2002, "DUPLICATE_HELD";
    /// 409: 23505 on `allocation_bar_live_uq` (errors.toml 2003).
    BarAllocated = 2003, "BAR_ALLOCATED";
    /// 422: bar outside commodity tolerance (errors.toml 2004).
    WeightTolerance = 2004, "WEIGHT_TOLERANCE";
    /// 409: qty below delivered, or party change with RELEASED rows (errors.toml 2005).
    ReleasedLocked = 2005, "RELEASED_LOCKED";
    /// 422: DO check or pack part missing (errors.toml 2006).
    BlockedDo = 2006, "BLOCKED_DO";
    /// 409: number reuse attempt (errors.toml 2007).
    SeriesConflict = 2007, "SERIES_CONFLICT";
    /// 409: write txn finds other `attempt_id` on `msg_claim`; no write (errors.toml 2008).
    ClaimLeaseLost = 2008, "CLAIM_LEASE_LOST";
    /// 409: `settle_dup_key` conflict while a settle is held (errors.toml 2009).
    SettleDupHeld = 2009, "SETTLE_DUP_HELD";
    /// 409: ask CAS updated 0 rows; no new ask (errors.toml 2010).
    AskCasFailed = 2010, "ASK_CAS_FAILED";
    /// 409: UI release while FR-133 CLOSED or (for a party row) switch OFF (errors.toml 2011).
    GateStillClosed = 2011, "GATE_STILL_CLOSED";
    /// 400: FR-133 open without confirm + approval_text (errors.toml 2012).
    ApprovalRequired = 2012, "APPROVAL_REQUIRED";
    /// 409: invoice unique-violation, 0-row CAS or first-CURRENT loser; or the DO's invoice is
    /// already linked to another DO (errors.toml 2019).
    InvoiceState = 2019, "INVOICE_STATE";
    /// 503: no sync standby ack within deadline; no degrade to async (errors.toml 3001).
    QuorumLost = 3001, "QUORUM_LOST";
    /// No HTTP: ai-adapter chain ended; core opens an ask (errors.toml 3002).
    AiExhausted = 3002, "AI_EXHAUSTED";
    /// 504: deadline passed before BEGIN; 0 writes (errors.toml 3003).
    Deadline = 3003, "DEADLINE";
    /// 503: load-shed or permit full (errors.toml 3004).
    Busy = 3004, "BUSY";
    /// 503: deadlock/serialization after 1 retry (errors.toml 3005).
    RetryExhausted = 3005, "RETRY_EXHAUSTED";
    /// 503: COMMIT wait not confirmed; not acked (errors.toml 3006).
    Held = 3006, "HELD";
    /// 500: bug; 0 partial state (errors.toml 9001).
    Internal = 9001, "INTERNAL";
}

impl ErrorCode {
    /// The `num` from `contracts/errors.toml`, sent as problem `code_num` (04-lld/00-error-codes §1).
    pub const fn num(self) -> u16 {
        self as u16
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One failed field, problem `fields[{path, rule}]` (04-lld/00-error-codes §1).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FieldErr {
    /// Path of the failing field, e.g. `bars[3].weight` (04-lld/00-error-codes §1).
    pub path: Cow<'static, str>,
    /// Rule the field broke (04-lld/00-error-codes §1).
    pub rule: Cow<'static, str>,
}

impl FieldErr {
    /// Builds a field error (04-lld/00-error-codes §1).
    pub fn new(path: impl Into<Cow<'static, str>>, rule: impl Into<Cow<'static, str>>) -> FieldErr {
        FieldErr {
            path: path.into(),
            rule: rule.into(),
        }
    }
}

/// Error every service port returns (04-lld/00-error-codes §1). `toolaah_types::Error` is not on
/// `main` yet, so it lives here; a later CR may move it to `toolaah-types` and leave a re-export here.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Error {
    /// Stable code (04-lld/00-error-codes §2).
    pub code: ErrorCode,
    /// Problem `detail` (04-lld/00-error-codes §1).
    pub detail: Cow<'static, str>,
    /// Problem `fields[]` (04-lld/00-error-codes §1).
    pub fields: SmallVec<[FieldErr; 4]>,
    /// Ask opened for AMBIGUOUS / DUPLICATE_HELD (04-lld/00-error-codes §1, §2).
    pub ask_id: Option<AskId>,
}

impl Error {
    /// Builds an error with no fields and no ask (04-lld/00-error-codes §1).
    pub fn new(code: ErrorCode, detail: impl Into<Cow<'static, str>>) -> Error {
        Error {
            code,
            detail: detail.into(),
            fields: SmallVec::new(),
            ask_id: None,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}): {}",
            self.code.as_str(),
            self.code.num(),
            self.detail
        )
    }
}

impl std::error::Error for Error {}
