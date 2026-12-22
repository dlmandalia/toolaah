//! Every rejection is a typed `Error`; blank input makes zero store writes and store errors pass
//! through unchanged (04-lld/00-error-codes §1).

use toolaah_party::contacts::ContactId;
use toolaah_ports::{Error, ErrorCode};

use crate::{MockStore, P1, assert_err, block_on, core, ctx, new_contact, store_no_writes};

#[test]
fn contacts_add_blank_fields_validation_zero_writes() {
    let mut store = store_no_writes();
    store.expect_list_contacts().never();
    store.expect_get_contact().never();
    let err = block_on(core(store).add(&ctx(), P1, new_contact("  ", "", " \t"))).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("number", "blank")));
    assert_err(&err, ErrorCode::Validation, Some(("nickname", "blank")));
    assert_err(
        &err,
        ErrorCode::Validation,
        Some(("source_msg_id", "blank")),
    );
    assert_eq!(err.fields.len(), 3);
}

#[test]
fn contacts_add_one_blank_field_names_only_it() {
    let err =
        block_on(core(store_no_writes()).add(&ctx(), P1, new_contact("919800000001", "USHA", " ")))
            .unwrap_err();
    assert_err(
        &err,
        ErrorCode::Validation,
        Some(("source_msg_id", "blank")),
    );
    assert_eq!(err.fields.len(), 1);
}

#[test]
fn contacts_add_invalid_number_format_zero_writes() {
    for raw in ["9198", "91980000000a", "+", "9198000000000001"] {
        let mut store = store_no_writes();
        store.expect_list_contacts().never();
        store.expect_get_contact().never();
        let err = block_on(core(store).add(&ctx(), P1, new_contact(raw, "USHA", "m"))).unwrap_err();
        assert_err(&err, ErrorCode::Validation, Some(("number", "format")));
        assert_eq!(err.fields.len(), 1, "{raw}: {err:?}");
    }
}

#[test]
fn contacts_add_invalid_number_reported_with_other_blank_fields() {
    let err = block_on(core(store_no_writes()).add(&ctx(), P1, new_contact("9198", "", " ")))
        .unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("number", "format")));
    assert_err(&err, ErrorCode::Validation, Some(("nickname", "blank")));
    assert_err(
        &err,
        ErrorCode::Validation,
        Some(("source_msg_id", "blank")),
    );
    assert_eq!(err.fields.len(), 3);
}

#[test]
fn contacts_add_blank_number_is_blank_only() {
    let err = block_on(core(store_no_writes()).add(&ctx(), P1, new_contact(" ", "USHA", "m")))
        .unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("number", "blank")));
    assert_eq!(err.fields.len(), 1, "{err:?}");
}

#[test]
fn contacts_set_nickname_blank_validation_zero_writes() {
    let mut store = store_no_writes();
    store.expect_get_contact().never();
    let err = block_on(core(store).set_nickname(&ctx(), P1, ContactId::new(1), "  ".to_owned()))
        .unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("nickname", "blank")));
}

#[test]
fn contacts_store_errors_pass_through() {
    let boom = || Error::new(ErrorCode::Internal, "db down");

    let mut store = MockStore::new();
    store
        .expect_insert_contact()
        .returning(move |_, _| Err(boom()));
    let err = block_on(core(store).add(&ctx(), P1, new_contact("919800000001", "USHA", "m")))
        .unwrap_err();
    assert_eq!(err, boom());

    let mut store = MockStore::new();
    store.expect_list_contacts().returning(move |_| Err(boom()));
    assert_eq!(block_on(core(store).list(P1)).unwrap_err(), boom());

    let mut store = MockStore::new();
    store
        .expect_update_nickname()
        .returning(move |_, _, _| Err(boom()));
    store
        .expect_get_contact()
        .returning(move |_, _| Err(boom()));
    let err = block_on(core(store).set_nickname(&ctx(), P1, ContactId::new(1), "x".to_owned()))
        .unwrap_err();
    assert_eq!(err, boom());

    let mut store = MockStore::new();
    store
        .expect_delete_contact()
        .returning(move |_, _| Err(boom()));
    let err = block_on(core(store).remove(&ctx(), P1, ContactId::new(1))).unwrap_err();
    assert_eq!(err, boom());
}
