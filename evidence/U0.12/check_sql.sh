#!/usr/bin/env bash
# U0.12 check: applies contracts/sql 0001-0007 and 0010-0015 to a throwaway PostgreSQL 16
# database and checks bar.brand, bar.brand_norm, bar.supplier_party_id and the FR-102
# duplicate key bar_dup_key_uq (contracts/sql/0007_bar_brand.sql).
#
# Usage: bash evidence/U0.12/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U0.12/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql and git. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u012_check
REFUSE_DB=toolaah_u012_refuse
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
BLOB_0003=877ecdc9358abc3e229cb40b346dfee4e14b0836

base="${SU_URL%%\?*}"
query="${SU_URL#"$base"}"
if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
  echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
  exit 2
fi
CHECK_URL="${base%/*}/$CHECK_DB$query"
REFUSE_URL="${base%/*}/$REFUSE_DB$query"

DOMAIN=(
  0001_unit_commodity.sql
  0002_party.sql
  0003_trade_stock_alloc.sql
  0004_docs_vaults_templates.sql
  0005_ask.sql
  0006_domain_indexes.sql
)
MIGRATIONS=(
  "${DOMAIN[@]}"
  0007_bar_brand.sql
  0010_event_ledger.sql
  0011_msg_claim.sql
  0012_outbox.sql
  0013_setting_metric.sql
  0014_grants_roles.sql
  0015_ledger_indexes.sql
)

admin() { psql -X -d "$SU_URL" -q -v ON_ERROR_STOP=1 -c "set client_min_messages = warning" -c "$1"; }

# Runs each argument as one statement in a single session on the check db.
run_sql() {
  local args=() s
  for s in "$@"; do args+=(-c "$s"); done
  psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=sqlstate "${args[@]}" 2>&1
}

expect_ok() { run_sql "$@" >/dev/null; }

# expect_value <expected output> <sql>...
expect_value() {
  local expected=$1 out
  shift
  out=$(run_sql "$@") || return 1
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out]" >&2; return 1; }
}

# expect_state <SQLSTATE> <sql>...: the session must fail with that SQLSTATE.
expect_state() {
  local code=$1 out
  shift
  if out=$(run_sql "$@"); then
    echo "  expected SQLSTATE $code, statement succeeded" >&2
    return 1
  fi
  [[ $out == *"ERROR:  $code"* ]] || { echo "  expected SQLSTATE $code got [$out]" >&2; return 1; }
}

# column_is <table> <column> <data_type> <is_nullable> <is_generated>
column_is() {
  expect_value "$3|$4|$5" "select data_type, is_nullable, is_generated from information_schema.columns
    where table_schema = 'public' and table_name = '$1' and column_name = '$2'"
}

# apply_files <url> <file>...: applies each file in order with ON_ERROR_STOP=1.
apply_files() {
  local url=$1 f
  shift
  for f in "$@"; do
    [[ -f $SQL_DIR/$f ]] || { echo "  missing $f" >&2; return 1; }
    psql -X -d "$url" -q -v ON_ERROR_STOP=1 -f "$SQL_DIR/$f" >/dev/null 2>&1 \
      || { echo "  $f failed to apply" >&2; return 1; }
  done
}

# One legal entity, suppliers S1 and S2, one trade with S1 and one receipt.
SEED=(
  "insert into legal_entity (name, gstin) values ('U012 LE', '27AAAAA0000A1Z5')"
  "insert into party (code, display_name, legal_entity_id) values
    ('S1', 'Supplier 1', (select min(id) from legal_entity)),
    ('S2', 'Supplier 2', (select min(id) from legal_entity))"
  "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile,
    price_state, serial, ref, source, trade_day)
    values ('buy', 'regular', 'FIXED_MCX', (select id from party where code = 'S1'),
    (select id from commodity where code = 'gold'), 10000, '{}', 'OPEN_PRICED', 1, 'U012-1', 'ui', current_date)"
  "insert into receipt (trade_id, received_at) values ((select min(id) from trade), now())"
)

party() { echo "(select id from party where code = '$1')"; }

# bar_insert <lot> <seq> <bar_no sql> [<column>=<sql value>]...: inserts one gold bar on the seeded receipt.
bar_insert() {
  local cols="commodity_id, lot, seq, bar_no, weight, receipt_id" kv
  local vals="(select id from commodity where code = 'gold'), '$1', $2, $3, 10000, (select min(id) from receipt)"
  shift 3
  for kv in "$@"; do
    cols+=", ${kv%%=*}"
    vals+=", ${kv#*=}"
  done
  echo "insert into bar ($cols) values ($vals)"
}

# ---- checks -----------------------------------------------------------------

check_apply() {
  local def
  apply_files "$CHECK_URL" "${MIGRATIONS[@]}" &&
    column_is bar brand text NO NEVER &&
    column_is bar brand_norm text NO ALWAYS &&
    column_is bar supplier_party_id bigint NO NEVER || return 1
  def=$(run_sql "select indexdef from pg_indexes where schemaname = 'public'
      and tablename = 'bar' and indexname = 'bar_dup_key_uq'") || return 1
  [[ $def == *"UNIQUE"* && $def == *"(supplier_party_id, brand_norm, bar_no)"* &&
    $def == *"WHERE (distinct_of IS NULL)"* ]] || { echo "  bar_dup_key_uq: [$def]" >&2; return 1; }
  expect_ok "${SEED[@]}"
}

check_brand() {
  expect_state 23502 "$(bar_insert N 1 "'n1'" "supplier_party_id=$(party S1)")" &&
    expect_state 23502 "$(bar_insert N 2 "'n2'" "brand='PAMP'")" &&
    expect_ok "$(bar_insert N 3 "'n3'" "brand='  PAMP '" "supplier_party_id=$(party S1)")" &&
    expect_value "  PAMP |pamp" "select brand, brand_norm from bar where lot = 'N' and seq = 3" &&
    expect_state 428C9 "$(bar_insert N 4 "'n4'" "brand='PAMP'" "brand_norm='pamp'" "supplier_party_id=$(party S1)")" &&
    expect_state 428C9 "update bar set brand_norm = 'x' where lot = 'N' and seq = 3"
}

check_dup_key() {
  local first="(select id from bar where lot = 'D' and seq = 1)"
  expect_ok "$(bar_insert D 1 "'007'" "brand='PAMP'" "supplier_party_id=$(party S1)")" &&
    expect_state 23505 "$(bar_insert D 2 "'007'" "brand=' pamp '" "supplier_party_id=$(party S1)")" &&
    expect_ok "$(bar_insert D 3 "'007'" "brand='MMTC'" "supplier_party_id=$(party S1)")" &&
    expect_ok "$(bar_insert D 4 "'007'" "brand='PAMP'" "supplier_party_id=$(party S2)")" &&
    expect_ok "$(bar_insert D 5 "'7'" "brand='PAMP'" "supplier_party_id=$(party S1)")" &&
    expect_ok "$(bar_insert D 6 "'007'" "brand='PAMP'" "supplier_party_id=$(party S1)" "distinct_of=$first")" &&
    expect_ok "$(bar_insert D 7 null "brand='PAMP'" "supplier_party_id=$(party S1)")" &&
    expect_ok "$(bar_insert D 8 null "brand='PAMP'" "supplier_party_id=$(party S1)")" &&
    expect_value "007|7" "select string_agg(bar_no, '|' order by seq) from bar where lot = 'D' and seq in (1, 5)"
}

check_refuses_existing_rows() {
  local out args=() s
  admin "drop database if exists $REFUSE_DB" >/dev/null
  admin "create database $REFUSE_DB" >/dev/null
  for s in "${SEED[@]}" "$(bar_insert R 1 "'r1'")"; do args+=(-c "$s"); done
  apply_files "$REFUSE_URL" "${DOMAIN[@]}" &&
    psql -X -d "$REFUSE_URL" -q -v ON_ERROR_STOP=1 "${args[@]}" >/dev/null || return 1
  [[ -f $SQL_DIR/0007_bar_brand.sql ]] || { echo "  missing 0007_bar_brand.sql" >&2; return 1; }
  if out=$(psql -X -d "$REFUSE_URL" -q -v ON_ERROR_STOP=1 -f "$SQL_DIR/0007_bar_brand.sql" 2>&1); then
    echo "  0007 applied on a bar table with rows" >&2
    return 1
  fi
  [[ $out == *"existing bar rows have no brand source"* ]] || { echo "  unexpected output [$out]" >&2; return 1; }
  out=$(psql -X -d "$REFUSE_URL" -At -v ON_ERROR_STOP=1 -c "select (select count(*) from information_schema.columns
      where table_schema = 'public' and table_name = 'bar'
      and column_name in ('brand', 'brand_norm', 'supplier_party_id')) || '|' || (select count(*) from bar)" 2>&1)
  [[ $out == "0|1" ]] || { echo "  expected [0|1] (no new columns, one row) got [$out]" >&2; return 1; }
}

check_0003_unchanged() {
  local blob
  blob=$(git -C "$ROOT" rev-parse HEAD:contracts/sql/0003_trade_stock_alloc.sql) || return 1
  [[ $blob == "$BLOB_0003" ]] || { echo "  0003 blob $blob" >&2; return 1; }
  git -C "$ROOT" diff --quiet HEAD -- contracts/sql/0003_trade_stock_alloc.sql \
    || { echo "  0003 differs from HEAD in the working tree" >&2; return 1; }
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

check sql_0001_to_0007_and_0010_to_0015_apply check_apply
check bar_brand_required_and_norm_is_lower_trim check_brand
check dup_key_is_supplier_brand_norm_bar_no check_dup_key
check 0007_refuses_existing_bar_rows check_refuses_existing_rows
check 0003_unchanged check_0003_unchanged

admin "drop database $CHECK_DB" >/dev/null
admin "drop database if exists $REFUSE_DB" >/dev/null
exit "$failed"
