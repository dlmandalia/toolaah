//! The escalate txn: CAS OPEN -> ESCALATED, the required banner (T9 at COMMIT), one live
//! `query_escalate` outbox row, one FR-2 event, NFR-17 second tap, 2021, 3001/3006, lock order.

use toolaah_asks::query_escalate::{
    AskState, Banner, EscalateOutcome, EscalateStore, Escalation, LockMode, QeOutboxRow,
    is_guard_tripped,
};
use toolaah_ports::{Error, ErrorCode, Source};
use toolaah_types::OutboxId;

use crate::{FakeTx, T0, aid, assert_f8, block_on, log_of, rig};

fn escalated(out: EscalateOutcome) -> Escalation {
    match out {
        EscalateOutcome::Escalated(e) => e,
        other => panic!("not escalated: {other:?}"),
    }
}

fn ok_tx() -> Box<dyn toolaah_ports::Tx> {
    Box::new(FakeTx { result: Ok(()) })
}

#[test]
fn query_escalate_cas_open_to_escalated_banner_at_commit() {
    let r = rig();
    let out = escalated(block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap());
    assert_eq!(
        out,
        Escalation {
            ask_id: aid(1),
            state: AskState::Escalated,
            banner: Banner {
                ask_id: aid(1),
                at: T0,
                actor: "dipen".to_string(),
            },
            outbox_id: OutboxId::new(1),
        }
    );
    assert_eq!(r.store.ask(aid(1)), Some(AskState::Escalated));
    assert_eq!(r.store.banners(), vec![out.banner.clone()]);
    assert_eq!(
        r.store.outbox(),
        vec![QeOutboxRow {
            id: OutboxId::new(1),
            ask_id: aid(1),
            dest_class: "dipen_admin",
            state: "NEW",
            allowlist_version: None,
            claim_until: None,
            auto_attempts: 0,
        }]
    );
    let events = r.store.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].action, "ask.escalated");
    assert_eq!(events[0].actor, "dipen");
    assert_eq!(events[0].source, Source::Ui);
    assert_eq!(events[0].object_id, "1");
    assert!(
        events[0]
            .after
            .as_deref()
            .unwrap()
            .contains(r#""actor":"dipen""#)
    );
    assert!(
        events[0]
            .after
            .as_deref()
            .unwrap()
            .contains(r#""state":"ESCALATED""#)
    );
}

#[test]
fn query_escalate_missing_banner_fails_commit() {
    // The banner insert fails: the whole txn is an error with 0 writes.
    let r = rig();
    r.store.fail_banner_insert();
    let err = block_on(r.escalate.escalate(aid(1), "dipen", Source::Wa)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    assert_eq!(r.store.ask(aid(1)), Some(AskState::Open));
    assert!(r.store.outbox().is_empty());
    assert!(r.store.banners().is_empty());
    assert!(r.store.events().is_empty());

    // T9 at COMMIT: a staged outbox row with no banner fails the commit and publishes nothing.
    let r = rig();
    let mut tx = r.store.begin(ok_tx());
    block_on(r.store.lock_ask(&mut tx, aid(1))).unwrap();
    assert!(block_on(r.store.cas_escalate(&mut tx, aid(1))).unwrap());
    assert!(
        block_on(r.store.insert_outbox(&mut tx, aid(1)))
            .unwrap()
            .is_some()
    );
    let err = block_on(tx.commit()).unwrap_err();
    assert!(is_guard_tripped(&err), "{err:?}");
    assert_eq!(r.store.ask(aid(1)), Some(AskState::Open));
    assert!(r.store.outbox().is_empty());

    // T9 also needs the ask ESCALATED in the same txn.
    let mut tx = r.store.begin(ok_tx());
    let banner = Banner {
        ask_id: aid(1),
        at: T0,
        actor: "dipen".to_string(),
    };
    block_on(r.store.insert_banner(&mut tx, banner)).unwrap();
    assert!(
        block_on(r.store.insert_outbox(&mut tx, aid(1)))
            .unwrap()
            .is_some()
    );
    let err = block_on(tx.commit()).unwrap_err();
    assert!(is_guard_tripped(&err), "{err:?}");
    assert!(r.store.banners().is_empty());
}

#[test]
fn query_escalate_second_tap_nfr17() {
    let r = rig();
    let first = block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap();
    r.store.clear_log();
    let second = block_on(r.escalate.escalate(aid(1), "clerk", Source::Wa)).unwrap();
    assert_eq!(first, second);
    assert_eq!(r.store.banners().len(), 1);
    assert_eq!(r.store.events().len(), 1);
    assert_eq!(r.store.outbox().len(), 1);
    assert!(
        log_of(&r.store)
            .iter()
            .all(|(_, mode, _)| matches!(mode, LockMode::Read | LockMode::ForUpdate)),
        "a second tap writes nothing: {:?}",
        log_of(&r.store)
    );
}

#[test]
fn query_escalate_not_open_2021() {
    let r = rig();
    r.store.seed_ask(aid(2), AskState::Answered);
    r.store.seed_ask(aid(3), AskState::Expired);
    for id in [2, 3] {
        let out = block_on(r.escalate.escalate(aid(id), "dipen", Source::Ui)).unwrap();
        assert_eq!(out, EscalateOutcome::NotOpen, "ask {id}");
    }
    assert_eq!(r.store.ask(aid(2)), Some(AskState::Answered));
    assert_eq!(r.store.ask(aid(3)), Some(AskState::Expired));
    assert!(r.store.banners().is_empty());
    assert!(r.store.outbox().is_empty());
    assert!(r.store.events().is_empty());

    let err = block_on(r.escalate.escalate(aid(9), "dipen", Source::Ui)).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[test]
fn query_escalate_unique_live_outbox() {
    // A live row already exists for an OPEN ask: escalate writes nothing and returns 2021.
    let r = rig();
    r.store.seed_outbox(aid(1));
    let out = block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap();
    assert_eq!(out, EscalateOutcome::NotOpen);
    assert_eq!(r.store.ask(aid(1)), Some(AskState::Open));
    assert!(r.store.banners().is_empty());
    assert!(r.store.events().is_empty());
    assert_eq!(r.store.outbox().len(), 1);

    // The store rejects a second live row per ask_id (uq_outbox_qe_live).
    let r = rig();
    let mut tx = r.store.begin(ok_tx());
    assert!(
        block_on(r.store.insert_outbox(&mut tx, aid(1)))
            .unwrap()
            .is_some()
    );
    assert_eq!(
        block_on(r.store.insert_outbox(&mut tx, aid(1))).unwrap(),
        None
    );
    drop(tx);

    // Escalate never produces a second live row.
    for _ in 0..3 {
        block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap();
    }
    let live = r
        .store
        .outbox()
        .iter()
        .filter(|row| row.ask_id == aid(1) && matches!(row.state, "NEW" | "CLAIMED"))
        .count();
    assert_eq!(live, 1);
}

#[test]
fn query_escalate_3001_3006() {
    // 3001 from Db::tx: nothing runs.
    let r = rig();
    r.db.fail_tx(Error::new(ErrorCode::QuorumLost, "no standby"));
    let err = block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap_err();
    assert_eq!(err.code, ErrorCode::QuorumLost);
    assert!(r.store.lock_log().is_empty());
    assert_eq!(r.store.ask(aid(1)), Some(AskState::Open));

    // 3006 from commit: nothing is published; the same-key retry redoes the whole txn.
    r.db.fail_next_commit(Error::new(ErrorCode::Held, "commit wait"));
    let err = block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap_err();
    assert_eq!(err.code, ErrorCode::Held);
    assert_eq!(r.store.ask(aid(1)), Some(AskState::Open));
    assert!(r.store.banners().is_empty());
    assert!(r.store.outbox().is_empty());
    assert!(r.store.events().is_empty());

    r.store.clear_log();
    let out = escalated(block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap());
    assert_eq!(out.state, AskState::Escalated);
    assert!(
        log_of(&r.store)
            .iter()
            .any(|(t, m, _)| *t == "banner" && *m == LockMode::Insert),
        "the retry inserts the banner again"
    );
    assert_eq!(r.store.banners().len(), 1);
    assert_eq!(r.store.outbox().len(), 1);
    assert_eq!(r.store.events().len(), 1);
}

#[test]
fn query_escalate_lock_order() {
    let r = rig();
    block_on(r.escalate.escalate(aid(1), "dipen", Source::Ui)).unwrap();
    assert_eq!(
        log_of(&r.store),
        vec![
            ("ask", LockMode::ForUpdate, "1".to_string()),
            ("banner", LockMode::Insert, "1".to_string()),
            ("outbox", LockMode::Insert, "1".to_string()),
            (
                "ledger_head",
                LockMode::LedgerHead,
                "ask.escalated".to_string()
            ),
        ]
    );
    assert_f8(&r.store.lock_log());
}
