-- CR-193 M12 due-scan partial index (G7 M-3; FR-124, G13). DUE_SELL_TRADES (toolaah-alloc pg/future_gate.rs),
-- CANDIDATES and NOT_DUE_UNTIL (pg/commit.rs) filter open sell trades on promised_date against the run date,
-- and no trade index covered promised_date: the ops/bench/due_scan 5-year bench measured every p99 over the
-- 50 ms budget without one (evidence/CR-193). The index holds dated, live sell trades only; HOLD (null
-- promised_date), void trades and buys stay out of it.
-- Applied by the owner or superuser like every contracts/sql file; grants do not change; idempotent: a second
-- apply leaves one index.

create index if not exists trade_promised_date_due_ix on trade (promised_date, counterparty_id)
    where side = 'sell' and not void and promised_date is not null;
