//! `create` happy path with the `TradeService::create` port types (03-hld-modules §2 M09).

use std::sync::{Arc, Mutex};

use toolaah_ports::{Error, PriceState, PricingType, ReallotState, Side, Source, Trade};
use toolaah_types::Version;

use crate::{REF, T1, block_on, body, creator, ctx, store_capturing};

#[test]
fn create_implements_port_against_mock() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let req = body(Side::Sell, PricingType::SpotUsd);
    let svc = creator(store_capturing(&seen));
    let got: Result<Trade, Error> = block_on(svc.create(&ctx(Source::Wa), req.clone()));
    let trade = got.unwrap();

    assert_eq!(trade.id, T1);
    assert_eq!(trade.r#ref, REF);
    assert_eq!(trade.version, Version::INITIAL);
    assert_eq!(trade.reallot_state, ReallotState::Pending);
    assert_eq!(
        trade,
        Trade::new(
            T1,
            REF,
            Version::INITIAL,
            ReallotState::Pending,
            req.clone()
        )
    );

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].body, req);
    assert_eq!(seen[0].price_state, PriceState::OpenPriced);
}
