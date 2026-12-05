-- U2.56 R-1 data fix: revert closed-short stamps written without an FR-159 settle (04-lld/10-delta-v053-txn.md
-- v0.5 §8; Indrajit G4 R2 R-1, R-2; FR-56, FR-158, FR-159, FR-162; ADR-017, ADR-020 §6).
--
-- n = trades with closed_short_at set and no SHORT_PRICE_DIFF settlement event. Such a stamp came from
-- the old auto-stamp path (CR-034 moved the stamp into the FR-159 settle). Each one is reverted to
-- "awaiting decision": stamp cleared, one OPEN carry_settle ask, its M22 post, one
-- auto_closed_short_reverted event.
--
-- n = 0 (verified on main): the n = 0 assertion holds and nothing is written.
-- n > 0: steps (a) to (g) in this order, one transaction, F8 trade -> series -> ask -> outbox -> head:
--   (a) App writers must be stopped before this file runs. Turning the trade immutability trigger off
--       takes SHARE ROW EXCLUSIVE on trade until COMMIT.
--   (b) trg_trade_closed_short_immut off (the applying role owns trade; toolaah_app cannot do this).
--   (c) lock the n trades, ascending id.
--   (d) clear the stamp and qty, version + 1.
--   (e) ASK series upsert + lock, one OPEN carry_settle ask per trade with consecutive q_no.
--   (f) ledger_head lock (RT1), then one statement (RT2): the events, the head and the M22 outbox rows.
--   (g) trigger back on, then COMMIT.
-- Missing settings fr60_delivery_jid or default_issuer raise before any write. Any error rolls the whole
-- transaction back, the trigger change included (transactional DDL). No GUC bypass is used, and no
-- FR-162 event is written, so the 0212 trigger never fires here. A rerun finds n = 0.
--
-- Event hash: sha256(prev_hash || canonical payload v1), byte for byte as
-- crates/toolaah-ledger/src/append/payload.rs; at in unix microseconds; before and after hashed as the
-- stored jsonb::text. The helper is a pg_temp function, so no permanent schema object is added.

BEGIN;

CREATE OR REPLACE FUNCTION pg_temp.toolaah_event_hash_v1(
    prev_hash bytea,
    seq bigint,
    at_micros bigint,
    actor text,
    source text,
    action text,
    object_type text,
    object_id text,
    before_text text,
    after_text text,
    version int,
    msg_id text
) RETURNS bytea
LANGUAGE sql IMMUTABLE AS $f$
    SELECT sha256(
        prev_hash
        || convert_to('toolaah.event.v1', 'UTF8')
        || int8send(seq)
        || '\x00'::bytea
        || int8send(at_micros)
        || int8send(octet_length(convert_to(actor, 'UTF8'))::bigint) || convert_to(actor, 'UTF8')
        || int8send(octet_length(convert_to(source, 'UTF8'))::bigint) || convert_to(source, 'UTF8')
        || int8send(octet_length(convert_to(action, 'UTF8'))::bigint) || convert_to(action, 'UTF8')
        || int8send(octet_length(convert_to(object_type, 'UTF8'))::bigint) || convert_to(object_type, 'UTF8')
        || int8send(octet_length(convert_to(object_id, 'UTF8'))::bigint) || convert_to(object_id, 'UTF8')
        || CASE WHEN before_text IS NULL THEN '\x00'::bytea
            ELSE '\x01'::bytea || int8send(octet_length(convert_to(before_text, 'UTF8'))::bigint)
                || convert_to(before_text, 'UTF8') END
        || CASE WHEN after_text IS NULL THEN '\x00'::bytea
            ELSE '\x01'::bytea || int8send(octet_length(convert_to(after_text, 'UTF8'))::bigint)
                || convert_to(after_text, 'UTF8') END
        || int4send(version)
        || CASE WHEN msg_id IS NULL THEN '\x00'::bytea
            ELSE '\x01'::bytea || int8send(octet_length(convert_to(msg_id, 'UTF8'))::bigint)
                || convert_to(msg_id, 'UTF8') END
        -- parse, unit_snapshot and asset_sha256 are absent.
        || '\x00'::bytea
        || '\x00'::bytea
        || '\x00'::bytea
    )
$f$;

DO $$
DECLARE
    n bigint;
    v_jid text;
    v_issuer bigint;
    v_fy text := to_char((now() AT TIME ZONE 'Asia/Kolkata') - interval '3 months', 'YY') || '-'
        || to_char((now() AT TIME ZONE 'Asia/Kolkata') + interval '9 months', 'YY');
    v_ids bigint[];
    v_old_at timestamptz[];
    v_old_qty bigint[];
    v_ask_trades bigint[];
    v_ask_qty bigint[];
    v_first_no int;
    v_ask_ids bigint[];
    v_at timestamptz := clock_timestamp();
    v_at_us bigint;
    v_events bigint;
    v_posts bigint;
    v_left bigint;
BEGIN
    SELECT count(*) INTO n
    FROM trade t
    WHERE t.closed_short_at IS NOT NULL
        AND NOT EXISTS (
            SELECT 1 FROM event e
            WHERE e.object_type = 'trade'
                AND e.action = 'extra_short_settlement'
                AND e.object_id = t.id::text
                AND e.after->>'kind' = 'SHORT_PRICE_DIFF'
        );
    IF n = 0 THEN
        ASSERT n = 0;
        RETURN;
    END IF;

    SELECT value #>> '{}' INTO v_jid FROM setting WHERE key = 'fr60_delivery_jid' ORDER BY ver DESC LIMIT 1;
    SELECT (value #>> '{}')::bigint INTO v_issuer FROM setting WHERE key = 'default_issuer' ORDER BY ver DESC LIMIT 1;
    IF v_jid IS NULL OR btrim(v_jid) = '' OR v_issuer IS NULL THEN
        RAISE EXCEPTION 'toolaah:0213_config: settings fr60_delivery_jid and default_issuer are required to revert % trade(s)', n
            USING ERRCODE = 'P0001';
    END IF;
    v_at_us := (extract(epoch FROM v_at) * 1000000)::bigint;

    -- (b)
    ALTER TABLE trade DISABLE TRIGGER trg_trade_closed_short_immut;

    -- (c)
    SELECT array_agg(s.id ORDER BY s.id), array_agg(s.closed_short_at ORDER BY s.id), array_agg(s.short_closed_qty ORDER BY s.id)
    INTO v_ids, v_old_at, v_old_qty
    FROM (
        SELECT id, closed_short_at, short_closed_qty FROM trade t
        WHERE t.closed_short_at IS NOT NULL
            AND NOT EXISTS (
                SELECT 1 FROM event e
                WHERE e.object_type = 'trade'
                    AND e.action = 'extra_short_settlement'
                    AND e.object_id = t.id::text
                    AND e.after->>'kind' = 'SHORT_PRICE_DIFF'
            )
        ORDER BY id FOR UPDATE
    ) s;

    -- (d)
    UPDATE trade SET closed_short_at=NULL, short_closed_qty=0, version=version+1 WHERE id IN (SELECT unnest(v_ids));

    -- (e) ASK series upsert + lock (ADR-020 §1), then one OPEN ask per reverted trade that has none.
    INSERT INTO series (issuer_id, kind, fy, next_no) VALUES (v_issuer, 'ASK', v_fy, 1)
        ON CONFLICT (issuer_id, kind, fy) DO NOTHING;
    SELECT next_no INTO v_first_no FROM series WHERE issuer_id = v_issuer AND kind = 'ASK' AND fy = v_fy FOR UPDATE;
    SELECT array_agg(r.id ORDER BY r.id), array_agg(r.qty ORDER BY r.id)
    INTO v_ask_trades, v_ask_qty
    FROM unnest(v_ids, v_old_qty) AS r(id, qty)
    WHERE NOT EXISTS (
        SELECT 1 FROM ask k WHERE k.kind = 'carry_settle' AND k.state = 'OPEN' AND k.payload->>'trade_id' = r.id::text
    );
    WITH ins AS (
        INSERT INTO ask (q_no, kind, chat_jid, payload, state)
        SELECT 'Q-' || lpad((v_first_no + a.ord - 1)::text, greatest(3, length((v_first_no + a.ord - 1)::text)), '0'),
            'carry_settle', v_jid, jsonb_build_object('trade_id', a.id, 'short_qty_e4', a.qty), 'OPEN'
        FROM unnest(v_ask_trades, v_ask_qty) WITH ORDINALITY AS a(id, qty, ord)
        ORDER BY a.ord
        ON CONFLICT ((payload->>'trade_id')) WHERE kind = 'carry_settle' AND state = 'OPEN' DO NOTHING
        RETURNING id
    )
    SELECT array_agg(id ORDER BY id) INTO v_ask_ids FROM ins;
    -- Numbers handed out are never reused, even if an insert was skipped.
    UPDATE series SET next_no = next_no + coalesce(cardinality(v_ask_trades), 0), version = version + 1, updated_at = now()
    WHERE issuer_id = v_issuer AND kind = 'ASK' AND fy = v_fy;

    -- (f) RT1: the head lock.
    PERFORM last_seq, last_hash FROM ledger_head WHERE id = 1 FOR UPDATE;
    -- RT2: one statement appends every event in ascending trade id, moves the head to the last one and
    -- inserts the M22 post of each new ask (text as toolaah_notify::carry_settle_ask::carry_settle_ask_text).
    WITH RECURSIVE
    src AS (
        SELECT r.ord, r.id::text AS object_id, t.version,
            jsonb_build_object('closed_short_at', r.old_at, 'short_closed_qty', r.old_qty) AS before,
            jsonb_build_object('closed_short_at', NULL, 'short_closed_qty', 0) AS after
        FROM unnest(v_ids, v_old_at, v_old_qty) WITH ORDINALITY AS r(id, old_at, old_qty, ord)
        JOIN trade t ON t.id = r.id
    ),
    chain AS (
        SELECT s.ord, h.last_seq + 1 AS seq, h.last_hash AS prev_hash,
            pg_temp.toolaah_event_hash_v1(h.last_hash, h.last_seq + 1, v_at_us, 'system', 'system',
                'auto_closed_short_reverted', 'trade', s.object_id, s.before::text, s.after::text, s.version, NULL) AS hash
        FROM ledger_head h JOIN src s ON s.ord = 1
        WHERE h.id = 1
        UNION ALL
        SELECT s.ord, c.seq + 1, c.hash,
            pg_temp.toolaah_event_hash_v1(c.hash, c.seq + 1, v_at_us, 'system', 'system',
                'auto_closed_short_reverted', 'trade', s.object_id, s.before::text, s.after::text, s.version, NULL)
        FROM chain c JOIN src s ON s.ord = c.ord + 1
    ),
    ev AS (
        INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, before, after, version)
        SELECT c.seq, c.prev_hash, c.hash, v_at, 'system', 'system', 'auto_closed_short_reverted', 'trade',
            s.object_id, s.before, s.after, s.version
        FROM chain c JOIN src s ON s.ord = c.ord
        RETURNING seq
    ),
    head AS (
        UPDATE ledger_head h SET last_seq = c.seq, last_hash = c.hash
        FROM (SELECT seq, hash FROM chain ORDER BY seq DESC LIMIT 1) c
        WHERE h.id = 1
        RETURNING h.id
    ),
    posts AS (
        INSERT INTO outbox (kind, payload)
        SELECT 'wa_reply', jsonb_build_object('chat_jid', k.chat_jid, 'reply_to', NULL, 'text',
            k.q_no || ' Short on ' || btrim(t.ref) || ': ' || trim_scale((k.payload->>'short_qty_e4')::bigint / 10000.0)::text
            || ' ' || btrim(cm.base_unit) || '. Reply "' || k.q_no || ' carry" or "' || k.q_no || ' settle".')
        FROM ask k
        JOIN trade t ON t.id = (k.payload->>'trade_id')::bigint
        JOIN commodity cm ON cm.id = t.commodity_id
        WHERE k.id = ANY (v_ask_ids)
        ORDER BY k.id
        RETURNING id
    )
    SELECT (SELECT count(*) FROM ev), (SELECT count(*) FROM posts)
    INTO v_events, v_posts;
    ASSERT v_events = n, format('0213 appended %s events for %s trades', v_events, n);
    ASSERT v_posts = coalesce(cardinality(v_ask_ids), 0), format('0213 posted %s of %s asks', v_posts, cardinality(v_ask_ids));

    -- (g)
    ALTER TABLE trade ENABLE TRIGGER trg_trade_closed_short_immut;

    SELECT count(*) INTO v_left FROM trade t
    WHERE t.closed_short_at IS NOT NULL
        AND NOT EXISTS (
            SELECT 1 FROM event e
            WHERE e.object_type = 'trade'
                AND e.action = 'extra_short_settlement'
                AND e.object_id = t.id::text
                AND e.after->>'kind' = 'SHORT_PRICE_DIFF'
        );
    ASSERT v_left = 0, format('0213 left %s auto-stamped trades', v_left);
END
$$;

COMMIT;
