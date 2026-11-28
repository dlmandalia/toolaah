//! AT-NFR-6-a: secret file paths are never opened, and broken TOML never quotes its source
//! (NFR-6, ADR-014).

use std::path::Path;

use toolaah_ports::{ErrorCode, Role, Site};

use crate::{Fixture, TestResult, check_no_leak, expect_err, expect_ok, load};

const SENTINEL: &str = "S3CRET-SENTINEL";

#[test]
fn site_config_at_nfr_6_a() -> TestResult {
    let fx = Fixture::new("nfr6")?;
    let pw = fx.path("no-such-dir/db_password");
    let mon = fx.path("no-such-dir/db_mon_password");
    // TOML literal strings, so Windows backslashes stay as they are.
    let body = format!(
        "role = \"primary\"\nsite = \"hq\"\n\n[db]\nurl = \"postgres://app@db/toolaah\"\n\
         password_file = '{pw}'\nmon_password_file = '{mon}'\nsync_mode = \"vps\"\n"
    );
    let path = fx.write("site.toml", body)?;
    let before = fx.snapshot()?;
    let site = expect_ok(load(&path))?;
    if site != Site::new(Role::Primary, "hq") {
        return Err(format!("loaded {site:?}"));
    }
    if Path::new(&pw).exists() || Path::new(&mon).exists() {
        return Err("load created a secret path".into());
    }
    if fx.snapshot()? != before {
        return Err("fixture dir changed".into());
    }

    let broken = [
        format!("role = \"primary\"\nsite = \"hq\"\n[db]\ntoken = \"{SENTINEL}\n"),
        format!("role = \"primary\"\nsite = \"hq\"\n[db]\nurl = postgres://app:{SENTINEL}@h/d\n"),
        format!("role = \"primary\"\n{SENTINEL} {SENTINEL}\n"),
    ];
    for body in broken {
        let path = fx.write("broken.toml", body)?;
        let err = expect_err(load(&path))?;
        if err.code != ErrorCode::Validation {
            return Err(format!("code {:?}, want Validation", err.code));
        }
        check_no_leak(&err, SENTINEL)?;
    }
    Ok(())
}
