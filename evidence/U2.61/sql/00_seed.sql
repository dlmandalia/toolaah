-- U2.61 SQL evidence seed (spec Req 9). Run: bash evidence/U2.61/sql/run.sh, which runs this file as the
-- superuser after the migrations below 0215 and before 0215 onward. No stand-ins: every table here is
-- created by a migration on main.
--
-- Rows that exist before 0215 runs: invoices in RECEIVED, CURRENT and a SUPERSEDED chain (versions and
-- created_at recorded in u261_inv_before for check b), one trade-keyed carry_settle ask (check d), and the
-- 0209 trade_delivery_v column list (check h).

INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ('LKS Bullion', '27AAAAA0000A1Z5', '26-27');
INSERT INTO legal_entity (name, gstin) VALUES ('Client Co', '27BBBBB0000B1Z5'), ('Other Co', '27CCCCC0000C1Z5');
INSERT INTO party (code, display_name, legal_entity_id) VALUES ('CLIENT', 'Client', 1), ('OTHER', 'Other', 2);

-- INV-1 stays RECEIVED. INV-2 is confirmed CURRENT. INV-3 is confirmed, then superseded by INV-4 (T1, T2).
INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, do_id, created_at) VALUES
    (1, 'INV-1', '26-27', 'RECEIVED', false, 1, 9001, timestamptz '2026-11-01 10:00:00+05:30'),
    (1, 'INV-2', '26-27', 'RECEIVED', false, 1, 9002, timestamptz '2026-11-02 10:00:00+05:30'),
    (1, 'INV-3', '26-27', 'RECEIVED', false, 1, 9003, timestamptz '2026-11-03 10:00:00+05:30');
UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, version = version + 1
WHERE invoice_no IN ('INV-2', 'INV-3');

BEGIN;
INSERT INTO invoice (issuer_id, invoice_no, fy, status, is_current, party_id, do_id, supersedes_id, created_at)
VALUES (1, 'INV-4', '26-27', 'RECEIVED', false, 1, 9003, (SELECT id FROM invoice WHERE invoice_no = 'INV-3'),
    timestamptz '2026-11-04 10:00:00+05:30');
UPDATE invoice SET status = 'SUPERSEDED', is_current = false,
    superseded_by_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-4'), version = version + 1
WHERE invoice_no = 'INV-3';
UPDATE invoice SET status = 'CURRENT', is_current = true,
    chain_root_id = (SELECT id FROM invoice WHERE invoice_no = 'INV-3'), version = version + 1
WHERE invoice_no = 'INV-4';
COMMIT;

CREATE TABLE u261_inv_before AS SELECT id, invoice_no, status, version, created_at FROM invoice;

-- One trade-keyed carry_settle ask written before 0215 (the v053 shape, 0210).
INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile, price_state,
    serial, ref, source, trade_day)
VALUES ('sell', 'normal', 'FIXED_MCX', 1, (SELECT id FROM commodity WHERE code = 'silver'), 300000, '{}', 'OPEN_PRICED',
    1, 'SEED-1', 'ui', DATE '2026-12-01');
INSERT INTO ask (q_no, kind, chat_jid, payload, state)
VALUES ('Q-001', 'carry_settle', 'jid', jsonb_build_object('trade_id', (SELECT id FROM trade WHERE ref = 'SEED-1'),
    'short_qty_e4', 2000), 'OPEN');

-- The 0209 view's columns, for check h.
CREATE TABLE u261_view_cols_0209 AS
SELECT ordinal_position, column_name::text, data_type::text
FROM information_schema.columns WHERE table_name = 'trade_delivery_v';
GRANT SELECT ON u261_view_cols_0209 TO toolaah_app;

SELECT invoice_no, status, version, created_at FROM u261_inv_before ORDER BY id;
\echo seed: INV-1 RECEIVED, INV-2 CURRENT, INV-3 SUPERSEDED by INV-4 CURRENT; carry_settle ask Q-001 on SEED-1
