-- U2.61 M00 FR-163 trade_delivery_v net residual term (04-lld/12-delta-v061-data.md v0.4 §1 0216;
-- 12-delta-v061-api.md §7; FR-157, FR-163; ADR-004).
-- Additive replace of the 0209 view: the 10 columns keep their names, order and types, and only pending
-- changes. A net member's pending is reduced by its resid_e4 (the largest over its nets), clamped at 0, so
-- members read pending 0 and their short shows only through delivery_net_alloc_v (0217). A trade that is in
-- no net reads exactly as in 0209.
create or replace view trade_delivery_v as
select
    t.id as trade_id,
    coalesce(a.allocated_peti, 0)::bigint as allocated_peti,
    coalesce(a.delivered_peti, 0)::bigint as delivered_peti,
    coalesce(a.delivered_qty, 0)::bigint as delivered_qty,
    greatest(t.qty - coalesce(a.delivered_qty, 0) - t.short_closed_qty - coalesce(nt.resid_e4, 0), 0)::bigint as pending,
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
) a on a.trade_id = t.id
left join (select trade_id, max(resid_e4) resid_e4 from delivery_net_trade group by trade_id) nt on nt.trade_id = t.id;
