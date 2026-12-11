use toolaah_do::issue::{DO_NUMBER_DEFAULT_FORMAT_KEY, DO_NUMBER_FORMAT_KEY, NumberState};
use toolaah_ports::{DocRef, Error, ErrorCode};
use toolaah_types::{DocId, Version};

use crate::{FakeStore, Issuer, assert_zero, block_on, body, ctx, t, world};

fn pack(issuer: &Issuer, ids: &[i64]) -> Result<DocRef, Error> {
    let ids = ids.iter().map(|id| t(*id)).collect();
    block_on(issuer.pack(&ctx(), body(ids)))
}

/// A logic type with trade 1 on invoice 77 and nothing written yet.
fn seeded() -> (Issuer, FakeStore, crate::FakeSettings) {
    let (issuer, store, settings) = world();
    store.trade(1, "GST/26-27/77");
    (issuer, store, settings)
}

/// A world holding DO 77 issued at version 1, with the call log cleared.
fn issued() -> (Issuer, FakeStore, DocRef) {
    let (issuer, store, _) = seeded();
    let r = pack(&issuer, &[1]).unwrap();
    store.reset();
    (issuer, store, r)
}

#[test]
fn issue_errors_typed_zero_writes() {
    // Body: empty trades, duplicate trade.
    let (issuer, store, _) = seeded();
    assert_zero(
        &store,
        &pack(&issuer, &[]).unwrap_err(),
        ErrorCode::Validation,
    );
    assert_zero(
        &store,
        &pack(&issuer, &[1, 1]).unwrap_err(),
        ErrorCode::Validation,
    );
    assert!(store.calls().is_empty());

    // Both format keys missing: the NotFound is returned.
    let (issuer, store, settings) = seeded();
    settings.lock().values.clear();
    assert_zero(
        &store,
        &pack(&issuer, &[1]).unwrap_err(),
        ErrorCode::NotFound,
    );
    assert_eq!(
        settings.gets(),
        [DO_NUMBER_FORMAT_KEY, DO_NUMBER_DEFAULT_FORMAT_KEY]
    );
    assert!(store.calls().is_empty());

    // Any other Settings error is returned unchanged.
    let (issuer, store, settings) = seeded();
    let busy = Error::new(ErrorCode::Busy, "settings busy");
    settings.lock().fail = Some(busy.clone());
    let err = pack(&issuer, &[1]).unwrap_err();
    assert_eq!(err, busy);
    assert_zero(&store, &err, ErrorCode::Busy);
    assert_eq!(settings.gets(), [DO_NUMBER_FORMAT_KEY]);

    // Bad format values.
    for raw in [
        "{inv_no}",
        "\"",
        "\"DO-{inv_no}",
        "\"a\\\"{inv_no}\"",
        "\"a\"{inv_no}\"",
        "\"DO\"",
        "\"\"",
        "\"{foo}\"",
        "\"{inv_no\"",
        "\"inv_no}\"",
        "\"{inv_no}}\"",
        "\"}{inv_no}\"",
    ] {
        let (issuer, store, settings) = seeded();
        settings
            .lock()
            .values
            .insert(DO_NUMBER_FORMAT_KEY.to_string(), raw.to_string());
        let err = pack(&issuer, &[1]).unwrap_err();
        assert_zero(&store, &err, ErrorCode::Validation);
        assert!(!store.calls().contains(&"insert"), "{raw}");
    }

    // Invoice number without trailing digits under {inv_no}.
    let (issuer, store, _) = world();
    store.trade(1, "GST/26-27/A");
    assert_zero(
        &store,
        &pack(&issuer, &[1]).unwrap_err(),
        ErrorCode::Validation,
    );

    // Empty result: {inv} on an empty invoice number.
    let (issuer, store, settings) = world();
    store.trade(1, "");
    settings.put(DO_NUMBER_FORMAT_KEY, "{inv}");
    assert_zero(
        &store,
        &pack(&issuer, &[1]).unwrap_err(),
        ErrorCode::Validation,
    );

    // No linked invoice: rule 6 blocks on the facts read under the lock (CR-094).
    let (issuer, store, _) = seeded();
    store.lock().invoices.clear();
    assert_zero(
        &store,
        &pack(&issuer, &[1]).unwrap_err(),
        ErrorCode::BlockedDo,
    );
    assert_eq!(store.calls(), ["open_pack", "facts"]);

    // Unknown trade: the facts lack it.
    let (issuer, store, _) = seeded();
    assert_zero(
        &store,
        &pack(&issuer, &[1, 99]).unwrap_err(),
        ErrorCode::NotFound,
    );
    assert_eq!(store.calls(), ["open_pack", "facts"]);

    // A store read error is returned unchanged, with no later store call.
    for op in [
        "open_pack",
        "facts",
        "replay",
        "invoice_no",
        "trade_terms",
        "number_state",
    ] {
        let (issuer, store, _) = seeded();
        let e = Error::new(ErrorCode::RetryExhausted, op);
        store.lock().fail = Some((op, e.clone()));
        let err = pack(&issuer, &[1]).unwrap_err();
        assert_eq!(err, e);
        assert_zero(&store, &err, ErrorCode::RetryExhausted);
        assert_eq!(store.calls().last(), Some(&op));
    }
    let (issuer, store, r) = issued();
    let e = Error::new(ErrorCode::Deadline, "current_do");
    store.lock().fail = Some(("current_do", e.clone()));
    let err = block_on(issuer.reissue(&ctx(), r.id, r.version)).unwrap_err();
    assert_eq!(err, e);
    assert_zero(&store, &err, ErrorCode::Deadline);
    assert_eq!(store.calls(), ["current_do"]);
    let e = Error::new(ErrorCode::Deadline, "number_state");
    store.lock().fail = Some(("number_state", e.clone()));
    let err = block_on(issuer.reissue(&ctx(), r.id, r.version)).unwrap_err();
    assert_eq!(err, e);
    assert_zero(&store, &err, ErrorCode::Deadline);
    let e = Error::new(ErrorCode::Deadline, "issued_do_for_trade");
    store.lock().fail = Some(("issued_do_for_trade", e.clone()));
    assert_eq!(block_on(issuer.ensure_issued_do(t(1))).unwrap_err(), e);
    assert_eq!(store.writes(), 0);

    // Number already issued, number already burned.
    for state in [NumberState::Issued, NumberState::Burned] {
        let (issuer, store, _) = seeded();
        store.lock().numbers.insert("77".to_string(), state);
        let err = pack(&issuer, &[1]).unwrap_err();
        assert_zero(&store, &err, ErrorCode::SeriesConflict);
        assert_eq!(store.calls().last(), Some(&"number_state"));
    }

    // Reissue with an unknown DO.
    let (issuer, store, _) = issued();
    let err = block_on(issuer.reissue(&ctx(), DocId::new(404), Version::INITIAL)).unwrap_err();
    assert_zero(&store, &err, ErrorCode::NotFound);

    // Stale expected version.
    let (issuer, store, r) = issued();
    let err = block_on(issuer.reissue(&ctx(), r.id, Version::new(7))).unwrap_err();
    assert_zero(&store, &err, ErrorCode::VersionStale);
    assert_eq!(store.calls(), ["current_do"]);

    // Revision at u32::MAX.
    let (issuer, store, r) = issued();
    store.lock().docs[0].revision = u32::MAX;
    let err = block_on(issuer.reissue(&ctx(), r.id, r.version)).unwrap_err();
    assert_zero(&store, &err, ErrorCode::Internal);
    assert_eq!(store.calls(), ["current_do"]);

    // A failing write returns its error, with no retry and no further call.
    let (issuer, store, _) = seeded();
    let e = Error::new(ErrorCode::SeriesConflict, "unique clash");
    store.lock().fail = Some(("insert", e.clone()));
    let err = pack(&issuer, &[1]).unwrap_err();
    assert_eq!(err, e);
    assert_zero(&store, &err, ErrorCode::SeriesConflict);
    assert_eq!(store.calls().last(), Some(&"insert"));
    assert_eq!(store.calls().iter().filter(|c| **c == "insert").count(), 1);
    assert!(store.lock().docs.is_empty());

    let (issuer, store, r) = issued();
    let e = Error::new(ErrorCode::QuorumLost, "no standby");
    store.lock().fail = Some(("reissue_do", e.clone()));
    let err = block_on(issuer.reissue(&ctx(), r.id, r.version)).unwrap_err();
    assert_eq!(err, e);
    assert_zero(&store, &err, ErrorCode::QuorumLost);
    assert_eq!(store.calls(), ["current_do", "number_state", "reissue_do"]);
    assert_eq!(store.doc(r.id).number, "77");
}
