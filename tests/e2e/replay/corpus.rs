//! Golden corpus loader (U2.21 layout, 04-lld/02-w2-ops.md §6;
//! 07-test-plan.md §3). Each `*.json` under `tests/golden/booking/` holds
//! one case object or an array of them:
//!
//! ```text
//! {id, chat_line, wa_msg_json, expect{writes, asks, reply_re, eyes}}
//! ```
//!
//! - `chat_line`: string, or array of strings (one per message).
//! - `wa_msg_json`: GOWA webhook object, or an array of them sent in order;
//!   `expect` applies after the last one.
//! - `expect.writes`: distinct ledger objects (non-`ask` `event` rows) the
//!   case's messages write; `expect.asks`: new `ask` rows for the chat;
//!   `expect.reply_re`: regex one reply text must match, or `null`;
//!   `expect.eyes`: whether a 👀 reaction is sent.
//! - optional `path`: `code` | `cloud` | `local` | `file` (NFR-1 class;
//!   default `cloud`).
//!
//! Loading fails closed: a missing key, a wrong type, a bad regex, a
//! duplicate id or an empty corpus is an error, never a skipped case.
//! A UTF-8 BOM and CRLF line ends are accepted (Windows checkouts, NFR-4).

use std::fmt;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

/// NFR-1 path class (03-hld-wa-path.md §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PathClass {
    Code,
    Cloud,
    Local,
    File,
}

impl PathClass {
    /// p95 `reply_deadline` in ms. Local = cloud window end (5.85 s) + 12 s.
    pub fn deadline_ms(self) -> u64 {
        match self {
            Self::Code => 6_000,
            Self::Cloud => 8_000,
            Self::Local => 17_850,
            Self::File => 15_000,
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "code" => Some(Self::Code),
            "cloud" => Some(Self::Cloud),
            "local" => Some(Self::Local),
            "file" => Some(Self::File),
            _ => None,
        }
    }
}

/// Expected outcome of a case.
#[derive(Debug, Clone)]
pub struct Expect {
    pub writes: u64,
    pub asks: u64,
    pub reply_re: Option<Regex>,
    pub eyes: bool,
}

/// One golden case.
#[derive(Debug, Clone)]
pub struct GoldenCase {
    pub id: String,
    pub chat_lines: Vec<String>,
    /// Webhook objects, in send order (never empty).
    pub messages: Vec<Value>,
    pub expect: Expect,
    pub path: PathClass,
    /// File it came from.
    pub source: PathBuf,
}

/// Every way loading fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorpusError {
    /// The directory is missing or unreadable.
    Dir { path: PathBuf, err: String },
    /// No case found.
    Empty(PathBuf),
    /// A file is not valid JSON.
    Json { file: PathBuf, err: String },
    /// A case is missing a key or has a wrong type.
    Field {
        file: PathBuf,
        case: String,
        field: &'static str,
        why: String,
    },
    /// Two cases share an id.
    DuplicateId {
        id: String,
        first: PathBuf,
        second: PathBuf,
    },
}

impl fmt::Display for CorpusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Dir { path, err } => write!(f, "golden corpus dir {}: {err}", path.display()),
            Self::Empty(p) => write!(f, "golden corpus {} has no cases", p.display()),
            Self::Json { file, err } => write!(f, "{}: not JSON: {err}", file.display()),
            Self::Field {
                file,
                case,
                field,
                why,
            } => {
                write!(f, "{} case {case}: `{field}` {why}", file.display())
            }
            Self::DuplicateId { id, first, second } => write!(
                f,
                "case id {id} defined in {} and {}",
                first.display(),
                second.display()
            ),
        }
    }
}

impl std::error::Error for CorpusError {}

/// Loads every `*.json` under `dir` (recursive), sorted by case id.
pub fn load_dir(dir: &Path) -> Result<Vec<GoldenCase>, CorpusError> {
    let mut files = Vec::new();
    collect_json(dir, &mut files)?;
    files.sort();
    let mut cases: Vec<GoldenCase> = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).map_err(|e| CorpusError::Dir {
            path: file.clone(),
            err: e.to_string(),
        })?;
        for case in parse_cases(&text, &file)? {
            if let Some(prev) = cases.iter().find(|c| c.id == case.id) {
                return Err(CorpusError::DuplicateId {
                    id: case.id,
                    first: prev.source.clone(),
                    second: file.clone(),
                });
            }
            cases.push(case);
        }
    }
    if cases.is_empty() {
        return Err(CorpusError::Empty(dir.to_path_buf()));
    }
    cases.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(cases)
}

fn collect_json(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), CorpusError> {
    let read = std::fs::read_dir(dir).map_err(|e| CorpusError::Dir {
        path: dir.to_path_buf(),
        err: e.to_string(),
    })?;
    for entry in read {
        let path = entry
            .map_err(|e| CorpusError::Dir {
                path: dir.to_path_buf(),
                err: e.to_string(),
            })?
            .path();
        if path.is_dir() {
            collect_json(&path, out)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
            out.push(path);
        }
    }
    Ok(())
}

/// Parses one file's text: a case object or an array of case objects.
pub fn parse_cases(text: &str, file: &Path) -> Result<Vec<GoldenCase>, CorpusError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let v: Value = serde_json::from_str(text).map_err(|e| CorpusError::Json {
        file: file.to_path_buf(),
        err: e.to_string(),
    })?;
    match v {
        Value::Array(items) => items.iter().map(|c| parse_case(c, file)).collect(),
        obj @ Value::Object(_) => Ok(vec![parse_case(&obj, file)?]),
        _ => Err(CorpusError::Field {
            file: file.to_path_buf(),
            case: "?".into(),
            field: "<root>",
            why: "must be a case object or an array of them".into(),
        }),
    }
}

/// Parses one case object, failing closed.
pub fn parse_case(v: &Value, file: &Path) -> Result<GoldenCase, CorpusError> {
    let id_hint = v
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("?")
        .to_string();
    let err = |field: &'static str, why: &str| CorpusError::Field {
        file: file.to_path_buf(),
        case: id_hint.clone(),
        field,
        why: why.to_string(),
    };

    let id = v
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| err("id", "is missing or not a non-empty string"))?
        .to_string();

    let chat_lines = match v.get("chat_line") {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) if !a.is_empty() => a
            .iter()
            .map(|x| x.as_str().map(str::to_string))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| err("chat_line", "array must hold only strings"))?,
        _ => {
            return Err(err(
                "chat_line",
                "is missing or not a string / non-empty array",
            ));
        }
    };

    let messages = match v.get("wa_msg_json") {
        Some(o @ Value::Object(_)) => vec![o.clone()],
        Some(Value::Array(a)) if !a.is_empty() && a.iter().all(Value::is_object) => a.clone(),
        _ => {
            return Err(err(
                "wa_msg_json",
                "is missing or not an object / non-empty array of objects",
            ));
        }
    };
    for m in &messages {
        if msg_id(m).is_none() {
            return Err(err("wa_msg_json", "message has no payload.id"));
        }
    }

    let expect = v
        .get("expect")
        .filter(|e| e.is_object())
        .ok_or_else(|| err("expect", "is missing or not an object"))?;
    let writes = expect
        .get("writes")
        .and_then(Value::as_u64)
        .ok_or_else(|| err("expect.writes", "is missing or not a non-negative integer"))?;
    let asks = expect
        .get("asks")
        .and_then(Value::as_u64)
        .ok_or_else(|| err("expect.asks", "is missing or not a non-negative integer"))?;
    let eyes = expect
        .get("eyes")
        .and_then(Value::as_bool)
        .ok_or_else(|| err("expect.eyes", "is missing or not a boolean"))?;
    let reply_re = match expect.get("reply_re") {
        Some(Value::Null) => None,
        Some(Value::String(s)) => Some(
            Regex::new(s)
                .map_err(|e| err("expect.reply_re", &format!("is not a valid regex: {e}")))?,
        ),
        _ => return Err(err("expect.reply_re", "is missing or not a string / null")),
    };

    let path = match v.get("path") {
        None | Some(Value::Null) => PathClass::Cloud,
        Some(Value::String(s)) => {
            PathClass::parse(s).ok_or_else(|| err("path", "must be code|cloud|local|file"))?
        }
        Some(_) => return Err(err("path", "must be a string")),
    };

    Ok(GoldenCase {
        id,
        chat_lines,
        messages,
        expect: Expect {
            writes,
            asks,
            reply_re,
            eyes,
        },
        path,
        source: file.to_path_buf(),
    })
}

/// `payload.id` of a GOWA webhook object.
pub fn msg_id(m: &Value) -> Option<&str> {
    m.get("payload")
        .and_then(|p| p.get("id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// `payload.chat_id`, else `payload.from`, of a GOWA webhook object.
pub fn chat_jid(m: &Value) -> Option<&str> {
    let p = m.get("payload")?;
    p.get("chat_id")
        .or_else(|| p.get("from"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}
