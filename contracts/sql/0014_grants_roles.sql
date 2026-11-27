-- U0.5 roles and grants (04-lld/00-contracts-db-ledger.md §5).
-- Applied by a superuser or owner role, never by toolaah_app: tables stay owned by the applying role.
-- Roles get no secret here; deploy sets credentials (U2.14). An existing role is left unchanged.

do $$
begin
    if not exists (select from pg_roles where rolname = 'toolaah_app') then
        create role toolaah_app login;
    end if;
    if not exists (select from pg_roles where rolname = 'toolaah_ro') then
        create role toolaah_ro login;
    end if;
    if not exists (select from pg_roles where rolname = 'toolaah_ops') then
        create role toolaah_ops login;
    end if;
    if not exists (select from pg_roles where rolname = 'replicator') then
        create role replicator login replication;
    end if;
end
$$;

-- App: DML minus DELETE on every table and view so far; event is INSERT and SELECT only.
grant select, insert, update on all tables in schema public to toolaah_app;
revoke update on event from toolaah_app;

grant select on all tables in schema public to toolaah_ro;

-- Ops: prunes outbox and msg_claim only.
grant select, delete on outbox, msg_claim to toolaah_ops;
