#!/usr/bin/env bash
# CR-197 evidence run (D-677, G7 F-4): the commit_lock_lint (toolaah-alloc) and m0213_nonzero
# (toolaah-delivery) targets in require mode against a throwaway postgres:16.
#
# Run: bash evidence/CR-197/run.sh 2>&1 | tee evidence/CR-197/linux.log
#
# Starts its own trust-auth postgres:16 container cr197-pg-$$ on 127.0.0.1:${CR197_PG_PORT:-61270}
# (above the Linux ephemeral range 32768-60999) and removes only that container on exit. No shared
# container is used and no URL file is read. The URL is logged as <redacted>. The commit_lock_lint
# pg test writes evidence/CR-197/pg_locks.txt. Exit 0 only when both runs pass.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PORT=${CR197_PG_PORT:-61270}
NAME="cr197-pg-$$"
cd "$ROOT"
unset TOOLAAH_TEST_DB_URL TOOLAAH_TEST_PG_URL

echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current))"

redact() { sed -E 's#postgres(ql)?://[^[:space:]"]*#<redacted>#g'; }

cleanup() { docker rm -f "$NAME" >/dev/null 2>&1 || true; }
trap cleanup EXIT

echo "container: $NAME (postgres:16, trust auth, 127.0.0.1:$PORT)"
docker run -d --name "$NAME" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  -p "127.0.0.1:$PORT:5432" postgres:16 >/dev/null
# The image restarts the server after init; wait for the post-init log line, then pg_isready.
for _ in $(seq 60); do docker logs "$NAME" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
ready=0
for _ in $(seq 60); do
  if docker exec "$NAME" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1; then ready=1; break; fi
  sleep 1
done
[ "$ready" -eq 1 ] || { echo "postgres:16 did not become ready"; exit 1; }

psql_c() { docker exec "$NAME" psql -U postgres -h 127.0.0.1 -AtX -c "$1"; }
echo "server: $(psql_c 'SELECT version()')"
num=$(psql_c 'SHOW server_version_num')
echo "server_version_num: $num"
[[ "$num" =~ ^16[0-9]{4}$ ]] || { echo "server is not PostgreSQL 16"; exit 1; }

export TOOLAAH_TEST_DB_URL="postgres://postgres@127.0.0.1:$PORT/postgres"
export TOOLAAH_REQUIRE_PG=1
echo "TOOLAAH_TEST_DB_URL=$TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=$TOOLAAH_REQUIRE_PG" | redact

# run <label> <cargo args..>: runs cargo test, prints its redacted output and exit code.
run() {
  local label=$1 status
  shift
  echo
  echo "== $label"
  echo "\$ cargo $*"
  set +e
  cargo "$@" 2>&1 | redact
  status=${PIPESTATUS[0]}
  set -e
  echo "$label exit: $status"
  return "$status"
}

rc_lint=0
rc_m0213=0
run commit_lock_lint test -p toolaah-alloc --features postgres --test commit_lock_lint -- --nocapture || rc_lint=$?
run m0213_nonzero test -p toolaah-delivery --features postgres --test m0213_nonzero -- --nocapture || rc_m0213=$?

echo
echo "commit_lock_lint exit: $rc_lint"
echo "m0213_nonzero exit: $rc_m0213"
if [ "$rc_lint" -ne 0 ] || [ "$rc_m0213" -ne 0 ]; then
  echo "result: FAILED"
  exit 1
fi
echo "result: ok"
