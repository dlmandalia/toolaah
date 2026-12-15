# CR-158 (D-638): ApplyDeal for peti trades and WaFlow wired in core-bin

Issue #862. Run logs: `linux.log` (`bash evidence/CR-158/run.sh linux`) and `windows.log` (the
same script launched from the Windows host into WSL2), against the compose.test.yml `db` profile
(127.0.0.1:55432, primary with its streaming sync standby `vps`). `red.log` is the AC10 run with the
`set_wa_flow` call commented out.

## What is wired

- `wire/wa_flow.rs` (ORDER 52): with `Deps.pg`, one `IdemService` over `PgMsgClaimStore` is set as
  `Idem` and shared by `InboundFlow` and `PetiDeal`; `set_wa_flow(InboundFlow::new(..))`. Without a
  `PgDb`, `Idem` and `WaFlow` stay unset. No I/O at wire time (`wa_flow_sets_idem_with_pg_no_io`
  asserts `pg.reads().size() == 0`).
- `wire/apply_deal.rs`: `PetiDeal`, the first prod `ApplyDeal`. No `wire` fn; `wire/mod.rs` is
  unchanged.
- `app.rs` `api_state`: one line, `wa_flow, with_wa_flow;` in the `pass!` list (approved in the
  job's feedback-1, added to the issue's owned paths). Without it the api state never gets the
  slot and `wa_routes` answers 503 3004 to a right bearer however `wire/wa_flow.rs` sets it; the
  spec's Context assumed the line was already there.

## Statement order

One `Db::tx()`; nothing is committed on any `Err` (the txn is dropped):

1. `SELECT attempt_id::bigint FROM msg_claim WHERE key = $1 AND state = 'IN_PROGRESS' AND
   attempt_id = $2 FOR UPDATE`; no row is `CLAIM_LEASE_LOST`;
2. count of `commodity WHERE active AND package_qty IS NOT NULL`, then its `id`, `package_qty`
   (`fetch_i64`) and `base_unit` (`fetch_text`);
3. count of `party_alias WHERE alias_norm = $1`, then `party_id`;
4. `create_in_tx` (CR-157: advisory lock, party, commodity, serial, trade INSERT, ref,
   after-image);
5. `Outbox::enqueue` of the 👍 `wa_react` row;
6. `Ledger::append` of the `trade.create` event (`ledger_head`);
7. `Idem::finish` with `http_status` 200, no result body (the claim DONE re-touches the row locked
   in step 1);
8. COMMIT.

`apply_deal_statement_order` checks this on a recording `Tx`: `msg_claim` lock first, `outbox`
before `ledger_head`, claim DONE last before COMMIT.

## Codes returned

| Case | Code from `apply` | Claim after `InboundFlow` close | Group note |
|---|---|---|---|
| Booking applied | `Ok` | DONE, 200 | none (👍 reaction) |
| `kind` not `trade` (`fix`, `cancel`), no side, unsure fields, no or 0 peti, no or empty party | `VALIDATION` (before any statement) | DONE, 422 | one `wa_reply` |
| Alias count not 1 (unknown party) | `VALIDATION` | DONE, 422 | one `wa_reply` |
| Peti commodity count not 1, qty overflow | `INTERNAL` | DONE, 500 | one `wa_reply` |
| Held dup key (`create_in_tx`) | `DUPLICATE_HELD` | DONE, 409 | one `wa_reply` |
| Ledger append fails (forced in `wire_wa_flow`) | `INTERNAL` | DONE, 500 | one `wa_reply` |
| No claim row for this attempt | `CLAIM_LEASE_LOST` | unchanged (`InboundFlow` drops it) | none |

## Doc drift (not owned)

`crates/toolaah-core-bin/src/wire/wa.rs:14` says "`WaFlow`, `WaParse` and `Notify` stay unset" and
`:58` says "Unset here (evidence/U2.08/defects.md): WaFlow, WaParse, Notify, AiAdapter". For
`wire::wa::wire` alone that is still true, but in the assembled state `wire/wa_flow.rs` now sets
`WaFlow` (with a `PgDb`) as well as `WaParse`, `Notify` and, with a URL, `AiAdapter`. Left for the
`wire/wa.rs` owner (see also `evidence/CR-143/defects.md` row d).

## Run notes

- `wa_flow_idem_claims_on_msg_claim_live` in `wire_wa_mount` is `#[ignore]` (ADR-041) as on
  origin/main, so each log shows 11 passed, 1 ignored; it is not a SKIP.
- `red.log`: `wire_wa_flow` 5/5 fail, `bridge_seams_router_token_file_bearer_then_200` fails with
  `(503, Some(3004))`, and `wa_flow_sets_idem_with_pg_no_io` fails on `wa_flow.is_some()`.
