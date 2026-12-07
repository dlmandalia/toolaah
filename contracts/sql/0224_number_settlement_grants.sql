-- CR-091 (#684) M00 toolaah_app least privilege on do_number, note_number and settlement. 0014's blanket
-- grant reached only the relations that existed when it ran; 0200 created settlement and note_number and
-- 0201 created do_number after it, and neither granted anything. 0220 (CR-081) fixed note only;
-- evidence/CR-081/defects.md D3 and D4 record the 42501 on note_number and settlement. The DO pack and
-- revise (toolaah-do pg/link.rs, pg/store.rs), note issue and cancel, and settle (toolaah-notes store.rs)
-- insert and read these tables as toolaah_app.
-- UPDATE is column-level: the two burn statements (do_number in toolaah-do pg/store.rs, note_number in
-- toolaah-notes BURN) set only state, and nothing else updates either table.
-- settlement is immutable and no app path writes it, but the invoice path locks it
-- (toolaah-docs invoice::sql::SETTLEMENT_SHARE, SELECT ... FOR SHARE), and PostgreSQL's row-lock rule
-- needs UPDATE on at least one column as well as SELECT. update (id) is that one column: id is
-- generated always as identity, so an UPDATE can set it to nothing but DEFAULT.
-- No DELETE or TRUNCATE (nor REFERENCES or TRIGGER) is granted; no other role or relation, no revoke.
-- Applied by the owner or superuser, never by toolaah_app. Plain GRANT is idempotent.
grant select, insert on do_number to toolaah_app;
grant update (state) on do_number to toolaah_app;
grant select, insert on note_number to toolaah_app;
grant update (state) on note_number to toolaah_app;
grant select, insert on settlement to toolaah_app;
grant update (id) on settlement to toolaah_app;
