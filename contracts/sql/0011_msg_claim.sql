-- U0.5 claims: msg_claim (04-lld/00-contracts-db-ledger.md §1, §3; 04-lld/00-claim-state.md §1-§3).

-- One row per WA message key; attempt_id is the fence (1 at claim, +1 per take-over).
-- Application rules (documentation only; no defaults or triggers compute these):
-- - attempt 1 writes lease_until = now() + (62.85 s - elapsed), with the DB now() at claim time.
-- - take-over is a CAS on state + lease: lease_until = now() + interval '62.85 seconds', attempt_id + 1.
-- - the re-run task_deadline = take-over time + 57.85 s; the task is cancelled at 57.85 s.
-- - the cancel UPDATE sets lease_until = now() only where attempt_id matches the caller's attempt.
-- - the sweeper runs every 10 s on msg_claim_lease_ix (0015), with lock_timeout = 1 s.
-- - the claim pool acquire timeout is at most 250 ms, after which the reply is 503 BUSY.
create table msg_claim (
    key text primary key,
    state text not null check (state in ('IN_PROGRESS', 'DONE', 'ASKED', 'FAILED')),
    attempt_id int not null,
    attempts int not null,
    lease_until timestamptz not null,
    t1_elapsed_ms int,
    result jsonb null,
    http_status int null,
    updated_at timestamptz not null default now()
);
