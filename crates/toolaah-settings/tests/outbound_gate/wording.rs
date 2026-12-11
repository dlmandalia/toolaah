//! Payable wording: stored template text, default from AT-FR-131-a (04-lld/06-delta-v032-data.md §3).

use toolaah_settings::outbound_gate::{
    DEFAULT_PAYABLE_WORDING, PAYABLE_WORDING_KEY, read_payable_wording, set_payable_wording,
};

use crate::{FakeSettings, TestResult, block_on, check_validation, ctx, eq, expect_err, ok, v};

#[test]
fn payable_wording_default_set_and_read() -> TestResult {
    let fake = FakeSettings::default();
    eq(
        "default",
        DEFAULT_PAYABLE_WORDING,
        "*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*",
    )?;
    eq(
        "no row",
        ok(read_payable_wording(&fake))?,
        DEFAULT_PAYABLE_WORDING.to_owned(),
    )?;

    for blank in ["", "  "] {
        let err = expect_err(block_on(set_payable_wording(&fake, &ctx(), v(0), blank)))?;
        check_validation(&err, PAYABLE_WORDING_KEY)?;
    }
    eq("set calls after blanks", fake.sets()?.len(), 0)?;

    let text = "*PAYABLE \"after\" TDS(<rate>) ≈ ₹<amount>*";
    eq(
        "write",
        ok(block_on(set_payable_wording(&fake, &ctx(), v(0), text)))?,
        v(1),
    )?;
    eq(
        "read back",
        ok(read_payable_wording(&fake))?,
        text.to_owned(),
    )?;

    fake.put(PAYABLE_WORDING_KEY, 2, "42")?;
    let err = expect_err(read_payable_wording(&fake))?;
    check_validation(&err, PAYABLE_WORDING_KEY)
}
