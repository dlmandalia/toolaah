//! Product list: default Silver/Gold, case-insensitive lookup, whole-list replace (FR-134;
//! AT-FR-134-a; 04-lld/06-delta-v032-data.md §3).

use toolaah_settings::outbound_gate::{
    PRODUCT_LIST_KEY, Product, default_products, has_product, read_products, set_products,
};

use crate::{FakeSettings, TestResult, block_on, check_validation, ctx, eq, expect_err, ok, v};

fn product(name: &str, unit: &str, peti: bool) -> Product {
    Product {
        name: name.to_owned(),
        unit: unit.to_owned(),
        peti,
    }
}

#[test]
fn at_fr_134_a_default_list_has_silver_and_gold() -> TestResult {
    let fake = FakeSettings::default();
    let want = vec![
        product("Silver", "KG", true),
        product("Gold", "10 GM", false),
    ];
    eq("default fn", default_products(), want.clone())?;
    eq("read with no row", ok(read_products(&fake))?, want)?;
    eq("SILVER", ok(has_product(&fake, "SILVER"))?, true)?;
    eq(" gold ", ok(has_product(&fake, " gold "))?, true)?;
    eq("Platinum", ok(has_product(&fake, "Platinum"))?, false)?;
    // Read fresh each call.
    if fake.gets()?.len() < 4 {
        return Err("expected one get per call".to_owned());
    }
    Ok(())
}

#[test]
fn product_list_set_replaces_and_refuses_bad_lists() -> TestResult {
    let fake = FakeSettings::default();
    let list = vec![
        product("Silver", "KG", true),
        product("Platinum", "GM", false),
    ];
    eq(
        "first write",
        ok(block_on(set_products(&fake, &ctx(), v(0), &list)))?,
        v(1),
    )?;
    eq("read back", ok(read_products(&fake))?, list)?;
    eq("Gold gone", ok(has_product(&fake, "gold"))?, false)?;
    eq("PLATINUM", ok(has_product(&fake, "PLATINUM"))?, true)?;

    for bad in [
        vec![product("Silver", "KG", true), product("SILVER", "KG", true)],
        vec![
            product(" silver", "KG", true),
            product("Silver ", "GM", false),
        ],
        vec![product("  ", "KG", true)],
        vec![product("Copper", "", false)],
    ] {
        let err = expect_err(block_on(set_products(&fake, &ctx(), v(1), &bad)))?;
        check_validation(&err, PRODUCT_LIST_KEY)?;
    }
    eq("set calls", fake.sets()?.len(), 1)?;

    eq(
        "empty list",
        ok(block_on(set_products(&fake, &ctx(), v(1), &[])))?,
        v(2),
    )?;
    eq("empty read", ok(read_products(&fake))?, Vec::new())
}

#[test]
fn product_list_malformed_value_is_validation() -> TestResult {
    let fake = FakeSettings::default();
    for bad in [
        r#"["SILVER","GOLD"]"#,
        r#"[["Silver","KG",true]]"#,
        r#"[{"name":"Silver","unit":"KG"}]"#,
        "null",
        "not json",
        r#"{"name":"Silver"}"#,
    ] {
        fake.put(PRODUCT_LIST_KEY, 1, bad)?;
        let err = expect_err(read_products(&fake))?;
        check_validation(&err, PRODUCT_LIST_KEY)?;
    }
    Ok(())
}
