//! SQL text checks for `NET_TERM_SQL` (api §7; data §1 0214, 0217) and the Q-1..Q-4 name check
//! against the U2.61 migrations.

use toolaah_read::pending_net::NET_TERM_SQL;

const NET_TABLES: &str = include_str!("../../../../contracts/sql/0214_delivery_net.sql");
const ALLOC_VIEW: &str = include_str!("../../../../contracts/sql/0217_delivery_net_alloc_v.sql");
const REPORT: &str = include_str!("../../src/pending_delivery/report.sql");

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
fn pending_net_sql_one_plain_select() {
    let sql = code(NET_TERM_SQL);
    assert!(sql.starts_with("select "), "{sql}");
    assert!(!sql.contains(';'), "one statement, no terminator");
    for banned in [
        "for update",
        "for share",
        "for no key",
        "for key",
        "insert",
        "update ",
        "delete",
        "::numeric",
        "::float",
        "::real",
        "::double",
        "::int",
    ] {
        assert!(!sql.contains(banned), "{banned}");
    }
}

#[test]
fn pending_net_sql_live_members_and_alloc_join() {
    let sql = code(NET_TERM_SQL);
    assert!(sql.contains(
        "exists ( select 1 from delivery_net_trade dnt join delivery_net n on n.id = dnt.net_id \
         where dnt.trade_id = t.id and n.status in ('await_pick', 'carried', 'price_diff_await_fix') )"
    ));
    assert!(sql.contains("where not t.void"));
    assert!(sql.contains("from trade t join trade_delivery_v d on d.trade_id = t.id"));
    // Alloc is summed per trade before the join, so a trade is never counted twice.
    assert!(sql.contains(
        "left join ( select trade_id, sum(alloc_e4)::bigint as alloc_e4 from delivery_net_alloc_v \
         group by trade_id ) a on a.trade_id = t.id"
    ));
    assert!(sql.contains("and ($1::bigint is null or t.counterparty_id = $1)"));
    assert_eq!(sql.matches("$1").count(), 2);
}

#[test]
fn pending_net_sql_term_columns() {
    let sql = code(NET_TERM_SQL);
    for col in [
        "coalesce(sum(t.qty), 0)::bigint as booked",
        "coalesce(sum(least(d.delivered_qty, t.qty)), 0)::bigint as delivered",
        "coalesce(sum(a.alloc_e4), 0)::bigint as alloc",
        "(coalesce(sum(greatest(t.qty - d.delivered_qty, 0)), 0)::bigint \
         - coalesce(sum(a.alloc_e4), 0)::bigint) as netted",
    ] {
        assert!(sql.contains(col), "{col}");
    }
    assert!(sql.contains("least("));
    assert!(sql.contains("greatest("));
    assert!(sql.contains("::bigint"));
}

#[test]
fn pending_net_sql_same_sets_flags_and_order_as_report() {
    let sql = code(NET_TERM_SQL);
    let report = code(REPORT);
    for part in [
        "(t.counterparty_id, t.promised_date, t.commodity_id, t.side)",
        "(t.counterparty_id, t.commodity_id, t.side)",
        "(t.counterparty_id, t.side)",
        "(t.side)",
        "grouping(t.counterparty_id) as g_party",
        "grouping(t.promised_date) as g_date",
        "grouping(t.commodity_id) as g_commodity",
        "t.counterparty_id as party_id, t.side, t.commodity_id, t.promised_date,",
    ] {
        assert!(sql.contains(part), "{part}");
        assert!(report.contains(part), "report.sql drifted: {part}");
    }
    let order = &report[report.find("order by").unwrap()..];
    assert!(sql.ends_with(order), "{sql}");
}

#[test]
fn pending_net_sql_names_match_u261_migrations() {
    // Q-1..Q-4: every object and column NET_TERM_SQL reads exists under that name on the branch.
    let tables = code(NET_TABLES);
    assert!(tables.contains("create table delivery_net ( id bigserial primary key,"));
    assert!(tables.contains("status text not null check (status in ("));
    assert!(tables.contains("create table delivery_net_trade ( net_id bigint"));
    assert!(tables.contains("trade_id bigint references trade (id)"));
    assert!(tables.contains(
        "create index ix_dn_live on delivery_net (id) where status in ('await_pick', 'carried', 'price_diff_await_fix')"
    ));
    let view = code(ALLOC_VIEW);
    assert!(view.contains("create view delivery_net_alloc_v (net_id, trade_id, alloc_e4) as"));
}
