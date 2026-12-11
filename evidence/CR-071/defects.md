# CR-071 defects: follow-ups for the merger (2026-12-06)

CR-071 (#616) adds `crates/toolaah-vault/src/senders/mod.rs`: `VaultSender<M: MailTransport>`, one
`PackSender` type for the `email`, `whatsapp` and `manual` slots of `Delivery::new` and
`PgVaultDelivery::new`. WhatsApp and manual each write one `wa_file` outbox row in their own
transaction; email calls a `MailTransport` seam that only test fakes implement. That closes
`evidence/U2.00h/defects.md` row b for the type, and row c (stale module doc) in
`delivery/mod.rs`. `evidence/U2.00h/**` is outside this CR and is left as it is.

The items below are not fixed here. Each is for a follow-up CR or a ruling.

## D1: no SMTP settings keys for the real `MailTransport` (follow-up CR; owner M04/M17)

No SMTP key exists on main (`crates/toolaah-settings` and `contracts/` have none) and no mail crate
is in the workspace. Per the ruling on #616 (answer 1a), this CR adds only the `MailTransport` seam.
The follow-up real transport needs these settings, named here, not guessed:

| Key (proposed)      | What                                                                     |
|---------------------|--------------------------------------------------------------------------|
| `smtp.host`         | SMTP server host                                                          |
| `smtp.port`         | SMTP server port                                                          |
| `smtp.from`         | From address of vault mails                                               |
| `smtp.credential`   | Reference to a secret file holding the credential, never the value (NFR-6) |
| `smtp.timeout_s`    | Send timeout, 30 s (04-lld/01-budgets-core M17: "SMTP timeout 30 s")      |

Owner M04 (settings, schema) and M17 (transport). The mail provider and the credentials are
Dipen's; none is chosen here. Escalated.

## D2: `wa_file` payload contract defined here; the bridge item has one `doc_ref` (contract follow-up)

The `wa_file` payload in the `senders` module doc is defined by this CR, because main had none for
a file send to a chat (`evidence/U2.02/defects.md` item 4 already records that `vault_deliver` has
no payload contract):

```json
{"chat_jid": "<target>", "reply_to": null, "method": "whatsapp" | "manual",
 "vault_id": <i64>, "doc_version_ids": [<i64>, ...]}
```

One row carries the whole pack (`doc_version_ids`, in pack order). The bridge item
(`contracts/schemas/wa_outbox.schema.json`) carries a single `doc_ref` string. The not-yet-written
`WaOutboxSource` (`crates/toolaah-api/src/routes/wa.rs`, M21/U2.08) must expand one row into one
file item per doc, in order, and map each `DocVersionId` to a `doc_ref`. Neither the expansion nor
the `DocVersionId` to `doc_ref` mapping exists on main. Escalated as a contract follow-up; the
approver may also want Dipen to confirm one row per pack rather than one row per doc.

## D3: `core-bin` wiring and the M21 handoff are still needed for `Mode::Prod` (U2.00q)

`VaultSender` exists but nothing builds it yet: `core-bin` must construct
`PgVaultDelivery::new(pool, VaultSender::email(<real transport>), VaultSender::whatsapp(db, outbox),
VaultSender::manual(db, outbox))` and set the `VaultDelivery` slot (U2.00q). Until then, and until
the real `MailTransport` of D1 exists, `Mode::Prod` still cannot set the slot.

The senders do no gate check (ruling on #616, answer 2a). The outbound gate is the M21 handoff
(`crates/toolaah-outbox/src/handoff`) of the `vault_deliver` row, which the caller must run before
`deliver`; that routing (`PortDelivery` of `vault_deliver`) is not on main and is also needed for
`Mode::Prod`.
