-- #972 (CR-208, ADR-052 ruling 2) M27 sheet import keys and the FR-87 old-excess notes.
-- sheet_import is the one importer (crates/toolaah-sheet src/bin/sheet_import.rs). It records one
-- sheet_import_row per imported row: the row key under its entity, the SHA-256 of the row's cells
-- and the id it created. A re-run with the same key and hash skips the row; the same key with a
-- different hash fails the whole import closed. idempotency_key (0223, REST claims) is not reused
-- and trade.source is unchanged.
-- sheet_old_excess_note holds old-sheet excess as a note only (FR-87; U1.68 D2): no quantity and
-- no money. The import always writes cleared = false; a note is cleared by hand.
-- Additive: two new tables and their grants; no existing table, check or trigger changes.
-- Applied by the owner or superuser, never by toolaah_app. No update or delete grant.

create table sheet_import_row (
    entity text not null check (entity in ('legal_entity', 'party', 'contact', 'vault', 'booking', 'old_excess')),
    row_key text not null,
    content_sha256 bytea not null check (octet_length(content_sha256) = 32),
    target_id bigint not null,
    imported_at timestamptz not null default now(),
    primary key (entity, row_key)
);

create table sheet_old_excess_note (
    id bigint generated always as identity primary key,
    row_key text not null unique,
    legal_entity text not null,
    commodity text not null,
    note_text text not null,
    cleared boolean not null default false,
    cleared_at timestamptz null
);

grant select, insert on sheet_import_row, sheet_old_excess_note to toolaah_app;
