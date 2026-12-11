//! CR-043: `contracts/sql/0214_note_settlement_nullable.sql` only drops NOT NULL on
//! `note.settlement_id`; the FK and `note_settlement_issued_uq` stay (10-delta-v053-txn m8).

fn raw_sql() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/sql/0214_note_settlement_nullable.sql"
    );
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// The SQL without `--` comments, lowercased, with each whitespace run as one space.
fn sql() -> String {
    raw_sql()
        .lines()
        .map(|l| l.split("--").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn cr_043_0214_drops_not_null_only() {
    let sql = sql();
    assert!(
        sql.contains("alter table note alter column settlement_id drop not null"),
        "0214 lacks the drop not null:\n{sql}"
    );
    for banned in ["drop index", "drop constraint", "create"] {
        assert!(!sql.contains(banned), "0214 has `{banned}`:\n{sql}");
    }
}

#[test]
fn cr_043_0214_header_names_cr_and_m8() {
    let raw = raw_sql();
    assert!(raw.starts_with("--"), "0214 starts with a header comment");
    assert!(raw.contains("CR-043") && raw.contains("m8"), "{raw}");
}
