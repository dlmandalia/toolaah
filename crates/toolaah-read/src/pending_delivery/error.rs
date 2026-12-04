//! Report errors (04-lld/00-error-codes-2.md): 2026, 2027 and 3007 are not in `toolaah_ports::ErrorCode`
//! yet (evidence/U2.54/defects.md), so they live here.

use toolaah_ports::Error;

/// A failed report. Every variant carries no rows: the body is all or nothing.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // `Store` carries `toolaah_ports::Error` by value.
pub enum ReportError {
    /// 2026 `PENDING_DELIVERY_PARAM` 400: an HTTP date or party param, named here.
    Param {
        /// The forbidden name as listed in `FORBIDDEN_PARAMS`.
        name: String,
    },
    /// 2027 `PENDING_DELIVERY_ACTOR` 403: the WA sender maps to no party outside `lks_group`, or
    /// to two or more parties.
    Actor,
    /// 3007 `STATEMENT_TIMEOUT` 503, retryable: statement timeout or semaphore wait past 2 s.
    Timeout,
    /// Any other store failure, passed through unchanged.
    Store(Error),
}

impl ReportError {
    /// The problem `code_num`; a store error keeps its own number.
    pub fn code_num(&self) -> u16 {
        match self {
            ReportError::Param { .. } => 2026,
            ReportError::Actor => 2027,
            ReportError::Timeout => 3007,
            ReportError::Store(e) => e.code.num(),
        }
    }

    /// The problem `code`; a store error keeps its own code.
    pub fn code(&self) -> &'static str {
        match self {
            ReportError::Param { .. } => "PENDING_DELIVERY_PARAM",
            ReportError::Actor => "PENDING_DELIVERY_ACTOR",
            ReportError::Timeout => "STATEMENT_TIMEOUT",
            ReportError::Store(e) => e.code.as_str(),
        }
    }

    /// The HTTP status. A store error on this read-only path is 500 `INTERNAL`.
    pub fn http_status(&self) -> u16 {
        match self {
            ReportError::Param { .. } => 400,
            ReportError::Actor => 403,
            ReportError::Timeout => 503,
            ReportError::Store(_) => 500,
        }
    }
}
