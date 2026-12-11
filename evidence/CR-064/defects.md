# CR-064 defects and name mapping (2026-12-06)

## Q-1 / Q-3 real-name check

No migration on `main` defines `invoice_line`, `invoice.issued_at` or `invoice_line.net_id`.
U2.61 adds them in a later migration (`0214` is already taken by
`0214_note_settlement_nullable.sql`). Until it lands, this unit uses these names:

| Name used | Source | Status |
|---|---|---|
| `invoice.issued_at` (Q-1: issued means `issued_at IS NOT NULL`; v048 status has no ISSUED) | LLD `12-delta-v061-data.md`, guards §1 R-6 | pending U2.61 |
| `invoice_line.id` | `contracts/sql/0212_extra_short_settlement_event.sql` | exists in 0212's reads |
| `invoice_line.trade_id` | `contracts/sql/0212_extra_short_settlement_event.sql` | exists in 0212's reads |
| `invoice_line.rate_paise` | `contracts/sql/0212_extra_short_settlement_event.sql` | exists in 0212's reads |
| `invoice_line.invoice_id` (Q-3) | LLD `12-delta-v061-data.md` | pending U2.61 |
| `invoice_line.net_id` | LLD `12-delta-v061-data.md` (`num_nonnulls(trade_id, net_id) = 1`, `ux_inv_line_net`) | pending U2.61 |
| `invoice_line.amount_p` | LLD `12-delta-v061-data.md` | pending U2.61 |

Statements that use them: `sql::INVOICE_FIRST_CURRENT_CAS`, `sql::INVOICE_CURRENT_NEW_CAS`,
`sql::INVOICE_LOCK_CURRENT_BY_ROOT` and `sql::INVOICE_LINE_INSERT`. If U2.61 lands a different
name, only these constants (and `tests/invoice/first_current.rs`
`invoice_issue_cas_stamps_issued_at`) change; no semantic change.

## D1: issue CAS needs `invoice.issued_at` before it runs on Postgres

Both RECEIVED -> CURRENT CAS statements now set `issued_at = clock_timestamp()` and require
`issued_at IS NULL` (R-6). On a database without the U2.61 column they fail with 42703. The
in-crate tests use `FakeStore`; no test in this repo runs these statements on Postgres today
(`toolaah_docs::invoice::sql` has no caller outside the invoice module). U2.61 must land the
column before the invoice txns run against a real database.

## D2: `invoice_line` slot

`contracts/sql/lock_order.txt` has no `invoice_line` entry. Per the LLD, lines are written at the
`invoice` slot; the lint in `tests/invoice/lint.rs` aliases `invoice_line` to `invoice` (as it
aliases `dest_jid` to `setting`). `lock_order.txt` is not edited.

## D3: `refused()` mapping for the two new variants (ruling-0720 item 3, 2026-12-06)

`crates/toolaah-core-bin/src/wire/invoice.rs` `refused()` now maps
`InvoiceError::AmountOverflow` and `InvoiceError::LineTarget` on the existing
`InvoiceError::Triggers(_)` arm: `Problem::from(Error::new(ErrorCode::Internal, ..))`, a 500
internal problem. That one line is the only edit in the file.

No test for it in `crates/toolaah-docs/tests/invoice/**`: core-bin is not reachable from there.
`toolaah-docs` is a dependency of `toolaah-core-bin`, not the other way round, and `refused()` is a
private fn. The existing `refused()` tests are in `crates/toolaah-core-bin/tests/wire_invoice.rs`
(2019 / 2023 / 2025 / 409 paths). None of them reaches the internal arm, and that file is outside
this unit's `owned_paths`. The arm is therefore covered by the compiler (the `match` has no
wildcard, so a missing variant fails `cargo check --workspace`) and by `tests/invoice/net_line.rs`,
which asserts both variants carry the INTERNAL code and HTTP 500. A wire-level test for the
internal arm is left to the U2.53 owner.
