-- U2.39 CR-029 contacts and the per-party send switch (04-lld/06-delta-v032-data.md §1, §3; FR-74, FR-132).
-- Additive: no merged table is edited; party_number stays as it is.

-- Nickname 1:N WA numbers, one row per number with its source msg id. A number may be shared by
-- parties and nothing is merged (V14). No switch column here (G3).
create table party_contact (
    id bigint generated always as identity primary key,
    party_id bigint not null references party (id),
    number text not null,
    nickname text null,
    source_msg_id text null,
    at timestamptz not null default now(),
    unique (party_id, number)
);

-- One send switch per party, default OFF. No trigger and no automatic row: ON is set only by hand
-- in Settings, never automatically (B2). A flip bumps version.
create table party_send_switch (
    party_id bigint primary key references party (id),
    send_on boolean not null default false,
    version int not null default 1
);
