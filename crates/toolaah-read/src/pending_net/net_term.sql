-- U2.65 M26 FR-157 net pending term (04-lld/12-delta-v061-api.md §7; data §1 0214, 0217), one statement.
-- Live-net members only (ix_dn_live statuses). Members read pending 0 in trade_delivery_v (0216); their
-- short shows as alloc_e4, summed per trade before the join so no row counts twice. Same grouping sets,
-- flags, $1 party filter and order as pending_delivery/report.sql. Plain SELECT, run inside the report's
-- READ ONLY REPEATABLE READ txn: no row-lock clause. Bigint only.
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
    coalesce(sum(a.alloc_e4), 0)::bigint as alloc,
    (coalesce(sum(greatest(t.qty - d.delivered_qty, 0)), 0)::bigint
        - coalesce(sum(a.alloc_e4), 0)::bigint) as netted
from trade t
join trade_delivery_v d on d.trade_id = t.id
left join (
    select trade_id, sum(alloc_e4)::bigint as alloc_e4 from delivery_net_alloc_v group by trade_id
) a on a.trade_id = t.id
where not t.void
    and exists (
        select 1 from delivery_net_trade dnt join delivery_net n on n.id = dnt.net_id
        where dnt.trade_id = t.id and n.status in ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX')
    )
    and ($1::bigint is null or t.counterparty_id = $1)
group by grouping sets (
    (t.counterparty_id, t.promised_date, t.commodity_id, t.side),
    (t.counterparty_id, t.commodity_id, t.side),
    (t.counterparty_id, t.side),
    (t.side)
)
order by g_party, party_id, side, g_commodity, commodity_id, g_date, promised_date nulls last
