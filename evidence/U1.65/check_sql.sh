#!/usr/bin/env bash
# U1.65 check: applies every contracts/sql migration in order to a throwaway PostgreSQL 16
# database, loads the AT-FR-33-a fixture of crates/toolaah-read/tests/views/main.rs and checks
# v_dashboard_party_period and v_pending return the rows the Rust tests expect.
#
# Usage: bash evidence/U1.65/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U1.65/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u165_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"

base="${SU_URL%%\?*}"
query="${SU_URL#"$base"}"
if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
  echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
  exit 2
fi
CHECK_URL="${base%/*}/$CHECK_DB$query"

admin() { psql -X -d "$SU_URL" -q -v ON_ERROR_STOP=1 -c "set client_min_messages = warning" -c "$1"; }

# Runs each argument as one statement in a single session on the check db.
run_sql() {
  local args=() s
  for s in "$@"; do args+=(-c "$s"); done
  psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=sqlstate "${args[@]}" 2>&1
}

# expect_value <expected output> <sql>...
expect_value() {
  local expected=$1 out
  shift
  out=$(run_sql "$@") || return 1
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out]" >&2; return 1; }
}

# The AT-FR-33-a fixture (tests/views/main.rs `fixture()`): trades 1-6, delivered qty as RELEASED bars.
FIXTURE=(
  "insert into legal_entity (id, name, gstin) overriding system value values (1, 'Own', '24AAAAA0000A1Z5')"
  "insert into party (id, code, display_name, legal_entity_id) overriding system value
     values (1, 'P1', 'Party 1', 1), (2, 'P2', 'Party 2', 1)"
  "insert into trade (id, side, trade_type, pricing_type, counterparty_id, commodity_id, qty,
       gst_incl_price_paise, tax_profile, promised_date, price_state, serial, ref, void, source, trade_day)
     overriding system value values
     (1, 'buy',  'OUTRIGHT', 'OUTRIGHT', 1, 1, 100000, 7000000, '{}', '2026-10-10', 'OPEN_PRICED',   1, 'B-1', false, 'ui', '2026-10-03'),
     (2, 'sell', 'OUTRIGHT', 'OUTRIGHT', 1, 1,  40000, 7100000, '{}', null,         'OPEN_PRICED',   1, 'S-1', false, 'ui', '2026-10-07'),
     (3, 'buy',  'OUTRIGHT', 'OUTRIGHT', 1, 1,  50000, 7000000, '{}', null,         'OPEN_PRICED',   2, 'B-2', true,  'ui', '2026-10-09'),
     (4, 'buy',  'OUTRIGHT', 'FIXED_MCX', 1, 1, 10000, null,    '{}', null,         'OPEN_UNPRICED', 3, 'B-3', false, 'ui', '2026-10-15'),
     (5, 'sell', 'OUTRIGHT', 'OUTRIGHT', 2, 1,  25000, 7000001, '{}', null,         'OPEN_PRICED',   2, 'S-2', false, 'ui', '2026-10-20'),
     (6, 'buy',  'OUTRIGHT', 'OUTRIGHT', 1, 1,  30000, 7000000, '{}', null,         'OPEN_PRICED',   4, 'B-4', false, 'ui', '2026-11-02')"
  "insert into receipt (id, trade_id, received_at) overriding system value values (1, 1, now())"
  "insert into bar (id, commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id)
     overriding system value values
     (1, 1, 'L1', 1, 30000, 1, 'Brand', 1),
     (2, 1, 'L1', 2, 40000, 1, 'Brand', 1),
     (3, 1, 'L1', 3, 10000, 1, 'Brand', 1)"
  "insert into allocation (bar_id, trade_id, state, delivery_date) values
     (1, 1, 'RELEASED', '2026-10-11'),
     (2, 2, 'RELEASED', '2026-10-11'),
     (3, 6, 'RELEASED', '2026-11-05')"
)

# ---- checks -----------------------------------------------------------------

check_apply() {
  local f n=0
  for f in "$SQL_DIR"/[0-9][0-9][0-9][0-9]_*.sql; do
    psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null 2>&1 \
      || { echo "  $(basename "$f") failed to apply" >&2; return 1; }
    n=$((n + 1))
  done
  [[ -f $SQL_DIR/0100_read_views.sql ]] || { echo "  missing 0100_read_views.sql" >&2; return 1; }
  expect_value 2 "select count(*) from pg_views where schemaname = 'public'
      and viewname in ('v_dashboard_party_period', 'v_pending')"
}

check_fixture() {
  run_sql "${FIXTURE[@]}" >/dev/null
}

check_dashboard() {
  expect_value "1|2026-10|70000|41600000|1
2|2026-10|-25000|-17500003|0
1|2026-11|30000|21000000|0" "select counterparty_id, period, net_qty, net_value_paise, unpriced_count
      from v_dashboard_party_period order by period, counterparty_id"
}

check_dashboard_types() {
  expect_value "counterparty_id|bigint
period|text
net_qty|bigint
net_value_paise|bigint
unpriced_count|bigint" "select column_name, data_type from information_schema.columns
      where table_schema = 'public' and table_name = 'v_dashboard_party_period' order by ordinal_position"
}

check_pending() {
  expect_value "1|B-1|buy|1|1|2026-10-03|2026-10-10|100000|30000|70000|PART_DELIVERED
4|B-3|buy|1|1|2026-10-15||10000|0|10000|OPEN
5|S-2|sell|2|1|2026-10-20||25000|0|25000|OPEN
6|B-4|buy|1|1|2026-11-02||30000|10000|20000|PART_DELIVERED" "select trade_id, ref, side, counterparty_id, commodity_id,
      trade_day, promised_date, qty, delivered_qty, pending, status from v_pending order by trade_id"
}

check_pending_null_promised() {
  expect_value 3 "select count(*) from v_pending where promised_date is null"
}

check_read_grants() {
  expect_value "t|t|f" "select has_table_privilege('toolaah_ro', 'public.v_pending', 'SELECT')
      and has_table_privilege('toolaah_ro', 'public.v_dashboard_party_period', 'SELECT'),
    has_table_privilege('toolaah_app', 'public.v_pending', 'SELECT')
      and has_table_privilege('toolaah_app', 'public.v_dashboard_party_period', 'SELECT'),
    has_table_privilege('toolaah_ro', 'public.v_pending', 'INSERT,UPDATE,DELETE')"
}

check_additive_only() {
  local f
  for f in "$SQL_DIR"/010[0-4]_*.sql; do
    if grep -qiE '^\s*(alter|drop)\b|create\s+(unique\s+)?index' "$f"; then
      echo "  $(basename "$f") is not additive-only" >&2
      return 1
    fi
  done
}

# ---- run --------------------------------------------------------------------

admin "drop database if exists $CHECK_DB" >/dev/null
admin "create database $CHECK_DB" >/dev/null

failed=0
check() {
  if "$2"; then
    echo "PASS $1"
  else
    echo "FAIL $1"
    failed=1
  fi
}

check sql_all_migrations_apply_with_read_views check_apply
check fixture_at_fr_33_a_loads check_fixture
check AT-FR-33-a_dashboard_rows_equal_fixture check_dashboard
check dashboard_column_types check_dashboard_types
check pending_rows_equal_rust_fixture check_pending
check pending_promised_date_null_when_unset check_pending_null_promised
check read_views_select_granted_to_app_and_ro check_read_grants
check read_views_additive_only_no_index check_additive_only

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
