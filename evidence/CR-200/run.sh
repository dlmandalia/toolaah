#!/usr/bin/env bash
# CR-200 evidence run: the unchanged M21 handoff benches and lock-order tests
# (crates/toolaah-outbox/tests/m21_handoff_bench, the CR-194 command) against the D1 read_gate guard,
# plus the D2 probe: SHARE_SWITCH as toolaah_app after every contracts/sql/*.sql (0228 included).
#
# Run: bash evidence/CR-200/run.sh 2>&1 | tee evidence/CR-200/linux.log
#
# Starts a trust-auth postgres:16 container cr200-pg16-<pid> on 127.0.0.1:$CR200_PG_PORT (default
# 58200) with track_commit_timestamp=on, runs the target with --include-ignored, then the probe in
# its own database, writes summary.json (the CR194-RESULT lines and the probe outcome) and
# pg_locks.txt (the CR194-PG_LOCKS blocks) next to this script, and removes that one container on
# every exit path. No other container is named. evidence/CR-194/ is never written.
set -uo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$DIR/../.." && pwd)"
PORT=${CR200_PG_PORT:-58200}
NAME="cr200-pg16-$$"
cd "$ROOT" || exit 1
unset TOOLAAH_TEST_PG_URL TOOLAAH_TEST_DB_URL

trap 'docker rm -f "$NAME" >/dev/null 2>&1' EXIT

DATE="$(date -u +%FT%TZ)"
echo "date: $DATE"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "commit: $(git rev-parse --short HEAD) ($(git branch --show-current))"

docker run -d --name "$NAME" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  -p "127.0.0.1:$PORT:5432" postgres:16 -c track_commit_timestamp=on >/dev/null \
  || { echo "docker run failed"; exit 1; }
# The image restarts the server after init; wait for the post-init log line.
for _ in $(seq 60); do docker logs "$NAME" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
for _ in $(seq 60); do docker exec "$NAME" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
POSTGRES="$(docker exec "$NAME" postgres --version)"
echo "postgres: $POSTGRES"
echo "container: $NAME on 127.0.0.1:$PORT (trust, no password, track_commit_timestamp=on)"
export TOOLAAH_TEST_PG_URL="postgres://postgres@127.0.0.1:$PORT/postgres"
echo "TOOLAAH_TEST_PG_URL=$TOOLAAH_TEST_PG_URL"

cmd="cargo test -p toolaah-outbox --locked --features pg-tests --test m21_handoff_bench -- --include-ignored --nocapture --test-threads=1"
echo "\$ $cmd"
out="$(mktemp)"
$cmd 2>&1 | tee "$out"
status=${PIPESTATUS[0]}
echo "exit: $status"

# D2 probe: a separate database, every migration as the postgres owner, one seeded party and switch
# row, then SHARE_SWITCH (the read_gate text) as toolaah_app.
DB=cr200_probe
psql_owner() { docker exec -i "$NAME" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d "$DB" "$@"; }
psql_app() { docker exec -i "$NAME" psql -X -q -At -v ON_ERROR_STOP=1 -U toolaah_app -d "$DB" "$@"; }
probe_status=0
echo "probe: createdb $DB"
docker exec "$NAME" createdb -U postgres "$DB" || probe_status=1
for f in contracts/sql/*.sql; do
  [ "$probe_status" -eq 0 ] || break
  psql_owner <"$f" >/dev/null || { echo "probe: apply $f failed"; probe_status=1; }
done
[ "$probe_status" -eq 0 ] && echo "probe: applied $(ls contracts/sql/*.sql | wc -l) migrations as postgres (last $(ls contracts/sql/*.sql | tail -1))"
PID="$(psql_owner -At -c "with le as (insert into legal_entity (name, gstin) values ('CR-200 probe', '27AAAAA0000A1Z5') returning id),
  p as (insert into party (code, display_name, legal_entity_id) select 'CR200-P1', 'CR-200 probe', id from le returning id),
  s as (insert into party_send_switch (party_id, send_on) select id, true from p returning party_id)
  select party_id from s")" || probe_status=1
echo "probe: seeded party_id=$PID with party_send_switch.send_on=true as postgres"

user="$(psql_app -c 'select current_user' 2>&1)"
echo "probe: select current_user -> $user"
lock_sql="SELECT CASE WHEN send_on THEN 1 ELSE 0 END::bigint FROM party_send_switch WHERE party_id = $PID ORDER BY party_id FOR SHARE"
echo "probe: as toolaah_app: BEGIN; $lock_sql; COMMIT;"
lock_err="$(mktemp)"
lock_out="$(printf '\\set VERBOSITY verbose\nBEGIN;\n%s;\nCOMMIT;\n' "$lock_sql" | psql_app 2>"$lock_err")"
lock_status=$?
cat "$lock_err"
echo "probe: locked rows -> ${lock_out:-<none>} (psql exit $lock_status)"
rows=$(printf '%s' "$lock_out" | grep -c .)
sqlstate="$(grep -oE 'ERROR: +[0-9A-Z]{5}' "$lock_err" | grep -oE '[0-9A-Z]{5}$' | head -1)"
echo "probe: sqlstate -> ${sqlstate:-none}"
rm -f "$lock_err"
privs="$(psql_app -c "select has_table_privilege('toolaah_app', 'party_send_switch', 'SELECT'),
  has_table_privilege('toolaah_app', 'party_send_switch', 'UPDATE'),
  has_table_privilege('toolaah_app', 'party_send_switch', 'DELETE'),
  has_table_privilege('toolaah_app', 'party_send_switch', 'TRUNCATE')" 2>&1)"
echo "probe: has_table_privilege(toolaah_app, party_send_switch, SELECT|UPDATE|DELETE|TRUNCATE) -> $privs"
IFS='|' read -r p_sel p_upd p_del p_tru <<<"$privs"
b() { [ "$1" = t ] && echo true || echo false; }
pass=false
[ "$probe_status" -eq 0 ] && [ "$user" = toolaah_app ] && [ "$lock_status" -eq 0 ] && [ "$rows" -eq 1 ] \
  && [ -z "$sqlstate" ] && [ "$privs" = 't|t|f|f' ] && pass=true
echo "probe: pass -> $pass"
[ "$pass" = true ] || probe_status=1
probe="    {\"name\":\"share_switch_as_toolaah_app\",\"current_user\":\"$user\",\"rows\":$rows,\
\"sqlstate\":$([ -n "$sqlstate" ] && echo "\"$sqlstate\"" || echo null),\
\"select\":$(b "$p_sel"),\"update\":$(b "$p_upd"),\"delete\":$(b "$p_del"),\"truncate\":$(b "$p_tru"),\
\"pass\":$pass}"

# Each CR194-* marker may follow cargo's "test <name> ... " prefix on the same line.
results=$(grep -o 'CR194-RESULT {.*}' "$out" | sed 's/^CR194-RESULT /    /; s/$/,/')
{
  echo "{"
  echo "  \"date\": \"$DATE\","
  echo "  \"commit\": \"$(git rev-parse HEAD)\","
  echo "  \"postgres\": \"$POSTGRES\","
  echo "  \"results\": ["
  [ -n "$results" ] && echo "$results"
  echo "$probe"
  echo "  ]"
  echo "}"
} >"$DIR/summary.json"
awk '/CR194-PG_LOCKS-BEGIN/ { sub(/^.*CR194-PG_LOCKS-BEGIN/, "CR194-PG_LOCKS-BEGIN"); on = 1 }
     on { print }
     /CR194-PG_LOCKS-END/ { on = 0 }' "$out" >"$DIR/pg_locks.txt"
rm -f "$out"
echo "wrote $DIR/summary.json ($(grep -c '"name"' "$DIR/summary.json") results) and $DIR/pg_locks.txt ($(grep -c 'CR194-PG_LOCKS-BEGIN' "$DIR/pg_locks.txt") blocks)"
[ "$status" -eq 0 ] && [ "$probe_status" -eq 0 ] && final=0 || final=1
echo "result: $([ "$final" -eq 0 ] && echo ok || echo FAILED)"
exit "$final"
