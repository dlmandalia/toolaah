-- CR-043 M38 note.settlement_id nullable (04-lld/10-delta-v053-txn.md m8): a short-settle note
-- has no settlement row. Additive: 0200_note.sql is unchanged. The settlement FK and the partial
-- unique index note_settlement_issued_uq stay; PostgreSQL treats NULLs as distinct there.
alter table note alter column settlement_id drop not null;
