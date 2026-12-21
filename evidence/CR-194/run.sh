#!/usr/bin/env bash
# CR-194 evidence run: the M21 handoff p99 benches and the C-N1 / U0.13 lock-order tests
# (crates/toolaah-outbox/tests/m21_handoff_bench) on a throwaway PostgreSQL 16.
#
# Run: bash evidence/CR-194/run.sh 2>&1 | tee evidence/CR-194/linux.log
#
# Starts a trust-auth postgres:16 container cr194-pg16-<pid> on 127.0.0.1:$CR194_PG_PORT (default
# 58194) with track_commit_timestamp=on, runs the target with --include-ignored, writes
# summary.json (from the CR194-RESULT lines) and pg_locks.txt (from the CR194-PG_LOCKS blocks) next
# to this script, and removes that one container on every exit path. No other container is named.
set -uo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$DIR/../.." && pwd)"
PORT=${CR194_PG_PORT:-58194}
NAME="cr194-pg16-$$"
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

# Each CR194-* marker may follow cargo's "test <name> ... " prefix on the same line.
results=$(grep -o 'CR194-RESULT {.*}' "$out" | sed 's/^CR194-RESULT /    /; $!s/$/,/')
{
  echo "{"
  echo "  \"date\": \"$DATE\","
  echo "  \"commit\": \"$(git rev-parse HEAD)\","
  echo "  \"postgres\": \"$POSTGRES\","
  echo "  \"results\": ["
  [ -n "$results" ] && echo "$results"
  echo "  ]"
  echo "}"
} >"$DIR/summary.json"
awk '/CR194-PG_LOCKS-BEGIN/ { sub(/^.*CR194-PG_LOCKS-BEGIN/, "CR194-PG_LOCKS-BEGIN"); on = 1 }
     on { print }
     /CR194-PG_LOCKS-END/ { on = 0 }' "$out" >"$DIR/pg_locks.txt"
rm -f "$out"
echo "wrote $DIR/summary.json ($(grep -c '"name"' "$DIR/summary.json") results) and $DIR/pg_locks.txt ($(grep -c 'CR194-PG_LOCKS-BEGIN' "$DIR/pg_locks.txt") blocks)"
echo "result: $([ "$status" -eq 0 ] && echo ok || echo FAILED)"
exit "$status"
