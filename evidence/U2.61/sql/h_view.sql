-- U2.61 check h: trade_delivery_v after 0216 (spec Req 9h; data §1 0216; CR-062).
-- Run by evidence/U2.61/sql/run.sh. One transaction as toolaah_app, rolled back at the end.
-- u261_view_cols_0209 is the 0209 column list 00_seed.sql read before 0216 ran.

BEGIN;
SET LOCAL ROLE toolaah_app;

SELECT u261_assert('h', 'columns, order and types equal 0209 (information_schema.columns)',
    (SELECT array_agg(column_name::text || ' ' || data_type::text ORDER BY ordinal_position) FROM information_schema.columns
        WHERE table_name = 'trade_delivery_v')
    = (SELECT array_agg(column_name || ' ' || data_type ORDER BY ordinal_position) FROM u261_view_cols_0209),
    (SELECT string_agg(column_name::text, ', ' ORDER BY ordinal_position) FROM information_schema.columns
        WHERE table_name = 'trade_delivery_v'));

CREATE TEMP TABLE u261_h_before AS SELECT * FROM trade_delivery_v;

-- DO 901: two members delivered 29 of 30 kg (pending 10000); resid 4000 and 50000.
INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
VALUES (901, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -54000, 2, 600000, 'AWAIT_PICK');
INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4)
SELECT (SELECT id FROM delivery_net WHERE do_id = 901), t.id, 1, 300000, -v.r, v.r
FROM (VALUES ('M-901-1', 4000), ('M-901-2', 50000)) v(ref, r) JOIN trade t ON t.ref = v.ref;

SELECT t.ref, b.pending AS pending_before, a.pending AS pending_after
FROM trade t JOIN u261_h_before b ON b.trade_id = t.id JOIN trade_delivery_v a ON a.trade_id = t.id
WHERE t.ref LIKE 'M-901-%' ORDER BY t.ref;

SELECT u261_assert('h', 'member with resid_e4 4000: pending 10000 -> 6000',
    (SELECT b.pending = 10000 AND a.pending = 6000 FROM trade t JOIN u261_h_before b ON b.trade_id = t.id
        JOIN trade_delivery_v a ON a.trade_id = t.id WHERE t.ref = 'M-901-1'),
    'M-901-1');
SELECT u261_assert('h', 'member with resid_e4 50000: pending 10000 -> 0 (clamped)',
    (SELECT b.pending = 10000 AND a.pending = 0 FROM trade t JOIN u261_h_before b ON b.trade_id = t.id
        JOIN trade_delivery_v a ON a.trade_id = t.id WHERE t.ref = 'M-901-2'),
    'M-901-2');
SELECT u261_assert('h', 'members: every other column unchanged',
    NOT EXISTS (SELECT 1 FROM trade t JOIN u261_h_before b ON b.trade_id = t.id JOIN trade_delivery_v a ON a.trade_id = t.id
        WHERE t.ref LIKE 'M-901-%' AND (a.allocated_peti, a.delivered_peti, a.delivered_qty, a.unallocated, a.status,
            a.closed_short, a.short_closed_qty, a.short_awaiting_decision)
        IS DISTINCT FROM (b.allocated_peti, b.delivered_peti, b.delivered_qty, b.unallocated, b.status,
            b.closed_short, b.short_closed_qty, b.short_awaiting_decision)),
    'M-901-1, M-901-2');
SELECT u261_assert('h', 'non-member rows unchanged',
    NOT EXISTS ((SELECT * FROM u261_h_before WHERE trade_id NOT IN (SELECT id FROM trade WHERE ref LIKE 'M-901-%')
            EXCEPT SELECT * FROM trade_delivery_v WHERE trade_id NOT IN (SELECT id FROM trade WHERE ref LIKE 'M-901-%'))
        UNION ALL (SELECT * FROM trade_delivery_v WHERE trade_id NOT IN (SELECT id FROM trade WHERE ref LIKE 'M-901-%')
            EXCEPT SELECT * FROM u261_h_before WHERE trade_id NOT IN (SELECT id FROM trade WHERE ref LIKE 'M-901-%'))),
    (SELECT count(*) FROM u261_h_before) - 2 || ' rows');
SELECT u261_assert('h', 'a trade in no net reads the 0209 formula',
    NOT EXISTS (SELECT 1 FROM trade_delivery_v v JOIN trade t ON t.id = v.trade_id
        WHERE NOT EXISTS (SELECT 1 FROM delivery_net_trade m WHERE m.trade_id = t.id)
            AND v.pending <> greatest(t.qty - v.delivered_qty - t.short_closed_qty, 0)),
    (SELECT count(*) FROM trade t WHERE NOT EXISTS (SELECT 1 FROM delivery_net_trade m WHERE m.trade_id = t.id)) || ' non-member trades');

ROLLBACK;
\echo h: rolled back, nothing kept
