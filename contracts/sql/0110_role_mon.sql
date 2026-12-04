-- U2.14 monitor role (04-lld/02-w2-standby.md §1; 03-hld-deploy.md §2; M2, M3).
-- Applied by a superuser after 0014. toolaah_mon is core's one dedicated non-pool connection for the
-- ack gate and quorum probe: pg_monitor only, no table privileges.
-- Roles get no secret here; deploy sets credentials. An existing role is left unchanged. Safe to re-run.

do $$
begin
    if not exists (select from pg_roles where rolname = 'toolaah_mon') then
        create role toolaah_mon login;
    end if;
end
$$;

grant pg_monitor to toolaah_mon;

-- Neither role's statements are cut off by a server-side timeout (M2, M3).
alter role toolaah_app set statement_timeout = 0;
alter role toolaah_mon set statement_timeout = 0;
