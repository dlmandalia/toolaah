//! Req 16: every `net_ask` F8 path is ascending against `contracts/sql/lock_order.txt`, and each run
//! records its slots in the published order (criterion 16, 17).

use toolaah_delivery::net_ask::{
    FIX_LINK_PATH, FIX_SETTLE_PATH, FIX_STORE_PATH, NetPickKind, PICK_CARRY_UI_PATH,
    PICK_CARRY_WA_PATH, PICK_PRICE_DIFF_UI_PATH, PICK_PRICE_DIFF_WA_PATH, PickChannel, StepMode,
};

use crate::*;

const LOCK_ORDER: &str = include_str!("../../../../contracts/sql/lock_order.txt");

type Path = &'static [(&'static str, StepMode)];

const PATHS: &[(&str, Path)] = &[
    ("FIX_LINK_PATH", FIX_LINK_PATH),
    ("FIX_STORE_PATH", FIX_STORE_PATH),
    ("FIX_SETTLE_PATH", FIX_SETTLE_PATH),
    ("PICK_CARRY_WA_PATH", PICK_CARRY_WA_PATH),
    ("PICK_CARRY_UI_PATH", PICK_CARRY_UI_PATH),
    ("PICK_PRICE_DIFF_WA_PATH", PICK_PRICE_DIFF_WA_PATH),
    ("PICK_PRICE_DIFF_UI_PATH", PICK_PRICE_DIFF_UI_PATH),
];

fn rank(slot: &str) -> usize {
    LOCK_ORDER
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .position(|l| l == slot)
        .unwrap_or_else(|| panic!("{slot} is not in lock_order.txt"))
}

/// The lock-taking steps: a later UPDATE of a slot the path already holds FOR UPDATE takes no new
/// lock (the settle stamp on the member rows of step 1), so it is not a lock-order step.
fn lock_steps(path: Path) -> Vec<(&'static str, StepMode)> {
    let mut held = Vec::new();
    let mut out = Vec::new();
    let mut prev = None;
    for &(slot, mode) in path {
        let revisit = mode == StepMode::Update && held.contains(&slot) && prev != Some(slot);
        prev = Some(slot);
        if revisit {
            continue;
        }
        if mode == StepMode::ForUpdate {
            held.push(slot);
        }
        out.push((slot, mode));
    }
    out
}

#[test]
fn net_ask_paths_ascending_against_lock_order() {
    assert!(rank("trade") < rank("delivery_net"));
    for slot in [
        "doc",
        "doc_version",
        "invoice",
        "series",
        "note",
        "note_number",
        "ask",
    ] {
        assert!(
            rank("delivery_net") < rank(slot),
            "delivery_net before {slot}"
        );
    }
    for (name, path) in PATHS {
        let ranks: Vec<usize> = lock_steps(path).iter().map(|(s, _)| rank(s)).collect();
        assert!(
            ranks.windows(2).all(|w| w[0] <= w[1]),
            "{name} is not ascending: {path:?}"
        );
        let first_net = path.iter().position(|s| s.0 == "delivery_net").unwrap();
        let last_trade_lock = path
            .iter()
            .rposition(|s| *s == ("trade", StepMode::ForUpdate))
            .unwrap();
        assert!(
            last_trade_lock < first_net,
            "{name}: trade before delivery_net"
        );
        for (i, (slot, _)) in path.iter().enumerate() {
            if ["doc", "doc_version", "invoice", "series", "ask"].contains(slot) {
                assert!(first_net < i, "{name}: delivery_net before {slot}");
            }
        }
        assert!(
            !path.contains(&("ask", StepMode::ForUpdate)),
            "{name}: no FOR UPDATE on ask"
        );
    }
    // The only exempt step is the settle stamp on the held member rows.
    assert_eq!(lock_steps(FIX_SETTLE_PATH).len(), FIX_SETTLE_PATH.len() - 1);
    for (name, path) in PATHS {
        if *name != "FIX_SETTLE_PATH" {
            assert_eq!(lock_steps(path).len(), path.len(), "{name}");
        }
    }
    assert_eq!(PICK_CARRY_UI_PATH, &PICK_CARRY_WA_PATH[1..]);
    assert_eq!(PICK_PRICE_DIFF_UI_PATH, &PICK_PRICE_DIFF_WA_PATH[1..]);
    for path in [
        FIX_LINK_PATH,
        FIX_STORE_PATH,
        FIX_SETTLE_PATH,
        PICK_CARRY_WA_PATH,
    ] {
        assert_eq!(path[0], ("msg_claim", StepMode::ForUpdate));
    }
    // The pick takes no net FOR UPDATE: its CAS takes the row lock.
    for path in [PICK_CARRY_WA_PATH, PICK_PRICE_DIFF_WA_PATH] {
        assert!(!path.contains(&("delivery_net", StepMode::ForUpdate)));
    }
}

/// `got` is `want` with some steps skipped, never reordered.
fn assert_subsequence(name: &str, got: &[(&'static str, StepMode)], want: Path) {
    let mut it = want.iter();
    for step in got {
        assert!(
            it.any(|w| w == step),
            "{name}: recorded {got:?} does not follow {want:?}"
        );
    }
}

#[test]
fn net_ask_recorded_paths_follow_constants() {
    for mode in [BillMode::Line, BillMode::Note] {
        let fake = Fake::new(World::ef_linked());
        block_on(
            fake.asks_with(mode, SettleMode::Settled, true)
                .fix_reply(&fix_req("k")),
        )
        .unwrap();
        assert_subsequence("FIX_LINK_PATH", &slot_path(&fake), FIX_LINK_PATH);
    }

    let fake = Fake::new(World::ef());
    block_on(fake.asks().fix_reply(&fix_req("k"))).unwrap();
    assert_eq!(slot_path(&fake), FIX_STORE_PATH);

    let fake = Fake::new(World::pd());
    block_on(fake.asks().fix_reply(&fix_req("k"))).unwrap();
    assert_eq!(slot_path(&fake), FIX_SETTLE_PATH);

    for (channel, kind, path) in [
        (PickChannel::Wa, NetPickKind::Carry, PICK_CARRY_WA_PATH),
        (PickChannel::Ui, NetPickKind::Carry, PICK_CARRY_UI_PATH),
        (
            PickChannel::Wa,
            NetPickKind::PriceDiff,
            PICK_PRICE_DIFF_WA_PATH,
        ),
        (
            PickChannel::Ui,
            NetPickKind::PriceDiff,
            PICK_PRICE_DIFF_UI_PATH,
        ),
    ] {
        let fake = Fake::new(World::sp());
        block_on(fake.asks().pick(&pick_req("p", kind, channel))).unwrap();
        assert_eq!(slot_path(&fake), path, "{kind:?} {channel:?}");
    }
}

#[test]
fn net_ask_sources_have_no_float() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/net_ask");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for bad in ["f32", "f64", "as f"] {
            assert!(!text.contains(bad), "{} contains {bad}", path.display());
        }
        seen += 1;
    }
    assert!(seen >= 5);
}
