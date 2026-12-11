//! Req 16: the published step order is ascending against `contracts/sql/lock_order.txt`, and the SQL
//! hygiene rules of txn §1 / §3 hold on the source of `src/delivery_net/` (one trade lock statement,
//! one net lock statement, no ON CONFLICT on the net INSERT, no save point, one EXPIRED writer).

use toolaah_delivery::carry_settle_ask::StepMode;
use toolaah_delivery::delivery_net::{
    DELIVERY_NET_PATH, NET_ASK_EXPIRE_SQL, NET_INSERT_SQL, NET_LOCK_SQL, TRADE_LOCK_SQL,
};

const LOCK_ORDER: &str = include_str!("../../../../contracts/sql/lock_order.txt");

fn rank(slot: &str) -> usize {
    LOCK_ORDER
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .position(|l| l == slot)
        .unwrap_or_else(|| panic!("{slot} is not in lock_order.txt"))
}

/// Every `.rs` file under `src/delivery_net/`, as (name, text).
fn sources() -> Vec<(String, String)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/delivery_net");
    let mut out: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    out.sort();
    assert!(!out.is_empty());
    out
}

/// The text of every `pub const ...: &str = "...";` in the sources.
fn constants() -> Vec<String> {
    let mut out = Vec::new();
    for (_, text) in sources() {
        let mut rest = text.as_str();
        while let Some(at) = rest.find("pub const ") {
            rest = &rest[at..];
            let end = rest.find(";\n").unwrap_or(rest.len());
            out.push(rest[..end].to_owned());
            rest = &rest[end..];
        }
    }
    out
}

/// Req 16: `msg_claim → trade → allocation → delivery_net → excess_entry (seam) → series → ask →
/// ledger_head`, ascending in `lock_order.txt`, ledger last, no `trade` step after `allocation`.
#[test]
fn delivery_net_path_ascending_against_lock_order() {
    let ranks: Vec<usize> = DELIVERY_NET_PATH.iter().map(|(s, _)| rank(s)).collect();
    assert!(
        ranks.windows(2).all(|w| w[0] <= w[1]),
        "not ascending: {DELIVERY_NET_PATH:?}"
    );
    let mut slots: Vec<&str> = DELIVERY_NET_PATH.iter().map(|(s, _)| *s).collect();
    slots.dedup();
    assert_eq!(
        slots,
        vec![
            "msg_claim",
            "trade",
            "allocation",
            "delivery_net",
            "excess_entry",
            "series",
            "ask",
            "ledger_head"
        ]
    );
    assert_eq!(
        DELIVERY_NET_PATH.first(),
        Some(&("msg_claim", StepMode::ForUpdate))
    );
    assert_eq!(
        DELIVERY_NET_PATH.last(),
        Some(&("ledger_head", StepMode::Append))
    );
    assert_eq!(
        DELIVERY_NET_PATH
            .iter()
            .filter(|p| **p == ("trade", StepMode::ForUpdate))
            .count(),
        1
    );
    assert_eq!(
        DELIVERY_NET_PATH
            .iter()
            .filter(|p| **p == ("delivery_net", StepMode::ForUpdate))
            .count(),
        1
    );
}

/// txn §1 (M4): exactly one statement locks `trade`, as one array parameter, `ORDER BY id FOR
/// UPDATE`; no other statement locks `trade`; exactly one locks `delivery_net`.
#[test]
fn delivery_net_m4_single_trade_and_net_lock_statements_in_source() {
    assert!(TRADE_LOCK_SQL.starts_with("SELECT id FROM trade WHERE id = ANY("));
    assert!(TRADE_LOCK_SQL.ends_with("ORDER BY id FOR UPDATE"));
    assert!(NET_LOCK_SQL.starts_with("SELECT id FROM delivery_net WHERE id = ANY("));
    assert!(NET_LOCK_SQL.ends_with("ORDER BY id FOR UPDATE"));
    let consts = constants();
    let trade_any: Vec<&String> = consts
        .iter()
        .filter(|c| c.contains("FROM trade WHERE id = ANY"))
        .collect();
    assert_eq!(trade_any.len(), 1, "{trade_any:?}");
    for c in &consts {
        let locks = c.contains("FOR UPDATE") || c.contains("FOR SHARE") || c.contains("FOR NO KEY");
        if locks && c.contains("FROM trade") {
            assert!(
                c.contains("FROM trade WHERE id = ANY"),
                "second trade lock: {c}"
            );
        }
    }
    let net_locks: Vec<&String> = consts
        .iter()
        .filter(|c| c.contains("FROM delivery_net WHERE") && c.contains("FOR UPDATE"))
        .collect();
    assert_eq!(net_locks.len(), 1, "{net_locks:?}");
}

/// txn §3 step 6 / api §2: the net INSERT has no ON CONFLICT, and no save point appears anywhere,
/// so a 23505 aborts the whole txn. No `sqlx` in `src/delivery_net/`.
#[test]
fn delivery_net_no_on_conflict_no_savepoint_no_sqlx() {
    assert!(NET_INSERT_SQL.starts_with("INSERT INTO delivery_net ("));
    assert!(!NET_INSERT_SQL.contains("ON CONFLICT"));
    for (name, text) in sources() {
        assert!(!text.contains("SAVEPOINT"), "{name}");
        assert!(!text.contains("sqlx"), "{name}");
    }
}

/// m11c: one EXPIRED writer, pinned to `kind='carry_settle'` and the net id.
#[test]
fn delivery_net_m11c_single_expired_writer() {
    let expired: Vec<String> = constants()
        .into_iter()
        .filter(|c| c.contains("state = 'EXPIRED'") || c.contains("state='EXPIRED'"))
        .collect();
    assert_eq!(expired.len(), 1, "{expired:?}");
    assert!(NET_ASK_EXPIRE_SQL.contains("kind='carry_settle'"));
    assert!(NET_ASK_EXPIRE_SQL.contains("payload->>'net_id'"));
    assert!(NET_ASK_EXPIRE_SQL.contains("state='OPEN'"));
}
