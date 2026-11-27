//! AT-FR-79-a: `delivery_date` is the physical handover date, not the DO/invoice date (02-prd FR-79).

use toolaah_delivery::handover::AllocState;
use toolaah_types::{TradeId, Version};

use crate::fake::Fake;
use crate::{DO_DATE, HANDOVER_DATE, aid, block_on, ctx};

#[test]
fn handover_at_fr_79_a() {
    let fake = Fake::default();
    let trade = TradeId::new(1);
    fake.add_trade(trade, 2_000);
    fake.add_row(aid(1), trade, AllocState::Committed, 1_000);
    fake.add_row(aid(2), trade, AllocState::Billed, 1_000);
    assert_eq!(fake.row(aid(1)).delivery_date, DO_DATE);
    assert_eq!(fake.row(aid(2)).delivery_date, DO_DATE);
    assert_ne!(DO_DATE, HANDOVER_DATE);

    block_on(
        fake.handover()
            .handover(&ctx(), vec![aid(2), aid(1)], HANDOVER_DATE),
    )
    .unwrap();

    for id in [aid(1), aid(2)] {
        let row = fake.row(id);
        assert_eq!(row.delivery_date, HANDOVER_DATE, "{id:?}");
        assert_eq!(row.state, AllocState::Released, "{id:?}");
        assert_eq!(row.version, Version::new(2), "{id:?}");
    }
    let st = fake.state();
    assert_eq!(st.commits, 1);
    assert_eq!(st.release_calls.len(), 1);
    let sent = st.release_calls.first().unwrap();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|r| r.delivery_date == HANDOVER_DATE));
}
