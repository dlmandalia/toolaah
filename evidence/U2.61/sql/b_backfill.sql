-- U2.61 check b: the 0215 invoice.issued_at backfill (spec Req 9b; data §1 0215; Q-1).
-- Run by evidence/U2.61/sql/run.sh after 0215. u261_inv_before is the snapshot 00_seed.sql took before 0215.

SELECT b.invoice_no, b.status, b.version AS version_before, i.version AS version_after, b.created_at, i.issued_at
FROM u261_inv_before b JOIN invoice i ON i.id = b.id ORDER BY b.id;

SELECT u261_assert('b', 'CURRENT and SUPERSEDED rows have issued_at = created_at',
    NOT EXISTS (SELECT 1 FROM invoice WHERE status IN ('CURRENT', 'SUPERSEDED') AND issued_at IS DISTINCT FROM created_at)
        AND (SELECT count(*) FROM invoice WHERE status IN ('CURRENT', 'SUPERSEDED')) = 3,
    (SELECT string_agg(invoice_no || ' ' || status || ' issued_at=' || issued_at, ', ' ORDER BY id)
        FROM invoice WHERE status IN ('CURRENT', 'SUPERSEDED')));

SELECT u261_assert('b', 'version unchanged on every backfilled row',
    NOT EXISTS (SELECT 1 FROM u261_inv_before b JOIN invoice i ON i.id = b.id WHERE i.version <> b.version),
    (SELECT string_agg(b.invoice_no || ' v' || b.version || '->v' || i.version, ', ' ORDER BY b.id)
        FROM u261_inv_before b JOIN invoice i ON i.id = b.id));

SELECT u261_assert('b', 'RECEIVED row has issued_at NULL',
    (SELECT issued_at IS NULL FROM invoice WHERE invoice_no = 'INV-1'),
    'INV-1 RECEIVED');

SELECT u261_assert('b', 'trg_inv_transition enabled again',
    (SELECT tgenabled = 'O' FROM pg_trigger WHERE tgname = 'trg_inv_transition'),
    'pg_trigger.tgenabled = ' || (SELECT tgenabled::text FROM pg_trigger WHERE tgname = 'trg_inv_transition'));

SELECT u261_assert('b', 'trg_inv_issued_immut exists and is enabled',
    (SELECT tgenabled = 'O' FROM pg_trigger WHERE tgname = 'trg_inv_issued_immut'),
    'created after the backfill');
