-- CR-086 DO collector: the collector of each DO from the party's authority letter for that DO
-- (ADR-026; 04-lld/12-delta-v061-data.md do_collector).
-- One row per DO, keyed by the DO's doc row, written by the pack txn after the invoice stamp, only after
-- the DO checks (rule 9 collector_mismatch) pass. It holds the letter's collector name, the last 4 Aadhaar
-- digits (never more) and the letter reference. The app only reads and inserts.

BEGIN;

CREATE TABLE do_collector (
    doc_id bigint PRIMARY KEY REFERENCES doc (id),
    collector_name text NOT NULL,
    aadhaar_last4 char(4) NOT NULL CHECK (aadhaar_last4 ~ '^[0-9]{4}$'),
    letter_ref text NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now()
);

-- Grants (0221 invoice_bar pattern): the app only reads and inserts collector rows.
GRANT SELECT, INSERT ON do_collector TO toolaah_app;
GRANT SELECT ON do_collector TO toolaah_ro;
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER, REFERENCES ON do_collector FROM toolaah_app, public;

COMMIT;
