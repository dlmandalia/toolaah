//! The fix reply's and the pick's refusals and their error map (12-delta-v061-api.md §1-§2). None
//! of them is a new `ErrorCode` variant: the codes are crate-local, as `ShortPickError`. 2032 is not
//! here: an unparsable reply never reaches a transaction.

use toolaah_ports::{Error, ErrorCode};

/// P0001 message of `trg_dn_transition`, `trg_net_immut` and the other net guards (2024).
pub const NET_IMMUT_RULE: &str = crate::delivery_net::NET_IMMUT_RULE;
/// P0001 message of `trg_inv_line_net_ins`, `trg_inv_line_guard_ud`, `trg_inv_issued_immut` (2024).
pub const INVOICE_ISSUED_RULE: &str = "toolaah:invoice_issued";
/// Code of a net or invoice guard trip (00-error-codes-2.md; reused by api §1).
pub const NET_IMMUT_CODE: u16 = 2024;
/// Name of [`NET_IMMUT_CODE`].
pub const NET_IMMUT_NAME: &str = "INVOICE_QUERY_GUARD_TRIPPED";
/// Prefix [`map_error`] puts on the `detail` of a 2024 port error.
pub const NET_IMMUT_PREFIX: &str = "2024 INVOICE_QUERY_GUARD_TRIPPED: ";
/// Unique indexes whose 23505 is a code defect (api §2): 500 + alert.
pub const ALERT_INDEXES: &[&str] = &[
    "ux_event_net",
    "ux_note_net_issued",
    "ux_ask_open_net",
    "ux_inv_line_net",
];
/// Prefix of every 500 + alert `detail` (m3); wiring raises the alert on it.
pub const ALERT_PREFIX: &str = "alert: ";

/// A refused fix reply or pick, or a port error passed through. Every arm drops the txn
/// uncommitted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum NetAskError {
    /// 2030 `SHORT_PICK_REFUSED` (409): stale or answered ask (incl. a second fix reply), net or
    /// ask CAS 0 rows, wrong status, missing net.
    Refused,
    /// 2031 `NET_BOOKED_RATE_INCOMPLETE` (409): a member has no integer-paise own booked rate.
    RateIncomplete,
    /// Any other error: 2024 (detail starts with [`NET_IMMUT_PREFIX`]), 2008, 3004, INTERNAL
    /// (`alert:`), or a seam's error unchanged.
    Port(Error),
}

impl NetAskError {
    /// Code of [`NetAskError::Refused`] (00-error-codes-2.md; row extended by api §1).
    pub const REFUSED_CODE: u16 = 2030;
    /// Name of [`NetAskError::Refused`].
    pub const REFUSED_NAME: &'static str = "SHORT_PICK_REFUSED";
    /// Code of [`NetAskError::RateIncomplete`] (api §1).
    pub const RATE_INCOMPLETE_CODE: u16 = 2031;
    /// Name of [`NetAskError::RateIncomplete`].
    pub const RATE_INCOMPLETE_NAME: &'static str = "NET_BOOKED_RATE_INCOMPLETE";
    /// HTTP status of both refusals.
    pub const HTTP_STATUS: u16 = 409;

    /// The refusal's code, 2024 for a guard trip, else the port error's code number.
    pub fn code(&self) -> u16 {
        match self {
            NetAskError::Refused => Self::REFUSED_CODE,
            NetAskError::RateIncomplete => Self::RATE_INCOMPLETE_CODE,
            NetAskError::Port(e) if e.detail.starts_with(NET_IMMUT_PREFIX) => NET_IMMUT_CODE,
            NetAskError::Port(e) => e.code.num(),
        }
    }

    /// The refusal's name, `INVOICE_QUERY_GUARD_TRIPPED` for a guard trip, else the port error's
    /// name.
    pub fn name(&self) -> &'static str {
        match self {
            NetAskError::Refused => Self::REFUSED_NAME,
            NetAskError::RateIncomplete => Self::RATE_INCOMPLETE_NAME,
            NetAskError::Port(e) if e.detail.starts_with(NET_IMMUT_PREFIX) => NET_IMMUT_NAME,
            NetAskError::Port(e) => e.code.as_str(),
        }
    }
}

/// The api §2 map for errors from this unit's own statements. The `Tx` port carries no SQLSTATE:
/// the adapter keeps the server message in `detail`, so the rule or index name decides.
/// - [`NET_IMMUT_RULE`] or [`INVOICE_ISSUED_RULE`] keeps the port error with [`NET_IMMUT_PREFIX`]
///   on its detail (2024);
/// - a name in [`ALERT_INDEXES`] is `INTERNAL` with an [`ALERT_PREFIX`] detail;
/// - anything else is unchanged (the adapter already maps a lock timeout to 3004 `BUSY`).
pub fn map_error(e: Error) -> NetAskError {
    let detail = e.detail.as_ref();
    if detail.contains(NET_IMMUT_RULE) || detail.contains(INVOICE_ISSUED_RULE) {
        let mut out = e.clone();
        out.detail = format!("{NET_IMMUT_PREFIX}{detail}").into();
        NetAskError::Port(out)
    } else if ALERT_INDEXES.iter().any(|i| detail.contains(i)) {
        NetAskError::Port(Error::new(
            ErrorCode::Internal,
            format!("{ALERT_PREFIX}{detail}"),
        ))
    } else {
        NetAskError::Port(e)
    }
}

impl From<Error> for NetAskError {
    fn from(e: Error) -> NetAskError {
        map_error(e)
    }
}
