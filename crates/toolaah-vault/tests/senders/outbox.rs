//! WhatsApp and manual: one txn, one `wa_file` enqueue, one commit, payload per the module doc.

use serde_json::{Value, json};
use toolaah_ports::{Error, OutboxKind};
use toolaah_vault::delivery::PackSender;
use toolaah_vault::senders::VaultSender;

use crate::{FakeMail, FakeStore, block_on, payload, request};

fn assert_one_wa_file_row(
    sender: &VaultSender<FakeMail>,
    store: &FakeStore,
    method: &str,
) -> Result<(), Error> {
    block_on(sender.send(request(42, "120363@g.us", &[5, 3, 9])))?;

    let log = store.log();
    assert_eq!(log.txs, 1, "{method}: one txn");
    assert_eq!(log.enqueues.len(), 1, "{method}: one row");
    assert_eq!(log.commits, 1, "{method}: one commit");
    assert_eq!(log.rollbacks, 0, "{method}: nothing rolled back");
    let (kind, text) = log
        .enqueues
        .first()
        .cloned()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(kind, OutboxKind::WaFile, "{method}");

    let row = payload(&text);
    assert_eq!(row.get("chat_jid"), Some(&json!("120363@g.us")), "{method}");
    assert_eq!(row.get("reply_to"), Some(&Value::Null), "{method}");
    assert_eq!(row.get("method"), Some(&json!(method)), "{method}");
    assert_eq!(row.get("vault_id"), Some(&json!(42)), "{method}");
    assert_eq!(
        row.get("doc_version_ids"),
        Some(&json!([5, 3, 9])),
        "{method}: pack order kept"
    );
    assert_eq!(row.len(), 5, "{method}: no other keys in {text}");
    Ok(())
}

#[test]
fn whatsapp_enqueues_one_wa_file_row() -> Result<(), Error> {
    let store = FakeStore::new();
    assert_one_wa_file_row(&store.whatsapp(), &store, "whatsapp")
}

#[test]
fn manual_enqueues_one_wa_file_row() -> Result<(), Error> {
    let store = FakeStore::new();
    assert_one_wa_file_row(&store.manual(), &store, "manual")
}

#[test]
fn target_with_quotes_stays_one_json_string() -> Result<(), Error> {
    let store = FakeStore::new();
    let sender: VaultSender<FakeMail> = store.whatsapp();
    block_on(sender.send(request(1, "a\"b\\c", &[1])))?;
    let log = store.log();
    let (_, text) = log
        .enqueues
        .first()
        .cloned()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(payload(&text).get("chat_jid"), Some(&json!("a\"b\\c")));
    Ok(())
}
