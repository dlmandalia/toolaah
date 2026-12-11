#!/usr/bin/env bash
# U2.37 check: applies every contracts/sql/*.sql in filename order (including 0200_note.sql and
# 0201_do_number.sql) to a throwaway PostgreSQL 16 database and checks the schema half of
# AT-FR-127-d (04-lld/05-delta-v027-notes.md §4-§5, ADR-020 §1-§2): CN/DN series per issuer
# per FY, note_number burn, note.status, the note and settlement uniques, ask settle_prem and
# do_number. Also checks that no merged SQL file changed.
#
# Usage: bash evidence/U2.37/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U2.37/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql and git. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u237_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
NOTES_CRATE="$ROOT/crates/toolaah-notes"
NEW_SQL=(0200_note.sql 0201_do_number.sql)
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

# ---- checks -----------------------------------------------------------------

check_apply() {
  local f files=()
  [[ -f $NOTES_CRATE/Cargo.toml && -f $NOTES_CRATE/src/lib.rs ]] \
    || { echo "  missing crates/toolaah-notes/Cargo.toml or src/lib.rs" >&2; return 1; }
  tr -d '\r' <"$ROOT/Cargo.toml" | grep -qF '"crates/toolaah-notes"' \
    || { echo "  crates/toolaah-notes is not a workspace member" >&2; return 1; }
  for f in "${NEW_SQL[@]}"; do
    [[ -f $SQL_DIR/$f ]] || { echo "  missing $f" >&2; return 1; }
  done
  for f in "$SQL_DIR"/*.sql; do files+=("$f"); done
  for f in "${files[@]}"; do
    psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -f "$f" >/dev/null 2>&1 \
      || { echo "  ${f##*/} failed to apply" >&2; return 1; }
  done
}

# Reports every failed case, not only the first.
check_at_fr_127_d() {
  local rc=0 i1 i2 party trade ask1 ask2 st cn dn dos n1 n2 n3
  expect_value 3 "select count(*) from pg_tables where schemaname = 'public'
      and tablename in ('settlement', 'note', 'note_number')" || return 1
  expect_ok "insert into legal_entity (name, gstin) values ('Party Co', '27AAAAA0000A1Z5')" || return 1
  i1=$(new_id "insert into issuer (legal_co, gstin, fy_series) values ('Issuer A', '27AAAAA0000A1Z5', 'A') returning id") || return 1
  i2=$(new_id "insert into issuer (legal_co, gstin, fy_series) values ('Issuer B', '24BBBBB0000B1Z5', 'B') returning id") || return 1
  party=$(new_id "insert into party (code, display_name, legal_entity_id)
      select 'P1', 'Party One', id from legal_entity returning id") || return 1
  trade=$(new_id "insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty,
      tax_profile, price_state, serial, ref, source, trade_day)
      select 'sell', 'normal', 'FIXED_MCX', $party, id, 350000, '{}', 'OPEN_PRICED', 1, 'S-1', 'wa', '2026-12-04'
      from commodity where code = 'silver' returning id") || return 1
  ask1=$(new_id "insert into ask (q_no, kind, chat_jid, payload, state)
      values ('Q-001', 'settle_prem', 'g1', '{}', 'OPEN') returning id") \
    || { echo "  (h) settle_prem ask rejected" >&2; return 1; }
  ask2=$(new_id "insert into ask (q_no, kind, chat_jid, payload, state)
      values ('Q-002', 'dup', 'g1', '{}', 'OPEN') returning id") \
    || { echo "  (h) dup ask rejected" >&2; return 1; }

  # (a) CN and DN series coexist for one issuer and FY; a second CN is 23505.
  cn=$(new_id "insert into series (issuer_id, kind, fy, next_no) values ($i1, 'CN', '2026-27', 1) returning id") || rc=1
  dn=$(new_id "insert into series (issuer_id, kind, fy, next_no) values ($i1, 'DN', '2026-27', 1) returning id") || rc=1
  expect_err 23505 "insert into series (issuer_id, kind, fy, next_no) values ($i1, 'CN', '2026-27', 1)" \
    || { echo "  (a) second CN series" >&2; rc=1; }
  expect_value "nulls not distinct" "select case when indnullsnotdistinct then 'nulls not distinct' else 'distinct' end
      from pg_index where indexrelid = 'series_issuer_id_kind_fy_key'::regclass" || { echo "  (a) series unique" >&2; rc=1; }
  # (b) a second issuer gets its own CN series for the same FY.
  expect_ok "insert into series (issuer_id, kind, fy, next_no) values ($i2, 'CN', '2026-27', 1)" \
    || { echo "  (b) second issuer CN series" >&2; rc=1; }

  # (c) note_number (series, 1, 0) can be BURNED and is never reissued.
  expect_ok "insert into note_number (series_id, n, rev, state) values ($cn, 1, 0, 'ISSUED')" \
    "update note_number set state = 'BURNED' where series_id = $cn and n = 1 and rev = 0" \
    || { echo "  (c) burn" >&2; rc=1; }
  expect_err 23505 "insert into note_number (series_id, n, rev, state) values ($cn, 1, 0, 'ISSUED')" \
    || { echo "  (c) reuse of a burned number" >&2; rc=1; }
  expect_err 23514 "insert into note_number (series_id, n, rev, state) values ($cn, 2, 0, 'VOID')" \
    || { echo "  (c) note_number.state check" >&2; rc=1; }

  # (g) one settlement per ask, and (settle_dup_key, dup_ord) is unique.
  st=$(new_id "insert into settlement (trade_id, ask_id, qty, sell_net_paise, buyback_net_paise, diff_paise_per_kg,
      sqoff_mcx_paise, amount_rupee, trade_version, settle_dup_key, today_ist)
      values ($trade, $ask1, 350000, 15375200, 15273900, 101300, 15200000, 35455, 1, '\\x01', '2026-12-04')
      returning id") || return 1
  expect_err 23505 "insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, today_ist)
      values ($trade, $ask1, 1, '\\x02', '2026-12-04')" || { echo "  (g) second settlement for one ask" >&2; rc=1; }
  expect_err 23505 "insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, today_ist)
      values ($trade, $ask2, 1, '\\x01', '2026-12-04')" || { echo "  (g) same settle_dup_key, dup_ord" >&2; rc=1; }
  expect_ok "insert into settlement (trade_id, ask_id, amount_rupee, settle_dup_key, dup_ord, today_ist)
      values ($trade, $ask2, 1, '\\x01', 1, '2026-12-04')" || { echo "  (g) distinct dup_ord" >&2; rc=1; }

  # (d) DRAFT is not a note status.
  local cols="issuer_id, fy, settlement_id, note_date, kind, party_id, booking_serial, qty, booked_mcx_paise,
      sqoff_mcx_paise, diff_paise_per_kg, amount_rupee, direction, source"
  local vals="$i1, '2026-27', $st, '2026-12-04', 'DN', $party, 1, 350000, 15300000, 15200000, 101300, 35455,
      'RECEIVABLE', 'wa'"
  expect_err 23514 "insert into note ($cols, note_number, status) values ($vals, '1', 'DRAFT')" \
    || { echo "  (d) DRAFT status" >&2; rc=1; }
  expect_err 23502 "insert into note ($cols, note_number) values ($vals, '1')" \
    || { echo "  (d) status is NOT NULL" >&2; rc=1; }

  # (e) one ISSUED note per settlement; ISSUED + SUPERSEDED is allowed.
  n1=$(new_id "insert into note ($cols, note_number, status) values ($vals, '1', 'ISSUED') returning id") || return 1
  expect_err 23505 "insert into note ($cols, note_number, status) values ($vals, '1-R1', 'ISSUED')" \
    || { echo "  (e) two ISSUED notes for one settlement" >&2; rc=1; }
  expect_ok "update note set status = 'SUPERSEDED', version = version + 1 where id = $n1" \
    || { echo "  (e) ISSUED -> SUPERSEDED" >&2; rc=1; }
  n2=$(new_id "insert into note ($cols, note_number, status, supersedes_note_id)
      values ($vals, '1-R1', 'ISSUED', $n1) returning id") || { echo "  (e) ISSUED + SUPERSEDED" >&2; rc=1; }

  # (f) a note is superseded at most once.
  expect_err 23505 "insert into note ($cols, status, supersedes_note_id) values ($vals, 'CANCELLED', $n1)" \
    || { echo "  (f) second note superseding the same note" >&2; rc=1; }
  n3=$(new_id "insert into note ($cols, status, supersedes_note_id, reverses_note_id)
      values ($vals, 'CANCELLED', $n2, $n2) returning id") || { echo "  (f) CANCELLED reversal" >&2; rc=1; }
  expect_err 23514 "insert into note ($cols, note_number, status) values (
      $i1, '2026-27', $st, '2026-12-04', 'XN', $party, 1, 1, 1, 1, 1, 1, 'RECEIVABLE', 'wa', '9', 'SUPERSEDED')" \
    || { echo "  (f) note.kind check" >&2; rc=1; }
  [[ -n ${dn:-} && -n ${n3:-} ]] || rc=1

  # (h) settle_prem and existing ask kinds insert (above); an unknown kind is still rejected.
  expect_err 23514 "insert into ask (q_no, kind, chat_jid, payload, state) values ('Q-003', 'nope', 'g1', '{}', 'OPEN')" \
    || { echo "  (h) unknown ask kind" >&2; rc=1; }

  # (i) do_number (series, n, rev) is unique.
  dos=$(new_id "insert into series (issuer_id, kind, fy, next_no) values ($i1, 'DO', '2026-27', 1) returning id") || return 1
  expect_ok "insert into do_number (series_id, n, rev, state) values ($dos, 1, 0, 'ISSUED')" \
    "insert into do_number (series_id, n, rev, state) values ($dos, 1, 1, 'ISSUED')" \
    || { echo "  (i) do_number insert" >&2; rc=1; }
  expect_err 23505 "insert into do_number (series_id, n, rev, state) values ($dos, 1, 0, 'BURNED')" \
    || { echo "  (i) duplicate do_number" >&2; rc=1; }
  return "$rc"
}

check_merged_sql_unchanged() {
  local f excludes=() rc=0
  for f in "${NEW_SQL[@]}"; do excludes+=(":(exclude)contracts/sql/$f"); done
  git -C "$ROOT" rev-parse --verify -q "$BASE_REF" >/dev/null || { echo "  no $BASE_REF ref" >&2; return 1; }
  git -C "$ROOT" diff --quiet "$BASE_REF...HEAD" -- contracts/sql "${excludes[@]}" \
    || { echo "  merged SQL differs from $BASE_REF: $(git -C "$ROOT" diff --name-only "$BASE_REF...HEAD" -- contracts/sql "${excludes[@]}" | tr '\n' ' ')" >&2; rc=1; }
  git -C "$ROOT" diff --quiet HEAD -- contracts/sql "${excludes[@]}" \
    || { echo "  merged SQL differs from HEAD in the working tree" >&2; rc=1; }
  [[ $(git -C "$ROOT" rev-parse HEAD:contracts/sql/0003_trade_stock_alloc.sql) == \
     $(git -C "$ROOT" rev-parse "$BASE_REF:contracts/sql/0003_trade_stock_alloc.sql") ]] \
    || { echo "  0003 blob differs from $BASE_REF" >&2; rc=1; }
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

check notes_crate_and_0200_0201_apply check_apply
check AT-FR-127-d_schema check_at_fr_127_d
check 0003_and_merged_sql_unchanged check_merged_sql_unchanged

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
