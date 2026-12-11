-- CR-081 (#645) M38 toolaah_app least privilege on note. 0014's blanket grant reached only the relations
-- that existed when it ran; 0200 created note after it and granted nothing, and 0208 only revokes
-- (truncate, trigger, references). The invoice adjust path locks note FOR UPDATE and updates it, and the
-- note store and net-note writers insert into it. Additive: SELECT, INSERT, UPDATE only; no DELETE, no
-- other role or relation, no revoke. Applied by the owner or superuser, never by toolaah_app. Plain GRANT
-- is idempotent.
grant select, insert, update on note to toolaah_app;
