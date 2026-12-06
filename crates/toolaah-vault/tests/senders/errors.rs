//! Failures keep the cause's code under a fixed detail; nothing is committed on a failed step.

use toolaah_ports::{Error, ErrorCode, VaultPack};
use toolaah_types::VaultId;
use toolaah_vault::delivery::PackSender;
use toolaah_vault::senders::VaultSender;

use crate::routing::Rig;
use crate::{Fail, FakeMail, FakeStore, block_on, docs, request};

fn send_err(sender: &VaultSender<FakeMail>) -> Error {
    match block_on(sender.send(request(9, "chat@g.us", &[1, 2]))) {
        Ok(()) => panic!("{sender:?}: expected an error"),
        Err(err) => err,
    }
}

fn deliver_err(rig: &Rig, vault: i64) -> Error {
    match block_on(
        rig.delivery
            .deliver(VaultPack::new(VaultId::new(vault), docs(&[1]))),
    ) {
        Ok(receipt) => panic!("vault {vault}: expected an error, got {receipt:?}"),
        Err(err) => err,
    }
}

#[test]
fn outbox_tx_failure() {
    for manual in [false, true] {
        let store = FakeStore::failing(Fail {
            tx: Some(ErrorCode::Busy),
            ..Fail::default()
        });
        let sender = if manual {
            store.manual()
        } else {
            store.whatsapp()
        };
        let err = send_err(&sender);
        assert_eq!(err.code, ErrorCode::Busy);
        assert_eq!(err.detail, "vault outbox: failed");
        let log = store.log();
        assert_eq!(log.txs, 1);
        assert!(log.enqueues.is_empty());
        assert_eq!(log.commits, 0);
    }
}

#[test]
fn outbox_enqueue_failure_never_commits() {
    for manual in [false, true] {
        let store = FakeStore::failing(Fail {
            enqueue: Some(ErrorCode::RetryExhausted),
            ..Fail::default()
        });
        let sender = if manual {
            store.manual()
        } else {
            store.whatsapp()
        };
        let err = send_err(&sender);
        assert_eq!(err.code, ErrorCode::RetryExhausted);
        assert_eq!(err.detail, "vault outbox: failed");
        let log = store.log();
        assert_eq!(log.enqueues.len(), 1, "one attempt, no retry");
        assert_eq!(log.commits, 0, "commit never called");
        assert_eq!(log.rollbacks, 1, "the txn is dropped, so it rolls back");
    }
}

#[test]
fn outbox_commit_failure() {
    for manual in [false, true] {
        let store = FakeStore::failing(Fail {
            commit: Some(ErrorCode::QuorumLost),
            ..Fail::default()
        });
        let sender = if manual {
            store.manual()
        } else {
            store.whatsapp()
        };
        let err = send_err(&sender);
        assert_eq!(err.code, ErrorCode::QuorumLost);
        assert_eq!(err.detail, "vault outbox: failed");
        let log = store.log();
        assert_eq!(log.txs, 1);
        assert_eq!(log.commits, 1, "one attempt, no retry");
    }
}

#[test]
fn email_failure() {
    let mail = FakeMail::failing(ErrorCode::Busy);
    let err = send_err(&VaultSender::email(mail.clone()));
    assert_eq!(err.code, ErrorCode::Busy);
    assert_eq!(err.detail, "vault mail: failed");
    assert_eq!(mail.calls().len(), 1, "one attempt, no retry");
}

#[test]
fn failures_through_delivery_are_internal() {
    let rig = Rig::new(
        FakeMail::failing(ErrorCode::Busy),
        FakeStore::failing(Fail {
            enqueue: Some(ErrorCode::Busy),
            ..Fail::default()
        }),
        FakeStore::failing(Fail {
            tx: Some(ErrorCode::Busy),
            ..Fail::default()
        }),
    );
    for (vault, detail) in [
        (1, "vault mail: failed"),
        (2, "vault outbox: failed"),
        (3, "vault outbox: failed"),
    ] {
        let err = deliver_err(&rig, vault);
        assert_eq!(err.code, ErrorCode::Internal, "vault {vault}");
        assert!(err.detail.contains(detail), "vault {vault}: {}", err.detail);
    }

    let rig = Rig::new(
        FakeMail::new(),
        FakeStore::failing(Fail {
            commit: Some(ErrorCode::Busy),
            ..Fail::default()
        }),
        FakeStore::new(),
    );
    assert_eq!(deliver_err(&rig, 2).code, ErrorCode::Internal);
}
