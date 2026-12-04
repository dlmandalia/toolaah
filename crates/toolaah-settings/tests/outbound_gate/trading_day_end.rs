//! `outbox.trading_day_end`: `HH:MM` IST, 00:00-23:59, read fresh on every call; 0203 seed and
//! CHECK (FR-135; AT-FR-135-a; 04-lld/06-delta-v032-data.md §3).

use toolaah_settings::outbound_gate::{
    DEFAULT_TRADING_DAY_END, TRADING_DAY_END_KEY, TradingDayEnd, read_trading_day_end,
    set_trading_day_end,
};

use crate::{
    FakeSettings, TestResult, block_on, check_validation, ctx, eq, expect_err, ok, seed_line,
    sql_0203, v,
};

fn hm(hour: u8, minute: u8) -> TradingDayEnd {
    TradingDayEnd { hour, minute }
}

#[test]
fn at_fr_135_a_default_00_00_and_edit_read_fresh() -> TestResult {
    let fake = FakeSettings::default();
    eq("default const", DEFAULT_TRADING_DAY_END, "00:00")?;
    eq("no row", ok(read_trading_day_end(&fake))?, hm(0, 0))?;

    fake.put(TRADING_DAY_END_KEY, 1, r#""00:00""#)?;
    eq("seeded", ok(read_trading_day_end(&fake))?, hm(0, 0))?;
    eq(
        "edit",
        ok(block_on(set_trading_day_end(&fake, &ctx(), v(1), "23:55")))?,
        v(2),
    )?;
    eq("next read", ok(read_trading_day_end(&fake))?, hm(23, 55))?;

    // An edit made outside this module is seen on the next call: nothing is cached.
    fake.put(TRADING_DAY_END_KEY, 3, r#""06:30""#)?;
    eq("outside edit", ok(read_trading_day_end(&fake))?, hm(6, 30))?;
    let gets = fake.gets()?;
    eq("one get per read", gets.len(), 4)?;
    if gets.iter().any(|k| k != TRADING_DAY_END_KEY) {
        return Err(format!("unexpected keys read: {gets:?}"));
    }
    Ok(())
}

#[test]
fn trading_day_end_seed_00_00_hhmm_check() -> TestResult {
    let fake = FakeSettings::default();
    fake.put(TRADING_DAY_END_KEY, 1, r#""12:00""#)?;
    for (text, want) in [
        ("00:00", hm(0, 0)),
        ("23:59", hm(23, 59)),
        ("09:05", hm(9, 5)),
    ] {
        eq(
            text,
            TradingDayEnd::parse(text).map_err(|e| format!("{text}: {e:?}"))?,
            want,
        )?;
    }
    for bad in [
        "24:00",
        "7:5",
        "12:60",
        "",
        "00:00+05:30",
        "00:00 IST",
        " 00:00",
        "00:00 ",
        "0a:00",
        "00-00",
        "000:00",
    ] {
        let err = expect_err(TradingDayEnd::parse(bad))?;
        check_validation(&err, TRADING_DAY_END_KEY)?;
        let err = expect_err(block_on(set_trading_day_end(&fake, &ctx(), v(1), bad)))?;
        check_validation(&err, TRADING_DAY_END_KEY)?;
    }
    eq("set calls after rejects", fake.sets()?.len(), 0)?;

    // A bad stored value is a Validation error, never a silent default.
    for stored in [
        r#""24:00""#,
        "0",
        "null",
        r#"{"t":"00:00"}"#,
        "00:00",
        r#"" 00:00""#,
    ] {
        fake.put(TRADING_DAY_END_KEY, 2, stored)?;
        let err = expect_err(read_trading_day_end(&fake))?;
        check_validation(&err, TRADING_DAY_END_KEY)?;
    }

    let sql = sql_0203()?;
    let seed = seed_line(&sql, TRADING_DAY_END_KEY)?;
    if !seed.contains(r#"'"00:00"'"#) {
        return Err(format!(
            "0203 seed for {TRADING_DAY_END_KEY} is not \"00:00\": {seed}"
        ));
    }
    let lower = sql.to_lowercase();
    let check_at = lower
        .find(&format!("check (key <> '{TRADING_DAY_END_KEY}'"))
        .ok_or("0203 declares no CHECK on outbox.trading_day_end")?;
    let check = lower.get(check_at..).ok_or("check slice")?;
    if !check.contains("^([01][0-9]|2[0-3]):[0-5][0-9]$") {
        return Err("0203 CHECK does not limit the key to HH:MM 00:00-23:59".to_owned());
    }
    Ok(())
}
