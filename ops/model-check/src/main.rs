//! Runner: `toolaah-model-check [all|replication|race|dupkey] [--sync-mode MODE] [--broken]`.
//! Exit 0 when every property holds, 1 when one fails (counterexample printed), 2 on bad usage.

use std::process::ExitCode;

use toolaah_model_check::dupkey::DupKeyModel;
use toolaah_model_check::race::RaceModel;
use toolaah_model_check::replication::{ACKED_TXN_LOST, ReplicationModel, SyncMode};
use toolaah_model_check::{Outcome, check};

const USAGE: &str = "usage: toolaah-model-check [all|replication|race|dupkey] \
                     [--sync-mode async|vps|any1|any2] [--broken]";

fn replication(mode: SyncMode, broken: bool) -> Outcome {
    let model = ReplicationModel::new(mode);
    let out = check(if broken { model.broken() } else { model });
    print!("{out}");
    if mode == SyncMode::Async {
        if out.witness(ACKED_TXN_LOST).is_some() {
            println!("  RPO > 0 reachable under async: an acked txn is lost on promote");
        }
    } else if out.passed() && out.witness(ACKED_TXN_LOST).is_none() {
        println!("  RPO=0 holds under {}: no acked txn lost", mode.name());
    }
    out
}

fn run(name: &str, mode: Option<SyncMode>, broken: bool) -> Result<Vec<Outcome>, String> {
    Ok(match name {
        "all" => {
            if broken || mode.is_some() {
                return Err("`all` runs the correct variants only".into());
            }
            let mut outs: Vec<Outcome> = SyncMode::ALL
                .into_iter()
                .map(|m| replication(m, false))
                .collect();
            outs.extend(run("race", None, false)?);
            outs.extend(run("dupkey", None, false)?);
            outs
        }
        "replication" => vec![replication(mode.unwrap_or(SyncMode::Vps), broken)],
        "race" | "dupkey" if mode.is_some() => {
            return Err("--sync-mode applies to `replication` only".into());
        }
        "race" => {
            let model = RaceModel::new();
            let out = check(if broken { model.broken() } else { model });
            print!("{out}");
            vec![out]
        }
        "dupkey" => {
            let model = DupKeyModel::new();
            let out = check(if broken { model.broken() } else { model });
            print!("{out}");
            vec![out]
        }
        other => return Err(format!("unknown model `{other}`")),
    })
}

fn main() -> ExitCode {
    let mut name = None;
    let mut mode = None;
    let mut broken = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--broken" => broken = true,
            "--sync-mode" => match args.next().as_deref().and_then(SyncMode::parse) {
                Some(m) => mode = Some(m),
                None => {
                    eprintln!("bad --sync-mode\n{USAGE}");
                    return ExitCode::from(2);
                }
            },
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if name.is_none() && !arg.starts_with('-') => name = Some(arg),
            _ => {
                eprintln!("unexpected argument `{arg}`\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    match run(name.as_deref().unwrap_or("all"), mode, broken) {
        Ok(outs) => {
            let failed = outs.iter().filter(|o| !o.passed()).count();
            println!("summary: {} run(s), {failed} failed", outs.len());
            if failed == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
