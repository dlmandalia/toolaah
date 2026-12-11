//! Runner: `model-check-notes [c2|handover|edit] [--broken <variant>]`. With no arguments every
//! correct model runs. Exit 0 when every property holds (state counts printed), 1 when one fails
//! (counterexample printed), 2 on bad usage.

use std::process::ExitCode;

use model_check_notes::{Report, c2, check_c2, check_edit, check_handover, edit, handover};

const USAGE: &str = "usage: model-check-notes [c2|handover|edit] [--broken <variant>]
  c2       --broken old-open | ask-before-series
  handover --broken no-recheck
  edit     --broken no-recheck-no-unique | insert-first";

fn reports(model: &str, broken: Option<&str>) -> Option<Vec<Report>> {
    Some(match (model, broken) {
        ("c2", None) => vec![check_c2(c2::Variant::Correct)],
        ("c2", Some(v)) => vec![check_c2(c2::Variant::parse(v)?)],
        ("handover", None) => vec![check_handover(handover::Variant::Correct)],
        ("handover", Some(v)) => vec![check_handover(handover::Variant::parse(v)?)],
        ("edit", None) => check_edit(edit::Variant::Correct),
        ("edit", Some(v)) => check_edit(edit::Variant::parse(v)?),
        _ => return None,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let runs = match args.as_slice() {
        [] => ["c2", "handover", "edit"]
            .iter()
            .filter_map(|m| reports(m, None))
            .flatten()
            .collect(),
        ["-h" | "--help"] => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        [model] => match reports(model, None) {
            Some(r) => r,
            None => return usage(),
        },
        [model, "--broken", variant] => match reports(model, Some(variant)) {
            Some(r) => r,
            None => return usage(),
        },
        _ => return usage(),
    };
    let mut passed = true;
    for r in &runs {
        print!("{r}");
        passed &= r.passed();
    }
    let total: usize = runs.iter().map(|r| r.unique_states).sum();
    if passed {
        println!(
            "ALL PROPERTIES HOLD ({} runs, {total} unique states)",
            runs.len()
        );
        ExitCode::SUCCESS
    } else {
        println!("PROPERTY VIOLATED (counterexample above)");
        ExitCode::from(1)
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
