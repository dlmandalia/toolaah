# CR-108 defects: decisions and follow-ups for the merger (2026-12-08)

CR-108 (#709, M03 half as rescoped at intake) adds `contracts/sql/0223_idempotency_key.sql` (the eight
ADR-028 columns, `primary key (key, route)`, `grant select, insert, update` to `toolaah_app` only),
`PgClaimStore` in `toolaah-idem` (feature `postgres`), `Idem::finish` writing DONE through the caller's
`Tx`, and the `Idem` and `TradeService` slots in core-bin `wire/trades.rs` when a `PgDb` is present.
`/trades*` still answer 503 `3004` (the api router also needs `trade_reader` and `trade_events`), so the
`STILL_3004` pins are unchanged. Linux evidence is in `linux.log`.

## D1: the port carries no route or request hash (ADR gap 1)

The `Idem` port and the `ClaimStore` trait are keyed by `key` alone; the table needs `route` and
`request_hash`. Settled without changing `contracts/ports`:
- **Route is fixed per store instance.** `PgClaimStore::new(pool, clock, route)`; core-bin uses
  `REST_ROUTE` = `/v1`. The contract (`core-v1.yaml` lines 16-18, 401-405) keys replay on the key alone,
  so one `/v1` namespace matches it. Per-route stores stay possible for the follow-up.
- **The hash enters through `IdemService::claim_request(key, &[u8; 32], t0)`**, an inherent method: it
  stores the hash on a new row and compares it on an existing one. The port's `claim(key, t0)` stores
  NULL and skips the comparison, so existing callers are unchanged. No REST route claims yet; the
  follow-up decides how routes pass the hash (inherent method, or a port change).

## D2: the trait is lease/attempt based; the table has neither (ADR gap 2)

ADR-028 lists no lease, attempt or FAILED column. Settled with no extra column:
- **Staleness from `created_at`.** A row is stale when `state = 'CLAIMED' AND created_at + 62.85 s <
  now()` (DB time). `created_at` is the start of the current lease: take-over sets it to `now()`,
  shutdown `release_own` to `now() - 62.85 s`. `lease_until` reported to callers is
  `clock.monotonic() + max(0, created_at + LEASE - now())` (the caller's value for a new row).
- **Fence by the `state = 'CLAIMED'` predicate.** `attempt_id` and `attempts` read as 1 and are not
  compared. The DONE update runs in the business txn under the row lock, so of two attempts that both
  reach `finish` only the first to commit writes DONE; the other gets 2008 `CLAIM_LEASE_LOST` and its
  business txn rolls back. `release_own` cannot check the owner (it ignores `attempt_id`); that affects
  only liveness (a release can make another live attempt's row stale), never exactly-once.
- **No sweep.** `expired` is empty and `fail` writes nothing. This departs from intake's wording ("taken
  over by the existing sweep"): REST has no task to re-run, so a sweep take-over would only renew a dead
  request's lease and keep its client on 202, and without an attempts column it would never end. A stale
  row is taken over by UPDATE through `cas_takeover` on the client's retry; nothing deletes rows
  (ADR-028: no DELETE grant). **The approver should check this departure.**

## D3: conflict code for a request-hash mismatch is 1001 VALIDATION (422)

The contract has no idempotency-conflict code and `contracts/errors.toml` is out of scope. 2008
`CLAIM_LEASE_LOST` means another attempt on the claim, not a different body. 422 for key reuse with a
different payload matches the IETF Idempotency-Key draft. The mismatch writes nothing and takes nothing
over. **API-behaviour call: a human may want to confirm it** (or add a dedicated code in a later CR).

## D4: the reads pool's 1 s acquire timeout applies, not `CLAIM_ACQUIRE_TIMEOUT` 250 ms

`PgDb` exposes only `reads()` and `outbox()` (evidence/U2.00z/defects.md D1); a dedicated claim pool or
pool class is out of scope. `PgClaimStore` runs on `pg.reads()` like every other core-bin Postgres
service, so a claim waits up to the reads pool's 1 s acquire timeout before `StoreError::Busy` (3004
`BUSY`). The `StoreError::Busy` message still says 250 ms (the `MemStore`/`msg_claim` budget). Owner:
M01 toolaah-db CR for a claim pool (not filed; same row as remaining.md "Pool class").

## D5: `msg_claim` and `/wa/*` untouched; WA `Idem` still open

`msg_claim` (sql/0011), the `/wa/*` replay path and `WaFlow` are unchanged. The one `Idem` slot is the
REST store on `idempotency_key`; a WA `Idem` over `msg_claim` (a Postgres store with the full
lease/attempt/FAILED rules) is still open. The shutdown fence test (`tests/shutdown.rs`) keeps its own
test-only `msg_claim` store. Owner: follow-up CR (not filed; evidence/U2.08/defects.md D1-D6).

## D6: follow-ups intake left out of #709

- The api seams `trade_reader` and `trade_events` (one is an SSE source) and any `crates/toolaah-api`
  change.
- A claim/replay step in the `/trades` routes, `finish` inside `PgTrade`'s write txn, and one `/trades`
  replay test (the routes only check the header today; `PgTradeService` opens its own txn).
- Removing `/trades*` from `STILL_3004` in `tests/pg_boot.rs` and `tests/e2e/main.rs` once they answer.
- Un-ignoring the five `wire_trades.rs` tests (they also need a `PgDb` handle in that test; `Pricing` is
  set since CR-109, merged into this branch from origin/main).
- The replay suite for `/dos` and `/stock/receipts` (CR-100, #692).

## Test-file edits for human-land (`crates/*/tests/`)

- `crates/toolaah-core-bin/tests/pg_slots.rs`: `trade_service` and `idem` asserted set.
- `crates/toolaah-core-bin/tests/pg_boot.rs`: `TradeService` asserted set; `0223_idempotency_key.sql` in
  `SQL`. `STILL_3004` unchanged.
- `crates/toolaah-core-bin/tests/wire_wa.rs`, `wire_trades.rs`, `e2e/main.rs`: messages, ignore reasons
  and one comment only; same assertions, same ignored tests.
- `crates/toolaah-core-bin/tests/shutdown.rs`: `PgReleaseStore` follows the async `ClaimStore` (awaits
  instead of `block_in_place`), same behaviour.
- `crates/toolaah-idem/tests/idem/{main.rs,support.rs}`: `ClaimRow.request_hash`, `.await` on store
  calls, async `CountingStore`; new `cr108.rs`. New `crates/toolaah-idem/tests/pg/main.rs`.
