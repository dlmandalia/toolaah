//! Opaque keyset cursors with a view tag: `d:<period>:<counterparty_id>` for the dashboard and
//! `p:<trade_id>` for pending. Only text this module wrote decodes; anything else is `VALIDATION`.
//!
//! CR-224 adds the pending attention positions: `a:r` (after `rate_pending`), `a:d:<trade_id>`
//! (after that `delivery_ready` item) and `a:s` (after `stock_import`). `p:<trade_id>` keeps its
//! meaning: after that pending row, attention done.

use toolaah_ports::{Error, ErrorCode, FieldErr};

use super::store::DashboardKey;

const DASHBOARD_TAG: &str = "d:";
const PENDING_TAG: &str = "p:";
const ATTENTION_TAG: &str = "a:";
const AFTER_RATE: &str = "a:r";
const AFTER_STOCK: &str = "a:s";
const DELIVERY_TAG: &str = "a:d:";

/// Where a pending page resumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PendingCursor {
    /// After the `rate_pending` item.
    AfterRate,
    /// After the `delivery_ready` item of this trade id.
    AfterDelivery(i64),
    /// After the `stock_import` item.
    AfterStock,
    /// After the `v_pending` row of this trade id; attention done.
    Row(i64),
}

pub(crate) fn encode_dashboard(key: &DashboardKey) -> String {
    format!("{DASHBOARD_TAG}{}:{}", key.period, key.counterparty_id)
}

pub(crate) fn encode_pending(trade_id: i64) -> String {
    format!("{PENDING_TAG}{trade_id}")
}

pub(crate) fn encode_pending_cursor(at: PendingCursor) -> String {
    match at {
        PendingCursor::AfterRate => AFTER_RATE.to_owned(),
        PendingCursor::AfterDelivery(id) => format!("{DELIVERY_TAG}{id}"),
        PendingCursor::AfterStock => AFTER_STOCK.to_owned(),
        PendingCursor::Row(id) => encode_pending(id),
    }
}

pub(crate) fn decode_dashboard(cursor: &str) -> Result<DashboardKey, Error> {
    let body = cursor.strip_prefix(DASHBOARD_TAG).ok_or_else(invalid)?;
    let (period, id) = body.split_once(':').ok_or_else(invalid)?;
    if !is_period(period) {
        return Err(invalid());
    }
    let key = DashboardKey {
        period: period.to_owned(),
        counterparty_id: parse_id(id)?,
    };
    Ok(key)
}

pub(crate) fn decode_pending(cursor: &str) -> Result<PendingCursor, Error> {
    if let Some(id) = cursor.strip_prefix(PENDING_TAG) {
        return parse_id(id).map(PendingCursor::Row);
    }
    if !cursor.starts_with(ATTENTION_TAG) {
        return Err(invalid());
    }
    match cursor {
        AFTER_RATE => Ok(PendingCursor::AfterRate),
        AFTER_STOCK => Ok(PendingCursor::AfterStock),
        _ => {
            let id = cursor.strip_prefix(DELIVERY_TAG).ok_or_else(invalid)?;
            parse_id(id).map(PendingCursor::AfterDelivery)
        }
    }
}

/// `YYYY-MM`: four or more year digits, a dash, two month digits.
fn is_period(s: &str) -> bool {
    match s.split_once('-') {
        Some((year, month)) => {
            year.len() >= 4
                && month.len() == 2
                && year
                    .bytes()
                    .chain(month.bytes())
                    .all(|b| b.is_ascii_digit())
        }
        None => false,
    }
}

/// An i64 in the exact form `encode_*` writes it (no sign on positives, no leading zeros).
fn parse_id(s: &str) -> Result<i64, Error> {
    match s.parse::<i64>() {
        Ok(id) if id.to_string() == s => Ok(id),
        _ => Err(invalid()),
    }
}

fn invalid() -> Error {
    let mut err = Error::new(ErrorCode::Validation, "cursor is not a cursor of this view");
    err.fields
        .push(FieldErr::new("cursor", "opaque cursor from this view"));
    err
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_cursor_round_trip_and_rejects() {
        let key = DashboardKey {
            period: "2026-10".into(),
            counterparty_id: -3,
        };
        assert_eq!(decode_dashboard(&encode_dashboard(&key)), Ok(key));
        assert_eq!(
            decode_pending(&encode_pending(42)),
            Ok(PendingCursor::Row(42))
        );
        for bad in [
            "",
            "d:",
            "d:2026-10",
            "d:2026-1:1",
            "d:2026-10:01",
            "d:2026-10:+1",
            "p:1",
            "x:1",
        ] {
            assert_eq!(
                decode_dashboard(bad).map_err(|e| e.code),
                Err(ErrorCode::Validation),
                "{bad}"
            );
        }
        for bad in ["", "p:", "p:x", "p:007", "d:2026-10:1", "p:1:2"] {
            assert_eq!(
                decode_pending(bad).map_err(|e| e.code),
                Err(ErrorCode::Validation),
                "{bad}"
            );
        }
    }

    #[test]
    fn views_cursor_cr224_attention_round_trip() {
        for at in [
            PendingCursor::AfterRate,
            PendingCursor::AfterDelivery(0),
            PendingCursor::AfterDelivery(7),
            PendingCursor::AfterDelivery(i64::MAX),
            PendingCursor::AfterStock,
            PendingCursor::Row(0),
            PendingCursor::Row(42),
            PendingCursor::Row(-1),
        ] {
            assert_eq!(decode_pending(&encode_pending_cursor(at)), Ok(at), "{at:?}");
        }
        assert_eq!(encode_pending_cursor(PendingCursor::AfterRate), "a:r");
        assert_eq!(
            encode_pending_cursor(PendingCursor::AfterDelivery(7)),
            "a:d:7"
        );
        assert_eq!(encode_pending_cursor(PendingCursor::AfterStock), "a:s");
        assert_eq!(encode_pending_cursor(PendingCursor::Row(9)), "p:9");
    }

    #[test]
    fn views_cursor_cr224_rejects_non_canonical_and_status_cursors() {
        for bad in [
            "a:", "a:x", "a:d:", "a:d:007", "a:d:-0", "a:d:+1", "a:d:1:2", "a:d:x", "a:r:1",
            "a:s:1", "a:rr", "a:R", "a", "ar", "a:d", "p:o:1", "p:a:r",
            // Status cursors (status_sse::reader) are not pending cursors.
            "o:1", "o:2", "o:3", "p7",
        ] {
            assert_eq!(
                decode_pending(bad).map_err(|e| e.code),
                Err(ErrorCode::Validation),
                "{bad}"
            );
            assert_eq!(
                decode_dashboard(bad).map_err(|e| e.code),
                Err(ErrorCode::Validation),
                "{bad}"
            );
        }
    }
}
