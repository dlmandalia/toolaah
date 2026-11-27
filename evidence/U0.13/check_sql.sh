#!/usr/bin/env bash
# U0.13 check: applies contracts/sql 0001-0007, 0010-0015 and 0020 to a throwaway PostgreSQL 16
# database and checks the N1 lock order: outbox in contracts/sql/lock_order.txt after ask and
# before setting, and the holding worker protocol of contracts/sql/0020_outbox_holding_lock.sql
# (msg_claim FOR SHARE before outbox FOR UPDATE SKIP LOCKED).
#
# Usage: bash evidence/U0.13/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U0.13/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql and git. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u013_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
LOCK_ORDER="$SQL_DIR/lock_order.txt"
N1_SQL=0020_outbox_holding_lock.sql
BLOB_0012=a4f0ea5fcf7051e93d7f337f5f878ccbd1422abc
TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT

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
  0007_bar_brand.sql
  0010_event_ledger.sql
  0011_msg_claim.sql
  0012_outbox.sql
  0013_setting_metric.sql
  0014_grants_roles.sql
  0015_ledger_indexes.sql
  "$N1_SQL"
)

LOCK_ORDER_NAMES="msg_claim trade receipt bar allocation excess_entry doc doc_version series ask outbox setting ledger_head"

# N1 protocol statements, verbatim as written in 0020 ($1 = outbox id, $claim_key = claim key).
STEP1="select id, payload, state from outbox where id = \$1"
STEP2="select state from msg_claim where key = \$claim_key for share"
STEP3="select id from outbox where id = \$1 and state = 'NEW' for update skip locked"
TIMEOUT="set local lock_timeout = '1s'"
COMMENT_PARTS=("msg_claim FOR SHARE" "FOR UPDATE SKIP LOCKED" "NEW" "lock_timeout 1 s" "IN_PROGRESS")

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
  out=$(run_sql "$@") || return 1
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out]" >&2; return 1; }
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

# fill <statement> <outbox id> <claim key>: fills the protocol parameters.
fill() {
  local s=$1
  s=${s//\$1/$2}
  echo "${s//\$claim_key/"'$3'"}"
}

# worker <outbox id> <claim key>: the N1 protocol in one txn (steps 1-3, rolled back).
worker() {
  echo "begin"
  echo "$TIMEOUT"
  fill "$STEP1" "$1" "$2"
  fill "$STEP2" "$1" "$2"
  fill "$STEP3" "$1" "$2"
  echo "rollback"
}

# seed <claim key> <claim state>: one claim and its NEW holding row; prints the outbox id.
seed() {
  run_sql "insert into msg_claim (key, state, attempt_id, attempts, lease_until)
      values ('$1', '$2', 1, 1, now() + interval '62.85 seconds')" \
    "insert into outbox (kind, payload) values ('holding', jsonb_build_object('claim_key', '$1')) returning id"
}

# wait_for <application_name> <wait_event_type>: polls until that session waits on that event.
wait_for() {
  local i
  for i in $(seq 1 100); do
    [[ $(run_sql "select count(*) from pg_stat_activity
        where application_name = '$1' and wait_event_type = '$2'") == 1 ]] && return 0
  done
  echo "  $1 never waited on $2" >&2
  return 1
}

# probe <outbox id> [<application_name>]: a third session locks the outbox row with NOWAIT,
# first waiting in SQL (up to 1 s) until that session waits on a lock.
probe() {
  local wait="set application_name = 'u013_probe'"
  [[ -z ${2-} ]] || wait="do \$\$ begin
      for i in 1..100 loop
        perform pg_stat_clear_snapshot();
        perform 1 from pg_stat_activity where application_name = '$2' and wait_event_type = 'Lock';
        if found then return; end if;
        perform pg_sleep(0.01);
      end loop;
      raise exception '$2 never waited on a lock';
    end \$\$"
  expect_value "$1" "$wait" "select id from outbox where id = $1 for update nowait" \
    || { echo "  outbox row $1 was locked" >&2; return 1; }
}

# order_ok <table>...: succeeds when the tables come in lock_order.txt order (equal names allowed).
order_ok() {
  local prev=0 name pos
  for name in "$@"; do
    pos=$(tr -d '\r' <"$LOCK_ORDER" | grep -nxF -- "$name" | head -n 1 | cut -d: -f1 || true)
    [[ -n $pos ]] || { echo "  order_ok: $name is not in lock_order.txt" >&2; return 1; }
    ((pos >= prev)) || return 1
    prev=$pos
  done
}

# ---- checks -----------------------------------------------------------------

check_apply() {
  apply_files "$CHECK_URL" "${MIGRATIONS[@]}"
}

check_lock_order() {
  local got name
  [[ -f $LOCK_ORDER ]] || { echo "  missing lock_order.txt" >&2; return 1; }
  got=$(tr -d '\r' <"$LOCK_ORDER" | tr '\n' ' ')
  [[ $got == "$LOCK_ORDER_NAMES " ]] || { echo "  lock_order.txt: [$got]" >&2; return 1; }
  for name in $LOCK_ORDER_NAMES; do
    expect_value 1 "select count(*) from pg_tables where schemaname = 'public' and tablename = '$name'" || return 1
  done
}

check_holding_protocol() {
  local s comment row out save_pid worker_pid
  # (i) the protocol text is in 0020 and the short rule is on the outbox table.
  [[ -f $SQL_DIR/$N1_SQL ]] || { echo "  missing $N1_SQL" >&2; return 1; }
  for s in "$STEP1" "$STEP2" "$STEP3" "$TIMEOUT"; do
    grep -qF -- "$s" "$SQL_DIR/$N1_SQL" || { echo "  $N1_SQL lacks [$s]" >&2; return 1; }
  done
  comment=$(run_sql "select obj_description('outbox'::regclass, 'pg_class')") || return 1
  for s in "${COMMENT_PARTS[@]}"; do
    [[ $comment == *"$s"* ]] || { echo "  outbox comment lacks [$s]: [$comment]" >&2; return 1; }
  done

  # (ii) a save txn holds msg_claim FOR UPDATE: step 2 fails with 55P03 and no outbox row lock is held.
  row=$(seed u013_k1 IN_PROGRESS) || return 1
  run_sql "set application_name = 'u013_save'" "begin" \
    "select state from msg_claim where key = 'u013_k1' for update" \
    "do \$\$ begin perform pg_sleep(4); end \$\$" "commit" >"$TMP_DIR/save.out" &
  save_pid=$!
  wait_for u013_save Timeout || { wait "$save_pid" || true; return 1; }
  mapfile -t s < <(worker "$row" u013_k1)
  run_sql "set application_name = 'u013_worker'" "${s[@]}" >"$TMP_DIR/worker.out" &
  worker_pid=$!
  if ! probe "$row" u013_worker; then
    wait "$worker_pid" || true
    wait "$save_pid" || true
    return 1
  fi
  if wait "$worker_pid"; then
    echo "  worker passed step 2 while msg_claim was locked: [$(cat "$TMP_DIR/worker.out")]" >&2
    wait "$save_pid" || true
    return 1
  fi
  out=$(cat "$TMP_DIR/worker.out")
  [[ $out == *"ERROR:  55P03"* && $out != *"IN_PROGRESS"* ]] \
    || { echo "  expected 55P03 at step 2 got [$out]" >&2; wait "$save_pid" || true; return 1; }
  probe "$row" || { wait "$save_pid" || true; return 1; }
  wait "$save_pid" || { echo "  save session failed: [$(cat "$TMP_DIR/save.out")]" >&2; return 1; }

  # (iii) claim IN_PROGRESS: step 3 returns the row and the reply would be sent; claim DONE: no reply.
  mapfile -t s < <(worker "$row" u013_k1)
  expect_value "$row|{\"claim_key\": \"u013_k1\"}|NEW
IN_PROGRESS
$row" "${s[@]}" || return 1
  row=$(seed u013_k2 DONE) || return 1
  mapfile -t s < <(worker "$row" u013_k2)
  expect_value "$row|{\"claim_key\": \"u013_k2\"}|NEW
DONE
$row" "${s[@]}" || return 1

  # (iv) recheck: the row turns DONE after step 1 and before step 3, so step 3 returns 0 rows.
  row=$(seed u013_k3 IN_PROGRESS) || return 1
  run_sql "set application_name = 'u013_recheck'" "begin" "$TIMEOUT" \
    "$(fill "$STEP1" "$row" u013_k3)" "$(fill "$STEP2" "$row" u013_k3)" \
    "do \$\$ begin perform pg_sleep(2); end \$\$" \
    "$(fill "$STEP3" "$row" u013_k3)" "select 'end'" "rollback" >"$TMP_DIR/recheck.out" &
  worker_pid=$!
  if ! wait_for u013_recheck Timeout || ! run_sql "update outbox set state = 'DONE' where id = $row" >/dev/null; then
    wait "$worker_pid" || true
    return 1
  fi
  wait "$worker_pid" || { echo "  recheck session failed: [$(cat "$TMP_DIR/recheck.out")]" >&2; return 1; }
  out=$(cat "$TMP_DIR/recheck.out")
  [[ $out == "$row|{\"claim_key\": \"u013_k3\"}|NEW
IN_PROGRESS
end" ]] || { echo "  recheck: [$out]" >&2; return 1; }
}

# Reports every failed case, not only the first.
check_outbox_then_claim() {
  local rc=0
  [[ -f $LOCK_ORDER ]] || { echo "  missing lock_order.txt" >&2; return 1; }
  order_ok msg_claim outbox || { echo "  msg_claim -> outbox rejected" >&2; rc=1; }
  order_ok msg_claim trade ask outbox ledger_head \
    || { echo "  save txn msg_claim -> trade -> ask -> outbox -> ledger_head rejected" >&2; rc=1; }
  ! order_ok outbox msg_claim 2>/dev/null || { echo "  outbox -> msg_claim accepted" >&2; rc=1; }
  ! order_ok outbox ledger_head msg_claim 2>/dev/null \
    || { echo "  outbox -> ledger_head -> msg_claim accepted" >&2; rc=1; }
  ! order_ok msg_claim no_such_table 2>/dev/null || { echo "  unknown table accepted" >&2; rc=1; }
  return "$rc"
}

check_0012_unchanged() {
  local blob
  blob=$(git -C "$ROOT" rev-parse HEAD:contracts/sql/0012_outbox.sql) || return 1
  [[ $blob == "$BLOB_0012" ]] || { echo "  0012 blob $blob" >&2; return 1; }
  git -C "$ROOT" diff --quiet HEAD -- contracts/sql/0012_outbox.sql \
    || { echo "  0012 differs from HEAD in the working tree" >&2; return 1; }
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

check sql_0001_to_0007_and_0010_to_0015_and_0020_apply check_apply
check lock_order_txt_lists_outbox_after_ask_before_setting check_lock_order
check holding_worker_locks_msg_claim_before_outbox check_holding_protocol
check outbox_then_claim_is_rejected check_outbox_then_claim
check 0012_unchanged check_0012_unchanged

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
