//! The `sheet_import` command line.

use std::path::PathBuf;

/// One line of usage, printed with every usage error.
pub const USAGE: &str = "sheet_import --config <site.toml> [--parties <csv>] [--contacts <csv>] \
     [--vaults <csv>] [--bookings <csv>] --report <path prefix> [--apply [--confirm-prod]]";

/// Dry run (the default) or apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Everything runs and the txn is dropped.
    DryRun,
    /// The txn commits when the run is clean.
    Apply,
}

impl Mode {
    /// `dry_run` or `apply`, as the report prints it.
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::DryRun => "dry_run",
            Mode::Apply => "apply",
        }
    }
}

/// The input files; at least one is given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputFiles {
    /// `parties.csv`.
    pub parties: Option<PathBuf>,
    /// `contacts.csv`.
    pub contacts: Option<PathBuf>,
    /// `vaults.csv`.
    pub vaults: Option<PathBuf>,
    /// The ten-column bookings export.
    pub bookings: Option<PathBuf>,
}

/// A parsed command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    /// `--config`.
    pub config: PathBuf,
    /// The input files.
    pub inputs: InputFiles,
    /// `--report`: the reports are `<prefix>.md` and `<prefix>.json`.
    pub report: PathBuf,
    /// `--apply` or not.
    pub mode: Mode,
    /// `--confirm-prod` (only with `--apply`).
    pub confirm_prod: bool,
}

/// Parses the arguments after the program name. A repeated or unknown flag, a missing value (a
/// value may not start with `--`), a missing `--config`, `--report` or input file, and
/// `--confirm-prod` without `--apply` are errors that end with the usage line.
pub fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let usage = |msg: String| format!("{msg}; usage: {USAGE}");
    let (mut config, mut report) = (None, None);
    let mut inputs = InputFiles::default();
    let (mut apply, mut confirm_prod) = (false, false);
    while let Some(flag) = args.next() {
        let switch = match flag.as_str() {
            "--apply" => Some(&mut apply),
            "--confirm-prod" => Some(&mut confirm_prod),
            _ => None,
        };
        if let Some(switch) = switch {
            if std::mem::replace(switch, true) {
                return Err(usage(format!("{flag} is given twice")));
            }
            continue;
        }
        let slot = match flag.as_str() {
            "--config" => &mut config,
            "--report" => &mut report,
            "--parties" => &mut inputs.parties,
            "--contacts" => &mut inputs.contacts,
            "--vaults" => &mut inputs.vaults,
            "--bookings" => &mut inputs.bookings,
            _ => return Err(usage(format!("unknown argument `{flag}`"))),
        };
        let value = match args.next() {
            Some(v) if !v.is_empty() && !v.starts_with("--") => v,
            _ => return Err(usage(format!("{flag} needs a value"))),
        };
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(usage(format!("{flag} is given twice")));
        }
    }
    if confirm_prod && !apply {
        return Err(usage("--confirm-prod needs --apply".to_owned()));
    }
    let config = config.ok_or_else(|| usage("missing --config".to_owned()))?;
    let report = report.ok_or_else(|| usage("missing --report".to_owned()))?;
    if inputs == InputFiles::default() {
        return Err(usage(
            "give at least one of --parties, --contacts, --vaults, --bookings".to_owned(),
        ));
    }
    Ok(Args {
        config,
        inputs,
        report,
        mode: if apply { Mode::Apply } else { Mode::DryRun },
        confirm_prod,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Args, String> {
        parse_args(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn full_command_line() {
        let a = parse(&[
            "--config",
            "site.toml",
            "--parties",
            "p.csv",
            "--contacts",
            "c.csv",
            "--vaults",
            "v.csv",
            "--bookings",
            "b.csv",
            "--report",
            "out/r",
            "--apply",
            "--confirm-prod",
        ])
        .unwrap();
        assert_eq!(a.config, PathBuf::from("site.toml"));
        assert_eq!(a.inputs.parties, Some(PathBuf::from("p.csv")));
        assert_eq!(a.inputs.contacts, Some(PathBuf::from("c.csv")));
        assert_eq!(a.inputs.vaults, Some(PathBuf::from("v.csv")));
        assert_eq!(a.inputs.bookings, Some(PathBuf::from("b.csv")));
        assert_eq!(a.report, PathBuf::from("out/r"));
        assert_eq!(a.mode, Mode::Apply);
        assert!(a.confirm_prod);
    }

    #[test]
    fn dry_run_is_the_default() {
        let a = parse(&["--bookings", "b.csv", "--report", "r", "--config", "s"]).unwrap();
        assert_eq!(a.mode, Mode::DryRun);
        assert!(!a.confirm_prod);
        assert_eq!(a.inputs.parties, None);
    }

    #[test]
    fn confirm_prod_without_apply_is_a_usage_error() {
        let e = parse(&[
            "--config",
            "s",
            "--bookings",
            "x.csv",
            "--report",
            "r",
            "--confirm-prod",
        ])
        .unwrap_err();
        assert!(e.contains("--confirm-prod needs --apply"), "{e}");
        assert!(e.contains(USAGE), "{e}");
    }

    #[test]
    fn usage_errors() {
        let base = ["--config", "s", "--bookings", "b", "--report", "r"];
        let cases: &[&[&str]] = &[
            &[],
            &["--config", "s", "--report", "r"],
            &["--bookings", "b", "--report", "r"],
            &["--config", "s", "--bookings", "b"],
            &["--config", "s", "--bookings", "b", "--report"],
            &["--config", "s", "--bookings", "--report", "r"],
            &[
                "--config",
                "s",
                "--config",
                "t",
                "--bookings",
                "b",
                "--report",
                "r",
            ],
            &[
                "--config",
                "s",
                "--bookings",
                "b",
                "--bookings",
                "c",
                "--report",
                "r",
            ],
            &[
                "--config",
                "s",
                "--bookings",
                "b",
                "--report",
                "r",
                "--apply",
                "--apply",
            ],
            &[
                "--config",
                "s",
                "--bookings",
                "b",
                "--report",
                "r",
                "--dry-run",
            ],
            &["--config", "s", "--input", "b", "--report", "r"],
        ];
        for case in cases {
            let e = parse(case).unwrap_err();
            assert!(e.ends_with(USAGE), "{case:?}: {e}");
        }
        assert!(parse(&base).is_ok());
    }
}
