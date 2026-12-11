//! The `query_escalate` handoff (R2-1): unlocked read, the NEW row FOR UPDATE SKIP LOCKED,
//! `dest_jid` FOR SHARE, one UPDATE NEW -> CLAIMED with the stamps, then CLAIMED -> UNKNOWN in the
//! same txn on an empty or mismatched destination; no direct GOWA (txn §5; data §1-§2).

use std::time::Duration;

use toolaah_outbox::query_escalate::handoff::{HANDOFF_LEASE, QeHandoffOutcome};
use toolaah_outbox::query_escalate::{DestClass, LockMode, MemQeStore, QeState, QeStore};

use crate::{
    ADMIN, GROUP, aid, assert_f8, at, log_of, oid, ok_tx, owned_sources, rig, rig_with, row,
};

pub fn claimed(out: &QeHandoffOutcome) -> bool {
    matches!(out, QeHandoffOutcome::Claimed { .. })
}

fn updates(store: &MemQeStore) -> usize {
    log_of(store)
        .iter()
        .filter(|(t, m, _)| *t == "outbox" && *m == LockMode::Update)
        .count()
}

/// The rig store with no `dipen_admin` JID.
fn store_without_admin() -> std::sync::Arc<MemQeStore> {
    let store = crate::store();
    store.remove_dest_jid(ADMIN);
    store
}

#[tokio::test]
async fn query_escalate_handoff_claim_stamp_one_update() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::New, 0));
    r.store.clear_log();

    let out = r.handoff.handoff(oid(1)).await.unwrap();
    let QeHandoffOutcome::Claimed {
        outbox_id,
        dest_jid,
        allowlist_version,
        lease_ms_left,
    } = out
    else {
        panic!("not claimed: {out:?}");
    };
    assert_eq!(outbox_id, oid(1));
    assert_eq!(dest_jid, ADMIN);
    assert_eq!(allowlist_version, 3);
    assert!(lease_ms_left <= 10_000, "{lease_ms_left}");
    assert_eq!(lease_ms_left, 10_000);
    assert_eq!(HANDOFF_LEASE, Duration::from_secs(10));

    assert_eq!(updates(&r.store), 1, "exactly one UPDATE");
    let row = r.row(1);
    assert_eq!(row.state, QeState::Claimed);
    assert_eq!(row.dest_jid.as_deref(), Some(ADMIN));
    assert_eq!(row.allowlist_version, Some(3));
    assert_eq!(row.claim_until, Some(at(Duration::from_secs(10))));
}

#[tokio::test]
async fn query_escalate_handoff_empty_dest_unknown_never_new() {
    let r = rig_with(store_without_admin());
    r.store.seed_row(row(1, 1, QeState::New, 0));
    r.store.clear_log();

    assert_eq!(
        r.handoff.handoff(oid(1)).await.unwrap(),
        QeHandoffOutcome::Unknown
    );
    let row = r.row(1);
    assert_eq!(row.state, QeState::Unknown, "via CLAIMED in the same txn");
    assert_ne!(row.state, QeState::New);
    assert_eq!(row.dest_jid, None);
    assert!(r.store.has_banner(aid(1)), "the banner stays");
    assert!(
        log_of(&r.store).iter().all(|(t, _, _)| *t != "banner"),
        "the banner is never touched"
    );
    assert_eq!(updates(&r.store), 2, "CLAIM then UNKNOWN");
    // UNKNOWN is terminal: a second handoff skips it.
    assert_eq!(
        r.handoff.handoff(oid(1)).await.unwrap(),
        QeHandoffOutcome::Skipped
    );
}

#[tokio::test]
async fn query_escalate_handoff_mismatch_unknown() {
    let store = crate::store();
    store.seed_dest_jid("919800000098@s.whatsapp.net", DestClass::DipenAdmin, 1);
    let r = rig_with(store);
    r.store.seed_row(row(1, 1, QeState::New, 0));

    assert_eq!(
        r.handoff.handoff(oid(1)).await.unwrap(),
        QeHandoffOutcome::Unknown
    );
    let row = r.row(1);
    assert_eq!(row.state, QeState::Unknown);
    assert_eq!(row.dest_jid, None, "no guessed recipient");
}

#[tokio::test]
async fn query_escalate_handoff_ignores_enqueued_class() {
    // An enqueued lks_group class does not decide the recipient: dest_jid does.
    let r = rig();
    let mut odd = row(1, 1, QeState::New, 0);
    odd.dest_class = DestClass::LksGroup;
    r.store.seed_row(odd);
    let out = r.handoff.handoff(oid(1)).await.unwrap();
    assert!(
        matches!(&out, QeHandoffOutcome::Claimed { dest_jid, .. } if dest_jid == ADMIN),
        "{out:?}"
    );
    assert_ne!(r.row(1).dest_jid.as_deref(), Some(GROUP));

    // A dipen_admin row with only an lks_group JID on the list is not sent to the group.
    let r = rig_with(store_without_admin());
    r.store.seed_row(row(1, 1, QeState::New, 0));
    assert_eq!(
        r.handoff.handoff(oid(1)).await.unwrap(),
        QeHandoffOutcome::Unknown
    );
    assert_eq!(r.row(1).dest_jid, None);
}

#[tokio::test]
async fn query_escalate_handoff_lock_order() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::New, 0));
    r.store.clear_log();
    assert!(claimed(&r.handoff.handoff(oid(1)).await.unwrap()));
    assert_eq!(
        log_of(&r.store),
        vec![
            ("outbox", LockMode::Read, "1".to_string()),
            ("outbox", LockMode::ForUpdateSkipLocked, "1".to_string()),
            ("dest_jid", LockMode::ForShare, ADMIN.to_string()),
            ("outbox", LockMode::Update, "1".to_string()),
        ]
    );
    assert_f8(&r.store.lock_log());

    // Empty path: the CLAIM update is followed by the UNKNOWN update; no ledger_head.
    let r = rig_with(store_without_admin());
    r.store.seed_row(row(1, 1, QeState::New, 0));
    r.store.clear_log();
    let _ = r.handoff.handoff(oid(1)).await.unwrap();
    assert_eq!(
        log_of(&r.store),
        vec![
            ("outbox", LockMode::Read, "1".to_string()),
            ("outbox", LockMode::ForUpdateSkipLocked, "1".to_string()),
            ("outbox", LockMode::Update, "1".to_string()),
            ("outbox", LockMode::Update, "1".to_string()),
        ]
    );

    // Mismatch path: every dipen_admin row FOR SHARE, ORDER BY jid.
    let store = crate::store();
    store.seed_dest_jid("919800000001@s.whatsapp.net", DestClass::DipenAdmin, 1);
    let r = rig_with(store);
    r.store.seed_row(row(1, 1, QeState::New, 0));
    r.store.clear_log();
    let _ = r.handoff.handoff(oid(1)).await.unwrap();
    let shared: Vec<String> = log_of(&r.store)
        .into_iter()
        .filter(|(t, _, _)| *t == "dest_jid")
        .map(|(_, _, jid)| jid)
        .collect();
    assert_eq!(
        shared,
        vec!["919800000001@s.whatsapp.net".to_string(), ADMIN.to_string()]
    );
    assert!(log_of(&r.store).iter().all(|(t, _, _)| *t != "ledger_head"));
}

#[tokio::test]
async fn query_escalate_handoff_skip_locked() {
    let r = rig();
    r.store.seed_row(row(1, 1, QeState::New, 0));

    // Another txn holds the row: the handoff skips it and writes nothing.
    let mut other = r.store.begin(ok_tx());
    assert!(
        r.store
            .lock_row(&mut other, oid(1))
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(
        r.handoff.handoff(oid(1)).await.unwrap(),
        QeHandoffOutcome::Skipped
    );
    assert_eq!(r.state(1), QeState::New);
    drop(other);

    assert!(claimed(&r.handoff.handoff(oid(1)).await.unwrap()));
    // The NEW recheck fails on a CLAIMED row: skipped, no write.
    r.store.clear_log();
    assert_eq!(
        r.handoff.handoff(oid(1)).await.unwrap(),
        QeHandoffOutcome::Skipped
    );
    assert_eq!(updates(&r.store), 0);
    // An unknown id is NOT_FOUND.
    let err = r.handoff.handoff(oid(9)).await.unwrap_err();
    assert_eq!(err.code, toolaah_ports::ErrorCode::NotFound);
}

#[test]
fn query_escalate_no_direct_gowa() {
    // Needles are split so this file never matches itself.
    let needles = [
        concat!("req", "west"),
        concat!("hy", "per"),
        concat!("Tcp", "Stream"),
        concat!("Udp", "Socket"),
        concat!("std", "::net"),
        concat!("toolaah", "_wa_bridge"),
    ];
    let mut hits = Vec::new();
    for (path, text) in owned_sources() {
        for needle in needles {
            if text.contains(needle) {
                hits.push(format!("{path}: {needle}"));
            }
        }
    }
    assert_eq!(hits, Vec::<String>::new());
}
