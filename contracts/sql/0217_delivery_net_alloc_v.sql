-- U2.61 M00 FR-163 delivery_net_alloc_v: the remaining short of each live net split over its members
-- (04-lld/12-delta-v061-data.md v0.4 §1 0217; 12-delta-v061-api.md §7; 12-delta-v061-budgets.md; FR-157, FR-163).
-- Additive: a new view only. Built from data §1 (the annex §C text is not on this box): live nets are the
-- ix_dn_live statuses; P = -net_e4 - sum(credit_e4); each non-void member gets floor(P * w_e4 / W) with
-- W the sum of the non-void members' w_e4, and the rem = P - sum(floor) leftover units go +1 each by
-- (r DESC, trade_id ASC) where r is the division remainder. sum(alloc_e4) = P. Only alloc_e4 > 0 rows.
-- Bigint only: every SUM is cast ::bigint, the +1 is a CASE, and P * w_e4 <= 1e9 * 1e9 fits (R-7).
CREATE VIEW delivery_net_alloc_v (net_id, trade_id, alloc_e4) AS
WITH mem AS (
    SELECT n.id AS net_id, m.trade_id, m.w_e4,
        (-n.net_e4 - COALESCE(cr.credit_e4, 0))::bigint AS p,
        SUM(m.w_e4) OVER (PARTITION BY n.id)::bigint AS w
    FROM delivery_net n
    JOIN delivery_net_trade m ON m.net_id = n.id
    JOIN trade tr ON tr.id = m.trade_id
    LEFT JOIN (
        SELECT net_id, SUM(credit_e4)::bigint AS credit_e4 FROM delivery_net_credit GROUP BY net_id
    ) cr ON cr.net_id = n.id
    WHERE n.status IN ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX') AND NOT tr.void
),
split AS (
    SELECT net_id, trade_id, p, (p * w_e4) / w AS fl, (p * w_e4) % w AS r
    FROM mem
),
ranked AS (
    SELECT net_id, trade_id, fl,
        p - SUM(fl) OVER (PARTITION BY net_id)::bigint AS rem,
        row_number() OVER (PARTITION BY net_id ORDER BY r DESC, trade_id ASC) AS rn
    FROM split
)
SELECT net_id, trade_id, alloc_e4
FROM (
    SELECT net_id, trade_id, fl + CASE WHEN rn <= rem THEN 1 ELSE 0 END AS alloc_e4
    FROM ranked
) a
WHERE alloc_e4 > 0;

GRANT SELECT ON delivery_net_alloc_v TO toolaah_app, toolaah_ro;
