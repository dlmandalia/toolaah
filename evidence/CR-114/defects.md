# CR-114 defects: decisions and follow-ups for the merger (2026-12-10)

CR-114 (#738) adds `PgMsgClaimStore` in `toolaah-idem` (feature `postgres`, `src/idem/msg_claim.rs`):
the `ClaimStore` on the existing `msg_claim` table (contracts/sql/0011) with `MemStore`'s lease,
`attempt_id` and FAILED rules in DB time. `wire/wa.rs` sets the `Idem` slot to an `IdemService` over it
when `Deps.pg` is present. No migration and no file under `contracts/` changed. The `pg.rs` helpers
(`begin`, `store_err`, `map`, `lease_micros`, `internal`, `other`) are now `pub(super)` and shared; their
behaviour is unchanged. Linux evidence is in `linux.log`, Windows (WSL2 host) in `windows.log`.

## D1: the `wa.rs` slot replaces the one `wire/trades.rs` sets

There is one `idem` slot (`state.rs`). `wire/wa.rs` (ORDER 50) runs after `wire/trades.rs` (ORDER 10),
so with a `PgDb` the slot holds the WA store. Its only readers are the sweeper (`Idem::sweep`) and the
A27 shutdown `release_own`, both about `msg_claim` rules. The REST store has no sweep (CR-108 D2), and
`TradeService` holds its own `Arc` of the REST `Idem`, so nothing on the REST side loses its store.

## D2: "lease from `created_at`" read as sql/0011's `lease_until` rule

`msg_claim` has no `created_at`. The claim writes `lease_until = now() + (62.85 s - elapsed)`, where
elapsed is `clock.monotonic()` minus the caller's t0 (floored at 0). Take-over writes `now() + 62.85 s`.
Staleness is `lease_until < now()` (DB time); the `Mono` arguments are never compared.

## D3: `result` is `jsonb`; replay is JSON-equal, not byte-equal

The column is `jsonb` and other writers and readers (ASKED, ops) expect JSON documents. A present
`result` is parsed from its string (a non-JSON string fails the caller's txn); replay returns the
`jsonb` text, which can differ in whitespace and key order from what was written. AT-NFR-17-a says
"identical body": byte-exact replay would need a `text`/`bytea` column (a migration, out of scope).
**A human may want to confirm JSON-equal is enough for AT-NFR-17-a.**

## D4: a request hash on this store is `INTERNAL` with no write

`msg_claim` has no hash column. `insert_or_read`/`insert_or_read_owned` with `Some(hash)` return
`INTERNAL` before any I/O, so `IdemService::claim_request`/`claim_rest` on the WA store fail closed
instead of skipping the hash check. Rows read back with `request_hash: None`.

## D5: the 250 ms claim bound is enforced in the store over `pg.reads()`

The claim path (`insert_or_read`, `insert_or_read_owned`, `take_over`) wraps its acquire + `BEGIN` +
`SET LOCAL lock_timeout` in `tokio::time::timeout(CLAIM_ACQUIRE_TIMEOUT)`; past it the store is
`StoreError::Busy` (3004 `BUSY`), whatever the reads pool's 1 s acquire timeout is (CR-108 D4). A
dedicated claim pool stays out of scope. The sweep (`expired`, `fail`) and `release_own` use the pool's
acquire and `lock_timeout` 1 s. A row lock held past 1 s (for example by a business txn that has run
`finish` and not committed) is `55P03` `BUSY` on the claim path.

## D6: `release_own` under a held row lock

The statement is the trait doc's `UPDATE msg_claim m SET lease_until = now() FROM unnest(..)`. A row
whose DONE commits while the release waits is re-checked and skipped (`state = 'IN_PROGRESS'`). A lock
held past `lock_timeout` 1 s fails the whole batch with `BUSY` (nothing written); `app.rs` shutdown
already treats a failed release as a logged error.

## Follow-ups outside the owned paths

- `crates/toolaah-core-bin/src/wire/trades.rs` module doc: says this unit sets the M03 `Idem` slot; with
  a `PgDb` the slot is now replaced by `wire/wa.rs` (only `TradeService` keeps the REST `Idem`).
- `crates/toolaah-core-bin/src/app.rs` line ~61: "The M03 `Idem` is wired in `wire/trades.rs` only ...
  (CR-108)"; it is now wired from `wire/wa.rs` too.
- `crates/toolaah-core-bin/tests/shutdown.rs` lines ~160-162: "toolaah-idem's Postgres store (CR-108)
  is on `idempotency_key`, not `msg_claim`", so the fence test keeps its own `PgReleaseStore`; it could
  now use `PgMsgClaimStore`.
- `crates/toolaah-core-bin/tests/pg_slots.rs`: the `idem` message says "IdemService over PgClaimStore
  (CR-108)"; with `wire_all` the slot is the `PgMsgClaimStore` service (CR-114). The assertion
  (`is_some`) still holds.
- `evidence/U2.00q/remaining.md` row 25: "`/wa/*` (`msg_claim`) has no Postgres store yet" and its
  owner column; CR-114 closes it.
- 04-lld drift: `04-lld/12-delta-v061-data.md` line ~40 says "`msg_claim` and `/wa/*` are unchanged".
- `factory/checks.sh` does not run the `toolaah-idem` pg-tests (only `toolaah-outbox`), so the gate does
  not run the new `msg_claim` tests; they ran by hand (`linux.log`).
- `/v1/wa/*` is still not mounted and `WaFlow` is not wired, so the WA store is reached only through the
  sweeper and shutdown today (evidence/U2.08/defects.md).
