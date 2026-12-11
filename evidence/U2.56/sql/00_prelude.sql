-- U2.56 SQL evidence prelude (spec Req 17). Run: bash evidence/U2.56/sql/run.sh (runs this file with
-- docker exec <db container> psql -U postgres -d toolaah_u256_check -v ON_ERROR_STOP=1 -f 00_prelude.sql
-- after the migrations below 0210).
--
-- Creates stand-ins for dependencies this unit does not own, only when absent, in the scratch database:
-- the 0209 closed-short columns, CHECK m4 and trg_trade_closed_short_immut (U2.54), a minimal
-- invoice_line (U2.52), and the settings rows 0213 reads. Then the fixture rows the checks use.

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'trade' AND column_name = 'closed_short_at') THEN
        RAISE NOTICE 'stand-in: 0209 trade columns, CHECK m4 and trg_trade_closed_short_immut';
        ALTER TABLE trade ADD COLUMN closed_short_at timestamptz NULL, ADD COLUMN short_closed_qty bigint NOT NULL DEFAULT 0;
        ALTER TABLE trade ADD CONSTRAINT trade_closed_short_pair_ck CHECK ((closed_short_at IS NULL) = (short_closed_qty = 0));
        EXECUTE $f$
            CREATE FUNCTION trade_closed_short_immut() RETURNS trigger LANGUAGE plpgsql AS $b$
            BEGIN
                IF (NEW.closed_short_at IS DISTINCT FROM OLD.closed_short_at OR NEW.short_closed_qty <> OLD.short_closed_qty)
                    AND NOT (OLD.closed_short_at IS NULL AND NEW.closed_short_at IS NOT NULL) THEN
                    RAISE EXCEPTION 'trg_trade_closed_short_immut' USING ERRCODE = 'P0001';
                END IF;
                RETURN NEW;
            END $b$
        $f$;
        CREATE TRIGGER trg_trade_closed_short_immut BEFORE UPDATE ON trade FOR EACH ROW EXECUTE FUNCTION trade_closed_short_immut();
    ELSE
        RAISE NOTICE 'present on main: 0209 trade columns, CHECK m4 and trg_trade_closed_short_immut (no stand-in)';
    END IF;
    IF to_regclass('public.invoice_line') IS NULL THEN
        RAISE NOTICE 'stand-in: minimal invoice_line(id, trade_id, rate_paise, invoice_id) (U2.52 not on main)';
        CREATE TABLE invoice_line (
            id bigint PRIMARY KEY,
            trade_id bigint NOT NULL,
            rate_paise bigint NOT NULL,
            invoice_id bigint NOT NULL
        );
        GRANT SELECT, INSERT, UPDATE ON invoice_line TO toolaah_app;
    ELSE
        RAISE NOTICE 'present: invoice_line (no stand-in)';
    END IF;
END
$$;

-- Fixture: one issuer (the ASK series issuer), one party, trades on silver (kg) from 0001.
INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ('LKS Bullion', '27AAAAA0000A1Z5', '26-27');
INSERT INTO legal_entity (name, gstin) VALUES ('Client Co', '27BBBBB0000B1Z5');
INSERT INTO party (code, display_name, legal_entity_id) VALUES ('CLIENT', 'Client', 1);

-- Scratch-database helper: one open silver trade, returns its id.
CREATE FUNCTION u256_trade(p_ref text, p_serial int, p_qty bigint) RETURNS bigint LANGUAGE sql AS $$
    INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile, price_state,
        serial, ref, source, trade_day)
    VALUES ('sell', 'normal', 'FIXED_MCX', 1, (SELECT id FROM commodity WHERE code = 'silver'), p_qty, '{}', 'OPEN_PRICED',
        p_serial, p_ref, 'ui', DATE '2026-12-01')
    RETURNING id
$$;
GRANT EXECUTE ON FUNCTION u256_trade(text, int, bigint) TO toolaah_app;

-- Settings 0213 reads (latest ver wins): the LKS Delivery JID and the ASK series issuer.
INSERT INTO setting (key, ver, value, set_by) VALUES
    ('fr60_delivery_jid', 1, '"120363000000000001@g.us"', 'evidence'),
    ('default_issuer', 1, '1', 'evidence');

\echo prelude: issuer 1, party 1, settings fr60_delivery_jid and default_issuer seeded
