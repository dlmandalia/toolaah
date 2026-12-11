-- CR-063 FR-162 q2 for a net EXTRA_BILLED event (04-lld/12-delta-v061-api.md §6, annex §F; FR-162, FR-163).
-- Replaces the 0212 guard function only: 0212_extra_short_settlement_event.sql is unchanged, and its
-- trigger and index stay as they are. An event whose after has net_id (12-delta-v061 net member, written
-- by U2.63) keys q2 by the net: a net invoice line, or an ISSUED NET_EXTRA note of the net (plain reads, no
-- lock, no write). net_id replaces invoice_id and invoice_line_id there; rate_paise stays required. Every
-- other event keeps the 0212 rules and messages byte for byte. Name check (Q-4): note.net_kind is its own
-- column ('NET_EXTRA' | 'NET_SHORT', 0215); note.kind stays CN|DN. Q-3: the net key is invoice_line.net_id.
-- Rejects raise SQLSTATE P0001 with a toolaah:<rule> message.

-- Kinds (data.md §4; v061 api §6):
--   EXTRA_BILLED, net  integer rate_paise > 0 and digits-only net_id; no invoice_id or invoice_line_id;
--                      an invoice_line or an ISSUED NET_EXTRA note of that net exists (q2, plain read).
--   EXTRA_BILLED       as 0212: rate_paise, invoice_id and invoice_line_id; the line of this trade at
--                      this rate exists.
--   SHORT_PRICE_DIFF   as 0212, with or without net_id.
--   SHORT_CARRY_FWD    as 0212, with or without net_id.
--
-- toolaah_app has no grant on note (0200 ran after 0014), and this CR changes no grant, so the function
-- reads as its owner (the migration role): SECURITY DEFINER, with search_path pinned to the schema it is
-- created in and pg_temp last, so a session's temp table never stands in for note or invoice_line. A
-- trigger function cannot be called directly, so the owner's reads reach no other caller.
BEGIN;

SELECT set_config('search_path', quote_ident(current_schema()) || ', pg_temp', true);

CREATE OR REPLACE FUNCTION event_extra_short_settlement_guard() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path FROM CURRENT AS $$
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
    has_net boolean := COALESCE(NEW.after ? 'net_id', false);
    net_ok boolean := COALESCE(jsonb_typeof(NEW.after->'net_id') = 'number'
        AND (NEW.after->>'net_id') ~ '^[0-9]{1,18}$', false);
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
    IF k = 'EXTRA_BILLED' AND has_net THEN
        -- net_id is checked before it is cast.
        IF NOT rate_ok OR NOT net_ok OR has_invoice THEN
            RAISE EXCEPTION 'toolaah:fr162_net_extra_billed_fields: a net EXTRA_BILLED needs rate_paise > 0 and net_id, and no invoice keys'
                USING ERRCODE = 'P0001';
        END IF;
        IF NOT (
            EXISTS (SELECT 1 FROM invoice_line WHERE net_id = (NEW.after->>'net_id')::bigint)
            OR EXISTS (
                SELECT 1 FROM note
                WHERE net_id = (NEW.after->>'net_id')::bigint AND net_kind = 'NET_EXTRA' AND status = 'ISSUED'
            )
        ) THEN
            RAISE EXCEPTION 'toolaah:fr162_net_extra_billed_line: no invoice line or ISSUED NET_EXTRA note of net %',
                NEW.after->>'net_id'
                USING ERRCODE = 'P0001';
        END IF;
    ELSIF k = 'EXTRA_BILLED' THEN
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

COMMIT;
