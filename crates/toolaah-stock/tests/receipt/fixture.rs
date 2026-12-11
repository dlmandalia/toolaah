//! Hand parser for `contracts/fixtures/prd/fr-15-tolerance.json`; serde is not a dependency.

const FR_15: &str = include_str!("../../../../contracts/fixtures/prd/fr-15-tolerance.json");

/// One FR-15 case: quantities are `(value_e4, unit_code)`.
pub struct Fr15Case {
    pub name: String,
    pub commodity: String,
    pub tolerance: (i64, String),
    pub expected_qty: (i64, String),
    pub off: (i64, String),
    pub bar_no: String,
    pub weight: (i64, String),
    pub expected: String,
}

/// The text after the first `key` in `s`.
fn after<'a>(s: &'a str, key: &str) -> Result<&'a str, String> {
    s.find(key)
        .and_then(|i| s.get(i + key.len()..))
        .ok_or_else(|| format!("fixture: missing {key}"))
}

/// The first JSON string in `s`.
fn quoted(s: &str) -> Result<String, String> {
    let rest = after(s, "\"")?;
    let end = rest.find('"').ok_or("fixture: unterminated string")?;
    rest.get(..end)
        .map(str::to_owned)
        .ok_or_else(|| "fixture: bad string".to_owned())
}

/// The `{value, unit_code}` object after `key`.
fn qty(s: &str, key: &str) -> Result<(i64, String), String> {
    let obj = after(s, key)?;
    let value = quoted(after(obj, "\"value\":")?)?;
    let value = value
        .parse::<i64>()
        .map_err(|e| format!("fixture: {key} value {value}: {e}"))?;
    Ok((value, quoted(after(obj, "\"unit_code\":")?)?))
}

pub fn fr_15_cases() -> Result<Vec<Fr15Case>, String> {
    let cases = after(FR_15, "\"cases\":")?;
    cases
        .split("\"name\":")
        .skip(1)
        .map(|c| {
            Ok(Fr15Case {
                name: quoted(c)?,
                commodity: quoted(after(c, "\"commodity\":")?)?,
                tolerance: qty(c, "\"tolerance_qty\":")?,
                expected_qty: qty(c, "\"expected_qty\":")?,
                off: qty(c, "\"off_qty\":")?,
                bar_no: quoted(after(c, "\"bar_no\":")?)?,
                weight: qty(c, "\"weight\":")?,
                expected: quoted(after(c, "\"expected\":")?)?,
            })
        })
        .collect()
}
