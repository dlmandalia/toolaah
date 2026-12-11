-- U2.61 check g: delivery_net_alloc_v (spec Req 9g; data §1 0217; api §7 golden; G-61-2).
-- Run by evidence/U2.61/sql/run.sh. One transaction as toolaah_app, rolled back at the end.
--
-- Nets (members from 10_fixtures.sql, each M-<do>-<n> a sell silver trade on DO <do>):
--   801 golden: two equal-w members, net -0.2 kg (-2000)          -> 1000, 1000 (api §7)
--   802 unequal w 300000 / 600000 / 900000, net -1001             -> floors 166, 333, 500 (rem 2);
--       remainders 1500000 > 1200000 > 900000, so +1 goes to members 1 and 2 -> 167, 334, 500
--   803 three equal-w members, net -2: floors 0, equal remainders  -> +1 by trade_id ASC: 1, 1, (0 omitted)
--   804 two equal-w members, net -2000, credit 600                 -> P = 1400 -> 700, 700
--   805 two equal-w members, net -2000, member 2 voided after      -> W is non-void only: 2000 to member 1

BEGIN;
SET LOCAL ROLE toolaah_app;

INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
SELECT d, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), ne, p, w, 'AWAIT_PICK'
FROM (VALUES (801, -2000, 2, 600000), (802, -1001, 6, 1800000), (803, -2, 3, 900000), (804, -2000, 2, 600000),
    (805, -2000, 2, 600000)) v(d, ne, p, w);
INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4)
SELECT n.id, t.id, v.p, v.w, v.de, -v.de
FROM (VALUES (801, 1, 1, 300000, -1000), (801, 2, 1, 300000, -1000),
    (802, 1, 1, 300000, -1001), (802, 2, 2, 600000, 0), (802, 3, 3, 900000, 0),
    (803, 1, 1, 300000, -1), (803, 2, 1, 300000, -1), (803, 3, 1, 300000, 0),
    (804, 1, 1, 300000, -1000), (804, 2, 1, 300000, -1000),
    (805, 1, 1, 300000, -1000), (805, 2, 1, 300000, -1000)) v(d, k, p, w, de)
JOIN delivery_net n ON n.do_id = v.d
JOIN trade t ON t.ref = 'M-' || v.d || '-' || v.k;
INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4)
VALUES ((SELECT id FROM delivery_net WHERE do_id = 804), (SELECT id FROM trade WHERE ref = 'M-804-1'), 31, 600);
RESET ROLE;
UPDATE trade SET void = true WHERE ref = 'M-805-2';
SET LOCAL ROLE toolaah_app;

SELECT n.do_id, t.ref, v.alloc_e4
FROM delivery_net_alloc_v v JOIN delivery_net n ON n.id = v.net_id JOIN trade t ON t.id = v.trade_id
WHERE n.do_id BETWEEN 801 AND 805 ORDER BY n.do_id, t.id;

CREATE TEMP TABLE u261_g_expect (do_id bigint, ref text, alloc_e4 bigint);
INSERT INTO u261_g_expect VALUES (801, 'M-801-1', 1000), (801, 'M-801-2', 1000),
    (802, 'M-802-1', 167), (802, 'M-802-2', 334), (802, 'M-802-3', 500),
    (803, 'M-803-1', 1), (803, 'M-803-2', 1),
    (804, 'M-804-1', 700), (804, 'M-804-2', 700),
    (805, 'M-805-1', 2000);
CREATE TEMP VIEW u261_g_got AS
SELECT n.do_id, t.ref, v.alloc_e4
FROM delivery_net_alloc_v v JOIN delivery_net n ON n.id = v.net_id JOIN trade t ON t.id = v.trade_id
WHERE n.do_id BETWEEN 801 AND 805;

SELECT u261_assert('g', 'view columns are (net_id, trade_id, alloc_e4), all bigint',
    (SELECT array_agg(column_name::text || ' ' || data_type::text ORDER BY ordinal_position) FROM information_schema.columns
        WHERE table_name = 'delivery_net_alloc_v') = ARRAY['net_id bigint', 'trade_id bigint', 'alloc_e4 bigint'],
    'read as ' || current_user);
SELECT u261_assert('g', 'api §7 golden: two equal-w members, net -0.2 kg -> 1000 and 1000',
    (SELECT array_agg(alloc_e4 ORDER BY ref) FROM u261_g_got WHERE do_id = 801) = ARRAY[1000, 1000]::bigint[],
    'DO 801');
SELECT u261_assert('g', 'unequal w: SUM(alloc_e4) = P = 1001, every row > 0',
    (SELECT sum(alloc_e4) FROM u261_g_got WHERE do_id = 802) = 1001
        AND (SELECT bool_and(alloc_e4 > 0) FROM u261_g_got WHERE do_id = 802),
    (SELECT string_agg(ref || '=' || alloc_e4, ', ' ORDER BY ref) FROM u261_g_got WHERE do_id = 802));
SELECT u261_assert('g', 'unequal w: remainder +1 by r DESC -> 167, 334, 500',
    (SELECT array_agg(alloc_e4 ORDER BY ref) FROM u261_g_got WHERE do_id = 802) = ARRAY[167, 334, 500]::bigint[],
    'r = 1500000, 1200000, 900000');
SELECT u261_assert('g', 'tie on r: +1 by trade_id ASC; the 0 row is not output',
    (SELECT array_agg(ref ORDER BY ref) FROM u261_g_got WHERE do_id = 803) = ARRAY['M-803-1', 'M-803-2']
        AND (SELECT sum(alloc_e4) FROM u261_g_got WHERE do_id = 803) = 2,
    (SELECT string_agg(ref || '=' || alloc_e4, ', ' ORDER BY ref) FROM u261_g_got WHERE do_id = 803));
SELECT u261_assert('g', 'partial credit 600 reduces P to 1400 -> 700 and 700',
    (SELECT array_agg(alloc_e4 ORDER BY ref) FROM u261_g_got WHERE do_id = 804) = ARRAY[700, 700]::bigint[],
    'DO 804');
SELECT u261_assert('g', 'void member excluded; W is the non-void sum, SUM = P',
    (SELECT array_agg(ref || '=' || alloc_e4 ORDER BY ref) FROM u261_g_got WHERE do_id = 805) = ARRAY['M-805-1=2000'],
    'DO 805');
SELECT u261_assert('g', 'all rows equal the expected set exactly',
    NOT EXISTS ((SELECT * FROM u261_g_expect EXCEPT SELECT * FROM u261_g_got)
        UNION ALL (SELECT * FROM u261_g_got EXCEPT SELECT * FROM u261_g_expect)),
    '10 rows on DOs 801-805');
SELECT u261_assert('g', 'only live nets (AWAIT_PICK, CARRIED, PRICE_DIFF_AWAIT_FIX) appear',
    NOT EXISTS (SELECT 1 FROM delivery_net_alloc_v v JOIN delivery_net n ON n.id = v.net_id
        WHERE n.status NOT IN ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX'))
        AND NOT EXISTS (SELECT 1 FROM delivery_net_alloc_v v JOIN delivery_net n ON n.id = v.net_id WHERE n.do_id IN (602, 603, 604)),
    'FULFILLED 602/604 and SETTLED 603 have no rows');

ROLLBACK;
\echo g: rolled back, nothing kept
