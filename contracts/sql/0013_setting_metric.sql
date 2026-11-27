-- U0.5 settings and metrics (04-lld/00-contracts-db-ledger.md §1, §2; NFR-7, FR-120).

-- One row per key and version; a change is a new ver row.
create table setting (
    key text,
    ver int,
    value jsonb not null,
    set_by text not null,
    set_at timestamptz not null default now(),
    primary key (key, ver)
);

-- Clock columns are monotonic microsecond stamps; hop durations are computed per host (§2).
create table metric_latency (
    path text not null,
    t0 bigint null,
    t1 bigint null,
    t2 bigint null,
    t3 bigint null,
    t4 bigint null,
    t5 bigint null,
    t6 bigint null,
    t7 bigint null,
    t_commit bigint null,
    t_pickup bigint null,
    t_solve0 bigint null,
    t_solve1 bigint null,
    t_alloc_commit bigint null,
    t_visible bigint null,
    outcome text not null
);

create table ai_attempt (
    claim_key text not null,
    attempt_id int not null,
    provider text not null,
    model text not null,
    outcome text not null,
    ms int not null,
    queue_ms int not null,
    tokens int null,
    cost_paise bigint null
);

create table metric_rss (
    at timestamptz not null default now(),
    process text not null,
    rss_bytes bigint not null
);
