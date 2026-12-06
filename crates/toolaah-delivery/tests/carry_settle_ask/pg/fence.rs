//! The WA carry pick's step 0 `msg_claim` fence through a real sqlx `Tx` (issue #635): the current
//! attempt passes and the carry commits; a stale attempt is `CLAIM_LEASE_LOST` with zero writes.

use toolaah_delivery::carry_settle_ask::{PickChannel, ShortPickError};
use toolaah_delivery::extra_short_settlement::SHORT_CARRY_FWD;
use toolaah_ports::ErrorCode;
use toolaah_types::{AskId, TradeId};

use super::support::{ask_row, claim_state, seed, test_db};
use crate::{PENDING, req_for};

const KEY: &str = "wa:msg-635";

/// Current attempt: `Idem::claim` gives attempt 1, the seeded row's attempt. The fence passes, the
/// ask is ANSWERED `carry`, the claim is DONE and one `SHORT_CARRY_FWD` is appended.
#[tokio::test]
async fn carry_settle_ask_pg_wa_carry_current_attempt_passes_fence() {
    let Some(db) = test_db("fence_current").await else {
        return;
    };
    let (trade, ask) = seed(&db.pool, PENDING, KEY).await;
    let mut req = req_for(KEY, PickChannel::Wa, AskId::new(ask));
    req.trade_id = TradeId::new(trade);

    let r = db.picks(1).carry(&req).await;

    assert!(r.is_ok(), "current attempt must pass the fence: {r:?}");
    assert_eq!(
        ask_row(&db.pool, ask).await,
        ("ANSWERED".to_owned(), Some("carry".to_owned()))
    );
    assert_eq!(claim_state(&db.pool, KEY).await, "DONE");
    let afters = db.ledger.afters();
    assert_eq!(afters.len(), 1, "one event: {afters:?}");
    assert!(
        afters[0].contains(&format!("\"kind\":\"{SHORT_CARRY_FWD}\"")),
        "{afters:?}"
    );
    db.drop_schema().await;
}

/// Stale attempt: `Idem::claim` gives attempt 2 while the row holds 1. The fence refuses with
/// `CLAIM_LEASE_LOST` and nothing is written: ask OPEN, claim IN_PROGRESS, no event.
#[tokio::test]
async fn carry_settle_ask_pg_wa_carry_stale_attempt_is_lease_lost() {
    let Some(db) = test_db("fence_stale").await else {
        return;
    };
    let (trade, ask) = seed(&db.pool, PENDING, KEY).await;
    let mut req = req_for(KEY, PickChannel::Wa, AskId::new(ask));
    req.trade_id = TradeId::new(trade);

    let r = db.picks(2).carry(&req).await;

    match r {
        Err(ShortPickError::Port(e)) => assert_eq!(e.code, ErrorCode::ClaimLeaseLost, "{e:?}"),
        other => panic!("expected CLAIM_LEASE_LOST, got {other:?}"),
    }
    assert_eq!(ask_row(&db.pool, ask).await, ("OPEN".to_owned(), None));
    assert_eq!(claim_state(&db.pool, KEY).await, "IN_PROGRESS");
    assert!(db.ledger.afters().is_empty(), "no event on a refusal");
    db.drop_schema().await;
}
