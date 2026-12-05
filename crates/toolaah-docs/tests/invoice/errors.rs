//! `InvoiceError` codes and names (04-lld/00-error-codes-2.md) and the store-outcome mapping.

use toolaah_docs::invoice::{InvoiceError, StoreError};
use toolaah_ports::{Error, ErrorCode};

#[test]
fn invoice_error_codes_match_annex() {
    let cases = [
        (InvoiceError::State("x"), 2019, "INVOICE_STATE", Some(409)),
        (InvoiceError::Check("x"), 2020, "INVOICE_CHECK", Some(400)),
        (
            InvoiceError::BindTokenStale,
            2023,
            "BIND_TOKEN_STALE",
            Some(409),
        ),
        (
            InvoiceError::GuardTripped {
                rule: "adjust_append".to_owned(),
            },
            2024,
            "INVOICE_QUERY_GUARD_TRIPPED",
            Some(409),
        ),
        (
            InvoiceError::MsgClaimRequired,
            2025,
            "MSG_CLAIM_REQUIRED",
            Some(409),
        ),
    ];
    for (e, code, name, http) in cases {
        assert_eq!((e.code(), e.name(), e.http()), (code, name, http), "{e:?}");
    }
}

#[test]
fn invoice_error_store_mapping() {
    let map = InvoiceError::from_store;
    assert_eq!(map(StoreError::Unique).code(), 2019);
    assert_eq!(map(StoreError::Check).code(), 2020);
    assert_eq!(
        map(StoreError::Raise {
            rule: "inv_transition".to_owned()
        })
        .code(),
        2020
    );
    for rule in [
        "adjust_append",
        "note_adjusted",
        "note_adj_ref",
        "inv_no_del",
    ] {
        let e = map(StoreError::Raise {
            rule: rule.to_owned(),
        });
        assert_eq!(
            e,
            InvoiceError::GuardTripped {
                rule: rule.to_owned()
            }
        );
        assert_eq!(e.code(), 2024);
    }
    let busy = Error::new(ErrorCode::Busy, "lock_timeout");
    let e = map(StoreError::Port(busy.clone()));
    assert_eq!(e, InvoiceError::Port(busy));
    assert_eq!((e.code(), e.name(), e.http()), (3004, "BUSY", None));
}
