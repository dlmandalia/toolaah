#!/usr/bin/env bash
# CR-043 check: applies every contracts/sql/*.sql in filename order (including
# 0214_note_settlement_nullable.sql) to a throwaway PostgreSQL 16 database and checks that
# note.settlement_id is nullable (04-lld/10-delta-v053-txn.md m8): NULLs pass the partial unique
# note_settlement_issued_uq, a repeated non-NULL ISSUED settlement is still 23505, and the
# settlement FK stays. Also checks that no merged SQL file changed.
#
# Usage: bash evidence/CR-043/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/CR-043/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql and git. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_cr043_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
NEW_SQL=(0214_note_settlement_nullable.sql)
BASE_REF=origin/main

base="${SU_URL%%\?*}"
query="${SU_URL#"$base"}"
if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
  echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
  exit 2
fi
CHECK_URL="${base%/*}/$CHECK_DB$query"

admin() { psql -X -d "$SU_URL" -q -v ON_ERROR_STOP=1 -c "set client_min_messages = warning" -c "$1"; }

# Runs each argument as one statement in a single session on the check db; strips \r (Windows psql).
run_sql() {
  local args=() s
  for s in "$@"; do args+=(-c "$s"); done
  psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=sqlstate "${args[@]}" 2>&1 | tr -d '\r'
}

# expect_value <expected output> <sql>...
expect_value() {
  local expected=$1 out
  shift
  out=$(run_sql "$@") || { echo "  [$*] failed: [$out]" >&2; return 1; }
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out]" >&2; return 1; }
}

# expect_ok <sql>...: the statements succeed.
expect_ok() {
  local out
  out=$(run_sql "$@") || { echo "  [$*] failed: [$out]" >&2; return 1; }
}

# expect_err <sqlstate> <sql>: the statement fails with that SQLSTATE.
expect_err() {
  local code=$1 out
  shift
  if out=$(run_sql "$@"); then
    echo "  [$*] succeeded, expected $code" >&2
    return 1
  fi
  [[ $out == *"ERROR:  $code"* ]] || { echo "  [$*] expected $code got [$out]" >&2; return 1; }
}

# new_id <sql returning id>: prints the id.
new_id() {
  local out
  out=$(run_sql "$1") || { echo "  [$1] failed: [$out]" >&2; return 1; }
  echo "$out"
}

# ---- fixture ----------------------------------------------------------------

apply_all() {
  local f
  for f in "${NEW_SQL[@]}"; do
    [[ -f $SQL_DIR/$f ]] || { echo "  missing $f" >&2; return 1; }
  done
  for f in "$SQL_DIR"/*.sql; do
    psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null 2>&1 \
      || { echo "  ${f##*/} failed to apply" >&2; return 1; }
  done
}

# Sets ISSUER, PARTY and ST (a settlement id) for the note inserts below.
seed() {
  local trade ask
  expect_ok "insert into legal_entity (name, gstin) values ('Party Co', '27AAAAA0000A1Z5')" || return 1
  ISSUER=$(new_id "insert into issuer (legal_co, gstin, fy_series) values ('Issuer A', '27AAAAA0000A1Z5', 'A') returning id") || return 1
  PARTY=$(new_id "insert into party (code, display_name, legal_entity_id)
      select 'P1', 'Party One', id from legal_entity returning id") || return 1
  trade=$(new_id "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty,
      tax_profile, price_state, serial, ref, source, trade_day)
      select 'sell', 'normal', 'FIXED_MCX', $PARTY, id, 350000, '{}', 'OPEN_PRICED', 1, 'S-1', 'wa', '2026-12-04'
      from commodity where code = 'silver' returning id") || return 1
  ask=$(new_id "insert into ask (q_no, kind, chat_jid, payload, state)
      values ('Q-001', 'settle_prem', 'g1', '{}', 'OPEN') returning id") || return 1
  ST=$(new_id "insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, today_ist)
      values ($trade, $ask, 35455, '\\x01', '2026-12-04') returning id") || return 1
}

COLS="issuer_id, fy, settlement_id, note_date, kind, party_id, booking_serial, qty, booked_mcx_paise,
    sqoff_mcx_paise, diff_paise_per_kg, amount_rupee, direction, source, note_number, status"

# note_vals <settlement_id or null> <note_number>
note_vals() {
  echo "$ISSUER, '2026-27', $1, '2026-12-04', 'DN', $PARTY, 1, 350000, 15300000, 15200000, 101300, 35455,
      'RECEIVABLE', 'wa', '$2', 'ISSUED'"
}

# ---- checks -----------------------------------------------------------------

check_a_nullable() {
  expect_value YES "select is_nullable from information_schema.columns
      where table_schema = 'public' and table_name = 'note' and column_name = 'settlement_id'"
}

check_b_two_null_issued() {
  expect_ok "insert into note ($COLS) values ($(note_vals null 1))" \
    "insert into note ($COLS) values ($(note_vals null 2))" || return 1
  expect_value 2 "select count(*) from note where settlement_id is null and status = 'ISSUED'"
}

check_c_dup_settlement_issued() {
  expect_ok "insert into note ($COLS) values ($(note_vals "$ST" 3))" || return 1
  expect_err 23505 "insert into note ($COLS) values ($(note_vals "$ST" 4))" || return 1
  expect_value "note_settlement_issued_uq|t" "select indexrelid::regclass, indpred is not null
      from pg_index where indexrelid = 'note_settlement_issued_uq'::regclass"
}

check_d_fk_kept() {
  expect_value 1 "select count(*) from pg_constraint c
      join pg_attribute a on a.attrelid = c.conrelid and a.attnum = any (c.conkey)
      where c.conrelid = 'note'::regclass and c.contype = 'f'
        and c.confrelid = 'settlement'::regclass and a.attname = 'settlement_id'" || return 1
  expect_err 23503 "insert into note ($COLS) values ($(note_vals 999999 5))"
}

check_e_merged_sql_unchanged() {
  local f excludes=() rc=0
  for f in "${NEW_SQL[@]}"; do excludes+=(":(exclude)contracts/sql/$f"); done
  git -C "$ROOT" rev-parse --verify -q "$BASE_REF" >/dev/null || { echo "  no $BASE_REF ref" >&2; return 1; }
  git -C "$ROOT" diff --quiet "$BASE_REF...HEAD" -- contracts/sql "${excludes[@]}" \
    || { echo "  merged SQL differs from $BASE_REF: $(git -C "$ROOT" diff --name-only "$BASE_REF...HEAD" -- contracts/sql "${excludes[@]}" | tr '\n' ' ')" >&2; rc=1; }
  git -C "$ROOT" diff --quiet HEAD -- contracts/sql "${excludes[@]}" \
    || { echo "  merged SQL differs from HEAD in the working tree" >&2; rc=1; }
  return "$rc"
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

if apply_all && seed; then
  check "(a) note.settlement_id nullable" check_a_nullable
  check "(b) two ISSUED notes with NULL settlement_id insert" check_b_two_null_issued
  check "(c) second ISSUED note for one settlement is 23505" check_c_dup_settlement_issued
  check "(d) note.settlement_id FK to settlement(id) kept" check_d_fk_kept
else
  echo "FAIL apply contracts/sql and seed"
  failed=1
fi
check "(e) merged SQL unchanged vs $BASE_REF" check_e_merged_sql_unchanged

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
