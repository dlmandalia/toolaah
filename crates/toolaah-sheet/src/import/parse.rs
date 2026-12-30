//! Row parsing and validation for the history import. Integers only: quantities at 1e-4, rates
//! in paise, dates checked against the Gregorian calendar.

use std::collections::HashSet;

use toolaah_ports::{Error, ErrorCode, FieldErr, IstDate};
use toolaah_types::{Money, Qty};

use super::{ImportRecord, ImportSide, OldExcessNote, SheetBooking, SheetRow};

/// The failing `SheetRow` field and the rule it broke.
type Bad = (&'static str, &'static str);

const EMPTY: &str = "must not be empty";
const NUMBER: &str = "must be a plain decimal number";
const RANGE: &str = "out of range";
const DATE: &str = "must be a calendar date YYYY-MM-DD";

/// Parses every row, then checks duplicates. Returns the records and notes in source order, or
/// a VALIDATION error for the first failing row.
pub(super) fn parse_rows(
    rows: &[SheetRow],
) -> Result<(Vec<ImportRecord>, Vec<OldExcessNote>), Error> {
    let mut records = Vec::with_capacity(rows.len());
    let mut notes = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let (record, note) = parse_row(row).map_err(|bad| invalid(i, row, bad))?;
        records.extend(record);
        notes.extend(note);
    }
    let mut keys = HashSet::with_capacity(rows.len());
    let mut refs = HashSet::with_capacity(records.len());
    for (i, row) in rows.iter().enumerate() {
        if !keys.insert(row.row_key.trim()) {
            return Err(invalid(i, row, ("row_key", "duplicate in this import")));
        }
        let booking_ref = row.booking_ref.trim();
        if !booking_ref.is_empty() && !refs.insert(booking_ref) {
            return Err(invalid(i, row, ("booking_ref", "duplicate in this import")));
        }
    }
    Ok((records, notes))
}

/// VALIDATION naming the row's key and `rows[<i>].<field>`.
fn invalid(i: usize, row: &SheetRow, (field, rule): Bad) -> Error {
    let mut err = Error::new(
        ErrorCode::Validation,
        format!(
            "sheet import: row {:?} (rows[{i}]): {field} {rule}",
            row.row_key.trim()
        ),
    );
    err.fields
        .push(FieldErr::new(format!("rows[{i}].{field}"), rule));
    err
}

/// A booking row gives a record (and a note if it has old excess); a note-only row gives a note.
fn parse_row(row: &SheetRow) -> Result<(Option<ImportRecord>, Option<OldExcessNote>), Bad> {
    let row_key = required(&row.row_key, "row_key")?;
    let booking_ref = row.booking_ref.trim();
    let old_excess = row.old_excess.trim();
    if booking_ref.is_empty() && old_excess.is_empty() {
        return Err(("booking_ref", "booking_ref or old_excess is required"));
    }
    let legal_entity = required(&row.legal_entity, "legal_entity")?;
    let booking = !booking_ref.is_empty();
    let party = if booking {
        required(&row.party, "party")?
    } else {
        ""
    };
    let commodity = required(&row.commodity, "commodity")?;
    let record = if booking {
        Some(ImportRecord {
            row_key: row_key.to_owned(),
            booking_ref: booking_ref.to_owned(),
            legal_entity: legal_entity.to_owned(),
            party: party.to_owned(),
            commodity: commodity.to_owned(),
            side: side(&row.side)?,
            qty: qty(&row.qty)?,
            rate: rate(&row.rate)?,
            trade_day: date(&row.date).map_err(|rule| ("date", rule))?,
        })
    } else {
        None
    };
    let note = (!old_excess.is_empty()).then(|| OldExcessNote {
        row_key: row_key.to_owned(),
        legal_entity: legal_entity.to_owned(),
        commodity: commodity.to_owned(),
        text: old_excess.to_owned(),
        cleared: false,
    });
    Ok((record, note))
}

/// CR-208 (ADR-052 ruling 1): `parse_row`'s rules, except that `booking_ref` must be a positive
/// `int` (the trade serial) and `rate` may be blank.
pub(super) fn parse_booking(
    row: &SheetRow,
) -> Result<(Option<SheetBooking>, Option<OldExcessNote>), Bad> {
    let row_key = required(&row.row_key, "row_key")?;
    let booking_ref = row.booking_ref.trim();
    let old_excess = row.old_excess.trim();
    if booking_ref.is_empty() && old_excess.is_empty() {
        return Err(("booking_ref", "booking_ref or old_excess is required"));
    }
    let legal_entity = required(&row.legal_entity, "legal_entity")?;
    let booking = !booking_ref.is_empty();
    let party = if booking {
        required(&row.party, "party")?
    } else {
        ""
    };
    let commodity = required(&row.commodity, "commodity")?;
    let record = if booking {
        Some(SheetBooking {
            row_key: row_key.to_owned(),
            serial: serial(booking_ref)?,
            legal_entity: legal_entity.to_owned(),
            party: party.to_owned(),
            commodity: commodity.to_owned(),
            side: side(&row.side)?,
            qty: qty(&row.qty)?,
            rate: match row.rate.trim() {
                "" => None,
                value => Some(rate(value)?),
            },
            trade_day: date(&row.date).map_err(|rule| ("date", rule))?,
        })
    } else {
        None
    };
    let note = (!old_excess.is_empty()).then(|| OldExcessNote {
        row_key: row_key.to_owned(),
        legal_entity: legal_entity.to_owned(),
        commodity: commodity.to_owned(),
        text: old_excess.to_owned(),
        cleared: false,
    });
    Ok((record, note))
}

/// A positive whole number that fits `trade.serial` (`int`).
fn serial(value: &str) -> Result<i32, Bad> {
    const SERIAL: &str = "must be a positive whole number";
    if !value.chars().all(|c| c.is_ascii_digit()) {
        return Err(("booking_ref", SERIAL));
    }
    match digits(value).and_then(|v| i32::try_from(v).ok()) {
        Some(0) => Err(("booking_ref", SERIAL)),
        Some(v) => Ok(v),
        None => Err(("booking_ref", RANGE)),
    }
}

fn required<'a>(value: &'a str, field: &'static str) -> Result<&'a str, Bad> {
    let value = value.trim();
    if value.is_empty() {
        return Err((field, EMPTY));
    }
    Ok(value)
}

fn side(value: &str) -> Result<ImportSide, Bad> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("buy") {
        Ok(ImportSide::Buy)
    } else if value.eq_ignore_ascii_case("sell") {
        Ok(ImportSide::Sell)
    } else {
        Err(("side", "must be buy or sell"))
    }
}

fn qty(value: &str) -> Result<Qty, Bad> {
    let e4 = decimal(value, 4).map_err(|rule| ("qty", rule))?;
    if e4 == 0 {
        return Err(("qty", "must be positive"));
    }
    Ok(Qty::from_e4(e4))
}

fn rate(value: &str) -> Result<Money, Bad> {
    decimal(value, 2)
        .map(Money::from_paise)
        .map_err(|rule| ("rate", rule))
}

/// A non-negative decimal with at most `dp` fraction digits, scaled by 10^dp.
fn decimal(value: &str, dp: usize) -> Result<i64, &'static str> {
    let value = value.trim();
    if value.starts_with('-') {
        return Err("must not be negative");
    }
    let (int, frac, dot) = match value.split_once('.') {
        Some((int, frac)) => (int, frac, true),
        None => (value, "", false),
    };
    if int.is_empty()
        || (dot && frac.is_empty())
        || !int.chars().chain(frac.chars()).all(|c| c.is_ascii_digit())
    {
        return Err(NUMBER);
    }
    if frac.len() > dp {
        return Err("too many decimal places");
    }
    let mut scaled = digits(int)
        .and_then(|v| digits_onto(v, frac))
        .ok_or(RANGE)?;
    for _ in frac.len()..dp {
        scaled = scaled.checked_mul(10).ok_or(RANGE)?;
    }
    Ok(scaled)
}

/// The value of an all-ASCII-digit string, or `None` on overflow.
fn digits(s: &str) -> Option<i64> {
    digits_onto(0, s)
}

/// `acc` followed by the digits of `s`, or `None` on overflow or a non-digit.
fn digits_onto(acc: i64, s: &str) -> Option<i64> {
    s.chars().try_fold(acc, |acc, c| {
        acc.checked_mul(10)?.checked_add(i64::from(c.to_digit(10)?))
    })
}

fn date(value: &str) -> Result<IstDate, &'static str> {
    let mut parts = value.trim().split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(DATE);
    };
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return Err(DATE);
    }
    let year = digits(y).and_then(|v| i32::try_from(v).ok()).ok_or(DATE)?;
    let month = digits(m).and_then(|v| u8::try_from(v).ok()).ok_or(DATE)?;
    let day = digits(d).and_then(|v| u8::try_from(v).ok()).ok_or(DATE)?;
    let last = days_in_month(year, month).ok_or(DATE)?;
    if day == 0 || day > last {
        return Err(DATE);
    }
    Ok(IstDate { year, month, day })
}

fn days_in_month(year: i32, month: u8) -> Option<u8> {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => Some(29),
        2 => Some(28),
        _ => None,
    }
}
