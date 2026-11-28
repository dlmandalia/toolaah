//! Read-only loader for `prompts/job_c/v<N>`. It reads the five files, checks
//! them and returns them as one value, or a typed error. It never writes.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::validate;

pub const CTX: &str = "{ctx}";
pub const INPUT: &str = "{input}";

/// Every file of one job C prompt version.
#[derive(Debug, Clone)]
pub struct JobCPrompts {
    pub system: String,
    pub user_tmpl: String,
    pub schema: Value,
    pub examples: Vec<Example>,
    pub golden: Vec<GoldenCase>,
}

/// One `examples.jsonl` line.
#[derive(Debug, Clone)]
pub struct Example {
    pub input: Value,
    pub output: Value,
}

/// One `golden.jsonl` line.
#[derive(Debug, Clone)]
pub struct GoldenCase {
    pub case: String,
    pub input: Value,
    pub expected: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    Missing {
        file: String,
    },
    Io {
        file: String,
        reason: String,
    },
    BadJson {
        file: String,
        line: usize,
        reason: String,
    },
    BadLine {
        file: String,
        line: usize,
        reason: String,
    },
    NotStrict {
        path: String,
        reason: String,
    },
    BadTemplate {
        reason: String,
    },
    InputInvalid {
        case: String,
        path: String,
        reason: String,
    },
    AnswerInvalid {
        case: String,
        path: String,
        reason: String,
    },
    PlaceholderLeft {
        case: String,
        placeholder: String,
    },
    GuardBroken {
        case: String,
        reason: String,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing { file } => write!(f, "{file} is missing"),
            Self::Io { file, reason } => write!(f, "{file}: {reason}"),
            Self::BadJson { file, line, reason } => {
                write!(f, "{file} line {line}: bad JSON: {reason}")
            }
            Self::BadLine { file, line, reason } => write!(f, "{file} line {line}: {reason}"),
            Self::NotStrict { path, reason } => {
                write!(f, "schema.json not strict at {path}: {reason}")
            }
            Self::BadTemplate { reason } => write!(f, "user.tmpl: {reason}"),
            Self::InputInvalid { case, path, reason } => {
                write!(f, "{case}: input invalid at {path}: {reason}")
            }
            Self::AnswerInvalid { case, path, reason } => {
                write!(f, "{case}: answer invalid at {path}: {reason}")
            }
            Self::PlaceholderLeft { case, placeholder } => {
                write!(f, "{case}: {placeholder} left after fill")
            }
            Self::GuardBroken { case, reason } => write!(f, "{case}: input guard broken: {reason}"),
        }
    }
}

/// `prompts/job_c/v1` in this checkout.
pub fn v1_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("prompts")
        .join("job_c")
        .join("v1")
}

/// A synthetic `ctx` in the §2 shape, with invented parties.
pub fn synthetic_ctx() -> Value {
    json!({
        "today": "26-11-2026",
        "tz": "Asia/Kolkata",
        "group": "Test Group",
        "parties": [
            {"name": "MEGHNA ORNAMENTS", "aliases": ["meghna"]},
            {"name": "TARANG GOLD", "aliases": ["tarang", "<tarang>"]}
        ],
        "commodities": [{"code": "silver", "unit": "kg", "package": "peti", "package_qty": 30, "rate_basis": "per kg"}],
        "open_trades": []
    })
}

fn read_text(dir: &Path, file: &str) -> Result<String, LoadError> {
    fs::read_to_string(dir.join(file)).map_err(|err| match err.kind() {
        ErrorKind::NotFound => LoadError::Missing {
            file: file.to_string(),
        },
        _ => LoadError::Io {
            file: file.to_string(),
            reason: err.to_string(),
        },
    })
}

fn parse_json(file: &str, line: usize, text: &str) -> Result<Value, LoadError> {
    serde_json::from_str(text).map_err(|err| LoadError::BadJson {
        file: file.to_string(),
        line: if line == 0 { err.line() } else { line },
        reason: err.to_string(),
    })
}

/// Parses a JSONL file into objects whose keys are exactly `keys`.
fn read_jsonl(dir: &Path, file: &str, keys: &[&str]) -> Result<Vec<(usize, Value)>, LoadError> {
    let text = read_text(dir, file)?;
    let mut rows = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let value = parse_json(file, i + 1, line)?;
        let has_keys = value.as_object().is_some_and(|row| {
            row.len() == keys.len() && keys.iter().all(|key| row.contains_key(*key))
        });
        if !has_keys {
            let reason = format!("a line must hold exactly the keys {keys:?}");
            return Err(LoadError::BadLine {
                file: file.to_string(),
                line: i + 1,
                reason,
            });
        }
        rows.push((i + 1, value));
    }
    if rows.is_empty() {
        return Err(LoadError::BadLine {
            file: file.to_string(),
            line: 0,
            reason: "no lines".to_string(),
        });
    }
    Ok(rows)
}

/// Serialises `value` for the template: JSON with every `<` and `>` written
/// as `\u003c` / `\u003e`, so no data can close the `<input>` tag.
pub fn guarded_json(value: &Value) -> String {
    value
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
}

/// Fills `{ctx}` and `{input}` once, in one left-to-right pass.
pub fn fill(tmpl: &str, ctx: &Value, input: &Value) -> String {
    let (ctx, input) = (guarded_json(ctx), guarded_json(input));
    let mut out = String::new();
    let mut rest = tmpl;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(tail) = rest.strip_prefix(CTX) {
            out.push_str(&ctx);
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix(INPUT) {
            out.push_str(&input);
            rest = tail;
        } else {
            out.push('{');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Fills the template for one case and checks the result: no placeholder
/// left, exactly one `<input>` and `</input>`, the input JSON between them.
pub fn check_fill(tmpl: &str, case: &str, ctx: &Value, input: &Value) -> Result<String, LoadError> {
    let filled = fill(tmpl, ctx, input);
    for placeholder in [CTX, INPUT] {
        if filled.contains(placeholder) {
            return Err(LoadError::PlaceholderLeft {
                case: case.to_string(),
                placeholder: placeholder.to_string(),
            });
        }
    }
    let broken = |reason: &str| LoadError::GuardBroken {
        case: case.to_string(),
        reason: reason.to_string(),
    };
    if filled.matches("<input>").count() != 1 || filled.matches("</input>").count() != 1 {
        return Err(broken("needs exactly one <input> and one </input>"));
    }
    let inside = filled
        .split_once("<input>")
        .and_then(|(_, after)| after.split_once("</input>"))
        .map(|(inside, _)| inside)
        .ok_or_else(|| broken("<input> does not come before </input>"))?;
    match serde_json::from_str::<Value>(inside) {
        Ok(parsed) if &parsed == input => Ok(filled),
        _ => Err(broken("text inside <input> is not the input JSON")),
    }
}

fn check_template(tmpl: &str) -> Result<(), LoadError> {
    let bad = |reason: String| Err(LoadError::BadTemplate { reason });
    for placeholder in [CTX, INPUT] {
        let count = tmpl.matches(placeholder).count();
        if count != 1 {
            return bad(format!("{placeholder} appears {count} times, not once"));
        }
    }
    let braces = tmpl.matches('{').count() + tmpl.matches('}').count();
    if braces != 4 {
        return bad("only {ctx} and {input} may use braces".to_string());
    }
    Ok(())
}

fn answer_err(case: &str, (path, reason): (String, String)) -> LoadError {
    LoadError::AnswerInvalid {
        case: case.to_string(),
        path,
        reason,
    }
}

fn input_err(case: &str, (path, reason): (String, String)) -> LoadError {
    LoadError::InputInvalid {
        case: case.to_string(),
        path,
        reason,
    }
}

/// Loads and checks one prompt version folder. Read-only.
pub fn load(dir: &Path) -> Result<JobCPrompts, LoadError> {
    let system = read_text(dir, "system.txt")?;
    let user_tmpl = read_text(dir, "user.tmpl")?;
    let schema = parse_json("schema.json", 0, &read_text(dir, "schema.json")?)?;
    validate::check_strict(&schema)
        .map_err(|(path, reason)| LoadError::NotStrict { path, reason })?;
    check_template(&user_tmpl)?;
    let ctx = synthetic_ctx();

    let mut examples = Vec::new();
    for (line, mut row) in read_jsonl(dir, "examples.jsonl", &["input", "output"])? {
        let case = format!("examples.jsonl:{line}");
        let (input, output) = (row["input"].take(), row["output"].take());
        validate::check_input(&input).map_err(|err| input_err(&case, err))?;
        validate::check_answer(&schema, &output, &input).map_err(|err| answer_err(&case, err))?;
        check_fill(&user_tmpl, &case, &ctx, &input)?;
        examples.push(Example { input, output });
    }

    let mut golden: Vec<GoldenCase> = Vec::new();
    for (line, mut row) in read_jsonl(dir, "golden.jsonl", &["case", "input", "expected"])? {
        let case = match row["case"].as_str() {
            Some(slug) if !slug.is_empty() && golden.iter().all(|seen| seen.case != slug) => {
                slug.to_string()
            }
            _ => {
                let reason = "case must be a unique non-empty string".to_string();
                return Err(LoadError::BadLine {
                    file: "golden.jsonl".to_string(),
                    line,
                    reason,
                });
            }
        };
        let (input, expected) = (row["input"].take(), row["expected"].take());
        validate::check_input(&input).map_err(|err| input_err(&case, err))?;
        validate::check_answer(&schema, &expected, &input).map_err(|err| answer_err(&case, err))?;
        check_fill(&user_tmpl, &case, &ctx, &input)?;
        golden.push(GoldenCase {
            case,
            input,
            expected,
        });
    }

    Ok(JobCPrompts {
        system,
        user_tmpl,
        schema,
        examples,
        golden,
    })
}
