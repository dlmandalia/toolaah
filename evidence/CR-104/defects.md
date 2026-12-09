# CR-104 defects for the merger

Follow-ups found while building the invoice block (issue #696, ADR-031 §2 option A). None is fixed
here: each needs a file outside CR-104's owned paths or work outside its scope.

| item | why outside scope | owner |
|---|---|---|
| **(a)** `04-lld/09-delta-v048-txn.md` §3 (confirm) does not list the new step: the unlocked `DO_CURRENT_REV` read after the replay check and before CAS 1, the 2019 `INVOICE_STATE` block while the old invoice's DO is still at rev 0 (or has no ISSUED number), and the 1001 `VALIDATION` refusal when, after a `-Rk` reissue, the new invoice's `do_id` names another DO (a missing `do_id` passes and inherits the old one through CR-082, Lakshmana ruling 10-12 option B). | `04-lld/**` is not an owned path; the spec records the drift here instead | Nila (LLD) |
| **(b)** ADR-031 is not in this checkout (nor in `decisions/` or `docs/decisions/`); the issue's binding ruling and the intake answer (option (a): current revision `-R1` or later) were the rule. | The ADR file lives in the kitchen repo | Lakshmana (docs) |
| **(c)** No PostgreSQL `InvoiceStore` adapter exists, so `confirm` itself (the block, the `do_id` match, zero writes on refusal, the replay) is proven on the fake store in `crates/toolaah-docs/tests/invoice/do_block.rs`, and the SQL it adds or changes (`DO_CURRENT_REV`, `INVOICE_LOCK_PAIR` with `do_id`) on PostgreSQL 16 in `crates/toolaah-docs/tests/raw_sql_invoice/cr104.rs`. An end-to-end confirm on PostgreSQL waits for the adapter. | Writing the adapter is out of scope | M14 follow-up |
