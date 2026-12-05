//! The `query_escalate` kind rule: `/fail` via `gowa_presend_class`, expiry and `/unknown` to
//! UNKNOWN, retry ask-then-outbox and max 3 then HELD, late ack, stale 2014, no clerk resend,
//! FR-150 dest class and the `tgenabled='O'` check (txn §5; data §1-§2 T7; api §1).

use std::time::Duration;

use toolaah_outbox::query_escalate::{
    AskState, DestClass, DestClassRejected, EnqueueFor, KindOutcome, LockMode, QeState, QeStore,
    RetryOutcome, TRIGGERS, check_triggers_enabled, dest_class_for, is_guard_tripped,
};
use toolaah_ports::ErrorCode;

use crate::handoff::claimed;
use crate::{OWNED_SRC, PRESEND, aid, assert_f8, at, log_of, oid, ok_tx, owned_sources, rig, row};

#[tokio::test]
async fn query_escalate_fail_only_via_presend_class() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::Claimed, 0));
    let before = r.row(1);

    for (class, definitive) in [("timeout", true), ("http_5xx", true), (PRESEND, false)] {
        let out = r.qe.fail(oid(1), class, definitive).await.unwrap();
        assert_eq!(out, KindOutcome::NotPresend, "{class} {definitive}");
        assert_eq!(r.row(1), before, "2018 writes nothing");
    }

    let first = r.qe.fail(oid(1), PRESEND, true).await.unwrap();
    assert_eq!(
        first,
        KindOutcome::Moved {
            id: oid(1),
            state: QeState::FailedPresend
        }
    );
    assert_eq!(r.state(1), QeState::FailedPresend);
    // NFR-17: an exact replay returns the first result with no write.
    r.store.clear_log();
    assert_eq!(r.qe.fail(oid(1), PRESEND, true).await.unwrap(), first);
    assert!(
        log_of(&r.store)
            .iter()
            .all(|(_, mode, _)| *mode != LockMode::Update)
    );
    // An unknown id is NOT_FOUND.
    let err = r.qe.fail(oid(9), PRESEND, true).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn query_escalate_expiry_unknown_never_new_or_dead() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::Claimed, 0));
    for (id, state) in [
        (2, QeState::New),
        (3, QeState::Held),
        (4, QeState::FailedPresend),
        (5, QeState::Unknown),
    ] {
        r.store.seed_ask(aid(id), AskState::Escalated);
        r.store.seed_row(row(id, id, state, 0));
    }
    r.store.seed_ask(aid(6), AskState::Escalated);
    let mut long = row(6, 6, QeState::Claimed, 0);
    long.claim_until = Some(at(Duration::from_secs(60)));
    r.store.seed_row(long);

    // At the lease end nothing expires: the sweep needs `claim_until < now`.
    r.advance(10);
    assert_eq!(r.qe.sweep_expired().await.unwrap(), Vec::new());
    r.advance(1);
    r.store.clear_log();
    assert_eq!(r.qe.sweep_expired().await.unwrap(), vec![oid(1)]);
    assert_eq!(
        log_of(&r.store),
        vec![
            ("outbox", LockMode::Read, "expired".to_string()),
            ("outbox", LockMode::ForUpdateSkipLocked, "1".to_string()),
            ("outbox", LockMode::Update, "1".to_string()),
        ]
    );
    assert_eq!(r.state(1), QeState::Unknown);
    assert_eq!(r.state(2), QeState::New);
    assert_eq!(r.state(3), QeState::Held);
    assert_eq!(r.state(4), QeState::FailedPresend);
    assert_eq!(r.state(5), QeState::Unknown);
    assert_eq!(r.state(6), QeState::Claimed);

    // `/unknown` moves a CLAIMED row to UNKNOWN; a replay returns the first result.
    let first = r.qe.unknown(oid(6)).await.unwrap();
    assert_eq!(
        first,
        KindOutcome::Moved {
            id: oid(6),
            state: QeState::Unknown
        }
    );
    assert_eq!(r.qe.unknown(oid(6)).await.unwrap(), first);
    assert_eq!(r.qe.sweep_expired().await.unwrap(), Vec::new());
    assert!(
        r.store
            .rows()
            .iter()
            .all(|row| row.id == oid(2) || row.state != QeState::New)
    );

    // The store models T7: no edge back to NEW, no NEW -> UNKNOWN, no CLAIMED without stamps.
    let mut tx = r.store.begin(ok_tx());
    for (id, to) in [(1, QeState::New), (2, QeState::Unknown), (4, QeState::New)] {
        let err = r
            .store
            .update_row(&mut tx, oid(id), to, None)
            .await
            .unwrap_err();
        assert!(is_guard_tripped(&err), "{id} -> {to:?}: {err:?}");
    }
    let err = r
        .store
        .update_row(&mut tx, oid(2), QeState::Claimed, None)
        .await
        .unwrap_err();
    assert!(is_guard_tripped(&err), "CLAIMED CHECK: {err:?}");
    drop(tx);
    assert_eq!(r.state(2), QeState::New);
}

#[tokio::test]
async fn query_escalate_retry_ask_then_outbox() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::FailedPresend, 0));
    r.store.clear_log();

    let out = r.qe.retry(aid(1)).await.unwrap();
    assert_eq!(out, RetryOutcome::Enqueued(oid(2)));
    assert_eq!(
        log_of(&r.store),
        vec![
            ("ask", LockMode::ForUpdate, "1".to_string()),
            ("outbox", LockMode::ForUpdate, "1".to_string()),
            ("outbox", LockMode::Insert, "2".to_string()),
        ]
    );
    assert_f8(&r.store.lock_log());
    let new = r.row(2);
    assert_eq!(new.state, QeState::New);
    assert_eq!(new.ask_id, aid(1));
    assert_eq!(new.dest_class, DestClass::DipenAdmin);
    assert_eq!(new.auto_attempts, 1);
    assert_eq!(
        (new.dest_jid, new.allowlist_version, new.claim_until),
        (None, None, None)
    );

    // Rows of the ask are locked ORDER BY id.
    r.store.seed_row(row(3, 1, QeState::FailedPresend, 1));
    r.store.clear_log();
    // Row 2 is NEW (live), so this retry is skipped after taking the locks in id order.
    assert_eq!(r.qe.retry(aid(1)).await.unwrap(), RetryOutcome::Skipped);
    let ids: Vec<String> = log_of(&r.store)
        .into_iter()
        .filter(|(t, m, _)| *t == "outbox" && *m == LockMode::ForUpdate)
        .map(|(_, _, row)| row)
        .collect();
    assert_eq!(ids, vec!["1", "2", "3"]);

    // An ask that is not ESCALATED is never retried; an unknown ask is NOT_FOUND.
    r.store.seed_ask(aid(7), AskState::Open);
    r.store.seed_row(row(70, 7, QeState::FailedPresend, 0));
    assert_eq!(r.qe.retry(aid(7)).await.unwrap(), RetryOutcome::Skipped);
    let err = r.qe.retry(aid(8)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn query_escalate_retry_max3_then_held() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::New, 0));

    let mut id = 1;
    for attempt in 0..3u32 {
        let out = r.handoff.handoff(oid(id)).await.unwrap();
        assert!(claimed(&out), "attempt {attempt}: {out:?}");
        assert_eq!(r.row(id).auto_attempts, attempt);
        let failed = r.qe.fail(oid(id), PRESEND, true).await.unwrap();
        if attempt < 2 {
            assert_eq!(
                failed,
                KindOutcome::Moved {
                    id: oid(id),
                    state: QeState::FailedPresend
                }
            );
            let RetryOutcome::Enqueued(next) = r.qe.retry(aid(1)).await.unwrap() else {
                panic!("attempt {attempt} not retried");
            };
            assert_eq!(r.row(next.get()).auto_attempts, attempt + 1);
            id = next.get();
        } else {
            // The third pre-send failure holds the ask's message.
            assert_eq!(
                failed,
                KindOutcome::Moved {
                    id: oid(id),
                    state: QeState::Held
                }
            );
        }
    }
    assert_eq!(r.qe.retry(aid(1)).await.unwrap(), RetryOutcome::Skipped);
    let states: Vec<(u32, QeState)> = r
        .store
        .rows()
        .iter()
        .map(|row| (row.auto_attempts, row.state))
        .collect();
    assert_eq!(
        states,
        vec![
            (0, QeState::FailedPresend),
            (1, QeState::FailedPresend),
            (2, QeState::Held),
        ]
    );
}

#[tokio::test]
async fn query_escalate_no_retry_while_lease_held() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::FailedPresend, 0));
    r.store.seed_row(row(2, 1, QeState::Claimed, 1));
    assert_eq!(r.qe.retry(aid(1)).await.unwrap(), RetryOutcome::Skipped);
    assert_eq!(r.store.rows().len(), 2);

    // A NEW row holds the claim slot too.
    r.store.seed_ask(aid(2), AskState::Escalated);
    r.store.seed_row(row(3, 2, QeState::FailedPresend, 0));
    r.store.seed_row(row(4, 2, QeState::New, 1));
    assert_eq!(r.qe.retry(aid(2)).await.unwrap(), RetryOutcome::Skipped);
    assert_eq!(r.store.rows().len(), 4);

    // The store models uq_outbox_qe_live: a second live row for one ask is rejected.
    let mut tx = r.store.begin(ok_tx());
    let err = r.store.insert_row(&mut tx, aid(1), 2).await.unwrap_err();
    assert!(is_guard_tripped(&err), "{err:?}");
}

#[tokio::test]
async fn query_escalate_late_ack_done_no_send() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::Claimed, 0));
    r.advance(11);
    assert_eq!(r.qe.sweep_expired().await.unwrap(), vec![oid(1)]);
    assert_eq!(r.state(1), QeState::Unknown);

    let done = KindOutcome::Moved {
        id: oid(1),
        state: QeState::Done,
    };
    assert_eq!(r.qe.ack(oid(1)).await.unwrap(), done);
    assert_eq!(r.qe.ack(oid(1)).await.unwrap(), done, "NFR-17 replay");
    assert_eq!(r.store.rows().len(), 1, "a late ack creates no row");
    assert_eq!(r.state(1), QeState::Done);

    // A normal ack moves CLAIMED -> DONE.
    r.store.seed_ask(aid(2), AskState::Escalated);
    r.store.seed_row(row(2, 2, QeState::Claimed, 0));
    assert_eq!(
        r.qe.ack(oid(2)).await.unwrap(),
        KindOutcome::Moved {
            id: oid(2),
            state: QeState::Done
        }
    );
    assert!(
        r.store
            .rows()
            .iter()
            .all(|row| !matches!(row.state, QeState::New | QeState::Claimed))
    );
}

#[tokio::test]
async fn query_escalate_stale_2014() {
    let r = rig();
    let cases = [
        (QeState::New, "ack"),
        (QeState::FailedPresend, "ack"),
        (QeState::Held, "ack"),
        (QeState::New, "unknown"),
        (QeState::Done, "unknown"),
        (QeState::FailedPresend, "unknown"),
        (QeState::New, "fail"),
        (QeState::Unknown, "fail"),
        (QeState::Done, "fail"),
    ];
    for (n, (state, call)) in (10i64..).zip(cases) {
        r.store.seed_ask(aid(n), AskState::Escalated);
        r.store.seed_row(row(n, n, state, 0));
        let before = r.row(n);
        let out = match call {
            "ack" => r.qe.ack(oid(n)).await,
            "unknown" => r.qe.unknown(oid(n)).await,
            _ => r.qe.fail(oid(n), PRESEND, true).await,
        }
        .unwrap();
        assert_eq!(
            out,
            KindOutcome::Stale { id: oid(n), state },
            "{call} on {state:?}"
        );
        assert_eq!(r.row(n), before, "2014 writes nothing");
    }
}

#[tokio::test]
async fn query_escalate_no_clerk_resend() {
    let r = rig();
    // Latest rows HELD, UNKNOWN and DONE: nothing makes the ask sendable again.
    r.store.seed_row(row(1, 1, QeState::Held, 2));
    for (n, state) in [(2, QeState::Unknown), (3, QeState::Done)] {
        r.store.seed_ask(aid(n), AskState::Escalated);
        r.store.seed_row(row(n, n, state, 0));
    }
    r.advance(3600);
    for n in 1..=3 {
        assert_eq!(r.qe.retry(aid(n)).await.unwrap(), RetryOutcome::Skipped);
        let _ = r.handoff.handoff(oid(n)).await.unwrap();
    }
    assert_eq!(r.qe.sweep_expired().await.unwrap(), Vec::new());
    let _ = r.qe.ack(oid(1)).await.unwrap();
    let _ = r.qe.unknown(oid(1)).await.unwrap();
    let _ = r.qe.fail(oid(2), PRESEND, true).await.unwrap();
    assert_eq!(r.store.rows().len(), 3);
    assert_eq!(r.state(1), QeState::Held);
    assert_ne!(r.state(2), QeState::New);
    assert!(
        r.store
            .rows()
            .iter()
            .all(|row| !matches!(row.state, QeState::New | QeState::Claimed))
    );

    // Source scan: no public fn by a resend name in any owned src dir.
    let names = ["resend", "requeue", "release", "retry_manual"];
    for (path, text) in owned_sources() {
        for line in text.lines() {
            for name in names {
                let needle = format!("fn {name}");
                if let Some(at) = line.find(&needle) {
                    let next = line[at + needle.len()..].chars().next();
                    assert!(
                        next.is_some_and(|c| c.is_alphanumeric() || c == '_'),
                        "{path}: {line}"
                    );
                }
            }
        }
    }
    assert_eq!(OWNED_SRC.len(), 4);
}

#[test]
fn query_escalate_group_queries_lks_group_only() {
    use DestClass::{DipenAdmin, LksGroup};
    let ok = |want, got: Result<Option<DestClass>, DestClassRejected>| {
        assert_eq!(got, Ok(Some(want)));
    };
    ok(DipenAdmin, dest_class_for(EnqueueFor::QueryEscalate, None));
    ok(
        DipenAdmin,
        dest_class_for(EnqueueFor::QueryEscalate, Some(DipenAdmin)),
    );
    ok(LksGroup, dest_class_for(EnqueueFor::GroupQuery, None));
    ok(
        LksGroup,
        dest_class_for(EnqueueFor::GroupQuery, Some(LksGroup)),
    );
    ok(
        DipenAdmin,
        dest_class_for(EnqueueFor::Kind("query_escalate"), None),
    );
    ok(
        LksGroup,
        dest_class_for(EnqueueFor::Kind("wa_reply"), Some(LksGroup)),
    );
    assert_eq!(dest_class_for(EnqueueFor::Kind("wa_reply"), None), Ok(None));

    for kind in [
        EnqueueFor::GroupQuery,
        EnqueueFor::Kind("wa_reply"),
        EnqueueFor::Kind("booking_post"),
        EnqueueFor::Kind("digest"),
    ] {
        assert_eq!(
            dest_class_for(kind, Some(DipenAdmin)),
            Err(DestClassRejected::AdminOnlyForQueryEscalate),
            "{kind:?}"
        );
    }
    for kind in [
        EnqueueFor::QueryEscalate,
        EnqueueFor::Kind("query_escalate"),
    ] {
        assert_eq!(
            dest_class_for(kind, Some(LksGroup)),
            Err(DestClassRejected::QueryEscalateNeedsAdmin),
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn query_escalate_tgenabled_o() {
    let r = rig();
    assert_eq!(check_triggers_enabled(&*r.store).await, Ok(()));

    r.store.set_trigger("trg_outbox_qe", 'D');
    let err = check_triggers_enabled(&*r.store).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    let paths: Vec<&str> = err.fields.iter().map(|f| f.path.as_ref()).collect();
    assert_eq!(paths, vec!["trg_outbox_qe"]);

    r.store.remove_trigger("trg_qe_banner");
    let err = check_triggers_enabled(&*r.store).await.unwrap_err();
    let fields: Vec<(&str, &str)> = err
        .fields
        .iter()
        .map(|f| (f.path.as_ref(), f.rule.as_ref()))
        .collect();
    assert_eq!(
        fields,
        vec![
            ("trg_outbox_qe", "tgenabled must be 'O'"),
            ("trg_qe_banner", "trigger missing"),
        ]
    );
    assert_eq!(TRIGGERS.len(), 4);
}
