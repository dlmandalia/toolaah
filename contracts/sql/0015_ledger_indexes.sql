-- U0.5 ledger, claim and outbox indexes (04-lld/00-contracts-db-ledger.md §1, §4; 04-lld/00-claim-state.md §3).

create index event_object_ix on event(object_type, object_id, seq);
create index msg_claim_lease_ix on msg_claim(lease_until) where state = 'IN_PROGRESS';
create index outbox_due_ix on outbox(due_at) where state in ('NEW', 'CLAIMED');
