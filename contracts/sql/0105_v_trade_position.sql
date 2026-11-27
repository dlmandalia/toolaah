-- U1.66 M26 "Is it posted?" status rows (FR-62): one row per non-void trade with its delivery position.
-- Read-only view over trade and trade_delivery_v (0003). allocation(trade_id) lookups use allocation_trade_state_ix (0006).

create view v_trade_position as
select
    t.id as trade_id,
    t.ref,
    t.version,
    t.qty,
    d.delivered_qty,
    d.pending,
    d.status
from trade t
join trade_delivery_v d on d.trade_id = t.id
where not t.void;
