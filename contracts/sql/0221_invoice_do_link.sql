-- CR-082 DO-to-invoice link: one live invoice per DO, do_id set once, and the invoice_bar store
-- (ADR-024 amended 07-12 06:45; CR-068 defect (b); 04-lld/09-delta-v048-data.md §1, §2;
-- 04-lld/12-delta-v061-data.md invoice_bar).
-- uq_inv_live_do moves from (party_id, do_id) to (do_id). T1 (0208 inv_transition) gains do_id set-once
-- (NULL -> value only). The 0215 issued guard (inv_issued_immut) lets an issued row take do_id NULL -> value
-- or the same value; every other content column stays frozen (v061 M1). Triggers are not dropped or
-- recreated: both functions are replaced in place. invoice_bar holds the bars of an invoice payload, filled
-- by the ingest txn in one multi-row INSERT (at most 128 rows). Rejections raise P0001 toolaah:<rule>; one
-- transaction, so a failed precheck leaves 0206's index in place.

BEGIN;

-- Precheck: two CURRENT invoices on one DO cannot both stay live under the new key; abort instead.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM invoice WHERE is_current AND do_id IS NOT NULL GROUP BY do_id HAVING count(*) > 1) THEN
        RAISE EXCEPTION 'uq_inv_live_do: two CURRENT invoices share a do_id; resolve them before 0221';
    END IF;
END
$$;

-- One live invoice per DO (Q2).
DROP INDEX uq_inv_live_do;
CREATE UNIQUE INDEX uq_inv_live_do ON invoice (do_id) WHERE is_current AND do_id IS NOT NULL;

-- T1: the 0208 body plus do_id set-once.
CREATE OR REPLACE FUNCTION inv_transition() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF NOT ((OLD.status = 'RECEIVED' AND NEW.status IN ('RECEIVED', 'CURRENT'))
            OR (OLD.status = 'CURRENT' AND NEW.status IN ('CURRENT', 'SUPERSEDED'))) THEN
        RAISE EXCEPTION 'toolaah:inv_transition' USING ERRCODE = 'P0001';
    END IF;
    IF NEW.version IS DISTINCT FROM OLD.version + 1
            OR NEW.issuer_id IS DISTINCT FROM OLD.issuer_id OR NEW.invoice_no IS DISTINCT FROM OLD.invoice_no
            OR NEW.fy IS DISTINCT FROM OLD.fy OR NEW.document_date IS DISTINCT FROM OLD.document_date
            OR (OLD.chain_root_id IS NOT NULL AND NEW.chain_root_id IS DISTINCT FROM OLD.chain_root_id)
            OR (OLD.supersedes_id IS NOT NULL AND NEW.supersedes_id IS DISTINCT FROM OLD.supersedes_id)
            OR (OLD.do_id IS NOT NULL AND NEW.do_id IS DISTINCT FROM OLD.do_id) THEN
        RAISE EXCEPTION 'toolaah:inv_transition' USING ERRCODE = 'P0001';
    END IF;
    RETURN NEW;
END
$$;

-- M1, R-6 i: the 0215 body; do_id may go NULL -> value or stay the same on an issued row (the pack stamp).
CREATE OR REPLACE FUNCTION inv_issued_immut() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF NEW.issued_at IS DISTINCT FROM OLD.issued_at OR NEW.invoice_no IS DISTINCT FROM OLD.invoice_no
            OR NEW.fy IS DISTINCT FROM OLD.fy OR NEW.issuer_id IS DISTINCT FROM OLD.issuer_id
            OR NEW.document_date IS DISTINCT FROM OLD.document_date OR NEW.party_id IS DISTINCT FROM OLD.party_id
            OR (OLD.do_id IS NOT NULL AND NEW.do_id IS DISTINCT FROM OLD.do_id) OR NEW.booking_id IS DISTINCT FROM OLD.booking_id
            OR NEW.payload IS DISTINCT FROM OLD.payload OR NEW.chain_root_id IS DISTINCT FROM OLD.chain_root_id THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:invoice_issued';
    END IF;
    RETURN NEW;
END
$$;

-- invoice_bar (Q3): payload bars [{bar_no, weight}] at 1e-4, one row per bar_no per invoice.
CREATE TABLE invoice_bar (
    invoice_id bigint NOT NULL REFERENCES invoice (id),
    bar_no text NOT NULL,
    weight_e4 bigint NOT NULL,
    PRIMARY KEY (invoice_id, bar_no)
);

-- Insert guard: only on an unissued invoice (inv_line_net_ins pattern), and at most 128 bars per invoice.
-- A row-level BEFORE trigger sees the rows the same statement already inserted, so row 129 raises.
CREATE FUNCTION inv_bar_ins() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    PERFORM 1 FROM invoice WHERE id = NEW.invoice_id AND issued_at IS NULL FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:invoice_issued';
    END IF;
    IF (SELECT count(*) FROM invoice_bar WHERE invoice_id = NEW.invoice_id) >= 128 THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:invoice_bar_cap';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_inv_bar_ins
    BEFORE INSERT ON invoice_bar
    FOR EACH ROW
    EXECUTE FUNCTION inv_bar_ins();

-- Grants (0215 invoice_line pattern): the app only reads and inserts bars.
GRANT SELECT, INSERT ON invoice_bar TO toolaah_app;
GRANT SELECT ON invoice_bar TO toolaah_ro;
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER, REFERENCES ON invoice_bar FROM toolaah_app, public;

COMMENT ON TRIGGER trg_inv_bar_ins ON invoice_bar IS
    'CR-082 toolaah:invoice_issued (app error 2024), toolaah:invoice_bar_cap (app error 2020)';

COMMIT;
