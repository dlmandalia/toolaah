#!/usr/bin/env bash
# CR-157 evidence run: the toolaah-trade pg tests (new in_tx and existing), the toolaah-db db tests
# and the create tests against the compose.test.yml `db` profile (127.0.0.1:55432, primary with its
# streaming sync standby `vps`, so `PgDb::tx` passes its quorum pre-check), then the port test.
#
# Run: bash evidence/CR-157/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-157/<os>.log
# The login is the postgres owner, because each pg test applies contracts/sql files to its own
# schema. The password is read from tests/.secrets of the main checkout and never printed.
# A DB-backed test that prints SKIP fails the run.
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRETS=${SECRETS:-/mnt/c/toolaah/tests/.secrets}
cd "$ROOT"

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

PGPASSWORD="$(cat "$SECRETS/pg_super_password")"
export PGPASSWORD
DB_URL=postgres://postgres@127.0.0.1:55432/toolaah_test

failed=0
skipped=0
run() {
  local db=$1
  shift
  echo
  if [ "$db" = db ]; then
    echo "\$ cargo test --locked $*   (TOOLAAH_TEST_DB_URL=$DB_URL, PGPASSWORD=<pg_super_password>)"
    out=$(TOOLAAH_TEST_DB_URL=$DB_URL cargo test --locked "$@" 2>&1)
  else
    echo "\$ cargo test --locked $*   (TOOLAAH_TEST_DB_URL unset)"
    out=$(env -u TOOLAAH_TEST_DB_URL cargo test --locked "$@" 2>&1)
  fi
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E '^test |test result|panicked|SKIP'
  if [ "$db" = db ] && echo "$out" | grep -q 'SKIP'; then
    skipped=1
  fi
}

# Requirement 13 / AC5-AC6: the four in_tx cases and every existing pg test.
run db -p toolaah-trade --features postgres --test pg
# Requirement 14 / AC3: PgTx::fetch_text and the existing db tests.
run db -p toolaah-db --test db
# Requirement 12 / AC4, AC6: the statement-order test and the existing create tests.
run nodb -p toolaah-trade --test create
# Requirement 2 / AC1: the fetch_text default-body test.
run nodb -p toolaah-ports

echo
if [ "$skipped" = 1 ]; then
  echo "NOTE: a DB-backed run printed SKIP"
  failed=1
fi
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
