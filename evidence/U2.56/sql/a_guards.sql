-- U2.56 check a: raw-SQL guards as toolaah_app (spec Req 17a; 0210, 0212, 0014; txn.md §3, §4 q2, §6).
-- Run: bash evidence/U2.56/sql/run.sh (runs this file with
-- docker exec <db container> psql -U postgres -d toolaah_u256_check -v ON_ERROR_STOP=1 -f a_guards.sql).
--
-- Everything runs under SET ROLE toolaah_app inside one transaction that is rolled back, so the rows
-- accepted here never reach checks c-e. Each case runs in its own subtransaction and prints PASS with
-- the SQLSTATE it got; a wrong outcome raises FAIL and stops the run.

BEGIN;
SET ROLE toolaah_app;
SELECT current_user AS running_as \gset
\echo a: running as :running_as

DO $$
DECLARE
    c record;
    got text;
    msg text;
BEGIN
    PERFORM u256_trade('G-1', 9001, 100000);
    PERFORM u256_trade('G-2', 9002, 100000);
    INSERT INTO invoice_line (id, trade_id, rate_paise, invoice_id)
        VALUES (1, (SELECT id FROM trade WHERE ref = 'G-1'), 9100000, 7);
    FOR c IN SELECT * FROM (VALUES
        ('first OPEN carry_settle ask for G-1',
            $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-901', 'carry_settle', 'jid', jsonb_build_object('trade_id', (SELECT id FROM trade WHERE ref = 'G-1'), 'short_qty_e4', 2000), 'OPEN')$q$,
            NULL),
        ('second OPEN carry_settle ask for G-1',
            $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-902', 'carry_settle', 'jid', jsonb_build_object('trade_id', (SELECT id FROM trade WHERE ref = 'G-1'), 'short_qty_e4', 2000), 'OPEN')$q$,
            '23505'),
        ('first ask ANSWERED',
            $q$UPDATE ask SET state = 'ANSWERED', answer = '{"pick":"carry"}', version = version + 1 WHERE q_no = 'Q-901'$q$,
            NULL),
        ('ANSWERED ask plus a new OPEN ask for G-1',
            $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-903', 'carry_settle', 'jid', jsonb_build_object('trade_id', (SELECT id FROM trade WHERE ref = 'G-1'), 'short_qty_e4', 2000), 'OPEN')$q$,
            NULL),
        ('bogus ask kind',
            $q$INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-904', 'carry_or_whatever', 'jid', '{}', 'OPEN')$q$,
            '23514'),
        ('event: unknown kind',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900001, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_SOMETHING"}', 1)$q$,
            'P0001'),
        ('event: missing kind',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900002, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"rate_paise":100}', 1)$q$,
            'P0001'),
        ('event: null after',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900003, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, NULL, 1)$q$,
            'P0001'),
        ('event: object_type not trade',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900004, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'note', '1', '{"kind":"SHORT_CARRY_FWD","short_qty_e4":2000}', 1)$q$,
            'P0001'),
        ('event: SHORT_PRICE_DIFF without a rate',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900005, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_PRICE_DIFF","short_qty_e4":2000,"sign_rule":"deliverer_pays"}', 1)$q$,
            'P0001'),
        ('event: SHORT_PRICE_DIFF with rate 0',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900006, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_PRICE_DIFF","rate_paise":0}', 1)$q$,
            'P0001'),
        ('event: SHORT_PRICE_DIFF with a fractional rate',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900007, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_PRICE_DIFF","rate_paise":90.5}', 1)$q$,
            'P0001'),
        ('event: SHORT_PRICE_DIFF with an invoice key',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900008, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_PRICE_DIFF","rate_paise":9050000,"invoice_id":7}', 1)$q$,
            'P0001'),
        ('event: SHORT_CARRY_FWD with a rate',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900009, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_CARRY_FWD","short_qty_e4":2000,"rate_paise":9050000}', 1)$q$,
            'P0001'),
        ('event: SHORT_CARRY_FWD with an invoice key',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900010, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_CARRY_FWD","invoice_line_id":1}', 1)$q$,
            'P0001'),
        ('event: EXTRA_BILLED with a mismatched rate',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900011, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"EXTRA_BILLED","rate_paise":9000000,"invoice_id":7,"invoice_line_id":1}', 1)$q$,
            'P0001'),
        ('event: EXTRA_BILLED with a mismatched line',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900012, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"EXTRA_BILLED","rate_paise":9100000,"invoice_id":7,"invoice_line_id":2}', 1)$q$,
            'P0001'),
        ('event: EXTRA_BILLED with a mismatched trade',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900013, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-2')::text, '{"kind":"EXTRA_BILLED","rate_paise":9100000,"invoice_id":7,"invoice_line_id":1}', 1)$q$,
            'P0001'),
        ('event: EXTRA_BILLED without invoice_id',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900014, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"EXTRA_BILLED","rate_paise":9100000,"invoice_line_id":1}', 1)$q$,
            'P0001'),
        ('event: valid EXTRA_BILLED accepted',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900015, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"EXTRA_BILLED","rate_paise":9100000,"invoice_id":7,"invoice_line_id":1}', 1)$q$,
            NULL),
        ('event: valid SHORT_PRICE_DIFF accepted',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900016, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-1')::text, '{"kind":"SHORT_PRICE_DIFF","rate_paise":9050000,"short_qty_e4":2000,"sign_rule":"deliverer_pays"}', 2)$q$,
            NULL),
        ('event: valid SHORT_CARRY_FWD accepted',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900017, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'extra_short_settlement', 'trade', (SELECT id FROM trade WHERE ref = 'G-2')::text, '{"kind":"SHORT_CARRY_FWD","short_qty_e4":2000}', 1)$q$,
            NULL),
        ('event: non-FR-162 action unaffected (after.kind is not checked)',
            $q$INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version) VALUES (900018, decode(repeat('00', 32), 'hex'), decode(repeat('00', 32), 'hex'), now(), 'ui', 'ui', 'trade.patch', 'note', 'x', '{"kind":"BOGUS","rate_paise":-1}', 1)$q$,
            NULL),
        ('ALTER TABLE trade DISABLE TRIGGER trg_trade_closed_short_immut',
            $q$ALTER TABLE trade DISABLE TRIGGER trg_trade_closed_short_immut$q$,
            '42501'),
        ('UPDATE event',
            $q$UPDATE event SET actor = 'x' WHERE seq = 900015$q$,
            '42501'),
        ('DELETE event',
            $q$DELETE FROM event WHERE seq = 900015$q$,
            '42501')
    ) AS v(label, stmt, want)
    LOOP
        got := NULL;
        BEGIN
            EXECUTE c.stmt;
        EXCEPTION WHEN OTHERS THEN
            got := SQLSTATE;
            msg := SQLERRM;
        END;
        IF got IS NOT DISTINCT FROM c.want THEN
            IF got IS NULL THEN
                RAISE NOTICE 'PASS a: % -> accepted', c.label;
            ELSE
                RAISE NOTICE 'PASS a: % -> SQLSTATE % (%)', c.label, got, msg;
            END IF;
        ELSE
            RAISE EXCEPTION 'FAIL a: % -> got SQLSTATE % (%), want %', c.label, coalesce(got, 'none'), msg, coalesce(c.want, 'accepted');
        END IF;
    END LOOP;
END
$$;

RESET ROLE;
ROLLBACK;
\echo a: rolled back, nothing kept
