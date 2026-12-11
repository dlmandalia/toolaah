//! LKS JID allowlist: each write is one `Settings::set` and bumps `allowlist_version`
//! (04-lld/06-delta-v032-data.md §3; ADR-021).

use toolaah_settings::outbound_gate::{LKS_ALLOWLIST_KEY, read_allowlist, set_allowlist};

use crate::{FakeSettings, TestResult, block_on, check_validation, ctx, eq, expect_err, ok, v};

#[test]
fn allowlist_write_bumps_allowlist_version() -> TestResult {
    let fake = FakeSettings::default();
    let empty = ok(read_allowlist(&fake))?;
    eq("no row jids", empty.jids, Vec::<String>::new())?;
    eq("no row version", empty.allowlist_version, None)?;

    fake.put(LKS_ALLOWLIST_KEY, 1, "[]")?;
    let before = ok(read_allowlist(&fake))?;
    eq("seeded version", before.allowlist_version, Some(v(1)))?;

    let jids = vec!["120363000000000001@g.us".to_owned()];
    let ver = ok(block_on(set_allowlist(&fake, &ctx(), v(1), &jids)))?;
    eq("returned version", ver, v(2))?;
    eq("set calls", fake.sets()?.len(), 1)?;
    let after = ok(read_allowlist(&fake))?;
    eq("jids", after.jids, jids.clone())?;
    eq("version", after.allowlist_version, Some(v(2)))?;

    for bad in [vec![String::new()], vec![jids[0].clone(), "  ".to_owned()]] {
        let err = expect_err(block_on(set_allowlist(&fake, &ctx(), v(2), &bad)))?;
        check_validation(&err, LKS_ALLOWLIST_KEY)?;
    }
    eq("set calls after blanks", fake.sets()?.len(), 1)?;

    fake.put(LKS_ALLOWLIST_KEY, 3, r#"{"jids":[]}"#)?;
    let err = expect_err(read_allowlist(&fake))?;
    check_validation(&err, LKS_ALLOWLIST_KEY)
}
