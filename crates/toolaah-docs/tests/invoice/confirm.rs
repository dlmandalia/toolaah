//! Confirm, UI and WA (txn.md §3; api.md §1 `POST /v1/invoices/confirm`, `/v1/wa/invoices/confirm`).

use toolaah_docs::invoice::{
    CONFIRM_UI_PLAN, CONFIRM_WA_PLAN, ConfirmChannel, ConfirmRequest, Confirmed, InvoiceError,
    InvoiceStatus, LksNotice, StoreError, confirm,
};

use crate::lint::Mode;
use crate::support::{FakeAdjust, FakeStore, Inv, block_on, expected, step, stub_tx};

pub const TOKEN: &str = "tok-82-83";

/// 82 CURRENT (version 2), 83 RECEIVED (version 1), and the FR-156 token for (82, 83).
pub fn seeded() -> FakeStore {
    let mut old = Inv::current(82, "82");
    old.net_paise = 15_345_200;
    let mut new = Inv::received(83, "83");
    new.net_paise = 15_341_488;
    let store = FakeStore::seeded(&[old, new]);
    store.add_prompt(TOKEN, 82, 83);
    store
}

pub fn ui(old: i64, new: i64, token: Option<&str>) -> ConfirmRequest {
    ConfirmRequest {
        channel: ConfirmChannel::Ui,
        old_invoice_id: old,
        new_invoice_id: new,
        bind_token: token.map(str::to_owned),
        expected_old_version: 2,
        expected_new_version: 1,
        actor: "ui:clerk/dev-1".to_owned(),
    }
}

pub fn wa(old: i64, new: i64, token: Option<&str>, claim: &str) -> ConfirmRequest {
    ConfirmRequest {
        channel: ConfirmChannel::Wa {
            msg_claim_key: claim.to_owned(),
        },
        actor: "wa:919800000001@s.whatsapp.net".to_owned(),
        ..ui(old, new, token)
    }
}

pub fn run(store: &FakeStore, req: &ConfirmRequest) -> Result<Confirmed, InvoiceError> {
    let (mut tx, _) = stub_tx();
    block_on(confirm(store, &FakeAdjust(store), &mut tx, req))
}

/// Inserts and updates after the invoice row lock.
fn writes_after_locks(store: &FakeStore) -> usize {
    let log = store.log();
    let lock = log
        .iter()
        .position(|e| *e == step("invoice", Mode::ForUpdate))
        .unwrap();
    log[lock..]
        .iter()
        .filter(|(_, m)| matches!(m, Mode::Insert | Mode::Update))
        .count()
}

#[test]
fn invoice_confirm_token_wrong_pair_is_2023() {
    let store = seeded();
    store.state().invoices.insert(84, Inv::received(84, "84"));
    store.add_prompt("tok-82-84", 82, 84);
    let err = run(&store, &ui(82, 83, Some("tok-82-84"))).unwrap_err();
    assert_eq!(
        (err.code(), err.name(), err.http()),
        (2023, "BIND_TOKEN_STALE", Some(409))
    );
    assert_eq!(writes_after_locks(&store), 0);
    assert_eq!(store.writes(), 0);
    assert_eq!(store.inv(82).status, InvoiceStatus::Current);
    assert_eq!(store.inv(83).status, InvoiceStatus::Received);
    // The token check runs after both locks.
    assert_eq!(
        store.log(),
        [
            step("trade", Mode::ForShare),
            step("invoice", Mode::ForUpdate),
            step("invoice_bind_prompt", Mode::ForShare),
        ]
    );
}

#[test]
fn invoice_confirm_token_swapped_or_unknown_is_2023() {
    let store = seeded();
    store.add_prompt("tok-83-82", 83, 82);
    assert_eq!(
        run(&store, &ui(82, 83, Some("tok-83-82")))
            .unwrap_err()
            .code(),
        2023
    );
    assert_eq!(
        run(&store, &ui(82, 83, Some("no-such")))
            .unwrap_err()
            .code(),
        2023
    );
    assert_eq!(store.writes(), 0);
}

#[test]
fn invoice_confirm_token_missing_is_2023() {
    let store = seeded();
    let err = run(&store, &ui(82, 83, None)).unwrap_err();
    assert_eq!(err.code(), 2023);
    assert_eq!(store.writes(), 0);
    assert!(store.log().contains(&step("invoice", Mode::ForUpdate)));
    assert!(!store.log().iter().any(|(_, m)| *m == Mode::Update));
}

#[test]
fn invoice_confirm_ui_lock_order() {
    let store = seeded();
    let out = run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(
        out,
        Confirmed {
            old: InvoiceStatus::Superseded,
            new: InvoiceStatus::Current,
            adjust_id: Some(900),
        }
    );
    let log = store.log();
    assert_eq!(
        log,
        [
            step("trade", Mode::ForShare),
            step("invoice", Mode::ForUpdate),
            step("invoice_bind_prompt", Mode::ForShare),
            step("invoice", Mode::Update),
            step("invoice", Mode::Update),
            step("settlement", Mode::ForShare),
            step("note", Mode::ForUpdate),
            step("note", Mode::Update),
            step("invoice_adjust", Mode::Insert),
            step("outbox", Mode::Insert),
            step("ledger_head", Mode::ForUpdate),
        ]
    );
    assert_eq!(log, expected(&CONFIRM_UI_PLAN, "sheet_not_posted", true));
    assert!(!log.iter().any(|(t, _)| t == "msg_claim"));
    // Both rows ascending in one step; old CAS before new CAS.
    let sql = store.state().sql.clone();
    let old_cas = sql
        .iter()
        .position(|s| *s == toolaah_docs::invoice::sql::INVOICE_SUPERSEDE_OLD_CAS)
        .unwrap();
    let new_cas = sql
        .iter()
        .position(|s| *s == toolaah_docs::invoice::sql::INVOICE_CURRENT_NEW_CAS)
        .unwrap();
    assert!(old_cas < new_cas);
    let old = store.inv(82);
    let new = store.inv(83);
    assert_eq!(
        (
            old.status,
            old.is_current,
            old.superseded_by_id,
            old.version
        ),
        (InvoiceStatus::Superseded, false, Some(83), 3)
    );
    assert_eq!(
        (
            new.status,
            new.is_current,
            new.supersedes_id,
            new.chain_root_id,
            new.version
        ),
        (InvoiceStatus::Current, true, Some(82), Some(82), 2)
    );
    let input = store.state().adjust_inputs[0].clone();
    assert_eq!((input.old_invoice_id, input.new_invoice_id), (82, 83));
    assert_eq!(
        (input.old_net_paise, input.new_net_paise),
        (15_345_200, 15_341_488)
    );
    assert_eq!(
        store.outbox()[0].notice,
        Some(LksNotice::Superseded {
            old_invoice_id: 82,
            new_invoice_id: 83,
        })
    );
    let actions: Vec<&str> = store.events().iter().map(|e| e.action).collect();
    assert_eq!(
        actions,
        ["invoice.superseded", "invoice.current", "invoice.adjust"]
    );
}

#[test]
fn invoice_confirm_lock_pair_ascending_when_old_id_is_higher() {
    // The pair lock takes (low, high) whatever the old/new order; the fake asserts low < high.
    let mut old = Inv::current(90, "90");
    old.chain_root_id = Some(70);
    let store = FakeStore::seeded(&[old, Inv::received(85, "85")]);
    store.add_prompt("t", 90, 85);
    let mut req = ui(90, 85, Some("t"));
    req.expected_old_version = 2;
    run(&store, &req).unwrap();
    assert_eq!(store.inv(85).chain_root_id, Some(70));
}

#[test]
fn invoice_confirm_wa_lock_order() {
    let store = seeded();
    store.add_claim("wamid.1");
    run(&store, &wa(82, 83, Some(TOKEN), "wamid.1")).unwrap();
    let log = store.log();
    assert_eq!(log[0], step("msg_claim", Mode::ForUpdate));
    assert_eq!(log, expected(&CONFIRM_WA_PLAN, "sheet_not_posted", true));
}

#[test]
fn invoice_confirm_wa_without_claim_is_2025() {
    let store = seeded();
    let err = run(&store, &wa(82, 83, Some(TOKEN), "wamid.gone")).unwrap_err();
    assert_eq!(
        (err.code(), err.name(), err.http()),
        (2025, "MSG_CLAIM_REQUIRED", Some(409))
    );
    assert_eq!(store.writes(), 0);
    assert_eq!(store.log(), [step("msg_claim", Mode::ForUpdate)]);
}

#[test]
fn invoice_confirm_zero_row_new_cas_is_2019() {
    let store = seeded();
    let mut req = ui(82, 83, Some(TOKEN));
    req.expected_new_version = 7;
    let err = run(&store, &req).unwrap_err();
    assert_eq!(err.code(), 2019);
    let log = store.log();
    for t in [
        "settlement",
        "note",
        "invoice_adjust",
        "outbox",
        "ledger_head",
    ] {
        assert!(!log.iter().any(|(x, _)| x == t), "{t} after a 0-row CAS");
    }
    assert!(store.state().adjust_inputs.is_empty());
    assert!(store.outbox().is_empty());
}

#[test]
fn invoice_confirm_zero_row_old_cas_is_2019() {
    let store = seeded();
    let mut req = ui(82, 83, Some(TOKEN));
    req.expected_old_version = 1;
    assert_eq!(run(&store, &req).unwrap_err().code(), 2019);
    // The new row is never made CURRENT first.
    assert!(
        !store
            .state()
            .sql
            .contains(&toolaah_docs::invoice::sql::INVOICE_CURRENT_NEW_CAS)
    );
    assert_eq!(store.inv(83).status, InvoiceStatus::Received);
}

#[test]
fn invoice_confirm_new_cas_unique_is_2019_and_check_is_2020() {
    let store = FakeStore {
        fail_new_cas: Some(StoreError::Unique),
        ..seeded()
    };
    assert_eq!(
        run(&store, &ui(82, 83, Some(TOKEN))).unwrap_err().code(),
        2019
    );
    let store = FakeStore {
        fail_new_cas: Some(StoreError::Check),
        ..seeded()
    };
    assert_eq!(
        run(&store, &ui(82, 83, Some(TOKEN))).unwrap_err().code(),
        2020
    );
    assert!(store.state().adjust_inputs.is_empty());
}

#[test]
fn invoice_confirm_replay_returns_first_result() {
    let store = seeded();
    let first = run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    let writes = store.writes();
    let outbox = store.outbox().len();
    let events = store.events().len();
    let again = run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(again, first);
    assert_eq!(store.writes(), writes, "replay writes nothing");
    assert_eq!(store.outbox().len(), outbox);
    assert_eq!(store.events().len(), events);
    assert_eq!(store.state().adjusts.len(), 1);
}

// CR-064 R-6: confirm stamps `issued_at` on the new row only; the old row keeps its stamp.
#[test]
fn invoice_issue_confirm_stamps_new_row_only() {
    let store = seeded();
    let old_before = store.inv(82).issued_at;
    assert!(old_before.is_some());
    assert_eq!(store.inv(83).issued_at, None);
    run(&store, &ui(82, 83, Some(TOKEN))).unwrap();
    assert_eq!(store.inv(82).issued_at, old_before);
    let new = store.inv(83);
    assert_eq!(new.status, InvoiceStatus::Current);
    assert!(new.issued_at.is_some());
    assert_ne!(new.issued_at, old_before);
    // The CAS on the new row is the last invoice write.
    let log = store.log();
    let last_invoice_write = log
        .iter()
        .rposition(|(t, m)| t == "invoice" && matches!(m, Mode::Insert | Mode::Update))
        .unwrap();
    let new_cas = store
        .state()
        .sql
        .iter()
        .filter(|s| crate::lint::classify(s).unwrap().is_some())
        .position(|s| *s == toolaah_docs::invoice::sql::INVOICE_CURRENT_NEW_CAS)
        .unwrap();
    assert_eq!(last_invoice_write, new_cas);
}

#[test]
fn invoice_issue_confirm_already_issued_new_is_2019() {
    let store = seeded();
    store.update_inv(83, |r| r.issued_at = Some(7));
    let err = run(&store, &ui(82, 83, Some(TOKEN))).unwrap_err();
    assert_eq!((err.code(), err.name()), (2019, "INVOICE_STATE"));
    let new = store.inv(83);
    assert_eq!(new.status, InvoiceStatus::Received);
    assert_eq!(new.issued_at, Some(7));
    assert!(store.outbox().is_empty());
    assert!(!store.log().iter().any(|(t, _)| t == "ledger_head"));
}
