-- U2.46 CR-030 booking_post DB guards T1-T7 (04-lld/08-delta-v042-data.md §2, §4 (C-R3-1, L1, R2);
-- 08-delta-v042-table.md §2 edge set; FR-143, FR-145..FR-148).
-- Every function is plpgsql and security invoker, owned by the migration role. A rejection raises
-- P0001 `toolaah:<rule>` (T5 raises 23505); the app maps them to 2017 BOOKING_GUARD_TRIPPED (T6: 2015
-- BULLION_JID_PINNED). Superuser or migration bypass (session_replication_role included) is accepted
-- as ops-only (data §4). Teardown is DROP DATABASE, not DELETE.

-- T1: a booking outbox row is only the current attempt of a SENDING parent.
create function bp_outbox_attempt() returns trigger
language plpgsql security invoker as $$
declare
    p record;
begin
    select state, attempt_seq, idem_key into p
        from booking_post where id = new.booking_post_id
        for key share;
    if not found or p.state <> 'SENDING' or new.attempt_no is distinct from p.attempt_seq
            or new.idem_key is distinct from p.idem_key then
        raise exception 'toolaah:bp_attempt' using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_outbox_bp_attempt
    before insert on outbox
    for each row when (new.kind = 'booking_post') execute function bp_outbox_attempt();

-- T2: link columns are immutable; a booking row never goes back to NEW and never goes DEAD.
create function bp_outbox_no_requeue() returns trigger
language plpgsql security invoker as $$
begin
    if new.kind is distinct from old.kind or new.booking_post_id is distinct from old.booking_post_id
            or new.attempt_no is distinct from old.attempt_no or new.idem_key is distinct from old.idem_key then
        raise exception 'toolaah:bp_no_requeue' using errcode = 'P0001';
    end if;
    if new.state = old.state
            or (old.state = 'NEW' and new.state in ('CLAIMED', 'RETIRED'))
            or (old.state = 'CLAIMED' and new.state in ('DONE', 'UNKNOWN', 'FAILED_PRESEND', 'RETIRED'))
            or (old.state = 'UNKNOWN' and new.state = 'DONE') then
        return new;
    end if;
    raise exception 'toolaah:bp_no_requeue' using errcode = 'P0001';
end
$$;

create trigger trg_outbox_bp_no_requeue
    before update on outbox
    for each row when (old.kind = 'booking_post' or new.kind = 'booking_post') execute function bp_outbox_no_requeue();

-- T2 UNKNOWN->DONE parent guard (R2-1): checked at COMMIT, so the parent may be moved before or after.
create function bp_outbox_unknown_done() returns trigger
language plpgsql security invoker as $$
begin
    if not exists (select 1 from booking_post where id = new.booking_post_id and state in ('POSTED', 'ACKED')) then
        raise exception 'toolaah:bp_unknown_done' using errcode = 'P0001';
    end if;
    return null;
end
$$;

-- C-R3-T2 (b): deferred, order-independent; prior-txn POSTED/ACKED cleanup allowed; parent still SENDING rejected at COMMIT.
create constraint trigger trg_outbox_bp_unknown_done
    after update on outbox
    deferrable initially deferred
    for each row when (old.state = 'UNKNOWN' and new.state = 'DONE' and new.kind = 'booking_post')
    execute function bp_outbox_unknown_done();

-- T3: table §2 edge set, version + 1 on every update, POSTED/DROPPED final, attempt and identity rules.
create function bp_transition() returns trigger
language plpgsql security invoker as $$
begin
    if not ((old.state = 'SENDING' and new.state in ('SENDING', 'ACKED', 'SEND_UNKNOWN', 'POSTED', 'HELD_UNPOSTED'))
            or (old.state = 'ACKED' and new.state in ('ACKED', 'POSTED'))
            or (old.state in ('SEND_UNKNOWN', 'HELD_UNPOSTED')
                and new.state in ('SENDING', 'ACKED', 'POSTED', 'DROPPED'))) then
        raise exception 'toolaah:bp_edge' using errcode = 'P0001';
    end if;
    if new.version is distinct from old.version + 1
            or new.attempt_seq < old.attempt_seq
            or (new.auto_attempts < old.auto_attempts
                and (new.auto_attempts <> 0 or new.manual_resends is distinct from old.manual_resends + 1))
            or new.dup_key is distinct from old.dup_key or new.trade_day is distinct from old.trade_day
            or new.payload_sha256 is distinct from old.payload_sha256 or new.idem_key is distinct from old.idem_key
            or (new.dup_seq is distinct from old.dup_seq
                and not (old.state = 'ACKED' and new.state = 'ACKED' and new.dup_seq = old.dup_seq + 1)) then
        raise exception 'toolaah:bp_edge' using errcode = 'P0001';
    end if;
    -- R3-3: a missing or foreign ack target is rejected now; the deferred FK is the COMMIT backstop.
    if new.ack_outbox_id is not null
            and not exists (select 1 from outbox where id = new.ack_outbox_id and booking_post_id = new.id) then
        raise exception 'toolaah:bp_edge' using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_bp_transition
    before update on booking_post
    for each row execute function bp_transition();

-- T4: a trade links only to a POSTED parent of the same trade_day, and the link is never changed.
create function bp_trade_posted() returns trigger
language plpgsql security invoker as $$
begin
    if tg_op = 'UPDATE' or not exists (select 1 from booking_post
            where id = new.booking_post_id and state = 'POSTED' and trade_day = new.trade_day) then
        raise exception 'toolaah:bp_posted' using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_trade_bp_posted
    before insert on trade
    for each row when (new.booking_post_id is not null) execute function bp_trade_posted();

create trigger trg_trade_bp_posted_upd
    before update of booking_post_id on trade
    for each row execute function bp_trade_posted();

-- T5: a new booking_post may not reuse (dup_key, dup_seq) of a live trade (trade.dup_ord is dup_seq).
create function bp_dup_vs_trade() returns trigger
language plpgsql security invoker as $$
begin
    if exists (select 1 from trade where dup_key = new.dup_key and dup_ord = new.dup_seq and not void) then
        raise exception 'toolaah:bp_dup_trade' using errcode = '23505';
    end if;
    return new;
end
$$;

create trigger trg_bp_dup_vs_trade
    before insert on booking_post
    for each row execute function bp_dup_vs_trade();

-- T6: while any booking_post is live, lks_jid_allowlist keeps the pinned Bullion JID (latest
-- fr60_bullion_jid, a JSON string; none set: allow). The app locks booking_post FOR SHARE first; these
-- reads take no lock.
create function bp_setting_bullion_pin() returns trigger
language plpgsql security invoker as $$
declare
    jid jsonb;
begin
    if (tg_op = 'INSERT' and new.key <> 'lks_jid_allowlist')
            or (tg_op = 'DELETE' and old.key <> 'lks_jid_allowlist')
            or (tg_op = 'UPDATE' and new.key <> 'lks_jid_allowlist' and old.key <> 'lks_jid_allowlist') then
        return case when tg_op = 'DELETE' then old else new end;
    end if;
    select value into jid from setting where key = 'fr60_bullion_jid' order by ver desc limit 1;
    if jid is null or not exists (select 1 from booking_post where state not in ('POSTED', 'DROPPED')) then
        return case when tg_op = 'DELETE' then old else new end;
    end if;
    if tg_op = 'DELETE' or new.key <> 'lks_jid_allowlist' or not (new.value @> jid) then
        raise exception 'toolaah:bullion_pin' using errcode = 'P0001';
    end if;
    return new;
end
$$;

create trigger trg_setting_bullion_pin
    before insert or update or delete on setting
    for each row execute function bp_setting_bullion_pin();

-- T7: a booking outbox row is pruned only when terminal, older than 90 days and its parent is final;
-- a booking_post row is never deleted (R2-3, F14).
create function bp_outbox_no_del() returns trigger
language plpgsql security invoker as $$
begin
    if old.state in ('DONE', 'UNKNOWN', 'FAILED_PRESEND', 'RETIRED') and old.created_at < now() - interval '90 days'
            and exists (select 1 from booking_post where id = old.booking_post_id and state in ('POSTED', 'DROPPED')) then
        return old;
    end if;
    raise exception 'toolaah:bp_no_del' using errcode = 'P0001';
end
$$;

create trigger trg_outbox_bp_no_del
    before delete on outbox
    for each row when (old.kind = 'booking_post') execute function bp_outbox_no_del();

create function bp_no_del() returns trigger
language plpgsql security invoker as $$
begin
    raise exception 'toolaah:bp_no_del' using errcode = 'P0001';
end
$$;

create trigger trg_bp_no_del
    before delete on booking_post
    for each row execute function bp_no_del();

comment on trigger trg_outbox_bp_attempt on outbox is 'T1 toolaah:bp_attempt; app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_outbox_bp_no_requeue on outbox is 'T2 toolaah:bp_no_requeue; app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_outbox_bp_unknown_done on outbox is 'T2 (C-R3-T2 b, deferred) toolaah:bp_unknown_done; app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_bp_transition on booking_post is 'T3 toolaah:bp_edge; app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_trade_bp_posted on trade is 'T4 toolaah:bp_posted; app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_trade_bp_posted_upd on trade is 'T4 toolaah:bp_posted (UPDATE OF booking_post_id); app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_bp_dup_vs_trade on booking_post is 'T5 23505 toolaah:bp_dup_trade; app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_setting_bullion_pin on setting is 'T6 toolaah:bullion_pin; app error 2015 BULLION_JID_PINNED';
comment on trigger trg_outbox_bp_no_del on outbox is 'T7 toolaah:bp_no_del; app error 2017 BOOKING_GUARD_TRIPPED';
comment on trigger trg_bp_no_del on booking_post is 'T7 toolaah:bp_no_del; app error 2017 BOOKING_GUARD_TRIPPED';
