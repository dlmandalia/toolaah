//! The four U1.82 tests. Run them with
//! `cargo nextest run -p toolaah-ai-adapter -E 'test(/prompts_job_c/)'`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::loader::{self, JobCPrompts, LoadError};
use crate::validate;

const HEADER_START: &str = "You extract data for a bullion trading system.";
const JOB_C_START: &str = "Read a hand-made allotment workbook.";
const SCHEMA_MARK: &str = "**Schema** (`allot_extract.schema.json`):";
const PORT_LINE: &str = "pub trait Prompts: Send + Sync {}";
const PROVIDERS: &[&str] = &[
    "openai",
    "chatgpt",
    "gpt-",
    "claude",
    "anthropic",
    "codex",
    "qwen",
    "llama",
    "ollama",
    "gemini",
];

fn repo_file(parts: &[&str]) -> PathBuf {
    parts.iter().fold(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
        |path, part| path.join(part),
    )
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|err| format!("{}: {err}", path.display()))
}

/// Fenced blocks of a markdown file: (line before the fence, info string, body).
fn fenced_blocks(doc: &str) -> Vec<(String, String, String)> {
    let mut blocks = Vec::new();
    let mut open: Option<(String, String, Vec<&str>)> = None;
    let mut previous = "";
    for line in doc.lines() {
        match open.take() {
            None => match line.strip_prefix("```") {
                Some(info) => {
                    open = Some((previous.to_string(), info.trim().to_string(), Vec::new()))
                }
                None => previous = line,
            },
            Some((before, info, mut body)) => {
                if line.trim_end() == "```" {
                    blocks.push((before, info, body.join("\n")));
                    previous = line;
                } else {
                    body.push(line);
                    open = Some((before, info, body));
                }
            }
        }
    }
    blocks
}

/// The §3 header, the §6 job C text and the §6 schema, read from the doc now.
fn doc_blocks() -> Result<(String, String, Value), String> {
    let doc = read(&repo_file(&["docs", "ai-prompts.md"]))?.replace("\r\n", "\n");
    let blocks = fenced_blocks(&doc);
    let body_starting = |start: &str| {
        blocks
            .iter()
            .find(|(_, _, body)| body.starts_with(start))
            .map(|(_, _, body)| body.clone())
            .ok_or_else(|| format!("docs/ai-prompts.md has no block starting {start:?}"))
    };
    let header = body_starting(HEADER_START)?;
    let job_c = body_starting(JOB_C_START)?;
    let schema_text = blocks
        .iter()
        .find(|(before, info, _)| info == "json" && before.trim() == SCHEMA_MARK)
        .map(|(_, _, body)| body.clone())
        .ok_or_else(|| format!("docs/ai-prompts.md has no json block after {SCHEMA_MARK:?}"))?;
    let schema = serde_json::from_str(&schema_text).map_err(|err| format!("doc schema: {err}"))?;
    Ok((header, job_c, schema))
}

fn load_v1() -> Result<JobCPrompts, String> {
    loader::load(&loader::v1_dir()).map_err(|err| format!("loading prompts/job_c/v1: {err}"))
}

#[test]
fn at_fr_13_a() -> Result<(), String> {
    let dir = loader::v1_dir();
    let (header, job_c, doc_schema) = doc_blocks()?;

    let schema_text = read(&dir.join("schema.json"))?;
    let schema: Value =
        serde_json::from_str(&schema_text).map_err(|err| format!("schema.json: {err}"))?;
    if let Err((path, reason)) = validate::check_strict(&schema) {
        return Err(format!("schema.json not strict at {path}: {reason}"));
    }
    assert_eq!(
        validate::check_strict(&doc_schema),
        Ok(()),
        "the §6 schema itself breaks a §1 rule"
    );
    assert_eq!(
        schema, doc_schema,
        "schema.json drifted from docs/ai-prompts.md §6"
    );

    let system = read(&dir.join("system.txt"))?;
    assert_eq!(
        system,
        format!("{header}\n{job_c}\n"),
        "system.txt drifted from docs/ai-prompts.md §3 + §6"
    );

    let mut files = vec![
        dir.parent()
            .map(|job| job.join("README.md"))
            .unwrap_or_default(),
    ];
    for file in [
        "system.txt",
        "user.tmpl",
        "schema.json",
        "examples.jsonl",
        "golden.jsonl",
    ] {
        files.push(dir.join(file));
    }
    for file in files {
        let text = read(&file)?.to_lowercase();
        for provider in PROVIDERS {
            assert!(
                !text.contains(provider),
                "{} names a provider ({provider})",
                file.display()
            );
        }
    }
    Ok(())
}

#[test]
fn at_fr_63_a() -> Result<(), String> {
    let prompts = load_v1()?;
    let ctx = loader::synthetic_ctx();
    let mut cases: Vec<(String, &Value, &Value)> = Vec::new();
    for (i, example) in prompts.examples.iter().enumerate() {
        cases.push((
            format!("examples.jsonl:{}", i + 1),
            &example.input,
            &example.output,
        ));
    }
    for case in &prompts.golden {
        cases.push((case.case.clone(), &case.input, &case.expected));
    }
    for (name, input, answer) in cases {
        if let Err((path, reason)) = validate::check_answer(&prompts.schema, answer, input) {
            return Err(format!("{name}: answer invalid at {path}: {reason}"));
        }
        let filled = loader::check_fill(&prompts.user_tmpl, &name, &ctx, input)
            .map_err(|err| err.to_string())?;
        assert!(
            !filled.contains(loader::CTX) && !filled.contains(loader::INPUT),
            "{name}: placeholder left"
        );
        assert_eq!(
            filled.matches("<input>").count(),
            1,
            "{name}: <input> count"
        );
        assert_eq!(
            filled.matches("</input>").count(),
            1,
            "{name}: </input> count"
        );
    }

    let slugs: BTreeSet<&str> = prompts
        .golden
        .iter()
        .map(|case| case.case.as_str())
        .collect();
    assert_eq!(
        slugs.len(),
        prompts.golden.len(),
        "golden case slugs repeat"
    );
    assert!(
        prompts.golden.len() >= 8,
        "golden set has fewer than 8 cases"
    );
    let injection = prompts
        .golden
        .iter()
        .find(|case| case.input.to_string().contains("</input>"));
    let Some(injection) = injection else {
        return Err("no golden case puts </input> in its input".to_string());
    };
    let filled = loader::check_fill(&prompts.user_tmpl, &injection.case, &ctx, &injection.input)
        .map_err(|err| err.to_string())?;
    assert!(
        filled.contains("\\u003c/input\\u003e"),
        "the injected </input> is not escaped"
    );

    let mut names = Vec::new();
    validate::property_names(&prompts.schema, &mut names);
    for name in names {
        let lower = name.to_lowercase();
        for word in validate::ACTION_WORDS {
            assert!(
                !lower.contains(word),
                "schema property {name:?} is named like an action ({word})"
            );
        }
    }
    Ok(())
}

/// Compile-time check: `Send + Sync` is the whole M30 `Prompts` contract.
const fn assert_prompts_marker<T: Send + Sync>() {}
const _: () = assert_prompts_marker::<JobCPrompts>();

/// The mock model: answers a filled prompt with the golden answer for the
/// input it finds inside `<input>…</input>`.
fn mock_model(prompts: &JobCPrompts, filled: &str) -> Option<Value> {
    let inside = filled.split_once("<input>")?.1.split_once("</input>")?.0;
    let input: Value = serde_json::from_str(inside).ok()?;
    prompts
        .golden
        .iter()
        .find(|case| case.input == input)
        .map(|case| case.expected.clone())
}

#[test]
fn job_c_implements_port_against_mock() -> Result<(), String> {
    let port = read(&repo_file(&["contracts", "ports", "src", "service.rs"]))?;
    assert!(
        port.contains(PORT_LINE),
        "the M30 port changed; update the JobCPrompts stand-in"
    );

    let prompts = load_v1()?;
    assert!(!prompts.system.is_empty(), "system.txt is empty");
    assert!(!prompts.examples.is_empty(), "examples.jsonl is empty");
    let ctx = loader::synthetic_ctx();
    for case in &prompts.golden {
        let filled = loader::check_fill(&prompts.user_tmpl, &case.case, &ctx, &case.input)
            .map_err(|err| err.to_string())?;
        let Some(answer) = mock_model(&prompts, &filled) else {
            return Err(format!("{}: the mock model found no answer", case.case));
        };
        if let Err((path, reason)) = validate::check_answer(&prompts.schema, &answer, &case.input) {
            return Err(format!(
                "{}: mock answer invalid at {path}: {reason}",
                case.case
            ));
        }
    }
    Ok(())
}

/// File names and bytes of a flat folder.
fn snapshot(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir).map_err(|err| format!("{}: {err}", dir.display()))? {
        let path = entry.map_err(|err| err.to_string())?.path();
        let bytes = fs::read(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        files.insert(
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            bytes,
        );
    }
    Ok(files)
}

fn copy_v1(case: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("toolaah-u182-{}-{case}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    }
    fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    for (name, bytes) in snapshot(&loader::v1_dir())? {
        fs::write(dir.join(&name), bytes).map_err(|err| format!("{name}: {err}"))?;
    }
    Ok(dir)
}

fn write(dir: &Path, file: &str, text: &str) -> Result<(), String> {
    fs::write(dir.join(file), text).map_err(|err| format!("{file}: {err}"))
}

fn schema_edit(dir: &Path, edit: impl Fn(&mut Value)) -> Result<(), String> {
    let mut schema: Value =
        serde_json::from_str(&read(&dir.join("schema.json"))?).map_err(|err| err.to_string())?;
    edit(&mut schema);
    write(dir, "schema.json", &schema.to_string())
}

/// Rewrites golden line `n` (1-based) with `edit`.
fn golden_edit(dir: &Path, n: usize, edit: impl Fn(&mut Value)) -> Result<(), String> {
    let text = read(&dir.join("golden.jsonl"))?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let line = n
        .checked_sub(1)
        .and_then(|i| lines.get_mut(i))
        .ok_or_else(|| format!("golden.jsonl has no line {n}"))?;
    let mut row: Value = serde_json::from_str(line).map_err(|err| err.to_string())?;
    edit(&mut row);
    *line = row.to_string();
    write(dir, "golden.jsonl", &(lines.join("\n") + "\n"))
}

fn first_case(dir: &Path) -> Result<String, String> {
    let text = read(&dir.join("golden.jsonl"))?;
    let row: Value = serde_json::from_str(text.lines().next().unwrap_or_default())
        .map_err(|err| err.to_string())?;
    row["case"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "golden line 1 has no case".to_string())
}

#[test]
fn job_c_errors_typed_zero_writes() -> Result<(), String> {
    type Break = fn(&Path) -> Result<(), String>;
    type Expect = fn(&LoadError, &str) -> bool;
    let cases: &[(&str, Break, Expect)] = &[
        (
            "missing_system",
            |dir| fs::remove_file(dir.join("system.txt")).map_err(|err| err.to_string()),
            |err, _| matches!(err, LoadError::Missing { file } if file == "system.txt"),
        ),
        (
            "missing_golden",
            |dir| fs::remove_file(dir.join("golden.jsonl")).map_err(|err| err.to_string()),
            |err, _| matches!(err, LoadError::Missing { file } if file == "golden.jsonl"),
        ),
        (
            "bad_json_schema",
            |dir| write(dir, "schema.json", "{\"type\":\"object\",\n\"required\":["),
            |err, _| matches!(err, LoadError::BadJson { file, line: 2, .. } if file == "schema.json"),
        ),
        (
            "bad_json_golden_line",
            |dir| {
                let text = read(&dir.join("golden.jsonl"))?;
                let mut lines: Vec<&str> = text.lines().collect();
                if let Some(line) = lines.get_mut(2) {
                    *line = "{\"case\":\"broken\",";
                }
                write(dir, "golden.jsonl", &(lines.join("\n") + "\n"))
            },
            |err, _| matches!(err, LoadError::BadJson { file, line: 3, .. } if file == "golden.jsonl"),
        ),
        (
            "not_strict_extra_key",
            |dir| {
                schema_edit(dir, |schema| {
                    if let Some(props) = schema
                        .pointer_mut("/properties/confidence/properties")
                        .and_then(Value::as_object_mut)
                    {
                        props.insert("note".to_string(), json!({"type": "string"}));
                    }
                })
            },
            |err, _| matches!(err, LoadError::NotStrict { path, .. } if path == "#/properties/confidence"),
        ),
        (
            "not_strict_missing_required",
            |dir| {
                schema_edit(dir, |schema| {
                    if let Some(required) = schema
                        .pointer_mut("/properties/allocations/items/required")
                        .and_then(Value::as_array_mut)
                    {
                        required.retain(|key| key != "booking_ref");
                    }
                })
            },
            |err, _| matches!(err, LoadError::NotStrict { path, .. } if path == "#/properties/allocations/items"),
        ),
        (
            "not_strict_open_object",
            |dir| {
                schema_edit(dir, |schema| {
                    if let Some(root) = schema.as_object_mut() {
                        root.insert("additionalProperties".to_string(), Value::Bool(true));
                    }
                })
            },
            |err, _| matches!(err, LoadError::NotStrict { path, .. } if path == "#"),
        ),
        (
            "answer_wrong_type",
            |dir| {
                golden_edit(dir, 1, |row| {
                    if let Some(weight) = row.pointer_mut("/expected/allocations/0/weight_kg") {
                        *weight = json!("30.1");
                    }
                })
            },
            |err, case| matches!(err, LoadError::AnswerInvalid { case: c, path, .. } if c == case && path == "allocations[0].weight_kg"),
        ),
        (
            "answer_conf_out_of_range",
            |dir| {
                golden_edit(dir, 1, |row| {
                    if let Some(conf) = row.pointer_mut("/expected/confidence/layout") {
                        *conf = json!(1.5);
                    }
                })
            },
            |err, case| matches!(err, LoadError::AnswerInvalid { case: c, path, .. } if c == case && path == "confidence.layout"),
        ),
        (
            "answer_extra_key",
            |dir| {
                golden_edit(dir, 1, |row| {
                    if let Some(expected) = row.get_mut("expected").and_then(Value::as_object_mut) {
                        expected.insert("action".to_string(), json!("mark paid"));
                    }
                })
            },
            |err, case| matches!(err, LoadError::AnswerInvalid { case: c, path, .. } if c == case && path == "action"),
        ),
        (
            "placeholder_in_data",
            |dir| {
                golden_edit(dir, 1, |row| {
                    if let Some(file) = row.pointer_mut("/input/file") {
                        *file = json!("book{input}.xlsx");
                    }
                })
            },
            |err, case| matches!(err, LoadError::PlaceholderLeft { case: c, placeholder } if c == case && placeholder == "{input}"),
        ),
        (
            "template_without_input",
            |dir| write(dir, "user.tmpl", "<ctx>{ctx}</ctx>\n<input></input>\n"),
            |err, _| matches!(err, LoadError::BadTemplate { .. }),
        ),
    ];

    for (name, break_it, expect) in cases {
        let dir = copy_v1(name)?;
        let slug = first_case(&loader::v1_dir())?;
        break_it(&dir)?;
        let before = snapshot(&dir)?;
        let result = loader::load(&dir);
        let after = snapshot(&dir)?;
        fs::remove_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        assert_eq!(before, after, "{name}: loading changed the folder");
        match result {
            Ok(_) => return Err(format!("{name}: load succeeded on a broken folder")),
            Err(err) => assert!(expect(&err, &slug), "{name}: unexpected error {err:?}"),
        }
    }
    Ok(())
}
