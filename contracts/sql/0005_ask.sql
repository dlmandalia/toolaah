-- U0.4 domain: asks (04-lld/00-contracts-db-domain.md §5, FR-5, FR-75).

create table ask (
    id bigint generated always as identity primary key,
    q_no text not null unique,
    kind text not null check (kind in ('alias', 'merge', 'gst', 'unit', 'ambiguous', 'do', 'file', 'dup')),
    chat_jid text not null,
    payload jsonb not null,
    state text not null check (state in ('OPEN', 'ANSWERED', 'EXPIRED')),
    answer jsonb null,
    answered_by text null,
    claim_key text null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);
