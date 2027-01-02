//! CR-224 e4 quantities as decimal text: `[-]<|v| / 10000>.<|v| % 10000, 4 digits>`, integer
//! arithmetic only, no trimming.

/// `v` (1e-4 of the base unit) as a decimal string with exactly 4 places.
pub(crate) fn e4_decimal(v: i64) -> String {
    let abs = v.unsigned_abs();
    let sign = if v < 0 { "-" } else { "" };
    format!("{sign}{}.{:04}", abs / 10_000, abs % 10_000)
}

#[cfg(test)]
mod tests {
    use super::e4_decimal;

    #[test]
    fn views_e4_decimal_exact() {
        assert_eq!(e4_decimal(0), "0.0000");
        assert_eq!(e4_decimal(1), "0.0001");
        assert_eq!(e4_decimal(-1), "-0.0001");
        assert_eq!(e4_decimal(12500), "1.2500");
        assert_eq!(e4_decimal(-12500), "-1.2500");
        assert_eq!(e4_decimal(300_000), "30.0000");
        assert_eq!(e4_decimal(10_000), "1.0000");
        assert_eq!(e4_decimal(9_999), "0.9999");
        assert_eq!(e4_decimal(i64::MAX), "922337203685477.5807");
        assert_eq!(e4_decimal(i64::MIN), "-922337203685477.5808");
    }
}
