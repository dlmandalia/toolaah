# CR-146 defects: no mail crate, SMTP settings or vault contract fields (2026-12-14)

CR-146 (#820) asked for a real `MailTransport` (trait in
`crates/toolaah-vault/src/senders/mod.rs`) over a mail transport the workspace already depends
on, and said: "if none exists, do NOT add one: record `evidence/CR-146/defects.md` naming the
needed crate and its licence for Vibhishana and stop." None exists. Per the 14-12 ruling on #820
(no mail crate approved, SMTP settings a separate CR, `vaults.yaml` fields dropped), this is a
defects-only outcome: this file is the only change, with no Rust, `Cargo.toml`, `Cargo.lock`,
contract, settings or test edit.

The `VaultDelivery` slot therefore stays unset in `Mode::Prod`, and the G7 blocker in
`evidence/U2.00q/remaining.md` (`VaultDelivery` row) stays open.

Every quote below is from the base `origin/main` 3811850f.

## D1: no mail transport crate in the workspace (owner: Vibhishana for the crate and licence)

`crates/toolaah-vault/Cargo.toml` lines 13-17:

```toml
[dependencies]
serde_json = { workspace = true }
sqlx = { workspace = true, optional = true }
toolaah-ports = { workspace = true }
toolaah-types = { workspace = true }
```

No mail, SMTP or TLS crate is in the root `Cargo.toml` or any crate's `Cargo.toml`:

```text
$ grep -n -i -E 'lettre|smtp|mail|rustls|native-tls|openssl|tls' Cargo.toml crates/*/Cargo.toml
$ echo $?
1
```

`Cargo.lock` has no `lettre`, `rustls`, `native-tls` or `openssl` package:

```text
$ grep -n -E 'lettre|rustls|native-tls|openssl' Cargo.lock
$ echo $?
1
```

Needed crate:

| Crate    | Features (to be confirmed by whoever adds the crate)                 | Licence                     |
|----------|----------------------------------------------------------------------|-----------------------------|
| `lettre` | `smtp-transport`, `tokio1`, `tokio1-rustls-tls`, `builder`           | MIT, as the crate declares it |

The licence could not be confirmed from inside the repo, because `lettre` is not in `Cargo.lock`
(and so neither its manifest nor its licence file is available here). The feature names are not
checked for the same reason. The licence decision is Vibhishana's.

Adding the crate means editing the root `Cargo.toml` (`[workspace.dependencies]`) and
`Cargo.lock`, which are outside CR-146's owned paths (`crates/toolaah-vault/**`,
`crates/toolaah-core-bin/src/wire/vault.rs`, `crates/toolaah-core-bin/tests/wire_vault_delivery.rs`,
`evidence/CR-146/**`). Not approved here (14-12 ruling on #820, answer 1).

## D2: no SMTP settings keys (separate CR; owner M04 settings/schema, M17 transport)

No `smtp` key exists in `crates/toolaah-settings` or `contracts/`. The only hit is a doc comment:

```text
$ grep -rn -i smtp crates/toolaah-settings contracts/
contracts/ports/src/dto.rs:1221:    /// `email` via SMTP (sql/0004 `vault.delivery_method`).
```

The keys a real transport needs, as named in `evidence/CR-071/defects.md` D1:

| Key (proposed)    | What                                                                                   |
|-------------------|----------------------------------------------------------------------------------------|
| `smtp.host`       | SMTP server host                                                                       |
| `smtp.port`       | SMTP server port                                                                       |
| `smtp.from`       | From address of vault mails                                                            |
| `smtp.credential` | Reference to a secret file holding the credential, never the value (NFR-6)             |
| `smtp.timeout_s`  | Send timeout, 30 s (`04-lld/01-budgets-core.md` line 18, M17: "SMTP timeout 30 s")     |

These keys need a separate CR (owner M04 settings/schema, M17 transport), filed only if a mail
crate is approved (14-12 ruling on #820, answer 2). The mail provider and the credentials are not
chosen.

## D3: vault template and delivery-method fields not on the wire (M00 contracts CR)

`contracts/openapi/paths/vaults.yaml` line 3:

```yaml
# Delivery method fields are not on the wire yet (open with Dipen).
```

This is the FR-122 gap recorded in `evidence/U2.07/defects.md` row 5 ("Vault list with template
and method (FR-122)"), owners "M00 contracts (vaults.yaml), W1 M17 crate owner, U2.06 for the
`VaultDelivery`/`TemplateStore` wiring". `contracts/**` is read-only for CR-146 and the fields
were dropped from this CR (14-12 ruling on #820, answer 3), so the template and delivery-method
fields need an M00 contracts CR.

## D4: what stays open (owner: CR-071 follow-up, #616)

- The `VaultDelivery` slot is unset in `Mode::Prod`; prod core boot still exits 4 on it (G7).
- `crates/toolaah-core-bin/src/wire/vault.rs` and
  `crates/toolaah-core-bin/tests/wire_vault_delivery.rs` are not created: neither exists on the
  base, and nothing can build the slot without a real transport. `evidence/CR-071/defects.md` D3
  gives what `core-bin` must build once one exists:
  `PgVaultDelivery::new(pool, VaultSender::email(<real transport>), VaultSender::whatsapp(db, outbox), VaultSender::manual(db, outbox))`.
- `Mail` carries only doc version ids, not file bytes. `crates/toolaah-vault/src/senders/mod.rs`
  line 57:

  ```rust
      /// The pack's doc versions, in pack order; the transport fetches and attaches the files.
  ```

  So the real transport also needs a way to read the document bytes (a doc store port or
  similar), which no `MailTransport` impl has today. The module doc (line 5-6) still reads "Only
  test fakes implement [`MailTransport`] today".
- Cross-references: `evidence/CR-071/defects.md` D1 (SMTP keys, no mail crate) and D3 (`core-bin`
  wiring), and `evidence/U2.00q/defects.md` row 5 (`VaultDelivery`, owner "CR-071 follow-up, #616
  (M04/M17)").

## Citation note: `evidence/U2.00q/remaining.md` exists on the base

The issue cites `evidence/U2.00q/remaining.md`. Intake noted it was missing from the main checkout;
it is present on this branch's base (`origin/main` 3811850f). Its `VaultDelivery` row, line 23:

```text
| `VaultDelivery` (M17) | unset: no real `MailTransport` for the email sender | owner: CR-071 follow-up (#616), defects.md 5 |
```
