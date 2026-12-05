//! U2.51 M04 `dest_jid` tests: the allowlist write over `MemDestJidStore` with `MockDb`/`MockTx`,
//! `FakeClock` and the store's in-memory ledger (04-lld/09-delta-v048-txn.md §7;
//! 09-delta-v048-data.md §1-§2 T6; FR-2, FR-60).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); helper signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use toolaah_clock::{FakeClock, UtcTime};
use toolaah_ports::{ErrorCode, MockDb, MockTx, Source, Tx};
use toolaah_settings::dest_jid::{
    DestClass, DestJid, DestJidOutcome, DestJidRow, DestJidStore, LockEntry, LockMode,
    MemDestJidStore, is_guard_tripped,
};

/// Fake clock start: 2026-11-27T00:00:00Z.
const T0: UtcTime = UtcTime::from_unix_micros(1_795_737_600_000_000);
/// The FR-60 Bullion JID (the LKS booking group).
const BULLION: &str = "120363000000000001@g.us";
const ADMIN: &str = "919800000099@s.whatsapp.net";

/// F8 order of the tables this txn locks; `dest_jid` takes the `setting` slot.
const F8: [&str; 4] = ["booking_post", "outbox", "dest_jid", "ledger_head"];

fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

fn ok_tx() -> Box<dyn Tx> {
    let mut inner = MockTx::new();
    inner.expect_commit().returning(|| Ok(()));
    Box::new(inner)
}

struct Rig {
    store: Arc<MemDestJidStore>,
    svc: DestJid,
}

/// Store with the Bullion JID seeded as `lks_group` version 1 and no live rows.
fn rig() -> Rig {
    let store = Arc::new(MemDestJidStore::new());
    store.set_bullion_jid(BULLION);
    store.seed_dest_jid(BULLION, DestClass::LksGroup, 1);
    let db_store = Arc::clone(&store);
    let mut db = MockDb::new();
    db.expect_tx()
        .returning(move || Ok(db_store.begin(ok_tx())));
    let svc = DestJid::new(
        Arc::new(db),
        store.clone(),
        store.ledger(),
        Arc::new(FakeClock::new(T0)),
    );
    Rig { store, svc }
}

fn row(jid: &str, class: DestClass, allowlist_version: i32) -> DestJidRow {
    DestJidRow {
        jid: jid.to_string(),
        class,
        allowlist_version,
    }
}

fn log_of(store: &MemDestJidStore) -> Vec<(&'static str, LockMode, String)> {
    store
        .lock_log()
        .into_iter()
        .map(|LockEntry { table, mode, row }| (table, mode, row))
        .collect()
}

fn after(store: &MemDestJidStore, n: usize) -> serde_json::Value {
    let ev = &store.events()[n];
    serde_json::from_str(ev.after.as_deref().unwrap()).unwrap()
}

fn before(store: &MemDestJidStore, n: usize) -> serde_json::Value {
    let ev = &store.events()[n];
    serde_json::from_str(ev.before.as_deref().unwrap()).unwrap()
}

#[test]
fn dest_jid_insert_version_1() {
    let r = rig();
    let out = block_on(
        r.svc
            .set_dest_jid(ADMIN, DestClass::DipenAdmin, None, "dipen", Source::Ui),
    )
    .unwrap();
    let want = row(ADMIN, DestClass::DipenAdmin, 1);
    assert_eq!(out, DestJidOutcome::Written(want.clone()));
    assert_eq!(r.store.row(ADMIN), Some(want));
    assert_eq!(r.store.events().len(), 1);
    assert_eq!(r.store.events()[0].action, "dest_jid.write");

    // The store models T6: an INSERT must start at 1.
    let mut tx = r.store.begin(ok_tx());
    let odd = row("919800000001@s.whatsapp.net", DestClass::DipenAdmin, 2);
    let err = block_on(r.store.insert_dest_jid(&mut tx, odd)).unwrap_err();
    assert!(is_guard_tripped(&err), "{err:?}");
}

#[test]
fn dest_jid_bump_on_write_fr2() {
    let r = rig();
    let set = |class, expected| {
        block_on(
            r.svc
                .set_dest_jid(ADMIN, class, expected, "dipen", Source::Ui),
        )
        .unwrap()
    };
    set(DestClass::DipenAdmin, None);
    set(DestClass::LksGroup, Some(1));
    // An unchanged class is still a write and still bumps.
    let out = set(DestClass::LksGroup, Some(2));
    assert_eq!(
        out,
        DestJidOutcome::Written(row(ADMIN, DestClass::LksGroup, 3))
    );

    let events = r.store.events();
    assert_eq!(events.len(), 3);
    for (n, ev) in events.iter().enumerate() {
        assert_eq!(ev.action, "dest_jid.write");
        assert_eq!(ev.actor, "dipen");
        assert_eq!(ev.object_type, "dest_jid");
        assert_eq!(ev.object_id, ADMIN);
        let version = i32::try_from(n + 1).unwrap();
        assert_eq!(ev.version.get(), version);
        assert_eq!(after(&r.store, n)["allowlist_version"], version);
        assert_eq!(after(&r.store, n)["actor"], "dipen");
    }
    assert_eq!(
        before(&r.store, 0)["allowlist_version"],
        serde_json::Value::Null
    );
    assert_eq!(before(&r.store, 1)["allowlist_version"], 1);
    assert_eq!(before(&r.store, 1)["class"], "dipen_admin");
    assert_eq!(after(&r.store, 1)["class"], "lks_group");
    assert_eq!(before(&r.store, 2)["allowlist_version"], 2);

    // The store models T6: an update must be OLD + 1.
    let mut tx = r.store.begin(ok_tx());
    let err = block_on(
        r.store
            .update_dest_jid(&mut tx, row(ADMIN, DestClass::LksGroup, 5)),
    )
    .unwrap_err();
    assert!(is_guard_tripped(&err), "{err:?}");
}

#[test]
fn dest_jid_stale_version() {
    let r = rig();
    let cases = [
        (BULLION, None),
        (BULLION, Some(2)),
        (BULLION, Some(0)),
        (ADMIN, Some(1)),
    ];
    for (jid, expected) in cases {
        let err =
            block_on(
                r.svc
                    .set_dest_jid(jid, DestClass::LksGroup, expected, "dipen", Source::Ui),
            )
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::VersionStale, "{jid} {expected:?}");
    }
    let err = block_on(r.svc.remove_dest_jid(BULLION, 7, "dipen", Source::Ui)).unwrap_err();
    assert_eq!(err.code, ErrorCode::VersionStale);
    let err = block_on(r.svc.remove_dest_jid(ADMIN, 1, "dipen", Source::Ui)).unwrap_err();
    assert_eq!(err.code, ErrorCode::NotFound);

    assert_eq!(r.store.rows(), vec![row(BULLION, DestClass::LksGroup, 1)]);
    assert!(r.store.events().is_empty());
}

#[test]
fn dest_jid_fr60_pin_2022() {
    let r = rig();
    r.store.seed_booking_post(4, true);
    r.store.seed_booking_post(5, false);

    let declass =
        block_on(
            r.svc
                .set_dest_jid(BULLION, DestClass::DipenAdmin, Some(1), "dipen", Source::Ui),
        )
        .unwrap();
    assert_eq!(declass, DestJidOutcome::Pinned);
    let remove = block_on(r.svc.remove_dest_jid(BULLION, 1, "dipen", Source::Ui)).unwrap();
    assert_eq!(remove, DestJidOutcome::Pinned);
    assert_eq!(r.store.rows(), vec![row(BULLION, DestClass::LksGroup, 1)]);
    assert!(r.store.events().is_empty(), "2022 writes no event");

    // Keeping the class is not a declass: allowed while pinned.
    let keep =
        block_on(
            r.svc
                .set_dest_jid(BULLION, DestClass::LksGroup, Some(1), "dipen", Source::Ui),
        )
        .unwrap();
    assert_eq!(
        keep,
        DestJidOutcome::Written(row(BULLION, DestClass::LksGroup, 2))
    );

    // Other JIDs are not pinned.
    block_on(
        r.svc
            .set_dest_jid(ADMIN, DestClass::DipenAdmin, None, "dipen", Source::Ui),
    )
    .unwrap();
    let out = block_on(r.svc.remove_dest_jid(ADMIN, 1, "dipen", Source::Ui)).unwrap();
    assert_eq!(
        out,
        DestJidOutcome::Removed(row(ADMIN, DestClass::DipenAdmin, 1))
    );

    // With no live booking_post the Bullion JID may change.
    r.store.seed_booking_post(4, false);
    let out = block_on(r.svc.remove_dest_jid(BULLION, 2, "dipen", Source::Ui)).unwrap();
    assert_eq!(
        out,
        DestJidOutcome::Removed(row(BULLION, DestClass::LksGroup, 2))
    );
    assert_eq!(r.store.rows(), Vec::new());
    assert_eq!(r.store.events().len(), 4);
}

#[test]
fn dest_jid_lock_order() {
    let r = rig();
    r.store.seed_booking_post(9, true);
    r.store.seed_booking_post(3, true);
    r.store.seed_booking_post(5, false);
    r.store.seed_qe_outbox(8, true);
    r.store.seed_qe_outbox(2, true);
    r.store.seed_qe_outbox(4, false);
    block_on(
        r.svc
            .set_dest_jid(ADMIN, DestClass::DipenAdmin, None, "dipen", Source::Ui),
    )
    .unwrap();
    assert_eq!(
        log_of(&r.store),
        vec![
            ("booking_post", LockMode::ForShare, "3".to_string()),
            ("booking_post", LockMode::ForShare, "9".to_string()),
            ("outbox", LockMode::ForShare, "2".to_string()),
            ("outbox", LockMode::ForShare, "8".to_string()),
            ("setting", LockMode::Read, "fr60_bullion_jid".to_string()),
            ("dest_jid", LockMode::ForUpdate, ADMIN.to_string()),
            ("dest_jid", LockMode::Insert, ADMIN.to_string()),
            (
                "ledger_head",
                LockMode::LedgerHead,
                "dest_jid.write".to_string()
            ),
        ]
    );
    let slots: Vec<usize> = r
        .store
        .lock_log()
        .iter()
        .filter(|e| e.mode != LockMode::Read)
        .map(|e| F8.iter().position(|t| *t == e.table).unwrap())
        .collect();
    assert!(slots.is_sorted(), "{slots:?}");

    r.store.clear_log();
    block_on(
        r.svc
            .set_dest_jid(ADMIN, DestClass::DipenAdmin, Some(1), "dipen", Source::Ui),
    )
    .unwrap();
    block_on(r.svc.remove_dest_jid(ADMIN, 2, "dipen", Source::Ui)).unwrap();
    let writes: Vec<LockMode> = log_of(&r.store)
        .into_iter()
        .filter(|(t, _, _)| *t == "dest_jid")
        .map(|(_, m, _)| m)
        .collect();
    assert_eq!(
        writes,
        vec![
            LockMode::ForUpdate,
            LockMode::Update,
            LockMode::ForUpdate,
            LockMode::Delete,
        ]
    );
}
