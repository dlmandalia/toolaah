//! Every rejection is a typed `Error` with zero store writes (04-lld/00-error-codes §1, §2).

use toolaah_party::party_service::CondWrite;
use toolaah_ports::{Error, ErrorCode, PartyCreate, PartyPatch, PartyRole, Source, WriteCtx};
use toolaah_types::{LegalEntityId, Version};

use crate::{
    LE_LINK, LE_OTHER, LE_OWN, MockStore, P1, assert_err, block_on, core, record, store_no_writes,
};

fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Wa, "919876543210")
}

fn body() -> PartyCreate {
    let mut body = PartyCreate::new("ACME", "Acme Bullion", LE_OWN);
    body.roles = vec![PartyRole::Client];
    body
}

/// No-write store whose reads see party `P1` at v1 with `links`, known entities `LE_*`, and free codes.
fn reads(links: &'static [LegalEntityId]) -> MockStore {
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(move |_| Ok(Some(record(Version::INITIAL, links))));
    store
        .expect_legal_entity_exists()
        .returning(|id: LegalEntityId| Ok(id == LE_OWN || id == LE_LINK || id == LE_OTHER));
    store.expect_code_in_use().returning(|_, _| Ok(false));
    store
}

fn create_err(store: MockStore, body: PartyCreate) -> Error {
    block_on(core(store).create(&ctx(), body)).unwrap_err()
}

fn edit_err(store: MockStore, expected: Version, patch: PartyPatch) -> Error {
    block_on(core(store).edit(&ctx(), P1, expected, patch)).unwrap_err()
}

fn gst_err(store: MockStore, expected: Version, le: LegalEntityId) -> Error {
    block_on(core(store).add_gst_co(&ctx(), P1, expected, le)).unwrap_err()
}

fn patch(f: impl FnOnce(&mut PartyPatch)) -> PartyPatch {
    let mut p = PartyPatch::default();
    f(&mut p);
    p
}

#[test]
fn party_service_errors_typed_zero_writes() {
    let v1 = Version::INITIAL;
    let v2 = Version::new(2);
    let unknown_le = LegalEntityId::new(99);

    // ---- create (R4) ----
    let mut b = body();
    b.code = "  ".into();
    assert_err(
        &create_err(reads(&[]), b),
        ErrorCode::Validation,
        Some("code"),
    );
    let mut b = body();
    b.display_name = String::new();
    assert_err(
        &create_err(reads(&[]), b),
        ErrorCode::Validation,
        Some("display_name"),
    );
    let mut b = body();
    b.tds_rate_bp = Some(-1);
    assert_err(
        &create_err(reads(&[]), b),
        ErrorCode::Validation,
        Some("tds_rate_bp"),
    );
    let mut b = body();
    b.roles = vec![PartyRole::Client, PartyRole::Supplier, PartyRole::Client];
    assert_err(
        &create_err(reads(&[]), b),
        ErrorCode::Validation,
        Some("roles"),
    );
    let mut b = body();
    b.legal_entity_id = unknown_le;
    assert_err(
        &create_err(reads(&[]), b),
        ErrorCode::Validation,
        Some("legal_entity_id"),
    );
    let mut store = store_no_writes();
    store.expect_legal_entity_exists().returning(|_| Ok(true));
    store
        .expect_code_in_use()
        .withf(|code, exclude| code == "ACME" && exclude.is_none())
        .returning(|_, _| Ok(true));
    assert_err(
        &create_err(store, body()),
        ErrorCode::Validation,
        Some("code"),
    );

    // ---- edit (R5) ----
    let mut store = store_no_writes();
    store.expect_get_party().returning(|_| Ok(None));
    assert_err(
        &edit_err(store, v1, patch(|p| p.display_name = Some("X".into()))),
        ErrorCode::NotFound,
        None,
    );
    // Stale is checked before the fields, so a bad patch at a stale version is VERSION_STALE.
    assert_err(
        &edit_err(reads(&[]), v2, patch(|p| p.code = Some(String::new()))),
        ErrorCode::VersionStale,
        None,
    );
    let e = edit_err(reads(&[]), v1, PartyPatch::default());
    assert_err(&e, ErrorCode::Validation, None);
    assert!(!e.fields.is_empty(), "{e:?}");
    assert_err(
        &edit_err(reads(&[]), v1, patch(|p| p.code = Some(" ".into()))),
        ErrorCode::Validation,
        Some("code"),
    );
    assert_err(
        &edit_err(
            reads(&[]),
            v1,
            patch(|p| p.display_name = Some(String::new())),
        ),
        ErrorCode::Validation,
        Some("display_name"),
    );
    assert_err(
        &edit_err(reads(&[]), v1, patch(|p| p.tds_rate_bp = Some(-5))),
        ErrorCode::Validation,
        Some("tds_rate_bp"),
    );
    assert_err(
        &edit_err(
            reads(&[]),
            v1,
            patch(|p| p.roles = Some(vec![PartyRole::Supplier, PartyRole::Supplier])),
        ),
        ErrorCode::Validation,
        Some("roles"),
    );
    assert_err(
        &edit_err(
            reads(&[]),
            v1,
            patch(|p| p.legal_entity_id = Some(unknown_le)),
        ),
        ErrorCode::Validation,
        Some("legal_entity_id"),
    );
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[]))));
    store
        .expect_code_in_use()
        .withf(|code, exclude| code == "TAKEN" && *exclude == Some(P1))
        .returning(|_, _| Ok(true));
    assert_err(
        &edit_err(store, v1, patch(|p| p.code = Some("TAKEN".into()))),
        ErrorCode::Validation,
        Some("code"),
    );
    // Version overflow on `next()`: INTERNAL, no write.
    let max = Version::new(i32::MAX);
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(move |_| Ok(Some(record(max, &[]))));
    assert_err(
        &edit_err(store, max, patch(|p| p.display_name = Some("X".into()))),
        ErrorCode::Internal,
        None,
    );
    // The conditional update reports stale: VERSION_STALE; its one call wrote nothing.
    let mut store = MockStore::new();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[]))));
    store
        .expect_update_party()
        .times(1)
        .returning(|_, _| Ok(CondWrite::Stale));
    store.expect_insert_party().never();
    store.expect_insert_gst_co().never();
    assert_err(
        &edit_err(store, v1, patch(|p| p.display_name = Some("X".into()))),
        ErrorCode::VersionStale,
        None,
    );

    // ---- add_gst_co (R6) ----
    let mut store = store_no_writes();
    store.expect_get_party().returning(|_| Ok(None));
    assert_err(&gst_err(store, v1, LE_LINK), ErrorCode::NotFound, None);
    assert_err(
        &gst_err(reads(&[]), v2, unknown_le),
        ErrorCode::VersionStale,
        None,
    );
    assert_err(
        &gst_err(reads(&[]), v1, unknown_le),
        ErrorCode::Validation,
        Some("legal_entity_id"),
    );
    assert_err(
        &gst_err(reads(&[]), v1, LE_OWN),
        ErrorCode::Validation,
        Some("legal_entity_id"),
    );
    assert_err(
        &gst_err(reads(&[LE_LINK]), v1, LE_LINK),
        ErrorCode::Validation,
        Some("legal_entity_id"),
    );
    let mut store = store_no_writes();
    store
        .expect_get_party()
        .returning(move |_| Ok(Some(record(max, &[]))));
    store.expect_legal_entity_exists().returning(|_| Ok(true));
    assert_err(&gst_err(store, max, LE_LINK), ErrorCode::Internal, None);
    let mut store = MockStore::new();
    store
        .expect_get_party()
        .returning(|_| Ok(Some(record(Version::INITIAL, &[]))));
    store.expect_legal_entity_exists().returning(|_| Ok(true));
    store
        .expect_insert_gst_co()
        .times(1)
        .returning(|_, _, _, _| Ok(CondWrite::Stale));
    store.expect_insert_party().never();
    store.expect_update_party().never();
    assert_err(&gst_err(store, v1, LE_LINK), ErrorCode::VersionStale, None);

    // ---- FR-105 resolver (R7) ----
    let e = block_on(core(reads(&[LE_LINK])).trade_gst_co(P1, None)).unwrap_err();
    assert_err(&e, ErrorCode::Validation, Some("legal_entity_id"));
    let e = block_on(core(reads(&[LE_LINK])).trade_gst_co(P1, Some(LE_OTHER))).unwrap_err();
    assert_err(&e, ErrorCode::Validation, Some("legal_entity_id"));
    let mut store = store_no_writes();
    store.expect_get_party().returning(|_| Ok(None));
    let e = block_on(core(store).trade_gst_co(P1, None)).unwrap_err();
    assert_err(&e, ErrorCode::NotFound, None);

    // ---- store errors come back unchanged, with no further store calls (R9) ----
    let busy = Error::new(ErrorCode::Busy, "permit full");
    let mut store = store_no_writes();
    let b2 = busy.clone();
    store
        .expect_get_party()
        .times(1)
        .returning(move |_| Err(b2.clone()));
    store.expect_legal_entity_exists().never();
    store.expect_code_in_use().never();
    assert_eq!(
        edit_err(store, v1, patch(|p| p.display_name = Some("X".into()))),
        busy
    );
    let mut store = store_no_writes();
    let b2 = busy.clone();
    store
        .expect_get_party()
        .times(1)
        .returning(move |_| Err(b2.clone()));
    store.expect_legal_entity_exists().never();
    assert_eq!(gst_err(store, v1, LE_LINK), busy);
    let mut store = store_no_writes();
    let b2 = busy.clone();
    store
        .expect_legal_entity_exists()
        .times(1)
        .returning(move |_| Err(b2.clone()));
    store.expect_code_in_use().never();
    assert_eq!(create_err(store, body()), busy);
    // A failing write: its error is returned as is and nothing else is called after it.
    let held = Error::new(ErrorCode::Held, "commit not confirmed");
    let mut store = MockStore::new();
    store.expect_legal_entity_exists().returning(|_| Ok(true));
    store.expect_code_in_use().returning(|_, _| Ok(false));
    let h2 = held.clone();
    store
        .expect_insert_party()
        .times(1)
        .returning(move |_| Err(h2.clone()));
    store.expect_get_party().never();
    store.expect_update_party().never();
    store.expect_insert_gst_co().never();
    assert_eq!(create_err(store, body()), held);
}
