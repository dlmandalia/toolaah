//! AT-FR-80-a: DELIVERED only on physical release, not on DO sent or invoiced (02-prd FR-80).

use toolaah_delivery::handover::AllocState;
use toolaah_ports::ErrorCode;
use toolaah_types::TradeId;

use crate::fake::{Fake, Status};
use crate::{HANDOVER_DATE, aid, assert_code, block_on, ctx, err};

#[test]
fn handover_at_fr_80_a() {
    let trade = TradeId::new(1);

    // DO sent: both rows COMMITTED.
    let sent = Fake::default();
    sent.add_trade(trade, 2_000);
    sent.add_row(aid(1), trade, AllocState::Committed, 1_200);
    sent.add_row(aid(2), trade, AllocState::Committed, 800);
    assert_ne!(sent.status(trade), Status::Delivered);

    // Invoiced: both rows BILLED.
    let fake = Fake::default();
    fake.add_trade(trade, 2_000);
    fake.add_row(aid(1), trade, AllocState::Billed, 1_200);
    fake.add_row(aid(2), trade, AllocState::Billed, 800);
    assert_ne!(fake.status(trade), Status::Delivered);
    assert_eq!(fake.status(trade), Status::Open);

    let core = fake.handover();

    // A failed handover leaves the status unchanged.
    fake.state().release_err = Some(err(ErrorCode::Internal));
    assert_code(
        block_on(core.handover(&ctx(), vec![aid(1)], HANDOVER_DATE)),
        ErrorCode::Internal,
    );
    assert_eq!(fake.status(trade), Status::Open);

    block_on(core.handover(&ctx(), vec![aid(1)], HANDOVER_DATE)).unwrap();
    assert_eq!(fake.status(trade), Status::PartDelivered);

    fake.state().release_err = Some(err(ErrorCode::VersionStale));
    assert_code(
        block_on(core.handover(&ctx(), vec![aid(2)], HANDOVER_DATE)),
        ErrorCode::VersionStale,
    );
    assert_eq!(fake.status(trade), Status::PartDelivered);

    block_on(core.handover(&ctx(), vec![aid(2)], HANDOVER_DATE)).unwrap();
    assert_eq!(fake.status(trade), Status::Delivered);
}
