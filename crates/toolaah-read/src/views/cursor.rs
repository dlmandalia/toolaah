//! Opaque keyset cursors with a view tag: `d:<period>:<counterparty_id>` for the dashboard and
//! `p:<trade_id>` for pending. Only text this module wrote decodes; anything else is `VALIDATION`.

use toolaah_ports::{Error, ErrorCode, FieldErr};

use super::store::DashboardKey;

const DASHBOARD_TAG: &str = "d:";
const PENDING_TAG: &str = "p:";

pub(crate) fn encode_dashboard(key: &DashboardKey) -> String {
    format!("{DASHBOARD_TAG}{}:{}", key.period, key.counterparty_id)
}

pub(crate) fn encode_pending(trade_id: i64) -> String {
    format!("{PENDING_TAG}{trade_id}")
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

pub(crate) fn decode_pending(cursor: &str) -> Result<i64, Error> {
    parse_id(cursor.strip_prefix(PENDING_TAG).ok_or_else(invalid)?)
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
        assert_eq!(decode_pending(&encode_pending(42)), Ok(42));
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
}
