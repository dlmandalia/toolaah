//! Column text to port types. Dates cross SQL as `YYYY-MM-DD` text (`$n::date`,
//! `to_char(d, 'YYYY-MM-DD')`): the workspace `sqlx` has no chrono or time support.

use toolaah_ports::{Error, IstDate, PriceState, Side};

use super::error::internal;

/// `YYYY-MM-DD` for a `$n::date` parameter.
pub(crate) fn date_text(d: IstDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// Parses `to_char(d, 'YYYY-MM-DD')`.
pub(crate) fn parse_date(s: &str) -> Result<IstDate, Error> {
    let mut parts = s.splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(internal("db: date is not YYYY-MM-DD"));
    };
    match (y.parse(), m.parse(), d.parse()) {
        (Ok(year), Ok(month), Ok(day)) => Ok(IstDate { year, month, day }),
        _ => Err(internal("db: date is not YYYY-MM-DD")),
    }
}

/// `trade.side` (sql/0003).
pub(crate) fn side(s: &str) -> Result<Side, Error> {
    match s {
        "buy" => Ok(Side::Buy),
        "sell" => Ok(Side::Sell),
        _ => Err(internal("db: unknown trade.side")),
    }
}

/// `trade.price_state` (sql/0003).
pub(crate) fn price_state(s: &str) -> Result<PriceState, Error> {
    match s {
        "OPEN_UNPRICED" => Ok(PriceState::OpenUnpriced),
        "OPEN_PRICED" => Ok(PriceState::OpenPriced),
        _ => Err(internal("db: unknown trade.price_state")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_round_trip() {
        let d = IstDate {
            year: 2026,
            month: 3,
            day: 9,
        };
        assert_eq!(date_text(d), "2026-03-09");
        assert_eq!(parse_date("2026-03-09"), Ok(d));
        assert!(parse_date("2026-03").is_err());
        assert!(parse_date("2026-13x-01").is_err());
    }
}
