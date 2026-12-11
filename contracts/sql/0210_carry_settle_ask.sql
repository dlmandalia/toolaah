-- U2.56 M18 carry-or-settle ask kind and one OPEN ask per trade (04-lld/10-delta-v053-txn.md v0.5 §3;
-- 11-delta-v057-data.md §4; FR-56, FR-158, FR-159).
-- Additive: 0005_ask.sql and 0200_note.sql are unchanged. The ask kind CHECK is dropped and recreated
-- as a superset of the kinds on main (0200 added settle_prem). No new table, no new column.
-- An OPEN carry_settle ask is the durable "awaiting decision" flag (0209 trade_delivery_v
-- short_awaiting_decision). Only a filling delivery sets it EXPIRED; every other ask-expiry
-- statement carries AND kind <> 'carry_settle' (txn.md §3 M2).

ALTER TABLE ask DROP CONSTRAINT ask_kind_check;
ALTER TABLE ask ADD CONSTRAINT ask_kind_check
    CHECK (kind IN ('alias', 'merge', 'gst', 'unit', 'ambiguous', 'do', 'file', 'dup', 'settle_prem', 'carry_settle'));

-- The hook's INSERT ... ON CONFLICT ((payload->>'trade_id')) WHERE kind = 'carry_settle' AND state = 'OPEN'
-- DO NOTHING infers this index. An ANSWERED or EXPIRED ask does not block a new OPEN one.
CREATE UNIQUE INDEX ask_carry_settle_open_uq ON ask ((payload->>'trade_id')) WHERE kind = 'carry_settle' AND state = 'OPEN';
