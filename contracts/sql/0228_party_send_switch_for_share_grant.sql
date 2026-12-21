-- CR-200 (#946) D2 toolaah_app UPDATE grant on party_send_switch: PgHandoffStore::read_gate's
-- SHARE_SWITCH takes a FOR SHARE row lock, and PostgreSQL needs UPDATE (or DELETE/TRUNCATE) for a
-- row-lock clause, so with 0219's SELECT only it failed 42501 (evidence/CR-072/defects.md D2).
-- Additive: UPDATE only, no other role, no revoke. Applied by the owner or superuser, never by
-- toolaah_app. Plain GRANT is idempotent.
grant update on party_send_switch to toolaah_app;
