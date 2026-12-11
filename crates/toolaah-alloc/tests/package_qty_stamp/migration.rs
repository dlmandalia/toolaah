//! `contracts/sql/0211_allocation_package_qty.sql`: the M4 step order and each step's text.

use toolaah_alloc::package_qty_stamp::commodity_package_pair_ok;

use crate::PACKAGE_25KG;

fn raw_sql() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../contracts/sql/0211_allocation_package_qty.sql"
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

fn offset(sql: &str, needle: &str) -> usize {
    sql.find(needle)
        .unwrap_or_else(|| panic!("0211 lacks `{needle}`:\n{sql}"))
}

/// The statement that starts at `start` up to and including its `;`.
fn statement<'a>(sql: &'a str, start: &str) -> &'a str {
    let from = offset(sql, start);
    let rest = &sql[from..];
    &rest[..=rest.find(';').expect("statement ends with ;")]
}

const STEP1: &str = "raise exception";
const STEP2: &str = "alter table allocation add column package_qty";
const STEP3: &str = "update allocation a set package_qty = c.package_qty";
const STEP4: &str = "alter table commodity add constraint commodity_package_pair_ck \
                     check ((package_name is null) = (package_qty is null));";

#[test]
fn package_qty_stamp_0211_order() {
    let sql = sql();
    let offsets: Vec<usize> = [STEP1, STEP2, STEP3, STEP4]
        .iter()
        .map(|s| offset(&sql, s))
        .collect();
    assert!(
        offsets.windows(2).all(|w| w[0] < w[1]),
        "0211 steps out of M4 order: {offsets:?}"
    );
    assert!(
        offset(&sql, "do $$") < offsets[0],
        "step 1 is a do $$ block"
    );
}

#[test]
fn package_qty_stamp_0211_content() {
    let sql = sql();
    assert_eq!(
        statement(&sql, STEP2),
        "alter table allocation add column package_qty bigint null check (package_qty > 0);"
    );
    let update = statement(&sql, STEP3);
    assert!(
        update.contains("from trade t join commodity c on c.id = t.commodity_id"),
        "{update}"
    );
    let filter = &update[offset(update, " where ")..];
    for guard in [
        "a.trade_id = t.id",
        "a.package_qty is null",
        "c.package_qty is not null",
    ] {
        assert!(
            filter.contains(guard),
            "step 3 WHERE lacks `{guard}`: {filter}"
        );
    }
    let raw = raw_sql();
    for banned in ["package_qty_unit", "300000", "0210", "g/10"] {
        assert!(!raw.contains(banned), "0211 contains `{banned}`");
    }
    // Only allocation and commodity change; no lock, ledger or hash-chain step.
    assert_eq!(sql.matches("alter table").count(), 2);
    assert_eq!(sql.matches("add column").count(), 1);
    assert_eq!(sql.matches("update ").count(), 1);
    for banned in [
        "lock ",
        "insert ",
        "delete ",
        "event",
        "ledger_head",
        "hash",
    ] {
        assert!(!sql.contains(banned), "0211 contains `{banned}`");
    }
}

#[test]
fn package_qty_stamp_0211_pre_check() {
    let sql = sql();
    let block = &sql[offset(&sql, "do $$")..offset(&sql, STEP2)];
    assert!(
        block.contains(
            "if exists (select 1 from commodity \
             where (package_name is null) <> (package_qty is null)) then raise exception"
        ),
        "step 1 does not abort on a commodity pair mismatch: {block}"
    );
    assert!(block.contains("0211_allocation_package_qty.sql"), "{block}");
    assert!(block.contains("by hand"), "{block}");
    assert!(!commodity_package_pair_ok(Some("peti"), None));
    assert!(!commodity_package_pair_ok(None, Some(PACKAGE_25KG)));
}
