-- CR-072 (#618) M00 toolaah_app read grants for U3.31 (#405): R4 reads v_trade_position and R6's
-- report path reads party_contact (party_ids_for_number). 0014 grants covered only the relations that
-- existed when it ran; 0105 and 0202 added none. Additive: SELECT only, no other role, no revoke.
-- Applied by the owner or superuser, never by toolaah_app. Plain GRANT is idempotent.
grant select on v_trade_position to toolaah_app;
grant select on party_contact to toolaah_app;
grant select on party_send_switch to toolaah_app;
