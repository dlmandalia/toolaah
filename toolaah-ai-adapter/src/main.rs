//! Thin binary (CR-053): `--config <site.toml>` (default `/etc/toolaah/site.toml`),
//! bind `0.0.0.0:<port>`, serve until SIGTERM (unix) or ctrl-c, exit 0.
//! Exit 2 on usage, config or bind errors, with one stderr line.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::ffi::OsString;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use tokio::net::TcpListener;
use toolaah_ai_adapter::chain::ChainAdapter;
use toolaah_clock::SystemClock;

const ME: &str = "toolaah-ai-adapter";
const USAGE: &str = "usage: toolaah-ai-adapter [--config <site.toml>]";
const DEFAULT_CONFIG: &str = "/etc/toolaah/site.toml";

#[tokio::main]
async fn main() -> ExitCode {
    let Some(path) = config_path(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let port = match toolaah_ai_adapter::listen_port(&path) {
        Ok(port) => port,
        Err(e) => {
            eprintln!("{ME}: {e}");
            return ExitCode::from(2);
        }
    };
    let adapter = Arc::new(ChainAdapter::new(
        Arc::new(SystemClock::new()),
        toolaah_ai_adapter::providers(),
    ));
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

/// `--config <path>` or no arguments; anything else is a usage error.
fn config_path(mut args: impl Iterator<Item = OsString>) -> Option<PathBuf> {
    match (args.next(), args.next(), args.next()) {
        (None, _, _) => Some(PathBuf::from(DEFAULT_CONFIG)),
        (Some(flag), Some(path), None) if flag == "--config" => Some(PathBuf::from(path)),
        _ => None,
    }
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
