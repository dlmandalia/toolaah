//! CR-074 (M29): a refused `TOOLAAH_QWEN_ADDR` stops the binary at start-up
//! with exit 2 and one stderr line, before it binds.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// A fresh temp dir holding a valid `site.toml` and an empty `prompts/`.
fn site_dir(name: &str) -> (PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("cr074-{}-{name}", std::process::id()));
    let prompts = dir.join("prompts");
    std::fs::create_dir_all(&prompts).expect("mkdir");
    let config = dir.join("site.toml");
    std::fs::write(&config, "[http]\nport = 8080\n").expect("write site.toml");
    (config, prompts)
}

#[test]
fn refused_override_exits_2_with_one_line() {
    let (config, prompts) = site_dir("localhost");
    let mut child = Command::new(env!("CARGO_BIN_EXE_toolaah-ai-adapter"))
        .arg("--config")
        .arg(&config)
        .arg("--prompts")
        .arg(&prompts)
        .env("TOOLAAH_QWEN_ADDR", "localhost:18091")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run binary");
    // A binary that accepted the value would serve forever; stop it instead of hanging.
    let mut polls = 0;
    while child.try_wait().expect("wait").is_none() {
        polls += 1;
        if polls > 600 {
            let _ = child.kill();
            let _ = child.wait();
            panic!("binary still running after ~30 s: override accepted");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().expect("output");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    assert!(
        lines[0].starts_with("toolaah-ai-adapter: TOOLAAH_QWEN_ADDR:"),
        "{stderr}"
    );
    assert!(!stderr.contains("localhost"), "value echoed: {stderr}");
}
