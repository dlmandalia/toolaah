-- U2.54 M26 FR-157 pending-delivery report (04-lld/10-delta-v053-data.md v0.5 §2-4), one statement.
-- Predicate verbatim (HLD v0.4); no date predicate of any kind. $1 is the resolved party or null
-- (staff / dashboard). Plain SELECT in the READ ONLY REPEATABLE READ txn: no row-lock clause.
-- delivered uses LEAST(delivered, booked) for the working line; on predicate rows it is a no-op.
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
    coalesce(sum(d.pending), 0)::bigint as pending,
    coalesce(sum(d.pending) filter (where t.trade_type = 'INCOMPLETE'), 0)::bigint as incomplete_qty,
    coalesce(bool_or(d.short_awaiting_decision), false) as short_awaiting_decision
from trade t
join trade_delivery_v d on d.trade_id = t.id
where not t.void and not d.closed_short and d.pending > 0
    and ($1::bigint is null or t.counterparty_id = $1)
group by grouping sets (
    (t.counterparty_id, t.promised_date, t.commodity_id, t.side),
    (t.counterparty_id, t.commodity_id, t.side),
    (t.counterparty_id, t.side),
    (t.side)
)
order by g_party, party_id, side, g_commodity, commodity_id, g_date, promised_date nulls last
