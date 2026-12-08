//! The DO series rule (CR-103: the linked invoice's issuer, the pack day's FY) and the number <->
//! `(n, rev)` map.

use sqlx::{PgConnection, PgExecutor};
use toolaah_ports::{Error, ErrorCode, IstDate};

use super::error::map;

/// Creates the series row `(issuer, 'DO', fy)` if missing (first half of [`lock`]).
pub const SERIES_INSERT_SQL: &str = "INSERT INTO series (issuer_id, kind, fy, next_no) VALUES ($1, 'DO', $2, 1) ON CONFLICT DO NOTHING";
/// Locks the series row (second half of [`lock`]).
pub const SERIES_LOCK_SQL: &str =
    "SELECT id FROM series WHERE issuer_id = $1 AND kind = 'DO' AND fy = $2 FOR UPDATE";
/// Locks a known series row by id: the `-Rk` reissue's series, taken from the burned number
/// (CR-103). Same `series` slot as [`SERIES_LOCK_SQL`].
pub const SERIES_LOCK_BY_ID_SQL: &str = "SELECT id FROM series WHERE id = $1 FOR UPDATE";

fn validation(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

/// The `series.fy` label `YYYY-YY` of an IST date; the FY starts on 1 April. A crate-local copy
/// of `toolaah_docs::invoice::txn::fy_label` (same output for every in-range date; this crate
/// does not depend on toolaah-docs).
pub(super) fn fy_label(day: IstDate) -> String {
    let start = if day.month >= 4 {
        day.year
    } else {
        day.year.saturating_sub(1)
    };
    // Not SQL: the FY label text, bound as a parameter.
    format!("{start}-{:02}", start.saturating_add(1).rem_euclid(100))
}

/// Maps `<n>` to `(n, 0)` and `<n>-R<k>` to `(n, k)`; anything else is `VALIDATION`.
pub(super) fn parse_number(number: &str) -> Result<(i32, i16), Error> {
    let bad = || validation("DO number does not fit do_number");
    let (base, rev) = match number.split_once("-R") {
        Some((b, r)) => (b, Some(r)),
        None => (number, None),
    };
    let n = digits(base)
        .and_then(|d| d.parse::<i32>().ok())
        .filter(|n| *n > 0)
        .ok_or_else(bad)?;
    let rev = match rev {
        None => 0,
        Some(r) => digits(r)
            .and_then(|d| d.parse::<i16>().ok())
            .filter(|k| *k >= 1)
            .ok_or_else(bad)?,
    };
    Ok((n, rev))
}

/// `s` when it is ASCII digits with no leading zero.
fn digits(s: &str) -> Option<&str> {
    let ok = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && !s.starts_with('0');
    ok.then_some(s)
}

/// Creates (if missing) and locks the series row `(issuer, 'DO', fy)` in the caller's txn.
pub(super) async fn lock(conn: &mut PgConnection, issuer: i64, fy: &str) -> Result<i64, Error> {
    sqlx::query(SERIES_INSERT_SQL)
        .bind(issuer)
        .bind(fy)
        .execute(&mut *conn)
        .await
        .map_err(map)?;
    sqlx::query_scalar(SERIES_LOCK_SQL)
        .bind(issuer)
        .bind(fy)
        .fetch_optional(&mut *conn)
        .await
        .map_err(map)?
        .ok_or_else(|| Error::new(ErrorCode::Internal, "DO series row is missing"))
}

/// Locks the series row `id` in the caller's txn.
pub(super) async fn lock_by_id(conn: &mut PgConnection, id: i64) -> Result<i64, Error> {
    sqlx::query_scalar(SERIES_LOCK_BY_ID_SQL)
        .bind(id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(map)?
        .ok_or_else(|| Error::new(ErrorCode::Internal, "DO series row is missing"))
}

/// The series row `(issuer, 'DO', fy)` without locking; `None` when no number was used yet.
pub(super) async fn find<'e>(
    ex: impl PgExecutor<'e>,
    issuer: i64,
    fy: &str,
) -> Result<Option<i64>, Error> {
    sqlx::query_scalar("SELECT id FROM series WHERE issuer_id = $1 AND kind = 'DO' AND fy = $2")
        .bind(issuer)
        .bind(fy)
        .fetch_optional(ex)
        .await
        .map_err(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_map_to_n_and_rev() {
        assert_eq!(parse_number("77").ok(), Some((77, 0)));
        assert_eq!(parse_number("77-R1").ok(), Some((77, 1)));
        assert_eq!(parse_number("2147483647-R32767").ok(), Some((i32::MAX, i16::MAX)));
        for bad in ["", "0", "077", "DO-77", "77-R0", "77-R", "77-R01", "2147483648", "77-R32768", "-R1", "77-R1-R2", " 77"] {
            assert_eq!(
                parse_number(bad).map_err(|e| e.code).err(),
                Some(ErrorCode::Validation),
                "{bad}"
            );
        }
    }

    #[test]
    fn fy_starts_in_april() {
        let d = |year, month, day| IstDate { year, month, day };
        assert_eq!(fy_label(d(2026, 12, 5)), "2026-27");
        assert_eq!(fy_label(d(2027, 3, 31)), "2026-27");
        assert_eq!(fy_label(d(2027, 4, 1)), "2027-28");
        assert_eq!(fy_label(d(2099, 4, 1)), "2099-00");
    }
}
