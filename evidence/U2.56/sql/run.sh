#!/usr/bin/env bash
# U2.56 SQL evidence: applies every contracts/sql migration in order to a scratch database on the
# compose.test.yml `db` profile Postgres and runs the psql checks a-f (spec Req 17).
#
# Run: bash evidence/U2.56/sql/run.sh 2>&1 | tee evidence/U2.56/sql-linux.log
#
# Needs the running toolaah-test db profile (`docker compose -f compose.test.yml --profile db up -d`)
# and docker. psql runs inside the Postgres container as the superuser over its local socket, so no
# password or secret file is read. The scratch database toolaah_u256_check is dropped and recreated;
# toolaah_test is never touched. "As toolaah_app" checks use SET ROLE toolaah_app, so they run with
# exactly that role's grants.
#
# Order: migrations below 0210, then 00_prelude.sql (stand-ins for dependencies only when absent),
# then 0210 onward, then a_guards.sql, b_expiry.sql, cde_0213.sql, f_text.sql. Every check prints one
# PASS line; any failure stops the run with a non-zero exit.
set -euo pipefail

CONTAINER=${U256_PG_CONTAINER:-toolaah-test-toolaah-postgres-1}
DB=toolaah_u256_check
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
WORK=/tmp/u256-evidence

echo "U2.56 SQL evidence: $(date -u +%FT%TZ), commit $(git -C "$ROOT" rev-parse --short HEAD)"
echo "container: $CONTAINER ($(docker exec "$CONTAINER" psql -U postgres -d postgres -Atc 'select version()'))"

docker exec "$CONTAINER" rm -rf "$WORK"
docker exec "$CONTAINER" mkdir -p "$WORK/sql" "$WORK/checks"
for f in "$ROOT"/contracts/sql/*.sql; do docker cp -q "$f" "$CONTAINER:$WORK/sql/"; done
for f in "$ROOT"/evidence/U2.56/sql/*.sql; do docker cp -q "$f" "$CONTAINER:$WORK/checks/"; done
PREPARED=$(mktemp)
python3 -I "$ROOT/evidence/U2.56/sql/rust_consts.py" \
  "$ROOT/crates/toolaah-delivery/src/carry_settle_ask/hook.rs" \
  "$ROOT/crates/toolaah-delivery/src/carry_settle_ask/picks.rs" \
  "$ROOT/crates/toolaah-delivery/src/extra_short/closed_short_stamp.rs" > "$PREPARED"
docker cp -q "$PREPARED" "$CONTAINER:$WORK/checks/prepared.sql"
rm -f "$PREPARED"

admin() { docker exec "$CONTAINER" psql -X -q -U postgres -d postgres -v ON_ERROR_STOP=1 -c "$1"; }
run() {
  echo "=== $1"
  docker exec "$CONTAINER" psql -X -q -U postgres -d "$DB" -v ON_ERROR_STOP=1 \
    -v VERBOSITY=terse -c "set client_min_messages = notice" -f "$WORK/$1" 2>&1
}

admin "drop database if exists $DB"
admin "create database $DB"

for f in "$ROOT"/contracts/sql/0*.sql; do
  name=$(basename "$f")
  if [[ $name < 0210 ]]; then
    echo "apply $name"
    docker exec "$CONTAINER" psql -X -q -U postgres -d "$DB" -v ON_ERROR_STOP=1 -f "$WORK/sql/$name" > /dev/null
  fi
done
run checks/00_prelude.sql
for f in "$ROOT"/contracts/sql/0*.sql; do
  name=$(basename "$f")
  if [[ ! $name < 0210 ]]; then
    echo "apply $name"
    docker exec "$CONTAINER" psql -X -q -U postgres -d "$DB" -v ON_ERROR_STOP=1 -f "$WORK/sql/$name" 2>&1 | sed 's/^/  /'
  fi
done

run checks/a_guards.sql
run checks/b_expiry.sql
run checks/cde_0213.sql
run checks/f_text.sql

admin "drop database $DB"
docker exec "$CONTAINER" rm -rf "$WORK"
echo "U2.56 SQL evidence: all checks passed"
