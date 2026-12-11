-- U2.61 check d: guards §2 "Allowed direction" (spec Req 9d; guards §1, §2; data §1; g7b A15, A20, A21).
-- Run by evidence/U2.61/sql/run.sh before check c, which attacks the nets committed here.
--
-- One transaction as toolaah_app, committed at the end, so trg_dn_sums and the v048 deferred invoice
-- triggers really run at COMMIT. The owner role is used only for the note INSERT (toolaah_app has no
-- grant on note; see defects.md). Every statement prints one PASS line.

\set silver '(SELECT id FROM commodity WHERE code = ''silver'')'

BEGIN;
SET LOCAL ROLE toolaah_app;
SELECT current_user AS running_as \gset
\echo d: running as :running_as

-- Handover: net + members in one xid, sums equal (A20: allocations stamped with the net's DO pass).
SELECT u261_case('d', 'INSERT net DO ' || d || ' (' || st || ', net_e4 ' || ne || ')',
    format('INSERT INTO delivery_net (do_id, party_id, side, commodity_id, net_e4, petis, w_e4, status) VALUES (%s, 1, %L, %s, %s, 2, 600000, %L)',
        d, 'sell', :'silver', ne, st), NULL, NULL)
FROM (VALUES (601, 1000, 'AWAIT_FIX'), (602, -2000, 'AWAIT_PICK'), (603, -2000, 'AWAIT_PICK'), (604, -2000, 'AWAIT_PICK'),
    (605, 0, 'NET_ZERO'), (606, -2000, 'AWAIT_PICK')) v(d, ne, st);

SELECT u261_case('d', 'INSERT member M-' || d || '-' || n || ' (stamped allocation.do_id = net DO)',
    format('INSERT INTO delivery_net_trade (net_id, trade_id, petis, w_e4, d_e4, resid_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = %s), (SELECT id FROM trade WHERE ref = %L), 1, 300000, %s, %s)',
        d, 'M-' || d || '-' || n, de, re), NULL, NULL)
FROM (VALUES (601, 1, 600, 0), (601, 2, 400, 0), (602, 1, -1000, 1000), (602, 2, -1000, 1000),
    (603, 1, -1000, 1000), (603, 2, -1000, 1000), (604, 1, -1000, 1000), (604, 2, -1000, 1000),
    (605, 1, 500, 0), (605, 2, -500, 0), (606, 1, -1000, 1000), (606, 2, -1000, 1000)) v(d, n, de, re);

-- Listed moves, fix_* stamped once on EF>EB and PD>ST, credit within the cap on SP and CF.
SELECT u261_case('d', label, stmt, NULL, NULL) FROM (VALUES
    ('EF>EB with fix_* stamped (DO 601)',
        $q$UPDATE delivery_net SET status = 'EXTRA_BILLED', fix_mcx_p = 9000000, fix_prem_p = 50000, fix_rate_p = 9050000 WHERE do_id = 601$q$),
    ('credit 500 on SP within cap (DO 602)',
        $q$INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = 602), (SELECT id FROM trade WHERE ref = 'M-602-1'), 1, 500)$q$),
    ('SP>CF (DO 602)',
        $q$UPDATE delivery_net SET status = 'CARRIED' WHERE do_id = 602$q$),
    ('credit 1500 on CF up to the cap exactly (DO 602)',
        $q$INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = 602), (SELECT id FROM trade WHERE ref = 'M-602-2'), 2, 1500)$q$),
    ('CF>FU (DO 602)',
        $q$UPDATE delivery_net SET status = 'FULFILLED' WHERE do_id = 602$q$),
    ('SP>PD (DO 603)',
        $q$UPDATE delivery_net SET status = 'PRICE_DIFF_AWAIT_FIX' WHERE do_id = 603$q$),
    ('PD>ST with fix_* stamped (DO 603)',
        $q$UPDATE delivery_net SET status = 'SETTLED', fix_mcx_p = 9100000, fix_prem_p = 50000, fix_rate_p = 9150000 WHERE do_id = 603$q$),
    ('SP>FU (DO 604)',
        $q$UPDATE delivery_net SET status = 'FULFILLED' WHERE do_id = 604$q$),
    ('status unchanged (DO 606 stays AWAIT_PICK)',
        $q$UPDATE delivery_net SET status = status WHERE do_id = 606$q$),
    ('member trade: non-key column update',
        $q$UPDATE trade SET promised_date = DATE '2026-12-20', version = version + 1 WHERE ref = 'M-606-1'$q$),
    ('member trade: key columns set to the same values',
        $q$UPDATE trade SET side = 'sell', counterparty_id = 1, commodity_id = (SELECT id FROM commodity WHERE code = 'silver') WHERE ref = 'M-606-1'$q$),
    ('non-member trade: side update',
        $q$UPDATE trade SET side = 'buy' WHERE ref = 'SEED-1'$q$)
) v(label, stmt);

-- Invoice lines (R-2): v053 per-trade lines on any invoice; one net line on an unissued invoice, then
-- issue (R-6: lines first, stamp last, one statement) and supersede (v048 T1, T2 at COMMIT).
SELECT u261_case('d', label, stmt, NULL, NULL) FROM (VALUES
    ('v053 per-trade line INSERT on issued INV-2 (R-2)',
        $q$INSERT INTO invoice_line (invoice_id, trade_id, rate_paise) VALUES ((SELECT id FROM invoice WHERE invoice_no = 'INV-2'), (SELECT id FROM trade WHERE ref = 'M-606-1'), 9100000)$q$),
    ('v053 per-trade line INSERT on unissued INV-1',
        $q$INSERT INTO invoice_line (invoice_id, trade_id, rate_paise) VALUES ((SELECT id FROM invoice WHERE invoice_no = 'INV-1'), (SELECT id FROM trade WHERE ref = 'M-606-2'), 9100000)$q$),
    ('INSERT invoice INV-5 RECEIVED',
        $q$INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, do_id) VALUES (1, 'INV-5', '26-27', 'RECEIVED', false, 1, 9005)$q$),
    ('net line INSERT on unissued INV-5 (DO 601)',
        $q$INSERT INTO invoice_line (invoice_id, net_id, amount_p) VALUES ((SELECT id FROM invoice WHERE invoice_no = 'INV-5'), (SELECT id FROM delivery_net WHERE do_id = 601), 905000)$q$),
    ('issue INV-5: one UPDATE sets CURRENT, chain_root_id and issued_at (R-6)',
        $q$UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, issued_at = clock_timestamp(), version = version + 1 WHERE invoice_no = 'INV-5' AND issued_at IS NULL$q$),
    ('link DO 601 net to the INV-5 chain',
        $q$INSERT INTO delivery_net_invoice (net_id, invoice_chain_root_id) VALUES ((SELECT id FROM delivery_net WHERE do_id = 601), (SELECT id FROM invoice WHERE invoice_no = 'INV-5')) ON CONFLICT (net_id) DO NOTHING$q$),
    ('link DO 603 net to the same chain (M7: many nets per chain)',
        $q$INSERT INTO delivery_net_invoice (net_id, invoice_chain_root_id) VALUES ((SELECT id FROM delivery_net WHERE do_id = 603), (SELECT id FROM invoice WHERE invoice_no = 'INV-5')) ON CONFLICT (net_id) DO NOTHING$q$),
    ('second link of DO 601 is a no-op (ON CONFLICT (net_id) DO NOTHING)',
        $q$INSERT INTO delivery_net_invoice (net_id, invoice_chain_root_id) VALUES ((SELECT id FROM delivery_net WHERE do_id = 601), (SELECT id FROM invoice WHERE invoice_no = 'INV-5')) ON CONFLICT (net_id) DO NOTHING$q$),
    ('INSERT INV-6 RECEIVED superseding INV-5',
        $q$INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, do_id, supersedes_id) VALUES (1, 'INV-6', '26-27', 'RECEIVED', false, 1, 9005, (SELECT id FROM invoice WHERE invoice_no = 'INV-5'))$q$),
    ('supersede issued INV-5: CURRENT>SUPERSEDED (status, is_current, superseded_by_id, version not frozen)',
        $q$UPDATE invoice SET status = 'SUPERSEDED', is_current = false, superseded_by_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-6'), version = version + 1 WHERE invoice_no = 'INV-5'$q$),
    ('issue INV-6 as the chain''s CURRENT',
        $q$UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-5'), issued_at = clock_timestamp(), version = version + 1 WHERE invoice_no = 'INV-6' AND issued_at IS NULL$q$)
) v(label, stmt);

-- Asks: a net-keyed net_fix ask answered once while OPEN; a net-keyed carry_settle ask; the pre-existing
-- trade-keyed carry_settle ask (0210 shape) and a new one, both under the new ask CHECK.
SELECT u261_case('d', label, stmt, NULL, NULL) FROM (VALUES
    ('INSERT OPEN net_fix ask keyed by net_id (DO 606)',
        $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-N1', 'net_fix', 'jid', jsonb_build_object('net_id', (SELECT id FROM delivery_net WHERE do_id = 606)), 'OPEN')$q$),
    ('one answer while OPEN',
        $q$UPDATE ask SET state = 'ANSWERED', answer = '{"mcx_p":9000000,"prem_p":50000}', version = version + 1 WHERE q_no = 'Q-N1' AND state = 'OPEN'$q$),
    ('INSERT OPEN carry_settle ask keyed by net_id (DO 606, the net_fix ask is ANSWERED)',
        $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-N2', 'carry_settle', 'jid', jsonb_build_object('net_id', (SELECT id FROM delivery_net WHERE do_id = 606)), 'OPEN')$q$),
    ('INSERT new trade-keyed carry_settle ask (v053)',
        $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-T2', 'carry_settle', 'jid', jsonb_build_object('trade_id', (SELECT id FROM trade WHERE ref = 'X-other-do'), 'short_qty_e4', 2000), 'OPEN')$q$),
    ('answer the pre-existing trade-keyed carry_settle ask Q-001 (row re-checked)',
        $q$UPDATE ask SET state = 'ANSWERED', answer = '{"pick":"carry"}', version = version + 1 WHERE q_no = 'Q-001' AND state = 'OPEN'$q$),
    ('one FR-162 event per (net, trade, kind)',
        $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900001, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'system', 'system', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'M-602-1')::text, jsonb_build_object('net_id', (SELECT id FROM delivery_net WHERE do_id = 602), 'kind', 'SHORT_CARRY_FWD', 'inv_no', '-', 'petis_combined', 2, 'net_e4', -2000, 'net_short_e4', 1500), 1)$q$)
) v(label, stmt);

SELECT u261_assert('d', 'pre-existing trade-keyed carry_settle ask satisfies the new ask CHECK',
    (SELECT convalidated FROM pg_constraint WHERE conname = 'ask_net_or_trade_key_check')
        AND NOT EXISTS (SELECT 1 FROM ask WHERE kind IN ('carry_settle', 'net_fix')
            AND (payload ? 'net_id') = (payload ? 'trade_id')),
    'ask_net_or_trade_key_check validated; Q-001 payload ' || (SELECT payload::text FROM ask WHERE q_no = 'Q-001'));

-- One ISSUED note per net (owner: toolaah_app has no grant on note, defects.md).
RESET ROLE;
SELECT u261_case('d', 'one ISSUED NET_SHORT note for DO 606 (owner)',
    $q$INSERT INTO note (issuer_id, fy, kind, status, amount_rupee, net_id, net_kind, linked_inv_no) VALUES (1, '26-27', 'CN', 'ISSUED', 400, (SELECT id FROM delivery_net WHERE do_id = 606), 'NET_SHORT', 'INV-2')$q$,
    NULL, NULL);
SELECT u261_case('d', 'legacy CN note with no net columns (A21, owner)',
    $q$INSERT INTO note (issuer_id, fy, kind, status, amount_rupee) VALUES (1, '26-27', 'DN', 'ISSUED', 100)$q$,
    NULL, NULL);

COMMIT;

SELECT u261_assert('d', 'handover nets + members committed: trg_dn_sums and v048 T2 passed at COMMIT',
    (SELECT count(*) FROM delivery_net WHERE do_id BETWEEN 601 AND 606) = 6
        AND (SELECT count(*) FROM delivery_net_trade m JOIN delivery_net n ON n.id = m.net_id WHERE n.do_id BETWEEN 601 AND 606) = 12
        AND (SELECT status FROM invoice WHERE invoice_no = 'INV-5') = 'SUPERSEDED'
        AND (SELECT status FROM invoice WHERE invoice_no = 'INV-6') = 'CURRENT',
    (SELECT string_agg(do_id || ' ' || status, ', ' ORDER BY do_id) FROM delivery_net WHERE do_id BETWEEN 601 AND 606));
