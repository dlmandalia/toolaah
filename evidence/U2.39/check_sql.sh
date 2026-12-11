#!/usr/bin/env bash
# U2.39 check: applies every contracts/sql/0*.sql in name order to a throwaway PostgreSQL 16
# database and checks CR-029: 0202_party_contact.sql (party_contact, party_send_switch default OFF)
# and 0203_outbox_gate.sql (outbox gate columns, held states, V4 check, partial indexes, outbound
# settings seeds, HH:MM check on outbox.trading_day_end), with merged 0012 unchanged.
# Sources: 04-lld/06-delta-v032-data.md §1, §3; 04-lld/06-delta-v032-txn.md §2, §4.
#
# Usage: bash evidence/U2.39/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U2.39/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql and git. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u239_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
BLOB_0012=a4f0ea5fcf7051e93d7f337f5f878ccbd1422abc
SEED_KEYS="allowlist_version lks_jid_allowlist outbound_gate outbox.trading_day_end payable_wording product_list"
# FR-131 default; U&'\20B9' is the rupee sign, so this script stays ASCII.
PAYABLE="'*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ' || U&'\\20B9' || '<amount>*'"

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
  psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=sqlstate \
    -c "set client_encoding = 'UTF8'" "${args[@]}" 2>&1 | tr -d '\r'
}

# expect_value <expected output> <sql>...
expect_value() {
  local expected=$1 out
  shift
  out=$(run_sql "$@") || { echo "  [$*] failed: [$out]" >&2; return 1; }
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out] for [$*]" >&2; return 1; }
}

# expect_error <sqlstate> <sql>...: the statements fail with that SQLSTATE.
expect_error() {
  local code=$1 out
  shift
  if out=$(run_sql "$@"); then
    echo "  [$*] was accepted, expected $code" >&2
    return 1
  fi
  [[ $out == *"ERROR:  $code"* ]] || { echo "  expected $code got [$out] for [$*]" >&2; return 1; }
}

# Every contracts/sql/0*.sql in name order, so later migrations (e.g. 0200, 0201) are picked up.
migrations() {
  (cd "$SQL_DIR" && printf '%s\n' 0*.sql | LC_ALL=C sort)
}

# apply_all: applies each migration in order with ON_ERROR_STOP=1, as UTF-8.
apply_all() {
  local f
  while IFS= read -r f; do
    psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -c "set client_encoding = 'UTF8'" \
      -f "$SQL_DIR/$f" >/dev/null 2>&1 || { echo "  $f failed to apply" >&2; return 1; }
  done < <(migrations)
}

# new_party <code>: one party (and its legal entity); prints the party id.
new_party() {
  run_sql "with le as (insert into legal_entity (name, gstin) values ('$1 le', '24AAAAA0000A1Z5') returning id)
      insert into party (code, display_name, legal_entity_id) select '$1', '$1', id from le returning id"
}

# ---- checks -----------------------------------------------------------------

check_0202() {
  local p1 p2 cols
  apply_all || return 1
  p1=$(new_party u239_p1) || { echo "  party insert failed: [$p1]" >&2; return 1; }
  p2=$(new_party u239_p2) || { echo "  party insert failed: [$p2]" >&2; return 1; }

  # Unique (party_id, number); a number may be shared by parties (V14).
  run_sql "insert into party_contact (party_id, number, nickname, source_msg_id)
      values ($p1, '919800000001', 'Ravi', 'wamid.1')" >/dev/null || { echo "  contact insert failed" >&2; return 1; }
  expect_error 23505 "insert into party_contact (party_id, number) values ($p1, '919800000001')" || return 1
  expect_value 1 "insert into party_contact (party_id, number, nickname) values ($p2, '919800000001', 'Ravi')" \
    "select count(*) from party_contact where party_id = $p2 and number = '919800000001'" || return 1
  expect_value "" "select column_name from information_schema.columns
      where table_schema = 'public' and table_name = 'party_contact'
        and (column_name like '%switch%' or column_name like '%send%' or column_name like '%on%')" || return 1
  cols=$(run_sql "select string_agg(column_name || ':' || data_type || ':' || is_nullable, ',' order by ordinal_position)
      from information_schema.columns where table_schema = 'public' and table_name = 'party_contact'") || return 1
  [[ $cols == "id:bigint:NO,party_id:bigint:NO,number:text:NO,nickname:text:YES,source_msg_id:text:YES,at:timestamp with time zone:NO" ]] \
    || { echo "  party_contact columns: [$cols]" >&2; return 1; }

  # party_send_switch: default OFF, version 1, no automatic row per party (AT-FR-132-a schema half).
  expect_value 0 "select count(*) from party_send_switch" || return 1
  expect_value "f|1" "insert into party_send_switch (party_id) values ($p1)" \
    "select send_on, version from party_send_switch where party_id = $p1" || return 1
  expect_error 23505 "insert into party_send_switch (party_id) values ($p1)" || return 1
  expect_error 23503 "insert into party_send_switch (party_id) values (-1)" || return 1
  expect_error 23503 "insert into party_contact (party_id, number) values (-1, '919800000009')" || return 1
}

check_0203() {
  local blob cols idx
  blob=$(git -C "$ROOT" rev-parse HEAD:contracts/sql/0012_outbox.sql) || return 1
  [[ $blob == "$BLOB_0012" ]] || { echo "  0012 blob $blob" >&2; return 1; }
  git -C "$ROOT" diff --quiet HEAD -- contracts/sql/0012_outbox.sql \
    || { echo "  0012 differs from HEAD in the working tree" >&2; return 1; }

  cols=$(run_sql "select string_agg(column_name || ':' || data_type || ':' || is_nullable || ':' || coalesce(column_default, ''),
        ',' order by column_name)
      from information_schema.columns where table_schema = 'public' and table_name = 'outbox'
        and column_name in ('party_id', 'gate_version', 'dest_class', 'held_at')") || return 1
  [[ $cols == "dest_class:text:YES:,gate_version:integer:YES:,held_at:timestamp with time zone:YES:,party_id:bigint:YES:" ]] \
    || { echo "  outbox gate columns: [$cols]" >&2; return 1; }

  # States: existing default still NEW; held states accepted; anything else rejected.
  expect_value "NEW||" "insert into outbox (kind, payload) values ('wa_reply', '{}') returning state, dest_class, gate_version" || return 1
  expect_value "HELD_GATED
HELD_EXPIRED" "insert into outbox (kind, payload, state, party_id, dest_class, held_at)
      values ('wa_reply', '{}', 'HELD_GATED', 1, 'wa_jid', now()) returning state" \
    "insert into outbox (kind, payload, state, held_at) values ('wa_reply', '{}', 'HELD_EXPIRED', now()) returning state" || return 1
  expect_error 23514 "insert into outbox (kind, payload, state) values ('wa_reply', '{}', 'BOGUS')" || return 1
  expect_error 23514 "insert into outbox (kind, payload, dest_class) values ('wa_reply', '{}', 'fax')" || return 1

  # V4: a CLAIMED row with a gated dest_class carries gate_version.
  expect_error 23514 "insert into outbox (kind, payload, state, dest_class) values ('wa_reply', '{}', 'CLAIMED', 'wa_jid')" || return 1
  expect_error 23514 "insert into outbox (kind, payload, state, dest_class) values ('vault_deliver', '{}', 'CLAIMED', 'email')" || return 1
  expect_value "CLAIMED|wa_jid|1
CLAIMED|lks_group|
CLAIMED||
CLAIMED|internal|" \
    "insert into outbox (kind, payload, state, dest_class, gate_version) values ('wa_reply', '{}', 'CLAIMED', 'wa_jid', 1)
      returning state, dest_class, gate_version" \
    "insert into outbox (kind, payload, state, dest_class) values ('wa_reply', '{}', 'CLAIMED', 'lks_group')
      returning state, dest_class, gate_version" \
    "insert into outbox (kind, payload, state) values ('wa_reply', '{}', 'CLAIMED') returning state, dest_class, gate_version" \
    "insert into outbox (kind, payload, state, dest_class) values ('render', '{}', 'CLAIMED', 'internal')
      returning state, dest_class, gate_version" || return 1

  # Partial indexes on HELD_GATED rows.
  idx=$(run_sql "select string_agg(a.attname || ' ' || pg_get_expr(i.indpred, i.indrelid), ',' order by a.attname)
      from pg_index i join pg_attribute a on a.attrelid = i.indrelid and a.attnum = i.indkey[0]
      where i.indrelid = 'outbox'::regclass and i.indnatts = 1 and a.attname in ('party_id', 'held_at')") || return 1
  [[ $idx == "held_at (state = 'HELD_GATED'::text),party_id (state = 'HELD_GATED'::text)" ]] \
    || { echo "  outbox partial indexes: [$idx]" >&2; return 1; }

  # Seeds: six keys, ver 1, set_by system; the gate starts CLOSED at gate_version 1.
  expect_value "$(for k in $SEED_KEYS; do echo "$k|1|system"; done)" \
    "select key || '|' || ver || '|' || set_by from setting
      where key in ($(printf "'%s'," $SEED_KEYS | sed 's/,$//')) order by key" || return 1
  expect_value "CLOSED|1" "select value ->> 'state', value -> 'gate_version' from setting where key = 'outbound_gate' and ver = 1" || return 1
  expect_value 't|t|t|t' "select
      (select value = '[\"SILVER\", \"GOLD\"]'::jsonb from setting where key = 'product_list' and ver = 1),
      (select value = '[]'::jsonb from setting where key = 'lks_jid_allowlist' and ver = 1),
      (select value = '1'::jsonb from setting where key = 'allowlist_version' and ver = 1),
      (select value = to_jsonb($PAYABLE) from setting where key = 'payable_wording' and ver = 1)" || return 1
}

check_trading_day_end() {
  local v
  expect_value '"00:00"' "select value from setting where key = 'outbox.trading_day_end' and ver = 1" || return 1
  expect_value 2 "insert into setting (key, ver, value, set_by) values ('outbox.trading_day_end', 2, '\"23:59\"', 'u239')" \
    "insert into setting (key, ver, value, set_by) values ('outbox.trading_day_end', 3, '\"00:00\"', 'u239')" \
    "select count(*) from setting where key = 'outbox.trading_day_end' and ver in (2, 3)" || return 1
  for v in '"24:00"' '"7:5"' '"12:60"' '"noon"' '1200'; do
    expect_error 23514 "insert into setting (key, ver, value, set_by) values ('outbox.trading_day_end', 9, '$v', 'u239')" || return 1
  done
  expect_value 1 "insert into setting (key, ver, value, set_by) values ('payable_wording', 2, '\"24:00\"', 'u239')" \
    "select count(*) from setting where key = 'payable_wording' and ver = 2" || return 1
}

check_gated_row_absent() {
  local hits
  [[ ! -e $ROOT/contracts/ports/gated_row.rs ]] || { echo "  contracts/ports/gated_row.rs exists" >&2; return 1; }
  [[ ! -e $ROOT/contracts/ports/src/gated_row.rs ]] || { echo "  contracts/ports/src/gated_row.rs exists" >&2; return 1; }
  hits=$(grep -rln "struct GatedRow" "$ROOT/contracts" || true)
  [[ -z $hits ]] || { echo "  struct GatedRow in: $hits" >&2; return 1; }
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

check sql_0202_party_contact_and_send_switch_apply check_0202
check sql_0203_outbox_gate_additive_0012_unchanged check_0203
check trading_day_end_seed_00_00_and_hhmm_check check_trading_day_end
check gated_row_rs_not_in_contracts check_gated_row_absent

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
