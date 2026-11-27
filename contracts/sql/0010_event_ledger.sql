-- U0.5 ledger: event and ledger_head (04-lld/00-contracts-db-ledger.md §1, §3, ADR-017).

-- Append-only audit ledger (FR-2, FR-67, FR-95, FR-96): INSERT and SELECT only, by grants (0014).
-- hash = sha256(prev_hash || canonical payload), computed by the application (M02), not in SQL.
-- seq has no default: the writer assigns ledger_head.last_seq + 1 under the head lock, so the chain has no gaps.
create table event (
    seq bigint primary key,
    prev_hash bytea not null check (octet_length(prev_hash) = 32),
    hash bytea not null check (octet_length(hash) = 32),
    at timestamptz not null,
    actor text not null,
    source text not null check (source in ('wa', 'ui', 'system')),
    action text not null,
    object_type text not null,
    object_id text not null,
    before jsonb null,
    after jsonb null,
    version int not null,
    msg_id text null,
    parse jsonb null,
    unit_snapshot jsonb null,
    asset_sha256 bytea null,
    reverses_seq bigint null references event (seq)
);

-- One row (id = 1). Locked last in every write txn (total lock order, lock_order.txt).
-- Head-lock rule: no I/O or CPU over 10 ms while this row is locked.
create table ledger_head (
    id int primary key check (id = 1),
    last_seq bigint not null,
    last_hash bytea not null
);

-- Genesis: seq 0 with a hash of 32 zero bytes.
insert into ledger_head (id, last_seq, last_hash) values (1, 0, decode(repeat('00', 32), 'hex'));
