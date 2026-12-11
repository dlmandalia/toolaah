//! U2.47 takeover of `handoff/booking_post` from U2.44 (L4; 04-lld/08-delta-v042-layout.md): the
//! entries U2.44's choke calls for a `booking_post` row. Classify-fail parks the row HELD_UNPOSTED
//! and retires the outbox row; a successful handoff leases the row for 10 s from
//! `clock_timestamp()` and reports `lease_remaining_ms`. The SQL lives in
//! `booking_post/txn/classify_fail.rs`, so the lock-order and no-net-IO lints cover it. Each entry is
//! one BEGIN .. COMMIT; on `Err` nothing is written.
//!
//! `src/handoff/mod.rs` (U2.44) does not declare this module on the base, so it is included from
//! `src/booking_post/mod.rs` by `#[path]` (evidence/U2.47/defects.md).

use toolaah_clock::UtcTime;
use toolaah_types::OutboxId;

use super::txn::classify_fail;
use super::{BookingPostId, BookingPostStore, BpResult};

/// A handed booking row's lease.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handed {
    pub claim_until: UtcTime,
    /// `claim_until - clock_timestamp()` when the pull response is built.
    pub lease_remaining_ms: u64,
}

/// Classify-fail of `outbox_id` in its own txn.
pub async fn on_classify_fail<S: BookingPostStore>(
    store: &S,
    outbox_id: OutboxId,
) -> BpResult<BookingPostId> {
    let mut tx = store.begin().await?;
    let id = classify_fail::run(store, &mut tx, outbox_id).await?;
    store.commit(tx).await?;
    Ok(id)
}

/// The 10 s lease of a handed booking row in its own txn, then `lease_remaining_ms`.
pub async fn on_handed<S: BookingPostStore>(store: &S, outbox_id: OutboxId) -> BpResult<Handed> {
    let mut tx = store.begin().await?;
    let claim_until = classify_fail::lease(store, &mut tx, outbox_id).await?;
    store.commit(tx).await?;
    Ok(Handed {
        claim_until,
        lease_remaining_ms: classify_fail::lease_remaining_ms(store, claim_until),
    })
}
