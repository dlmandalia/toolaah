//! FR-156 prompt (txn.md §6; api.md §1 `POST /v1/invoices/{new}/bind-prompt`).

use toolaah_docs::invoice::{
    BIND_PROMPT_PLAN, BindPrompt, InvoiceError, InvoiceStatus, LksNotice, bind_prompt,
};

use crate::lint::Mode;
use crate::support::{FakeStore, Inv, SeqTokens, block_on, expected, step, stub_tx};

fn run(
    store: &FakeStore,
    tokens: &SeqTokens,
    old: i64,
    new: i64,
) -> Result<BindPrompt, InvoiceError> {
    let (mut tx, _) = stub_tx();
    block_on(bind_prompt(store, tokens, &mut tx, old, new, "system"))
}

fn seeded() -> FakeStore {
    FakeStore::seeded(&[Inv::current(82, "82"), Inv::received(83, "83")])
}

#[test]
fn invoice_bind_prompt_token_and_text() {
    let store = seeded();
    let out = run(&store, &SeqTokens::default(), 82, 83).unwrap();
    assert_eq!(
        out,
        BindPrompt {
            token: "tok-1".to_owned(),
            prompt: "Inv 83 replaces 82?".to_owned(),
        }
    );
    assert_eq!(store.state().prompts, [("tok-1".to_owned(), 82, 83)]);
    assert_eq!(
        store.log(),
        [
            step("invoice", Mode::ForShare),
            step("invoice_bind_prompt", Mode::Insert),
            step("outbox", Mode::Insert),
            step("ledger_head", Mode::ForUpdate),
        ]
    );
    assert_eq!(store.log(), expected(&BIND_PROMPT_PLAN, "new_prompt", true));
    assert_eq!(
        store.outbox()[0].notice,
        Some(LksNotice::Prompt {
            token: "tok-1".to_owned(),
            old_invoice_id: 82,
            new_invoice_id: 83,
            text: "Inv 83 replaces 82?".to_owned(),
        })
    );
}

#[test]
fn invoice_bind_prompt_unique_pair_same_token() {
    let store = seeded();
    let tokens = SeqTokens::default();
    let first = run(&store, &tokens, 82, 83).unwrap();
    let before = store.log().len();
    let outbox = store.outbox().len();
    let again = run(&store, &tokens, 82, 83).unwrap();
    assert_eq!(
        again, first,
        "UNIQUE(old, new): a repeat returns the same token"
    );
    assert_eq!(store.state().prompts.len(), 1);
    assert_eq!(store.outbox().len(), outbox);
    assert_eq!(
        store.log()[before..].to_vec(),
        expected(&BIND_PROMPT_PLAN, "repeat_prompt", true)
    );
}

#[test]
fn invoice_bind_prompt_no_cas() {
    let store = seeded();
    run(&store, &SeqTokens::default(), 82, 83).unwrap();
    let inv: Vec<Mode> = store
        .log()
        .into_iter()
        .filter(|(t, _)| t == "invoice")
        .map(|(_, m)| m)
        .collect();
    assert_eq!(inv, [Mode::ForShare]);
    // The prompt alone binds nothing.
    assert_eq!(store.inv(82), Inv::current(82, "82"));
    assert_eq!(store.inv(83), Inv::received(83, "83"));
    assert_eq!(store.inv(83).status, InvoiceStatus::Received);
}

#[test]
fn invoice_bind_prompt_new_not_received_is_2019() {
    let store = FakeStore::seeded(&[Inv::current(82, "82"), Inv::current(83, "83")]);
    let err = run(&store, &SeqTokens::default(), 82, 83).unwrap_err();
    assert_eq!(err.code(), 2019);
    assert_eq!(store.writes(), 0);
}
