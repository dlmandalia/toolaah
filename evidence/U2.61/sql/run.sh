#!/usr/bin/env bash
# U2.61 SQL evidence: applies every contracts/sql migration in order to a scratch database on the
# compose.test.yml `db` profile Postgres and runs the psql checks a-h (spec Req 9).
#
# Run: bash evidence/U2.61/sql/run.sh 2>&1 | tee evidence/U2.61/sql-linux.log
#
# Needs the running toolaah-test db profile (`docker compose -f compose.test.yml --profile db up -d`)
# and docker. psql runs inside the Postgres container as the superuser over its local socket, so no
# password or secret file is read. The scratch database toolaah_u261_check is dropped and recreated, and
# dropped again at the end; toolaah_test is never touched. "As toolaah_app" checks use SET ROLE
# toolaah_app, so they run with exactly that role's grants.
#
# Order: migrations below 0215 (0214_delivery_net and 0214_note_settlement_nullable included), then
# 00_seed.sql (no stand-ins), then 0215 onward (the four owned files timed: check a), then
# 10_fixtures.sql, b_backfill.sql, d_allowed.sql (commits the nets c attacks), c_attacks.sql,
# c_commit.sql, the two concurrent credits (c), ef_a11_role.sql, g_alloc.sql, h_view.sql. Every case
# prints one PASS line; any failure stops the run with a non-zero exit.
set -euo pipefail

CONTAINER=${U261_PG_CONTAINER:-toolaah-test-toolaah-postgres-1}
DB=toolaah_u261_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
WORK=/tmp/u261-evidence
OWNED=(0214_delivery_net.sql 0215_net_ask_event_note.sql 0216_trade_delivery_v_net.sql 0217_delivery_net_alloc_v.sql)

echo "U2.61 SQL evidence: $(date -u +%FT%TZ), commit $(git -C "$ROOT" rev-parse --short HEAD)"
echo "container: $CONTAINER ($(docker exec "$CONTAINER" psql -U postgres -d postgres -Atc 'select version()'))"

docker exec "$CONTAINER" rm -rf "$WORK"
docker exec "$CONTAINER" mkdir -p "$WORK/sql" "$WORK/checks"
for f in "$ROOT"/contracts/sql/*.sql; do docker cp -q "$f" "$CONTAINER:$WORK/sql/"; done
for f in "$ROOT"/evidence/U2.61/sql/*.sql; do docker cp -q "$f" "$CONTAINER:$WORK/checks/"; done

admin() { docker exec "$CONTAINER" psql -X -q -U postgres -d postgres -v ON_ERROR_STOP=1 -c "$1"; }
psql_db() { docker exec "$CONTAINER" psql -X -q -U postgres -d "$DB" -v ON_ERROR_STOP=1 -v VERBOSITY=terse "$@"; }
run() {
  echo "=== $1"
  psql_db -c "set client_min_messages = notice" -f "$WORK/$1" 2>&1
}
now_ms() { echo $(( $(date +%s%N) / 1000000 )); }

admin "drop database if exists $DB"
admin "create database $DB"

owned_ms=0
# An owned file is timed on the server clock: one psql session reads clock_timestamp() before and after
# the file (DDL prints nothing under -q), so docker exec start-up is not counted.
SERVER_MS="select (extract(epoch from clock_timestamp()) * 1000)::bigint"
apply() {
  local name=$1 out t0 t1
  for o in "${OWNED[@]}"; do
    if [[ $name == "$o" ]]; then
      out=$(psql_db -At -c "$SERVER_MS" -f "$WORK/sql/$name" -c "$SERVER_MS")
      t0=$(head -n1 <<<"$out")
      t1=$(tail -n1 <<<"$out")
      owned_ms=$(( owned_ms + t1 - t0 ))
      echo "apply $name ($(( t1 - t0 )) ms server time, owned)"
      return
    fi
  done
  psql_db -f "$WORK/sql/$name" > /dev/null
  echo "apply $name"
}

for f in "$ROOT"/contracts/sql/0*.sql; do
  name=$(basename "$f")
  if [[ $name < 0215 ]]; then apply "$name"; fi
done
run checks/00_seed.sql
for f in "$ROOT"/contracts/sql/0*.sql; do
  name=$(basename "$f")
  if [[ ! $name < 0215 ]]; then apply "$name"; fi
done

# a: migrate time of the four owned files (server clock, summed).
echo "=== a: migrate time"
if (( owned_ms < 2000 )); then
  echo "PASS a: migrate time 0214_delivery_net + 0215 + 0216 + 0217 = ${owned_ms} ms (< 2000 ms)"
else
  echo "FAIL a: migrate time 0214_delivery_net + 0215 + 0216 + 0217 = ${owned_ms} ms (budget 2000 ms)"
  exit 1
fi

run checks/10_fixtures.sql
run checks/b_backfill.sql
run checks/d_allowed.sql
run checks/c_attacks.sql
run checks/c_commit.sql

# c: two concurrent credits on DO 606 (AWAIT_PICK, net_e4 -2000, no credit yet). A inserts 1500 and holds
# its transaction (and the net row lock trg_dnc_cap took) for 3 s; B inserts 1000 meanwhile. B must wait
# for A, then see A's 1500 and be refused: the cap holds across sessions.
echo "=== c: two concurrent credits"
psql_db -c "BEGIN; SET LOCAL ROLE toolaah_app;
  INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4)
  VALUES ((SELECT id FROM delivery_net WHERE do_id = 606), (SELECT id FROM trade WHERE ref = 'M-606-1'), 41, 1500);
  SELECT pg_sleep(3); COMMIT;" > /dev/null &
holder=$!
sleep 1
t0=$(now_ms)
notices() { grep 'NOTICE\|ERROR' <<<"$1" || true; }
if ! out=$(psql_db -c "set client_min_messages = notice" -c "SET ROLE toolaah_app" \
  -c "SELECT u261_case('c', 'concurrent credit 1000 while 1500 is in flight on DO 606 (cap 2000)',
      \$q\$INSERT INTO delivery_net_credit (net_id, trade_id, receipt_id, credit_e4) VALUES ((SELECT id FROM delivery_net WHERE do_id = 606), (SELECT id FROM trade WHERE ref = 'M-606-2'), 42, 1000)\$q\$,
      'P0001', 'toolaah:net_immut')" 2>&1); then
  notices "$out"; wait "$holder"; exit 1
fi
notices "$out"
waited=$(( $(now_ms) - t0 ))
wait "$holder"
if ! out=$(psql_db -c "set client_min_messages = notice" -c "SELECT u261_assert('c', 'concurrent credits: B waited for A''s net row lock, total credit stays within the cap',
    $waited >= 1000 AND (SELECT sum(credit_e4) FROM delivery_net_credit WHERE net_id = (SELECT id FROM delivery_net WHERE do_id = 606)) = 1500,
    'B waited $waited ms; DO 606 credit total ' || (SELECT sum(credit_e4) FROM delivery_net_credit WHERE net_id = (SELECT id FROM delivery_net WHERE do_id = 606)))" 2>&1); then
  notices "$out"; exit 1
fi
notices "$out"

run checks/ef_a11_role.sql
run checks/g_alloc.sql
run checks/h_view.sql

admin "drop database $DB"
docker exec "$CONTAINER" rm -rf "$WORK"
echo "U2.61 SQL evidence: all checks passed"
