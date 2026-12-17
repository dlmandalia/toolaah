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
//! - optional `given` (README "Preconditions (`given`)"; CR-170): the
//!   case's preconditions, loaded into [`Given`] and honoured by the
//!   runner (`super::runner`). Keys: `isolated` and `clock_from_msg_ts`
//!   (booleans), `seed_bars` (`[{bar_no, net_kg}]`, `net_kg` a decimal kg
//!   string), `alloc_run_after` (boolean), `party_tds` (`{party name:
//!   "<decimal>%"}`) and `no_prior_trade_for` (a party name). A missing or
//!   `null` `given` (or key) is the default: no precondition. An unknown
//!   key, a wrong type, a bad `net_kg` or a bad TDS rate is an error.
//!
//! Loading fails closed: a missing key, a wrong type, a bad regex, a
//! duplicate id or an empty corpus is an error, never a skipped case.
//! A UTF-8 BOM and CRLF line ends are accepted (Windows checkouts, NFR-4).

use std::collections::BTreeMap;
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

/// One bar to receive before a case (`given.seed_bars`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SeedBar {
    pub bar_no: String,
    /// Net weight in kg, a decimal string (`"30.0351"`).
    pub net_kg: String,
}

/// A case's preconditions (`given`; README "Preconditions (`given`)").
/// The default is no precondition at all.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Given {
    /// Start the case with no earlier trades, asks, claims or pending sends
    /// for its parties and chats.
    pub isolated: bool,
    /// Set the core and bridge clocks to each message's
    /// `payload.timestamp` before it is posted.
    pub clock_from_msg_ts: bool,
    /// Bars received before the first message.
    pub seed_bars: Vec<SeedBar>,
    /// Run an allotment after the last message settles.
    pub alloc_run_after: bool,
    /// Party display name -> TDS rate (`"0.05%"`), set before the case.
    pub party_tds: BTreeMap<String, String>,
    /// Party display name that must have no live trade before the case.
    pub no_prior_trade_for: Option<String>,
}

/// The `given` keys the loader knows; any other key is an error.
pub const GIVEN_KEYS: [&str; 6] = [
    "isolated",
    "clock_from_msg_ts",
    "seed_bars",
    "alloc_run_after",
    "party_tds",
    "no_prior_trade_for",
];

/// One golden case.
#[derive(Debug, Clone)]
pub struct GoldenCase {
    pub id: String,
    pub chat_lines: Vec<String>,
    /// Webhook objects, in send order (never empty).
    pub messages: Vec<Value>,
    pub expect: Expect,
    pub path: PathClass,
    /// Preconditions (`given`), default when absent.
    pub given: Given,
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

    let given = parse_given(v.get("given")).map_err(|(field, why)| err(field, &why))?;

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
        given,
        source: file.to_path_buf(),
    })
}

type GivenErr = (&'static str, String);

/// Parses `given`, failing closed. `None` or `null` is [`Given::default`];
/// a `null` key is that key's default.
pub fn parse_given(v: Option<&Value>) -> Result<Given, GivenErr> {
    let obj = match v {
        None | Some(Value::Null) => return Ok(Given::default()),
        Some(Value::Object(o)) => o,
        Some(_) => return Err(("given", "must be an object or null".into())),
    };
    if let Some(k) = obj.keys().find(|k| !GIVEN_KEYS.contains(&k.as_str())) {
        return Err(("given", format!("has unknown key `{k}`")));
    }
    let flag = |key: &str, field: &'static str| -> Result<bool, GivenErr> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(false),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err((field, "must be a boolean".into())),
        }
    };
    let isolated = flag("isolated", "given.isolated")?;
    let clock_from_msg_ts = flag("clock_from_msg_ts", "given.clock_from_msg_ts")?;
    let alloc_run_after = flag("alloc_run_after", "given.alloc_run_after")?;

    let seed_bars = match obj.get("seed_bars") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(parse_seed_bar)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|why| ("given.seed_bars", why))?,
        Some(_) => return Err(("given.seed_bars", "must be an array".into())),
    };

    let party_tds = match obj.get("party_tds") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(o)) => {
            let mut m = BTreeMap::new();
            for (name, rate) in o {
                if name.trim().is_empty() {
                    return Err(("given.party_tds", "has an empty party name".into()));
                }
                let r = rate.as_str().ok_or_else(|| {
                    ("given.party_tds", format!("{name}: rate must be a string"))
                })?;
                tds_rate_bp(r).map_err(|why| ("given.party_tds", format!("{name}: {why}")))?;
                m.insert(name.clone(), r.to_string());
            }
            m
        }
        Some(_) => return Err(("given.party_tds", "must be an object".into())),
    };

    let no_prior_trade_for = match obj.get("no_prior_trade_for") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        Some(_) => {
            return Err((
                "given.no_prior_trade_for",
                "must be a non-empty string or null".into(),
            ));
        }
    };

    Ok(Given {
        isolated,
        clock_from_msg_ts,
        seed_bars,
        alloc_run_after,
        party_tds,
        no_prior_trade_for,
    })
}

fn parse_seed_bar(v: &Value) -> Result<SeedBar, String> {
    let o = v.as_object().ok_or("each bar must be an object")?;
    if let Some(k) = o.keys().find(|k| *k != "bar_no" && *k != "net_kg") {
        return Err(format!("bar has unknown key `{k}`"));
    }
    let bar_no = o
        .get("bar_no")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or("bar_no must be a non-empty string")?;
    let net_kg = o
        .get("net_kg")
        .and_then(Value::as_str)
        .ok_or("net_kg must be a decimal string")?;
    kg_to_e4(net_kg).map_err(|why| format!("bar {bar_no}: net_kg {why}"))?;
    Ok(SeedBar {
        bar_no: bar_no.to_string(),
        net_kg: net_kg.to_string(),
    })
}

/// Splits a plain non-negative decimal (`"30.0351"`, `"0.05"`) into its
/// integer and fraction digits; anything else (sign, exponent, spaces,
/// empty parts) is `None`.
fn decimal_parts(s: &str) -> Option<(&str, &str)> {
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i, f),
        None => (s, ""),
    };
    let digits = |x: &str| x.chars().all(|c| c.is_ascii_digit());
    if int.is_empty() || !digits(int) || !digits(frac) || (s.contains('.') && frac.is_empty()) {
        return None;
    }
    Some((int, frac))
}

/// `"30.0351"` kg -> 300351 (1e-4 kg, the API weight unit). More than
/// four decimals, or anything that is not a plain decimal, is an error.
pub fn kg_to_e4(s: &str) -> Result<i64, String> {
    let (int, frac) = decimal_parts(s).ok_or_else(|| format!("{s:?} is not a decimal string"))?;
    if frac.len() > 4 {
        return Err(format!("{s:?} has more than 4 decimals"));
    }
    let padded = format!("{int}{frac:0<4}");
    let v: i64 = padded
        .parse()
        .map_err(|e| format!("{s:?} is out of range: {e}"))?;
    if v <= 0 {
        return Err(format!("{s:?} is not positive"));
    }
    Ok(v)
}

/// A TDS rate `"<decimal>%"` in basis points (`"0.05%"` -> 5; 1 bp =
/// 0.01%). A missing `%`, a non-decimal, or a rate finer than 1 bp is an
/// error.
pub fn tds_rate_bp(s: &str) -> Result<i64, String> {
    let pct = s
        .strip_suffix('%')
        .ok_or_else(|| format!("{s:?} is not a \"<decimal>%\" rate"))?;
    let (int, frac) =
        decimal_parts(pct).ok_or_else(|| format!("{s:?} is not a \"<decimal>%\" rate"))?;
    let frac = frac.trim_end_matches('0');
    if frac.len() > 2 {
        return Err(format!("{s:?} is finer than 1 basis point"));
    }
    let bp: i64 = format!("{int}{frac:0<2}")
        .parse()
        .map_err(|e| format!("{s:?} is out of range: {e}"))?;
    if bp > 10_000 {
        return Err(format!("{s:?} is above 100%"));
    }
    Ok(bp)
}

/// `payload.timestamp` of a GOWA webhook object.
pub fn msg_timestamp(m: &Value) -> Option<&str> {
    m.get("payload")
        .and_then(|p| p.get("timestamp"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// `payload.from` of a GOWA webhook object (the sender).
pub fn sender_jid(m: &Value) -> Option<&str> {
    m.get("payload")
        .and_then(|p| p.get("from"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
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
