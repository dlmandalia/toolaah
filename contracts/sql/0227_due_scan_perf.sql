-- CR-199 (#945) D-679 G7 M-3: M12 5-year DUE scan p99 <= 50 ms (evidence/CR-199; CR-193 D1; ADR-004).
-- What changes: trade_delivery_v (0216) no longer aggregates every allocation and bar of the history. Its
-- allocation and bar figures come from trade_alloc_sum, a per-trade derived row read by primary key, plus
-- the current transaction's own changes that are not folded yet. The 10 columns keep their names, order,
-- types and values; the trade, delivery_net_trade (resid_e4, now a per-trade max on ix_dnt_trade) and ask
-- terms stay live in the view. New view trade_open_sell_v lists the trades the due scans can match, so
-- DUE_SELL_TRADES, CANDIDATES and NOT_DUE_UNTIL (crates/toolaah-alloc, requirement 8) touch only open
-- dated sells instead of the 60,000-trade history.
-- Design step 3 (derived open-trade state; ruling on #945, feedback 1). Step 1, a LEFT JOIN LATERAL per
-- trade with no stored state, missed the budget (DUE_SELL_TRADES p99 375 ms, CANDIDATES 57 ms). Step 2,
-- the allocation x bar summary alone, missed too (DUE_SELL_TRADES p99 112 ms): pending > 0 and status
-- also depend on live trade terms, so no index could narrow the scan and every trade was still joined.
-- ADR-004: zero columns on trade. trade_alloc_sum is its own derived table with one row per trade:
--   - allocation x bar aggregates: allocated_peti, delivered_peti, delivered_qty, allocated_qty;
--   - copies of the terms the open-sell test needs: qty, short_closed_qty, closed_short (closed_short_at
--     is not null), sell, void, dated (promised_date is not null), resid_e4 (max over delivery_net_trade);
--   - open_sell, a stored generated column: pending > 0 and status OPEN or PART_DELIVERED with the 0216
--     formulas, on a non-void dated sell. A partial index holds only the open_sell rows.
-- trade_delivery_v stays the only reader-facing delivery source; the copied terms only feed open_sell.
-- How it is kept:
--   1. AFTER STATEMENT triggers capture each change into transaction-local settings (set_config(..., true)):
--      allocation insert/update/delete and bar update (weight) add per-trade deltas to
--      toolaah.trade_alloc_delta; trade insert/update (of a copied term) and delivery_net_trade
--      insert/update/delete mark the trade in toolaah.trade_term_touch. No table row is locked or written.
--      The view adds the deltas to the summary, and trade_open_sell_v adds every trade named in either
--      setting, so a transaction reads its own writes before commit; other sessions never see them. A
--      rolled-back savepoint rolls the settings back with its rows.
--   2. DEFERRABLE INITIALLY DEFERRED constraint triggers on the same tables fold both settings into
--      trade_alloc_sum at COMMIT, in ascending trade_id, and clear them. The first firing does the work;
--      the rest find the settings empty. Deltas are added. Copied trade terms are written only by a
--      transaction that changed them, which holds that trade's row lock until after its fold, so the last
--      writer wins. resid_e4 takes the greatest value after inserts (commutative) and the recomputed max
--      after an update or delete (superuser only; the app has insert only, 0214).
--   Bar weight: the app changes bar.weight only on a bar with no live allocation, under bar FOR UPDATE
--   (toolaah-stock), which waits for the FK KEY SHARE of any in-flight allocation insert on that bar.
--   The bar trigger still applies the weight change to every allocation on the bar, in any state.
-- Lock order: trade_alloc_sum comes after allocation and delivery_net (and after every other table a
-- writer touches): it is locked only by the fold, at COMMIT, last, by ascending trade_id; nothing else
-- locks or writes it. The fold reads trade and delivery_net_trade with plain MVCC reads (no row lock).
-- No-cycle argument (kitchen-model-check): a wait-for cycle needs a transaction that holds a
-- trade_alloc_sum row and waits for a lock of another kind. A folding transaction already holds every
-- other lock it will take (booking, commit, path_b, re-allot, release, handover, cut_qty, net, short-close
-- and bar-correct do all their row writes before COMMIT; the only deferred work after the fold is the
-- read-only checks of 0205, 0208 and 0214), its plain reads of trade and delivery_net_trade wait for no
-- lock, and the fold itself waits only for trade_alloc_sum rows (row lock or a concurrent insert of the
-- same key), taken in ascending trade_id by every folder. So every wait on trade_alloc_sum points to a
-- lower-or-equal key held by another folder, and those waits cannot close a cycle. Two commit.rs saves
-- holding trade FOR SHARE on T and U and inserting for them in opposite order lock no summary row before
-- COMMIT, so they never wait on each other (evidence/CR-199 equiv.sh, concurrency check). No trigger
-- takes a row lock on trade, bar, allocation or delivery_net_trade, and the summary has no FK (an FK
-- check at COMMIT would wait on trade).
-- Functions: plpgsql, SECURITY INVOKER (0214 convention). Grants: 0014 set no default privileges, so the
-- table and the new view are granted explicitly. toolaah_app gets SELECT, INSERT, UPDATE on
-- trade_alloc_sum (the fold's upsert runs as the writer) and SELECT on trade_open_sell_v; toolaah_ro gets
-- SELECT on both. DELETE, TRUNCATE, REFERENCES and TRIGGER on trade_alloc_sum are revoked from
-- toolaah_app and public. CREATE OR REPLACE VIEW keeps trade_delivery_v's grants; no other grant changes.
-- Idempotent: a second apply replaces the functions, views and triggers (one copy each), keeps the index
-- and recomputes the summary from trade, allocation, bar and delivery_net_trade (TRUNCATE, then one
-- backfill), never adding it twice.

BEGIN;

CREATE TABLE IF NOT EXISTS trade_alloc_sum (
    trade_id bigint PRIMARY KEY,
    allocated_peti bigint NOT NULL,
    delivered_peti bigint NOT NULL,
    delivered_qty bigint NOT NULL,
    allocated_qty bigint NOT NULL,
    qty bigint NOT NULL,
    short_closed_qty bigint NOT NULL,
    closed_short boolean NOT NULL,
    sell boolean NOT NULL,
    void boolean NOT NULL,
    dated boolean NOT NULL,
    resid_e4 bigint NOT NULL,
    open_sell boolean GENERATED ALWAYS AS (
        sell AND NOT void AND dated AND NOT closed_short
        AND qty - delivered_qty - short_closed_qty - resid_e4 > 0
        AND (delivered_qty = 0 OR qty - delivered_qty > 0)
    ) STORED
);

CREATE INDEX IF NOT EXISTS trade_alloc_sum_open_sell_ix ON trade_alloc_sum (trade_id) WHERE open_sell;

-- Adds per-trade deltas to the transaction's unfolded changes; rows that net to zero are dropped.
CREATE OR REPLACE FUNCTION trade_alloc_delta_add(delta jsonb) RETURNS void
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    merged jsonb;
BEGIN
    SELECT jsonb_object_agg(trade_id::text, jsonb_build_array(ap, dp, dq, aq)) INTO merged
    FROM (
        SELECT u.trade_id, sum(u.ap)::bigint ap, sum(u.dp)::bigint dp, sum(u.dq)::bigint dq, sum(u.aq)::bigint aq
        FROM (
            SELECT e.key::bigint trade_id, (e.value->>0)::bigint ap, (e.value->>1)::bigint dp,
                (e.value->>2)::bigint dq, (e.value->>3)::bigint aq
            FROM jsonb_each(coalesce(nullif(current_setting('toolaah.trade_alloc_delta', true), ''), '{}')::jsonb) e
            UNION ALL
            SELECT e.key::bigint, (e.value->>0)::bigint, (e.value->>1)::bigint, (e.value->>2)::bigint,
                (e.value->>3)::bigint
            FROM jsonb_each(delta) e
        ) u
        GROUP BY u.trade_id
        HAVING sum(u.ap) <> 0 OR sum(u.dp) <> 0 OR sum(u.dq) <> 0 OR sum(u.aq) <> 0
    ) g;
    PERFORM set_config('toolaah.trade_alloc_delta', coalesce(merged, '{}'::jsonb)::text, true);
END
$$;

-- Marks trades in the transaction's touched set: bit 1 a copied trade term, bit 2 a delivery_net_trade
-- insert, bit 4 a delivery_net_trade update or delete. Bits of the same trade are OR-ed.
CREATE OR REPLACE FUNCTION trade_alloc_touch_add(touch jsonb) RETURNS void
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    merged jsonb;
BEGIN
    SELECT jsonb_object_agg(u.key, u.bits) INTO merged
    FROM (
        SELECT e.key, bit_or(e.value::int) bits
        FROM (
            SELECT * FROM jsonb_each_text(coalesce(nullif(current_setting('toolaah.trade_term_touch', true), ''), '{}')::jsonb)
            UNION ALL
            SELECT * FROM jsonb_each_text(touch)
        ) e
        GROUP BY e.key
    ) u;
    PERFORM set_config('toolaah.trade_term_touch', coalesce(merged, '{}'::jsonb)::text, true);
END
$$;

-- Allocation rows -> deltas. A row counts in allocated_* unless REVERSED and in delivered_* when RELEASED
-- or RECEIVED, with its bar's current weight (0216 semantics). An update removes the old row and adds the
-- new one; a delete removes the old row.
CREATE OR REPLACE FUNCTION trade_alloc_rows_delta(r jsonb) RETURNS jsonb
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    delta jsonb;
BEGIN
    SELECT jsonb_object_agg(c.trade_id::text, jsonb_build_array(c.ap, c.dp, c.dq, c.aq)) INTO delta
    FROM (
        SELECT x.trade_id,
            sum(x.sign * (x.state <> 'REVERSED')::int) ap,
            sum(x.sign * (x.state IN ('RELEASED', 'RECEIVED'))::int) dp,
            sum(x.sign * CASE WHEN x.state IN ('RELEASED', 'RECEIVED') THEN coalesce(b.weight, 0) ELSE 0 END) dq,
            sum(x.sign * CASE WHEN x.state <> 'REVERSED' THEN coalesce(b.weight, 0) ELSE 0 END) aq
        FROM jsonb_to_recordset(r) AS x (trade_id bigint, bar_id bigint, state text, sign int)
        LEFT JOIN bar b ON b.id = x.bar_id
        GROUP BY x.trade_id
    ) c
    WHERE c.ap <> 0 OR c.dp <> 0 OR c.dq <> 0 OR c.aq <> 0;
    RETURN delta;
END
$$;

CREATE OR REPLACE FUNCTION trade_alloc_sum_capture() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    r jsonb;
    delta jsonb;
BEGIN
    IF TG_OP = 'INSERT' THEN
        SELECT jsonb_agg(jsonb_build_object('trade_id', n.trade_id, 'bar_id', n.bar_id, 'state', n.state, 'sign', 1))
        INTO r FROM new_rows n;
    ELSIF TG_OP = 'DELETE' THEN
        SELECT jsonb_agg(jsonb_build_object('trade_id', o.trade_id, 'bar_id', o.bar_id, 'state', o.state, 'sign', -1))
        INTO r FROM old_rows o;
    ELSE
        SELECT jsonb_agg(x.j) INTO r
        FROM (
            SELECT jsonb_build_object('trade_id', n.trade_id, 'bar_id', n.bar_id, 'state', n.state, 'sign', 1) j
            FROM new_rows n
            UNION ALL
            SELECT jsonb_build_object('trade_id', o.trade_id, 'bar_id', o.bar_id, 'state', o.state, 'sign', -1)
            FROM old_rows o
        ) x;
    END IF;
    delta := trade_alloc_rows_delta(coalesce(r, '[]'));
    IF delta IS NOT NULL THEN
        PERFORM trade_alloc_delta_add(delta);
    END IF;
    RETURN NULL;
END
$$;

-- Bar weight -> deltas for every allocation on the bar, in any state, visible to this transaction.
CREATE OR REPLACE FUNCTION trade_alloc_sum_capture_bar() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    delta jsonb;
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM new_rows n JOIN old_rows o ON o.id = n.id WHERE n.weight <> o.weight
    ) THEN
        RETURN NULL;
    END IF;
    SELECT jsonb_object_agg(c.trade_id::text, jsonb_build_array(0, 0, c.dq, c.aq)) INTO delta
    FROM (
        SELECT al.trade_id,
            coalesce(sum(n.weight - o.weight) FILTER (WHERE al.state IN ('RELEASED', 'RECEIVED')), 0) dq,
            coalesce(sum(n.weight - o.weight) FILTER (WHERE al.state <> 'REVERSED'), 0) aq
        FROM new_rows n
        JOIN old_rows o ON o.id = n.id
        JOIN allocation al ON al.bar_id = n.id
        WHERE n.weight <> o.weight
        GROUP BY al.trade_id
    ) c
    WHERE c.dq <> 0 OR c.aq <> 0;
    IF delta IS NOT NULL THEN
        PERFORM trade_alloc_delta_add(delta);
    END IF;
    RETURN NULL;
END
$$;

-- Trade insert, or an update of a copied term (qty, short_closed_qty, closed_short_at set or not, side,
-- void, promised_date set or not) -> bit 1.
CREATE OR REPLACE FUNCTION trade_alloc_sum_capture_trade() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    touch jsonb;
BEGIN
    IF TG_OP = 'INSERT' THEN
        SELECT jsonb_object_agg(n.id::text, 1) INTO touch FROM new_rows n;
    ELSE
        SELECT jsonb_object_agg(n.id::text, 1) INTO touch
        FROM new_rows n
        JOIN old_rows o ON o.id = n.id
        WHERE (n.qty, n.short_closed_qty, n.closed_short_at IS NULL, n.side, n.void, n.promised_date IS NULL)
            IS DISTINCT FROM (o.qty, o.short_closed_qty, o.closed_short_at IS NULL, o.side, o.void, o.promised_date IS NULL);
    END IF;
    IF touch IS NOT NULL THEN
        PERFORM trade_alloc_touch_add(touch);
    END IF;
    RETURN NULL;
END
$$;

-- delivery_net_trade insert -> bit 2; update or delete -> bit 4 (old and new trade).
CREATE OR REPLACE FUNCTION trade_alloc_sum_capture_net() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    touch jsonb;
BEGIN
    IF TG_OP = 'INSERT' THEN
        SELECT jsonb_object_agg(x.trade_id::text, 2) INTO touch
        FROM (SELECT DISTINCT n.trade_id FROM new_rows n) x;
    ELSIF TG_OP = 'DELETE' THEN
        SELECT jsonb_object_agg(x.trade_id::text, 4) INTO touch
        FROM (SELECT DISTINCT o.trade_id FROM old_rows o) x;
    ELSE
        SELECT jsonb_object_agg(x.trade_id::text, 4) INTO touch
        FROM (SELECT n.trade_id FROM new_rows n UNION SELECT o.trade_id FROM old_rows o) x;
    END IF;
    IF touch IS NOT NULL THEN
        PERFORM trade_alloc_touch_add(touch);
    END IF;
    RETURN NULL;
END
$$;

-- COMMIT-time fold of the transaction's deltas and touched trades into trade_alloc_sum, by ascending
-- trade_id. A trade that no longer exists is skipped.
CREATE OR REPLACE FUNCTION trade_alloc_sum_fold() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    r record;
BEGIN
    IF coalesce(current_setting('toolaah.trade_alloc_delta', true), '') IN ('', '{}')
        AND coalesce(current_setting('toolaah.trade_term_touch', true), '') IN ('', '{}') THEN
        RETURN NULL;
    END IF;
    FOR r IN
        SELECT k.trade_id, coalesce(d.ap, 0) ap, coalesce(d.dp, 0) dp, coalesce(d.dq, 0) dq,
            coalesce(d.aq, 0) aq, coalesce(m.bits, 0) bits
        FROM (
            SELECT e.key::bigint trade_id
            FROM jsonb_each(coalesce(nullif(current_setting('toolaah.trade_alloc_delta', true), ''), '{}')::jsonb) e
            UNION
            SELECT e.key::bigint
            FROM jsonb_each(coalesce(nullif(current_setting('toolaah.trade_term_touch', true), ''), '{}')::jsonb) e
        ) k
        LEFT JOIN (
            SELECT e.key::bigint trade_id, (e.value->>0)::bigint ap, (e.value->>1)::bigint dp,
                (e.value->>2)::bigint dq, (e.value->>3)::bigint aq
            FROM jsonb_each(coalesce(nullif(current_setting('toolaah.trade_alloc_delta', true), ''), '{}')::jsonb) e
        ) d ON d.trade_id = k.trade_id
        LEFT JOIN (
            SELECT e.key::bigint trade_id, e.value::int bits
            FROM jsonb_each_text(coalesce(nullif(current_setting('toolaah.trade_term_touch', true), ''), '{}')::jsonb) e
        ) m ON m.trade_id = k.trade_id
        ORDER BY 1
    LOOP
        INSERT INTO trade_alloc_sum AS s (trade_id, allocated_peti, delivered_peti, delivered_qty, allocated_qty,
            qty, short_closed_qty, closed_short, sell, void, dated, resid_e4)
        SELECT t.id, r.ap, r.dp, r.dq, r.aq, t.qty, t.short_closed_qty, t.closed_short_at IS NOT NULL,
            t.side = 'sell', t.void, t.promised_date IS NOT NULL,
            coalesce((SELECT max(n.resid_e4) FROM delivery_net_trade n WHERE n.trade_id = t.id), 0)
        FROM trade t
        WHERE t.id = r.trade_id
        ON CONFLICT (trade_id) DO UPDATE SET
            allocated_peti = s.allocated_peti + excluded.allocated_peti,
            delivered_peti = s.delivered_peti + excluded.delivered_peti,
            delivered_qty = s.delivered_qty + excluded.delivered_qty,
            allocated_qty = s.allocated_qty + excluded.allocated_qty,
            qty = CASE WHEN r.bits & 1 <> 0 THEN excluded.qty ELSE s.qty END,
            short_closed_qty = CASE WHEN r.bits & 1 <> 0 THEN excluded.short_closed_qty ELSE s.short_closed_qty END,
            closed_short = CASE WHEN r.bits & 1 <> 0 THEN excluded.closed_short ELSE s.closed_short END,
            sell = CASE WHEN r.bits & 1 <> 0 THEN excluded.sell ELSE s.sell END,
            void = CASE WHEN r.bits & 1 <> 0 THEN excluded.void ELSE s.void END,
            dated = CASE WHEN r.bits & 1 <> 0 THEN excluded.dated ELSE s.dated END,
            resid_e4 = CASE
                WHEN r.bits & 4 <> 0 THEN excluded.resid_e4
                WHEN r.bits & 2 <> 0 THEN greatest(s.resid_e4, excluded.resid_e4)
                ELSE s.resid_e4
            END;
    END LOOP;
    PERFORM set_config('toolaah.trade_alloc_delta', '{}', true);
    PERFORM set_config('toolaah.trade_term_touch', '{}', true);
    RETURN NULL;
END
$$;

CREATE OR REPLACE TRIGGER trg_allocation_sum_ins
    AFTER INSERT ON allocation REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture();

CREATE OR REPLACE TRIGGER trg_allocation_sum_upd
    AFTER UPDATE ON allocation REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture();

CREATE OR REPLACE TRIGGER trg_allocation_sum_del
    AFTER DELETE ON allocation REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture();

CREATE OR REPLACE TRIGGER trg_bar_sum_weight
    AFTER UPDATE ON bar REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture_bar();

CREATE OR REPLACE TRIGGER trg_trade_sum_ins
    AFTER INSERT ON trade REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture_trade();

-- Transition tables allow no column list, so the function compares the copied terms.
CREATE OR REPLACE TRIGGER trg_trade_sum_upd
    AFTER UPDATE ON trade REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture_trade();

CREATE OR REPLACE TRIGGER trg_dnt_sum_ins
    AFTER INSERT ON delivery_net_trade REFERENCING NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture_net();

CREATE OR REPLACE TRIGGER trg_dnt_sum_upd
    AFTER UPDATE ON delivery_net_trade REFERENCING OLD TABLE AS old_rows NEW TABLE AS new_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture_net();

CREATE OR REPLACE TRIGGER trg_dnt_sum_del
    AFTER DELETE ON delivery_net_trade REFERENCING OLD TABLE AS old_rows
    FOR EACH STATEMENT EXECUTE FUNCTION trade_alloc_sum_capture_net();

-- Constraint triggers have no OR REPLACE; drop and create keeps one copy on a second apply.
DROP TRIGGER IF EXISTS trg_allocation_sum_fold ON allocation;
CREATE CONSTRAINT TRIGGER trg_allocation_sum_fold
    AFTER INSERT OR UPDATE OR DELETE ON allocation
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION trade_alloc_sum_fold();

DROP TRIGGER IF EXISTS trg_bar_sum_fold ON bar;
CREATE CONSTRAINT TRIGGER trg_bar_sum_fold
    AFTER UPDATE OF weight ON bar
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION trade_alloc_sum_fold();

DROP TRIGGER IF EXISTS trg_trade_sum_fold ON trade;
CREATE CONSTRAINT TRIGGER trg_trade_sum_fold
    AFTER INSERT OR UPDATE OF qty, short_closed_qty, closed_short_at, side, void, promised_date ON trade
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION trade_alloc_sum_fold();

DROP TRIGGER IF EXISTS trg_dnt_sum_fold ON delivery_net_trade;
CREATE CONSTRAINT TRIGGER trg_dnt_sum_fold
    AFTER INSERT OR UPDATE OR DELETE ON delivery_net_trade
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION trade_alloc_sum_fold();

-- Backfill (and recompute on a second apply) after the triggers exist: CREATE TRIGGER waited for in-flight
-- trade, allocation, bar and delivery_net_trade writers, and later writers wait for this COMMIT.
TRUNCATE trade_alloc_sum;
INSERT INTO trade_alloc_sum (trade_id, allocated_peti, delivered_peti, delivered_qty, allocated_qty,
    qty, short_closed_qty, closed_short, sell, void, dated, resid_e4)
SELECT
    t.id,
    coalesce(a.allocated_peti, 0),
    coalesce(a.delivered_peti, 0),
    coalesce(a.delivered_qty, 0),
    coalesce(a.allocated_qty, 0),
    t.qty,
    t.short_closed_qty,
    t.closed_short_at IS NOT NULL,
    t.side = 'sell',
    t.void,
    t.promised_date IS NOT NULL,
    coalesce(nt.resid_e4, 0)
FROM trade t
LEFT JOIN (
    SELECT
        al.trade_id,
        count(*) FILTER (WHERE al.state <> 'REVERSED') allocated_peti,
        count(*) FILTER (WHERE al.state IN ('RELEASED', 'RECEIVED')) delivered_peti,
        sum(b.weight) FILTER (WHERE al.state IN ('RELEASED', 'RECEIVED')) delivered_qty,
        sum(b.weight) FILTER (WHERE al.state <> 'REVERSED') allocated_qty
    FROM allocation al
    LEFT JOIN bar b ON b.id = al.bar_id
    GROUP BY al.trade_id
) a ON a.trade_id = t.id
LEFT JOIN (SELECT trade_id, max(resid_e4) resid_e4 FROM delivery_net_trade GROUP BY trade_id) nt ON nt.trade_id = t.id
ORDER BY t.id;
ANALYZE trade_alloc_sum;

-- Additive replace of the 0216 view: same 10 columns and values. a = summary + this transaction's
-- unfolded deltas; nt = the same max(resid_e4), per trade on ix_dnt_trade; the rest of the text is 0216's.
CREATE OR REPLACE VIEW trade_delivery_v AS
SELECT
    t.id AS trade_id,
    a.allocated_peti::bigint AS allocated_peti,
    a.delivered_peti::bigint AS delivered_peti,
    a.delivered_qty::bigint AS delivered_qty,
    greatest(t.qty - a.delivered_qty - t.short_closed_qty - coalesce(nt.resid_e4, 0), 0)::bigint AS pending,
    (t.qty - a.allocated_qty)::bigint AS unallocated,
    CASE
        WHEN t.closed_short_at IS NOT NULL THEN 'DELIVERED'
        WHEN a.delivered_qty = 0 THEN 'OPEN'
        WHEN t.qty - a.delivered_qty > 0 THEN 'PART_DELIVERED'
        ELSE 'DELIVERED'
    END AS status,
    (t.closed_short_at IS NOT NULL) AS closed_short,
    t.short_closed_qty,
    EXISTS (
        SELECT 1 FROM ask k
        WHERE k.kind = 'carry_settle' AND k.state = 'OPEN' AND k.payload->>'trade_id' = t.id::text
    ) AS short_awaiting_decision
FROM trade t
LEFT JOIN trade_alloc_sum s ON s.trade_id = t.id
LEFT JOIN (
    SELECT e.key::bigint AS trade_id, (e.value->>0)::bigint AS allocated_peti,
        (e.value->>1)::bigint AS delivered_peti, (e.value->>2)::bigint AS delivered_qty,
        (e.value->>3)::bigint AS allocated_qty
    FROM jsonb_each(coalesce(nullif(current_setting('toolaah.trade_alloc_delta', true), ''), '{}')::jsonb) e
) d ON d.trade_id = t.id
CROSS JOIN LATERAL (
    SELECT
        coalesce(s.allocated_peti, 0) + coalesce(d.allocated_peti, 0) AS allocated_peti,
        coalesce(s.delivered_peti, 0) + coalesce(d.delivered_peti, 0) AS delivered_peti,
        coalesce(s.delivered_qty, 0) + coalesce(d.delivered_qty, 0) AS delivered_qty,
        coalesce(s.allocated_qty, 0) + coalesce(d.allocated_qty, 0) AS allocated_qty
) a
LEFT JOIN LATERAL (SELECT max(n.resid_e4) resid_e4 FROM delivery_net_trade n WHERE n.trade_id = t.id) nt ON true;

-- Trades a due scan can match: committed open sells (open_sell) plus every trade this transaction changed
-- and has not folded yet. A superset: the scans keep their own trade_delivery_v and trade predicates.
CREATE OR REPLACE VIEW trade_open_sell_v AS
SELECT s.trade_id FROM trade_alloc_sum s WHERE s.open_sell
UNION
SELECT e.key::bigint
FROM jsonb_each(coalesce(nullif(current_setting('toolaah.trade_alloc_delta', true), ''), '{}')::jsonb) e
UNION
SELECT e.key::bigint
FROM jsonb_each(coalesce(nullif(current_setting('toolaah.trade_term_touch', true), ''), '{}')::jsonb) e;

GRANT SELECT, INSERT, UPDATE ON trade_alloc_sum TO toolaah_app;
GRANT SELECT ON trade_alloc_sum TO toolaah_ro;
REVOKE DELETE, TRUNCATE, REFERENCES, TRIGGER ON trade_alloc_sum FROM toolaah_app, public;
GRANT SELECT ON trade_open_sell_v TO toolaah_app, toolaah_ro;

COMMIT;
