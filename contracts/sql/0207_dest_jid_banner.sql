-- U2.50 CR-032 dest_jid, banner, ask ESCALATED and the query_escalate / invoice_sheet_mirror outbox columns
-- (04-lld/09-delta-v048-data.md §1; 09-delta-v048-api.md §1; 09-delta-v048-txn.md §4, §5, §7; FR-60, FR-150,
-- FR-151). Additive: 0005_ask.sql, 0012_outbox.sql, 0203_outbox_gate.sql and 0204_booking_post.sql are
-- unchanged. Each widened CHECK is dropped and re-added as a superset of the merged values. The guards T6-T9
-- and the grants are in 0208_invoice_query_guards.sql.

-- R2-2: one class per JID; every write bumps allowlist_version, and an INSERT starts at 1 (M7, T6).
create table dest_jid (
    jid text primary key,
    class text not null check (class in ('lks_group', 'dipen_admin')),
    allowlist_version int not null check (allowlist_version >= 1)
);

-- FR-151 guaranteed channel: the escalate txn must insert it (T9 checks at COMMIT).
create table banner (
    ask_id bigint primary key references ask (id),
    at timestamptz not null,
    actor text not null
);

-- 0005 values plus ESCALATED (escalate CAS OPEN -> ESCALATED).
alter table ask drop constraint ask_state_check;
alter table ask add constraint ask_state_check check (state in ('OPEN', 'ANSWERED', 'EXPIRED', 'ESCALATED'));

-- dest_class exists since 0203 and created_at since 0204; if not exists keeps both as they are.
-- dest_jid is stamped by the CLAIM UPDATE (R2-1); allowlist_version is stamped there too, not gate_version (M3).
alter table outbox
    add column if not exists ask_id bigint,
    add column if not exists dest_class text,
    add column if not exists dest_jid text,
    add column if not exists allowlist_version int,
    add column if not exists created_at timestamptz not null default now();

-- Supersets of the 0204 sets (which 0204 says a later widening must start from) and of 0203's dest_class.
alter table outbox drop constraint outbox_state_check;
alter table outbox add constraint outbox_state_check
    check (state in ('NEW', 'CLAIMED', 'DONE', 'DEAD', 'HELD_GATED', 'HELD_EXPIRED', 'UNKNOWN', 'FAILED_PRESEND', 'RETIRED',
        'HELD'));
alter table outbox drop constraint outbox_kind_check;
alter table outbox add constraint outbox_kind_check
    check (kind in ('wa_reply', 'wa_react', 'wa_file', 'holding', 'render', 'reallot', 'vault_deliver', 'sheet_mirror',
        'digest', 'reminder', 'booking_post', 'query_escalate', 'invoice_sheet_mirror'));
alter table outbox drop constraint outbox_dest_class_check;
alter table outbox add constraint outbox_dest_class_check
    check (dest_class in ('lks_group', 'wa_jid', 'email', 'vault', 'internal', 'dipen_admin'));

-- 0203 V4, unchanged for every other kind. query_escalate is exempt: its handoff stamps allowlist_version,
-- not gate_version (api §1, M3), and outbox_qe_claimed_check below covers it.
alter table outbox drop constraint outbox_v4_gated_claim;
alter table outbox add constraint outbox_v4_gated_claim
    check (kind = 'query_escalate' or state <> 'CLAIMED' or dest_class is null or dest_class in ('lks_group', 'internal')
        or gate_version is not null);

alter table outbox add constraint outbox_inv_sheet_idem_check
    check (kind <> 'invoice_sheet_mirror' or idem_key is not null);
alter table outbox add constraint outbox_qe_dest_check
    check (kind <> 'query_escalate' or (ask_id is not null and dest_class = 'dipen_admin'));
alter table outbox add constraint outbox_qe_no_dead_check
    check (kind <> 'query_escalate' or state <> 'DEAD');
-- Immediate: the one NEW -> CLAIMED UPDATE must carry both stamps (R2-1). Enqueue leaves both NULL.
alter table outbox add constraint outbox_qe_claimed_check
    check (kind <> 'query_escalate' or state <> 'CLAIMED' or (allowlist_version is not null and claim_until is not null));

-- G4 R2-2: key = the confirm/adjust pair (old_invoice_id, new_invoice_id).
create unique index uq_outbox_inv_sheet on outbox (idem_key) where kind = 'invoice_sheet_mirror';
create unique index uq_outbox_qe_live on outbox (ask_id) where kind = 'query_escalate' and state in ('NEW', 'CLAIMED');

-- FR-60: the Bullion JID (latest fr60_bullion_jid setting, a JSON string) is the LKS booking group. The
-- value depends on the deployment; with no such setting nothing is seeded.
insert into dest_jid (jid, class, allowlist_version)
select value #>> '{}', 'lks_group', 1
from (select value from setting where key = 'fr60_bullion_jid' order by ver desc limit 1) s
where jsonb_typeof(value) = 'string'
on conflict (jid) do nothing;
