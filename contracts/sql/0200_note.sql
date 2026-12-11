-- U2.37 M38 notes: CN/DN series, settlement, note, note_number (04-lld/05-delta-v027-notes.md §3-§5, ADR-020 §1-§6).
-- Additive: no W0/W1 SQL file is edited; the series and ask constraints are dropped and recreated as supersets here.
-- Money is bigint paise, qty bigint at 1e-4 base unit; amount_rupee is plain signed whole rupees with no tax columns (B6, FR-129).

-- CN and DN series per issuer per FY (ADR-020 §1, G3); series.kind keeps no CHECK.
alter table series drop constraint series_issuer_id_kind_fy_key;
alter table series add constraint series_issuer_id_kind_fy_key unique nulls not distinct (issuer_id, kind, fy);

-- The qty-cut premium ask (notes §2).
alter table ask drop constraint ask_kind_check;
alter table ask add constraint ask_kind_check
    check (kind in ('alias', 'merge', 'gst', 'unit', 'ambiguous', 'do', 'file', 'dup', 'settle_prem'));

-- Immutable: no UPDATE writer, so no state, version or updated_at (notes §5, G9).
create table settlement (
    id bigint generated always as identity primary key,
    trade_id bigint not null references trade (id),
    ask_id bigint not null unique references ask (id),
    cut_msg_id text,
    qty bigint,
    sell_net_paise bigint,
    buyback_net_paise bigint,
    diff_paise_per_kg bigint,
    sqoff_mcx_paise bigint,
    amount_rupee bigint not null,
    trade_version int,
    settle_dup_key bytea not null,
    dup_ord smallint not null default 0,
    today_ist date not null,
    at timestamptz not null default now(),
    -- 23505 here maps to 2009 SETTLE_DUP_HELD; a "distinct" answer adds dup_ord (F7, T5).
    unique (settle_dup_key, dup_ord)
);

-- The 14 FR-127 fields plus issuer, fy, settlement, version and the supersede/reverse links (notes §3, §5).
-- Every issue path inserts ISSUED; ISSUED -> SUPERSEDED is the only update (G11). A CANCELLED
-- reversal row takes no note_number (G11-C).
create table note (
    id bigint generated always as identity primary key,
    issuer_id bigint not null references issuer (id),
    fy text not null,
    settlement_id bigint not null references settlement (id),
    note_date date,
    kind text check (kind in ('CN', 'DN')),
    party_id bigint references party (id),
    booking_serial int,
    reason text,
    qty bigint,
    booked_mcx_paise bigint,
    sqoff_mcx_paise bigint,
    diff_paise_per_kg bigint,
    amount_rupee bigint,
    direction text check (direction in ('RECEIVABLE', 'PAYABLE')),
    source text check (source in ('wa', 'ui')),
    note_number text,
    status text not null check (status in ('ISSUED', 'SUPERSEDED', 'CANCELLED')),
    version int not null default 1,
    supersedes_note_id bigint null references note (id),
    reverses_note_id bigint null references note (id),
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (supersedes_note_id)
);

create unique index note_settlement_issued_uq on note(settlement_id) where status = 'ISSUED';

-- Display: rev 0 -> n, rev k -> n-Rk. Cancel sets every rev of n to BURNED; n is never reused (ADR-020 §2).
create table note_number (
    id bigint generated always as identity primary key,
    series_id bigint not null references series (id),
    n int not null,
    rev smallint not null default 0,
    state text not null check (state in ('ISSUED', 'BURNED')),
    note_id bigint references note (id),
    unique (series_id, n, rev)
);
