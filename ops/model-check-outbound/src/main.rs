//! Runner: `model-check-outbound [VARIANT]` (default `correct`).
//! Exit 0 when every property holds, 1 when one fails (counterexample printed), 2 on bad usage.

use std::process::ExitCode;

use model_check_outbound::{Variant, check};

fn usage() -> String {
    let names: Vec<&str> = Variant::ALL.iter().map(|v| v.name()).collect();
    format!("usage: model-check-outbound [{}]", names.join("|"))
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_else(|| "correct".to_string());
    if args.next().is_some() {
        eprintln!("{}", usage());
        return ExitCode::from(2);
    }
    if name == "-h" || name == "--help" {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }
    let Some(variant) = Variant::parse(&name) else {
        eprintln!("unknown variant `{name}`\n{}", usage());
        return ExitCode::from(2);
    };
    let out = check(variant);
    print!("{out}");
    if out.passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
