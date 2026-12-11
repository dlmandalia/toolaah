//! Email: one transport call per send, with the request's target, vault and docs in order.

use toolaah_ports::Error;
use toolaah_types::VaultId;
use toolaah_vault::delivery::PackSender;
use toolaah_vault::senders::VaultSender;

use crate::{FakeMail, block_on, docs, request};

#[test]
fn email_sends_one_mail_with_pack_in_order() -> Result<(), Error> {
    let fake = FakeMail::new();
    let sender = VaultSender::email(fake.clone());
    block_on(sender.send(request(7, "desk@vault.example", &[30, 10, 20])))?;

    let calls = fake.calls();
    assert_eq!(calls.len(), 1, "exactly one mail");
    let mail = calls.first().cloned().unwrap_or_else(|| unreachable!());
    assert_eq!(mail.to, "desk@vault.example");
    assert_eq!(mail.vault_id, VaultId::new(7));
    assert_eq!(mail.docs, docs(&[30, 10, 20]), "pack order kept");
    Ok(())
}
