//! CR-059 live check: one real `LocalProvider` completion against the native
//! llama.cpp server named in `ops/qwen/qwen.toml`, within the 12 s local cap
//! (04-lld/01-budgets-edge row M29). Ignored by default; `ops/qwen/qwen.sh check`
//! and `qwen.ps1 check` run it with `--ignored` once `/health` answers 200.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use toolaah_clock::SystemClock;
use toolaah_ports::Clock;

use super::{LocalProvider, LocalRequest, LocalResult, config_from_toml};

/// The local step's hard cap (04-lld/01-budgets-edge row M29).
const CAP: Duration = Duration::from_secs(12);

#[tokio::test]
#[ignore = "needs the native Qwen server from ops/qwen (run via qwen.sh/qwen.ps1 check)"]
async fn live_qwen_completion_within_cap() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ops/qwen/qwen.toml");
    let text = std::fs::read_to_string(path).expect("ops/qwen/qwen.toml");
    let cfg = config_from_toml(&text).expect("ops/qwen/qwen.toml [local]");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let deadline = clock.monotonic().checked_add(CAP).expect("deadline");
    let provider = LocalProvider::new(cfg, Arc::clone(&clock));
    let step = provider
        .call(
            LocalRequest {
                prompt: "Return the JSON object {\"ok\": true}.".to_owned(),
                json_schema: json!({
                    "type": "object",
                    "properties": { "ok": { "type": "boolean" } },
                    "required": ["ok"]
                }),
            },
            deadline,
        )
        .await;
    let LocalResult::Ok { model, .. } = &step.result else {
        panic!("local step failed: {:?} after {} ms", step.result, step.ms);
    };
    println!("live_qwen_completion: elapsed_ms={} model={model}", step.ms);
    assert!(step.ms <= 12_000, "elapsed {} ms > 12000 ms", step.ms);
}
