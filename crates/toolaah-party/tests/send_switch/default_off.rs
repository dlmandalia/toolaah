//! FR-132 / B2: the per-party switch is OFF by default and is never turned ON automatically; reads
//! fail closed (04-lld/06-delta-v032-data §1).

use toolaah_party::send_switch::SendSwitch;
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::Version;

use crate::{MockStore, P1, block_on, core, ctx, reads, row, store_no_writes};

#[test]
fn party_send_switch_default_off_never_auto_on() {
    // No row: OFF at version 1, may_send false.
    let sw = block_on(core(reads(None)).get(P1)).unwrap();
    assert_eq!(sw, SendSwitch::default_for(P1));
    assert!(!sw.send_on);
    assert_eq!(sw.version, Version::INITIAL);
    assert!(!block_on(core(reads(None)).may_send(P1)));

    // set(false) on a missing row writes nothing.
    let sw = block_on(core(reads(None)).set(&ctx(), P1, false)).unwrap();
    assert_eq!(sw, SendSwitch::default_for(P1));

    // A store read error fails closed.
    let mut store = store_no_writes();
    store
        .expect_get_switch()
        .returning(|_| Err(Error::new(ErrorCode::Internal, "db down")));
    assert!(!block_on(core(store).may_send(P1)));

    // insert/update are .never(): get and may_send on missing and OFF rows never write.
    for r in [None, Some(row(false, 1)), Some(row(false, 3))] {
        let store = reads(r);
        let c = core(store);
        assert!(!block_on(c.get(P1)).unwrap().send_on);
        assert!(!block_on(c.may_send(P1)));
    }
}

#[test]
fn send_switch_default_for_is_off_v1() {
    let sw = SendSwitch::default_for(P1);
    assert_eq!(sw.party_id, P1);
    assert!(!sw.send_on);
    assert_eq!(sw.version, Version::INITIAL);
}

#[test]
fn send_switch_may_send_true_only_for_on_row() {
    assert!(block_on(core(reads(Some(row(true, 2)))).may_send(P1)));
    assert!(!block_on(core(reads(Some(row(false, 2)))).may_send(P1)));
}

#[test]
fn send_switch_get_store_error_passes_through() {
    let mut store = MockStore::new();
    store
        .expect_get_switch()
        .returning(|_| Err(Error::new(ErrorCode::Internal, "db down")));
    let err = block_on(core(store).get(P1)).unwrap_err();
    assert_eq!(err, Error::new(ErrorCode::Internal, "db down"));
}
