-- U2.61 SQL evidence fixtures (spec Req 9). Run by evidence/U2.61/sql/run.sh as the superuser after every
-- migration, before the checks. Committed, so every check sees them.
--
-- Helpers (scratch database only):
--   u261_case(check, label, stmt, sqlstate, message)  runs stmt in a subtransaction and prints one PASS
--       line, or raises FAIL. sqlstate NULL means "must be accepted"; message is a LIKE pattern matched
--       against the whole error message (NULL: any). Security invoker, so stmt runs as the caller's role.
--   u261_trade, u261_alloc, u261_member  build trades and RELEASED allocations stamped with a DO.
-- Trades: M-<do>-<n> are sell silver trades of party 1 with one RELEASED peti allocation on DO <do>.

CREATE FUNCTION u261_case(p_check text, p_label text, p_stmt text, p_state text, p_msg text) RETURNS void
LANGUAGE plpgsql AS $$
DECLARE
    got text;
    msg text;
BEGIN
    BEGIN
        EXECUTE p_stmt;
    EXCEPTION WHEN OTHERS THEN
        got := SQLSTATE;
        msg := SQLERRM;
    END;
    IF got IS NOT DISTINCT FROM p_state AND (got IS NULL OR p_msg IS NULL OR msg LIKE p_msg) THEN
        IF got IS NULL THEN
            RAISE NOTICE 'PASS %: % -> accepted (as %)', p_check, p_label, current_user;
        ELSE
            RAISE NOTICE 'PASS %: % -> SQLSTATE % "%" (as %)', p_check, p_label, got, msg, current_user;
        END IF;
    ELSE
        RAISE EXCEPTION 'FAIL %: % -> got SQLSTATE % "%", want % "%" (as %)', p_check, p_label,
            coalesce(got, 'none (accepted)'), msg, coalesce(p_state, 'accepted'), p_msg, current_user;
    END IF;
END
$$;

-- Prints PASS when a COMMIT run at psql level failed with the wanted error (check c, sums at COMMIT).
CREATE FUNCTION u261_expect(p_check text, p_label text, p_got_state text, p_got_msg text, p_state text, p_msg text)
RETURNS void LANGUAGE plpgsql AS $$
BEGIN
    IF p_got_state = p_state AND p_got_msg = p_msg THEN
        RAISE NOTICE 'PASS %: % -> SQLSTATE % "%" at COMMIT', p_check, p_label, p_got_state, p_got_msg;
    ELSE
        RAISE EXCEPTION 'FAIL %: % -> got SQLSTATE % "%", want % "%"', p_check, p_label, p_got_state, p_got_msg,
            p_state, p_msg;
    END IF;
END
$$;

CREATE FUNCTION u261_assert(p_check text, p_label text, p_ok boolean, p_detail text) RETURNS void
LANGUAGE plpgsql AS $$
BEGIN
    IF p_ok IS TRUE THEN
        RAISE NOTICE 'PASS %: % (%)', p_check, p_label, p_detail;
    ELSE
        RAISE EXCEPTION 'FAIL %: % (%)', p_check, p_label, p_detail;
    END IF;
END
$$;

CREATE SEQUENCE u261_serial START 100;

CREATE FUNCTION u261_trade(p_ref text, p_side text, p_party bigint, p_commodity text, p_qty bigint, p_void boolean)
RETURNS bigint LANGUAGE sql AS $$
    INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile, price_state,
        serial, ref, void, source, trade_day)
    VALUES (p_side, 'normal', 'FIXED_MCX', p_party, (SELECT id FROM commodity WHERE code = p_commodity), p_qty, '{}',
        'OPEN_PRICED', nextval('u261_serial'), p_ref, p_void, 'ui', DATE '2026-12-01')
    RETURNING id
$$;

-- One receipt, one bar of p_weight and one RELEASED allocation; p_pkg NULL is a gold (non-peti) allocation.
CREATE FUNCTION u261_alloc(p_trade bigint, p_do bigint, p_pkg bigint, p_weight bigint) RETURNS bigint
LANGUAGE plpgsql AS $$
DECLARE
    r bigint;
    b bigint;
    a bigint;
BEGIN
    INSERT INTO receipt (trade_id, received_at) VALUES (p_trade, now()) RETURNING id INTO r;
    INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id)
    VALUES ((SELECT commodity_id FROM trade WHERE id = p_trade), 'L' || r, 1, p_weight, r, 'MMTC', 1) RETURNING id INTO b;
    INSERT INTO allocation (bar_id, trade_id, state, delivery_date, package_qty, do_id)
    VALUES (b, p_trade, 'RELEASED', DATE '2026-12-05', p_pkg, p_do) RETURNING id INTO a;
    RETURN a;
END
$$;

CREATE FUNCTION u261_member(p_ref text, p_do bigint, p_qty bigint, p_delivered bigint) RETURNS bigint
LANGUAGE plpgsql AS $$
DECLARE
    t bigint := u261_trade(p_ref, 'sell', 1, 'silver', p_qty, false);
BEGIN
    PERFORM u261_alloc(t, p_do, 300000, p_delivered);
    RETURN t;
END
$$;

-- The fixture SELECTs below print ids only; keep them out of the log.
\o /dev/null

-- Check d (allowed) nets: DO 601 extra, 602-604 and 606 short, 605 zero.
SELECT u261_member('M-' || d || '-' || n, d, 300000, 300000)
FROM generate_series(601, 606) d, generate_series(1, 2) n;

-- Check c: 129 members on DO 701 (K = 129), two on DO 702 (0 members, wrong w / petis / d), and the
-- member-trigger negatives on DO 711 (silver) and DO 710 (gold).
SELECT u261_member('M-701-' || n, 701, 300000, 300000) FROM generate_series(1, 129) n;
SELECT u261_member('M-702-' || n, 702, 300000, 300000) FROM generate_series(1, 2) n;
SELECT u261_member('M-711-1', 711, 300000, 300000);
SELECT u261_member('M-606-3', 606, 300000, 300000);
SELECT u261_alloc(u261_trade('X-buy', 'buy', 1, 'silver', 300000, false), 711, 300000, 300000);
SELECT u261_alloc(u261_trade('X-gold-alloc', 'sell', 1, 'gold', 1000000, false), 710, NULL, 1000000);
SELECT u261_alloc(u261_trade('X-other-party', 'sell', 2, 'silver', 300000, false), 711, 300000, 300000);
SELECT u261_alloc(u261_trade('X-other-commodity', 'sell', 1, 'gold', 1000000, false), 711, NULL, 1000000);
SELECT u261_alloc(u261_trade('X-other-do', 'sell', 1, 'silver', 300000, false), 999, 300000, 300000);
SELECT u261_alloc(u261_trade('X-void', 'sell', 1, 'silver', 300000, true), 711, 300000, 300000);
SELECT u261_alloc(u261_trade('X-no-stamp', 'sell', 1, 'silver', 300000, false), NULL, 300000, 300000);
-- A trade stamped closed short by FR-159 (CR-034), for the un-stamp attack.
SELECT u261_trade('X-stamped', 'sell', 1, 'silver', 300000, false);
UPDATE trade SET closed_short_at = now(), short_closed_qty = 2000 WHERE ref = 'X-stamped';

-- Check g: DO 801 golden (equal w), 802 unequal w, 803 a three-way tie, 804 partial credit, 805 a void member.
SELECT u261_member('M-801-' || n, 801, 300000, 300000) FROM generate_series(1, 2) n;
SELECT u261_member('M-802-' || n, 802, 300000 * n, 300000 * n) FROM generate_series(1, 3) n;
SELECT u261_member('M-803-' || n, 803, 300000, 300000) FROM generate_series(1, 3) n;
SELECT u261_member('M-804-' || n, 804, 300000, 300000) FROM generate_series(1, 2) n;
SELECT u261_member('M-805-' || n, 805, 300000, 300000) FROM generate_series(1, 2) n;

-- Check h: two members on DO 901 delivered 29 kg of 30 kg (pending 1 kg = 10000 before the net).
SELECT u261_member('M-901-' || n, 901, 300000, 290000) FROM generate_series(1, 2) n;

\o
\echo fixtures: helpers, member trades with RELEASED peti allocations on DOs 601-606, 701-702, 711, 801-805, 901
