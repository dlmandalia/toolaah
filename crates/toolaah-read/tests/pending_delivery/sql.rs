//! SQL text checks for migration 0209 and the report statement (with the CR-062 net terms), and the
//! row-lock lint over this read path (data.md §1-5; txn.md §2, §5; R4, R5; 12-delta-v061-api.md §7).

use std::fs;
use std::path::{Path, PathBuf};

use toolaah_read::pending_delivery::{BEGIN_SQL, REPORT_SQL, STATEMENT_TIMEOUT_SQL};

const MIGRATION: &str =
    include_str!("../../../../contracts/sql/0209_trade_delivery_closed_short.sql");

/// Lowercase text with `--` comments dropped and whitespace collapsed.
fn code(sql: &str) -> String {
    sql.lines()
        .map(|l| l.split("--").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[test]
fn pending_delivery_0209_columns_check_and_view_order() {
    let sql = code(MIGRATION);
    assert!(sql.contains("add column closed_short_at timestamptz null"));
    assert!(sql.contains("add column short_closed_qty bigint not null default 0"));
    assert!(sql.contains("check ((closed_short_at is null) = (short_closed_qty = 0))"));
    assert!(sql.contains("create or replace view trade_delivery_v"));
    assert!(!sql.contains("drop "), "0209 must be additive");
    assert!(!sql.contains("create table") && !sql.contains("create index"));
    let view = &sql[sql.find("create or replace view trade_delivery_v").unwrap()..];
    let order = [
        " as trade_id,",
        " as allocated_peti,",
        " as delivered_peti,",
        " as delivered_qty,",
        " as pending,",
        " as unallocated,",
        " as status,",
        " as closed_short,",
        "t.short_closed_qty,",
        " as short_awaiting_decision ",
    ];
    let mut at = 0;
    for col in order {
        let i = view[at..]
            .find(col)
            .unwrap_or_else(|| panic!("{col} out of order"));
        at += i + col.len();
    }
}

#[test]
fn pending_delivery_0209_greatest_pending_and_awaiting_ask() {
    let sql = code(MIGRATION);
    assert!(sql.contains(
        "greatest(t.qty - coalesce(a.delivered_qty, 0) - t.short_closed_qty, 0)::bigint as pending"
    ));
    assert!(sql.contains("when t.closed_short_at is not null then 'delivered'"));
    assert!(sql.contains("k.kind = 'carry_settle' and k.state = 'open'"));
    assert!(sql.contains("k.payload->>'trade_id' = t.id::text"));
}

#[test]
fn pending_delivery_0209_immutability_and_2028_triggers() {
    let sql = code(MIGRATION);
    assert!(sql.contains("create trigger trg_trade_closed_short_immut before update on trade"));
    assert!(sql.contains("not (old.closed_short_at is null and new.closed_short_at is not null)"));
    assert!(sql.contains("errcode = 'p0001'"));
    assert!(sql.contains("2028 trade_closed_short"));
    assert!(sql.contains("before insert or update on allocation"));
    assert!(sql.contains("before insert or update on receipt"));
}

#[test]
fn pending_delivery_report_sql_grouping_sets_and_predicate() {
    let sql = code(REPORT_SQL);
    for set in [
        "(t.counterparty_id, t.promised_date, t.commodity_id, t.side)",
        "(t.counterparty_id, t.commodity_id, t.side)",
        "(t.counterparty_id, t.side)",
        "(t.side)",
    ] {
        assert!(sql.contains(set), "{set}");
    }
    assert!(sql.contains("from trade t join trade_delivery_v d on d.trade_id = t.id"));
    assert!(sql.contains(
        "where not t.void and not d.closed_short and (d.pending > 0 or l.trade_id is not null)"
    ));
    assert!(sql.contains("and ($1::bigint is null or t.counterparty_id = $1)"));
    assert_eq!(sql.matches("$1").count(), 2);
    assert!(!sql.contains(';'), "one statement, no terminator");
}

#[test]
fn pending_delivery_report_sql_m1_least_and_no_date_filter() {
    let sql = code(REPORT_SQL);
    assert!(sql.contains(
        "coalesce(sum(case when l.trade_id is null then d.pending else coalesce(a.alloc_e4, 0) end) \
         filter (where t.trade_type = 'incomplete'), 0)::bigint as incomplete_qty"
    ));
    assert!(sql.contains("coalesce(sum(least(d.delivered_qty, t.qty)), 0)::bigint as delivered"));
    assert!(sql.contains("bool_or(d.short_awaiting_decision)"));
    assert!(sql.contains("grouping(t.promised_date) as g_date"));
    for banned in [
        "promised_date <",
        "promised_date >",
        "promised_date =",
        "between",
        "now()",
        "current_date",
        "ledger_head",
    ] {
        assert!(!sql.contains(banned), "{banned}");
    }
}

#[test]
fn pending_delivery_cr062_net_terms() {
    let sql = code(REPORT_SQL);
    // Live-net membership and alloc shares, each pre-aggregated per trade_id and joined (G-61-1).
    assert!(sql.contains(
        "left join ( select m.trade_id from delivery_net_trade m join delivery_net n on n.id = m.net_id \
         where n.status in ('await_pick', 'carried', 'price_diff_await_fix') group by m.trade_id ) l \
         on l.trade_id = t.id"
    ));
    assert!(sql.contains(
        "left join ( select trade_id, sum(alloc_e4)::bigint as alloc_e4 from delivery_net_alloc_v \
         group by trade_id ) a on a.trade_id = t.id"
    ));
    // Per-trade pending and netted (api.md §7): live members by alloc share, others by the view.
    assert!(sql.contains(
        "coalesce(sum(case when l.trade_id is null then d.pending else coalesce(a.alloc_e4, 0) end), \
         0)::bigint as pending"
    ));
    assert!(sql.contains(
        "coalesce(sum(case when l.trade_id is null then t.qty - least(d.delivered_qty, t.qty) - d.pending \
         else greatest(t.qty - d.delivered_qty, 0) - coalesce(a.alloc_e4, 0) end), 0)::bigint as netted"
    ));
    // No correlated subquery per trade, and no clamp on netted.
    assert!(!sql.contains("exists"));
    assert_eq!(
        sql.matches("(select").count() + sql.matches("( select").count(),
        2
    );
    assert_eq!(sql.matches("greatest(").count(), 1);
    assert!(!REPORT_SQL.contains(';'), "one statement, no terminator");
}

#[test]
fn pending_delivery_read_txn_contract_text() {
    assert_eq!(
        BEGIN_SQL,
        "SET TRANSACTION READ ONLY, ISOLATION LEVEL REPEATABLE READ"
    );
    assert_eq!(STATEMENT_TIMEOUT_SQL, "SET LOCAL statement_timeout = '2s'");
}

/// True if `text` has `for [no key] share|update|key share` as words, case-insensitive.
fn has_row_lock(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.iter().enumerate().any(|(i, w)| {
        let next = |k: usize| words.get(i + k).map(String::as_str);
        w == "for"
            && matches!(
                (next(1), next(2), next(3)),
                (Some("share" | "update"), _, _)
                    | (Some("key"), Some("share"), _)
                    | (Some("no"), Some("key"), Some("update" | "share"))
            )
    })
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn pending_delivery_lint_no_row_lock_clause_on_this_path() {
    assert!(has_row_lock("select 1 FOR\n  Update"));
    assert!(has_row_lock("for no key update"));
    assert!(has_row_lock("x for key share"));
    assert!(!has_row_lock("no row-lock clause"));
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = Vec::new();
    files(&manifest.join("src/pending_delivery"), &mut all);
    files(&manifest.join("../toolaah-party/src/jid_lookup"), &mut all);
    assert!(all.len() >= 3, "{all:?}");
    for path in all {
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !has_row_lock(&text),
            "{} has a row-lock clause",
            path.display()
        );
    }
}
