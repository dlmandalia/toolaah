-- U2.56 FR-162 settlement events on a trade: read index and insert guard (04-lld/10-delta-v053-txn.md v0.5
-- §4 q2, §6; 11-delta-v057-data.md §4; FR-55, FR-158, FR-159, FR-162).
-- Additive: 0010_event_ledger.sql is unchanged. The guard fires only for action = 'extra_short_settlement'
-- (WHEN clause), so no other event is affected. It never touches trade, takes no lock and creates no
-- invoice_line (U2.52 owns that table; until it lands an EXTRA_BILLED insert fails on the missing
-- relation). Rejects raise SQLSTATE P0001 with a toolaah:<rule> message.

-- m1: the latest settlement event of a trade (max seq) for the FR-162 renderers.
CREATE INDEX event_extra_short_settlement_ix
    ON event (object_id, seq DESC) WHERE object_type = 'trade' AND action = 'extra_short_settlement';

-- Kinds (data.md §4):
--   EXTRA_BILLED      integer rate_paise > 0, invoice_id and invoice_line_id; the invoice line of this
--                     trade with this rate exists (q2, plain read).
--   SHORT_PRICE_DIFF  integer rate_paise > 0; no invoice_id or invoice_line_id.
--   SHORT_CARRY_FWD   no rate_paise, invoice_id or invoice_line_id.
CREATE FUNCTION event_extra_short_settlement_guard() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    k text := NEW.after->>'kind';
    -- An integer above 0: a JSON number of digits only (no sign, fraction or exponent).
    rate_ok boolean := CASE
        WHEN jsonb_typeof(NEW.after->'rate_paise') = 'number' AND (NEW.after->>'rate_paise') ~ '^[0-9]{1,18}$'
            THEN (NEW.after->>'rate_paise')::bigint > 0
        ELSE false
    END;
    ids_ok boolean := jsonb_typeof(NEW.after->'invoice_id') = 'number'
        AND jsonb_typeof(NEW.after->'invoice_line_id') = 'number'
        AND (NEW.after->>'invoice_id') ~ '^[0-9]{1,18}$'
        AND (NEW.after->>'invoice_line_id') ~ '^[0-9]{1,18}$';
    has_rate boolean := COALESCE(NEW.after ? 'rate_paise', false);
    has_invoice boolean := COALESCE(NEW.after ? 'invoice_id' OR NEW.after ? 'invoice_line_id', false);
BEGIN
    IF NEW.object_type <> 'trade' OR NEW.object_id !~ '^[0-9]{1,18}$' THEN
        RAISE EXCEPTION 'toolaah:fr162_object: an extra_short_settlement event is on a trade id (got % %)',
            NEW.object_type, NEW.object_id
            USING ERRCODE = 'P0001';
    END IF;
    IF k IS NULL OR k NOT IN ('EXTRA_BILLED', 'SHORT_CARRY_FWD', 'SHORT_PRICE_DIFF') THEN
        RAISE EXCEPTION 'toolaah:fr162_kind: unknown extra_short_settlement kind %', k
            USING ERRCODE = 'P0001';
    END IF;
    IF k = 'EXTRA_BILLED' THEN
        IF NOT rate_ok OR NOT COALESCE(ids_ok, false) THEN
            RAISE EXCEPTION 'toolaah:fr162_extra_billed_fields: EXTRA_BILLED needs rate_paise > 0, invoice_id and invoice_line_id'
                USING ERRCODE = 'P0001';
        END IF;
        IF NOT EXISTS (
            SELECT 1 FROM invoice_line
            WHERE id = (NEW.after->>'invoice_line_id')::bigint
                AND rate_paise = (NEW.after->>'rate_paise')::bigint
                AND trade_id = NEW.object_id::bigint
        ) THEN
            RAISE EXCEPTION 'toolaah:fr162_extra_billed_line: no invoice line % of trade % at rate %',
                NEW.after->>'invoice_line_id', NEW.object_id, NEW.after->>'rate_paise'
                USING ERRCODE = 'P0001';
        END IF;
    ELSIF k = 'SHORT_PRICE_DIFF' THEN
        IF NOT rate_ok OR has_invoice THEN
            RAISE EXCEPTION 'toolaah:fr162_short_price_diff_fields: SHORT_PRICE_DIFF needs rate_paise > 0 and no invoice keys'
                USING ERRCODE = 'P0001';
        END IF;
    ELSE
        IF has_rate OR has_invoice THEN
            RAISE EXCEPTION 'toolaah:fr162_short_carry_fwd_fields: SHORT_CARRY_FWD has no rate_paise or invoice keys'
                USING ERRCODE = 'P0001';
        END IF;
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_event_extra_short_settlement
    BEFORE INSERT ON event
    FOR EACH ROW
    WHEN (NEW.action = 'extra_short_settlement')
    EXECUTE FUNCTION event_extra_short_settlement_guard();
