-- U2.50 CR-032 invoice and query_escalate DB guards T1-T9 + T2c, grants and revokes
-- (04-lld/09-delta-v048-data.md §2, §4; 09-delta-v048-txn.md §3-§5, §7; FR-60, FR-151..FR-154).
-- Every function is plpgsql and security invoker, owned by the migration role. A rejection raises P0001
-- `toolaah:<rule>`; the app maps T1-T3 to 2020 INVOICE_CHECK, the T6 pin to 2022 DEST_JID_PINNED and the
-- rest to 2024 INVOICE_QUERY_GUARD_TRIPPED. Superuser or session_replication_role=replica bypass is accepted
-- as ops-only (data §4). Teardown is DROP DATABASE, not DELETE.

-- T1: RECEIVED -> CURRENT and CURRENT -> SUPERSEDED only, version + 1 on every update, identity and date
-- immutable, chain_root_id immutable once set, supersedes_id set once. SUPERSEDED is final: no update at all.
create function inv_transition() returns trigger
language plpgsql security invoker as $$
begin
    if not ((old.status = 'RECEIVED' and new.status in ('RECEIVED', 'CURRENT'))
            or (old.status = 'CURRENT' and new.status in ('CURRENT', 'SUPERSEDED'))) then
        raise exception 'toolaah:inv_transition' using errcode = 'P0001';
    end if;
    if new.version is distinct from old.version + 1
            or new.issuer_id is distinct from old.issuer_id or new.invoice_no is distinct from old.invoice_no
            or new.fy is distinct from old.fy or new.document_date is distinct from old.document_date
            or (old.chain_root_id is not null and new.chain_root_id is distinct from old.chain_root_id)
            or (old.supersedes_id is not null and new.supersedes_id is distinct from old.supersedes_id) then
        raise exception 'toolaah:inv_transition' using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_inv_transition
    before update on invoice
    for each row execute function inv_transition();

-- T2: the invoice a CURRENT row supersedes is SUPERSEDED once the txn ends.
create function inv_current_parent() returns trigger
language plpgsql security invoker as $$
begin
    if not exists (select 1 from invoice where id = new.supersedes_id and status = 'SUPERSEDED') then
        raise exception 'toolaah:inv_current_parent' using errcode = 'P0001';
    end if;
    return null;
end
$$;

-- C-R3-T2: deferred, order-independent; checked at COMMIT, so the old row may be moved before or after.
create constraint trigger trg_inv_current_parent
    after update on invoice
    deferrable initially deferred
    for each row when (new.status = 'CURRENT' and new.supersedes_id is not null)
    execute function inv_current_parent();

-- T2c: following supersedes_id from this row never comes back to it (the self-reference is the CHECK).
create function inv_no_cycle() returns trigger
language plpgsql security invoker as $$
declare
    cur bigint := new.supersedes_id;
    seen bigint[] := array[new.id];
begin
    while cur is not null loop
        if cur = new.id then
            raise exception 'toolaah:inv_no_cycle' using errcode = 'P0001';
        end if;
        exit when cur = any (seen);
        seen := seen || cur;
        select supersedes_id into cur from invoice where id = cur;
    end loop;
    return null;
end
$$;

-- C-R3-T2: deferred, order-independent; checked at COMMIT, after every link of the txn is written.
create constraint trigger trg_inv_no_cycle
    after insert or update on invoice
    deferrable initially deferred
    for each row when (new.supersedes_id is not null)
    execute function inv_no_cycle();

-- T3: an invoice is never deleted (teardown is DROP DATABASE).
create function inv_no_del() returns trigger
language plpgsql security invoker as $$
begin
    raise exception 'toolaah:inv_no_del' using errcode = 'P0001';
end
$$;

create trigger trg_inv_no_del
    before delete on invoice
    for each row execute function inv_no_del();

-- T4: invoice_adjust is append-only; posted amounts are never rewritten (FR-154).
create function adjust_append() returns trigger
language plpgsql security invoker as $$
begin
    raise exception 'toolaah:adjust_append' using errcode = 'P0001';
end
$$;

create trigger trg_adjust_append
    before update or delete on invoice_adjust
    for each row execute function adjust_append();

-- T5: ADJUSTED is reached only from ISSUED and is final; adjusted_in_invoice_id is set once, must name an
-- existing invoice, and an ADJUSTED row must carry it. The merged ISSUED -> SUPERSEDED edit/cancel edge
-- (05-delta-v027-notes.md G11) is left as it is.
create function note_adjusted() returns trigger
language plpgsql security invoker as $$
begin
    if (new.status = 'ADJUSTED' and old.status not in ('ISSUED', 'ADJUSTED'))
            or (old.status = 'ADJUSTED' and new.status <> 'ADJUSTED')
            or (new.status = 'ADJUSTED' and new.adjusted_in_invoice_id is null)
            or (old.adjusted_in_invoice_id is not null
                and new.adjusted_in_invoice_id is distinct from old.adjusted_in_invoice_id)
            or (new.adjusted_in_invoice_id is distinct from old.adjusted_in_invoice_id
                and not exists (select 1 from invoice where id = new.adjusted_in_invoice_id)) then
        raise exception 'toolaah:note_adjusted' using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_note_adjusted
    before update on note
    for each row execute function note_adjusted();

-- T5b: the stored ref links the adjust of the old invoice: an invoice_adjust row names it as new_invoice_id.
create function note_adj_ref() returns trigger
language plpgsql security invoker as $$
begin
    if not exists (select 1 from invoice_adjust where new_invoice_id = new.adjusted_in_invoice_id) then
        raise exception 'toolaah:note_adj_ref' using errcode = 'P0001';
    end if;
    return null;
end
$$;

-- C-R3-T2: deferred, order-independent; checked at COMMIT, so the DN may be updated before the adjust INSERT.
create constraint trigger trg_note_adj_ref
    after update on note
    deferrable initially deferred
    for each row when (new.status = 'ADJUSTED')
    execute function note_adj_ref();

-- T6: an INSERT starts at allowlist_version 1, an UPDATE bumps it by 1 and keeps the jid. While any
-- booking_post is live, the FR-60 Bullion JID (latest fr60_bullion_jid, a JSON string; none set: allow) is
-- not deleted and its class is not changed. The app locks the live rows FOR SHARE first (txn §7).
create function dest_jid_pin() returns trigger
language plpgsql security invoker as $$
declare
    bullion text;
begin
    if tg_op = 'INSERT' then
        if new.allowlist_version <> 1 then
            raise exception 'toolaah:dest_jid_version' using errcode = 'P0001';
        end if;
        return new;
    end if;
    if tg_op = 'UPDATE' and (new.jid is distinct from old.jid
            or new.allowlist_version is distinct from old.allowlist_version + 1) then
        raise exception 'toolaah:dest_jid_version' using errcode = 'P0001';
    end if;
    if tg_op = 'DELETE' or new.class is distinct from old.class then
        select value #>> '{}' into bullion from setting where key = 'fr60_bullion_jid' order by ver desc limit 1;
        if old.jid = bullion and exists (select 1 from booking_post where state not in ('POSTED', 'DROPPED')) then
            raise exception 'toolaah:dest_jid_pin' using errcode = 'P0001';
        end if;
    end if;
    return case when tg_op = 'DELETE' then old else new end;
end
$$;

create trigger trg_dest_jid_pin
    before insert or update or delete on dest_jid
    for each row execute function dest_jid_pin();

-- T7: query_escalate edges NEW -> CLAIMED, CLAIMED -> DONE | UNKNOWN | FAILED_PRESEND | HELD and
-- UNKNOWN -> DONE (late ack) only; never back to NEW, never DEAD, no NEW -> UNKNOWN | HELD (M2). kind,
-- ask_id and dest_class are immutable, dest_jid once set. Same-state updates of other columns pass.
create function outbox_qe() returns trigger
language plpgsql security invoker as $$
begin
    if new.kind is distinct from old.kind or new.ask_id is distinct from old.ask_id
            or new.dest_class is distinct from old.dest_class
            or (old.dest_jid is not null and new.dest_jid is distinct from old.dest_jid) then
        raise exception 'toolaah:outbox_qe' using errcode = 'P0001';
    end if;
    if new.state = old.state
            or (old.state = 'NEW' and new.state = 'CLAIMED')
            or (old.state = 'CLAIMED' and new.state in ('DONE', 'UNKNOWN', 'FAILED_PRESEND', 'HELD'))
            or (old.state = 'UNKNOWN' and new.state = 'DONE') then
        return new;
    end if;
    raise exception 'toolaah:outbox_qe' using errcode = 'P0001';
end
$$;

create trigger trg_outbox_qe
    before update on outbox
    for each row when (old.kind = 'query_escalate' or new.kind = 'query_escalate') execute function outbox_qe();

-- T8: a query_escalate row is pruned only when terminal, older than 90 days and with no live lease.
create function outbox_qe_del() returns trigger
language plpgsql security invoker as $$
begin
    if old.state in ('DONE', 'UNKNOWN', 'FAILED_PRESEND', 'HELD') and old.created_at < now() - interval '90 days'
            and (old.claim_until is null or old.claim_until < clock_timestamp()) then
        return old;
    end if;
    raise exception 'toolaah:outbox_qe_del' using errcode = 'P0001';
end
$$;

create trigger trg_outbox_qe_del
    before delete on outbox
    for each row when (old.kind = 'query_escalate') execute function outbox_qe_del();

-- T9 (M1, FR-151): the ask of a query_escalate row has its banner and is ESCALATED. A later txn cannot
-- supply a banner the first COMMIT lacked.
create function qe_banner() returns trigger
language plpgsql security invoker as $$
begin
    if not exists (select 1 from banner b join ask a on a.id = b.ask_id
            where b.ask_id = new.ask_id and a.state = 'ESCALATED') then
        raise exception 'toolaah:qe_banner' using errcode = 'P0001';
    end if;
    return null;
end
$$;

-- C-R3-T2: deferred, order-independent; checked at COMMIT, so the banner may be inserted before or after.
create constraint trigger trg_qe_banner
    after insert or update on outbox
    deferrable initially deferred
    for each row when (new.kind = 'query_escalate')
    execute function qe_banner();

comment on trigger trg_inv_transition on invoice is 'T1 toolaah:inv_transition; app error 2020 INVOICE_CHECK';
comment on trigger trg_inv_current_parent on invoice is 'T2 (C-R3-T2, deferred) toolaah:inv_current_parent; app error 2020 INVOICE_CHECK';
comment on trigger trg_inv_no_cycle on invoice is 'T2c (C-R3-T2, deferred) toolaah:inv_no_cycle; app error 2020 INVOICE_CHECK';
comment on trigger trg_inv_no_del on invoice is 'T3 toolaah:inv_no_del; app error 2020 INVOICE_CHECK';
comment on trigger trg_adjust_append on invoice_adjust is 'T4 toolaah:adjust_append; app error 2024 INVOICE_QUERY_GUARD_TRIPPED';
comment on trigger trg_note_adjusted on note is 'T5 toolaah:note_adjusted; app error 2024 INVOICE_QUERY_GUARD_TRIPPED';
comment on trigger trg_note_adj_ref on note is 'T5b (C-R3-T2, deferred) toolaah:note_adj_ref; app error 2024 INVOICE_QUERY_GUARD_TRIPPED';
comment on trigger trg_dest_jid_pin on dest_jid is 'T6 toolaah:dest_jid_pin (app error 2022 DEST_JID_PINNED), toolaah:dest_jid_version (2024)';
comment on trigger trg_outbox_qe on outbox is 'T7 toolaah:outbox_qe; app error 2024 INVOICE_QUERY_GUARD_TRIPPED';
comment on trigger trg_outbox_qe_del on outbox is 'T8 toolaah:outbox_qe_del; app error 2024 INVOICE_QUERY_GUARD_TRIPPED';
comment on trigger trg_qe_banner on outbox is 'T9 (C-R3-T2, deferred) toolaah:qe_banner; app error 2024 INVOICE_QUERY_GUARD_TRIPPED';

-- Grants (data §4). 0014 covered only the tables that existed then. The app never owns these tables and
-- has no DELETE, TRUNCATE, TRIGGER or REFERENCES on them; row triggers do not fire on TRUNCATE, so the
-- revoke is the guard. gowa_presend_class stays SELECT-only for the app (0204).
grant select, insert, update on invoice, dest_jid to toolaah_app;
grant select, insert on invoice_adjust, invoice_bind_prompt, banner to toolaah_app;
grant select on invoice, invoice_adjust, invoice_bind_prompt, dest_jid, banner to toolaah_ro;
revoke truncate, trigger, references on invoice, invoice_adjust, invoice_bind_prompt, dest_jid, banner, outbox, note
    from toolaah_app, public;
revoke delete on invoice, banner, dest_jid from toolaah_app, public;
