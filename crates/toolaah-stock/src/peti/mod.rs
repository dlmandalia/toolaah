#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err
// fires on every fn returning it, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U2.31 M10 silver peti count (02-prd-channels FR-125, SC-15; 04-lld/05-delta-v027-layout §2
//! M10; 07a-test-plan-annex GC-17).
//!
//! An entered peti count is used as-is; if blank, the count is `ceil(qty / package_qty)` in exact
//! integer `Qty` maths. Silver's `package_qty` is 300000 (30 kg at 1e-4 kg, sql/0001), so blank
//! gives `ceil(kg / 30)`: 30.0 -> 1, 30.001 -> 2, 955 -> 32, 960 -> 32, 961 -> 33. A commodity
//! with a null `package_qty` (gold) has no peti: `None`, never 0. A quantity of 0 or less is
//! rejected with `VALIDATION` for every commodity.

use toolaah_ports::{Commodity, Error, ErrorCode, FieldErr};
use toolaah_types::Qty;

/// FR-125 peti count for `qty` of `commodity`, with `entered` the count typed in, if any.
///
/// Rules, first failure wins:
/// 1. `qty <= 0`: `VALIDATION` on `qty` (any commodity).
/// 2. `package_qty` null (gold): `Ok(None)`; `entered` is ignored.
/// 3. `package_qty <= 0`: `VALIDATION` on `package_qty` (bad master data).
/// 4. `entered == Some(0)`: `VALIDATION` on `peti`.
/// 5. `entered == Some(n)`: `Ok(Some(n))`, not checked against `qty`.
/// 6. Blank: `Ok(Some(ceil(qty / package_qty)))`; above `u32::MAX` is `VALIDATION` on `qty`.
///
/// Pure: no I/O, clock or state. After a quantity cut, call it again with the new `qty`; callers
/// must not pass a count derived from the old quantity back in as `entered`.
pub fn peti_count(
    commodity: &Commodity,
    qty: Qty,
    entered: Option<u32>,
) -> Result<Option<u32>, Error> {
    let q = qty.e4();
    if q <= 0 {
        return Err(validation("qty", "must be > 0"));
    }
    let Some(package) = commodity.package_qty else {
        return Ok(None);
    };
    let p = package.e4();
    if p <= 0 {
        return Err(validation("package_qty", "must be > 0"));
    }
    match entered {
        Some(0) => Err(validation("peti", "must be >= 1")),
        Some(n) => Ok(Some(n)),
        None => {
            let ceil = q / p + i64::from(q % p != 0);
            u32::try_from(ceil)
                .map(Some)
                .map_err(|_| validation("qty", "peti count exceeds u32"))
        }
    }
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, format!("{path} {rule}"));
    err.fields.push(FieldErr::new(path, rule));
    err
}
