//! U1.80 (M30): job A `wa_intent` prompt v1 files and synthetic golden set
//! (docs/ai-prompts.md §1-§4, §7.6, §8). Offline only: no provider is called.

mod support;

mod prompts_job_a {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use serde_json::Value;

    use crate::support::{
        PromptError, check_strict_rules, doc_blocks, load_golden, load_prompt_set, load_template,
        read_json, read_jsonl, read_text, snapshot,
    };

    const PROMPT_FILES: &[&str] = &["system.txt", "user.tmpl", "schema.json", "examples.jsonl"];
    const PROVIDER_WORDS: &[&str] = &[
        "openai",
        "gpt",
        "claude",
        "anthropic",
        "codex",
        "qwen",
        "llama",
        "ollama",
    ];
    const REAL_NAMES: &[&str] = &[
        "usha",
        "aarav",
        "chintamani",
        "jjpl",
        "parekh",
        "shyam",
        "rohit",
        "religo",
    ];
    const KINDS: &[&str] = &[
        "booking",
        "mcx_fix",
        "premium",
        "cancel",
        "delivery_done",
        "status_query",
        "allotment_request",
        "do_request",
        "other",
    ];
    const ACTION_FIELDS: &[&str] = &[
        "side",
        "party_raw",
        "party_match",
        "commodity",
        "qty",
        "unit",
        "peti",
        "premium",
        "mcx",
        "gst_incl_price",
        "price_type",
        "total_mode",
        "delivery_hint",
        "reply_to_msg_id",
    ];

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    fn prompt_dir() -> PathBuf {
        root().join("prompts").join("job_a").join("v1")
    }

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("job_a")
            .join("fixtures")
    }

    fn unsure(v: &Value) -> Vec<&str> {
        v.get("unsure_fields")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default()
    }

    fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
        v.get(key).and_then(Value::as_str)
    }

    #[test]
    fn at_fr_13_a_one_provider_neutral_prompt_set() -> Result<(), PromptError> {
        let dir = prompt_dir();
        for name in PROMPT_FILES.iter().chain(["golden.jsonl"].iter()) {
            assert!(dir.join(name).is_file(), "missing prompts/job_a/v1/{name}");
        }

        for name in PROMPT_FILES {
            let text = read_text(&dir.join(name))?.to_lowercase();
            for word in PROVIDER_WORDS {
                assert!(!text.contains(word), "{name} names provider {word:?}");
            }
        }

        let schema_path = dir.join("schema.json");
        let schema = read_json(&schema_path)?;
        check_strict_rules(&schema, &schema_path)?;

        let doc = read_text(&root().join("docs").join("ai-prompts.md"))?;
        let header = doc_blocks(&doc, "## 3.")?;
        let job = doc_blocks(&doc, "## 4.")?;
        let (Some(header), Some(job_system), Some(job_schema)) =
            (header.first(), job.first(), job.get(1))
        else {
            return Err(PromptError::DocBlock {
                section: "## 3./## 4.".to_string(),
            });
        };
        let system = read_text(&dir.join("system.txt"))?;
        assert_eq!(
            system,
            format!("{header}\n{job_system}"),
            "system.txt drifted from docs/ai-prompts.md §3+§4"
        );
        let doc_schema: Value =
            serde_json::from_str(job_schema).map_err(|_| PromptError::BadJson {
                path: root().join("docs").join("ai-prompts.md"),
                line: 0,
            })?;
        assert_eq!(
            schema, doc_schema,
            "schema.json drifted from docs/ai-prompts.md §4"
        );
        Ok(())
    }

    #[test]
    fn job_a_implements_port_against_mock() -> Result<(), PromptError> {
        let dir = prompt_dir();
        let set = load_prompt_set(&dir)?;
        assert!(
            set.system.contains("<input>"),
            "system.txt lacks the <input> data rule"
        );
        assert_eq!(set.examples.len(), 10, "one example per §4 few-shot row");
        assert!(
            set.golden.len() >= 15,
            "golden set has {} cases",
            set.golden.len()
        );

        let mut ids = BTreeSet::new();
        for case in &set.golden {
            assert!(
                ids.insert(case.id.as_str()),
                "duplicate golden id {}",
                case.id
            );
            for key in [
                "today",
                "tz",
                "group",
                "parties",
                "commodities",
                "open_trades",
            ] {
                assert!(case.ctx.get(key).is_some(), "{}: ctx lacks {key}", case.id);
            }
            let filled = set.template.fill(&case.ctx, &case.input)?;
            assert!(
                !filled.contains("{ctx}") && !filled.contains("{input}"),
                "{}: placeholder left",
                case.id
            );
            assert_eq!(filled.matches("<input>").count(), 1, "{}", case.id);
            assert_eq!(filled.matches("</input>").count(), 1, "{}", case.id);
            assert!(
                filled.contains(&format!("<input>{}</input>", case.input)),
                "{}: input not between tags",
                case.id
            );
        }

        let mut names: BTreeSet<&str> = BTreeSet::new();
        if let Some(props) = set.schema.get("properties").and_then(Value::as_object) {
            names.extend(props.keys().map(String::as_str));
            if let Some(conf) = props
                .get("confidence")
                .and_then(|c| c.get("properties"))
                .and_then(Value::as_object)
            {
                names.extend(conf.keys().map(String::as_str));
            }
        }
        let outputs = set
            .examples
            .iter()
            .map(|e| &e.output)
            .chain(set.golden.iter().map(|g| &g.expected));
        for out in outputs {
            for field in unsure(out) {
                assert!(
                    names.contains(field),
                    "unknown unsure_fields entry {field:?}"
                );
            }
        }

        for name in ["examples.jsonl", "golden.jsonl"] {
            let text = read_text(&dir.join(name))?.to_lowercase();
            for real in REAL_NAMES {
                assert!(!text.contains(real), "{name} contains real name {real:?}");
            }
        }

        let example_texts: BTreeSet<&str> = set
            .examples
            .iter()
            .filter_map(|e| str_at(&e.input, "text"))
            .collect();
        for case in &set.golden {
            let text = str_at(&case.input, "text").unwrap_or_default();
            assert!(
                !example_texts.contains(text),
                "{}: text repeats a few-shot example",
                case.id
            );
        }

        let exp: Vec<(&Value, &Value)> =
            set.golden.iter().map(|g| (&g.input, &g.expected)).collect();
        let any = |f: &dyn Fn(&Value, &Value) -> bool| exp.iter().any(|(i, e)| f(i, e));
        for kind in KINDS {
            assert!(
                any(&|_, e| str_at(e, "kind") == Some(kind)),
                "no golden with kind {kind}"
            );
        }
        assert!(any(&|_, e| str_at(e, "side") == Some("buy")), "no buy");
        assert!(
            any(&|_, e| e
                .get("fix_lines")
                .and_then(Value::as_array)
                .is_some_and(|a| a.len() >= 2)),
            "no part-fix"
        );
        assert!(
            any(&|_, e| str_at(e, "price_type") == Some("OUTRIGHT")
                && e.get("gst_incl_price").is_some_and(Value::is_number)),
            "no outright"
        );
        assert!(
            any(&|_, e| e.get("mcx") == Some(&Value::Null) && unsure(e).contains(&"mcx")),
            "no bare number"
        );
        assert!(
            any(&|_, e| str_at(e, "total_mode") == Some("total")),
            "no total_mode total"
        );
        assert!(
            any(&|_, e| str_at(e, "total_mode") == Some("more")),
            "no total_mode more"
        );
        assert!(
            any(&|_, e| str_at(e, "kind") == Some("other")
                && e.get("is_limit_order") == Some(&Value::Bool(true))),
            "no limit order"
        );
        assert!(
            any(&|_, e| str_at(e, "kind") == Some("booking")
                && str_at(e, "delivery_hint").is_some()),
            "no delivery hint booking"
        );
        assert!(
            any(&|i, e| {
                let msg_id = i
                    .get("reply_to")
                    .and_then(|r| r.get("msg_id"))
                    .and_then(Value::as_str);
                str_at(e, "kind") == Some("mcx_fix")
                    && msg_id.is_some()
                    && str_at(e, "reply_to_msg_id") == msg_id
            }),
            "no reply-to mcx fix"
        );
        assert!(
            any(&|_, e| {
                str_at(e, "kind") == Some("other")
                    && unsure(e).contains(&"kind")
                    && ACTION_FIELDS
                        .iter()
                        .all(|f| e.get(*f) == Some(&Value::Null))
                    && e.get("fix_lines")
                        .and_then(Value::as_array)
                        .is_some_and(Vec::is_empty)
                    && e.get("is_limit_order") == Some(&Value::Bool(false))
            }),
            "no injection case"
        );
        Ok(())
    }

    #[test]
    fn job_a_errors_typed_zero_writes() -> Result<(), PromptError> {
        let dir = prompt_dir();
        let fx = fixtures();
        let before = (
            snapshot(&root().join("prompts").join("job_a"))?,
            snapshot(&fx)?,
        );
        let schema = read_json(&dir.join("schema.json"))?;

        let missing = fx.join("no_such_golden.jsonl");
        assert_eq!(
            load_golden(&missing, &schema).err(),
            Some(PromptError::Missing {
                path: missing.clone()
            })
        );
        let no_dir = fx.join("no_such_version");
        assert_eq!(
            load_prompt_set(&no_dir).err(),
            Some(PromptError::Missing {
                path: no_dir.join("system.txt")
            })
        );

        let bad_line = fx.join("bad_line.jsonl");
        assert_eq!(
            read_jsonl(&bad_line).err(),
            Some(PromptError::BadJson {
                path: bad_line.clone(),
                line: 2
            })
        );
        assert_eq!(
            load_golden(&bad_line, &schema).err(),
            Some(PromptError::BadJson {
                path: bad_line,
                line: 2
            })
        );

        for (file, case, pointer) in [
            ("golden_extra_key.jsonl", "fx-extra-key", "/expected/note"),
            (
                "golden_missing_key.jsonl",
                "fx-missing-key",
                "/expected/mcx",
            ),
            ("golden_bad_enum.jsonl", "fx-bad-enum", "/expected/kind"),
        ] {
            let path = fx.join(file);
            assert_eq!(
                load_golden(&path, &schema).err(),
                Some(PromptError::SchemaViolation {
                    path,
                    case: case.to_string(),
                    pointer: pointer.to_string()
                })
            );
        }

        assert_eq!(
            load_template(&fx.join("unknown_placeholder.tmpl")).err(),
            Some(PromptError::Placeholder {
                name: "party".to_string()
            })
        );

        let after = (
            snapshot(&root().join("prompts").join("job_a"))?,
            snapshot(&fx)?,
        );
        assert_eq!(before, after, "an error path wrote files");
        Ok(())
    }
}
