-- CR-193 due-scan bench seed: a deterministic 5-year trade history for the M12 DUE scan.
-- Run as the superuser after every contracts/sql migration, in one psql session (psql -v ON_ERROR_STOP=1).
-- Plain inserts and one stamp update through the existing constraints and triggers: no
-- session_replication_role, no DISABLE TRIGGER, no dropped constraint. setseed fixes every random()
-- draw, so a re-run gives the same rows. Bench today is 2026-12-21; trade_day spans 2021-12-21..2026-12-21.
--
-- Per trade (60,000): side buy/sell 50/50; party 1 holds ~12% (the heavy counterparty), parties 2..40
-- the rest; commodity silver or gold 50/50; qty = k bars (k 1..4) of the commodity's bar weight;
-- void 3%; HOLD (promised_date null) 4%; otherwise promised_date = trade_day + 0..29 days.
-- Delivery bucket of a non-void dated trade:
--   promised_date > today: open (no delivery) or part-delivered (k - 1 bars), 50/50
--   promised_date <= today: 1% open or part-delivered, 2% short-closed (k - 1 bars delivered, the
--   rest stamped short), 97% fully delivered (k bars)
-- Sell deliveries are RELEASED allocations, buy deliveries RECEIVED; 5% of the delivered trades also
-- carry a REVERSED allocation on one of their bars. Every bar sits on a receipt of a buy trade of the
-- same commodity.

begin;

select setseed(0.193) \g /dev/null

create temp table seed_plan as
select i,
       random() as r_side,
       random() as r_party,
       random() as r_commodity,
       random() as r_k,
       random() as r_void,
       random() as r_hold,
       random() as r_promise,
       random() as r_bucket,
       random() as r_reversed
from generate_series(1, 60000) as i
order by i;

insert into legal_entity (name, gstin)
select 'CR193 Entity ' || e, '24CRBEN' || lpad(e::text, 4, '0') || 'Z1Z' || e
from generate_series(1, 10) as e
order by e;

insert into party (code, display_name, legal_entity_id)
select 'CR193-P' || lpad(p::text, 2, '0'), 'CR193 Party ' || p,
       (select min(id) from legal_entity) + (p - 1) % 10
from generate_series(1, 40) as p
order by p;

create temp table seed_trade as
select s.i,
       case when s.r_side < 0.5 then 'buy' else 'sell' end as side,
       (select min(id) from party)
           + case when s.r_party < 0.12 then 0 else 1 + floor(s.r_party * 1000)::int % 39 end
           as counterparty_id,
       case when s.r_commodity < 0.5 then 'silver' else 'gold' end as commodity_code,
       1 + floor(s.r_k * 4)::int as k,
       s.r_void < 0.03 as void,
       date '2026-12-21' - (1826 - ((s.i - 1) * 1826) / 59999) as trade_day,
       s.r_hold < 0.04 as hold,
       s.r_promise,
       s.r_bucket,
       s.r_reversed
from seed_plan s;

alter table seed_trade add column promised_date date;
update seed_trade set promised_date = case when hold then null
                                          else trade_day + floor(r_promise * 30)::int end;

-- n_alloc: bars delivered; short: stamp the rest short after the allocations.
alter table seed_trade add column n_alloc int, add column short boolean;
update seed_trade set
    short = not void and promised_date <= date '2026-12-21'
            and r_bucket >= 0.01 and r_bucket < 0.03,
    n_alloc = case
        when void or promised_date is null then 0
        when promised_date > date '2026-12-21' then case when r_bucket < 0.5 then 0 else k - 1 end
        when r_bucket < 0.005 then 0
        when r_bucket < 0.03 then k - 1
        else k
    end;

insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile,
                   promised_date, price_state, serial, ref, void, source, trade_day, created_at, updated_at)
select st.side, 'standard', 'FIXED_MCX', st.counterparty_id, c.id,
       st.k * case when c.code = 'silver' then 300000 else 10000000 end,
       '{}'::jsonb, st.promised_date, 'OPEN_PRICED',
       row_number() over (partition by c.id, st.side order by st.i)::int,
       'CR193-' || st.i, st.void, 'ui', st.trade_day,
       st.trade_day::timestamptz, st.trade_day::timestamptz
from seed_trade st
join commodity c on c.code = st.commodity_code
order by st.i;

alter table seed_trade add column trade_id bigint, add column commodity_id bigint;
update seed_trade st set trade_id = t.id, commodity_id = t.commodity_id
from trade t where t.ref = 'CR193-' || st.i;

-- One receipt per buy trade, received on its trade day.
insert into receipt (trade_id, received_at)
select trade_id, trade_day::timestamptz
from seed_trade where side = 'buy'
order by trade_id;

-- Source buy of each trade: the latest buy of the same commodity at or before it (the first buy of
-- the commodity for sells older than every buy).
create temp table seed_src as
select st.trade_id,
       coalesce(max(case when st.side = 'buy' then st.trade_id end)
                    over (partition by st.commodity_id order by st.trade_id),
                min(case when st.side = 'buy' then st.trade_id end)
                    over (partition by st.commodity_id)) as buy_id
from seed_trade st;

insert into bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, supplier_party_id)
select st.commodity_id, 'CR193-T' || st.trade_id, j, 'CR193-B' || st.trade_id || '-' || j,
       case when st.commodity_code = 'silver' then 300000 else 10000000 end,
       r.id, case when st.commodity_code = 'silver' then 'Bench Silver' else 'Bench Gold' end,
       st.counterparty_id
from seed_trade st
join seed_src s on s.trade_id = st.trade_id
join receipt r on r.trade_id = s.buy_id
cross join lateral generate_series(1, st.n_alloc) as j
where st.n_alloc > 0
order by st.trade_id, j;

insert into allocation (bar_id, trade_id, state, delivery_date, package_qty, created_at, updated_at)
select b.id, st.trade_id, case when st.side = 'sell' then 'RELEASED' else 'RECEIVED' end,
       least(st.promised_date, date '2026-12-21'),
       case when st.commodity_code = 'silver' then 300000 end,
       st.trade_day::timestamptz, st.trade_day::timestamptz
from seed_trade st
join bar b on b.lot = 'CR193-T' || st.trade_id
where st.n_alloc > 0
order by st.trade_id, b.seq;

-- History: a REVERSED allocation on bar 1 of 5% of the delivered trades.
insert into allocation (bar_id, trade_id, state, delivery_date, package_qty, created_at, updated_at)
select b.id, st.trade_id, 'REVERSED', least(st.promised_date, date '2026-12-21'),
       case when st.commodity_code = 'silver' then 300000 end,
       st.trade_day::timestamptz, st.trade_day::timestamptz
from seed_trade st
join bar b on b.lot = 'CR193-T' || st.trade_id and b.seq = 1
where st.n_alloc > 0 and st.r_reversed < 0.05
order by st.trade_id;

-- Short-close stamp through the 0209 pair check and the 0225 over-stamp trigger.
update trade t set closed_short_at = least(st.promised_date + 7, date '2026-12-21')::timestamptz,
                   short_closed_qty = t.qty - st.n_alloc
                       * case when st.commodity_code = 'silver' then 300000 else 10000000 end
from seed_trade st
where st.trade_id = t.id and st.short;

commit;

analyze;
