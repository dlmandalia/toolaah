//! AT-NFR-23-a: config comes from `site.toml` only. Env-shaped keys fail and env vars change
//! nothing (NFR-23, ADR-014).

use std::process::Command;

use toolaah_ports::{Role, Site};

use crate::{Fixture, MINIMAL, TestResult, check_field, expect_err, expect_ok, load, load_str};

/// Set only on the child process; names the `site.toml` the probe loads.
const PROBE: &str = "TOOLAAH_U15_PROBE_SITE_TOML";

const STANDBY: &str = r#"role = "standby"
site = "vps"

[db]
url = "postgres://app@db:5432/toolaah"
password_file = "/run/secrets/db_password"
mon_password_file = "/run/secrets/db_mon_password"
sync_mode = "vps"
"#;

const OTHER: &str = r#"role = "wa"
site = "other"

[db]
url = "postgres://other@db:5432/other"
password_file = "/run/secrets/other"
mon_password_file = "/run/secrets/other_mon"
sync_mode = "async"
"#;

#[test]
fn site_config_at_nfr_23_a() -> TestResult {
    let fx = Fixture::new("nfr23")?;
    let path = fx.write("site.toml", STANDBY)?;
    let other = fx.write("other.toml", OTHER)?;
    let site = expect_ok(load(&path))?;
    if site != Site::new(Role::Standby, "vps") {
        return Err(format!("loaded {site:?}"));
    }

    for key in ["env", "environment", "env_file"] {
        let top = format!("{key} = \"x\"\n{MINIMAL}");
        check_field(&expect_err(load_str(&top))?, key, "unknown_key")?;
        let in_db = format!("{MINIMAL}{key} = \"x\"\n");
        check_field(
            &expect_err(load_str(&in_db))?,
            &format!("db.{key}"),
            "unknown_key",
        )?;
    }

    // Re-run this binary's probe with conflicting env vars; the result must not move.
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let out = Command::new(exe)
        .args([
            "--exact",
            "at_nfr_23::site_config_at_nfr_23_a_env_probe",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(PROBE, &path)
        .env("ROLE", "wa")
        .env("SITE", "other")
        .env("TOOLAAH_ROLE", "wa")
        .env("TOOLAAH_SITE", "other")
        .env("DB_URL", "postgres://u:p@h/db")
        .env("SYNC_MODE", "async")
        .env("TOOLAAH_CONFIG", &other)
        .env("SITE_TOML", &other)
        .output()
        .map_err(|e| format!("spawn probe: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        return Err(format!("probe failed: {stdout}"));
    }
    let want = format!("PROBE-SITE {site:?}");
    if !stdout.lines().any(|l| l == want) {
        return Err(format!("probe output lacks `{want}`:\n{stdout}"));
    }
    Ok(())
}

/// Child half of `site_config_at_nfr_23_a`; does nothing unless the parent sets `PROBE`.
#[test]
fn site_config_at_nfr_23_a_env_probe() {
    if let Some(path) = std::env::var_os(PROBE) {
        // Leading newline: libtest prints `test <name> ... ` on the same line first.
        match load(&path.to_string_lossy()) {
            Ok(site) => println!("\nPROBE-SITE {site:?}"),
            Err(err) => println!("\nPROBE-ERR {err:?}"),
        }
    }
}
