-- U2.54 M26 FR-157 pending-delivery report (04-lld/10-delta-v053-data.md v0.5 §2-4), one statement, with
-- the CR-062 net terms (04-lld/12-delta-v061-api.md §7, trade_delivery_v 0216, delivery_net_alloc_v 0217).
-- Predicate verbatim (HLD v0.4), widened by live-net membership, no date predicate of any kind. $1 is the
-- resolved party or null (staff / dashboard). Plain SELECT in the READ ONLY REPEATABLE READ txn: no
-- row-lock clause.
-- Working line booked - delivered - netted = pending, exact on every row, and delivered uses
-- LEAST(delivered, booked). A live-net member (l: a delivery_net_trade row of an AWAIT_PICK, CARRIED or
-- PRICE_DIFF_AWAIT_FIX net) stays in at view pending 0: its pending is its alloc share (a) only and its
-- netted is the rest of its short. Any other trade, a member of a net no longer live included, has the
-- view pending and netted (qty - delivered) - pending, which is 0 for a trade in no net. l and a are
-- pre-aggregated per trade_id and joined (G-61-1): no per-trade subplan, one row per trade.
select
    grouping(t.counterparty_id) as g_party,
    grouping(t.promised_date) as g_date,
    grouping(t.commodity_id) as g_commodity,
    t.counterparty_id as party_id,
    t.side,
    t.commodity_id,
    t.promised_date,
    coalesce(sum(t.qty), 0)::bigint as booked,
    coalesce(sum(least(d.delivered_qty, t.qty)), 0)::bigint as delivered,
    coalesce(sum(case when l.trade_id is null then t.qty - least(d.delivered_qty, t.qty) - d.pending
        else greatest(t.qty - d.delivered_qty, 0) - coalesce(a.alloc_e4, 0) end), 0)::bigint as netted,
    coalesce(sum(case when l.trade_id is null then d.pending else coalesce(a.alloc_e4, 0) end),
        0)::bigint as pending,
    coalesce(sum(case when l.trade_id is null then d.pending else coalesce(a.alloc_e4, 0) end)
        filter (where t.trade_type = 'INCOMPLETE'), 0)::bigint as incomplete_qty,
    coalesce(bool_or(d.short_awaiting_decision), false) as short_awaiting_decision
from trade t
join trade_delivery_v d on d.trade_id = t.id
left join (
    select m.trade_id
    from delivery_net_trade m
    join delivery_net n on n.id = m.net_id
    where n.status in ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX')
    group by m.trade_id
) l on l.trade_id = t.id
left join (
    select trade_id, sum(alloc_e4)::bigint as alloc_e4
    from delivery_net_alloc_v
    group by trade_id
) a on a.trade_id = t.id
where not t.void and not d.closed_short and (d.pending > 0 or l.trade_id is not null)
    and ($1::bigint is null or t.counterparty_id = $1)
group by grouping sets (
    (t.counterparty_id, t.promised_date, t.commodity_id, t.side),
    (t.counterparty_id, t.commodity_id, t.side),
    (t.counterparty_id, t.side),
    (t.side)
)
order by g_party, party_id, side, g_commodity, commodity_id, g_date, promised_date nulls last
