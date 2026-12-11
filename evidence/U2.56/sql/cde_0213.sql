-- U2.56 checks c, d, e and the missing-config case: 0213 n = 0, seeded n > 0, rerun, hash-chain verify
-- (spec Req 17c-e, Req 3; txn.md §8; R-1). Run: bash evidence/U2.56/sql/run.sh (runs this file with
-- docker exec <db container> psql -U postgres -d toolaah_u256_check -v ON_ERROR_STOP=1 -f cde_0213.sql).
--
-- One session as the applying (owner) role, because 0213 is a migration and its pg_temp hash helper
-- lives for the session. The first \i of 0213 is n = 0 (and defines the helper used to chain the
-- seeded settle event).

\set m0213 /tmp/u256-evidence/sql/0213_revert_auto_closed_short.sql

CREATE TEMP TABLE counts (label text PRIMARY KEY, trade bigint, ask bigint, event bigint, outbox bigint, head_seq bigint, head_hash bytea, stamped bigint, trade_versions bigint);
CREATE FUNCTION pg_temp.snap(p_label text) RETURNS void LANGUAGE sql AS $$
    INSERT INTO counts SELECT p_label, (SELECT count(*) FROM trade), (SELECT count(*) FROM ask), (SELECT count(*) FROM event),
        (SELECT count(*) FROM outbox), (SELECT last_seq FROM ledger_head), (SELECT last_hash FROM ledger_head),
        (SELECT count(*) FROM trade WHERE closed_short_at IS NOT NULL), (SELECT sum(version) FROM trade)
$$;

-- ---- c. n = 0 -------------------------------------------------------------------------------------
\i :m0213

-- A properly settled trade S-1: stamped, with a chained SHORT_PRICE_DIFF event (0212 accepts it), plus
-- an unrelated OPEN ask and outbox row, so the counts are not all zero.
DO $$
DECLARE
    t bigint := u256_trade('S-1', 9201, 100000);
    h record;
    v_at timestamptz := clock_timestamp();
    v_after jsonb := '{"kind":"SHORT_PRICE_DIFF","rate_paise":9050000,"short_qty_e4":2000,"sign_rule":"deliverer_pays"}';
    v_hash bytea;
BEGIN
    UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = 2000, version = version + 1 WHERE id = t;
    SELECT last_seq, last_hash INTO h FROM ledger_head WHERE id = 1 FOR UPDATE;
    v_hash := pg_temp.toolaah_event_hash_v1(h.last_hash, h.last_seq + 1, (extract(epoch FROM v_at) * 1000000)::bigint,
        'ui', 'ui', 'extra_short_settlement', 'trade', t::text, NULL, v_after::text, 2, NULL);
    INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version)
        VALUES (h.last_seq + 1, h.last_hash, v_hash, v_at, 'ui', 'ui', 'extra_short_settlement', 'trade', t::text, v_after, 2);
    UPDATE ledger_head SET last_seq = h.last_seq + 1, last_hash = v_hash WHERE id = 1;
    INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ('Q-700', 'alias', 'jid', '{}', 'OPEN');
    INSERT INTO outbox (kind, payload) VALUES ('wa_reply', '{"chat_jid":"jid","reply_to":null,"text":"hi"}');
END
$$;

SELECT pg_temp.snap('c_before') \gset
\i :m0213
SELECT pg_temp.snap('c_after') \gset

DO $$
DECLARE
    b counts;
    a counts;
BEGIN
    SELECT * INTO b FROM counts WHERE label = 'c_before';
    SELECT * INTO a FROM counts WHERE label = 'c_after';
    IF (b.trade, b.ask, b.event, b.outbox, b.head_seq, b.head_hash, b.stamped, b.trade_versions)
        IS DISTINCT FROM (a.trade, a.ask, a.event, a.outbox, a.head_seq, a.head_hash, a.stamped, a.trade_versions) THEN
        RAISE EXCEPTION 'FAIL c: 0213 with n = 0 changed something: before % after %', b, a;
    END IF;
    RAISE NOTICE 'PASS c: 0213 n=0 unchanged counts: trade % ask % event % outbox % ledger_head.last_seq % (stamped trades %, one of them settled)',
        a.trade, a.ask, a.event, a.outbox, a.head_seq, a.stamped;
END
$$;

-- ---- d. n > 0 -------------------------------------------------------------------------------------
-- Two auto-stamped trades (no SHORT_PRICE_DIFF event): A-1 short 0.2 kg, A-2 short 1.25 kg.
DO $$
DECLARE
    a1 bigint := u256_trade('A-1', 9301, 100000);
    a2 bigint := u256_trade('A-2', 9302, 100000);
BEGIN
    UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = 2000, version = version + 1 WHERE id = a1;
    UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = 12500, version = version + 1 WHERE id = a2;
END
$$;
CREATE TEMP TABLE pre AS SELECT id, ref, version, closed_short_at, short_closed_qty FROM trade;
SELECT pg_temp.snap('d_before') \gset
\i :m0213
SELECT pg_temp.snap('d_after') \gset

DO $$
DECLARE
    b counts;
    a counts;
    r record;
    n_unstamped int;
BEGIN
    SELECT * INTO b FROM counts WHERE label = 'd_before';
    SELECT * INTO a FROM counts WHERE label = 'd_after';

    SELECT count(*) INTO n_unstamped
    FROM trade t JOIN pre p ON p.id = t.id
    WHERE p.ref IN ('A-1', 'A-2') AND t.closed_short_at IS NULL AND t.short_closed_qty = 0 AND t.version = p.version + 1;
    IF n_unstamped <> 2 THEN
        RAISE EXCEPTION 'FAIL d: % of A-1, A-2 unstamped with version + 1', n_unstamped;
    END IF;
    IF EXISTS (SELECT 1 FROM trade t JOIN pre p ON p.id = t.id
               WHERE p.ref NOT IN ('A-1', 'A-2')
                 AND (t.version, t.closed_short_at, t.short_closed_qty) IS DISTINCT FROM (p.version, p.closed_short_at, p.short_closed_qty)) THEN
        RAISE EXCEPTION 'FAIL d: a trade other than A-1, A-2 changed (S-1 must keep its settle stamp)';
    END IF;
    RAISE NOTICE 'PASS d: exactly A-1 and A-2 unstamped (closed_short_at NULL, short_closed_qty 0) with version +1; S-1 keeps its stamp';

    IF a.ask - b.ask <> 2 OR (SELECT count(*) FROM ask k JOIN trade t ON k.payload->>'trade_id' = t.id::text
                              WHERE k.kind = 'carry_settle' AND k.state = 'OPEN' AND t.ref IN ('A-1', 'A-2')) <> 2 THEN
        RAISE EXCEPTION 'FAIL d: expected 2 new OPEN carry_settle asks, got % new asks', a.ask - b.ask;
    END IF;
    IF a.outbox - b.outbox <> 2 THEN
        RAISE EXCEPTION 'FAIL d: expected 2 outbox rows, got %', a.outbox - b.outbox;
    END IF;
    RAISE NOTICE 'PASS d: 2 OPEN carry_settle asks and 2 wa_reply outbox rows';

    IF (SELECT array_agg(q_no ORDER BY id) FROM ask WHERE kind = 'carry_settle') <> ARRAY['Q-001', 'Q-002'] THEN
        RAISE EXCEPTION 'FAIL d: q_no not consecutive from the ASK series: %', (SELECT array_agg(q_no ORDER BY id) FROM ask WHERE kind = 'carry_settle');
    END IF;
    IF (SELECT next_no FROM series WHERE kind = 'ASK') <> 3 THEN
        RAISE EXCEPTION 'FAIL d: ASK series next_no is not 3';
    END IF;
    RAISE NOTICE 'PASS d: consecutive q_no Q-001, Q-002 from the locked ASK series (next_no now 3)';

    IF a.event - b.event <> 2
        OR (SELECT array_agg(seq ORDER BY seq) FROM event WHERE action = 'auto_closed_short_reverted') <> ARRAY[b.head_seq + 1, b.head_seq + 2] THEN
        RAISE EXCEPTION 'FAIL d: expected 2 auto_closed_short_reverted events at seq %, %', b.head_seq + 1, b.head_seq + 2;
    END IF;
    FOR r IN SELECT e.*, t.ref FROM event e JOIN trade t ON t.id::text = e.object_id
             WHERE e.action = 'auto_closed_short_reverted' ORDER BY e.seq LOOP
        IF r.source <> 'system' OR r.actor <> 'system' OR r.object_type <> 'trade'
            OR r.after <> '{"closed_short_at": null, "short_closed_qty": 0}'::jsonb
            OR (r.before->>'short_closed_qty')::bigint NOT IN (2000, 12500)
            OR r.before->>'closed_short_at' IS NULL
            OR r.version <> (SELECT version FROM trade WHERE id = r.object_id::bigint) THEN
            RAISE EXCEPTION 'FAIL d: event % has the wrong fields: %', r.seq, row_to_json(r);
        END IF;
        RAISE NOTICE 'PASS d: event seq % % object_id % version % before % after %', r.seq, r.action, r.ref, r.version, r.before, r.after;
    END LOOP;
    RAISE NOTICE 'PASS d: 2 auto_closed_short_reverted events with consecutive seq % and %', b.head_seq + 1, b.head_seq + 2;

    IF (SELECT (last_seq, last_hash) FROM ledger_head) IS DISTINCT FROM (SELECT (seq, hash) FROM event ORDER BY seq DESC LIMIT 1) THEN
        RAISE EXCEPTION 'FAIL d: ledger_head is not the last event';
    END IF;
    RAISE NOTICE 'PASS d: ledger_head equals the last event (seq %)', (SELECT last_seq FROM ledger_head);

    IF (SELECT tgenabled FROM pg_trigger WHERE tgname = 'trg_trade_closed_short_immut') <> 'O' THEN
        RAISE EXCEPTION 'FAIL d: trg_trade_closed_short_immut is not enabled again';
    END IF;
    RAISE NOTICE 'PASS d: pg_trigger.tgenabled = ''O'' for trg_trade_closed_short_immut after the run';
END
$$;

SELECT pg_temp.snap('rerun_before') \gset
\i :m0213
SELECT pg_temp.snap('rerun_after') \gset
DO $$
DECLARE
    b counts;
    a counts;
BEGIN
    SELECT * INTO b FROM counts WHERE label = 'rerun_before';
    SELECT * INTO a FROM counts WHERE label = 'rerun_after';
    IF (b.trade, b.ask, b.event, b.outbox, b.head_seq, b.head_hash, b.stamped, b.trade_versions)
        IS DISTINCT FROM (a.trade, a.ask, a.event, a.outbox, a.head_seq, a.head_hash, a.stamped, a.trade_versions) THEN
        RAISE EXCEPTION 'FAIL d: the rerun wrote something: before % after %', b, a;
    END IF;
    RAISE NOTICE 'PASS d: rerun asserts n=0 with no writes (trade % ask % event % outbox %)', a.trade, a.ask, a.event, a.outbox;
END
$$;

-- ---- e. hash-chain verify -------------------------------------------------------------------------
DO $$
DECLARE
    golden text := encode(pg_temp.toolaah_event_hash_v1(decode(repeat('00', 32), 'hex'), 1, 1764000000000000,
        'op1', 'ui', 'trade.create', 'trade', '42', NULL, NULL, 1, NULL), 'hex');
    r record;
    prev bytea := decode(repeat('00', 32), 'hex');
    checked int := 0;
BEGIN
    IF golden <> '2eb2cd93049a8be61d4152e9f1fbf70042d17154618aef37508626925ad612ce' THEN
        RAISE EXCEPTION 'FAIL e: the 0213 hash helper gave % for minimal_event()', golden;
    END IF;
    RAISE NOTICE 'PASS e: 0213 hash helper reproduces DIGEST_MINIMAL_GENESIS %', golden;
    FOR r IN SELECT * FROM event ORDER BY seq LOOP
        IF r.prev_hash <> prev THEN
            RAISE EXCEPTION 'FAIL e: event % prev_hash is not the previous hash', r.seq;
        END IF;
        IF r.hash <> pg_temp.toolaah_event_hash_v1(r.prev_hash, r.seq, (extract(epoch FROM r.at) * 1000000)::bigint,
                r.actor, r.source, r.action, r.object_type, r.object_id, r.before::text, r.after::text, r.version, r.msg_id) THEN
            RAISE EXCEPTION 'FAIL e: event % hash does not recompute', r.seq;
        END IF;
        prev := r.hash;
        checked := checked + 1;
    END LOOP;
    IF prev <> (SELECT last_hash FROM ledger_head) THEN
        RAISE EXCEPTION 'FAIL e: the chain does not end at ledger_head';
    END IF;
    RAISE NOTICE 'PASS e: unbroken chain, % events: every prev_hash is the previous hash, every hash recomputes, last = ledger_head', checked;
END
$$;

-- ---- missing config: RAISE with zero writes (Req 3) -----------------------------------------------
DO $$
DECLARE
    a3 bigint := u256_trade('A-3', 9303, 100000);
BEGIN
    UPDATE trade SET closed_short_at = clock_timestamp(), short_closed_qty = 3000, version = version + 1 WHERE id = a3;
    INSERT INTO setting (key, ver, value, set_by) VALUES ('fr60_delivery_jid', 2, 'null', 'evidence');
END
$$;
SELECT pg_temp.snap('config_before') \gset
\set ON_ERROR_STOP off
\i :m0213
\set ON_ERROR_STOP on
SELECT :'LAST_ERROR_MESSAGE' AS config_error \gset
SELECT pg_temp.snap('config_after') \gset
DO $$
DECLARE
    b counts;
    a counts;
BEGIN
    SELECT * INTO b FROM counts WHERE label = 'config_before';
    SELECT * INTO a FROM counts WHERE label = 'config_after';
    IF (b.trade, b.ask, b.event, b.outbox, b.head_seq, b.stamped, b.trade_versions)
        IS DISTINCT FROM (a.trade, a.ask, a.event, a.outbox, a.head_seq, a.stamped, a.trade_versions) THEN
        RAISE EXCEPTION 'FAIL config: 0213 wrote with a missing setting';
    END IF;
    IF (SELECT tgenabled FROM pg_trigger WHERE tgname = 'trg_trade_closed_short_immut') <> 'O' THEN
        RAISE EXCEPTION 'FAIL config: trigger left disabled';
    END IF;
END
$$;
SELECT CASE WHEN :'config_error' LIKE 'toolaah:0213_config:%'
    THEN 'PASS config: missing fr60_delivery_jid raised (' || :'config_error' || '), zero writes, trigger still enabled'
    ELSE 'FAIL config: unexpected error ' || :'config_error' END AS result \gset
\echo :result
SELECT :'result' LIKE 'PASS%' AS ok \gset
\if :ok
\else
    \echo FAIL config
    \quit 3
\endif
