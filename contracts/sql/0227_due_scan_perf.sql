-- CR-199 (#945) D-679 G7 M-3: M12 5-year DUE scan p99 <= 50 ms (evidence/CR-199; CR-193 D1; ADR-004).
-- What changes: trade_delivery_v (0216) no longer aggregates every allocation and bar of the history. Its
-- allocation and bar figures come from trade_alloc_sum, a per-trade summary read by primary key, plus the
-- current transaction's own changes that are not folded yet. The 10 columns keep their names, order,
-- types and values; the trade, delivery_net_trade (resid_e4) and ask terms stay live in the view.
-- Design step 2 (stored per-trade summary). Step 1, a LEFT JOIN LATERAL per trade on
-- allocation_trade_state_ix with no stored state, was measured with ops/bench/due_scan on PG 16.16 and
-- missed the budget (DUE_SELL_TRADES p99 375 ms, CANDIDATES 57 ms): pending > 0 and status come from the
-- aggregate, so every dated sell of the history still needs its allocation figures.
-- ADR-004: the summary is its own derived table, not columns on trade, and only the view reads it for
-- delivery figures. It holds only allocation x bar aggregates (allocated_peti, delivered_peti,
-- delivered_qty, allocated_qty), so there is no trigger on trade, delivery_net_trade or ask.
-- How it is kept:
--   1. AFTER STATEMENT triggers on allocation (insert, update, delete) and on bar (update) turn the
--      transition rows into per-trade deltas and add them to the transaction-local setting
--      toolaah.trade_alloc_delta (jsonb, set_config(..., true)). No table row is locked or written. The
--      view adds this setting to the summary, so a transaction reads its own writes before commit; other
--      sessions never see it. A rolled-back savepoint rolls the setting back with its rows.
--   2. A DEFERRABLE INITIALLY DEFERRED constraint trigger on the same rows folds the setting into
--      trade_alloc_sum at COMMIT, in ascending trade_id, and clears it. The first firing does the work;
--      the rest find the setting empty.
--   Bar weight: the app changes bar.weight only on a bar with no live allocation, under bar FOR UPDATE
--   (toolaah-stock), which waits for the FK KEY SHARE of any in-flight allocation insert on that bar.
--   The bar trigger still applies the weight change to every allocation on the bar, in any state.
-- Lock order: trade_alloc_sum comes after allocation (and after every other table a writer touches): it
-- is locked only by the fold, at COMMIT, last, by ascending trade_id; nothing else locks or writes it.
-- No-cycle argument (kitchen-model-check): a wait-for cycle needs a transaction that holds a
-- trade_alloc_sum row and waits for a lock of another kind. A folding transaction already holds every
-- other lock it will take (commit, path_b, re-allot, release, handover, cut_qty and bar-correct do all
-- their row writes before COMMIT; the only deferred work after the fold is the read-only checks of 0205,
-- 0208 and 0214), and the fold itself waits only for trade_alloc_sum rows (row lock or a concurrent insert
-- of the same key), taken in ascending trade_id by every folder. So every wait on trade_alloc_sum points
-- to a lower-or-equal key held by another folder, and those waits cannot close a cycle. Two commit.rs
-- saves holding trade FOR SHARE on T and U and inserting for them in opposite order lock no summary row
-- before COMMIT, so they never wait on each other (evidence/CR-199 equiv.sh, concurrency check).
-- No trigger takes a row lock on trade, bar or allocation, and the summary has no FK (an FK check at
-- COMMIT would wait on trade).
-- Functions: plpgsql, SECURITY INVOKER (0214 convention). Grants: 0014 set no default privileges, so the
-- table is granted explicitly. toolaah_app gets SELECT, INSERT, UPDATE (the fold's upsert runs as the
-- writer); toolaah_ro gets SELECT. DELETE, TRUNCATE, REFERENCES and TRIGGER are revoked from toolaah_app
-- and public. CREATE OR REPLACE VIEW keeps the view's grants; no other grant changes.
-- Idempotent: a second apply replaces the functions, view and triggers (one copy each) and recomputes
-- the summary from allocation and bar (TRUNCATE, then one backfill), never adding it twice.

BEGIN;

CREATE TABLE IF NOT EXISTS trade_alloc_sum (
    trade_id bigint PRIMARY KEY,
    allocated_peti bigint NOT NULL,
    delivered_peti bigint NOT NULL,
    delivered_qty bigint NOT NULL,
    allocated_qty bigint NOT NULL
);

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

-- COMMIT-time fold of the transaction's deltas into trade_alloc_sum, by ascending trade_id.
CREATE OR REPLACE FUNCTION trade_alloc_sum_fold() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    r record;
BEGIN
    IF coalesce(current_setting('toolaah.trade_alloc_delta', true), '') IN ('', '{}') THEN
        RETURN NULL;
    END IF;
    FOR r IN
        SELECT e.key::bigint trade_id, (e.value->>0)::bigint ap, (e.value->>1)::bigint dp,
            (e.value->>2)::bigint dq, (e.value->>3)::bigint aq
        FROM jsonb_each(current_setting('toolaah.trade_alloc_delta')::jsonb) e
        ORDER BY 1
    LOOP
        INSERT INTO trade_alloc_sum AS s (trade_id, allocated_peti, delivered_peti, delivered_qty, allocated_qty)
        VALUES (r.trade_id, r.ap, r.dp, r.dq, r.aq)
        ON CONFLICT (trade_id) DO UPDATE SET
            allocated_peti = s.allocated_peti + excluded.allocated_peti,
            delivered_peti = s.delivered_peti + excluded.delivered_peti,
            delivered_qty = s.delivered_qty + excluded.delivered_qty,
            allocated_qty = s.allocated_qty + excluded.allocated_qty;
    END LOOP;
    PERFORM set_config('toolaah.trade_alloc_delta', '{}', true);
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

-- Backfill (and recompute on a second apply) after the triggers exist: CREATE TRIGGER waited for in-flight
-- allocation and bar writers, and later writers wait for this COMMIT.
TRUNCATE trade_alloc_sum;
INSERT INTO trade_alloc_sum (trade_id, allocated_peti, delivered_peti, delivered_qty, allocated_qty)
SELECT
    al.trade_id,
    count(*) FILTER (WHERE al.state <> 'REVERSED'),
    count(*) FILTER (WHERE al.state IN ('RELEASED', 'RECEIVED')),
    coalesce(sum(b.weight) FILTER (WHERE al.state IN ('RELEASED', 'RECEIVED')), 0),
    coalesce(sum(b.weight) FILTER (WHERE al.state <> 'REVERSED'), 0)
FROM allocation al
LEFT JOIN bar b ON b.id = al.bar_id
GROUP BY al.trade_id
ORDER BY al.trade_id;
ANALYZE trade_alloc_sum;

-- Additive replace of the 0216 view: same 10 columns and values. a = summary + this transaction's
-- unfolded deltas; the rest of the text is 0216's.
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
LEFT JOIN (SELECT trade_id, max(resid_e4) resid_e4 FROM delivery_net_trade GROUP BY trade_id) nt ON nt.trade_id = t.id;

GRANT SELECT, INSERT, UPDATE ON trade_alloc_sum TO toolaah_app;
GRANT SELECT ON trade_alloc_sum TO toolaah_ro;
REVOKE DELETE, TRUNCATE, REFERENCES, TRIGGER ON trade_alloc_sum FROM toolaah_app, public;

COMMIT;
