-- U2.39 CR-029 outbound send gate on outbox, and its settings (04-lld/06-delta-v032-data.md §3;
-- 04-lld/06-delta-v032-txn.md §2, §4; ADR-021; FR-132, FR-133, FR-135).
-- Additive: 0012_outbox.sql is unchanged. Per data §3 this file widens the outbox state check
-- (drop and re-add outbox_state_check) with HELD_GATED and HELD_EXPIRED.

-- Gate columns, all nullable with no default. Producers insert dest_class as NULL; the handoff
-- overwrites it from its own allowlist classification (G4). party_id has no foreign key.
alter table outbox
    add column party_id bigint,
    add column gate_version int,
    add column dest_class text check (dest_class in ('lks_group', 'wa_jid', 'email', 'vault', 'internal')),
    add column held_at timestamptz;

-- CLAIMED is HANDED + lease. HELD_* rows do not increment attempts and cannot go DEAD (V10).
alter table outbox drop constraint outbox_state_check;
alter table outbox add constraint outbox_state_check
    check (state in ('NEW', 'CLAIMED', 'DONE', 'DEAD', 'HELD_GATED', 'HELD_EXPIRED'));

-- V4: a CLAIMED row with a gated dest_class carries the gate_version stamped at handoff.
-- A NULL dest_class (not yet written by the handoff) passes.
alter table outbox add constraint outbox_v4_gated_claim
    check (state <> 'CLAIMED' or dest_class is null or dest_class in ('lks_group', 'internal')
        or gate_version is not null);

create index outbox_held_party_ix on outbox (party_id) where state = 'HELD_GATED';
create index outbox_held_at_ix on outbox (held_at) where state = 'HELD_GATED';

-- Outbound settings seeds. outbound_gate starts CLOSED; open/close bumps gate_version (G7).
-- A lks_jid_allowlist write bumps allowlist_version (G5). payable_wording is the FR-131 default.
insert into setting (key, ver, value, set_by) values
    ('outbound_gate', 1, '{"state": "CLOSED", "gate_version": 1}', 'system'),
    ('payable_wording', 1, '"*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*"', 'system'),
    ('product_list', 1, '["SILVER", "GOLD"]', 'system'),
    ('lks_jid_allowlist', 1, '[]', 'system'),
    ('allowlist_version', 1, '1', 'system'),
    ('outbox.trading_day_end', 1, '"00:00"', 'system')
on conflict (key, ver) do nothing;

-- outbox.trading_day_end is HH:MM, 00:00-23:59, always IST (FR-135). The expiry job reads it on
-- each run; no time is hardcoded. No other key is limited here.
alter table setting add constraint setting_trading_day_end_hhmm
    check (key <> 'outbox.trading_day_end'
        or (jsonb_typeof(value) = 'string' and value #>> '{}' ~ '^([01][0-9]|2[0-3]):[0-5][0-9]$'));
