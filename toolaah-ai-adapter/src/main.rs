//! Thin binary (CR-053): `--config <site.toml>` (default `/etc/toolaah/site.toml`),
//! bind `0.0.0.0:<port>`, serve until SIGTERM (unix) or ctrl-c, exit 0.
//! Exit 2 on usage, config, prompts or bind errors, with one stderr line.
//!
//! The chain runs the `openai:gpt-6-luna`, `claude` and `local` steps (CR-054),
//! all filled from `--prompts <dir>` (default `prompts`). Their values are
//! constants: site.toml has no keys for them yet. The `local` step's address
//! is picked by `local::select_addr` (CR-074) on the first `local` call
//! (CR-083, ADR-025): the `TOOLAAH_QWEN_ADDR` override, else the compose name
//! if it resolves, else the native loopback listener. A chain without `local`
//! never triggers it, so start-up needs no Qwen. A set override is still
//! checked at start-up, as text only, and a refused one is exit 2. The
//! `openai:gpt-6-luna` step is the Codex CLI on the ChatGPT subscription
//! (CR-057); its helpers are warmed in the background at start-up, outside any
//! window, and a failed warm-up is one stderr line.
//!
//! Test stack only (CR-171, 03-hld-test §2–3): `--mock-fixtures <dir>` swaps
//! the three steps for the `mock` steps alone (`mock` reads fixtures under
//! `<dir>`, `mock:<outcome>` forces one), builds no Codex or Claude provider
//! and warms nothing. A `<dir>` that is not a directory is exit 2. Without the
//! flag, a chain with a mock entry is refused per request (422 VALIDATION).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::HashMap;
use std::ffi::OsString;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use tokio::net::TcpListener;
use toolaah_ai_adapter::chain::{ChainAdapter, ChainProvider, FilePrompts, PromptSource};
use toolaah_ai_adapter::claude::{self, ClaudeChainStep, ClaudeProvider, CliLauncher};
use toolaah_ai_adapter::codex::{self, CodexChainStep, CodexProvider};
use toolaah_ai_adapter::local::{self, LazyLocalStep};
use toolaah_ai_adapter::mock;
use toolaah_clock::{Clock, SystemClock};

const ME: &str = "toolaah-ai-adapter";
const USAGE: &str =
    "usage: toolaah-ai-adapter [--config <site.toml>] [--prompts <dir>] [--mock-fixtures <dir>]";
const DEFAULT_CONFIG: &str = "/etc/toolaah/site.toml";
const DEFAULT_PROMPTS: &str = "prompts";
const CODEX_PROGRAM: &str = "codex";
const CLAUDE_PROGRAM: &str = "claude";
const CLAUDE_MODEL: &str = "haiku";
const LOCAL_MODEL: &str = "qwen3.5-4b";

#[tokio::main]
async fn main() -> ExitCode {
    let Some(args) = parse_args(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let port = match toolaah_ai_adapter::listen_port(&args.config) {
        Ok(port) => port,
        Err(e) => {
            eprintln!("{ME}: {e}");
            return ExitCode::from(2);
        }
    };
    if !args.prompts.is_dir() {
        eprintln!(
            "{ME}: prompts root {} does not exist",
            args.prompts.display()
        );
        return ExitCode::from(2);
    }
    if let Some(root) = &args.mock_fixtures
        && !root.is_dir()
    {
        eprintln!("{ME}: mock fixtures root {} does not exist", root.display());
        return ExitCode::from(2);
    }
    let local_override = std::env::var_os(local::ADDR_ENV);
    if let Some(value) = &local_override
        && let Err(e) = local::select_addr(Some(value), || false)
    {
        eprintln!("{ME}: {}: {e}", local::ADDR_ENV);
        return ExitCode::from(2);
    }
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let prompts: Arc<dyn PromptSource> = Arc::new(FilePrompts::new(args.prompts));
    let is_test_role = args.mock_fixtures.is_some();
    let steps = match args.mock_fixtures {
        Some(root) => mock::chain_steps(clock.clone(), root),
        None => providers(&clock, &prompts, local_override),
    };
    let adapter = Arc::new(ChainAdapter::new(clock.clone(), steps).with_test_role(is_test_role));
    let listener = match TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("{ME}: bind 0.0.0.0:{port}: {e}");
            return ExitCode::from(2);
        }
    };
    match toolaah_ai_adapter::serve(listener, adapter, shutdown()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{ME}: serve: {e}");
            ExitCode::FAILURE
        }
    }
}

struct Args {
    config: PathBuf,
    prompts: PathBuf,
    mock_fixtures: Option<PathBuf>,
}

/// `--config <path>`, `--prompts <dir>` and `--mock-fixtures <dir>`, each at
/// most once, in any order; anything else is a usage error.
fn parse_args(mut args: impl Iterator<Item = OsString>) -> Option<Args> {
    let mut config = None;
    let mut prompts = None;
    let mut mock_fixtures = None;
    while let Some(flag) = args.next() {
        let slot = if flag == "--config" {
            &mut config
        } else if flag == "--prompts" {
            &mut prompts
        } else if flag == "--mock-fixtures" {
            &mut mock_fixtures
        } else {
            return None;
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(PathBuf::from(args.next()?));
    }
    Some(Args {
        config: config.unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG)),
        prompts: prompts.unwrap_or_else(|| PathBuf::from(DEFAULT_PROMPTS)),
        mock_fixtures,
    })
}

/// The three chain steps, keyed by their wire names; all share `prompts`.
/// The `local` step picks its address from `local_override` on its first call.
fn providers(
    clock: &Arc<dyn Clock>,
    prompts: &Arc<dyn PromptSource>,
    local_override: Option<OsString>,
) -> HashMap<String, Arc<dyn ChainProvider>> {
    let codex = CodexProvider::new(clock.clone(), PathBuf::from(CODEX_PROGRAM));
    let warm = codex.clone();
    tokio::spawn(async move {
        if let Err(f) = warm.warm().await {
            eprintln!("{ME}: {} warm-up: {f}", codex::PROVIDER_NAME);
        }
    });
    let claude = ClaudeProvider::new(
        clock.clone(),
        PathBuf::from(CLAUDE_PROGRAM),
        CLAUDE_MODEL.to_owned(),
        Arc::new(CliLauncher),
    );
    let warm = claude.clone();
    tokio::spawn(async move {
        if let Err(f) = warm.warm().await {
            eprintln!("{ME}: {} warm-up: {f}", claude::PROVIDER_NAME);
        }
    });
    let local = LazyLocalStep::new(
        local_override,
        local::compose_present,
        LOCAL_MODEL.to_owned(),
        clock.clone(),
        prompts.clone(),
    );
    let steps: [(&str, Arc<dyn ChainProvider>); 3] = [
        (
            codex::PROVIDER_NAME,
            Arc::new(CodexChainStep::new(codex, prompts.clone())),
        ),
        (
            claude::PROVIDER_NAME,
            Arc::new(ClaudeChainStep::new(claude, prompts.clone())),
        ),
        (local::PROVIDER, Arc::new(local)),
    ];
    steps
        .into_iter()
        .map(|(name, step)| (name.to_owned(), step))
        .collect()
}

/// Resolves on ctrl-c, or on SIGTERM on unix. A handler that cannot be
/// installed never fires, so the other one still stops the server.
async fn shutdown() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let term = async {
            match signal(SignalKind::terminate()) {
                Ok(mut term) => {
                    term.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            () = ctrl_c => {}
            () = term => {}
        }
    }
    #[cfg(not(unix))]
    ctrl_c.await;
}
