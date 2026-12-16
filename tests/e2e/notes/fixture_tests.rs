//! CR-151 (D-631) fixture tests: the trade-create body, the `allotted_bars`
//! read, the party body and the suite's seed step. No stack needed; they run
//! on every `cargo test`.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::api::{self, Booking, TradeView};
use super::fixture::{self, KG_E4};
use super::json::{self, Value};

fn view(raw: &str) -> TradeView {
    TradeView {
        reference: "T-1".into(),
        version: 1,
        qty_e4: 30 * KG_E4,
        reallot_state: "DONE".into(),
        raw: json::parse(raw).unwrap(),
    }
}

const BAR: &str = r#"{"bar_id":11,"bar_no":"B-11","weight":{"value":"300000","unit_code":"kg"}}"#;
const BAR2: &str = r#"{"bar_id":12,"bar_no":"B-12","weight":{"value":"299990","unit_code":"kg"}}"#;

#[test]
fn bar_count_reads_allotted_bars() {
    let t = view(&format!(r#"{{"id":5,"allotted_bars":[{BAR},{BAR2}]}}"#));
    assert_eq!(t.bar_count().unwrap(), 2);
}

#[test]
fn bar_count_empty_allotted_bars_is_zero() {
    let t = view(r#"{"id":5,"allotted_bars":[]}"#);
    assert_eq!(t.bar_count().unwrap(), 0);
}

#[test]
fn bar_count_ignores_a_bars_key_and_names_allotted_bars() {
    // Only the old `bars` key: an error, never a count of `bars`.
    let t = view(&format!(r#"{{"id":5,"bars":[{BAR},{BAR2}]}}"#));
    let err = t.bar_count().unwrap_err();
    assert!(err.0.contains("allotted_bars"), "{err}");
    // Both keys: `allotted_bars` wins.
    let t = view(&format!(r#"{{"id":5,"bars":[{BAR},{BAR2}],"allotted_bars":[{BAR}]}}"#));
    assert_eq!(t.bar_count().unwrap(), 1);
}

#[test]
fn bar_count_missing_or_non_array_is_an_error() {
    for raw in [
        r#"{"id":5}"#,
        r#"{"id":5,"allotted_bars":null}"#,
        r#"{"id":5,"allotted_bars":{"bar_id":11}}"#,
        r#"{"id":5,"allotted_bars":"2"}"#,
        r#"{"id":5,"allotted_bars":2}"#,
    ] {
        let err = view(raw).bar_count().unwrap_err();
        assert!(err.0.contains("allotted_bars"), "{raw}: {err}");
    }
}

#[test]
fn peti_count_still_reads_peti_count() {
    assert_eq!(view(r#"{"peti_count":32}"#).peti_count().unwrap(), 32);
    assert!(view(r#"{"allotted_bars":[]}"#).peti_count().is_err());
}

fn booking() -> Booking<'static> {
    Booking {
        side: "sell",
        party: 42,
        qty_e4: 35 * KG_E4,
        mcx_paise: fixture::GC16_SELL_MCX_PAISE,
        premium_paise: fixture::GC16_SELL_PREM_PAISE,
        promised_date: fixture::DATE_30_11,
    }
}

#[test]
fn trade_body_sends_trade_type_normal() {
    let body = api::trade_body(&booking());
    assert!(body.contains(r#""trade_type":"NORMAL""#), "{body}");
    let v = json::parse(&body).unwrap();
    assert_eq!(v.get("trade_type").and_then(Value::as_str), Some("NORMAL"));
}

#[test]
fn trade_body_keeps_the_other_fields() {
    let body = api::trade_body(&booking());
    let v = json::parse(&body).unwrap();
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    assert_eq!(s("side").as_deref(), Some("sell"));
    assert_eq!(s("pricing_type").as_deref(), Some("FIXED_MCX"));
    assert_eq!(v.get("counterparty_id").and_then(Value::as_i64), Some(42));
    assert_eq!(
        v.get("commodity_id").and_then(Value::as_i64),
        Some(fixture::SILVER_ID)
    );
    let qty = v.get("qty").unwrap();
    assert_eq!(qty.get("value").and_then(Value::as_i64), Some(350_000));
    assert_eq!(qty.get("unit_code").and_then(Value::as_str), Some("kg"));
    assert_eq!(
        v.get("mcx_paise").and_then(Value::as_i64),
        Some(fixture::GC16_SELL_MCX_PAISE)
    );
    assert_eq!(
        v.get("premium_paise").and_then(Value::as_i64),
        Some(fixture::GC16_SELL_PREM_PAISE)
    );
    assert_eq!(s("promised_date").as_deref(), Some("2026-11-30"));
}

#[test]
fn party_body_uses_the_seeded_legal_entity_id() {
    let body = api::party_body("U322X", "U322 NOTES X", "client", 7);
    let v = json::parse(&body).unwrap();
    assert_eq!(v.get("legal_entity_id").and_then(Value::as_i64), Some(7));
    assert_eq!(v.get("code").and_then(Value::as_str), Some("U322X"));
    let Some(Value::Array(roles)) = v.get("roles") else {
        panic!("{body}")
    };
    assert_eq!(roles, &vec![Value::String("client".into())]);
}

/// The text of each `insert into <table>` statement in the seed, lower-case
/// and with comments dropped.
fn inserts(table: &str) -> Vec<String> {
    let sql: String = api::SEED_SQL
        .lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
        .to_ascii_lowercase();
    sql.split(';')
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| s.starts_with(&format!("insert into {table}")))
        .collect()
}

/// The column list of `insert into t (a, b) ...`.
fn columns(stmt: &str) -> Vec<String> {
    let open = stmt.find('(').unwrap();
    let close = stmt[open..].find(')').unwrap() + open;
    stmt[open + 1..close]
        .split(',')
        .map(|c| c.trim().to_string())
        .collect()
}

#[test]
fn seed_sql_inserts_one_guarded_legal_entity_without_id() {
    let rows = inserts("legal_entity");
    assert_eq!(rows.len(), 1, "{}", api::SEED_SQL);
    let stmt = &rows[0];
    let cols = columns(stmt);
    assert!(!cols.iter().any(|c| c == "id"), "{stmt}");
    assert!(cols.iter().any(|c| c == "name"), "{stmt}");
    assert!(cols.iter().any(|c| c == "gstin"), "{stmt}");
    assert!(stmt.contains("where not exists"), "{stmt}");
    // The guard is on the fixed name the suite reads the id back by.
    let name = fixture::LEGAL_ENTITY_NAME.to_ascii_lowercase();
    assert!(
        stmt.matches(&format!("'{name}'")).count() >= 2,
        "insert and guard both use {name}: {stmt}"
    );
}

#[test]
fn seed_sql_inserts_one_issuer_only_when_none_exists() {
    let rows = inserts("issuer");
    assert_eq!(rows.len(), 1, "{}", api::SEED_SQL);
    let stmt = &rows[0];
    let cols = columns(stmt);
    assert!(!cols.iter().any(|c| c == "id"), "{stmt}");
    for c in ["legal_co", "gstin", "fy_series"] {
        assert!(cols.iter().any(|x| x == c), "{c}: {stmt}");
    }
    assert!(
        stmt.contains("where not exists (select 1 from issuer)"),
        "{stmt}"
    );
}

#[test]
fn seed_sql_writes_nothing_else() {
    let sql = api::SEED_SQL.to_ascii_lowercase();
    let writes = ["insert", "update ", "delete ", "truncate", "drop ", "alter "];
    let n: usize = writes.iter().map(|w| sql.matches(w).count()).sum();
    assert_eq!(n, 2, "only the two inserts: {}", api::SEED_SQL);
}

#[test]
fn seed_cmd_runs_psql_on_the_primary_and_stops_on_error() {
    let cmd = api::seed_cmd();
    let argv = cmd.argv();
    let joined = argv.join(" ");
    assert!(joined.contains("compose -f compose.test.yml exec -T toolaah-postgres psql"), "{joined}");
    assert!(joined.contains("ON_ERROR_STOP=1"), "{joined}");
    assert!(argv.contains(&api::SEED_SQL), "{joined}");
}

#[test]
fn seeded_id_parses_exactly_one_row() {
    assert_eq!(api::seeded_id("7\n").unwrap(), 7);
    assert_eq!(api::seeded_id("  1  ").unwrap(), 1);
    for bad in ["", "\n", "1\n2\n", "x", "-", "0"] {
        let err = api::seeded_id(bad).unwrap_err();
        assert!(err.0.contains(fixture::LEGAL_ENTITY_NAME), "{bad:?}: {err}");
    }
}

#[test]
fn notes_sources_have_no_lower_case_trade_type() {
    let banned = format!("\"{}{}\"", "stand", "ard");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("notes");
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(&banned), "{} still sends {banned}", path.display());
        seen += 1;
    }
    assert!(seen >= 9, "read {seen} files in {}", dir.display());
}

// ---------------------------------------------------------------------------
// CR-167 (D-647): the Delivery-post race (drain before reset) and the
// `default_issuer` seed step with its restart. No stack needed.
// ---------------------------------------------------------------------------

use super::api::{QUIET_POLLS, POLL_ATTEMPTS, Send};
use crate::booking_post::ops;

/// The `default_issuer` statement, lower-case, comments dropped, one line.
fn issuer_sql() -> String {
    api::DEFAULT_ISSUER_SQL
        .lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn default_issuer_sql_inserts_one_guarded_setting_without_id() {
    let sql = issuer_sql();
    assert_eq!(sql.matches("insert into").count(), 1, "{sql}");
    assert_eq!(sql.matches("insert into setting").count(), 1, "{sql}");
    let stmt = &sql[sql.find("insert into setting").unwrap()..];
    let cols = columns(stmt);
    assert!(!cols.iter().any(|c| c == "id"), "{stmt}");
    for c in ["key", "ver", "value", "set_by"] {
        assert!(cols.iter().any(|x| x == c), "{c}: {stmt}");
    }
    assert!(stmt.contains("'default_issuer'"), "{stmt}");
    assert!(stmt.contains("'system'"), "{stmt}");
    assert!(
        stmt.contains("where not exists (select 1 from setting where key = 'default_issuer')"),
        "{stmt}"
    );
    // One statement only: nothing after its terminating `;`.
    let body = sql.trim().trim_end_matches(';');
    assert!(!body.contains(';'), "one statement: {sql}");
}

#[test]
fn default_issuer_sql_takes_the_lowest_issuer_id_as_a_json_string() {
    let sql = issuer_sql();
    assert!(sql.contains("min(id)"), "{sql}");
    assert!(sql.contains("from issuer"), "{sql}");
    assert!(sql.contains("to_jsonb("), "value as jsonb: {sql}");
    assert!(sql.contains("::text"), "a JSON string of digits: {sql}");
    // AC4: no hard-coded issuer id as the value.
    let raw = api::DEFAULT_ISSUER_SQL;
    assert!(!raw.contains("'\"1\"'"), "{raw}");
    assert!(!raw.contains(", 1, '"), "{raw}");
    assert!(!sql.contains("values"), "select from issuer, not a literal row: {sql}");
    // No issuer -> no row: `min(id)` over no rows is null, so the select
    // must group / filter it away rather than insert a null value.
    assert!(
        sql.contains("having") || sql.contains("min(id) is not null"),
        "no row when there is no issuer: {sql}"
    );
}

#[test]
fn default_issuer_sql_reports_and_writes_nothing_else() {
    let sql = issuer_sql();
    assert!(sql.contains(" returning "), "{sql}");
    for w in ["update ", "delete ", "truncate", "drop ", "alter ", "on conflict"] {
        assert!(!sql.contains(w), "{w}: {sql}");
    }
    // The CR-151 seed sets no setting in code (its header may point here).
    assert!(inserts("setting").is_empty(), "{}", api::SEED_SQL);
    let code: String = api::SEED_SQL
        .lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect();
    assert!(!code.to_ascii_lowercase().contains("default_issuer"), "{code}");
}

#[test]
fn default_issuer_cmd_runs_psql_on_the_primary_and_stops_on_error() {
    let cmd = api::default_issuer_cmd();
    let argv = cmd.argv();
    let joined = argv.join(" ");
    assert!(joined.contains("compose -f compose.test.yml exec -T toolaah-postgres psql"), "{joined}");
    assert!(joined.contains("ON_ERROR_STOP=1"), "{joined}");
    assert!(argv.contains(&api::DEFAULT_ISSUER_SQL), "{joined}");
    assert!(!argv.contains(&api::SEED_SQL), "its own psql call: {joined}");
}

#[test]
fn issuer_added_reads_the_returning_output() {
    assert!(!api::issuer_added("").unwrap());
    assert!(!api::issuer_added("\n").unwrap());
    assert!(!api::issuer_added("  \n \n").unwrap());
    assert!(api::issuer_added("1\n").unwrap());
    assert!(api::issuer_added(" 3 ").unwrap());
    for bad in ["1\n1\n", "1\n2\n", "x", "\"1\"", "0", "-1", "1.5", "t"] {
        let err = api::issuer_added(bad).unwrap_err();
        assert!(err.0.contains("default_issuer"), "{bad:?}: {err}");
    }
}

#[test]
fn restart_cmds_restart_core_bridge_adapter_in_order() {
    assert_eq!(
        api::RESTART_SERVICES,
        ["toolaah-core", "toolaah-wa-bridge", "toolaah-ai-adapter"]
    );
    for svc in api::RESTART_SERVICES {
        let [restart, up] = api::restart_cmds(svc);
        assert_eq!(
            restart.argv(),
            ["docker", "compose", "-f", "compose.test.yml", "restart", svc]
        );
        assert_eq!(
            up.argv(),
            ["docker", "compose", "-f", "compose.test.yml", "up", "-d", "--wait", "--no-deps", svc]
        );
        assert_eq!(restart, ops::compose_cmd(&["restart", svc]));
    }
}

/// What a fake seed run saw: each command (by role) and each health wait.
fn fake_seed(issuer_out: &str, fail_on: Option<&str>) -> (Result<i64, api::E2eError>, Vec<String>) {
    let seed = api::seed_cmd();
    let issuer = api::default_issuer_cmd();
    let id = api::seeded_id_cmd();
    let log_ref = std::cell::RefCell::new(Vec::<String>::new());
    let res = api::seed_steps(
        |cmd: &ops::Cmd| {
            let role = if *cmd == seed {
                "seed".to_string()
            } else if *cmd == issuer {
                "issuer".to_string()
            } else if *cmd == id {
                "id".to_string()
            } else {
                // restart / up: the compose tail after `-f compose.test.yml`.
                cmd.argv()[4..].join(" ")
            };
            log_ref.borrow_mut().push(role.clone());
            if fail_on == Some(role.as_str()) {
                return Err(api::E2eError(format!("boom on {role}")));
            }
            Ok(match role.as_str() {
                "issuer" => issuer_out.to_string(),
                "id" => "7\n".to_string(),
                _ => String::new(),
            })
        },
        |svc: &str| {
            let role = format!("wait {svc}");
            log_ref.borrow_mut().push(role.clone());
            if fail_on == Some(role.as_str()) {
                return Err(api::E2eError(format!("boom on {role}")));
            }
            Ok(())
        },
    );
    (res, log_ref.into_inner())
}

#[test]
fn seed_steps_restart_core_bridge_adapter_only_when_added() {
    let (res, log) = fake_seed("1\n", None);
    assert_eq!(res.unwrap(), 7);
    let mut want = vec!["seed".to_string(), "issuer".to_string()];
    for svc in ["toolaah-core", "toolaah-wa-bridge", "toolaah-ai-adapter"] {
        want.push(format!("restart {svc}"));
        want.push(format!("up -d --wait --no-deps {svc}"));
        want.push(format!("wait {svc}"));
    }
    want.push("id".to_string());
    assert_eq!(log, want);
}

#[test]
fn seed_steps_do_not_restart_when_the_setting_exists() {
    let (res, log) = fake_seed("", None);
    assert_eq!(res.unwrap(), 7);
    assert_eq!(log, ["seed", "issuer", "id"]);
}

#[test]
fn seed_steps_fail_with_the_seed_prefix_and_stop() {
    // A bad `returning` output: no restart, no read-back.
    let (res, log) = fake_seed("1\n2\n", None);
    let err = res.unwrap_err();
    assert!(err.0.starts_with("notes seed (CR-151/CR-167):"), "{err}");
    assert_eq!(log, ["seed", "issuer"]);

    // Each step's failure is an Err with the prefix, and nothing after it runs.
    for (step, ran) in [
        ("seed", 1),
        ("issuer", 2),
        ("restart toolaah-core", 3),
        ("up -d --wait --no-deps toolaah-wa-bridge", 7),
        ("wait toolaah-ai-adapter", 11),
        ("id", 12),
    ] {
        let (res, log) = fake_seed("1\n", Some(step));
        let err = res.unwrap_err();
        assert!(err.0.starts_with("notes seed (CR-151/CR-167):"), "{step}: {err}");
        assert!(err.0.contains(&format!("boom on {step}")), "{step}: {err}");
        assert_eq!(log.len(), ran, "{step}: {log:?}");
        assert_eq!(log.last().map(String::as_str), Some(step), "{step}: {log:?}");
    }
}

fn send(seq: i64) -> Send {
    Send {
        seq,
        kind: "message".into(),
        phone: "120363000000000001@g.us".into(),
        message: format!("post {seq}"),
        message_id: format!("m{seq}"),
    }
}

/// Runs the drain over `lists` (the last one repeats forever) and returns its
/// result, the polls it made and the pauses it took.
fn drain_over(lists: Vec<Vec<Send>>) -> (Result<(), api::E2eError>, usize, usize) {
    let polls = std::cell::Cell::new(0usize);
    let mut pauses = 0usize;
    let res = api::drain_until_quiet(
        || {
            let i = polls.get();
            polls.set(i + 1);
            Ok(lists[i.min(lists.len() - 1)].clone())
        },
        || pauses += 1,
    );
    (res, polls.get(), pauses)
}

#[test]
fn drain_is_quiet_after_quiet_polls_unchanged() {
    let q = QUIET_POLLS as usize;
    // Empty and unchanged: one poll to see it, QUIET_POLLS more to trust it.
    let (res, polls, pauses) = drain_over(vec![vec![]]);
    res.unwrap();
    assert_eq!(polls, q + 1);
    assert!(pauses >= q, "it pauses between polls: {pauses}");
    // A non-empty list that does not change is quiet too.
    let (res, polls, _) = drain_over(vec![vec![send(4), send(5)]]);
    res.unwrap();
    assert_eq!(polls, q + 1);
}

#[test]
fn drain_quiet_count_resets_when_the_count_changes() {
    let q = QUIET_POLLS as usize;
    // Unchanged for QUIET_POLLS - 1 polls, then one more send lands.
    let mut lists = vec![vec![send(1)]; q];
    lists.push(vec![send(1), send(2)]);
    let (res, polls, _) = drain_over(lists);
    res.unwrap();
    assert_eq!(polls, q + 1 + q, "the window starts again at the change");
}

#[test]
fn drain_quiet_count_resets_when_the_highest_seq_changes() {
    let q = QUIET_POLLS as usize;
    // Same count, a higher seq (a reset and a new send in between).
    let mut lists = vec![vec![send(1)]; q];
    lists.push(vec![send(2)]);
    let (res, polls, _) = drain_over(lists);
    res.unwrap();
    assert_eq!(polls, q + 1 + q);
}

#[test]
fn drain_errs_at_its_limit_when_sends_keep_changing() {
    let polls = std::cell::Cell::new(0i64);
    let res = api::drain_until_quiet(
        || {
            let n = polls.get() + 1;
            polls.set(n);
            Ok((1..=n).map(send).collect())
        },
        || {},
    );
    let err = res.unwrap_err();
    assert!(err.0.contains("drain"), "{err}");
    assert_eq!(polls.get(), i64::from(POLL_ATTEMPTS), "a fixed limit: {err}");
    let last = POLL_ATTEMPTS.to_string();
    assert!(err.0.contains(&last), "names the counts it saw: {err}");
}

#[test]
fn drain_passes_a_stub_error_through() {
    let polls = std::cell::Cell::new(0usize);
    let res = api::drain_until_quiet(
        || {
            polls.set(polls.get() + 1);
            if polls.get() == 3 {
                Err(api::E2eError("stub GET /test/sends: refused".into()))
            } else {
                Ok(vec![send(1)])
            }
        },
        || {},
    );
    let err = res.unwrap_err();
    assert!(err.0.contains("refused"), "{err}");
    assert_eq!(polls.get(), 3, "no poll after the error");
}

/// Source of one notes file, for checks on how the live code is wired.
fn source(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("notes").join(file);
    std::fs::read_to_string(&path).unwrap()
}

#[test]
fn ctx_start_drains_on_the_line_before_the_reset() {
    let src = source("api.rs");
    let start = src.find("pub fn start(").unwrap();
    let body = &src[start..];
    let lines: Vec<&str> = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let reset = lines.iter().position(|l| l.starts_with("stub.reset()")).unwrap();
    assert!(
        lines[reset - 1].starts_with("stub.drain()") || lines[reset - 1].contains("drain_until_quiet("),
        "line before the reset: {:?}",
        lines[reset - 1]
    );
}

#[test]
fn at_fr_126_d_waits_for_its_delivery_post() {
    let src = source("sc16.rs");
    let at = src.find("fn at_fr_126_d(").unwrap();
    let body = &src[at..];
    let body = &body[..body.find("\n}\n").unwrap()];
    let remainder = body.find("want 25 kg open").unwrap();
    let after = &body[remainder..];
    assert!(after.contains("eventually("), "{after}");
    assert!(after.contains("sends_to(&ctx.delivery)"), "{after}");
    assert!(after.contains(".reference"), "matches on the trade ref: {after}");
}
