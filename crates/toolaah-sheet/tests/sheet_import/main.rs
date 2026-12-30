#![cfg(feature = "postgres")]
//! CR-208 `sheet_import` against PostgreSQL 16 (`TOOLAAH_TEST_DB_URL`; `evidence/CR-208/run.sh`
//! starts a throwaway container). Each test gets its own schema with every `contracts/sql` file
//! applied (`0232_sheet_import.sql` included) and drops it at the end. With the variable unset every
//! test prints `SKIP pg: TOOLAAH_TEST_DB_URL unset` and returns, or panics under
//! `TOOLAAH_REQUIRE_PG=1`.
//!
//! The tests drive the library pipeline the binary runs (`load_inputs`, `run`, `Report::write`)
//! with the synthetic fixtures in `tests/fixtures/sheet_import/`, a `FakeClock` and the test URL.

mod harness;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use harness::{Snapshot, TestDb, test_db};
use serde_json::Value;
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_db::db::DbConfig;
use toolaah_ports::Clock;
use toolaah_sheet::sheet_import::{
    InputFiles, Mode, Report, RunResult, TX_DEADLINE, load_inputs, run,
};

/// pricing_type, mcx_paise, premium_paise, trade_type, price_state, source, src_msg_id, serial,
/// tax_profile tds_rate_bp, ref.
type PricedRow = (
    String,
    Option<i64>,
    Option<i64>,
    String,
    String,
    String,
    String,
    i32,
    String,
    String,
);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sheet_import")
        .join(name)
}

fn all_fixtures() -> InputFiles {
    InputFiles {
        parties: Some(fixture("parties.csv")),
        contacts: Some(fixture("contacts.csv")),
        vaults: Some(fixture("vaults.csv")),
        bookings: Some(fixture("bookings.csv")),
    }
}

/// A per-test temp dir for edited inputs and the reports.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cr208-pg-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// One run of the binary's pipeline; writes `<dir>/<tag>.md` and `.json` and returns the report
/// and the JSON.
async fn import(
    db: &TestDb,
    files: &InputFiles,
    mode: Mode,
    dir: &Path,
    tag: &str,
) -> (Report, Value) {
    let inputs = load_inputs(files).unwrap();
    let mut cfg = DbConfig::new(db.url.clone());
    cfg.standbys_needed = 0;
    cfg.tx_deadline = TX_DEADLINE;
    // 2026-04-01T00:00:00Z.
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(UtcTime::from_unix_micros(
        1_775_001_600_000_000,
    )));
    let report = run(cfg, clock, &inputs, mode).await.unwrap();
    let prefix = dir.join(tag);
    report.write(&prefix).unwrap();
    assert!(dir.join(format!("{tag}.md")).is_file());
    let json: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{tag}.json"))).unwrap())
            .unwrap();
    (report, json)
}

fn no_change(before: &Snapshot, after: &Snapshot) {
    assert_eq!(
        after, before,
        "a run that must not commit changed the tables"
    );
}

async fn scalar_text(db: &TestDb, sql: &'static str) -> Option<String> {
    sqlx::query_scalar(sql).fetch_one(&db.pool).await.unwrap()
}

#[tokio::test]
async fn dry_run_writes_zero_rows() {
    let Some(db) = test_db("dry").await else {
        return;
    };
    let dir = temp_dir("dry");
    let before = db.snapshot().await;

    let (report, json) = import(&db, &all_fixtures(), Mode::DryRun, &dir, "dry").await;

    assert_eq!(report.exit_code(), 0, "{:?}", report.rejected);
    assert_eq!(json["mode"], "dry_run");
    assert_eq!(json["committed"], false);
    assert_eq!(json["result"], "ok");
    // The import ran in the txn: the report counts what it would create.
    assert_eq!(report.parties.created, 3);
    assert_eq!(report.bookings.db, 3);
    no_change(&before, &db.snapshot().await);
    assert!(dir.join("dry.md").is_file() && dir.join("dry.json").is_file());

    // A single-file dry run is clean too.
    let only = InputFiles {
        vaults: Some(fixture("vaults.csv")),
        ..InputFiles::default()
    };
    let (report, _) = import(&db, &only, Mode::DryRun, &dir, "dry-vaults").await;
    assert_eq!(report.exit_code(), 0);
    no_change(&before, &db.snapshot().await);
    db.drop_schema().await;
}

#[tokio::test]
async fn apply_loads_parties_contacts_vaults_bookings() {
    let Some(db) = test_db("apply").await else {
        return;
    };
    let dir = temp_dir("apply");
    let before = db.snapshot().await;

    let (report, json) = import(&db, &all_fixtures(), Mode::Apply, &dir, "apply").await;

    assert_eq!(report.exit_code(), 0, "{:?}", report.rejected);
    assert_eq!(json["committed"], true);
    assert_eq!(json["result"], "ok");
    let after = db.snapshot().await;
    assert_eq!(
        after.delta(&before),
        vec![
            ("legal_entity", 2),
            ("party", 3),
            ("party_role", 3),
            ("party_alias", 3),
            ("party_contact", 3),
            ("party_send_switch", 0),
            ("vault", 2),
            ("template", 0),
            ("trade", 3),
            ("event", 3),
            // 2 legal entities, 3 parties, 3 contacts, 2 vaults, 3 bookings, 2 notes.
            ("sheet_import_row", 15),
            ("sheet_old_excess_note", 2),
        ]
    );
    assert_eq!(after.last_seq - before.last_seq, 3);

    // The priced trade (ADR-052 ruling 1).
    let priced: PricedRow = sqlx::query_as(
        "SELECT t.pricing_type, t.mcx_paise, t.premium_paise, t.trade_type, t.price_state, \
             t.source, t.src_msg_id, t.serial, t.tax_profile ->> 'tds_rate_bp', t.ref \
             FROM trade t WHERE t.src_msg_id = 'import:T!2'",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(priced.0, "FIXED_MCX");
    assert_eq!(priced.1, Some(7_150_050));
    assert_eq!(priced.2, Some(0));
    assert_eq!(
        (priced.3.as_str(), priced.4.as_str()),
        ("NORMAL", "OPEN_PRICED")
    );
    assert_eq!(priced.5, "ui");
    assert_eq!(priced.6, "import:T!2");
    assert_eq!(priced.7, 1);
    assert_eq!(priced.8, "10");
    assert!(priced.9.starts_with("T-"), "{}", priced.9);
    let (qty, side, day, party_code): (i64, String, String, String) = sqlx::query_as(
        "SELECT t.qty, t.side, t.trade_day::text, p.code FROM trade t \
         JOIN party p ON p.id = t.counterparty_id WHERE t.src_msg_id = 'import:T!2'",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        (qty, side.as_str(), day.as_str()),
        (101_234, "buy", "2026-04-01")
    );
    assert_eq!(party_code, "EXA");

    // The blank-rate trade (FR-7) and its party's TDS rate.
    let blank: (String, String, Option<i64>, Option<i64>, String, i32) = sqlx::query_as(
        "SELECT trade_type, price_state, mcx_paise, premium_paise, \
         tax_profile ->> 'tds_rate_bp', serial FROM trade WHERE src_msg_id = 'import:T!3'",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        blank,
        (
            "INCOMPLETE".into(),
            "OPEN_UNPRICED".into(),
            None,
            None,
            "25".into(),
            2
        )
    );

    // One system trade.import event per trade, pointing at it.
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM event e JOIN trade t ON e.object_id = t.id::text \
         WHERE e.source = 'system' AND e.action = 'trade.import' AND e.actor = 'sheet_import' \
         AND e.object_type = 'trade' AND e.version = 1 AND e.msg_id = 'import:' || \
         substring(t.src_msg_id FROM 8) AND (e.after ->> 'id')::bigint = t.id",
    )
    .fetch_one(&db.pool)
    .await
    .unwrap();
    assert_eq!(events, 3);

    // Contacts: normalized numbers, blank nickname NULL, no send switch row.
    let contacts: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT p.code, c.number, c.nickname, c.source_msg_id FROM party_contact c \
         JOIN party p ON p.id = c.party_id ORDER BY c.number",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        contacts,
        vec![
            (
                "EXA".into(),
                "919800000001".into(),
                Some("Example Desk".into()),
                "import:EXA|919800000001".into()
            ),
            (
                "EXA".into(),
                "919800000002".into(),
                None,
                "import:EXA|919800000002".into()
            ),
            (
                "EXB".into(),
                "919800000003".into(),
                Some("Example Office".into()),
                "import:EXB|919800000003".into()
            ),
        ]
    );
    assert_eq!(after.get("party_send_switch"), 0);

    // Parties, roles, aliases and the shared legal entity.
    let parties: Vec<(String, String, String, String, i32, String)> = sqlx::query_as(
        "SELECT p.code, p.display_name, l.name, l.gstin, p.tds_rate_bp, r.role FROM party p \
         JOIN legal_entity l ON l.id = p.legal_entity_id JOIN party_role r ON r.party_id = p.id \
         ORDER BY p.code",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(parties.len(), 3);
    assert_eq!(parties[0].4, 10);
    assert_eq!(parties[1].4, 25);
    assert_eq!(parties[1].5, "supplier");
    let aliases: Vec<String> =
        sqlx::query_scalar("SELECT alias_norm FROM party_alias ORDER BY alias_norm")
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert_eq!(aliases, vec!["example a", "example alpha", "example b"]);

    // Vaults: blank method NULL, blank active true (the migrations seed other vaults).
    let vaults: Vec<(String, Option<String>, bool, String)> = sqlx::query_as(
        "SELECT name, delivery_method, active, method_cfg::text FROM vault \
         WHERE name LIKE 'Example %' ORDER BY name",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        vaults,
        vec![
            (
                "Example Vault A".into(),
                Some("email".into()),
                true,
                "{}".into()
            ),
            ("Example Vault B".into(), None, false, "{}".into()),
        ]
    );

    // FR-87 notes: cleared = false, no money.
    let notes: Vec<(String, String, bool, Option<String>)> = sqlx::query_as(
        "SELECT row_key, note_text, cleared, cleared_at::text FROM sheet_old_excess_note \
         ORDER BY row_key",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap();
    assert_eq!(
        notes,
        vec![
            ("N!5".into(), "12.5 g old excess".into(), false, None),
            ("T!4".into(), "0.5 kg old excess".into(), false, None),
        ]
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn import_idempotent() {
    let Some(db) = test_db("idem").await else {
        return;
    };
    let dir = temp_dir("idem");
    let (first, _) = import(&db, &all_fixtures(), Mode::Apply, &dir, "first").await;
    assert_eq!(first.exit_code(), 0, "{:?}", first.rejected);
    let before = db.snapshot().await;

    let (second, json) = import(&db, &all_fixtures(), Mode::Apply, &dir, "second").await;

    assert_eq!(
        second.exit_code(),
        0,
        "{:?} {:?}",
        second.rejected,
        second.mismatches
    );
    assert_eq!(json["committed"], true);
    no_change(&before, &db.snapshot().await);
    for (name, source) in [
        ("parties", 3),
        ("contacts", 3),
        ("vaults", 2),
        ("bookings", 3),
        ("old_excess_notes", 2),
    ] {
        let e = &json["entities"][name];
        assert_eq!(e["source"], source, "{name}");
        assert_eq!(e["created"], 0, "{name}");
        assert_eq!(e["skipped"], source, "{name}");
        assert_eq!(e["db"], source, "{name}");
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn same_key_changed_row_fails_closed() {
    let Some(db) = test_db("changed").await else {
        return;
    };
    let dir = temp_dir("changed");
    let (first, _) = import(&db, &all_fixtures(), Mode::Apply, &dir, "first").await;
    assert_eq!(first.exit_code(), 0, "{:?}", first.rejected);
    let before = db.snapshot().await;
    let edited = dir.join("bookings.csv");
    let text = std::fs::read_to_string(fixture("bookings.csv")).unwrap();
    std::fs::write(&edited, text.replace(",buy,10.1234,", ",buy,10.1235,")).unwrap();
    let files = InputFiles {
        bookings: Some(edited),
        ..all_fixtures()
    };

    let (report, json) = import(&db, &files, Mode::Apply, &dir, "changed").await;

    assert_eq!(report.exit_code(), 4);
    assert_eq!(json["result"], "rejected");
    assert_eq!(json["committed"], false);
    let rejected = json["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    assert_eq!(rejected[0]["row_key"], "T!2");
    assert_eq!(rejected[0]["field"], "row_key");
    assert_eq!(rejected[0]["code"], 2002);
    no_change(&before, &db.snapshot().await);
    let qty: Option<String> = scalar_text(
        &db,
        "SELECT qty::text FROM trade WHERE src_msg_id = 'import:T!2'",
    )
    .await;
    assert_eq!(qty.as_deref(), Some("101234"));
    db.drop_schema().await;
}

#[tokio::test]
async fn bad_row_rolls_back_whole_import() {
    let Some(db) = test_db("bad").await else {
        return;
    };
    let dir = temp_dir("bad");
    let before = db.snapshot().await;
    let edited = dir.join("bookings.csv");
    let mut text = std::fs::read_to_string(fixture("bookings.csv")).unwrap();
    text.push_str("T!9,9,Example Ltd,Example Party Unknown,Gold,buy,1,100,2026-04-09,\n");
    std::fs::write(&edited, text).unwrap();
    let files = InputFiles {
        bookings: Some(edited),
        ..all_fixtures()
    };

    let (report, json) = import(&db, &files, Mode::Apply, &dir, "bad").await;

    assert_eq!(report.exit_code(), 4);
    assert_eq!(report.result(), RunResult::Rejected);
    assert_eq!(json["committed"], false);
    let rejected = json["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    assert_eq!(rejected[0]["row_key"], "T!9");
    assert_eq!(rejected[0]["field"], "party");
    assert_eq!(rejected[0]["code"], 1003);
    assert_eq!(rejected[0]["file"], "bookings.csv");
    // Every other row was valid, and none of them committed.
    no_change(&before, &db.snapshot().await);
    assert_eq!(db.snapshot().await.get("trade"), 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn reconcile_counts_and_kg_match() {
    let Some(db) = test_db("recon").await else {
        return;
    };
    let dir = temp_dir("recon");

    let (report, json) = import(&db, &all_fixtures(), Mode::Apply, &dir, "recon").await;

    assert_eq!(report.exit_code(), 0, "{:?}", report.mismatches);
    assert!(report.mismatches.is_empty());
    assert_eq!(json["mismatches"].as_array().unwrap().len(), 0);
    let groups: Vec<(String, String, u64, u64, String, String)> =
        json["bookings_by_party_commodity"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| {
                (
                    g["party_code"].as_str().unwrap().to_owned(),
                    g["commodity"].as_str().unwrap().to_owned(),
                    g["source_rows"].as_u64().unwrap(),
                    g["db_rows"].as_u64().unwrap(),
                    g["source_kg"].as_str().unwrap().to_owned(),
                    g["db_kg"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
    let kg = |s: &str| s.to_owned();
    assert_eq!(
        groups,
        vec![
            (
                "EXA".into(),
                "gold".into(),
                1,
                1,
                kg("0.01012340000"),
                kg("0.01012340000")
            ),
            (
                "EXB".into(),
                "silver".into(),
                1,
                1,
                kg("30.50000000000"),
                kg("30.50000000000")
            ),
            (
                "EXC".into(),
                "silver".into(),
                1,
                1,
                kg("1.25000000000"),
                kg("1.25000000000")
            ),
        ]
    );
    let silver = json["bookings_by_commodity"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["commodity"] == "silver")
        .unwrap();
    assert_eq!(silver["source_rows"], 2);
    assert_eq!(silver["db_kg"], "31.75000000000");
    // The DB side matches what is committed.
    let db_kg: Option<String> = scalar_text(
        &db,
        "SELECT sum(t.qty::numeric * u.to_gram)::text FROM trade t \
         JOIN commodity c ON c.id = t.commodity_id JOIN unit u ON u.unit_code = c.base_unit \
         WHERE c.code = 'silver'",
    )
    .await;
    assert_eq!(db_kg.as_deref(), Some("3175000000000"));
    db.drop_schema().await;
}

#[tokio::test]
async fn reconcile_mismatch_fails_closed() {
    let Some(db) = test_db("mismatch").await else {
        return;
    };
    let dir = temp_dir("mismatch");
    let (first, _) = import(&db, &all_fixtures(), Mode::Apply, &dir, "first").await;
    assert_eq!(first.exit_code(), 0, "{:?}", first.rejected);
    sqlx::query("UPDATE trade SET qty = qty + 1 WHERE src_msg_id = 'import:T!2'")
        .execute(&db.pool)
        .await
        .unwrap();
    let before = db.snapshot().await;

    let (report, json) = import(&db, &all_fixtures(), Mode::Apply, &dir, "mismatch").await;

    assert_eq!(report.exit_code(), 5);
    assert_eq!(json["result"], "mismatch");
    assert_eq!(json["committed"], false);
    let mismatches = json["mismatches"].as_array().unwrap();
    assert!(
        mismatches
            .iter()
            .any(|m| m["scope"] == "bookings party EXA commodity gold"
                && m["field"] == "kg"
                && m["source"] == "0.01012340000"
                && m["db"] == "0.01012350000"),
        "{mismatches:?}"
    );
    no_change(&before, &db.snapshot().await);
    db.drop_schema().await;
}
