//! CR-057 live check: the real `codex` on `PATH`, cold and warm, against the
//! 3.0 s step-1 cap. Ignored by default; it reaches ChatGPT only when the CLI
//! is signed in. Signed out, it records `BLOCKED: not signed in` and checks
//! that the step fails closed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use toolaah_ai_adapter::codex::{CodexProvider, NOT_SIGNED_IN};
use toolaah_clock::{Clock, SystemClock};

const CAP: Duration = Duration::from_millis(3_000);
const WARM_CALLS: usize = 3;

fn ms(clock: &Arc<dyn Clock>, from: toolaah_clock::Mono) -> u128 {
    (clock.monotonic().as_duration() - from.as_duration()).as_millis()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs the real codex CLI from PATH"]
async fn live_codex_cold_and_warm() {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let schema = json!({
        "type": "object",
        "properties": { "ok": { "type": "boolean" } },
        "required": ["ok"],
        "additionalProperties": false
    });
    let prompt = "Return the JSON object {\"ok\": true}.";

    // Cold: no helper yet, so the call starts one inside its 3.0 s cap.
    let cold = CodexProvider::new(Arc::clone(&clock), PathBuf::from("codex"));
    let deadline = clock.monotonic().checked_add(CAP).expect("deadline");
    let r = cold.call(prompt, &schema, deadline).await;
    println!("live_codex cold_call: {r:?}");
    drop(cold);

    // Warm-up outside the window, then calls on the warm helpers.
    let p = CodexProvider::new(Arc::clone(&clock), PathBuf::from("codex"));
    let t0 = clock.monotonic();
    let warm = p.warm().await;
    println!(
        "live_codex warm_up: elapsed_ms={} result={warm:?} idle={}",
        ms(&clock, t0),
        p.idle()
    );
    if let Err(f) = warm {
        assert_eq!(f.reason, NOT_SIGNED_IN, "unexpected warm-up failure: {f}");
        let deadline = clock.monotonic().checked_add(CAP).expect("deadline");
        let r = p.call(prompt, &schema, deadline).await;
        println!("live_codex signed_out_call: {r:?}");
        let f = r.expect_err("a signed-out CLI never passes");
        assert_eq!(f.reason, NOT_SIGNED_IN);
        println!("live_codex BLOCKED: not signed in");
        return;
    }
    for i in 1..=WARM_CALLS {
        let deadline = clock.monotonic().checked_add(CAP).expect("deadline");
        let r = p.call(prompt, &schema, deadline).await;
        let within = matches!(&r, Ok(reply) if u128::from(reply.ms) < CAP.as_millis());
        println!("live_codex warm_call_{i}: within_cap={within} {r:?}");
    }
}
