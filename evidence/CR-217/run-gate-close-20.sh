#!/usr/bin/env bash
# CR-217 evidence run: the unchanged M21 handoff bench target (gate_close_20 included) against a
# throwaway PG16 with track_commit_timestamp=on, following evidence/CR-200/run.sh.
#
# Run: bash evidence/CR-217/run-gate-close-20.sh 2>&1 | tee evidence/CR-217/gate_close_20.log
#
# Starts a trust-auth postgres:16 container cr217-pg16-<pid> on a free 127.0.0.1 port picked at run
# time, runs the target with --include-ignored, and removes that one container on every exit path.
# No other container is named.
set -uo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$DIR/../.." && pwd)"
NAME="cr217-pg16-$$"
cd "$ROOT" || exit 1
unset TOOLAAH_TEST_PG_URL TOOLAAH_TEST_DB_URL
PORT="$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"

trap 'docker rm -f "$NAME" >/dev/null 2>&1' EXIT

echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "commit: $(git rev-parse --short HEAD) ($(git branch --show-current))"

echo "\$ docker run -d --name $NAME -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust -p 127.0.0.1:$PORT:5432 postgres:16 -c track_commit_timestamp=on"
docker run -d --name "$NAME" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  -p "127.0.0.1:$PORT:5432" postgres:16 -c track_commit_timestamp=on >/dev/null \
  || { echo "docker run failed"; exit 1; }
# The image restarts the server after init; wait for the post-init log line.
for _ in $(seq 60); do docker logs "$NAME" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
for _ in $(seq 60); do docker exec "$NAME" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
echo "postgres: $(docker exec "$NAME" postgres --version)"
echo "container: $NAME on 127.0.0.1:$PORT (trust, no password)"
echo "SHOW track_commit_timestamp -> $(docker exec "$NAME" psql -U postgres -tAc 'SHOW track_commit_timestamp')"
export TOOLAAH_TEST_PG_URL="postgres://postgres@127.0.0.1:$PORT/postgres"
echo "TOOLAAH_TEST_PG_URL=$TOOLAAH_TEST_PG_URL"

cmd="cargo test -p toolaah-outbox --locked --features pg-tests --test m21_handoff_bench -- --include-ignored"
echo "\$ $cmd"
$cmd 2>&1
status=$?
echo "exit: $status"
exit "$status"
