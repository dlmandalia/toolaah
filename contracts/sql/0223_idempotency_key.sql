-- CR-108 (#709) M03 REST idempotency claims (ADR-028; 04-lld/12-delta-v061-data.md idempotency_key).
-- One row per (Idempotency-Key, route). The claim is INSERT ... ON CONFLICT (key, route) DO NOTHING in its
-- own short txn before the business txn (state CLAIMED); DONE, the HTTP status and the response body are
-- written by Idem::finish through the caller's Tx, in the business txn, so a business commit without
-- DONE cannot happen. Replay: DONE answers the stored status and body; a fresh CLAIMED row answers
-- IN_PROGRESS; a different request_hash on the same key is VALIDATION (1001).
-- Derivations (toolaah-idem PgClaimStore), with no column beyond ADR-028:
-- - route is fixed per store instance; core-bin's REST store uses '/v1'.
-- - staleness: a row is stale when state = 'CLAIMED' and created_at + 62.85 s (LEASE) < now(); created_at
--   is the start of the current lease, reset by take-over (now()) and shutdown release (now() - LEASE).
-- - fence: the DONE update matches only state = 'CLAIMED' under the row lock in the business txn, so of two
--   attempts only the first to commit writes DONE; attempt ids are not stored.
-- - no sweep: the sweeper neither renews nor fails these rows; a stale row is taken over on retry.
-- Locks only its own row, last in the business txn, so it adds no slot to lock_order.txt.
-- The app reads, inserts and updates; no DELETE or TRUNCATE, no other role.

create table idempotency_key (
    key text not null,
    route text not null,
    request_hash bytea null,
    state text not null check (state in ('CLAIMED','DONE')),
    http_status smallint null,
    response bytea null,
    created_at timestamptz not null default now(),
    done_at timestamptz null,
    primary key (key, route)
);

grant select, insert, update on idempotency_key to toolaah_app;
