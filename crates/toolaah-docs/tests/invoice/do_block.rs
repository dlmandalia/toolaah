//! CR-104 (ADR-031 §2 option A): confirm refuses to supersede an invoice whose DO is still at
//! revision 0 (2019), and after a `-Rk` reissue a new invoice on another `do_id` is 1001 (one with
//! no `do_id` inherits the old one, CR-082). Both checks run after the replay check and before any
//! write.

use toolaah_docs::invoice::{Confirmed, InvoiceError, InvoiceStatus, sql};

use crate::confirm::{TOKEN, run, seeded, ui, wa};
use crate::support::{FakeStore, Inv};

const DO_ID: i64 = 501;

/// The seeded pair with the old invoice (82) on DO 501, and the new one (83) on `new_do`.
fn on_do(new_do: Option<i64>) -> FakeStore {
    let store = seeded();
    store.update_inv(82, |r| r.do_id = Some(DO_ID));
    store.update_inv(83, |r| r.do_id = new_do);
    store
}

/// Status, version and `do_id` of a row.
fn shape(r: &Inv) -> (InvoiceStatus, i32, Option<i64>) {
    (r.status, r.version, r.do_id)
}

/// Asserts `err` and that the txn wrote nothing: rows, outbox, events and adjust unchanged.
#[track_caller]
fn refused(store: &FakeStore, err: &InvoiceError, before: &[Inv; 2], code: u16) {
    assert_eq!(err.code(), code, "{err:?}");
    assert_eq!(store.writes(), 0);
    assert_eq!(shape(&store.inv(82)), shape(&before[0]));
    assert_eq!(shape(&store.inv(83)), shape(&before[1]));
    assert!(store.outbox().is_empty());
    assert!(store.events().is_empty());
    assert!(store.state().adjust_inputs.is_empty());
    assert!(!store.state().sql.contains(&sql::INVOICE_SUPERSEDE_OLD_CAS));
}

#[test]
fn invoice_cr104_rev0_do_blocks_ui_and_wa_with_2019() {
    for wa_channel in [false, true] {
        let store = on_do(Some(DO_ID));
        store.seed_do(DO_ID);
        store.add_claim("wamid.1");
        let before = [store.inv(82), store.inv(83)];
        let req = if wa_channel {
            wa(82, 83, Some(TOKEN), "wamid.1")
        } else {
            ui(82, 83, Some(TOKEN))
        };
        let err = run(&store, &req).unwrap_err();
        assert_eq!(
            (err.code(), err.name(), err.http()),
            (2019, "INVOICE_STATE", Some(409))
        );
        assert!(matches!(err, InvoiceError::State(_)));
        refused(&store, &err, &before, 2019);
        // The revision read runs after the token check.
        let sql = store.state().sql.clone();
        let at = |s: &str| sql.iter().position(|x| *x == s).unwrap();
        assert!(at(sql::BIND_PROMPT_SHARE) < at(sql::DO_CURRENT_REV));
    }
}

#[test]
fn invoice_cr104_rev0_do_blocks_a_new_row_without_do_id() {
    let store = on_do(None);
    store.seed_do(DO_ID);
    let before = [store.inv(82), store.inv(83)];
    let err = run(&store, &ui(82, 83, Some(TOKEN))).unwrap_err();
    refused(&store, &err, &before, 2019);
}

#[test]
fn invoice_cr104_missing_do_revision_is_2019() {
    let store = on_do(Some(DO_ID));
    let before = [store.inv(82), store.inv(83)];
    let err = run(&store, &ui(82, 83, Some(TOKEN))).unwrap_err();
    assert_eq!((err.code(), err.name()), (2019, "INVOICE_STATE"));
    refused(&store, &err, &before, 2019);
    assert!(store.state().sql.contains(&sql::DO_CURRENT_REV));
}

#[test]
fn invoice_cr104_reissued_do_with_same_do_id_confirms() {
    for wa_channel in [false, true] {
        let store = on_do(Some(DO_ID));
        store.seed_do(DO_ID);
        store.reissue_do(DO_ID);
        store.add_claim("wamid.1");
        let req = if wa_channel {
            wa(82, 83, Some(TOKEN), "wamid.1")
        } else {
            ui(82, 83, Some(TOKEN))
        };
        let out = run(&store, &req).unwrap();
        assert_eq!(
            out,
            Confirmed {
                old: InvoiceStatus::Superseded,
                new: InvoiceStatus::Current,
                adjust_id: Some(900),
            }
        );
        let (old, new) = (store.inv(82), store.inv(83));
        assert_eq!(
            (old.status, old.do_id),
            (InvoiceStatus::Superseded, Some(DO_ID))
        );
        assert_eq!(
            (new.status, new.do_id, new.supersedes_id),
            (InvoiceStatus::Current, Some(DO_ID), Some(82))
        );
        assert_eq!(store.events().len(), 3);
        assert_eq!(store.outbox().len(), 1);
    }
}

#[test]
fn invoice_cr104_later_revisions_also_release() {
    let store = on_do(Some(DO_ID));
    store.seed_do(DO_ID);
    store.reissue_do(DO_ID);
    store.reissue_do(DO_ID);
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(store.inv(83).status, InvoiceStatus::Current);
}

#[test]
fn invoice_cr104_reissued_do_other_do_id_is_1001() {
    let store = on_do(Some(502));
    store.seed_do(DO_ID);
    store.reissue_do(DO_ID);
    let before = [store.inv(82), store.inv(83)];
    let err = run(&store, &ui(82, 83, Some(TOKEN))).unwrap_err();
    assert_eq!((err.code(), err.name()), (1001, "VALIDATION"));
    refused(&store, &err, &before, 1001);
}

#[test]
fn invoice_cr104_reissued_do_missing_do_id_inherits_old_do_id() {
    // A new row with no `do_id` passes and inherits the old row's DO (CR-082).
    let store = on_do(None);
    store.seed_do(DO_ID);
    store.reissue_do(DO_ID);
    store.add_claim("wamid.1");
    run(&store, &wa(82, 83, Some(TOKEN), "wamid.1")).unwrap();
    let new = store.inv(83);
    assert_eq!(
        (new.status, new.do_id, new.supersedes_id),
        (InvoiceStatus::Current, Some(DO_ID), Some(82))
    );
}

#[test]
fn invoice_cr104_no_do_confirms_without_the_revision_read() {
    let store = seeded();
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(store.inv(82).status, InvoiceStatus::Superseded);
    assert_eq!(store.inv(83).status, InvoiceStatus::Current);
    assert_eq!(store.inv(83).do_id, None);
    assert!(!store.state().sql.contains(&sql::DO_CURRENT_REV));
}

#[test]
fn invoice_cr104_replay_with_rev0_do_returns_first_result() {
    // A pair whose confirm already finished (old SUPERSEDED, new CURRENT superseding it, the adjust
    // row written) while its DO is at rev 0: the replay is not judged by the new checks.
    let store = on_do(Some(DO_ID));
    store.seed_do(DO_ID);
    store.update_inv(82, |r| {
        r.status = InvoiceStatus::Superseded;
        r.is_current = false;
        r.superseded_by_id = Some(83);
        r.version = 3;
    });
    store.update_inv(83, |r| {
        r.status = InvoiceStatus::Current;
        r.is_current = true;
        r.supersedes_id = Some(82);
        r.chain_root_id = Some(82);
        r.version = 2;
    });
    store.state().adjusts.push((900, 82, 83, -3_712));
    let out = run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(
        out,
        Confirmed {
            old: InvoiceStatus::Superseded,
            new: InvoiceStatus::Current,
            adjust_id: Some(900),
        }
    );
    assert_eq!(store.writes(), 0);
    assert!(!store.state().sql.contains(&sql::DO_CURRENT_REV));
    assert!(store.outbox().is_empty());
    assert!(store.events().is_empty());
    assert_eq!(store.state().adjusts.len(), 1);
}
