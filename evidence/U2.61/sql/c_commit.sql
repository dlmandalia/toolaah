-- U2.61 check c, COMMIT part: trg_dn_sums (M5) runs at COMMIT (spec Req 9c; guards §1 trg_dn_sums, §2
-- "net with 0 members / wrong w, petis, d / K=129"). Run by evidence/U2.61/sql/run.sh after c_attacks.sql.
--
-- Each case is a real transaction as toolaah_app whose statements all succeed; the COMMIT itself must fail
-- with P0001 toolaah:net_sums. psql keeps going on that error (ON_ERROR_STOP off around the COMMIT) and
-- u261_expect compares :LAST_ERROR_SQLSTATE / :LAST_ERROR_MESSAGE, raising FAIL (with ON_ERROR_STOP on)
-- otherwise. Members come from 10_fixtures.sql: M-701-1..129 on DO 701, M-702-1..2 on DO 702.

\set sums toolaah:net_sums

-- net with 0 members
\set ON_ERROR_STOP 0
\set LAST_ERROR_SQLSTATE 00000
\set LAST_ERROR_MESSAGE ''
BEGIN;
SET LOCAL ROLE toolaah_app;
INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
VALUES (702, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -2000, 2, 600000, 'AWAIT_PICK');
COMMIT;
\set ON_ERROR_STOP 1
SELECT u261_expect('c', 'net with 0 members', :'LAST_ERROR_SQLSTATE', :'LAST_ERROR_MESSAGE', 'P0001', :'sums');

-- K = 129 members, sums otherwise equal
\set ON_ERROR_STOP 0
\set LAST_ERROR_SQLSTATE 00000
\set LAST_ERROR_MESSAGE ''
BEGIN;
SET LOCAL ROLE toolaah_app;
INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
VALUES (701, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -129, 129, 129 * 300000, 'AWAIT_PICK');
INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4)
SELECT (SELECT id FROM delivery_net WHERE do_id = 701), t.id, 1, 300000, -1, 1
FROM trade t WHERE t.ref LIKE 'M-701-%';
COMMIT;
\set ON_ERROR_STOP 1
SELECT u261_expect('c', 'net with K = 129 members', :'LAST_ERROR_SQLSTATE', :'LAST_ERROR_MESSAGE', 'P0001', :'sums');

-- wrong w: members 300000 + 200000, net 600000
\set ON_ERROR_STOP 0
\set LAST_ERROR_SQLSTATE 00000
\set LAST_ERROR_MESSAGE ''
BEGIN;
SET LOCAL ROLE toolaah_app;
INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
VALUES (702, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -2000, 2, 600000, 'AWAIT_PICK');
INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES
    ((SELECT id FROM delivery_net WHERE do_id = 702), (SELECT id FROM trade WHERE ref = 'M-702-1'), 1, 300000, -1000, 1000),
    ((SELECT id FROM delivery_net WHERE do_id = 702), (SELECT id FROM trade WHERE ref = 'M-702-2'), 1, 200000, -1000, 1000);
COMMIT;
\set ON_ERROR_STOP 1
SELECT u261_expect('c', 'wrong w (member sum 500000, net 600000)', :'LAST_ERROR_SQLSTATE', :'LAST_ERROR_MESSAGE', 'P0001', :'sums');

-- wrong petis: members 1 + 1, net 3
\set ON_ERROR_STOP 0
\set LAST_ERROR_SQLSTATE 00000
\set LAST_ERROR_MESSAGE ''
BEGIN;
SET LOCAL ROLE toolaah_app;
INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
VALUES (702, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -2000, 3, 600000, 'AWAIT_PICK');
INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES
    ((SELECT id FROM delivery_net WHERE do_id = 702), (SELECT id FROM trade WHERE ref = 'M-702-1'), 1, 300000, -1000, 1000),
    ((SELECT id FROM delivery_net WHERE do_id = 702), (SELECT id FROM trade WHERE ref = 'M-702-2'), 1, 300000, -1000, 1000);
COMMIT;
\set ON_ERROR_STOP 1
SELECT u261_expect('c', 'wrong petis (member sum 2, net 3)', :'LAST_ERROR_SQLSTATE', :'LAST_ERROR_MESSAGE', 'P0001', :'sums');

-- wrong d: members -1000 + -500, net -2000
\set ON_ERROR_STOP 0
\set LAST_ERROR_SQLSTATE 00000
\set LAST_ERROR_MESSAGE ''
BEGIN;
SET LOCAL ROLE toolaah_app;
INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
VALUES (702, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -2000, 2, 600000, 'AWAIT_PICK');
INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES
    ((SELECT id FROM delivery_net WHERE do_id = 702), (SELECT id FROM trade WHERE ref = 'M-702-1'), 1, 300000, -1000, 1000),
    ((SELECT id FROM delivery_net WHERE do_id = 702), (SELECT id FROM trade WHERE ref = 'M-702-2'), 1, 300000, -500, 500);
COMMIT;
\set ON_ERROR_STOP 1
SELECT u261_expect('c', 'wrong d (member sum -1500, net_e4 -2000)', :'LAST_ERROR_SQLSTATE', :'LAST_ERROR_MESSAGE', 'P0001', :'sums');

SELECT u261_assert('c', 'no net left behind by the failed COMMITs',
    NOT EXISTS (SELECT 1 FROM delivery_net WHERE do_id IN (701, 702)), 'DO 701 and 702 have no net');

-- Control: K = 128 (the bound) commits.
BEGIN;
SET LOCAL ROLE toolaah_app;
INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status)
VALUES (701, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -128, 128, 128 * 300000, 'AWAIT_PICK');
INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4)
SELECT (SELECT id FROM delivery_net WHERE do_id = 701), t.id, 1, 300000, -1, 1
FROM trade t WHERE t.ref LIKE 'M-701-%' AND t.ref <> 'M-701-129';
COMMIT;
SELECT u261_assert('c', 'control: K = 128 members commits',
    (SELECT count(*) FROM delivery_net_trade m JOIN delivery_net n ON n.id = m.net_id WHERE n.do_id = 701) = 128,
    '128 members on DO 701');
