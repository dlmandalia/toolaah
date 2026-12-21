-- #954 (CR-201 defect (a), evidence/CR-201/defects.md) M05 toolaah_app write grants on party_contact
-- and party_send_switch. 0014's blanket grant reached only the relations that existed when it ran;
-- 0202 created both tables after it and granted nothing, 0219 (CR-072) granted SELECT only and 0228
-- (CR-200) UPDATE on party_send_switch only, so every contact write failed 42501.
-- The grants serve the store statements and nothing more: toolaah-party pg/contacts.rs INSERT_CONTACT
-- (insert), UPDATE_NICKNAME (update of nickname only, so UPDATE is column-level) and DELETE_CONTACT
-- (delete); pg/send_switch.rs INSERT_SWITCH (insert) and UPDATE_SWITCH (update of send_on, version).
-- UPDATE on party_send_switch repeats 0228 (idempotent) so this file states the full write set.
-- No sequence grant: party_contact.id is generated always as identity, and an identity default is
-- not checked against sequence privileges.
-- DELETE on party_contact is a deliberate exception to the no-DELETE rule
-- (04-lld/00-contracts-db-domain.md §1): contacts are hard-deleted by
-- DELETE /v1/parties/{id}/contacts (04-lld/06-delta-v032-data.md). No DELETE on party_send_switch.
-- No other role, no revoke. Applied by the owner or superuser, never by toolaah_app. Plain GRANT is
-- idempotent.
grant insert, delete on party_contact to toolaah_app;
grant update (nickname) on party_contact to toolaah_app;
grant insert, update on party_send_switch to toolaah_app;
