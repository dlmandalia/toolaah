-- Broken N2 order (04-lld/06-delta-v032-txn.md §1 N2 / G3): party_send_switch is locked before trade,
-- so the N2 lint must fail on this file.
select party_id, enabled from party_send_switch where party_id = any($1) order by party_id for share;
select id from trade where id = $2 for update;
