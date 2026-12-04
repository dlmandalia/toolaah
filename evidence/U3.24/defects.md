# U3.24 defects and follow-ups

Found while building the M38 settle bench. Nothing here is fixed by U3.24 (owned paths are
`crates/toolaah-notes/benches/settle.rs`, `ops/bench/settle/**` and `evidence/U3.24/**`).
No `defects/D-<nnn>.md` is filed; D-62x stays as accepted.

## (a) The real-VPS G7 run needs a Postgres-backed settle store

- **Owner:** M38 wiring in core-bin (Postgres impls of U2.27 `SettleStore` and U2.26 `NoteStore`
  over M01 `Db`/`Tx`), plus M09 U2.30 for the `Cutter` impl over `toolaah_trade::cut_qty`.
- U2.27 `src/settle.rs` says "the Postgres impls and the M09 `Cutter` impl are wiring work"; no
  merged unit provides them. The bench therefore runs the real `Settle` confirm over in-file fakes
  and injects G-VPS limits (`gvps` profile). Its numbers are not the G7 measurement on the primary
  PC and VPS. Once the store exists, the same bench body can take it in place of the fakes; the
  step attribution (one store method per statement) stays the same.

## (b) The F17 UI saves and re-allot are modelled, not driven through core-bin HTTP

- **Owner:** M35 G7 run (U2.18 `bench_rss` / `ops/bench/common/**`) for the HTTP path; M10
  re-allot (`AllotService::reallot`) and core-bin routes for the real writes.
- In the `burst` config the 20 saves and the re-allot are fake txns that take the shared
  `ledger_head` and pay the same COMMIT wait as a real write. What this shows is head contention
  from 2 settles against 21 other writes, not the save handler cost.
- Finding: with every write serialized on `ledger_head` through its COMMIT wait, the last write of
  the burst waits for about 23 x the mean COMMIT wait. `ui_save` p99 <= 500 therefore needs a mean
  COMMIT wait of about 21 ms or less at G-VPS; the injected distribution (README) has a mean of
  about 12 ms with p99 40 + 10. The p99 limits alone do not decide F17, so the G7 run on the real
  VPS should record the mean COMMIT wait next to the p99 (budgets §4 owner: LLD budgets, Nila).

## (c) Note edit/cancel (budgets §1b) and the M16 `-Rn` row are not benched here

- **Owner:** U3.24 follow-up; the paths belong to M38 U2.26 `NoteService` (`edit_in`/`cancel_in`)
  and M16 U2.38 (DO `-Rn`, `do_number`).
- Benching them needs a second set of fakes (note lock, supersede, max rev, burn; and the M16
  store), which the spec left out. Budgets §2 rows "M38 note edit/cancel" and "M16 do `-Rn`" stay
  ASSUME until then.

## (d) Steps written as `NA`

- **Owner:** -
- None. Every `settle.csv` step is told apart by the port or store method called: `Db::tx`
  (pool), `claim_lock` (fence), `trade_lock`/`stored`/`ask_state` (trade + F6), `Cutter::cut`
  (alloc), `invoice_issuer`/`series_lock` (series), `settlement_insert` through `number_insert`
  (settle CTE), `ask_answer`, `claim_done`, `head_lock` (RT1), `head_write` (RT2), `Tx::commit`.

## (e) Doc drift: the "settlement + note + note_number one CTE" step is 5 statements, and step 5 is read twice

- **Owner:** M38 U2.27 `src/settle.rs` / U2.26 `src/note.rs`; LLD `05-delta-v027-budgets.md` §1
  (Nila) if the statement count is accepted as is.
- Budgets §1 budgets one CTE (3 ms) for settlement + note + note_number. U2.27 runs
  `settlement_insert`, then `Notes::issue`, which repeats `invoice_issuer` and `series_lock` (the
  row is already held from step 5) and then runs `series_advance`, `note_insert` and
  `number_insert`: 6 statements where the LLD has 1. At local statement cost this stays inside the
  3 ms step under `gvps` (about 1.1 ms, `settle_cte_ms` in `run-linux/settle.csv`), but on a real
  store each is a round trip. Either collapse them or update the budget row.
