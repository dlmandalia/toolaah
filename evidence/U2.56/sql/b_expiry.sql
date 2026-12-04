-- U2.56 check b: carry_settle asks never expire by age; the filling delivery expires them (spec Req
-- 17b; txn.md §3 M2). Run: bash evidence/U2.56/sql/run.sh (runs this file with
-- docker exec <db container> psql -U postgres -d toolaah_u256_check -v ON_ERROR_STOP=1 -f b_expiry.sql).
--
-- The fill statement is the exact EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL text from
-- crates/toolaah-delivery/src/carry_settle_ask/hook.rs (prepared.sql is generated from it by run.sh).
-- The age-expiry statement stands for any other ask-expiry statement and carries
-- ASK_EXPIRY_EXCLUDE_CARRY_SETTLE ("AND kind <> 'carry_settle'"). Rolled back at the end.

\i /tmp/u256-evidence/checks/prepared.sql
BEGIN;
SET ROLE toolaah_app;

SELECT u256_trade('X-1', 9101, 100000) AS trade_id \gset
INSERT INTO ask (q_no, kind, chat_jid, payload, state, created_at)
    VALUES ('Q-801', 'carry_settle', 'jid', jsonb_build_object('trade_id', :trade_id, 'short_qty_e4', 2000), 'OPEN', now() - interval '30 days'),
           ('Q-802', 'alias', 'jid', '{}', 'OPEN', now() - interval '30 days');

-- Age expiry with the exclusion.
UPDATE ask SET state = 'EXPIRED', version = version + 1, updated_at = now()
WHERE state = 'OPEN' AND created_at < now() - interval '1 day' AND kind <> 'carry_settle';

DO $$
BEGIN
    IF (SELECT state FROM ask WHERE q_no = 'Q-801') <> 'OPEN' THEN
        RAISE EXCEPTION 'FAIL b: the 30-day-old carry_settle ask was expired by age';
    END IF;
    IF (SELECT state FROM ask WHERE q_no = 'Q-802') <> 'EXPIRED' THEN
        RAISE EXCEPTION 'FAIL b: the age expiry did not run on the alias ask';
    END IF;
    RAISE NOTICE 'PASS b: age expiry carrying AND kind <> ''carry_settle'' left the old carry_settle ask OPEN (alias ask EXPIRED)';
END
$$;

-- The filling delivery: exact Rust statement, $1 = trade id as text.
EXECUTE expire_carry_settle_ask_on_fill_sql(:'trade_id');

DO $$
BEGIN
    IF (SELECT state FROM ask WHERE q_no = 'Q-801') <> 'EXPIRED' THEN
        RAISE EXCEPTION 'FAIL b: the fill statement did not expire the carry_settle ask';
    END IF;
    IF (SELECT version FROM ask WHERE q_no = 'Q-801') <> 2 THEN
        RAISE EXCEPTION 'FAIL b: the fill statement did not bump the ask version';
    END IF;
    RAISE NOTICE 'PASS b: EXPIRE_CARRY_SETTLE_ASK_ON_FILL_SQL set the carry_settle ask EXPIRED, version 2';
END
$$;

RESET ROLE;
ROLLBACK;
\echo b: rolled back, nothing kept
