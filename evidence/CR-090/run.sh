#!/usr/bin/env bash
# CR-090 evidence run: the files touched against origin/main (spec AC1), G-61-12 (AC2), the psql probes on a
# fresh database (AC3), a second apply of 0224 (AC4), the grep and the privilege dump before and after 0224
# (AC5), the postgres suites of the crates that touch trade (AC6) and the CR-034 e2e tests (AC7).
# `run.sh <worktree> red` runs only the AC2 command, for red.log on the base (0224 absent).
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#        TOOLAAH_TEST_DB_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#          bash evidence/CR-090/run.sh <worktree> [red]
# TOOLAAH_TEST_PG_URL is read by the raw-SQL targets (delivery_net_g7 and friends); TOOLAAH_TEST_DB_URL by
# the per-schema pg suites of the other crates, which print SKIP and pass without it. AC6 runs with
# --no-fail-fast so that one failing target (G-61-12, see defects.md) does not hide the others.
# Needs cargo and psql (or docker exec into the server container, PSQL="docker exec -i <c> psql -U
# postgres") on PATH. The server must be a throwaway PostgreSQL 16 cluster: the run creates and drops
# database cr090_guard and the files create cluster roles. Prints the log body; the caller writes the
# header.
set -uo pipefail

wt=${1:?usage: run.sh <worktree> [red]}
mode=${2:-all}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
[[ $mode == red ]] || : "${TOOLAAH_TEST_DB_URL:?set TOOLAAH_TEST_DB_URL}"
cd "$wt" || exit 2
db=cr090_guard
mig=contracts/sql/0224_trade_short_over_stamp_guard.sql
read -r -a psql <<<"${PSQL:-psql $TOOLAAH_TEST_PG_URL}"
if [[ -n ${PSQL:-} ]]; then psql_db=("${psql[@]}" -d "$db"); else psql_db=(psql "${TOOLAAH_TEST_PG_URL%/*}/$db"); fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
g7=(cargo test -p toolaah-read --features postgres --locked --test delivery_net_g7 -- --ignored
  g61_12_over_stamp_breaks_identity)

# Every direct grant on a relation in public, for every grantee (PUBLIC included), sorted (CR-081).
dump_sql="select coalesce(r.rolname, 'PUBLIC') || '|' || c.relname || '|' || a.privilege_type
  from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  cross join lateral aclexplode(c.relacl) a
  left join pg_roles r on r.oid = a.grantee
  order by 1"
# toolaah_app's effective privileges on every relation in public, sorted (CR-081).
app_sql="select c.relname || '|' || p
  from pg_class c
  join pg_namespace n on n.oid = c.relnamespace and n.nspname = 'public'
  cross join unnest(array['SELECT', 'INSERT', 'UPDATE', 'DELETE', 'TRUNCATE', 'REFERENCES', 'TRIGGER']) p
  where c.relkind in ('r', 'p', 'v', 'm', 'f') and has_table_privilege('toolaah_app', c.oid, p)
  order by 1"
trigger_sql="select count(*) from pg_trigger where tgrelid = 'trade'::regclass and tgname = 'trg_trade_short_over_stamp'"

run() {
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s+(Compiling|Checking|Downloaded|Downloading) '
  echo "exit=${PIPESTATUS[0]}"
}

on_db() { "${psql_db[@]}" -X -q -v ON_ERROR_STOP=1 "$@"; }

apply() {
  on_db -f - <"$1" 2>&1 | grep -v '^NOTICE:'
  return "${PIPESTATUS[0]}"
}

dump() {
  on_db -Atc "$dump_sql" >"$tmp/$1.acl"
  on_db -Atc "$app_sql" >"$tmp/$1.app"
  echo "acl rows: $(wc -l <"$tmp/$1.acl"), toolaah_app effective rows: $(wc -l <"$tmp/$1.app")"
}

# A gold sell trade of 50000 (5.0 kg) with one RELEASED bar of $1, made by the owner; prints its id.
mk_trade() {
  on_db -Atc "with le as (insert into legal_entity (name, gstin) values ('CR090-$2', '27AAAAA0000A1Z5') returning id),
    p as (insert into party (code, display_name, legal_entity_id) select 'CR090-$2', 'CR090-$2', id from le returning id),
    t as (insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, tax_profile,
            promised_date, price_state, serial, ref, source, trade_day)
          select 'sell', 'regular', 'FIXED_MCX', p.id, c.id, 50000, '{}'::jsonb, date '2026-12-10', 'OPEN_UNPRICED',
            9000 + $2, 'CR090-$2', 'ui', date '2026-12-07' from p, commodity c where c.code = 'gold' returning id, commodity_id, counterparty_id),
    r as (insert into receipt (trade_id, received_at) select id, now() from t returning id),
    b as (insert into bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id)
          select t.commodity_id, 'CR090', $2, $1, r.id, 'CR090', t.counterparty_id from t, r returning id),
    a as (insert into allocation (bar_id, trade_id, state, delivery_date) select b.id, t.id, 'RELEASED', date '2026-12-07'
          from b, t returning trade_id)
    select trade_id from a" | head -1
}

# One statement as toolaah_app in autocommit; prints the SQLSTATE and the error lines.
as_app() {
  echo "toolaah_app: $1"
  printf '%s\n' "set role toolaah_app;" "$1;" '\echo SQLSTATE=:SQLSTATE' |
    on_db -v ON_ERROR_STOP=0 -v VERBOSITY=verbose -f - 2>&1 | grep -E '(SQLSTATE=|ERROR|DETAIL)'
}

state() {
  on_db -Atc "select 'trade ' || t.id || ': qty ' || t.qty || ', delivered ' || d.delivered_qty || ', closed_short_at '
    || coalesce(t.closed_short_at::text, 'NULL') || ', short_closed_qty ' || t.short_closed_qty || ', version ' || t.version
    from trade t join trade_delivery_v d on d.trade_id = t.id where t.id = $1" | sed 's/closed_short_at 20[^,]*/closed_short_at <set>/'
}

echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $wt"
echo "rustc: $(rustc --version)"
echo "server: $("${psql[@]}" -Atc 'select version()')"

if [[ $mode == red ]]; then
  echo
  echo "# AC2 red: G-61-12 on the base ($mig present: $([[ -f $mig ]] && echo yes || echo no))"
  run "${g7[@]}"
  exit 0
fi

echo
echo "# AC1: contracts/sql against origin/main ($(git rev-parse --short origin/main)) and the diff stat"
echo "\$ diff <(git ls-tree --name-only origin/main contracts/sql/) <(ls contracts/sql/)"
diff <(git ls-tree --name-only origin/main contracts/sql/ | sed 's|.*/||') <(ls contracts/sql/)
echo "\$ git diff --stat origin/main...HEAD"
git diff --stat origin/main...HEAD

echo
echo "# AC5 grep: grant|revoke|role|for update|for share outside comments"
echo "\$ grep -Ei 'grant|revoke|role|for update|for share' $mig | grep -v '^\\s*--'"
grep -Ei 'grant|revoke|role|for update|for share' "$mig" | grep -v '^\s*--' || echo "(no match outside comments)"

echo
echo "# Fresh database $db; every contracts/sql file except 0224 applied in name order as the owner"
"${psql[@]}" -X -q -c "set client_min_messages = warning" -c "drop database if exists $db" -c "create database $db" || exit 1
mapfile -t files < <(printf '%s\n' contracts/sql/*.sql | LC_ALL=C sort)
n=0
for f in "${files[@]}"; do
  [[ $f == "$mig" ]] && continue
  apply "$f" >/dev/null || { echo "apply failed: $f"; apply "$f"; exit 1; }
  n=$((n + 1))
done
echo "applied: $n files before 0224 (last: $(printf '%s\n' "${files[@]}" | grep -v '/0224_' | tail -1))"
dump before

echo
echo "# AC5 dump: apply 0224 as the owner, dump again, diff (- before, + after)"
echo "\$ psql -v ON_ERROR_STOP=1 -f $mig"
apply "$mig"
echo "exit=$?"
dump after1
cmp -s "$tmp/before.acl" "$tmp/after1.acl" && echo "acl dump identical before and after 0224" ||
  diff "$tmp/before.acl" "$tmp/after1.acl"
cmp -s "$tmp/before.app" "$tmp/after1.app" && echo "toolaah_app dump identical before and after 0224" ||
  diff "$tmp/before.app" "$tmp/after1.app"

echo
echo "# AC4: apply 0224 a second time"
echo "\$ psql -v ON_ERROR_STOP=1 -f $mig"
apply "$mig"
echo "exit=$?"
echo "\$ $trigger_sql"
on_db -Atc "$trigger_sql"

echo
echo "# AC3: probes on trades of qty 50000 with RELEASED bars of 48000 (stamps commit in autocommit)"
t1=$(mk_trade 48000 1)
t2=$(mk_trade 48000 2)
t3=$(mk_trade 51000 3)
echo "(a) stamp 2000 on trade $t1"
as_app "update trade set closed_short_at = clock_timestamp(), short_closed_qty = 2000 where id = $t1 and closed_short_at is null"
state "$t1"
echo "(b) stamp 2001 on trade $t2"
as_app "update trade set closed_short_at = clock_timestamp(), short_closed_qty = 2001 where id = $t2 and closed_short_at is null"
state "$t2"
echo "(c) version bump on trade $t3 (FR-55 extra: delivered 51000 > qty 50000)"
as_app "update trade set version = version + 1 where id = $t3"
state "$t3"

"${psql[@]}" -X -q -c "drop database $db"

echo
echo "# AC2: G-61-12"
run "${g7[@]}"

echo
echo "# AC7: the CR-034 / U2.56 e2e tests"
run cargo test -p toolaah-e2e --locked cr_034

echo
echo "# AC6: the postgres suites of the crates that touch trade"
for c in toolaah-trade toolaah-delivery toolaah-read toolaah-alloc toolaah-stock; do
  run cargo test -p "$c" --features postgres --locked --no-fail-fast -- --include-ignored
done
