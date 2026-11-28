//! AT-NFR-13-a: secrets only as file paths; inline secrets and URL credentials fail without
//! echoing the value (NFR-13, ADR-014).

use crate::{MINIMAL, TestResult, check_field, check_no_leak, expect_err, load_str};

const SENTINEL: &str = "S3CRET-SENTINEL";

fn rejects(body: &str, path: &str, rule: &str) -> TestResult {
    let err = expect_err(load_str(body))?;
    check_field(&err, path, rule)?;
    check_no_leak(&err, SENTINEL)
}

#[test]
fn site_config_at_nfr_13_a() -> TestResult {
    rejects(
        &format!("{MINIMAL}password = \"{SENTINEL}\"\n"),
        "db.password",
        "unknown_key",
    )?;
    rejects(
        &format!("{MINIMAL}mon_password = \"{SENTINEL}\"\n"),
        "db.mon_password",
        "unknown_key",
    )?;
    rejects(
        &format!("password = \"{SENTINEL}\"\n{MINIMAL}"),
        "password",
        "unknown_key",
    )?;
    rejects(
        &format!("token = \"{SENTINEL}\"\n{MINIMAL}"),
        "token",
        "unknown_key",
    )?;

    let db_url = MINIMAL.replace(
        "postgres://app@db:5432/toolaah",
        &format!("postgres://app:{SENTINEL}@host/db"),
    );
    if db_url == MINIMAL {
        return Err("db.url fixture not substituted".into());
    }
    rejects(&db_url, "db.url", "no_credentials")?;

    let ai_url = format!("{MINIMAL}\n[ai_adapter]\nurl = \"http://user:{SENTINEL}@ai:8090\"\n");
    rejects(&ai_url, "ai_adapter.url", "no_credentials")
}
