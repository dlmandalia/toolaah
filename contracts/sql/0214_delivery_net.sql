-- U2.61 M00 FR-163 delivery net: delivery_net and its three child tables, indexes, guard triggers and grants
-- (04-lld/12-delta-v061-data.md v0.4 §0, §1 0214; 12-delta-v061-guards.md v0.4 §1, §2; 12-delta-v061-api.md §2;
-- FR-157, FR-159, FR-162, FR-163).
-- Additive: new tables only, plus one guard trigger on trade. Scope is silver (peti) DO final deliveries,
-- sell side (data §0). Every function is plpgsql and security invoker, owned by the migration role. A
-- rejection raises P0001 with message toolaah:<rule>; api §2 maps toolaah:net_immut to 2024 and
-- toolaah:net_sums to 500 + alert. 23505 on delivery_net_do_party_side_commodity_key maps to 2033.
-- Bigint everywhere: _e4 is 1e-4 kg, _p is paise; every SUM is cast ::bigint.

-- One net per DO + party + side + commodity. The INSERT has no ON CONFLICT: a second net on the key is
-- 23505 on the named constraint (the only 2033 authority). R-7 bounds net_e4 and fix_rate_p so the bill
-- path's x * r + 5000 stays inside i64.
CREATE TABLE delivery_net (
    id bigserial PRIMARY KEY,
    do_id bigint NOT NULL,
    party_id bigint NOT NULL,
    side text NOT NULL CHECK (side = 'sell'),
    commodity_id bigint NOT NULL,
    net_e4 bigint NOT NULL CHECK (net_e4 <= 1000000000),
    petis int NOT NULL,
    w_e4 bigint NOT NULL CHECK (w_e4 BETWEEN 1 AND 1000000000),
    status text NOT NULL CHECK (status IN ('NET_ZERO', 'AWAIT_FIX', 'EXTRA_BILLED', 'AWAIT_PICK', 'CARRIED',
        'PRICE_DIFF_AWAIT_FIX', 'SETTLED', 'FULFILLED')),
    fix_mcx_p bigint,
    fix_prem_p bigint,
    fix_rate_p bigint CHECK (fix_rate_p IS NULL OR fix_rate_p BETWEEN 1 AND 1000000000),
    created_xid xid8 NOT NULL DEFAULT pg_current_xact_id(),
    CONSTRAINT delivery_net_do_party_side_commodity_key UNIQUE (do_id, party_id, side, commodity_id),
    CONSTRAINT delivery_net_zero_check CHECK ((net_e4 = 0) = (status = 'NET_ZERO')),
    CONSTRAINT delivery_net_extra_check CHECK ((net_e4 > 0) = (status IN ('AWAIT_FIX', 'EXTRA_BILLED'))),
    CONSTRAINT delivery_net_short_check CHECK (-net_e4 <= w_e4),
    CONSTRAINT delivery_net_fix_check CHECK ((fix_mcx_p IS NULL AND fix_prem_p IS NULL AND fix_rate_p IS NULL)
        OR status IN ('EXTRA_BILLED', 'SETTLED'))
);

-- Members. d_e4 is this member's sum of d_i (may be 0 or negative, M5). No rate column (M8).
CREATE TABLE delivery_net_trade (
    net_id bigint REFERENCES delivery_net (id),
    trade_id bigint REFERENCES trade (id),
    petis int NOT NULL CHECK (petis > 0),
    w_e4 bigint NOT NULL CHECK (w_e4 > 0),
    d_e4 bigint NOT NULL,
    resid_e4 bigint NOT NULL CHECK (resid_e4 >= 0),
    PRIMARY KEY (net_id, trade_id)
);

CREATE INDEX ix_dnt_trade ON delivery_net_trade (trade_id) INCLUDE (resid_e4);

-- Credits against a short net (R-4: only a member can be credited, by the composite FK).
CREATE TABLE delivery_net_credit (
    net_id bigint,
    trade_id bigint,
    receipt_id bigint NOT NULL,
    credit_e4 bigint NOT NULL CHECK (credit_e4 > 0),
    PRIMARY KEY (net_id, trade_id, receipt_id),
    FOREIGN KEY (net_id, trade_id) REFERENCES delivery_net_trade (net_id, trade_id)
);

-- M7: one invoice chain may carry several nets, each net links once (PK). No UNIQUE on the chain root.
CREATE TABLE delivery_net_invoice (
    net_id bigint PRIMARY KEY REFERENCES delivery_net (id),
    invoice_chain_root_id bigint NOT NULL
);

CREATE INDEX ix_dni_root ON delivery_net_invoice (invoice_chain_root_id);

CREATE INDEX ix_dn_live ON delivery_net (id) WHERE status IN ('AWAIT_PICK', 'CARRIED', 'PRICE_DIFF_AWAIT_FIX');

-- m1: a net is inserted only in its starting status, by the sign of net_e4, with no fix stamp.
CREATE FUNCTION dn_insert() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF NOT (NEW.status = CASE WHEN NEW.net_e4 = 0 THEN 'NET_ZERO' WHEN NEW.net_e4 > 0 THEN 'AWAIT_FIX' ELSE 'AWAIT_PICK' END
            AND NEW.fix_mcx_p IS NULL AND NEW.fix_prem_p IS NULL AND NEW.fix_rate_p IS NULL) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_dn_insert
    BEFORE INSERT ON delivery_net
    FOR EACH ROW EXECUTE FUNCTION dn_insert();

-- M5: checked once per net at COMMIT. 1 to 128 members whose w_e4, petis and d_e4 sum to the parent's
-- w_e4, petis and net_e4. Members are same-xid and immutable, so this one check is complete.
CREATE FUNCTION fn_dn_sums() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    k bigint;
    w bigint;
    p bigint;
    d bigint;
BEGIN
    SELECT COUNT(*), COALESCE(SUM(w_e4), 0)::bigint, COALESCE(SUM(petis), 0)::bigint, COALESCE(SUM(d_e4), 0)::bigint
    INTO k, w, p, d
    FROM delivery_net_trade WHERE net_id = NEW.id;
    IF k NOT BETWEEN 1 AND 128 OR w <> NEW.w_e4 OR p <> NEW.petis OR d <> NEW.net_e4 THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_sums';
    END IF;
    RETURN NULL;
END
$$;

CREATE CONSTRAINT TRIGGER trg_dn_sums
    AFTER INSERT ON delivery_net
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION fn_dn_sums();

-- M6: a member is added only in the net's own transaction, and only a non-void sell trade of the net's
-- party and commodity with a RELEASED peti allocation stamped with the net's DO.
CREATE FUNCTION dnt_member() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM delivery_net n JOIN trade t ON t.id = NEW.trade_id
        WHERE n.id = NEW.net_id AND n.created_xid = pg_current_xact_id() AND n.side = 'sell'
            AND t.side = n.side AND t.counterparty_id = n.party_id AND t.commodity_id = n.commodity_id AND NOT t.void
            AND EXISTS (SELECT 1 FROM allocation a WHERE a.trade_id = t.id AND a.do_id = n.do_id
                AND a.package_qty IS NOT NULL AND a.state = 'RELEASED')
    ) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_dnt_member
    BEFORE INSERT ON delivery_net_trade
    FOR EACH ROW EXECUTE FUNCTION dnt_member();

-- M6: the net key of a member trade is frozen.
CREATE FUNCTION trade_member_immut() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    IF (NEW.side, NEW.counterparty_id, NEW.commodity_id) IS DISTINCT FROM (OLD.side, OLD.counterparty_id, OLD.commodity_id)
            AND EXISTS (SELECT 1 FROM delivery_net_trade WHERE trade_id = OLD.id) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_trade_member_immut
    BEFORE UPDATE OF side, counterparty_id, commodity_id ON trade
    FOR EACH ROW EXECUTE FUNCTION trade_member_immut();

-- m2, R-1: credit only on an AWAIT_PICK or CARRIED net, under its row lock, and never past the short.
CREATE FUNCTION dnc_cap() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    PERFORM 1 FROM delivery_net WHERE id = NEW.net_id AND status IN ('AWAIT_PICK', 'CARRIED') FOR NO KEY UPDATE;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    IF NOT (COALESCE((SELECT SUM(credit_e4) FROM delivery_net_credit WHERE net_id = NEW.net_id), 0)::bigint + NEW.credit_e4
            <= -(SELECT net_e4 FROM delivery_net WHERE id = NEW.net_id)) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_dnc_cap
    BEFORE INSERT ON delivery_net_credit
    FOR EACH ROW EXECUTE FUNCTION dnc_cap();

-- Key, net_e4, petis, w_e4 and created_xid are frozen. Status moves EF>EB, SP>CF, SP>PD, PD>ST, SP>FU,
-- CF>FU only (or stays). fix_* go NULL -> value once, and only on EF>EB or PD>ST.
CREATE FUNCTION dn_transition() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
DECLARE
    stamp boolean := (OLD.status = 'AWAIT_FIX' AND NEW.status = 'EXTRA_BILLED')
        OR (OLD.status = 'PRICE_DIFF_AWAIT_FIX' AND NEW.status = 'SETTLED');
BEGIN
    IF (NEW.do_id, NEW.party_id, NEW.side, NEW.commodity_id, NEW.net_e4, NEW.petis, NEW.w_e4, NEW.created_xid)
            IS DISTINCT FROM (OLD.do_id, OLD.party_id, OLD.side, OLD.commodity_id, OLD.net_e4, OLD.petis, OLD.w_e4, OLD.created_xid) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    IF NEW.status <> OLD.status AND NOT (stamp
            OR (OLD.status = 'AWAIT_PICK' AND NEW.status IN ('CARRIED', 'PRICE_DIFF_AWAIT_FIX', 'FULFILLED'))
            OR (OLD.status = 'CARRIED' AND NEW.status = 'FULFILLED')) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    IF (NEW.fix_mcx_p IS DISTINCT FROM OLD.fix_mcx_p AND NOT (stamp AND OLD.fix_mcx_p IS NULL))
            OR (NEW.fix_prem_p IS DISTINCT FROM OLD.fix_prem_p AND NOT (stamp AND OLD.fix_prem_p IS NULL))
            OR (NEW.fix_rate_p IS DISTINCT FROM OLD.fix_rate_p AND NOT (stamp AND OLD.fix_rate_p IS NULL)) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER trg_dn_transition
    BEFORE UPDATE ON delivery_net
    FOR EACH ROW EXECUTE FUNCTION dn_transition();

-- The children are append-only and a net is never deleted (teardown is DROP DATABASE).
CREATE FUNCTION net_immut() RETURNS trigger
LANGUAGE plpgsql SECURITY INVOKER AS $$
BEGIN
    RAISE EXCEPTION USING ERRCODE = 'P0001', MESSAGE = 'toolaah:net_immut';
END
$$;

CREATE TRIGGER trg_net_immut
    BEFORE UPDATE OR DELETE ON delivery_net_trade
    FOR EACH ROW EXECUTE FUNCTION net_immut();

CREATE TRIGGER trg_net_immut
    BEFORE UPDATE OR DELETE ON delivery_net_credit
    FOR EACH ROW EXECUTE FUNCTION net_immut();

CREATE TRIGGER trg_net_immut
    BEFORE UPDATE OR DELETE ON delivery_net_invoice
    FOR EACH ROW EXECUTE FUNCTION net_immut();

CREATE TRIGGER trg_net_immut
    BEFORE DELETE ON delivery_net
    FOR EACH ROW EXECUTE FUNCTION net_immut();

-- Grants (guards §1; 0208 convention). 0014 granted "on all tables" once, with no default privileges, so
-- every table here is granted explicitly. The app updates only the status and fix stamp of a net; row
-- triggers do not fire on TRUNCATE, so the revoke is the guard there.
GRANT SELECT, INSERT ON delivery_net, delivery_net_trade, delivery_net_credit, delivery_net_invoice TO toolaah_app;
GRANT UPDATE (status, fix_mcx_p, fix_prem_p, fix_rate_p) ON delivery_net TO toolaah_app;
GRANT USAGE ON SEQUENCE delivery_net_id_seq TO toolaah_app;
GRANT SELECT ON delivery_net, delivery_net_trade, delivery_net_credit, delivery_net_invoice TO toolaah_ro;
REVOKE UPDATE, DELETE, TRUNCATE ON delivery_net_trade, delivery_net_credit, delivery_net_invoice FROM toolaah_app;
REVOKE DELETE, TRUNCATE ON delivery_net FROM toolaah_app;
REVOKE TRUNCATE, TRIGGER, REFERENCES ON delivery_net, delivery_net_trade, delivery_net_credit, delivery_net_invoice
    FROM toolaah_app, public;

COMMENT ON TRIGGER trg_dn_insert ON delivery_net IS 'm1 toolaah:net_immut; app error 2024';
COMMENT ON TRIGGER trg_dn_sums ON delivery_net IS 'M5 (deferred) toolaah:net_sums; app 500 + alert';
COMMENT ON TRIGGER trg_dnt_member ON delivery_net_trade IS 'M6 toolaah:net_immut; app error 2024';
COMMENT ON TRIGGER trg_trade_member_immut ON trade IS 'M6 toolaah:net_immut; app error 2024';
COMMENT ON TRIGGER trg_dnc_cap ON delivery_net_credit IS 'm2 R-1 toolaah:net_immut; app error 2024';
COMMENT ON TRIGGER trg_dn_transition ON delivery_net IS 'toolaah:net_immut; app error 2024';
