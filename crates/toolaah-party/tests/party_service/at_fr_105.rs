//! AT-FR-105-a: a trade uses exactly one GST company of the party (02-prd FR-105).

use toolaah_ports::ErrorCode;
use toolaah_types::Version;

use crate::{LE_LINK, LE_OTHER, LE_OWN, P1, assert_err, block_on, core, record, store_no_writes};

#[test]
fn party_service_at_fr_105_a() {
    // One GST company, no pick: that company.
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[]))));
    let got = block_on(core(store).trade_gst_co(P1, None));
    assert_eq!(got, Ok(LE_OWN));

    // A link that repeats the own company still counts once.
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[LE_OWN]))));
    let got = block_on(core(store).trade_gst_co(P1, None));
    assert_eq!(got, Ok(LE_OWN));

    // Pick that belongs to the party: the pick.
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[LE_LINK]))));
    let got = block_on(core(store).trade_gst_co(P1, Some(LE_LINK)));
    assert_eq!(got, Ok(LE_LINK));

    // 2 GSTins, no pick: rejected, zero writes (store_no_writes sets `.never()`).
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[LE_LINK]))));
    let err = block_on(core(store).trade_gst_co(P1, None)).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some("legal_entity_id"));
    assert_eq!(err.ask_id, None);

    // Pick that is not the party's: rejected.
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[LE_LINK]))));
    let err = block_on(core(store).trade_gst_co(P1, Some(LE_OTHER))).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some("legal_entity_id"));

    // Unknown party id: NOT_FOUND.
    let mut store = store_no_writes();
    store.expect_get_party().returning(|_| Ok(None));
    let err = block_on(core(store).trade_gst_co(P1, None)).unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
}
