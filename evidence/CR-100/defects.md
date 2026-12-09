# CR-100 defects: decisions and follow-ups for the merger (2026-12-09)

CR-100 (#692, as narrowed by the spec) adds the REST claim step to `toolaah-idem`:
`IdemService::claim_rest` returning `RestClaim` (`Run`, `Replay`, `InProgress`; a hash mismatch or a
bad key is 1001 `VALIDATION`), `rest_request_hash(method, path, actor, body)`, and
`ClaimStore::insert_or_read_owned`, which reports whether the call inserted the row. MemStore tests are
in `crates/toolaah-idem/tests/idem/cr100.rs`, Postgres tests in `crates/toolaah-idem/tests/pg/main.rs`.
No migration, no route, port or service change. Evidence: `verify.md`, `routes.md`, `design.md`,
`linux.log`, `windows.log`.

## D1: intake's item 2 is not delivered (scope narrowed; human decision A1)

Intake asked for replay tests through the real router on `POST /v1/dos`, `/v1/trades`,
`/v1/stock/receipts` (and settings and asks), and item 3 asked for the middleware call on every route
that ignores the key. **Neither is delivered.** Reason: each of those routes calls a service port
that opens and commits its own txn, `WriteCtx` carries no key, and the route builds the response
after the commit. Writing DONE from the route would run after the business COMMIT, in its own txn, so
a crash or error in between leaves a committed write with a `CLAIMED` row, and the retry runs the
write again after 62.85 s (NFR-17 broken). Doing it right needs a `contracts/ports` change
(`WriteCtx`), changes in five or more service crates and core-bin wiring, all outside the issue's
owned paths. `design.md` gives the recommended design and a CR split (CR-100a ports, then one CR per
route group). **Dipen to confirm the narrowing, or widen the job from `design.md`.**

## D2: item 1 needed no fix

`PgClaimStore`, `finish` through the caller's `Tx`, the 0223 shape and the `toolaah_app` grants are on
main through CR-108 (#709); the four checks are in `verify.md`. No file under `contracts/sql/` was
added. Intake's wording "(key, route, request_hash, state, status, body)" maps to 0223's
`http_status` and `response`.

## D3: request scope through the hash, not the store route (spec A2, A3)

`REST_ROUTE` stays `/v1` (CR-108 D1). Method, the concrete request path (no query string) and
`X-Actor` go into `rest_request_hash` with the body, so a key reused on another route, another
resource id or by another actor is 422 `VALIDATION`, never someone else's stored body. The pg test
`claim_rest_same_key_and_body_other_path_is_validation` pins it. The hash does not include the query
string or any header other than `X-Actor`; a route whose result depends on either needs to fold it
into the body bytes it hashes, or into the path, when it is wired.

## D4: "inserted by me" comes from the store (new `ClaimStore::insert_or_read_owned`)

`claim_rest` must never answer `Run` for a row another caller claimed. The existing `insert_or_read`
returns the same `ClaimRow` for "inserted" and "found", and comparing the returned lease to the
caller's `t0 + LEASE` is wrong when two callers share a `t0` (pinned by the MemStore test
`claim_rest_fresh_claim_by_another_caller_is_never_run`). So `ClaimStore` gets
`insert_or_read_owned -> (ClaimRow, bool)`. `MemStore` checks the map before the insert under its
lock; `PgClaimStore` uses the `RETURNING 1` of its existing `INSERT ... ON CONFLICT DO NOTHING`. Both
stores' `insert_or_read` now delegate to it and drop the flag, so `claim`, `claim_request` and every
other result are unchanged.

The new method has a default body that returns `INTERNAL` and writes nothing. That keeps
`crates/toolaah-core-bin/tests/shutdown.rs` (`PgReleaseStore`) and the idem test doubles building
without edits outside the issue's owned paths, and it fails closed: a store that cannot tell never
yields `Run`. Pinned by `claim_rest_on_a_store_that_cannot_tell_is_internal`. The follow-up may make
it a required method once it owns `shutdown.rs`.

## D5: take-over is attempted only once the read shows no lease left

On a `CLAIMED` row with the same hash, `claim_rest` calls the existing `cas_takeover` path only when
the row's `lease_until <= clock.monotonic()` (on `PgClaimStore` that is "no DB lease left"), so a
poll inside the lease opens no UPDATE txn. The CAS stays the authority: if it matches nothing (a
concurrent take-over won, or MemStore at exactly `lease_until`), the answer is `InProgress`. On
`PgClaimStore` a take-over always reports `attempt_id` 1 (CR-108 D2).

## D6: open follow-ups (from `design.md` and `routes.md`)

- CR-100a: `WriteCtx.claim`, `ClaimTicket`, a `RestIdem` port with `RestClaim` moved into
  `contracts/ports`, `AppState.rest_idem`, the route helper (hash, claim, 202, replay with
  `Idempotent-Replay: true`, 422, release on error), core-bin slot.
- CR-100b `/dos`, CR-100c `/receipts` and `/bars/*`, CR-100d `/trades*` (after the trades seams make
  them live), CR-100e settings and asks, CR-100f parties and contacts, CR-100g allotments and
  deliveries, CR-100h the core-bin wire routers once mounted.
- Eight write routes do not require `Idempotency-Key` at all (`routes.md`): contacts DELETE, the five
  invoice POSTs, asks escalate, dest-jid PUT.
- The core-bin wire routers (contacts, notes, outbound, booking posts, invoices, query escalate) are
  not merged into the served router in `app.rs`; mounting them is a precondition for CR-100f/h.
- All of these are unfiled; owner: Dipen (A1).

## Test-file edits for human-land (`crates/*/tests/`)

- New `crates/toolaah-idem/tests/idem/cr100.rs`, registered in `tests/idem/main.rs` (one `mod` line
  and one doc line).
- `crates/toolaah-idem/tests/pg/main.rs`: seven new `claim_rest_*` tests and the import line; the
  existing tests are unchanged.
- No edit to `support.rs`, `cr108.rs`, `crates/toolaah-core-bin/tests/**` or top-level `tests/**`.
