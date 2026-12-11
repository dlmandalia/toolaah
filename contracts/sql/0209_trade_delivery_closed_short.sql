-- U2.54 M26 FR-159 settle stamp columns, guards and additive trade_delivery_v (04-lld/10-delta-v053-data.md v0.5 §1;
-- 10-delta-v053-txn.md §2, §5; FR-17, FR-55, FR-56, FR-157, FR-158, FR-159; ADR-004).
-- No new table, no stored OPEN|PART_DELIVERED|DELIVERED, no new index (data.md §6).
-- Backfill is a 0-row no-op: no settle record exists before this file, so every trade keeps
-- closed_short_at null and short_closed_qty 0. CR-034 (U1.41) writes both, only in the FR-159 settle txn.

alter table trade
    add column closed_short_at timestamptz null,
    add column short_closed_qty bigint not null default 0;

-- m4: settle step 3 sets both in one statement, so a stamp and its qty are set together or not at all.
alter table trade add constraint trade_closed_short_pair_ck check ((closed_short_at is null) = (short_closed_qty = 0));

-- Stamp immutability (txn.md §2 step 3): the only allowed change to closed_short_at / short_closed_qty is
-- NULL -> ts and 0 -> p in one statement; the m4 CHECK keeps the pair consistent. Rewrites and clears raise
-- P0001. Updates that leave both columns unchanged are never blocked. 0213 (U2.56) disables this trigger.
create function trade_closed_short_immut() returns trigger
language plpgsql as $$
begin
    if (new.closed_short_at is distinct from old.closed_short_at
            or new.short_closed_qty <> old.short_closed_qty)
        and not (old.closed_short_at is null and new.closed_short_at is not null) then
        raise exception 'trg_trade_closed_short_immut: closed_short_at and short_closed_qty are set once (trade %)', old.id
            using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_trade_closed_short_immut
    before update on trade
    for each row execute function trade_closed_short_immut();

-- 2028 TRADE_CLOSED_SHORT (txn.md §5): no receipt or allocation write on a trade already stamped. Plain
-- read, no row-lock clause here; writers hold trade FOR SHARE (or FOR UPDATE) before their first such write.
-- FR-56 awaiting and FR-158 carry trades are not stamped, so delivery on them is still allowed.
create function trade_closed_short_guard() returns trigger
language plpgsql as $$
begin
    if exists (select 1 from trade where id = new.trade_id and closed_short_at is not null) then
        raise exception '2028 TRADE_CLOSED_SHORT: trade % is closed short (FR-159)', new.trade_id
            using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_allocation_closed_short_2028
    before insert or update on allocation
    for each row execute function trade_closed_short_guard();

create trigger trg_receipt_closed_short_2028
    before insert or update on receipt
    for each row execute function trade_closed_short_guard();

-- Additive replace: the 7 columns of 0003 keep their names, order and types; closed_short,
-- short_closed_qty and short_awaiting_decision are appended. pending is clamped at 0 so FR-55 extra
-- never goes negative; settled shorts and extra rows read pending 0 and DELIVERED. Non-short,
-- non-extra rows return the same values as 0003. short_awaiting_decision is an OPEN carry_settle
-- ask for the trade (kind added by 0210, U2.56); no stored flag.
create or replace view trade_delivery_v as
select
    t.id as trade_id,
    coalesce(a.allocated_peti, 0)::bigint as allocated_peti,
    coalesce(a.delivered_peti, 0)::bigint as delivered_peti,
    coalesce(a.delivered_qty, 0)::bigint as delivered_qty,
    greatest(t.qty - coalesce(a.delivered_qty, 0) - t.short_closed_qty, 0)::bigint as pending,
    (t.qty - coalesce(a.allocated_qty, 0))::bigint as unallocated,
    case
        when t.closed_short_at is not null then 'DELIVERED'
        when coalesce(a.delivered_qty, 0) = 0 then 'OPEN'
        when t.qty - coalesce(a.delivered_qty, 0) > 0 then 'PART_DELIVERED'
        else 'DELIVERED'
    end as status,
    (t.closed_short_at is not null) as closed_short,
    t.short_closed_qty,
    exists (
        select 1 from ask k
        where k.kind = 'carry_settle' and k.state = 'OPEN' and k.payload->>'trade_id' = t.id::text
    ) as short_awaiting_decision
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
