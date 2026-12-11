#!/usr/bin/env bash
# U2.46 check: applies every contracts/sql/0*.sql in numeric order (0204/0205 included) to a throwaway
# PostgreSQL 16 database and checks CR-030: 0204_booking_post.sql (booking_post, booking_alert,
# gowa_presend_class seed, outbox/trade columns, widened outbox CHECKs, grants and revokes) and
# 0205_booking_post_guards.sql (triggers T1-T7), plus the 18-line contracts/sql/lock_order.txt.
# Sources: 04-lld/08-delta-v042-data.md §1, §2, §4; 08-delta-v042-table.md §2.
#
# Usage: bash evidence/U2.46/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U2.46/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u246_check
NO0203_DB=toolaah_u246_no0203
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
NEW_SQL=(0204_booking_post.sql 0205_booking_post_guards.sql)
APPLY_BUDGET_MS=2000
LOCK_ORDER_NAMES="msg_claim booking_post trade receipt bar allocation excess_entry doc doc_version series settlement note note_number ask outbox party setting ledger_head"
TRIGGERS="booking_post:trg_bp_dup_vs_trade booking_post:trg_bp_no_del booking_post:trg_bp_transition
outbox:trg_outbox_bp_attempt outbox:trg_outbox_bp_no_del outbox:trg_outbox_bp_no_requeue
outbox:trg_outbox_bp_unknown_done setting:trg_setting_bullion_pin trade:trg_trade_bp_posted
trade:trg_trade_bp_posted_upd"
OUTBOX_STATES="CLAIMED DEAD DONE FAILED_PRESEND HELD_EXPIRED HELD_GATED NEW RETIRED UNKNOWN"
OUTBOX_KINDS="booking_post digest holding reallot reminder render sheet_mirror vault_deliver wa_file wa_react wa_reply"

base="${SU_URL%%\?*}"
query="${SU_URL#"$base"}"
if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
  echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
  exit 2
fi
CHECK_URL="${base%/*}/$CHECK_DB$query"
NO0203_URL="${base%/*}/$NO0203_DB$query"

admin() { psql -X -d "$SU_URL" -q -v ON_ERROR_STOP=1 -c "set client_min_messages = warning" -c "$1"; }

# Runs each argument as one statement in a single session on the check db; strips \r (Windows psql).
# Errors print as `ERROR:  <sqlstate>: <message>`.
run_sql_on() {
  local url=$1 args=() s
  shift
  for s in "$@"; do args+=(-c "$s"); done
  psql -X -d "$url" -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=verbose \
    -c "set client_encoding = 'UTF8'" "${args[@]}" 2>&1 | tr -d '\r'
}
run_sql() { run_sql_on "$CHECK_URL" "$@"; }

# expect_value <expected output> <sql>...
expect_value() {
  local expected=$1 out
  shift
  out=$(run_sql "$@") || { echo "  [$*] failed: [$out]" >&2; return 1; }
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out] for [$*]" >&2; return 1; }
}

# expect_error <sqlstate> <message prefix or ""> <sql>...: the statements fail with that SQLSTATE.
expect_error() {
  local code=$1 msg=$2 out
  shift 2
  if out=$(run_sql "$@"); then
    echo "  [$*] was accepted, expected $code" >&2
    return 1
  fi
  [[ $out == *"ERROR:  $code: $msg"* ]] || { echo "  expected $code $msg got [$out] for [$*]" >&2; return 1; }
}

# Every contracts/sql/0*.sql in name (= numeric) order.
migrations() {
  (cd "$SQL_DIR" && printf '%s\n' 0*.sql | LC_ALL=C sort)
}

# apply <url> <file>: applies one migration with ON_ERROR_STOP=1, as UTF-8.
apply() {
  psql -X -d "$1" -q -v ON_ERROR_STOP=1 -c "set client_encoding = 'UTF8'" -c "set client_min_messages = warning" \
    -f "$SQL_DIR/$2" >"$TMP_DIR/apply.out" 2>&1 \
    || { echo "  $2 failed to apply: $(tr -d '\r' <"$TMP_DIR/apply.out" | head -n 5)" >&2; return 1; }
}

# apply_timed <url>: applies 0204 then 0205 in one session; prints the server-side apply time in ms
# (clock_timestamp around both files, so psql process start-up is not counted).
apply_timed() {
  psql -X -d "$1" -q -At -v ON_ERROR_STOP=1 -c "set client_encoding = 'UTF8'" -c "set client_min_messages = warning" \
    -c "create temp table u246_t0 as select clock_timestamp() as t" \
    -f "$SQL_DIR/${NEW_SQL[0]}" -f "$SQL_DIR/${NEW_SQL[1]}" \
    -c "select round(extract(epoch from clock_timestamp() - t) * 1000)::int from u246_t0" >"$TMP_DIR/apply.out" 2>&1 \
    || { echo "  ${NEW_SQL[*]} failed to apply: $(tr -d '\r' <"$TMP_DIR/apply.out" | head -n 5)" >&2; return 1; }
  tr -d '\r' <"$TMP_DIR/apply.out" | tail -n 1
}

# check_values <url> <outbox constraint>: the quoted literals in its definition, sorted, space-separated.
check_values() {
  run_sql_on "$1" "select string_agg(v, ' ' order by v collate \"C\") from (select distinct
      unnest(regexp_matches(pg_get_constraintdef(oid), '''([A-Za-z_]+)''', 'g')) v
      from pg_constraint where conrelid = 'outbox'::regclass and conname = '$2') x"
}

TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT

# ---- checks -----------------------------------------------------------------

# Migrate up: all files in numeric order; 0204+0205 apply time (server side, one session) < 2 s.
check_migrate_up() {
  local f ms=
  for f in "${NEW_SQL[@]}"; do
    [[ -f $SQL_DIR/$f ]] || { echo "  missing $f" >&2; return 1; }
  done
  while IFS= read -r f; do
    if [[ $f == "${NEW_SQL[0]}" ]]; then
      ms=$(apply_timed "$CHECK_URL") || return 1
    elif [[ $f != "${NEW_SQL[1]}" ]]; then
      apply "$CHECK_URL" "$f" || return 1
    fi
  done < <(migrations)
  [[ $ms =~ ^[0-9]+$ ]] || { echo "  apply time: [$ms]" >&2; return 1; }
  echo "  apply_ms 0204+0205: $ms (budget < $APPLY_BUDGET_MS)"
  ((ms < APPLY_BUDGET_MS)) || { echo "  0204+0205 took $ms ms" >&2; return 1; }
}

# 0204 and 0205 also apply when 0203 (outbox gate) is absent: every file before 0204 except 0203.
check_without_0203() {
  local f out
  admin "drop database if exists $NO0203_DB" >/dev/null
  admin "create database $NO0203_DB" >/dev/null
  while IFS= read -r f; do
    [[ $f < 0204 && $f != 0203_* ]] || continue
    apply "$NO0203_URL" "$f" || return 1
  done < <(migrations)
  for f in "${NEW_SQL[@]}"; do
    apply "$NO0203_URL" "$f" || return 1
  done
  out=$(check_values "$NO0203_URL" outbox_state_check) || { echo "  [$out]" >&2; return 1; }
  [[ $out == "$OUTBOX_STATES" ]] || { echo "  outbox_state_check without 0203: [$out]" >&2; return 1; }
}

# The named outbox CHECKs carry every old value plus the CR-030 ones; no other state/kind CHECK is left.
check_outbox_checks() {
  local out
  out=$(check_values "$CHECK_URL" outbox_state_check) || { echo "  [$out]" >&2; return 1; }
  [[ $out == "$OUTBOX_STATES" ]] || { echo "  outbox_state_check: [$out]" >&2; return 1; }
  out=$(check_values "$CHECK_URL" outbox_kind_check) || { echo "  [$out]" >&2; return 1; }
  [[ $out == "$OUTBOX_KINDS" ]] || { echo "  outbox_kind_check: [$out]" >&2; return 1; }
  expect_value "outbox_kind_check
outbox_state_check" "select c.conname from pg_constraint c
      join pg_attribute a on a.attrelid = c.conrelid and a.attnum = c.conkey[1]
      where c.conrelid = 'outbox'::regclass and c.contype = 'c' and cardinality(c.conkey) = 1
        and a.attname in ('state', 'kind') order by 1" || return 1
}

# T1-T7: every trigger exists on its table and is enabled (tgenabled = 'O').
check_triggers() {
  local want got
  want=$(tr ' ' '\n' <<<"$TRIGGERS" | sed '/^$/d' | sed 's/$/:O/' | LC_ALL=C sort)
  got=$(run_sql "select c.relname || ':' || t.tgname || ':' || t.tgenabled::text from pg_trigger t
      join pg_class c on c.oid = t.tgrelid
      where not t.tgisinternal and (t.tgname like 'trg_bp_%' or t.tgname like 'trg_outbox_bp_%'
        or t.tgname like 'trg_trade_bp_%' or t.tgname = 'trg_setting_bullion_pin')") || { echo "  [$got]" >&2; return 1; }
  got=$(LC_ALL=C sort <<<"$got")
  [[ $got == "$want" ]] || { echo "  triggers: [$got]" >&2; return 1; }
  expect_value "t" "select tgdeferrable and tginitdeferred from pg_trigger where tgname = 'trg_outbox_bp_unknown_done'" \
    || return 1
  expect_value 0 "select count(*) from pg_proc p join pg_trigger t on t.tgfoid = p.oid
      where t.tgname like any (array['trg_bp_%', 'trg_outbox_bp_%', 'trg_trade_bp_%', 'trg_setting_bullion_pin'])
        and (p.prosecdef or p.prolang <> (select oid from pg_language where lanname = 'plpgsql'))" || return 1
}

check_presend_seed() {
  expect_value "local_log|08-delta-v042-api.md local fsync fail before GOWA" \
    "select class, evidence_ref from gowa_presend_class" || return 1
}

# Raw SQL as toolaah_app (data §3 R22, R24, R25, R1, R4 and T7), plus the accepted intent.
check_app_role() {
  local app="set role toolaah_app" bp ob
  expect_error 42501 "" "$app" "insert into gowa_presend_class values ('gowa_4xx', 'x')" || return 1
  expect_error 42501 "" "$app" "update gowa_presend_class set evidence_ref = 'x'" || return 1
  expect_error 42501 "" "$app" "delete from gowa_presend_class" || return 1
  expect_error 42501 "" "$app" "truncate booking_post" || return 1
  expect_error 42501 "" "$app" "truncate outbox" || return 1
  expect_error 42501 "" "$app" "alter table booking_post disable trigger all" || return 1

  # Intent: SENDING row plus its outbox row (attempt_no = attempt_seq, same idem_key) in one txn.
  bp=$(run_sql "$app" "begin" "insert into booking_post (idem_key, dup_key, state, chat_jid, trade_day, payload,
        payload_sha256) values ('u246-k1', '\\x01', 'SENDING', 'lks@g.us', '2026-12-05', '{}', '\\x00') returning id" \
    "insert into outbox (kind, payload, booking_post_id, attempt_no, idem_key)
        select 'booking_post', '{}', id, 0, 'u246-k1' from booking_post where idem_key = 'u246-k1'" "commit") \
    || { echo "  intent rejected: [$bp]" >&2; return 1; }
  [[ $bp =~ ^[0-9]+$ ]] || { echo "  intent: [$bp]" >&2; return 1; }
  ob=$(run_sql "select id from outbox where booking_post_id = $bp") || return 1
  [[ $ob =~ ^[0-9]+$ ]] || { echo "  intent outbox row: [$ob]" >&2; return 1; }

  expect_error P0001 "toolaah:" "$app" "insert into outbox (kind, payload, booking_post_id, attempt_no, idem_key)
      values ('booking_post', '{}', $bp, 5, 'u246-k1')" || return 1
  expect_error P0001 "toolaah:" "$app" "update outbox set state = 'DEAD' where id = $ob" || return 1
  expect_error 42501 "" "$app" "delete from booking_post where id = $bp" || return 1
  expect_error P0001 "toolaah:" "delete from booking_post where id = $bp" || return 1
  expect_value 1 "select count(*) from booking_post where id = $bp and state = 'SENDING'" || return 1
}

check_lock_order() {
  local got
  [[ -f $SQL_DIR/lock_order.txt ]] || { echo "  missing lock_order.txt" >&2; return 1; }
  got=$(tr -d '\r' <"$SQL_DIR/lock_order.txt" | tr '\n' ' ')
  [[ $got == "$LOCK_ORDER_NAMES " ]] || { echo "  lock_order.txt: [$got]" >&2; return 1; }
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

check migrate_up_all_sql_numeric_order_0204_0205_under_2s check_migrate_up
check sql_0204_0205_apply_without_0203 check_without_0203
check outbox_state_and_kind_checks_widened check_outbox_checks
check triggers_t1_to_t7_present_enabled_plpgsql_invoker check_triggers
check gowa_presend_class_seed_is_local_log_only check_presend_seed
check toolaah_app_revokes_and_guards check_app_role
check lock_order_txt_is_the_18_line_list check_lock_order

admin "drop database $CHECK_DB" >/dev/null
admin "drop database if exists $NO0203_DB" >/dev/null
exit "$failed"
