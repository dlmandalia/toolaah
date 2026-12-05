#!/usr/bin/env bash
# U2.50 check: applies every contracts/sql/0*.sql in numeric order (0206-0208 included) to a throwaway
# PostgreSQL 16 database and checks CR-032: 0206_invoice.sql (invoice, invoice_adjust, invoice_bind_prompt,
# note ADJUSTED), 0207_dest_jid_banner.sql (dest_jid, banner, ask/outbox CHECK widenings, FR-60 seed) and
# 0208_invoice_query_guards.sql (triggers T1-T9 + T2c, grants and revokes), plus the 22-line
# contracts/sql/lock_order.txt. Sources: 04-lld/09-delta-v048-data.md §1, §2, §4; 09-delta-v048-txn.md.
#
# Usage: bash evidence/U2.50/check_sql.sh <superuser URL to a maintenance db>
#   e.g. bash evidence/U2.50/check_sql.sh postgresql://postgres@localhost:5432/postgres
# Needs only psql and git. Reads no environment variables and no secret files.
# Prints one PASS/FAIL line per check; exits non-zero if any check fails.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <superuser URL to a maintenance database>" >&2
  exit 2
fi

SU_URL=$1
CHECK_DB=toolaah_u250_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
SQL_DIR="$ROOT/contracts/sql"
NEW_SQL=(0206_invoice.sql 0207_dest_jid_banner.sql 0208_invoice_query_guards.sql)
APPLY_BUDGET_MS=2000
# Used only when the base has no fr60_bullion_jid setting row (inserted after 0206, before 0207).
BULLION_SEED='"bullion@g.us"'
LOCK_ORDER_NAMES="msg_claim booking_post trade receipt bar allocation excess_entry doc doc_version invoice
invoice_bind_prompt series settlement note note_number invoice_adjust ask banner outbox party setting ledger_head"
TRIGGERS="invoice:trg_inv_transition invoice:trg_inv_current_parent invoice:trg_inv_no_cycle invoice:trg_inv_no_del
invoice_adjust:trg_adjust_append note:trg_note_adjusted note:trg_note_adj_ref dest_jid:trg_dest_jid_pin
outbox:trg_outbox_qe outbox:trg_outbox_qe_del outbox:trg_qe_banner"
DEFERRED="trg_inv_current_parent trg_inv_no_cycle trg_note_adj_ref trg_qe_banner"
NEW_TABLES="banner dest_jid invoice invoice_adjust invoice_bind_prompt"

base="${SU_URL%%\?*}"
query="${SU_URL#"$base"}"
if [[ ! $base =~ ^postgres(ql)?://[^/]+/[^/]*$ ]]; then
  echo "error: URL must be postgresql://<user>@<host>[:port]/<db>[?params]" >&2
  exit 2
fi
CHECK_URL="${base%/*}/$CHECK_DB$query"

admin() { psql -X -d "$SU_URL" -q -v ON_ERROR_STOP=1 -c "set client_min_messages = warning" -c "$1"; }

# Runs each argument as one statement in a single session on the check db; strips \r (Windows psql).
# Errors print as `ERROR:  <sqlstate>: <message>`.
run_sql() {
  local args=() s
  for s in "$@"; do args+=(-c "$s"); done
  psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -v VERBOSITY=verbose \
    -c "set client_encoding = 'UTF8'" "${args[@]}" 2>&1 | tr -d '\r'
}

# expect_value <expected output> <sql>...
expect_value() {
  local expected=$1 out
  shift
  out=$(run_sql "$@") || { echo "  [$*] failed: [$out]" >&2; return 1; }
  [[ $out == "$expected" ]] || { echo "  expected [$expected] got [$out] for [$*]" >&2; return 1; }
}

# expect_ok <sql>...: the statements succeed.
expect_ok() {
  local out
  out=$(run_sql "$@") || { echo "  [$*] failed: [$out]" >&2; return 1; }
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

# apply <file>: applies one migration with ON_ERROR_STOP=1, as UTF-8.
apply() {
  psql -X -d "$CHECK_URL" -q -v ON_ERROR_STOP=1 -c "set client_encoding = 'UTF8'" -c "set client_min_messages = warning" \
    -f "$SQL_DIR/$1" >"$TMP_DIR/apply.out" 2>&1 \
    || { echo "  $1 failed to apply: $(tr -d '\r' <"$TMP_DIR/apply.out" | head -n 5)" >&2; return 1; }
}

# apply_timed: applies 0206, the fr60_bullion_jid seed (only if the base has none), 0207 and 0208 in one
# session; prints the server-side apply time in ms (psql start-up is not counted).
apply_timed() {
  psql -X -d "$CHECK_URL" -q -At -v ON_ERROR_STOP=1 -c "set client_encoding = 'UTF8'" \
    -c "set client_min_messages = warning" \
    -c "create temp table u250_t0 as select clock_timestamp() as t" \
    -f "$SQL_DIR/${NEW_SQL[0]}" \
    -c "insert into setting (key, ver, value, set_by) select 'fr60_bullion_jid', 1, '$BULLION_SEED', 'u250-check'
          where not exists (select 1 from setting where key = 'fr60_bullion_jid')" \
    -f "$SQL_DIR/${NEW_SQL[1]}" -f "$SQL_DIR/${NEW_SQL[2]}" \
    -c "select round(extract(epoch from clock_timestamp() - t) * 1000)::int from u250_t0" >"$TMP_DIR/apply.out" 2>&1 \
    || { echo "  ${NEW_SQL[*]} failed to apply: $(tr -d '\r' <"$TMP_DIR/apply.out" | head -n 5)" >&2; return 1; }
  tr -d '\r' <"$TMP_DIR/apply.out" | tail -n 1
}

TMP_DIR=$(mktemp -d)
trap 'rm -rf "$TMP_DIR"' EXIT

APP="set role toolaah_app"
BULLION="(select value #>> '{}' from setting where key = 'fr60_bullion_jid' order by ver desc limit 1)"

# ---- checks -----------------------------------------------------------------

# Migrate up: all files in numeric order; 0206+0207+0208 apply time (server side, one session) < 2 s.
check_migrate_up() {
  local f ms=
  for f in "${NEW_SQL[@]}"; do
    [[ -f $SQL_DIR/$f ]] || { echo "  missing $f" >&2; return 1; }
  done
  while IFS= read -r f; do
    if [[ $f == "${NEW_SQL[0]}" ]]; then
      ms=$(apply_timed) || return 1
    elif [[ $f != "${NEW_SQL[1]}" && $f != "${NEW_SQL[2]}" ]]; then
      apply "$f" || return 1
    fi
  done < <(migrations)
  [[ $ms =~ ^[0-9]+$ ]] || { echo "  apply time: [$ms]" >&2; return 1; }
  echo "  apply_ms 0206+0207+0208: $ms (budget < $APPLY_BUDGET_MS)"
  ((ms < APPLY_BUDGET_MS)) || { echo "  0206-0208 took $ms ms" >&2; return 1; }
}

# T1-T9 + T2c: each trigger is on its table and enabled; T2, T2c, T5b, T9 are deferred constraint
# triggers; every function is plpgsql and security invoker.
check_triggers() {
  local want got t names=
  for t in $TRIGGERS; do names+="${names:+, }'${t#*:}'"; done
  want=$(tr ' ' '\n' <<<"$TRIGGERS" | sed '/^$/d' | sed 's/$/:O/' | LC_ALL=C sort)
  got=$(run_sql "select c.relname || ':' || t.tgname || ':' || t.tgenabled::text from pg_trigger t
      join pg_class c on c.oid = t.tgrelid
      where not t.tgisinternal and t.tgname in ($names)") \
    || { echo "  [$got]" >&2; return 1; }
  got=$(LC_ALL=C sort <<<"$got")
  [[ $got == "$want" ]] || { echo "  triggers: [$got]" >&2; return 1; }
  for t in $DEFERRED; do
    expect_value "t" "select tgdeferrable and tginitdeferred and tgconstraint <> 0 from pg_trigger
        where tgname = '$t'" || return 1
  done
  expect_value 0 "select count(*) from pg_trigger t join pg_proc p on p.oid = t.tgfoid
      where not t.tgisinternal and t.tgname in ($names)
        and (p.prosecdef or p.prolang <> (select oid from pg_language where lanname = 'plpgsql'))" || return 1
}

# data §1 CHECKs and unique indexes (R1, R2, R4, R24, R28) as toolaah_app; T3 delete denial as owner.
check_invoice_constraints() {
  local id
  expect_error 23514 "" "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current, booking_id)
      values (1, 'U250-1', '2026-27', 'CURRENT', true, 5)" || return 1
  expect_error 23514 "" "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id)
      values (1, 'U250-2', '2026-27', 'CURRENT', true, 7)" || return 1
  id=$(run_sql "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current)
      values (1, 'U250-3', '2026-27', 'RECEIVED', false) returning id") || { echo "  [$id]" >&2; return 1; }
  [[ $id =~ ^[0-9]+$ ]] || { echo "  received insert: [$id]" >&2; return 1; }
  expect_error 23514 "" "$APP" "update invoice set supersedes_id = id, version = version + 1 where id = $id" || return 1
  expect_ok "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id, booking_id)
      values (1, 'U250-4', '2026-27', 'CURRENT', true, 7, 5)" || return 1
  expect_error 23505 "" "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id, booking_id)
      values (1, 'U250-5', '2026-27', 'CURRENT', true, 7, 5)" || return 1
  expect_ok "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id, booking_id)
      values (1, 'U250-6', '2026-27', 'CURRENT', true, 8, 5)" \
    "insert into invoice (issuer_id, invoice_no, fy, status, is_current, party_id, do_id)
      values (1, 'U250-7', '2026-27', 'CURRENT', true, 8, 5)" || return 1
  expect_error P0001 "toolaah:" "delete from invoice where id = $id" || return 1
  expect_value 1 "select count(*) from invoice where id = $id" || return 1
}

# T4: invoice_adjust is append-only, also for the owner.
check_adjust_append_only() {
  local a b
  a=$(run_sql "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current)
      values (2, 'U250-A', '2026-27', 'RECEIVED', false) returning id") || { echo "  [$a]" >&2; return 1; }
  b=$(run_sql "$APP" "insert into invoice (issuer_id, invoice_no, fy, status, is_current)
      values (2, 'U250-B', '2026-27', 'RECEIVED', false) returning id") || { echo "  [$b]" >&2; return 1; }
  expect_ok "$APP" "insert into invoice_adjust (old_invoice_id, new_invoice_id, delta_paise, actor, at)
      values ($a, $b, -3712, 'u250', now())" || return 1
  expect_error P0001 "toolaah:" "update invoice_adjust set delta_paise = 0 where old_invoice_id = $a" || return 1
  expect_error P0001 "toolaah:" "delete from invoice_adjust where old_invoice_id = $a" || return 1
  expect_value -3712 "select delta_paise from invoice_adjust where old_invoice_id = $a" || return 1
}

# FR-60 seed and T6 (R14-R16, R29): versions start at 1 and bump by 1; the Bullion JID is pinned while
# any booking_post is live (state not in POSTED, DROPPED).
check_dest_jid() {
  expect_value "lks_group|1" "select class, allowlist_version from dest_jid where jid = $BULLION" || return 1
  expect_error P0001 "toolaah:" "$APP" "insert into dest_jid values ('u250-admin@s.whatsapp.net', 'dipen_admin', 2)" \
    || return 1
  expect_ok "$APP" "insert into dest_jid values ('u250-admin@s.whatsapp.net', 'dipen_admin', 1)" || return 1
  expect_error P0001 "toolaah:" "$APP" "update dest_jid set class = 'lks_group' where jid = $BULLION" || return 1
  expect_value 0 "select count(*) from booking_post where state not in ('POSTED', 'DROPPED')" || return 1
  expect_ok "$APP" "update dest_jid set allowlist_version = allowlist_version + 1 where jid = $BULLION" || return 1
  expect_value 2 "select allowlist_version from dest_jid where jid = $BULLION" || return 1
  expect_ok "insert into booking_post (idem_key, dup_key, state, chat_jid, trade_day, payload, payload_sha256)
      values ('u250-bp', '\\x01', 'SENDING', 'lks@g.us', '2026-12-05', '{}', '\\x00')" || return 1
  expect_error P0001 "toolaah:" "delete from dest_jid where jid = $BULLION" || return 1
  expect_error P0001 "toolaah:" "$APP" "update dest_jid set class = 'dipen_admin', allowlist_version = allowlist_version + 1
      where jid = $BULLION" || return 1
  expect_value "lks_group|2" "select class, allowlist_version from dest_jid where jid = $BULLION" || return 1
}

# T9 (R26) at COMMIT, the escalate txn shape, and the outbox CHECKs / T7 for kind query_escalate.
check_query_escalate() {
  local ask out ob
  ask=$(run_sql "insert into ask (q_no, kind, chat_jid, payload, state)
      values ('U250-Q1', 'alias', 'lks@g.us', '{}', 'OPEN') returning id") || { echo "  [$ask]" >&2; return 1; }
  [[ $ask =~ ^[0-9]+$ ]] || { echo "  ask: [$ask]" >&2; return 1; }
  # The INSERT itself succeeds; the COMMIT is what fails.
  if out=$(run_sql "$APP" "begin" "insert into outbox (kind, payload, ask_id, dest_class)
      values ('query_escalate', '{}', $ask, 'dipen_admin')" "select 'inserted'" "commit"); then
    echo "  outbox query_escalate without banner committed: [$out]" >&2
    return 1
  fi
  [[ $out == *inserted*"ERROR:  P0001: toolaah:"* ]] || { echo "  no-banner commit: [$out]" >&2; return 1; }
  expect_value 0 "select count(*) from outbox where kind = 'query_escalate'" || return 1
  ob=$(run_sql "$APP" "begin" "update ask set state = 'ESCALATED', version = version + 1 where id = $ask and state = 'OPEN'" \
    "insert into banner (ask_id, at, actor) values ($ask, now(), 'ui:u250')" \
    "insert into outbox (kind, payload, ask_id, dest_class) values ('query_escalate', '{}', $ask, 'dipen_admin')
       returning id" "commit") || { echo "  escalate txn: [$ob]" >&2; return 1; }
  [[ $ob =~ ^[0-9]+$ ]] || { echo "  escalate txn: [$ob]" >&2; return 1; }
  expect_error P0001 "toolaah:" "$APP" "update outbox set state = 'DEAD' where id = $ob" || return 1
  expect_error 23514 "" "$APP" "update outbox set state = 'CLAIMED', claim_until = clock_timestamp() + interval '10 s'
      where id = $ob" || return 1
  expect_ok "$APP" "update outbox set state = 'CLAIMED', claim_until = clock_timestamp() + interval '10 s',
      allowlist_version = 1, dest_jid = 'u250-admin@s.whatsapp.net' where id = $ob" || return 1
  expect_error P0001 "toolaah:" "$APP" "update outbox set state = 'NEW' where id = $ob" || return 1
  expect_value "CLAIMED" "select state from outbox where id = $ob" || return 1
}

# data §4 (R21, R22): toolaah_app does not own the tables and cannot TRUNCATE, disable triggers or DELETE.
check_app_revokes() {
  local t
  for t in invoice outbox dest_jid banner note; do
    expect_error 42501 "" "$APP" "truncate $t" || return 1
  done
  expect_error 42501 "" "$APP" "alter table invoice disable trigger all" || return 1
  expect_error 42501 "" "$APP" "delete from dest_jid" || return 1
  expect_value "" "select t || ':' || p from unnest(array['invoice', 'invoice_adjust', 'invoice_bind_prompt', 'dest_jid',
        'banner', 'outbox', 'note']) t, unnest(array['TRUNCATE', 'TRIGGER', 'REFERENCES']) p
      where has_table_privilege('toolaah_app', t, p)
      union all select t || ':DELETE' from unnest(array['invoice', 'banner', 'dest_jid']) t
      where has_table_privilege('toolaah_app', t, 'DELETE')" || return 1
  expect_value "" "select tablename || ':' || tableowner from pg_tables where schemaname = 'public'
      and tablename in ('$(sed "s/ /','/g" <<<"$NEW_TABLES")') and tableowner <> current_user" || return 1
}

check_lock_order() {
  local got t
  [[ -f $SQL_DIR/lock_order.txt ]] || { echo "  missing lock_order.txt" >&2; return 1; }
  got=$(tr -d '\r' <"$SQL_DIR/lock_order.txt" | tr '\n' ' ')
  [[ $got == "$(tr '\n' ' ' <<<"$LOCK_ORDER_NAMES") " ]] || { echo "  lock_order.txt: [$got]" >&2; return 1; }
  for t in $LOCK_ORDER_NAMES; do
    expect_value 1 "select count(*) from pg_tables where schemaname = 'public' and tablename = '$t'" || return 1
  done
}

# No migration that exists on origin/main is edited by this branch.
check_merged_unchanged() {
  local f n=0
  while IFS= read -r f; do
    [[ $f == *.sql ]] || continue
    n=$((n + 1))
    git -C "$ROOT" diff --quiet origin/main...HEAD -- "$f" || { echo "  $f differs from origin/main" >&2; return 1; }
  done < <(git -C "$ROOT" ls-tree --name-only origin/main contracts/sql/)
  ((n > 0)) || { echo "  no contracts/sql/*.sql on origin/main" >&2; return 1; }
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

check migrate_up_all_and_0206_0208_under_2s check_migrate_up
check triggers_compile_and_enabled check_triggers
check invoice_constraints check_invoice_constraints
check invoice_adjust_append_only check_adjust_append_only
check dest_jid_seed_and_fr60_pin check_dest_jid
check query_escalate_banner_at_commit check_query_escalate
check app_revoke_truncate_trigger check_app_revokes
check lock_order_22_and_tables_exist check_lock_order
check merged_migrations_unchanged check_merged_unchanged

admin "drop database $CHECK_DB" >/dev/null
exit "$failed"
