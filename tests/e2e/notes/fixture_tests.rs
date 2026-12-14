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
