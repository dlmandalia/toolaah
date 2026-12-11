-- Broken variant "outbox-then-claim" (04-lld/06-delta-v032-txn.md §1 N1; U3.26): the outbox row lock
-- is taken before msg_claim, so the N1 lint must fail on this file.
select id from outbox where id = $1 and state = 'NEW' for update skip locked;
select state from msg_claim where key = $2 for share;
