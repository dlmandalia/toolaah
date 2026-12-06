//! U2.56 FR-162 settlement events: the `SHORT_PRICE_DIFF` and `SHORT_CARRY_FWD` builders
//! (04-lld/10-delta-v053-txn.md §6; 11-delta-v057-data.md §4). Every test name starts with
//! `extra_short_settlement_`, so `cargo test -p toolaah-delivery -- extra_short_settlement` selects
//! them all.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use toolaah_delivery::extra_short_settlement::{
    ACTION, EXTRA_BILLED, OBJECT_TYPE, SHORT_CARRY_FWD, SHORT_PRICE_DIFF, short_carry_fwd_event,
    short_price_diff_event,
};
use toolaah_ports::{ErrorCode, Source, UtcTime, WriteCtx};
use toolaah_types::{Money, Qty, TradeId, Version};

const MIGRATION_0212: &str =
    include_str!("../../../../contracts/sql/0212_extra_short_settlement_event.sql");
const MIGRATION_0218: &str =
    include_str!("../../../../contracts/sql/0218_extra_short_settlement_q2_net.sql");

const AT: UtcTime = UtcTime::from_unix_micros(1_764_000_000_000_000);

fn wa_ctx() -> WriteCtx {
    let mut ctx = WriteCtx::new(Source::Wa, "919800000001");
    ctx.msg_id = Some("wamid.1".into());
    ctx
}

#[test]
fn extra_short_settlement_price_diff_exact_after() {
    let ev = short_price_diff_event(
        AT,
        &wa_ctx(),
        TradeId::new(42),
        Version::new(3),
        Money::from_paise(9_050_000),
        Qty::from_e4(20_000),
        "deliverer_pays",
    )
    .unwrap();
    assert_eq!(
        ev.after.as_deref(),
        Some(
            r#"{"kind":"SHORT_PRICE_DIFF","rate_paise":9050000,"short_qty_e4":20000,"sign_rule":"deliverer_pays"}"#
        )
    );
    assert_eq!(ev.before, None);
    assert_eq!(ev.action, "extra_short_settlement");
    assert_eq!(ev.object_type, "trade");
    assert_eq!(ev.object_id, "42");
    assert_eq!(ev.version, Version::new(3));
    assert_eq!(ev.at, AT);
    assert_eq!(ev.source, Source::Wa);
    assert_eq!(ev.actor, "919800000001");
    assert_eq!(ev.msg_id.as_deref(), Some("wamid.1"));
}

#[test]
fn extra_short_settlement_carry_fwd_exact_after() {
    let ev = short_carry_fwd_event(
        AT,
        &WriteCtx::new(Source::Ui, "ui"),
        TradeId::new(7),
        Version::new(1),
        Qty::from_e4(12_500),
    )
    .unwrap();
    assert_eq!(
        ev.after.as_deref(),
        Some(r#"{"kind":"SHORT_CARRY_FWD","short_qty_e4":12500}"#)
    );
    assert_eq!(ev.action, ACTION);
    assert_eq!(ev.object_type, OBJECT_TYPE);
    assert_eq!(ev.object_id, "7");
    assert_eq!(ev.source, Source::Ui);
    assert_eq!(ev.actor, "ui");
    assert_eq!(ev.msg_id, None);
}

#[test]
fn extra_short_settlement_constants() {
    assert_eq!(ACTION, "extra_short_settlement");
    assert_eq!(OBJECT_TYPE, "trade");
    assert_eq!(EXTRA_BILLED, "EXTRA_BILLED");
    assert_eq!(SHORT_CARRY_FWD, "SHORT_CARRY_FWD");
    assert_eq!(SHORT_PRICE_DIFF, "SHORT_PRICE_DIFF");
}

#[test]
fn extra_short_settlement_kinds_match_0212_trigger_literals() {
    for lit in [
        format!("'{ACTION}'"),
        format!("'{EXTRA_BILLED}'"),
        format!("'{SHORT_CARRY_FWD}'"),
        format!("'{SHORT_PRICE_DIFF}'"),
    ] {
        assert!(MIGRATION_0212.contains(&lit), "0212 lacks {lit}");
    }
    assert!(MIGRATION_0212.contains(&format!("WHEN (NEW.action = '{ACTION}')")));
}

#[test]
fn extra_short_settlement_price_diff_rejects_bad_inputs() {
    let build = |rate: i64, qty: i64, rule: &str| {
        short_price_diff_event(
            AT,
            &wa_ctx(),
            TradeId::new(42),
            Version::new(3),
            Money::from_paise(rate),
            Qty::from_e4(qty),
            rule,
        )
    };
    assert_eq!(
        build(0, 20_000, "deliverer_pays").unwrap_err().code,
        ErrorCode::Validation
    );
    assert_eq!(
        build(9_050_000, 0, "deliverer_pays").unwrap_err().code,
        ErrorCode::Validation
    );
    assert_eq!(
        build(9_050_000, 20_000, "").unwrap_err().code,
        ErrorCode::Validation
    );
    assert_eq!(
        build(9_050_000, 20_000, "x\",\"rate_paise\":1")
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
}

#[test]
fn extra_short_settlement_carry_fwd_rejects_non_positive_qty() {
    let r = short_carry_fwd_event(
        AT,
        &wa_ctx(),
        TradeId::new(7),
        Version::new(1),
        Qty::from_e4(0),
    );
    assert_eq!(r.unwrap_err().code, ErrorCode::Validation);
}

#[test]
fn extra_short_settlement_0218_replaces_guard_with_net_q2() {
    assert_eq!(
        MIGRATION_0218
            .matches("CREATE OR REPLACE FUNCTION event_extra_short_settlement_guard()")
            .count(),
        1
    );
    for lit in [
        "net_kind = 'NET_EXTRA'",
        "status = 'ISSUED'",
        "toolaah:fr162_net_extra_billed_fields",
        "toolaah:fr162_net_extra_billed_line",
        "SECURITY DEFINER SET search_path FROM CURRENT",
    ] {
        assert!(MIGRATION_0218.contains(lit), "0218 lacks {lit}");
    }
}

#[test]
fn extra_short_settlement_0218_keeps_0212_messages() {
    for lit in [
        "toolaah:fr162_object",
        "toolaah:fr162_kind",
        "toolaah:fr162_extra_billed_fields",
        "toolaah:fr162_extra_billed_line",
        "toolaah:fr162_short_price_diff_fields",
        "toolaah:fr162_short_carry_fwd_fields",
    ] {
        assert!(MIGRATION_0218.contains(lit), "0218 lacks {lit}");
    }
    // The 0212 RAISE lines are carried over unchanged.
    for line in MIGRATION_0212
        .lines()
        .filter(|l| l.trim_start().starts_with("RAISE EXCEPTION"))
    {
        assert!(MIGRATION_0218.contains(line), "0218 lacks {line}");
    }
}

#[test]
fn extra_short_settlement_0218_leaves_trigger_and_index() {
    for lit in ["CREATE TRIGGER", "DROP TRIGGER", "CREATE INDEX"] {
        assert!(!MIGRATION_0218.contains(lit), "0218 has {lit}");
    }
}
