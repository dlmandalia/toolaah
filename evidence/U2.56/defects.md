# U2.56 defects and merger glue

U2.56 stays inside its owned paths (issue #415 `owned_paths`). The items below need code this unit
does not own. Each one is reached through a seam or a public constant here and is left for the merger
or the owning unit, following the U2.54 and CR-037 precedent.

## Glue for the merger

1. **2030 in `errors.toml` / `ErrorCode`.** `contracts/errors.toml` and
   `contracts/ports/src/error.rs` have no 2030 `SHORT_PICK_REFUSED` (409). The picks return the
   module-local `carry_settle_ask::ShortPickError::Refused`, which carries `CODE = 2030`,
   `NAME = "SHORT_PICK_REFUSED"` and `HTTP_STATUS = 409`. Add the `ErrorCode` variant and map
   `Refused` to it at the route.
2. **Wire `ShortSettleNote` to U2.57.** Implement `carry_settle_ask::ShortSettleNote` in wiring over
   `toolaah_notes::short_settle_note::issue`: map `ShortSettleIssue` to `ShortSettle` (the
   `short_settle_sign` rule comes from config), map `ShortSettleOutcome::{NotStamped, ZeroDiff,
   Issued}` to `ShortSettleNoteOutcome`, with `sign_rule = ShortSettleSign::as_str()`. On `Issued`,
   return the note's events and outbox rows instead of writing them, so the pick writes them at the
   F8 `outbox` and `ledger_head` slots.
3. **Wire `SqlCarrySettleAskHook` into `ExtraShort`.** Construct it in core-bin with the LKS Delivery
   `chat_jid` (caller config, `toolaah-wa-parse` groups) and the ASK series issuer, and pass it as the
   `CarrySettleAskHook` of `ExtraShort` (U1.41).
4. **Call `expire_carry_settle_ask_on_fill`** from the filling-delivery path (handover / receipt) at
   the `ask` slot when the delivery leaves `pending <= 0`. It is the only EXPIRED writer for
   `carry_settle`.
5. **Add `ASK_EXPIRY_EXCLUDE_CARRY_SETTLE`** (`AND kind <> 'carry_settle'`) to every ask-expiry
   statement once one exists. At build time (`origin/main` 3a70072) no ask-expiry statement exists in
   `crates/`. `toolaah-notes` settle C-2 expires an old `settle_prem` ask by id, not by age, so it is
   unaffected.
6. **`note` / `note_number` lines in `contracts/sql/lock_order.txt`.** ADR-020 §6 puts them between
   `series` and `ask`. The path test (`carry_settle_ask_paths_ascending_against_lock_order`) ranks them
   there until the file lists them.
7. **Seed the settings `fr60_delivery_jid` and `default_issuer`.** 0213 n>0 reads both (latest `ver`)
   and raises `toolaah:0213_config` with zero writes when either is missing. n=0 on main needs neither.
8. **`bench_short_settle_txn` (U3.31).** No bench was added here.

## Blocker (needs a human: protected test)

0. **`tests/e2e/cr_034_settle_stamp/tests.rs` `cr034_h13_hook_called_from_nowhere_yet` fails.** The
   CR-034 holdout guard asserts that no file under `crates/` outside
   `extra_short/closed_short_stamp.rs` and `tests/extra_short/` mentions `stamp_settle_closed_short` or
   `SETTLE_CLOSED_SHORT_STAMP_SQL` ("settle hook is wired by U2.56 only; no caller may exist in this
   CR"). U2.56 spec Req 8 step 3 requires the settle pick to call `stamp_settle_closed_short`, and
   Req 14 tests check it, so `crates/toolaah-delivery/src/carry_settle_ask/picks.rs` and
   `crates/toolaah-delivery/tests/carry_settle_ask/*.rs` trip it. `tests/**` is protected, so the
   builder cannot change it. A human needs to retire h13 or let it accept
   `crates/toolaah-delivery/{src,tests}/carry_settle_ask/` now that U2.56 is the caller. Until then
   `factory/checks.sh` fails on `cargo test -p toolaah-e2e --lib`.
   **Resolved 2026-12-04:** ruling (Lakshmana for Dipen, 23:40 IST) kept h13 and allowed this unit to
   widen its allow-list to `crates/toolaah-delivery/{src,tests}/carry_settle_ask/`. Only the
   allow-list changed; the hook, the SQL and the other assertions are untouched.

## Notes found while building

9. **Ask numbers share one `q_no` namespace.** `ask.q_no` is globally unique (0005). U2.56 numbers its
   asks from the `series` row `kind='ASK'` per issuer and FY, as the spec says. Two problems for the
   merger to settle with the asks owner:
   - `toolaah-notes` settle documents a separate `kind='Q'` series for `settle_prem` asks, and
     `toolaah-asks` `AskStore::next_q_seq` has no SQL adapter yet. If they number from a different
     series, the same `Q-nnn` can collide on `ask_q_no_key` (23505). All ask openers should share one
     series.
   - The series resets each FY, so `Q-001` comes round again on 1 April and would collide with last
     year's `Q-001`. Either keep one series row for all years or put the FY in `q_no`.
10. **FY label.** The spec assumed no FY formatter exists and asked for `YYYY-YY`. One exists now:
    `toolaah_notes::note::fy_label` gives `YY-YY` (e.g. `26-27`) for the CN/DN series. The ASK series
    `fy` uses the same `YY-YY` form in SQL so all series rows share one format.
11. **Trade lock reads `version`.** Settle step 1 is `SELECT version FROM trade WHERE id = $1 FOR
    UPDATE` (txn.md §2 writes `SELECT id`). It is the same row lock; the version is the FR-162 event
    `version` (the stamp bumps it by 1 on settle).
12. **`EXTRA_BILLED` needs `invoice_line`.** The 0212 guard reads `invoice_line` (q2), which U2.52 has
    not landed. Until it does, an `EXTRA_BILLED` insert fails on the missing relation. The psql evidence
    uses a stand-in table.
13. **`Idem::finish` on the UI pick.** The UI pick has no step 0 fence, so `Idem::finish` (step 7)
    updates the `msg_claim` row after `ask`, out of the F8 order. This follows the spec (both channels
    claim and finish through `Idem`; only WA takes the fence).
14. **No DB-backed Rust test harness.** The SQL behaviour is proven by `evidence/U2.56/sql/run.sh`
    against the `compose.test.yml` db profile (`sql-linux.log`). `run.sh` runs the exact `*_SQL`
    constants from the crate (generated with `rust_consts.py`), so the psql checks cannot drift from the
    Rust statement texts.
    2026-12-06: the WA fence now has a real-database test under `tests/carry_settle_ask/pg/` (issue #635);
    it found `MSG_CLAIM_FENCE_SQL` and `TRADE_LOCK_SQL` reading `int` columns, both now cast to `bigint`.
