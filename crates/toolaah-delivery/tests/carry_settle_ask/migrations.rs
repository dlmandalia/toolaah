//! Req 14.10: the migration texts of 0210, 0212 and 0213 (txn.md §3, §6, §8; R-1). The behaviour
//! is proven by the psql scripts under `evidence/U2.56/sql/`.

const M0210: &str = include_str!("../../../../contracts/sql/0210_carry_settle_ask.sql");
const M0212: &str = include_str!("../../../../contracts/sql/0212_extra_short_settlement_event.sql");
const M0213: &str = include_str!("../../../../contracts/sql/0213_revert_auto_closed_short.sql");

/// Byte offset of the first `needle`, or a panic naming it.
fn at(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("missing `{needle}`"))
}

#[test]
fn carry_settle_ask_migration_0210_kind_and_unique_open_index() {
    let check = at(M0210, "CHECK (kind IN (");
    let kinds = &M0210[check..];
    for k in [
        "'alias'",
        "'merge'",
        "'gst'",
        "'unit'",
        "'ambiguous'",
        "'do'",
        "'file'",
        "'dup'",
        "'settle_prem'",
        "'carry_settle'",
    ] {
        assert!(kinds.contains(k), "0210 CHECK lacks {k}");
    }
    assert!(M0210.contains(
        "CREATE UNIQUE INDEX ask_carry_settle_open_uq ON ask ((payload->>'trade_id')) WHERE kind = 'carry_settle' AND state = 'OPEN';"
    ));
    assert!(!M0210.contains("CREATE TABLE"), "no new table");
    assert!(!M0210.contains("ADD COLUMN"), "no new column");
}

#[test]
fn carry_settle_ask_migration_0212_index_and_guarded_trigger() {
    assert!(M0212.contains(
        "ON event (object_id, seq DESC) WHERE object_type = 'trade' AND action = 'extra_short_settlement';"
    ));
    assert_eq!(M0212.matches("CREATE INDEX").count(), 1, "one event index");
    assert!(M0212.contains("BEFORE INSERT ON event"));
    assert!(M0212.contains("WHEN (NEW.action = 'extra_short_settlement')"));
    assert!(M0212.contains("USING ERRCODE = 'P0001'"));
    assert!(M0212.contains("FROM invoice_line"));
    assert!(!M0212.contains("FOR UPDATE"), "q2 is a plain read");
    assert!(!M0212.contains("FOR SHARE"), "q2 is a plain read");
    assert!(
        !M0212.contains("UPDATE trade"),
        "the trigger never touches trade"
    );
    assert!(!M0212.contains("CREATE TABLE"), "no invoice_line here");
}

#[test]
fn carry_settle_ask_migration_0213_r1_order() {
    let steps = [
        "ASSERT n = 0",
        "ALTER TABLE trade DISABLE TRIGGER trg_trade_closed_short_immut",
        "ORDER BY id FOR UPDATE",
        "SET closed_short_at=NULL, short_closed_qty=0, version=version+1",
        "ON CONFLICT ((payload->>'trade_id')) WHERE kind = 'carry_settle' AND state = 'OPEN' DO NOTHING",
        "WITH RECURSIVE",
        "ALTER TABLE trade ENABLE TRIGGER trg_trade_closed_short_immut",
    ];
    let offsets: Vec<usize> = steps.iter().map(|s| at(M0213, s)).collect();
    assert!(
        offsets.windows(2).all(|w| w[0] < w[1]),
        "0213 steps out of R-1 order: {offsets:?}"
    );
    assert_eq!(
        M0213.matches("WITH RECURSIVE").count(),
        1,
        "one ledger statement"
    );
    assert!(
        M0213.contains("pg_temp."),
        "the hash helper is a pg_temp function"
    );
    assert!(M0213.contains("FROM ledger_head WHERE id = 1 FOR UPDATE"));
    assert!(M0213.contains("BEGIN;"));
    assert!(M0213.contains("COMMIT;"));
}

#[test]
fn carry_settle_ask_migration_0213_no_bypass_no_fr162_event() {
    let lower = M0213.to_lowercase();
    assert!(!lower.contains("set_config"));
    assert!(!lower.contains("session_replication_role"));
    assert!(M0213.contains("'auto_closed_short_reverted'"));
    // The FR-162 action and SHORT_PRICE_DIFF appear only in the n-predicate reads, never in a write.
    for l in M0213
        .lines()
        .filter(|l| l.contains("'extra_short_settlement'") || l.contains("'SHORT_PRICE_DIFF'"))
    {
        assert!(
            l.contains("e.action = 'extra_short_settlement'")
                || l.contains("e.after->>'kind' = 'SHORT_PRICE_DIFF'"),
            "0213 names an FR-162 event outside the n-predicate: {l}"
        );
    }
}
