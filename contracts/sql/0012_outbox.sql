-- U0.5 outbox (04-lld/00-contracts-db-ledger.md §1, §3, §4).

-- Workers take rows FOR UPDATE SKIP LOCKED LIMIT 32, at-least-once, deduped on id.
-- Application rules (documentation only; no defaults or triggers compute these):
-- - the holding row has due_at = now() + (45 s - elapsed), with the DB now() at claim time.
-- - retry backoff is 1 s, doubling up to 5 min, plus jitter.
-- - a row is DEAD after 10 attempts.
-- - outbox statements use lock_timeout = 1 s.
-- - toolaah_ops prunes DONE rows older than 90 days.
create table outbox (
    id bigint generated always as identity primary key,
    kind text not null check (kind in ('wa_reply', 'wa_react', 'wa_file', 'holding', 'render', 'reallot',
        'vault_deliver', 'sheet_mirror', 'digest', 'reminder')),
    payload jsonb not null,
    due_at timestamptz not null default now(),
    state text not null default 'NEW' check (state in ('NEW', 'CLAIMED', 'DONE', 'DEAD')),
    attempts int not null default 0,
    claim_until timestamptz null
);
