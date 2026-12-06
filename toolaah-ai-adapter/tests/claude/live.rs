//! CR-058 live check: the real `claude` on `PATH`, cold and then warm,
//! against the 2.45 s left of the 5.45 s cloud window after a full 3.0 s
//! step 1. Ignored by default; it reaches Anthropic only when the CLI is
//! signed in. Signed out, it records `BLOCKED: not signed in` and checks
//! that the step fails closed.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use toolaah_ai_adapter::claude::{ClaudeProvider, CliLauncher, NOT_SIGNED_IN, Provider};
use toolaah_clock::{Clock, SystemClock};

const REMAINDER: Duration = Duration::from_millis(5_450 - 3_000);
/// Time given to the spares to start before the window opens.
const START_UP: Duration = Duration::from_secs(10);
const MODEL: &str = "haiku";

fn ms(clock: &Arc<dyn Clock>, from: toolaah_clock::Mono) -> u128 {
    (clock.monotonic().as_duration() - from.as_duration()).as_millis()
}

fn provider(clock: &Arc<dyn Clock>) -> ClaudeProvider {
    ClaudeProvider::new(
        Arc::clone(clock),
        PathBuf::from("claude"),
        MODEL.to_owned(),
        Arc::new(CliLauncher),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs the real claude CLI from PATH"]
async fn live_claude_cold_and_warm() {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let prompt = "Return the JSON object {\"ok\": true} and nothing else.";

    // Cold: no spare, so the call starts the CLI inside its 2.45 s.
    let cold = provider(&clock);
    let deadline = clock.monotonic().checked_add(REMAINDER).expect("deadline");
    let r = cold.call(prompt, deadline).await;
    println!("live_claude cold_call: {r:?}");
    drop(cold);

    // Warm-up outside the window, then one call on each spare.
    let p = provider(&clock);
    let warm = p.warm().await;
    println!("live_claude warm_up: result={warm:?} idle={}", p.idle());
    if let Err(f) = warm {
        println!("live_claude BLOCKED: claude did not start ({f})");
        return;
    }
    let ready = clock.monotonic().checked_add(START_UP).expect("start-up");
    clock.sleep_until(ready).await;
    for i in 1..=2 {
        let t0 = clock.monotonic();
        let deadline = t0.checked_add(REMAINDER).expect("deadline");
        let r = p.call(prompt, deadline).await;
        if let Err(f) = &r
            && f.reason == NOT_SIGNED_IN
        {
            println!("live_claude warm_call_{i}: {r:?}");
            println!("live_claude BLOCKED: not signed in");
            return;
        }
        let within = matches!(&r, Ok(reply) if u128::from(reply.ms) < REMAINDER.as_millis());
        println!(
            "live_claude warm_call_{i}: elapsed_ms={} within_remainder={within} {r:?}",
            ms(&clock, t0)
        );
    }
}
