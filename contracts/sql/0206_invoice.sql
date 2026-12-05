-- U2.50 CR-032 invoice, invoice_adjust, invoice_bind_prompt and note ADJUSTED
-- (04-lld/09-delta-v048-data.md §1; 09-delta-v048-txn.md §1-§3, §6; FR-152..FR-156).
-- Additive: 0200_note.sql is unchanged. The guards T1-T5b and the grants are in
-- 0208_invoice_query_guards.sql. Applied by the migration role, which owns every table here (data §4).

-- fy is from the Clock (document date, else today_ist) and frozen. version is the CAS counter (T1).
create table invoice (
    id bigint generated always as identity primary key,
    issuer_id bigint not null,
    invoice_no text not null,
    fy text not null,
    status text not null check (status in ('RECEIVED', 'CURRENT', 'SUPERSEDED')),
    is_current boolean not null,
    party_id bigint,
    booking_id bigint,
    do_id bigint,
    chain_root_id bigint,
    superseded_by_id bigint,
    document_date date,
    payload jsonb,
    version int not null default 1,
    created_at timestamptz not null default now(),
    supersedes_id bigint references invoice (id),
    constraint invoice_is_current_check check (is_current = (status = 'CURRENT')),
    -- R3-1: a CURRENT invoice names its party and a booking or a DO (app error 2020).
    constraint invoice_current_keys_check
        check (not is_current or (party_id is not null and (booking_id is not null or do_id is not null))),
    -- M7: no self-reference; longer cycles are T2c.
    constraint invoice_supersedes_self_check check (supersedes_id is distinct from id),
    unique (issuer_id, invoice_no, fy)
);

create unique index uq_inv_supersedes on invoice (supersedes_id) where supersedes_id is not null;
create unique index uq_inv_chain on invoice (chain_root_id) where is_current;
create unique index uq_inv_live_booking on invoice (party_id, booking_id) where is_current and booking_id is not null;
create unique index uq_inv_live_do on invoice (party_id, do_id) where is_current and do_id is not null;

-- Append-only (T4): posted amounts are never rewritten; delta_paise = new invoice net - old invoice net.
create table invoice_adjust (
    id bigint generated always as identity primary key,
    old_invoice_id bigint not null references invoice (id),
    new_invoice_id bigint not null references invoice (id),
    delta_paise bigint not null,
    actor text,
    at timestamptz,
    unique (old_invoice_id, new_invoice_id)
);

-- M6, FR-156: a duplicate prompt for the same pair returns the same token (NFR-17).
create table invoice_bind_prompt (
    token text primary key,
    old_invoice_id bigint not null,
    new_invoice_id bigint not null,
    at timestamptz,
    unique (old_invoice_id, new_invoice_id)
);

-- Widen the note status CHECK without editing 0200: same values plus ADJUSTED (T5: ISSUED -> ADJUSTED).
alter table note drop constraint note_status_check;
alter table note add constraint note_status_check
    check (status in ('ISSUED', 'SUPERSEDED', 'CANCELLED', 'ADJUSTED'));
alter table note add column adjusted_in_invoice_id bigint references invoice (id);
