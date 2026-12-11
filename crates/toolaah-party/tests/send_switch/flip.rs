//! A flip bumps `version`; a set to the current value is not a flip and writes nothing
//! (04-lld/06-delta-v032-data §1).

use toolaah_party::party_service::CondWrite;
use toolaah_party::send_switch::SendSwitch;
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::Version;

use crate::{MockStore, P1, assert_code, block_on, core, ctx, reads, row};

/// Store holding `current` that expects exactly one `update_switch(expected, want)`.
fn update_once(current: SendSwitch, want: SendSwitch, result: CondWrite) -> MockStore {
    let mut store = MockStore::new();
    store.expect_insert_switch().never();
    store
        .expect_get_switch()
        .returning(move |_| Ok(Some(current)));
    store
        .expect_update_switch()
        .withf(move |expected, sw| *expected == current.version && *sw == want)
        .times(1)
        .returning(move |_, _| Ok(result));
    store
}

#[test]
fn send_switch_flip_bumps_version() {
    // Missing row (OFF v1) to ON: inserted at v2.
    let mut store = MockStore::new();
    store.expect_update_switch().never();
    store.expect_get_switch().returning(|_| Ok(None));
    store
        .expect_insert_switch()
        .withf(|sw| *sw == row(true, 2))
        .times(1)
        .returning(|_| Ok(CondWrite::Applied));
    assert_eq!(
        block_on(core(store).set(&ctx(), P1, true)).unwrap(),
        row(true, 2)
    );

    // Stored OFF v1 to ON: v2.
    let store = update_once(row(false, 1), row(true, 2), CondWrite::Applied);
    assert_eq!(
        block_on(core(store).set(&ctx(), P1, true)).unwrap(),
        row(true, 2)
    );

    // ON v2 to OFF: v3.
    let store = update_once(row(true, 2), row(false, 3), CondWrite::Applied);
    assert_eq!(
        block_on(core(store).set(&ctx(), P1, false)).unwrap(),
        row(false, 3)
    );

    // Set to the current value: no write, version unchanged.
    let sw = block_on(core(reads(Some(row(true, 2)))).set(&ctx(), P1, true)).unwrap();
    assert_eq!(sw, row(true, 2));
    let sw = block_on(core(reads(Some(row(false, 3)))).set(&ctx(), P1, false)).unwrap();
    assert_eq!(sw, row(false, 3));

    // Stale update: VERSION_STALE.
    let store = update_once(row(false, 3), row(true, 4), CondWrite::Stale);
    let err = block_on(core(store).set(&ctx(), P1, true)).unwrap_err();
    assert_code(&err, ErrorCode::VersionStale);
}

#[test]
fn send_switch_insert_stale_is_version_stale() {
    let mut store = MockStore::new();
    store.expect_update_switch().never();
    store.expect_get_switch().returning(|_| Ok(None));
    store
        .expect_insert_switch()
        .times(1)
        .returning(|_| Ok(CondWrite::Stale));
    let err = block_on(core(store).set(&ctx(), P1, true)).unwrap_err();
    assert_code(&err, ErrorCode::VersionStale);
}

#[test]
fn send_switch_version_overflow_is_internal() {
    let current = SendSwitch {
        party_id: P1,
        send_on: false,
        version: Version::new(i32::MAX),
    };
    let err = block_on(core(reads(Some(current))).set(&ctx(), P1, true)).unwrap_err();
    assert_code(&err, ErrorCode::Internal);
}

#[test]
fn send_switch_set_store_errors_pass_through() {
    let boom = || Error::new(ErrorCode::Internal, "db down");

    let mut store = MockStore::new();
    store.expect_insert_switch().never();
    store.expect_update_switch().never();
    store.expect_get_switch().returning(move |_| Err(boom()));
    assert_eq!(
        block_on(core(store).set(&ctx(), P1, true)).unwrap_err(),
        boom()
    );

    let mut store = MockStore::new();
    store.expect_insert_switch().never();
    store
        .expect_get_switch()
        .returning(|_| Ok(Some(row(false, 1))));
    store
        .expect_update_switch()
        .returning(move |_, _| Err(boom()));
    assert_eq!(
        block_on(core(store).set(&ctx(), P1, true)).unwrap_err(),
        boom()
    );
}
