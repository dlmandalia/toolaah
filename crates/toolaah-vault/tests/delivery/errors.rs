//! Every failure returns a typed error before any send; only a failed send has made a call.

use toolaah_ports::{Error, ErrorCode};
use toolaah_vault::delivery::VaultRecord;

use crate::{FakeLookup, FakeSender, Rig, block_on, pack, vault};

fn deliver_err(rig: &Rig, vault_id: i64, ids: &[i64]) -> Error {
    match block_on(rig.delivery.deliver(pack(vault_id, ids))) {
        Ok(receipt) => panic!("vault {vault_id}: expected an error, got {receipt:?}"),
        Err(err) => err,
    }
}

/// Asserts a `VALIDATION` error with one field on `path` and no send.
fn assert_validation(record: VaultRecord, path: &str) {
    let rig = Rig::new(FakeLookup::with(std::slice::from_ref(&record)));
    let err = deliver_err(&rig, record.id.get(), &[1, 2]);
    assert_eq!(err.code, ErrorCode::Validation, "{record:?}");
    assert_eq!(
        err.fields
            .iter()
            .map(|f| f.path.as_ref())
            .collect::<Vec<_>>(),
        vec![path],
        "{record:?}"
    );
    assert_eq!(rig.lookup.calls().len(), 1, "{record:?}");
    assert_eq!(rig.sends(), 0, "{record:?}: nothing is sent");
}

#[test]
fn delivery_errors_typed_zero_writes() {
    // Empty pack: no lookup, no send.
    let rig = Rig::new(FakeLookup::with(&[vault(
        1,
        Some("email"),
        Some("a@vault.example"),
        None,
    )]));
    let err = deliver_err(&rig, 1, &[]);
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(
        err.fields
            .iter()
            .map(|f| f.path.as_ref())
            .collect::<Vec<_>>(),
        vec!["docs"]
    );
    assert!(rig.lookup.calls().is_empty(), "empty pack makes no lookup");
    assert_eq!(rig.sends(), 0);

    // Unknown vault id.
    let rig = Rig::new(FakeLookup::with(&[vault(
        1,
        Some("email"),
        Some("a@vault.example"),
        None,
    )]));
    let err = deliver_err(&rig, 99, &[1]);
    assert_eq!(err.code, ErrorCode::NotFound);
    assert_eq!(rig.sends(), 0);

    // Inactive vault.
    let mut inactive = vault(2, Some("email"), Some("a@vault.example"), None);
    inactive.active = false;
    assert_validation(inactive, "vault.active");

    // NULL and unknown method text, matched exactly.
    assert_validation(
        vault(3, None, Some("a@vault.example"), Some("chat")),
        "vault.delivery_method",
    );
    for text in ["fax", "Email", " email", "email ", "WHATSAPP", ""] {
        assert_validation(
            vault(4, Some(text), Some("a@vault.example"), Some("chat")),
            "vault.delivery_method",
        );
    }

    // Missing or blank target for the method.
    assert_validation(
        vault(5, Some("email"), None, Some("chat")),
        "vault.method_cfg.to",
    );
    assert_validation(
        vault(6, Some("email"), Some(" \t "), Some("chat")),
        "vault.method_cfg.to",
    );
    assert_validation(
        vault(7, Some("whatsapp"), Some("a@vault.example"), None),
        "vault.method_cfg.chat",
    );
    assert_validation(
        vault(8, Some("manual"), Some("a@vault.example"), None),
        "vault.method_cfg.chat",
    );
    assert_validation(
        vault(9, Some("manual"), None, Some("  ")),
        "vault.method_cfg.chat",
    );

    // Lookup fails: INTERNAL, keeping the cause, no send.
    let rig = Rig::new(FakeLookup::failing());
    let err = deliver_err(&rig, 1, &[1]);
    assert_eq!(err.code, ErrorCode::Internal);
    assert!(
        err.detail.contains("BUSY") && err.detail.contains("db down"),
        "{}",
        err.detail
    );
    assert_eq!(rig.sends(), 0);

    // Sender fails: INTERNAL after exactly one call.
    let lookup = FakeLookup::with(&[vault(10, Some("email"), Some("a@vault.example"), None)]);
    let rig = Rig::with_senders(
        lookup,
        FakeSender::failing(),
        FakeSender::default(),
        FakeSender::default(),
    );
    let err = deliver_err(&rig, 10, &[1, 2]);
    assert_eq!(err.code, ErrorCode::Internal);
    assert!(
        err.detail.contains("BUSY") && err.detail.contains("smtp refused"),
        "{}",
        err.detail
    );
    assert_eq!(rig.email.calls().len(), 1);
    assert_eq!(rig.sends(), 1);
}
