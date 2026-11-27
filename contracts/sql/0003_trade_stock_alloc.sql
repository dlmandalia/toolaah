-- U0.4 domain: trades, stock, allocation and the delivery view (04-lld/00-contracts-db-domain.md §3).
-- Money is bigint paise, qty/weight bigint at 1e-4 base unit, USD/FX inputs bigint at 1e-4 (_e4).

create table trade (
    id bigint generated always as identity primary key,
    side text not null check (side in ('buy', 'sell')),
    trade_type text not null,
    pricing_type text not null check (pricing_type in ('FIXED_MCX', 'UNFIXED_MCX_LATER', 'OUTRIGHT', 'SPOT_USD')),
    counterparty_id bigint not null references party (id),
    commodity_id bigint not null references commodity (id),
    qty bigint not null,
    qty_packages bigint,
    premium_paise bigint,
    mcx_paise bigint,
    gst_incl_price_paise bigint,
    spot_usd_oz_e4 bigint,
    spot_prem_usd_oz_e4 bigint,
    fx_usd_inr_e4 bigint,
    duty_inr_per_unit_paise bigint,
    tax_profile jsonb not null,
    promised_date date,
    price_state text not null check (price_state in ('OPEN_UNPRICED', 'OPEN_PRICED')),
    serial int not null,
    ref text not null unique,
    void boolean not null default false,
    source text not null check (source in ('wa', 'ui')),
    src_msg_id text,
    trade_day date not null,
    dup_key bytea,
    dup_ord smallint not null default 0,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (commodity_id, side, serial)
);

-- 23505 on this index maps to 2002 DUPLICATE_HELD (NFR-25).
create unique index trade_dup_key_uq on trade(dup_key, dup_ord) where source = 'wa' and not void;

create table receipt (
    id bigint generated always as identity primary key,
    trade_id bigint not null references trade (id),
    received_at timestamptz not null,
    packing_list_asset bytea null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create table bar (
    id bigint generated always as identity primary key,
    commodity_id bigint not null references commodity (id),
    lot text not null,
    seq int not null,
    bar_no text null,
    weight bigint not null,
    receipt_id bigint not null references receipt (id),
    distinct_of bigint null references bar (id),
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now(),
    unique (lot, seq)
);

create table allocation (
    id bigint generated always as identity primary key,
    bar_id bigint not null references bar (id),
    trade_id bigint not null references trade (id),
    state text not null check (state in ('PREVIEW', 'COMMITTED', 'BILLED', 'RELEASED', 'RECEIVED', 'REVERSED')),
    pinned boolean not null default false,
    supersedes_alloc_id bigint null references allocation (id),
    delivery_date date not null,
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- 23505 on this index maps to 2003 BAR_ALLOCATED (NFR-24).
create unique index allocation_bar_live_uq on allocation(bar_id) where state <> 'REVERSED';

create table excess_entry (
    id bigint generated always as identity primary key,
    legal_entity_id bigint not null references legal_entity (id),
    commodity_id bigint not null references commodity (id),
    qty_delta bigint not null,
    alloc_id bigint not null references allocation (id),
    reverses_id bigint null references excess_entry (id),
    version int not null default 1,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

-- Delivery status is derived here and never stored (ADR-004). Casts keep sums out of numeric.
create view trade_delivery_v as
select
    t.id as trade_id,
    coalesce(a.allocated_peti, 0)::bigint as allocated_peti,
    coalesce(a.delivered_peti, 0)::bigint as delivered_peti,
    coalesce(a.delivered_qty, 0)::bigint as delivered_qty,
    (t.qty - coalesce(a.delivered_qty, 0))::bigint as pending,
    (t.qty - coalesce(a.allocated_qty, 0))::bigint as unallocated,
    case
        when coalesce(a.delivered_qty, 0) = 0 then 'OPEN'
        when t.qty - coalesce(a.delivered_qty, 0) > 0 then 'PART_DELIVERED'
        else 'DELIVERED'
    end as status
from trade t
left join (
    select
        al.trade_id,
        count(*) filter (where al.state <> 'REVERSED') as allocated_peti,
        count(*) filter (where al.state in ('RELEASED', 'RECEIVED')) as delivered_peti,
        sum(b.weight) filter (where al.state in ('RELEASED', 'RECEIVED')) as delivered_qty,
        sum(b.weight) filter (where al.state <> 'REVERSED') as allocated_qty
    from allocation al
    left join bar b on b.id = al.bar_id
    group by al.trade_id
) a on a.trade_id = t.id;
