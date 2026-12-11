# U2.63 defects and follow-ups

Each item is outside this unit's owned paths. It is either scoped out by the spec or found while
building this unit.

a. **2031 and 2032 are missing from `contracts/errors.toml` and `ErrorCode`.** `NetAskError` holds
   2030 and 2031 crate-locally (`REFUSED_*`, `RATE_INCOMPLETE_*`, `HTTP_STATUS`). 2024 is a port
   error whose detail starts with `NET_IMMUT_PREFIX`. The parser has `CODE_NUM = 2032` locally.
   Adding them to `contracts/ports` and `errors.toml` needs a CR. Covered by
   `unit::net_ask_error_map` and `net_fix_constants`.
b. **The `Ledger` port has no batch head CTE.** K events are K `Ledger::append` calls, the last
   calls before COMMIT. budgets §1 and §5 want one server-side `ledger_head` CTE for K events
   (head-hold < 10 ms at K = 128). That is a ports change plus a U3.32 bench
   (`bench_net_fix_link`, `bench_net_lock_holds`).
c. **Wiring.** Nothing calls `NetAsks` yet. A wiring CR must:
   - implement `NetBill` (txn2 §1 B1-B5), `NetSettle` (txn2 §5 steps 2-6) and `NetMemberRates`
     (the FR-159 own booked rate) on Postgres (U2.64);
   - route the WA reply that quotes a `net_fix` ask: `parse_net_fix`, then `fix_reply` on `Ok`;
   - map 2032 to a WA help reply with `HELP_TEXT`;
   - route the `carry` / `settle` pick words on a net `carry_settle` ask, and the UI pick, to
     `pick`;
   - put `wire::net_fix::check` on a route. The file has no `wire` fn and no route yet, as in U2.60.
d. **U2.62's first net asks have no text.** `delivery_net` inserts the first `net_fix` /
   `carry_settle` net ask with no `wa_reply` row (U2.62 defects.md e). When that is added, its texts
   must be `net_fix_ask_text(.., extra = true)` for an extra net and `net_carry_settle_ask_text` for
   a short net (R8), built in SQL the same way as `NET_FIX_ASK_OUTBOX_SQL`.
e. **Text columns through `Tx::fetch_i64`.** The carry's `inv_no` is `invoice.invoice_no` (text). The
   `Tx` port only decodes `bigint`, so the carry reads the byte length and then 8-byte chunks
   (`INVOICE_NO_LEN_SQL`, `INVOICE_NO_CHUNK_SQL`, the same pattern as `toolaah-notes`
   `HEAD_HASH_CHUNK`). The cap is 64 bytes. A text fetch on the port would replace this and needs a
   ports CR.
f. **The F8 rank check exempts the settle stamp.** `FIX_SETTLE_PATH` lists `trade` UPDATE after
   `delivery_net` (txn2 §5: net CAS at step 2, N1 stamp at step 4). Those member rows are held since
   step 1, so the UPDATE takes no new lock. `paths::net_ask_paths_ascending_against_lock_order`
   ranks only lock-taking steps. The U2.65 F8 lint should use the same rule.
g. **The 2030 pre-read.** `fix_reply` runs a plain read of the OPEN, unanswered, kind- and
   net-pinned ask before any write. So a stale or foreign ask is 2030 with 0 statements written and
   0 bill or settle calls (criteria 5 and 7). The m4-pinned CAS still decides under a race; that
   path is tested by forcing the read past.
h. **No real-database run.** As the spec asks, the tests use the in-memory fake and seam doubles.
   A Postgres run of these statements (including the `$2::int` / `$4` text binds and the `bit(64)`
   chunk read) comes with U2.64 wiring or U3.32.
