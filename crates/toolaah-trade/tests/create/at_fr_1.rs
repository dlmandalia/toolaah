//! AT-FR-1-a: a create is one store insert carrying the WA / UI source and message id;
//! `system` is not a business write source.

use std::sync::{Arc, Mutex};

use toolaah_ports::{ErrorCode, PricingType, Side, Source};

use crate::{MockStore, assert_err, block_on, body, creator, ctx, store_capturing};

#[test]
fn create_at_fr_1_a() {
    for source in [Source::Wa, Source::Ui] {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let c = ctx(source);
        block_on(
            creator(store_capturing(&seen)).create(&c, body(Side::Buy, PricingType::Outright)),
        )
        .unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].source, source);
        assert_eq!(seen[0].src_msg_id, c.msg_id);
    }

    let mut store = MockStore::new();
    store.expect_insert().never();
    let err = block_on(
        creator(store).create(&ctx(Source::System), body(Side::Buy, PricingType::Outright)),
    )
    .unwrap_err();
    assert_err(&err, ErrorCode::Validation, "source");
}
