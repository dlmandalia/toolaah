-- U2.61 M00 FR-163 net ask, event, note, invoice and allocation columns, and the invoice_line table
-- (04-lld/12-delta-v061-data.md v0.4 §1 0215 with ruling-0720; 12-delta-v061-guards.md v0.4 §1, §2;
-- 12-delta-v061-api.md §2, §3; FR-55, FR-159, FR-162, FR-163).
-- Additive: 0005, 0010, 0200, 0206, 0208 and 0210 are unchanged. The ask kind CHECK is dropped and
-- recreated as the 0210 list plus net_fix; ask_carry_settle_open_uq (0210) stays. invoice_line is created
-- here (Lakshmana 06-12 07:20, Q-3: no migration created it before). Rejections raise P0001 with message
-- toolaah:<rule>; api §2 maps toolaah:invoice_issued to 2024. Name check (Q-1..Q-4): "ISSUED" is
-- invoice.issued_at IS NOT NULL; allocation.do_id is new; note.net_kind is its own column (note.kind
-- stays CN|DN). One transaction, so a failed backfill never leaves trg_inv_transition off.

BEGIN;

-- ask: net_fix, and a carry_settle / net_fix ask is keyed by exactly one of net_id or trade_id.
ALTER TABLE ask DROP CONSTRAINT ask_kind_check;
ALTER TABLE ask ADD CONSTRAINT ask_kind_check
    CHECK (kind IN ('alias', 'merge', 'gst', 'unit', 'ambiguous', 'do', 'file', 'dup', 'settle_prem', 'carry_settle',
        'net_fix'));
ALTER TABLE ask ADD CONSTRAINT ask_net_or_trade_key_check
    CHECK (kind NOT IN ('carry_settle', 'net_fix') OR ((payload ? 'net_id') <> (payload ? 'trade_id')));

-- One OPEN net ask per net (the pick/handover INSERT is ON CONFLICT DO NOTHING on this index).
CREATE UNIQUE INDEX ux_ask_open_net ON ask ((payload->>'net_id')) WHERE kind IN ('carry_settle', 'net_fix') AND state = 'OPEN';

-- An answer is written once, NULL -> value, while the ask is OPEN; it is never changed afterwards.
CREATE FUNCTION ask_answer_once() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF NOT (OLD.answer IS NULL AND OLD.state = 'OPEN') THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:ask_answer_once';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_ask_answer_once
    BEFORE UPDATE ON ask
    FOR EACH ROW
    WHEN (NEW.answer IS DISTINCT FROM OLD.answer)
    EXECUTE FUNCTION ask_answer_once();

-- event: one FR-162 net event per (net, trade, kind).
CREATE UNIQUE INDEX ux_event_net ON event ((after->>'net_id'), object_id, (after->>'kind'))
    WHERE action = 'extra_short_settlement' AND after ? 'net_id';

-- note: the M38 net note (Q-4). linked_inv_no is a plain copy, no FK (m5). One ISSUED note per net.
ALTER TABLE note
    ADD COLUMN net_id bigint NULL REFERENCES delivery_net (id),
    ADD COLUMN linked_inv_no text NULL,
    ADD COLUMN net_kind text NULL CONSTRAINT note_net_kind_check CHECK (net_kind IN ('NET_EXTRA', 'NET_SHORT'));
ALTER TABLE note ADD CONSTRAINT note_net_kind_pair_check CHECK ((net_kind IS NULL) = (net_id IS NULL));
CREATE UNIQUE INDEX ux_note_net_issued ON note (net_id) WHERE status = 'ISSUED' AND net_id IS NOT NULL;

-- invoice: issued_at (M1, Q-1). Backfill: anything already confirmed counts as issued. T1 is off for
-- this one statement (0213 pattern) so a SUPERSEDED row does not raise and version is not bumped. The
-- update queues the deferred v048 checks T2 / T2c for rows with supersedes_id; SET CONSTRAINTS runs them
-- now, because ALTER TABLE refuses a table with pending trigger events.
ALTER TABLE invoice ADD COLUMN issued_at timestamptz NULL;
ALTER TABLE invoice DISABLE TRIGGER trg_inv_transition;
UPDATE invoice SET issued_at = created_at WHERE status IN ('CURRENT', 'SUPERSEDED') AND issued_at IS NULL;
SET CONSTRAINTS trg_inv_current_parent, trg_inv_no_cycle IMMEDIATE;
ALTER TABLE invoice ENABLE TRIGGER trg_inv_transition;

-- M1, R-6 i: the identity, numbering, parties, payload and chain of an issued invoice are frozen, and
-- issued_at is set once. Status moves stay with T1 (trg_inv_transition).
CREATE FUNCTION inv_issued_immut() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF NEW.issued_at IS DISTINCT FROM OLD.issued_at OR NEW.invoice_no IS DISTINCT FROM OLD.invoice_no
            OR NEW.fy IS DISTINCT FROM OLD.fy OR NEW.issuer_id IS DISTINCT FROM OLD.issuer_id
            OR NEW.document_date IS DISTINCT FROM OLD.document_date OR NEW.party_id IS DISTINCT FROM OLD.party_id
            OR NEW.do_id IS DISTINCT FROM OLD.do_id OR NEW.booking_id IS DISTINCT FROM OLD.booking_id
            OR NEW.payload IS DISTINCT FROM OLD.payload OR NEW.chain_root_id IS DISTINCT FROM OLD.chain_root_id THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:invoice_issued';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_inv_issued_immut
    BEFORE UPDATE ON invoice
    FOR EACH ROW
    WHEN (OLD.issued_at IS NOT NULL)
    EXECUTE FUNCTION inv_issued_immut();

-- invoice_line (ruling-0720): a per-trade line carries rate_paise (0212 q2 reads it), a net line carries
-- amount_p. Plain CREATE: a stand-in table is never adopted silently.
CREATE TABLE invoice_line (
    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    invoice_id bigint NOT NULL REFERENCES invoice (id),
    trade_id bigint NULL REFERENCES trade (id),
    net_id bigint NULL REFERENCES delivery_net (id),
    rate_paise bigint NULL CHECK (rate_paise > 0),
    amount_p bigint NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT invoice_line_trade_or_net_check CHECK (num_nonnulls(trade_id, net_id) = 1),
    CONSTRAINT invoice_line_rate_or_amount_check
        CHECK ((trade_id IS NOT NULL AND rate_paise IS NOT NULL) OR (net_id IS NOT NULL AND amount_p IS NOT NULL))
);

CREATE INDEX ix_inv_line_invoice ON invoice_line (invoice_id);
CREATE INDEX ix_inv_line_trade ON invoice_line (trade_id) WHERE trade_id IS NOT NULL;
-- One net-extra line per net.
CREATE UNIQUE INDEX ux_inv_line_net ON invoice_line (net_id) WHERE net_id IS NOT NULL;

-- R-2 split, UPDATE / DELETE: a line is never changed, moved or removed while its old or new invoice is
-- issued (R-4).
CREATE FUNCTION inv_line_guard_ud() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM invoice WHERE id IN (OLD.invoice_id, CASE WHEN TG_OP = 'UPDATE' THEN NEW.invoice_id END)
            AND issued_at IS NOT NULL) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:invoice_issued';
    END IF;
    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END
$$;

CREATE TRIGGER trg_inv_line_guard_ud
    BEFORE UPDATE OR DELETE ON invoice_line
    FOR EACH ROW EXECUTE FUNCTION inv_line_guard_ud();

-- R-2 split, net line INSERT: only on an unissued invoice. FOR SHARE conflicts with the issuer's
-- NO KEY UPDATE, so a net line and a concurrent issue serialize. Per-trade (v053 FR-55) lines never
-- enter this trigger and stay allowed on an issued invoice.
CREATE FUNCTION inv_line_net_ins() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    PERFORM 1 FROM invoice WHERE id = NEW.invoice_id AND issued_at IS NULL FOR SHARE;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:invoice_issued';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_inv_line_net_ins
    BEFORE INSERT ON invoice_line
    FOR EACH ROW
    WHEN (NEW.net_id IS NOT NULL)
    EXECUTE FUNCTION inv_line_net_ins();

-- Grants (0208 convention): the app only reads and inserts lines.
GRANT SELECT, INSERT ON invoice_line TO toolaah_app;
GRANT SELECT ON invoice_line TO toolaah_ro;
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER, REFERENCES ON invoice_line FROM toolaah_app, public;

-- allocation: the DO a peti allocation was released under (Q-2). Stamped at release by M18 (CR-060);
-- read by trg_dnt_member. No backfill, no FK.
ALTER TABLE allocation ADD COLUMN do_id bigint NULL;

COMMENT ON TRIGGER trg_ask_answer_once ON ask IS 'toolaah:ask_answer_once';
COMMENT ON TRIGGER trg_inv_issued_immut ON invoice IS 'M1 R-6 toolaah:invoice_issued; app error 2024';
COMMENT ON TRIGGER trg_inv_line_guard_ud ON invoice_line IS 'R-2 toolaah:invoice_issued; app error 2024';
COMMENT ON TRIGGER trg_inv_line_net_ins ON invoice_line IS 'R-2 toolaah:invoice_issued; app error 2024';

COMMIT;
