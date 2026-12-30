//! CR-208 M27 sheet importer (02-prd FR-41, FR-74, FR-87; NFR-8; ADR-014, ADR-052; U4.02).
//!
//! `sheet_import --config <site.toml> [--parties <csv>] [--contacts <csv>] [--vaults <csv>]
//! [--bookings <csv>] --report <path prefix> [--apply [--confirm-prod]]` loads parties, contacts,
//! vault rows and bookings in one PostgreSQL transaction (`toolaah_sheet::sheet_import`). It is a
//! dry run unless `--apply` is given: the whole import and its reconciliation run, then the txn is
//! dropped. Every run that reaches the database writes `<prefix>.md` and `<prefix>.json`. An apply
//! on a `site` other than `test` also needs `--confirm-prod`.
//!
//! The password comes only from the file `db.password_file` names; no environment variable is
//! read, and no output holds the password or a URL with it.
//!
//! Exit codes:
//!
//! | Code | Meaning |
//! |---|---|
//! | 0 | Clean run: a dry run with no rejected rows and matching totals, or an apply that committed. |
//! | 2 | Usage, config, password-file or input I/O error, or a production apply without `--confirm-prod`. |
//! | 3 | Database unreachable, or a database error. |
//! | 4 | One or more rows rejected. Nothing was committed. |
//! | 5 | A reconciliation mismatch. Nothing was committed. |
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::process::ExitCode;
use std::sync::Arc;

use toolaah_clock::SystemClock;
use toolaah_ports::Clock;
use toolaah_sheet::sheet_import::{self as import, EXIT_DB, EXIT_USAGE, Report};

/// Runs the importer on the arguments after the program name; returns the exit code and the
/// line for stderr.
fn start(args: impl Iterator<Item = String>) -> (u8, String) {
    let args = match import::parse_args(args) {
        Ok(a) => a,
        Err(msg) => return (EXIT_USAGE, msg),
    };
    let cfg = match import::load_config(&args.config) {
        Ok(c) => c,
        Err(msg) => return (EXIT_USAGE, msg),
    };
    if let Err(msg) = import::guard(&cfg.site, args.mode, args.confirm_prod) {
        return (EXIT_USAGE, msg);
    }
    let inputs = match import::load_inputs(&args.inputs) {
        Ok(i) => i,
        Err(msg) => return (EXIT_USAGE, msg),
    };
    // Checked before the database, so an apply never commits without its report.
    if let Some(dir) = args.report.parent().filter(|d| !d.as_os_str().is_empty())
        && !dir.is_dir()
    {
        return (
            EXIT_USAGE,
            format!("--report: directory {} does not exist", dir.display()),
        );
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(_) => return (EXIT_DB, "cannot start the async runtime".to_owned()),
    };
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let report = match runtime.block_on(import::run(
        import::db_config(&cfg),
        clock,
        &inputs,
        args.mode,
    )) {
        Ok(r) => r,
        Err(e) => return (EXIT_DB, e.to_string()),
    };
    if let Err(e) = report.write(&args.report) {
        return (
            EXIT_USAGE,
            format!("cannot write the report {}: {e}", args.report.display()),
        );
    }
    (report.exit_code(), summary(&report, &args.report))
}

fn summary(r: &Report, prefix: &std::path::Path) -> String {
    format!(
        "{} {}: committed {}, {} rejected, {} mismatches; report {}.md and .json",
        r.mode.as_str(),
        r.result().as_str(),
        r.committed,
        r.rejected.len(),
        r.mismatches.len(),
        prefix.display()
    )
}

fn main() -> ExitCode {
    let (code, msg) = start(std::env::args().skip(1));
    eprintln!("sheet_import: {msg}");
    ExitCode::from(code)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs;
    use std::net::TcpListener;

    use toolaah_sheet::sheet_import::USAGE;

    use super::*;

    fn run(args: &[&str]) -> (u8, String) {
        start(args.iter().map(|a| (*a).to_owned()))
    }

    /// A temp dir with `site.toml` for `site` and a sentinel password file.
    fn site(name: &str, site: &str, port: u16) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("cr208-bin-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("pw"), "S3ntinel\n").unwrap();
        fs::write(
            dir.join("b.csv"),
            "row_key,booking_ref,legal_entity,party,commodity,side,qty,rate,date,old_excess\n",
        )
        .unwrap();
        let toml = format!(
            "role = \"primary\"\nsite = \"{site}\"\n[db]\nurl = \"postgres://127.0.0.1:{port}/x\"\n\
             password_file = {:?}\nmon_password_file = \"m\"\nsync_mode = \"single_node\"\n",
            dir.join("pw").display().to_string()
        );
        fs::write(dir.join("site.toml"), toml).unwrap();
        dir
    }

    #[test]
    fn no_arguments_is_usage() {
        let (code, msg) = run(&[]);
        assert_eq!(code, 2);
        assert!(msg.ends_with(USAGE), "{msg}");
    }

    #[test]
    fn confirm_prod_without_apply_exits_2() {
        let (code, msg) = run(&[
            "--config",
            "cfg.toml",
            "--bookings",
            "x.csv",
            "--report",
            "r",
            "--confirm-prod",
        ]);
        assert_eq!(code, 2);
        assert!(msg.contains("--confirm-prod needs --apply"), "{msg}");
    }

    #[test]
    fn production_apply_exits_2_and_connects_to_nothing() {
        // A listener on a free port: an attempt to connect would be accepted and counted.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = site("pc", "pc", port);
        let prefix = dir.join("report");
        let cfg = dir.join("site.toml");
        let (code, msg) = run(&[
            "--config",
            cfg.to_str().unwrap(),
            "--bookings",
            dir.join("b.csv").to_str().unwrap(),
            "--report",
            prefix.to_str().unwrap(),
            "--apply",
        ]);
        assert_eq!(code, 2, "{msg}");
        assert!(msg.contains("--confirm-prod"), "{msg}");
        assert!(!msg.contains("S3ntinel"), "{msg}");
        assert!(listener.accept().is_err(), "the guard must not connect");
        assert!(!dir.join("report.json").exists());
        assert!(!dir.join("report.md").exists());
    }

    #[test]
    fn missing_report_directory_exits_2_before_the_database() {
        let dir = site("nodir", "test", 1);
        let (code, msg) = run(&[
            "--config",
            dir.join("site.toml").to_str().unwrap(),
            "--bookings",
            dir.join("b.csv").to_str().unwrap(),
            "--report",
            dir.join("missing/r").to_str().unwrap(),
        ]);
        assert_eq!(code, 2, "{msg}");
        assert!(msg.contains("does not exist"), "{msg}");
    }

    #[test]
    fn unreachable_database_exits_3_without_the_password() {
        let dir = site("down", "test", 1);
        let (code, msg) = run(&[
            "--config",
            dir.join("site.toml").to_str().unwrap(),
            "--bookings",
            dir.join("b.csv").to_str().unwrap(),
            "--report",
            dir.join("r").to_str().unwrap(),
        ]);
        assert_eq!(code, 3, "{msg}");
        assert!(!msg.contains("S3ntinel"), "{msg}");
    }
}
