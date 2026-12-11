-- U2.61 check c: every row of the guards §2 threat table, attack direction (spec Req 9c; guards §1, §2;
-- api §2; g7b A5, A7, A8, A19, A20). Run by evidence/U2.61/sql/run.sh after check d.
--
-- One transaction as toolaah_app, rolled back at the end. Each case runs in its own subtransaction
-- (u261_case) and prints PASS with the SQLSTATE and the exact message; P0001 cases match the exact
-- toolaah:<rule> text. Where toolaah_app is stopped by privilege (42501) before a trigger runs, the same
-- statement is repeated after RESET ROLE (labelled "owner") to prove the trigger itself. The sums at
-- COMMIT are in c_commit.sql; the two concurrent credits are run by run.sh.
-- Nets from check d: 601 EXTRA_BILLED, 602 FULFILLED, 603 SETTLED, 604 FULFILLED, 605 NET_ZERO,
-- 606 AWAIT_PICK. This file adds 710-713 in its own (rolled back) transaction.

\set net_immut toolaah:net_immut
\set inv_issued toolaah:invoice_issued
\set denied 'permission denied%'

BEGIN;
SET LOCAL ROLE toolaah_app;
SELECT current_user AS running_as \gset
\echo c: running as :running_as

-- Nets for this file only: 711 silver (member negatives), 710 gold, 712 EF, 713 PD.
SELECT u261_case('c', 'setup: ' || label, stmt, NULL, NULL) FROM (VALUES
    ('net DO 711 silver AWAIT_PICK', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (711, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -2000, 2, 600000, 'AWAIT_PICK')$q$),
    ('net DO 710 gold AWAIT_PICK', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (710, 1, 'sell', (SELECT id FROM commodity WHERE code = 'gold'), -2000, 2, 600000, 'AWAIT_PICK')$q$),
    ('net DO 712 AWAIT_FIX', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (712, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), 1000, 2, 600000, 'AWAIT_FIX')$q$),
    ('net DO 713 AWAIT_PICK', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (713, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -2000, 2, 600000, 'AWAIT_PICK')$q$),
    ('DO 713 SP>PD', $q$UPDATE delivery_net SET status = 'PRICE_DIFF_AWAIT_FIX' WHERE do_id = 713$q$)
) v(label, stmt);

-- Row: UPDATE/DELETE/TRUNCATE any child (REVOKE + trg_net_immut).
SELECT u261_case('c', op || ' ' || t, format(stmt, t), '42501', :'denied')
FROM (VALUES ('UPDATE', 'UPDATE %I SET net_id = net_id'), ('DELETE', 'DELETE FROM %I'), ('TRUNCATE', 'TRUNCATE %I'))
    o(op, stmt),
    (VALUES ('delivery_net_trade'), ('delivery_net_credit'), ('delivery_net_invoice')) c(t);
SELECT u261_case('c', 'DELETE delivery_net', 'DELETE FROM delivery_net', '42501', :'denied');
SELECT u261_case('c', 'TRUNCATE delivery_net', 'TRUNCATE delivery_net', '42501', :'denied');

-- Row: INSERT net as FU / ST / with fix_* (trg_dn_insert).
SELECT u261_case('c', label, stmt, 'P0001', :'net_immut') FROM (VALUES
    ('INSERT net as FULFILLED', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (720, 1, 'sell', 1, -2000, 2, 600000, 'FULFILLED')$q$),
    ('INSERT net as SETTLED', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (720, 1, 'sell', 1, -2000, 2, 600000, 'SETTLED')$q$),
    ('INSERT net as EXTRA_BILLED with fix_*', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status, fix_mcx_p, fix_prem_p, fix_rate_p) VALUES (720, 1, 'sell', 1, 1000, 2, 600000, 'EXTRA_BILLED', 1, 1, 2)$q$),
    ('INSERT AWAIT_FIX net with fix_rate_p', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status, fix_rate_p) VALUES (720, 1, 'sell', 1, 1000, 2, 600000, 'AWAIT_FIX', 9050000)$q$),
    ('INSERT short net as AWAIT_FIX (status not by sign)', $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (720, 1, 'sell', 1, -2000, 2, 600000, 'AWAIT_FIX')$q$)
) v(label, stmt);

-- Row: member INSERT later xid / buy / gold / other party / other commodity / other DO / void, plus a
-- RELEASED peti allocation with no allocation.do_id stamp (A20 negative). Control: a stamped member passes.
SELECT u261_case('c', 'control: stamped sell silver member M-711-1 into DO 711 (A20)',
    $q$INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = 711), (SELECT id FROM trade WHERE ref = 'M-711-1'), 1, 300000, -1000, 1000)$q$,
    NULL, NULL);
SELECT u261_case('c', label, format('INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = %s), (SELECT id FROM trade WHERE ref = %L), 1, 300000, -1000, 1000)', d, ref),
    'P0001', :'net_immut')
FROM (VALUES
    ('member INSERT in a later xid (DO 606 committed by check d)', 606, 'M-606-3'),
    ('member INSERT of a buy trade', 711, 'X-buy'),
    ('member INSERT of a gold trade (allocation.package_qty IS NULL)', 710, 'X-gold-alloc'),
    ('member INSERT of another party''s trade', 711, 'X-other-party'),
    ('member INSERT of another commodity''s trade', 711, 'X-other-commodity'),
    ('member INSERT of a trade released under another DO', 711, 'X-other-do'),
    ('member INSERT of a void trade', 711, 'X-void'),
    ('member INSERT with no allocation.do_id stamp (A20 negative)', 711, 'X-no-stamp')
) v(label, d, ref);

-- Row: UPDATE trade side, counterparty_id or commodity_id of a member (trg_trade_member_immut).
SELECT u261_case('c', label, stmt, 'P0001', :'net_immut') FROM (VALUES
    ('UPDATE member trade side', $q$UPDATE trade SET side = 'buy' WHERE ref = 'M-606-1'$q$),
    ('UPDATE member trade counterparty_id', $q$UPDATE trade SET counterparty_id = 2 WHERE ref = 'M-606-1'$q$),
    ('UPDATE member trade commodity_id', $q$UPDATE trade SET commodity_id = (SELECT id FROM commodity WHERE code = 'gold') WHERE ref = 'M-606-1'$q$)
) v(label, stmt);

-- Row: delivery_net.side = 'buy' INSERT or UPDATE (CHECK + column GRANT).
SELECT u261_case('c', 'INSERT net with side buy',
    $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (721, 1, 'buy', 1, -2000, 2, 600000, 'AWAIT_PICK')$q$,
    '23514', 'new row for relation "delivery_net" violates check constraint "delivery_net_side_check"');
SELECT u261_case('c', 'UPDATE net side to buy', $q$UPDATE delivery_net SET side = 'buy' WHERE do_id = 606$q$, '42501', :'denied');

-- Row: second net same key (UNIQUE -> 23505 -> 2033).
SELECT u261_case('c', 'second net on the key of DO 606',
    $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (606, 1, 'sell', (SELECT id FROM commodity WHERE code = 'silver'), -2000, 2, 600000, 'AWAIT_PICK')$q$,
    '23505', 'duplicate key value violates unique constraint "delivery_net_do_party_side_commodity_key"');

-- Row: backward / skipped status, edit key or net_e4 (trg_dn_transition + GRANT).
SELECT u261_case('c', label, stmt, 'P0001', :'net_immut') FROM (VALUES
    ('backward EB>EF (DO 601)', $q$UPDATE delivery_net SET status = 'AWAIT_FIX' WHERE do_id = 601$q$),
    ('backward FU>SP (DO 604)', $q$UPDATE delivery_net SET status = 'AWAIT_PICK' WHERE do_id = 604$q$),
    ('backward ST>PD (DO 603)', $q$UPDATE delivery_net SET status = 'PRICE_DIFF_AWAIT_FIX' WHERE do_id = 603$q$),
    ('skipped SP>ST (DO 606)', $q$UPDATE delivery_net SET status = 'SETTLED' WHERE do_id = 606$q$),
    ('skipped EF>FU (DO 712)', $q$UPDATE delivery_net SET status = 'FULFILLED' WHERE do_id = 712$q$),
    ('sign change SP>EB (DO 606)', $q$UPDATE delivery_net SET status = 'EXTRA_BILLED' WHERE do_id = 606$q$),
    ('PD>FU (DO 713)', $q$UPDATE delivery_net SET status = 'FULFILLED' WHERE do_id = 713$q$),
    ('NET_ZERO>FU (DO 605)', $q$UPDATE delivery_net SET status = 'FULFILLED' WHERE do_id = 605$q$)
) v(label, stmt);
SELECT u261_case('c', 'app UPDATE net ' || col, format('UPDATE delivery_net SET %s WHERE do_id = 606', expr), '42501', :'denied')
FROM (VALUES ('do_id', 'do_id = 607'), ('party_id', 'party_id = 2'), ('commodity_id', 'commodity_id = 2'),
    ('net_e4', 'net_e4 = -1000'), ('petis', 'petis = 3'), ('w_e4', 'w_e4 = 900000'),
    ('created_xid', 'created_xid = pg_current_xact_id()')) v(col, expr);

-- Row: rewrite fix_* (settle stamp immutability); un-stamp closed_short_at (CR-034 trigger).
SELECT u261_case('c', label, stmt, 'P0001', :'net_immut') FROM (VALUES
    ('rewrite fix_rate_p on EXTRA_BILLED (DO 601)', $q$UPDATE delivery_net SET fix_rate_p = 9999999 WHERE do_id = 601$q$),
    ('clear fix_mcx_p on SETTLED (DO 603)', $q$UPDATE delivery_net SET fix_mcx_p = NULL WHERE do_id = 603$q$),
    ('fix_* on SP>CF (DO 606)', $q$UPDATE delivery_net SET status = 'CARRIED', fix_rate_p = 9050000 WHERE do_id = 606$q$),
    ('fix_* with status unchanged (DO 606)', $q$UPDATE delivery_net SET fix_rate_p = 9050000 WHERE do_id = 606$q$),
    ('fix_* on EF with status unchanged (DO 712)', $q$UPDATE delivery_net SET fix_rate_p = 9050000 WHERE do_id = 712$q$)
) v(label, stmt);
SELECT u261_case('c', 'un-stamp closed_short_at (X-stamped)',
    $q$UPDATE trade SET closed_short_at = NULL, short_closed_qty = 0 WHERE ref = 'X-stamped'$q$,
    'P0001', 'trg_trade_closed_short_immut: closed_short_at and short_closed_qty are set once (trade %)');

-- A19 (R-7): CHECKs reject net_e4 > 1e9 and fix_rate_p outside 1..1e9.
SELECT u261_case('c', 'INSERT net with net_e4 = 1e9 + 1',
    $q$INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (722, 1, 'sell', 1, 1000000001, 2, 1000000000, 'AWAIT_FIX')$q$,
    '23514', 'new row for relation "delivery_net" violates check constraint "delivery_net_net_e4_check"');
SELECT u261_case('c', 'EF>EB with fix_rate_p = ' || r,
    format($q$UPDATE delivery_net SET status = 'EXTRA_BILLED', fix_mcx_p = 1, fix_prem_p = 1, fix_rate_p = %s WHERE do_id = 712$q$, r),
    '23514', 'new row for relation "delivery_net" violates check constraint "delivery_net_fix_rate_p_check"')
FROM (VALUES ('0'), ('-1'), ('1000000001')) v(r);

-- Row: second ISSUED note per net (ux_note_net_issued); the net columns pair CHECK. Owner: no app grant.
RESET ROLE;
SELECT u261_case('c', 'second ISSUED note for DO 606 (owner)',
    $q$INSERT INTO note (issuer_id, fy, kind, status, amount_rupee, net_id, net_kind, linked_inv_no) VALUES (1, '26-27', 'DN', 'ISSUED', 400, (SELECT id FROM delivery_net WHERE do_id = 606), 'NET_EXTRA', 'INV-2')$q$,
    '23505', 'duplicate key value violates unique constraint "ux_note_net_issued"');
SELECT u261_case('c', 'note with net_id and no net_kind (owner)',
    $q$INSERT INTO note (issuer_id, fy, kind, status, amount_rupee, net_id) VALUES (1, '26-27', 'DN', 'SUPERSEDED', 400, (SELECT id FROM delivery_net WHERE do_id = 601))$q$,
    '23514', 'new row for relation "note" violates check constraint "note_net_kind_pair_check"');
SELECT u261_case('c', 'note with an unknown net_kind (owner)',
    $q$INSERT INTO note (issuer_id, fy, kind, status, amount_rupee, net_id, net_kind) VALUES (1, '26-27', 'DN', 'SUPERSEDED', 400, (SELECT id FROM delivery_net WHERE do_id = 601), 'NET_OTHER')$q$,
    '23514', 'new row for relation "note" violates check constraint "note_net_kind_check"');
SET LOCAL ROLE toolaah_app;

-- Row: second net line (ux_inv_line_net).
SELECT u261_case('c', 'second net line for DO 601 (on unissued INV-1)',
    $q$INSERT INTO invoice_line (invoice_id, net_id, amount_p) VALUES ((SELECT id FROM invoice WHERE invoice_no = 'INV-1'), (SELECT id FROM delivery_net WHERE do_id = 601), 905000)$q$,
    '23505', 'duplicate key value violates unique constraint "ux_inv_line_net"');

-- Row: net line INSERT on an issued invoice; line UPDATE/DELETE (old or new invoice issued).
SELECT u261_case('c', 'net line INSERT on issued INV-2',
    $q$INSERT INTO invoice_line (invoice_id, net_id, amount_p) VALUES ((SELECT id FROM invoice WHERE invoice_no = 'INV-2'), (SELECT id FROM delivery_net WHERE do_id = 603), 1000)$q$,
    'P0001', :'inv_issued');
SELECT u261_case('c', 'net line INSERT on SUPERSEDED (issued) INV-3',
    $q$INSERT INTO invoice_line (invoice_id, net_id, amount_p) VALUES ((SELECT id FROM invoice WHERE invoice_no = 'INV-3'), (SELECT id FROM delivery_net WHERE do_id = 603), 1000)$q$,
    'P0001', :'inv_issued');
SELECT u261_case('c', label, stmt, '42501', :'denied') FROM (VALUES
    ('app UPDATE line on issued INV-2', $q$UPDATE invoice_line SET rate_paise = 1 WHERE invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-2')$q$),
    ('app DELETE line on issued INV-2', $q$DELETE FROM invoice_line WHERE invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-2')$q$),
    ('app UPDATE line on unissued INV-1', $q$UPDATE invoice_line SET rate_paise = 1 WHERE invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-1')$q$),
    ('app TRUNCATE invoice_line', $q$TRUNCATE invoice_line$q$)
) v(label, stmt);
RESET ROLE;
SELECT u261_case('c', label, stmt, 'P0001', :'inv_issued') FROM (VALUES
    ('owner UPDATE line on issued INV-2 (OLD issued)', $q$UPDATE invoice_line SET rate_paise = 1 WHERE invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-2')$q$),
    ('owner DELETE line on issued INV-2', $q$DELETE FROM invoice_line WHERE invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-2')$q$),
    ('owner moves a line from unissued INV-1 into issued INV-2 (NEW issued)', $q$UPDATE invoice_line SET invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-2') WHERE invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-1')$q$),
    ('owner moves the net line out of issued INV-5', $q$UPDATE invoice_line SET invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-1') WHERE net_id IS NOT NULL$q$)
) v(label, stmt);
SELECT u261_case('c', 'control: owner UPDATE line on unissued INV-1 passes trg_inv_line_guard_ud',
    $q$UPDATE invoice_line SET rate_paise = 9100001 WHERE invoice_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-1')$q$,
    NULL, NULL);
SELECT u261_case('c', 'owner edits payload of issued INV-2 (trg_inv_issued_immut)',
    $q$UPDATE invoice SET payload = '{"x":1}', version = version + 1 WHERE invoice_no = 'INV-2'$q$,
    'P0001', :'inv_issued');
SET LOCAL ROLE toolaah_app;

-- Row: edit frozen columns of an issued invoice (trg_inv_issued_immut), each of the 10 columns.
SELECT u261_case('c', 'edit issued INV-2 ' || col, format('UPDATE invoice SET %s, version = version + 1 WHERE invoice_no = %L', expr, 'INV-2'),
    'P0001', :'inv_issued')
FROM (VALUES ('issued_at', 'issued_at = issued_at + interval ''1 second'''), ('issued_at (clear)', 'issued_at = NULL'),
    ('invoice_no', 'invoice_no = ''INV-2X'''), ('fy', 'fy = ''27-28'''), ('issuer_id', 'issuer_id = 2'),
    ('document_date', 'document_date = DATE ''2026-01-01'''), ('party_id', 'party_id = 2'), ('do_id', 'do_id = 9999'),
    ('booking_id', 'booking_id = 1'), ('payload', 'payload = ''{"x":1}'''), ('chain_root_id', 'chain_root_id = id + 1000'))
    v(col, expr);
SELECT u261_case('c', 'edit payload of SUPERSEDED (issued) INV-3',
    $q$UPDATE invoice SET payload = '{"x":1}' WHERE invoice_no = 'INV-3'$q$, 'P0001', :'inv_issued');

-- Row: second event per (net, trade, kind) / second OPEN ask per net.
SELECT u261_case('c', 'second FR-162 event for (DO 602, M-602-1, SHORT_CARRY_FWD)',
    $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900002, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'system', 'system', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'M-602-1')::text, jsonb_build_object('net_id', (SELECT id FROM delivery_net WHERE do_id = 602), 'kind', 'SHORT_CARRY_FWD', 'inv_no', '-', 'petis_combined', 2, 'net_e4', -2000, 'net_short_e4', 1500), 1)$q$,
    '23505', 'duplicate key value violates unique constraint "ux_event_net"');
SELECT u261_case('c', 'second OPEN net ask for DO 606 (carry_settle Q-N2 is OPEN)',
    $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-N3', 'net_fix', 'jid', jsonb_build_object('net_id', (SELECT id FROM delivery_net WHERE do_id = 606)), 'OPEN')$q$,
    '23505', 'duplicate key value violates unique constraint "ux_ask_open_net"');
SELECT u261_case('c', label, stmt, '23514', 'new row for relation "ask" violates check constraint "ask_net_or_trade_key_check"') FROM (VALUES
    ('net ask keyed by both net_id and trade_id', $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-N4', 'net_fix', 'jid', '{"net_id":1,"trade_id":1}', 'OPEN')$q$),
    ('net ask keyed by neither', $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-N5', 'net_fix', 'jid', '{}', 'OPEN')$q$),
    ('carry_settle ask keyed by both', $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-N6', 'carry_settle', 'jid', '{"net_id":1,"trade_id":1}', 'OPEN')$q$)
) v(label, stmt);
SELECT u261_case('c', 'ask kind outside the 0210 list + net_fix',
    $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-N7', 'net_other', 'jid', '{"net_id":1}', 'OPEN')$q$,
    '23514', 'new row for relation "ask" violates check constraint "ask_kind_check"');

-- Row: over-credit; credit on PD/ST/FU/EF/Z (and EB); non-member credit (trg_dnc_cap / FK).
SELECT u261_case('c', 'over-credit: 2001 on DO 606 (cap 2000)',
    $q$INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = 606), (SELECT id FROM trade WHERE ref = 'M-606-1'), 21, 2001)$q$,
    'P0001', :'net_immut');
SELECT u261_case('c', 'credit on ' || st || ' (DO ' || d || ')',
    format('INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = %s), (SELECT id FROM trade WHERE ref = %L), 22, 1)', d, 'M-' || d || '-1'),
    'P0001', :'net_immut')
FROM (VALUES (713, 'PRICE_DIFF_AWAIT_FIX'), (603, 'SETTLED'), (604, 'FULFILLED'), (602, 'FULFILLED after CARRIED'),
    (712, 'AWAIT_FIX'), (605, 'NET_ZERO'), (601, 'EXTRA_BILLED')) v(d, st);
SELECT u261_case('c', 'non-member credit on DO 606',
    $q$INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = 606), (SELECT id FROM trade WHERE ref = 'X-other-do'), 23, 1)$q$,
    '23503', 'insert or update on table "delivery_net_credit" violates foreign key constraint "delivery_net_credit_net_id_trade_id_fkey"');

-- Row: answer overwrite (trg_ask_answer_once).
SELECT u261_case('c', 'setup: an EXPIRED ask with no answer',
    $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-X1', 'alias', 'jid', '{}', 'EXPIRED')$q$, NULL, NULL);
SELECT u261_case('c', label, stmt, 'P0001', 'toolaah:ask_answer_once') FROM (VALUES
    ('overwrite the answer of ANSWERED Q-N1', $q$UPDATE ask SET answer = '{"mcx_p":1}' WHERE q_no = 'Q-N1'$q$),
    ('clear the answer of ANSWERED Q-N1', $q$UPDATE ask SET answer = NULL WHERE q_no = 'Q-N1'$q$),
    ('answer an EXPIRED ask', $q$UPDATE ask SET answer = '{"pick":"carry"}' WHERE q_no = 'Q-X1'$q$)
) v(label, stmt);

-- DDL and GUC bypass: owner / migration role only.
SELECT u261_case('c', label, stmt, '42501', p) FROM (VALUES
    ('ALTER TABLE delivery_net DISABLE TRIGGER trg_dn_transition', 'ALTER TABLE delivery_net DISABLE TRIGGER trg_dn_transition', 'must be owner of table delivery_net'),
    ('ALTER TABLE delivery_net DROP CONSTRAINT delivery_net_side_check', 'ALTER TABLE delivery_net DROP CONSTRAINT delivery_net_side_check', 'must be owner of table delivery_net'),
    ('ALTER TABLE invoice_line DISABLE TRIGGER trg_inv_line_net_ins', 'ALTER TABLE invoice_line DISABLE TRIGGER trg_inv_line_net_ins', 'must be owner of table invoice_line'),
    ('ALTER TABLE invoice DISABLE TRIGGER trg_inv_issued_immut', 'ALTER TABLE invoice DISABLE TRIGGER trg_inv_issued_immut', 'must be owner of table invoice'),
    ('SET session_replication_role = replica', 'SET session_replication_role = replica', 'permission denied to set parameter "session_replication_role"')
) v(label, stmt, p);

-- The owner-role proofs for the triggers behind the 42501 rows above.
RESET ROLE;
SELECT u261_case('c', 'owner ' || op || ' ' || t || ' (trg_net_immut)', format(stmt, t), 'P0001', :'net_immut')
FROM (VALUES ('UPDATE', 'UPDATE %I SET net_id = net_id'), ('DELETE', 'DELETE FROM %I')) o(op, stmt),
    (VALUES ('delivery_net_trade'), ('delivery_net_credit'), ('delivery_net_invoice')) c(t);
SELECT u261_case('c', 'owner DELETE delivery_net (trg_net_immut)', 'DELETE FROM delivery_net', 'P0001', :'net_immut');
SELECT u261_case('c', 'owner UPDATE net ' || col || ' (trg_dn_transition)', format('UPDATE delivery_net SET %s WHERE do_id = 606', expr),
    'P0001', :'net_immut')
FROM (VALUES ('do_id', 'do_id = 607'), ('party_id', 'party_id = 2'), ('side', 'side = ''buy'''), ('commodity_id', 'commodity_id = 2'),
    ('net_e4', 'net_e4 = -1000'), ('petis', 'petis = 3'), ('w_e4', 'w_e4 = 900000'),
    ('created_xid', 'created_xid = pg_current_xact_id()')) v(col, expr);

ROLLBACK;
\echo c: rolled back, nothing kept
