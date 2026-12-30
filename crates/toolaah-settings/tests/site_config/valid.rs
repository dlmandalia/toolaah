//! Valid `site.toml` files load: minimal, full, every role and every `sync_mode`.

use toolaah_ports::{Role, Site};

use crate::{FULL, MINIMAL, TestResult, WA, expect_ok, load_str};

fn loads(body: &str, want: Site) -> TestResult {
    let got = expect_ok(load_str(body))?;
    if got != want {
        return Err(format!("loaded {got:?}, want {want:?}"));
    }
    Ok(())
}

#[test]
fn site_config_loads_minimal_and_full() -> TestResult {
    loads(MINIMAL, Site::new(Role::Primary, "hq"))?;
    loads(FULL, Site::new(Role::Standby, "vps"))?;
    for port in ["1", "65535"] {
        let body = format!("{MINIMAL}\n[http]\nport = {port}\n");
        loads(&body, Site::new(Role::Primary, "hq"))?;
    }
    Ok(())
}

#[test]
fn site_config_accepts_each_role_and_sync_mode() -> TestResult {
    for (text, role) in [
        ("primary", Role::Primary),
        ("standby", Role::Standby),
        ("wa", Role::Wa),
    ] {
        let body = MINIMAL.replace("role = \"primary\"", &format!("role = \"{text}\""));
        loads(&body, Site::new(role, "hq"))?;
    }
    for mode in ["async", "vps", "any1", "any2", "single_node"] {
        let body = MINIMAL.replace("sync_mode = \"vps\"", &format!("sync_mode = \"{mode}\""));
        loads(&body, Site::new(Role::Primary, "hq"))?;
    }
    Ok(())
}

#[test]
fn site_config_loads_a_full_wa_table() -> TestResult {
    loads(&format!("{MINIMAL}\n{WA}"), Site::new(Role::Primary, "hq"))?;
    for value in ["true", "false"] {
        let body = format!("{MINIMAL}\n{WA}outbound_enabled = {value}\n");
        loads(&body, Site::new(Role::Primary, "hq"))?;
    }
    Ok(())
}
