//! No transport field, target, payload or cause text reaches `Debug` or an error.

use toolaah_ports::{Error, ErrorCode, VaultPack};
use toolaah_types::VaultId;
use toolaah_vault::delivery::{Delivery, PackSender};
use toolaah_vault::senders::{EmailSender, OutboxMethod, OutboxSender, VaultSender};

use crate::routing::{Vaults, vault};
use crate::{Fail, FakeMail, FakeStore, SECRET, block_on, docs, request};

const TARGET: &str = "TARGET-MARK@vault.example";

fn assert_clean(text: &str, what: &str) {
    assert!(!text.contains(SECRET), "{what} leaks the secret: {text}");
    assert!(
        !text.contains("TARGET-MARK"),
        "{what} leaks the target: {text}"
    );
}

fn assert_err_clean(err: &Error, what: &str) {
    assert_clean(&err.to_string(), what);
    assert_clean(&format!("{err:?}"), what);
}

fn senders(mail: FakeMail, store: &FakeStore) -> [VaultSender<FakeMail>; 3] {
    [VaultSender::email(mail), store.whatsapp(), store.manual()]
}

#[test]
fn debug_prints_only_the_method() {
    let store = FakeStore::new();
    let names = ["Email", "Whatsapp", "Manual"];
    for (sender, name) in senders(FakeMail::new(), &store).iter().zip(names) {
        let text = format!("{sender:?}");
        assert_clean(&text, name);
        assert!(text.contains(name), "{text}");
    }
    assert_eq!(
        format!("{:?}", EmailSender::new(FakeMail::new())),
        "EmailSender"
    );
    for method in [OutboxMethod::Whatsapp, OutboxMethod::Manual] {
        let text = format!(
            "{:?}",
            OutboxSender::new(store.db(), store.outbox(), method)
        );
        assert_eq!(text, format!("OutboxSender {{ method: {method:?} }}"));
    }
    assert!(
        format!("{:?}", FakeMail::new()).contains(SECRET),
        "the marker is live"
    );
}

#[test]
fn errors_carry_no_secret_or_target() {
    let fail = Fail {
        tx: None,
        enqueue: Some(ErrorCode::Busy),
        commit: None,
    };
    for fail in [
        fail,
        Fail {
            tx: Some(ErrorCode::Busy),
            ..Fail::default()
        },
        Fail {
            commit: Some(ErrorCode::Busy),
            ..Fail::default()
        },
    ] {
        let store = FakeStore::failing(fail);
        for sender in senders(FakeMail::failing(ErrorCode::Busy), &store) {
            match block_on(sender.send(request(1, TARGET, &[1]))) {
                Ok(()) => panic!("{sender:?}: expected an error"),
                Err(err) => assert_err_clean(&err, &format!("{sender:?} send")),
            }
        }
    }
}

#[test]
fn delivery_errors_carry_no_secret_or_target() {
    let store = FakeStore::failing(Fail {
        enqueue: Some(ErrorCode::Busy),
        ..Fail::default()
    });
    let delivery = Delivery::new(
        Vaults(vec![
            vault(1, "email", Some(TARGET), None),
            vault(2, "whatsapp", None, Some(TARGET)),
            vault(3, "manual", None, Some(TARGET)),
        ]),
        VaultSender::email(FakeMail::failing(ErrorCode::Busy)),
        store.whatsapp(),
        store.manual(),
    );
    for id in [1, 2, 3] {
        match block_on(delivery.deliver(VaultPack::new(VaultId::new(id), docs(&[1])))) {
            Ok(receipt) => panic!("vault {id}: expected an error, got {receipt:?}"),
            Err(err) => assert_err_clean(&err, &format!("deliver vault {id}")),
        }
    }
}
