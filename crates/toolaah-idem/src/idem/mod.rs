//! U1.4 (M03): WA message claims: claim, fenced finish, CAS take-over, sweep tick, `dup_key` and
//! shutdown `release_own` (A27) (03-hld-modules §2 M03; 04-lld/00-claim-state.md §1-§3;
//! 04-lld/02-w2-core-bin §1 A27; sql/0011 `msg_claim`).
//!
//! [`IdemService`] implements `toolaah_ports::Idem` over a [`ClaimStore`], the row operations of
//! 04-lld/00-claim-state §3. `release_own` (CR-040, A27) is core-bin's shutdown call: one batched,
//! owner-checked store call that sets `lease_until = now` on the IN_PROGRESS claims whose key and
//! current `attempt_id` match, so a take-over can run at once. [`MemStore`] applies each operation atomically under one lock, with the
//! same compare-and-swap rules as the LLD SQL. Time comes only from the caller's `t0` and the
//! injected `Clock`.
//!
//! # REST claims on Postgres (CR-108; ADR-028; contracts/sql/0223)
//! `PgClaimStore` (feature `postgres`) is the [`ClaimStore`] on `idempotency_key`, one store per
//! route (core-bin uses `REST_ROUTE`, `/v1`). The claim is `INSERT ... ON CONFLICT DO NOTHING` in
//! its own short txn; `finish` writes DONE through the caller's `Tx`, so DONE commits or rolls back
//! with the business write. The table has no lease or attempt columns: a `CLAIMED` row is stale
//! once `created_at + LEASE < now()` (DB time; take-over and `release_own` reset `created_at`),
//! `attempt_id` is always 1, and the fence is the `state = 'CLAIMED'` predicate on the DONE update.
//! `expired` is empty and `fail` writes nothing, so the sweep never touches REST claims; a stale row
//! is taken over by `cas_takeover` on the client's retry. [`IdemService::claim_request`] stores and
//! compares the request hash; the port's `claim` stores none.
//!
//! # WA claims on Postgres (CR-114; contracts/sql/0011)
//! `PgMsgClaimStore` (feature `postgres`) is the [`ClaimStore`] on `msg_claim` for `/wa/*`, with
//! [`MemStore`]'s lease, `attempt_id` and FAILED rules in DB time. The claim inserts IN_PROGRESS at
//! `lease_until = now() + (62.85 s - elapsed)` with `ON CONFLICT DO NOTHING` in its own short txn;
//! take-over and FAILED match only IN_PROGRESS rows with `lease_until < now()`; `finish` writes DONE
//! through the caller's `Tx` only for the current `attempt_id` and never commits it; `release_own`
//! is owner-checked per `(key, attempt_id)`. Its own txns run with `lock_timeout` 1 s, and the
//! claim path gives up after [`CLAIM_ACQUIRE_TIMEOUT`] with `BUSY`. `result` is `jsonb`, so replay is
//! JSON-equal; a request hash is `INTERNAL` (no column). core-bin `wire/wa.rs` sets the `Idem` slot
//! to an [`IdemService`] over it when a `PgDb` is present.
//!
//! [`IdemService::claim_rest`] (CR-100) is the claim step a REST route calls with
//! [`rest_request_hash`]. It returns a [`RestClaim`]: `Run { attempt_id }` when this call inserted
//! the row (the store reports it through `ClaimStore::insert_or_read_owned`, never a `Mono`
//! comparison) or took over a stale `CLAIMED` row through the `cas_takeover` path; `Replay` with the
//! stored status and body when the row is DONE with the same hash; `InProgress` when another caller
//! holds it in lease or the take-over matched nothing. A stored hash that differs (NULL included),
//! or a key that is empty or over 128 bytes, is 1001 `VALIDATION` with no write and no take-over.
//! The caller still writes DONE with `finish` through its business `Tx`; no route calls this yet.
//!
//! # REST request hash layout (CR-100)
//! [`rest_request_hash`] = SHA-256 over four fields in this order, each as its byte length (u32,
//! big-endian, 4 bytes) followed by its bytes:
//! 1. HTTP method, as sent (for example `POST`);
//! 2. request path without the query string, the concrete path (for example `/v1/dos/5/approve`);
//! 3. the `X-Actor` header value;
//! 4. the raw request body bytes.
//!
//! The length prefixes keep field boundaries apart, so moving bytes between fields changes the hash.
//! Golden vector: `POST`, `/v1/dos`, `ops`, `{"qty":1}` hashes to
//! `9e5bbddbc12555f36107f5225f494ab811baccf97f42b9cd5b64ab8a3c83f58e`.
//!
//! # Constants (04-lld/00-claim-state §1, §2; sql/0011)
//! | name | value | meaning |
//! |---|---|---|
//! | [`TASK_DEADLINE`] | 57.85 s | attempt deadline from t0 or take-over time |
//! | [`LEASE_MARGIN`] | 5 s | lease past the task deadline |
//! | [`LEASE`] | 62.85 s | `lease_until` = t0 (or take-over time) + 62.85 s |
//! | [`MAX_ATTEMPTS`] | 3 | the sweeper marks FAILED at 3 attempts |
//! | [`SWEEP_PERIOD`] | 10 s | sweeper tick period (timer lives in core-bin) |
//! | [`SWEEP_LOCK_TIMEOUT`] | 1 s | sweeper `lock_timeout` |
//! | [`CLAIM_ACQUIRE_TIMEOUT`] | 250 ms | claim connection acquire limit, then `BUSY` |
//! | [`MAX_KEY_LEN`] | 128 B | key held inline in an `ArrayString` |
//!
//! # `dup_key` layout (contract for `trade.dup_key`, 04-lld/00-contracts-db-domain §3)
//! `dup_key` = SHA-256 over these bytes, all integers big-endian, fixed width:
//! 1. `party_id.get()`: i64, 8 bytes;
//! 2. `commodity_id.get()`: i64, 8 bytes;
//! 3. `qty.e4()`: i64, 8 bytes;
//! 4. premium: tag byte `0x00` for `None`; or `0x01` then `paise()` as i64, 8 bytes, for `Some`;
//! 5. trade day: `year` i32 (4 bytes), `month` (1 byte), `day` (1 byte).
//!
//! The input is 31 bytes with no premium and 39 bytes with one, so `None` never equals
//! `Some(Money 0)`. Golden vector: party 1, commodity 2, qty e4 10000, premium 500 paise,
//! 2026-11-27 hashes to `46a6d93cb458b6ff092afbee2f1321f9b4bccefcd03981814a0d928068f5ee84`.

use std::time::Duration;

#[cfg(feature = "postgres")]
mod msg_claim;
#[cfg(feature = "postgres")]
mod pg;
mod rest;
mod service;
mod store;

#[cfg(feature = "postgres")]
pub use msg_claim::PgMsgClaimStore;
#[cfg(feature = "postgres")]
pub use pg::{PgClaimStore, REST_ROUTE};
pub use rest::{RestClaim, rest_request_hash};
pub use service::IdemService;
pub use store::{ClaimRow, ClaimState, ClaimStore, Key, MemStore, StoreError};

/// Attempt deadline: t0 + 57.85 s, or take-over time + 57.85 s (04-lld/00-claim-state §1).
pub const TASK_DEADLINE: Duration = Duration::from_millis(57_850);
/// Lease margin past the task deadline (04-lld/00-claim-state §1).
pub const LEASE_MARGIN: Duration = Duration::from_secs(5);
/// Lease length = [`TASK_DEADLINE`] + [`LEASE_MARGIN`] = 62.85 s (04-lld/00-claim-state §1, §2 step 8).
pub const LEASE: Duration = Duration::from_millis(62_850);
/// The sweeper marks a claim FAILED once it has run this many attempts (04-lld/00-claim-state §3).
pub const MAX_ATTEMPTS: i32 = 3;
/// Sweeper tick period; the timer is core-bin's (04-lld/00-claim-state §2 step 9).
pub const SWEEP_PERIOD: Duration = Duration::from_secs(10);
/// Sweeper `lock_timeout` (sql/0011 `msg_claim` rules).
pub const SWEEP_LOCK_TIMEOUT: Duration = Duration::from_secs(1);
/// Claim pool acquire limit; past it the store reports busy and `claim` returns `BUSY` (sql/0011; 04-lld/01-budgets-core M03).
pub const CLAIM_ACQUIRE_TIMEOUT: Duration = Duration::from_millis(250);
/// Largest key in bytes, held inline (04-lld/01-budgets-core M03).
pub const MAX_KEY_LEN: usize = 128;
