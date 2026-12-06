-- U2.61 checks e and f (spec Req 9e, 9f; g7b A11; guards §1 startup assertion M6, g7b A5).
-- Run by evidence/U2.61/sql/run.sh after checks d and c, so invoice_line holds the committed lines of d.

SET ROLE toolaah_app;

SELECT count(*) AS lines_total, count(*) FILTER (WHERE trade_id IS NULL AND net_id IS NULL) AS lines_unkeyed
FROM invoice_line;

-- e (A11, replaces the m10 precheck): no line without a trade or a net.
SELECT u261_assert('e', 'A11: invoice_line rows with trade_id and net_id both NULL = 0',
    (SELECT count(*) FROM invoice_line WHERE trade_id IS NULL AND net_id IS NULL) = 0
        AND (SELECT count(*) FROM invoice_line) > 0,
    (SELECT count(*) FROM invoice_line WHERE trade_id IS NULL AND net_id IS NULL) || ' of '
        || (SELECT count(*) FROM invoice_line) || ' rows, read as ' || current_user);

-- f: the startup assertion query. toolaah_app is neither superuser nor BYPASSRLS.
SELECT rolname, rolsuper, rolbypassrls, rolsuper OR rolbypassrls AS refuse_start FROM pg_roles WHERE rolname = 'toolaah_app';
SELECT u261_assert('f', 'startup role: rolsuper OR rolbypassrls is false for toolaah_app',
    (SELECT NOT (rolsuper OR rolbypassrls) FROM pg_roles WHERE rolname = 'toolaah_app'),
    'read as ' || current_user);

RESET ROLE;
