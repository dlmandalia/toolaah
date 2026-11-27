#!/usr/bin/env bash
# U0.5 check: applies contracts/sql 0001-0015 to a throwaway PostgreSQL 16
# database and checks the ledger, claim, outbox, metric and role contracts
# (04-lld/00-contracts-db-ledger.md, 04-lld/00-claim-state.md).
#
# Usage: bash evidence/U0.5/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U0.5/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u05_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"

base="${SU_URL%%\?*}"
query="${SU_URL#"$base"}"
if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
  echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
  exit 2
fi
CHECK_URL="${base%/*}/$CHECK_DB$query"

MIGRATIONS=(
  0001_unit_commodity.sql
  0002_party.sql
  0003_trade_stock_alloc.sql
  0004_docs_vaults_templates.sql
  0005_ask.sql
  0006_domain_indexes.sql
  0010_event_ledger.sql
  0011_msg_claim.sql
  0012_outbox.sql
  0013_setting_metric.sql
  0014_grants_roles.sql
  0015_ledger_indexes.sql
)

ROLES="'toolaah_app','toolaah_ro','toolaah_ops','replicator'"
HASH32="decode(repeat('ab', 32), 'hex')"
HASH31="decode(repeat('ab', 31), 'hex')"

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

has_columns() {
  local table=$1 col
  shift
  for col in "$@"; do
    expect_value 1 "select count(*) from information_schema.columns
      where table_schema = 'public' and table_name = '$table' and column_name = '$col'" || return 1
  done
}

file_has() { grep -q -E -- "$2" "$SQL_DIR/$1" 2>/dev/null; }

event_insert() {
  # $1 seq, $2 hash expr, $3 reverses_seq
  echo "insert into event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, version, reverses_seq)
    values ($1, $HASH32, $2, now(), 'u05-check', 'system', 'check', 'trade', '1', 1, $3)"
}

# ---- checks -----------------------------------------------------------------

check_apply() {
  local f
  for f in "${MIGRATIONS[@]}"; do
    [[ -f $SQL_DIR/$f ]] || { echo "  missing $f" >&2; return 1; }
    psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -f "$SQL_DIR/$f" >/dev/null 2>&1 \
      || { echo "  $f failed to apply" >&2; return 1; }
  done
  expect_value 3 "select count(*) from pg_tables where schemaname = 'public'
      and tablename in ('event','msg_claim','outbox')" &&
    expect_value 0 "select count(*) from pg_tables where schemaname = 'public'
      and tablename in ('event','msg_claim','outbox') and tableowner = 'toolaah_app'"
}

check_event_insert_select_only() {
  local r p
  expect_ok "set role toolaah_app" "$(event_insert 1 "$HASH32" null)" &&
    expect_value 1 "set role toolaah_app" "select count(*) from event where seq = 1" &&
    expect_state 42501 "set role toolaah_app" "update event set actor = 'x' where seq = 1" &&
    expect_state 42501 "set role toolaah_app" "delete from event where seq = 1" &&
    expect_state 42501 "set role toolaah_app" "truncate event" || return 1
  for r in toolaah_app toolaah_ro toolaah_ops public; do
    for p in UPDATE DELETE TRUNCATE; do
      expect_value f "select has_table_privilege('$r', 'public.event', '$p')" || return 1
    done
  done
}

check_event_columns() {
  has_columns event prev_hash hash before after reverses_seq &&
    expect_state 23503 "$(event_insert 2 "$HASH32" 999999)" &&
    expect_state 23514 "$(event_insert 3 "$HASH31" null)"
}

check_ledger_head() {
  expect_value "1|1|0" "select count(*), min(id), min(last_seq) from ledger_head" &&
    expect_value t "select last_hash = decode(repeat('00', 32), 'hex') from ledger_head" &&
    expect_state 23514 "insert into ledger_head (id, last_seq, last_hash) values (2, 0, $HASH32)" &&
    expect_state 23505 "insert into ledger_head (id, last_seq, last_hash) values (1, 0, $HASH32)"
}

check_claim_index() {
  local def
  def=$(run_sql "select indexdef from pg_indexes where schemaname = 'public'
      and tablename = 'msg_claim' and indexname = 'msg_claim_lease_ix'") || return 1
  [[ $def == *"(lease_until)"* && $def == *"WHERE (state = 'IN_PROGRESS'::text)"* ]] \
    || { echo "  msg_claim_lease_ix: [$def]" >&2; return 1; }
  has_columns msg_claim attempt_id lease_until &&
    expect_state 23514 "insert into msg_claim (key, state, attempt_id, attempts, lease_until)
      values ('u05-bogus', 'BOGUS', 1, 1, now())"
}

check_lease_times() {
  check_claim_index &&
    file_has 0011_msg_claim.sql '62\.85' &&
    file_has 0011_msg_claim.sql '57\.85' &&
    file_has 0011_msg_claim.sql '10 s\b|10 seconds'
}

check_outbox_index() {
  local def
  def=$(run_sql "select indexdef from pg_indexes where schemaname = 'public'
      and tablename = 'outbox' and indexname = 'outbox_due_ix'") || return 1
  [[ $def == *"(due_at)"* && $def == *"WHERE (state = ANY"* && $def == *"'NEW'"* && $def == *"'CLAIMED'"* ]] \
    || { echo "  outbox_due_ix: [$def]" >&2; return 1; }
  expect_ok "set role toolaah_app" "insert into outbox (kind, payload) values ('reallot', '{}')" &&
    expect_state 23514 "set role toolaah_app" "insert into outbox (kind, payload) values ('bogus', '{}')" &&
    file_has 0012_outbox.sql 'DEAD after 10 '
}

check_holding_kind() {
  expect_ok "set role toolaah_app" "insert into outbox (kind, payload) values ('holding', '{}')" &&
    file_has 0012_outbox.sql 'holding.*45 s'
}

check_metric_latency() {
  has_columns metric_latency t0 t1 t2 t3 t4 t5 t6 t7 t_commit t_pickup t_solve0 t_solve1 t_alloc_commit t_visible
}

check_ai_attempt() {
  has_columns ai_attempt claim_key attempt_id &&
    expect_value bigint "select data_type from information_schema.columns
      where table_schema = 'public' and table_name = 'ai_attempt' and column_name = 'cost_paise'"
}

check_roles() {
  local rels="from pg_class c join pg_namespace n on n.oid = c.relnamespace
      where n.nspname = 'public' and c.relkind in ('r','p','v','m')"
  expect_value 4 "select count(*) from pg_roles where rolname in ($ROLES) and rolcanlogin" &&
    expect_value t "select rolreplication from pg_roles where rolname = 'replicator'" &&
    expect_value t "select bool_and(has_table_privilege('toolaah_app', t, p))
      from unnest(array['public.trade','public.outbox']) t, unnest(array['INSERT','UPDATE']) p" &&
    expect_value 0 "select count(*) $rels and has_table_privilege('toolaah_app', c.oid, 'DELETE')" &&
    expect_value 0 "select count(*) $rels and not has_table_privilege('toolaah_ro', c.oid, 'SELECT')" &&
    expect_value 0 "select count(*) $rels and has_table_privilege('toolaah_ro', c.oid, 'INSERT,UPDATE,DELETE')" &&
    expect_ok "set role toolaah_ops" "delete from outbox" &&
    expect_ok "set role toolaah_ops" "delete from msg_claim" &&
    expect_state 42501 "set role toolaah_ops" "delete from trade" &&
    expect_state 42501 "set role toolaah_ops" "delete from event" &&
    expect_value 0 "select count(*) from information_schema.role_table_grants
      where grantee = 'PUBLIC' and table_schema = 'public'" &&
    expect_value 0 "select count(*) from information_schema.role_table_grants
      where grantee = 'replicator'" &&
    expect_value 0 "select count(*) from information_schema.role_table_grants
      where grantee = 'toolaah_ops' and table_name not in ('outbox','msg_claim')" &&
    expect_value 0 "select count(*) from information_schema.role_table_grants
      where table_schema = 'public' and grantee in ($ROLES)
      and privilege_type in ('TRUNCATE','REFERENCES','TRIGGER')"
}

check_lock_order() {
  local expected="msg_claim trade receipt bar allocation excess_entry doc doc_version series ask setting ledger_head"
  local file="$SQL_DIR/lock_order.txt" got name
  [[ -f $file ]] || { echo "  missing lock_order.txt" >&2; return 1; }
  got=$(tr -d '\r' <"$file" | tr '\n' ' ')
  [[ $got == "$expected " ]] || { echo "  lock_order.txt: [$got]" >&2; return 1; }
  for name in $expected; do
    expect_value 1 "select count(*) from pg_tables where schemaname = 'public' and tablename = '$name'" || return 1
  done
}

check_acquire_timeout() {
  file_has 0011_msg_claim.sql '250 ?ms' && file_has 0011_msg_claim.sql 'BUSY'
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

check sql_0010_to_0015_apply check_apply
check AT-FR-2-a_event_is_insert_select_only_no_update_delete_grant check_event_insert_select_only
check event_has_hash_chain_before_after_and_reverses_seq check_event_columns
check ledger_head_single_row check_ledger_head
check msg_claim_lease_attempt_id_and_in_progress_index check_claim_index
check AT-NFR-17-a_lease_t0_plus_62_85_and_sweeper_10s_index check_lease_times
check outbox_partial_due_at_index_and_reallot_kind check_outbox_index
check AT-FR-11-a_holding_kind_present check_holding_kind
check metric_latency_has_walkthrough_clock_points check_metric_latency
check ai_attempt_has_claim_key_and_attempt_id check_ai_attempt
check roles_toolaah_app_ro_ops_replicator check_roles
check lock_order_file_matches_ledger_section_3 check_lock_order
check claim_acquire_timeout_250ms_documented check_acquire_timeout

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
