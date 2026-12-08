-- CR-090 settle stamp over-stamp guard (G-61-12; U3.32 defect D2; FR-17, FR-159).
-- Rule (FR-17 identity): a settle stamp may not close more than the real short, so
-- delivered + short_closed_qty <= qty. Delivered is trade_delivery_v.delivered_qty: the sum of bar weight over
-- the trade's RELEASED or RECEIVED allocations, 0 with none. Equality passes. A rejection raises P0001 with
-- message toolaah:short_over_stamp and the trade id, qty, delivered and short_closed_qty in DETAIL.
-- The trigger runs only when short_closed_qty changes to a value above 0; other updates (FR-55 extra trades
-- included) and 0213-style clears are never checked. The 0209 pair CHECK ties closed_short_at to the qty.
-- Applied by the owner or superuser like every contracts/sql file; grants do not change (toolaah_app already
-- reads allocation and bar, 0014). Security invoker; plain read, no row-lock clause: allocation writers hold
-- trade FOR SHARE, so the stamp UPDATE waits for them. Idempotent: a second apply leaves one trigger.

BEGIN;

CREATE OR REPLACE FUNCTION trade_short_over_stamp() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    delivered bigint;
BEGIN
    SELECT coalesce(sum(b.weight), 0)::bigint INTO delivered
    FROM allocation al
    LEFT JOIN bar b ON b.id = al.bar_id
    WHERE al.trade_id = NEW.id AND al.state IN ('RELEASED', 'RECEIVED');
    IF delivered + NEW.short_closed_qty > NEW.qty THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:short_over_stamp',
            DETAIL = format('trade %s qty %s delivered %s short_closed_qty %s',
                NEW.id, NEW.qty, delivered, NEW.short_closed_qty);
    END IF;
    RETURN NEW;
END
$$;

CREATE OR REPLACE TRIGGER trg_trade_short_over_stamp
    BEFORE UPDATE OF short_closed_qty ON trade
    FOR EACH ROW
    WHEN (NEW.short_closed_qty IS DISTINCT FROM OLD.short_closed_qty AND NEW.short_closed_qty > 0)
    EXECUTE FUNCTION trade_short_over_stamp();

COMMIT;
