-- U2.37 CR-028: DO numbers with -Rn revisions and burn (04-lld/05-delta-v027-notes.md §5, ADR-020 §2, ADR-016).
-- Same rule as CN/DN note_number: rev 0 -> n, rev k -> n-Rk; a burned n is never reused. M16 consumer: U2.38 (G8).

create table do_number (
    id bigint generated always as identity primary key,
    series_id bigint not null references series (id),
    n int not null,
    rev smallint not null default 0,
    state text not null check (state in ('ISSUED', 'BURNED')),
    doc_version_id bigint references doc_version (id),
    unique (series_id, n, rev)
);
