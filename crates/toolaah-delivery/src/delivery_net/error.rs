//! The delivery txn's refusals and the one M18 error map (12-delta-v061-api.md §1-§2). None of them
//! is a new `ErrorCode` variant: the codes are crate-local, as `ShortPickError`.

use toolaah_ports::{Error, ErrorCode};

/// The 0214 key whose 23505 is the only 2033 authority (data §1).
pub const NET_KEY_CONSTRAINT: &str = "delivery_net_do_party_side_commodity_key";
/// P0001 message of `trg_dn_insert`, `trg_dnt_member`, `trg_dnc_cap`, `trg_dn_transition` (2024).
pub const NET_IMMUT_RULE: &str = "toolaah:net_immut";
/// P0001 message of the deferred `trg_dn_sums` at COMMIT (500 + alert).
pub const NET_SUMS_RULE: &str = "toolaah:net_sums";
/// P0001 message prefix of the 0209 `trade_closed_short_guard` (2028).
pub const TRADE_CLOSED_SHORT_RULE: &str = "2028 TRADE_CLOSED_SHORT";

/// A refused delivery, or a port error passed through. Every arm drops the txn uncommitted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(clippy::large_enum_variant)] // `Port` carries `toolaah_ports::Error` by value.
pub enum DeliveryNetError {
    /// 2033 `NET_HANDOVER_DONE` (409): a net already exists on (DO, party, sell, commodity) and
    /// this delivery has a non-zero `d_i` on it (R-5 fast path, or 23505 on the key).
    HandoverDone,
    /// 2030 `SHORT_PICK_REFUSED` (409): a live net of a delivery trade is PRICE_DIFF_AWAIT_FIX (R-1).
    Refused,
    /// 2024 (409): `toolaah:net_immut`, or an allocation already stamped with another DO (A20).
    NetImmut,
    /// 2028 `TRADE_CLOSED_SHORT` (409): the 0209 trigger on a stamped trade's allocation.
    TradeClosedShort,
    /// Any other error, unchanged (2005, 2008, 3004, 3005, VALIDATION, NOT_FOUND, INTERNAL).
    Port(Error),
}

impl DeliveryNetError {
    /// Code of [`DeliveryNetError::HandoverDone`] (12-delta-v061-api.md §1).
    pub const HANDOVER_DONE_CODE: u16 = 2033;
    /// Name of [`DeliveryNetError::HandoverDone`].
    pub const HANDOVER_DONE_NAME: &'static str = "NET_HANDOVER_DONE";
    /// HTTP status of [`DeliveryNetError::HandoverDone`].
    pub const HANDOVER_DONE_HTTP_STATUS: u16 = 409;
    /// Code of [`DeliveryNetError::Refused`] (04-lld/00-error-codes-2.md; row extended by api §1).
    pub const REFUSED_CODE: u16 = 2030;
    /// Name of [`DeliveryNetError::Refused`].
    pub const REFUSED_NAME: &'static str = "SHORT_PICK_REFUSED";
    /// HTTP status of [`DeliveryNetError::Refused`].
    pub const REFUSED_HTTP_STATUS: u16 = 409;
    /// Code of [`DeliveryNetError::NetImmut`] (00-error-codes-2.md; reused by api §1).
    pub const NET_IMMUT_CODE: u16 = 2024;
    /// Name of [`DeliveryNetError::NetImmut`].
    pub const NET_IMMUT_NAME: &'static str = "INVOICE_QUERY_GUARD_TRIPPED";
    /// HTTP status of [`DeliveryNetError::NetImmut`].
    pub const NET_IMMUT_HTTP_STATUS: u16 = 409;
    /// Code of [`DeliveryNetError::TradeClosedShort`] (00-error-codes-2.md, CR-034).
    pub const TRADE_CLOSED_SHORT_CODE: u16 = 2028;
    /// Name of [`DeliveryNetError::TradeClosedShort`].
    pub const TRADE_CLOSED_SHORT_NAME: &'static str = "TRADE_CLOSED_SHORT";
    /// HTTP status of [`DeliveryNetError::TradeClosedShort`].
    pub const TRADE_CLOSED_SHORT_HTTP_STATUS: u16 = 409;

    /// The refusal's code, else the port error's code number.
    pub fn code(&self) -> u16 {
        match self {
            DeliveryNetError::HandoverDone => Self::HANDOVER_DONE_CODE,
            DeliveryNetError::Refused => Self::REFUSED_CODE,
            DeliveryNetError::NetImmut => Self::NET_IMMUT_CODE,
            DeliveryNetError::TradeClosedShort => Self::TRADE_CLOSED_SHORT_CODE,
            DeliveryNetError::Port(e) => e.code.num(),
        }
    }

    /// The refusal's name, else the port error's name.
    pub fn name(&self) -> &'static str {
        match self {
            DeliveryNetError::HandoverDone => Self::HANDOVER_DONE_NAME,
            DeliveryNetError::Refused => Self::REFUSED_NAME,
            DeliveryNetError::NetImmut => Self::NET_IMMUT_NAME,
            DeliveryNetError::TradeClosedShort => Self::TRADE_CLOSED_SHORT_NAME,
            DeliveryNetError::Port(e) => e.code.as_str(),
        }
    }
}

/// The M18 error map (api §2), the one place a database error becomes a refusal. The `Tx` port
/// carries no SQLSTATE: the adapter keeps the server message (`db: {e}`) in `detail`, so the
/// constraint or rule name decides.
/// - 23505 on [`NET_KEY_CONSTRAINT`] gives [`DeliveryNetError::HandoverDone`];
/// - detail with [`NET_IMMUT_RULE`] gives [`DeliveryNetError::NetImmut`];
/// - detail with [`TRADE_CLOSED_SHORT_RULE`] gives [`DeliveryNetError::TradeClosedShort`];
/// - detail with [`NET_SUMS_RULE`] (at COMMIT) gives `INTERNAL`, detail kept;
/// - anything else is unchanged.
pub fn map_error(e: Error) -> DeliveryNetError {
    let detail = e.detail.as_ref();
    if detail.contains(NET_KEY_CONSTRAINT) {
        DeliveryNetError::HandoverDone
    } else if detail.contains(NET_IMMUT_RULE) {
        DeliveryNetError::NetImmut
    } else if detail.contains(TRADE_CLOSED_SHORT_RULE) {
        DeliveryNetError::TradeClosedShort
    } else if detail.contains(NET_SUMS_RULE) {
        DeliveryNetError::Port(Error::new(ErrorCode::Internal, e.detail))
    } else {
        DeliveryNetError::Port(e)
    }
}

impl From<Error> for DeliveryNetError {
    fn from(e: Error) -> DeliveryNetError {
        map_error(e)
    }
}
