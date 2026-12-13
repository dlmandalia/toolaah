//! Column helpers: dates as `YYYY-MM-DD` text, `payload.net_paise` and counts.

use toolaah_ports::{Error, ErrorCode, IstDate};
use toolaah_types::Money;

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

/// `d` as `YYYY-MM-DD`, bound as `$n::date`.
pub(super) fn date_text(d: IstDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// Parses `to_char(d, 'YYYY-MM-DD')`.
pub(super) fn parse_date(s: &str) -> Result<IstDate, Error> {
    let mut parts = s.splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(internal("db: date is not YYYY-MM-DD"));
    };
    match (y.parse(), m.parse(), d.parse()) {
        (Ok(year), Ok(month), Ok(day)) => Ok(IstDate { year, month, day }),
        _ => Err(internal("db: date is not YYYY-MM-DD")),
    }
}

/// `invoice.payload ->> 'net_paise'` as paise; missing or not an `i64` is `INTERNAL` (the rule of
/// `toolaah-do` `pg/facts.rs` `linked`).
pub(super) fn net_paise(net: Option<&str>) -> Result<Money, Error> {
    net.and_then(|n| n.parse::<i64>().ok())
        .map(Money::from_paise)
        .ok_or_else(|| internal("invoice payload net_paise is not an integer"))
}

/// A `count(*)` as `u32`; a count that does not fit is `INTERNAL`.
pub(super) fn count_u32(n: i64) -> Result<u32, Error> {
    u32::try_from(n).map_err(|_| internal("db: bar count does not fit u32"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_text_round_trips() {
        for d in [
            IstDate {
                year: 2026,
                month: 1,
                day: 9,
            },
            IstDate {
                year: 2026,
                month: 12,
                day: 31,
            },
        ] {
            assert_eq!(parse_date(&date_text(d)), Ok(d));
        }
        assert_eq!(
            date_text(IstDate {
                year: 2026,
                month: 3,
                day: 4
            }),
            "2026-03-04"
        );
    }

    #[test]
    fn bad_date_is_internal() {
        for s in ["", "2026-12", "2026-ab-01", "x-1-1"] {
            assert_eq!(parse_date(s), Err(internal("db: date is not YYYY-MM-DD")));
        }
    }

    #[test]
    fn net_paise_parses_integers_only() {
        assert_eq!(net_paise(Some("123456")), Ok(Money::from_paise(123_456)));
        assert_eq!(net_paise(Some("-50")), Ok(Money::from_paise(-50)));
        for bad in [None, Some(""), Some("12.5"), Some("1e3"), Some("abc")] {
            assert_eq!(
                net_paise(bad),
                Err(internal("invoice payload net_paise is not an integer"))
            );
        }
    }

    #[test]
    fn count_fits_u32_or_is_internal() {
        assert_eq!(count_u32(0), Ok(0));
        assert_eq!(count_u32(i64::from(u32::MAX)), Ok(u32::MAX));
        let too_big = Err(internal("db: bar count does not fit u32"));
        assert_eq!(count_u32(4_294_967_296), too_big);
        assert_eq!(count_u32(-1), too_big);
    }
}
