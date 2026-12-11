//! Req 14.9 and Req 11: every F8 path is ascending against `contracts/sql/lock_order.txt`, with
//! `note` and `note_number` between `series` and `ask` (ADR-020 §6).

use toolaah_delivery::carry_settle_ask::{
    ASK_OPEN_PATH, CARRY_UI_PATH, CARRY_WA_PATH, SETTLE_UI_PATH, SETTLE_WA_PATH, StepMode,
};

const LOCK_ORDER: &str = include_str!("../../../../contracts/sql/lock_order.txt");

/// Slot rank ×10 from `lock_order.txt`; `note` and `note_number` sit between `series` and `ask`
/// (ADR-020 §6), which `lock_order.txt` does not list yet.
fn rank(slot: &str) -> u32 {
    let slots: Vec<&str> = LOCK_ORDER
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let at = |s: &str| {
        slots
            .iter()
            .position(|l| *l == s)
            .map(|i| u32::try_from(i).unwrap() * 10)
            .unwrap_or_else(|| panic!("{s} is not in lock_order.txt"))
    };
    match slot {
        "note" => at("series") + 3,
        "note_number" => at("series") + 6,
        s => at(s),
    }
}

fn assert_ascending(name: &str, path: &[(&str, StepMode)]) {
    let ranks: Vec<u32> = path.iter().map(|(s, _)| rank(s)).collect();
    assert!(
        ranks.windows(2).all(|w| w[0] <= w[1]),
        "{name} is not ascending: {path:?}"
    );
}

#[test]
fn carry_settle_ask_paths_ascending_against_lock_order() {
    assert!(
        rank("series") < rank("ask"),
        "series before ask in lock_order.txt"
    );
    for (name, path) in [
        ("SETTLE_WA_PATH", SETTLE_WA_PATH),
        ("SETTLE_UI_PATH", SETTLE_UI_PATH),
        ("CARRY_WA_PATH", CARRY_WA_PATH),
        ("CARRY_UI_PATH", CARRY_UI_PATH),
        ("ASK_OPEN_PATH", ASK_OPEN_PATH),
    ] {
        assert_ascending(name, path);
    }
}

#[test]
fn carry_settle_ask_settle_path_matches_adr020_order() {
    let slots: Vec<&str> = SETTLE_WA_PATH.iter().map(|(s, _)| *s).collect();
    let mut dedup = slots.clone();
    dedup.dedup();
    assert_eq!(
        dedup,
        vec![
            "msg_claim",
            "trade",
            "series",
            "note",
            "note_number",
            "ask",
            "outbox",
            "ledger_head"
        ]
    );
    assert_eq!(SETTLE_UI_PATH, &SETTLE_WA_PATH[1..], "UI drops only step 0");
    assert_eq!(CARRY_UI_PATH, &CARRY_WA_PATH[1..], "UI drops only step 0");
    assert_eq!(SETTLE_WA_PATH[0], ("msg_claim", StepMode::ForUpdate));
    assert_eq!(SETTLE_WA_PATH[1], ("trade", StepMode::ForUpdate));
    assert_eq!(
        SETTLE_WA_PATH.last(),
        Some(&("ledger_head", StepMode::Append))
    );
    assert_eq!(
        CARRY_WA_PATH.last(),
        Some(&("ledger_head", StepMode::Append))
    );
}

#[test]
fn carry_settle_ask_no_ask_row_lock_on_any_path() {
    for path in [
        SETTLE_WA_PATH,
        SETTLE_UI_PATH,
        CARRY_WA_PATH,
        CARRY_UI_PATH,
        ASK_OPEN_PATH,
    ] {
        assert!(
            !path.contains(&("ask", StepMode::ForUpdate)),
            "no FOR UPDATE on ask: {path:?}"
        );
    }
    for path in [CARRY_WA_PATH, CARRY_UI_PATH] {
        for slot in ["series", "note", "note_number", "outbox"] {
            assert!(
                path.iter().all(|(s, _)| *s != slot),
                "carry has no {slot} step"
            );
        }
    }
}
