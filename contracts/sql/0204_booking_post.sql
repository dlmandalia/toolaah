-- U2.46 CR-030 booking_post, booking_alert, gowa_presend_class and the outbox/trade links
-- (04-lld/08-delta-v042-data.md §1, §4; 08-delta-v042-api.md §1; FR-142..FR-148).
-- Additive: 0012_outbox.sql and 0020_outbox_holding_lock.sql are unchanged. The guards T1-T7 are in
-- 0205_booking_post_guards.sql. Applied by the migration role, which owns every table, function and the
-- gowa_presend_class seed here (data §4: the app as owner would defeat the revokes below).

-- NEW is not a state (R3-3c, O3): the intent inserts SENDING and its outbox row in one COMMIT.
create table booking_post (
    id bigint generated always as identity primary key,
    idem_key text not null unique,
    dup_key bytea not null,
    dup_seq int not null default 0,
    state text not null check (state in ('SENDING', 'ACKED', 'SEND_UNKNOWN', 'POSTED', 'HELD_UNPOSTED', 'DROPPED')),
    auto_attempts smallint not null default 0 check (auto_attempts between 0 and 3),
    manual_resends int not null default 0 check (manual_resends >= 0),
    attempt_seq int not null default 0 check (attempt_seq >= 0),
    dest_class text not null default 'lks_group' check (dest_class = 'lks_group'),
    chat_jid text not null,
    trade_day date not null,
    payload jsonb not null,
    payload_sha256 bytea not null,
    ack_kind text check (ack_kind in ('device', 'clerk')),
    -- R2-4 backstop at COMMIT; T3 rejects a missing or foreign target immediately (R3-3).
    ack_outbox_id bigint references outbox (id) deferrable initially deferred,
    acked_by text,
    ack_at timestamptz,
    seen_in_group boolean,
    version int not null default 1,
    created_at timestamptz not null default now(),
    posted_at timestamptz,
    check (state <> 'POSTED' or (ack_kind is not null and posted_at is not null)),
    check (ack_kind <> 'clerk' or (acked_by is not null and seen_in_group is true)),
    check (ack_kind <> 'device' or ack_outbox_id is not null)
);

create unique index uq_bp_dup on booking_post (dup_key, dup_seq) where state <> 'DROPPED';
create index ix_bp_held on booking_post (state, created_at) where state in ('HELD_UNPOSTED', 'SEND_UNKNOWN', 'ACKED');

create table booking_alert (
    booking_post_id bigint not null references booking_post (id),
    kind text not null check (kind in ('held', 'send_unknown', 'unhanded_60s')),
    at timestamptz not null default now(),
    retired_at timestamptz null,
    primary key (booking_post_id, kind)
);

-- L5: /fail classes the bridge may report as definitive pre-send failures. Further rows only via a CR
-- migration citing G5 evidence.
create table gowa_presend_class (
    class text primary key,
    evidence_ref text not null
);
insert into gowa_presend_class (class, evidence_ref) values ('local_log', '08-delta-v042-api.md local fsync fail before GOWA');

alter table trade add column booking_post_id bigint unique references booking_post (id);

-- Plain FK (L12). created_at is new here: T7 prunes on it, and 0012 has no creation time (due_at moves
-- with retries). Existing rows take the migration time.
alter table outbox
    add column booking_post_id bigint references booking_post (id),
    add column attempt_no int,
    add column idem_key text,
    add column created_at timestamptz not null default now();
alter table outbox add constraint outbox_booking_post_cols_check
    check (kind <> 'booking_post' or (booking_post_id is not null and attempt_no is not null and idem_key is not null));
create unique index uq_outbox_bp_attempt on outbox (booking_post_id, attempt_no) where kind = 'booking_post';
create unique index uq_outbox_live_idem on outbox (idem_key) where state in ('NEW', 'CLAIMED');

-- Widen the outbox state and kind CHECKs without editing 0012: drop whatever single-column CHECK is on
-- each column (0012's unnamed ones, or 0203's outbox_state_check), then add named ones. The sets keep
-- every older value, including 0203's HELD_GATED/HELD_EXPIRED, so this applies with or without 0203.
-- UNKNOWN, FAILED_PRESEND and RETIRED are terminal and outside the live set. A later migration that
-- widens either CHECK must start from these sets.
do $$
declare
    c record;
begin
    for c in
        select con.conname from pg_constraint con
        join pg_attribute a on a.attrelid = con.conrelid and a.attnum = con.conkey[1]
        where con.conrelid = 'outbox'::regclass and con.contype = 'c' and cardinality(con.conkey) = 1
            and a.attname in ('state', 'kind')
    loop
        execute format('alter table outbox drop constraint %I', c.conname);
    end loop;
end
$$;
alter table outbox add constraint outbox_state_check
    check (state in ('NEW', 'CLAIMED', 'DONE', 'DEAD', 'HELD_GATED', 'HELD_EXPIRED', 'UNKNOWN', 'FAILED_PRESEND', 'RETIRED'));
alter table outbox add constraint outbox_kind_check
    check (kind in ('wa_reply', 'wa_react', 'wa_file', 'holding', 'render', 'reallot', 'vault_deliver', 'sheet_mirror',
        'digest', 'reminder', 'booking_post'));

-- Grants (data §4). 0014 covered only the tables that existed then. The app never owns these tables and
-- has no DELETE, TRUNCATE, TRIGGER or REFERENCES on them; row triggers do not fire on TRUNCATE, so the
-- revoke is the guard.
grant select, insert, update on booking_post, booking_alert to toolaah_app;
grant select on gowa_presend_class to toolaah_app;
grant select on booking_post, booking_alert, gowa_presend_class to toolaah_ro;
revoke delete, truncate, trigger, references on booking_post, booking_alert, gowa_presend_class from toolaah_app;
revoke insert, update, delete on gowa_presend_class from toolaah_app;
revoke truncate, trigger, references on outbox, trade from toolaah_app;
