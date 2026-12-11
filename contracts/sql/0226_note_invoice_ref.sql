-- CR-116 M38 note stored invoice ref (FR-153; ADR-038 addendum A1; 04-lld/09-delta-v048-txn.md §3,
-- 09-delta-v048-data.md T5/T5b; evidence/U2.52/defects.md D1).
-- The invoice confirm adjust step locks "the ISSUED DNs by their stored ref, not all DNs on the booking"
-- (toolaah-notes invoice_adjust NOTE_LOCK_BY_REF, invoice_id = old invoice). invoice_id is the invoice the
-- note was raised against. Additive only: nullable, no backfill; a note with a NULL ref is never locked or
-- adjusted. Nothing stamps it yet (DN-issue ref stamp is a follow-up CR). No grant: 0220 grants select,
-- insert, update on note at table level. Applied by the owner or superuser like every contracts/sql file.
alter table note add column invoice_id bigint null references invoice (id);
create index note_invoice_id_idx on note (invoice_id) where invoice_id is not null;
