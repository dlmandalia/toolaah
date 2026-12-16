-- CR-167 (D-647, D-631): Settings `default_issuer` for the notes e2e suite.
-- Core reads `default_issuer` only when it wires up (no built-in issuer), and
-- the protected stack seed `tests/site/seed.sql` does not set it. Applied by
-- the suite itself (`api::seed_steps`, once per process) right after
-- `notes/seed.sql`, so an issuer exists. The value is the lowest issuer id as
-- a JSON string of digits. Nothing is added when any `default_issuer` row
-- exists (never overwritten, no new version) or when there is no issuer.
-- `returning` prints the issuer id only when a row was added; the suite then
-- restarts core, bridge and AI adapter so core reads the new setting.
insert into setting (key, ver, value, set_by)
select 'default_issuer', 1, to_jsonb(min(id)::text), 'system'
from issuer
where not exists (select 1 from setting where key = 'default_issuer')
having min(id) is not null
returning value #>> '{}';
