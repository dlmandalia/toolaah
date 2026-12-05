//! U2.49 env guard (W6): `gowa-prod` and `fake-transport` each build, and the two together
//! must not (a `compile_error!` in core-bin). Run explicitly:
//! `cargo test -p toolaah-core-bin --test env_guard -- --ignored`.

use std::process::{Command, Output};

/// `cargo check` of core-bin with `features`, in its own target dir so it never locks the outer build.
fn check_with(features: &str) -> Output {
    let target = std::env::temp_dir().join("u2_49_env_guard");
    let out = Command::new(env!("CARGO"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .env("CARGO_TARGET_DIR", &target)
        .args([
            "check",
            "-p",
            "toolaah-core-bin",
            "--offline",
            "--features",
            features,
        ])
        .output();
    match out {
        Ok(out) => out,
        Err(e) => panic!("cannot run cargo check --features {features}: {e}"),
    }
}

#[test]
#[ignore = "nested cargo builds; run with --ignored for U2.49 evidence"]
fn env_guard_feature_matrix() {
    for features in ["gowa-prod", "fake-transport"] {
        let out = check_with(features);
        assert!(
            out.status.success(),
            "--features {features} must build:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let both = check_with("gowa-prod,fake-transport");
    let stderr = String::from_utf8_lossy(&both.stderr);
    assert!(
        !both.status.success(),
        "--features gowa-prod,fake-transport must not build"
    );
    assert!(stderr.contains("compile_error"), "{stderr}");
}
