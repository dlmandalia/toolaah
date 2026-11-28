-- U1.65 M26 read views: dashboard and pending (03-hld-modules §2 M26; 02-prd FR-33; paths/read.yaml).
-- Additive only. trade(counterparty_id, trade_day) is already indexed by trade_counterparty_day_ix
-- (0006_domain_indexes.sql), so no index is added here.

-- FR-33: net qty and value per counterparty and calendar month, void trades left out.
-- Value is sum(+-qty * gst_incl_price_paise) / 10000 in numeric, rounded once per row to whole paise,
-- half away from zero; trades with no gst_incl_price_paise count in net_qty and unpriced_count only.
create view v_dashboard_party_period as
select
    t.counterparty_id,
    to_char(t.trade_day, 'YYYY-MM') as period,
    sum(case when t.side = 'buy' then t.qty else -t.qty end)::bigint as net_qty,
    coalesce(round(sum(
        case when t.side = 'buy' then t.qty::numeric else -t.qty::numeric end * t.gst_incl_price_paise
    ) * 0.0001), 0)::bigint as net_value_paise,
    count(*) filter (where t.gst_incl_price_paise is null) as unpriced_count
from trade t
where not t.void
group by t.counterparty_id, to_char(t.trade_day, 'YYYY-MM');

-- Non-void trades with qty still to deliver; delivery figures come from trade_delivery_v (ADR-004).
create view v_pending as
select
    t.id as trade_id,
    t.ref,
    t.side,
    t.counterparty_id,
    t.commodity_id,
    to_char(t.trade_day, 'YYYY-MM-DD') as trade_day,
    to_char(t.promised_date, 'YYYY-MM-DD') as promised_date,
    t.qty,
    d.delivered_qty,
    d.pending,
    d.status
from trade t
join trade_delivery_v d on d.trade_id = t.id
where not t.void and d.pending > 0;

-- 0014 grants cover only the relations that existed when it ran.
grant select on v_dashboard_party_period, v_pending to toolaah_app, toolaah_ro;
