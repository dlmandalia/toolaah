#!/usr/bin/env bash
# CR-133 evidence run: the M26 Read port over Postgres (PgReadStore, PgStatusStore, StatusProvider).
# The pg suite with the test DB (no SKIP pg allowed, TOOLAAH_REQUIRE_PG=1), the error-mapping unit
# tests, the status_sse provider tests, then the whole crate with the postgres feature and no DB
# (SKIP pg expected), and the changed-path check.
#
# Run: bash evidence/CR-133/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-133/<os>.log
# The DB URL is read from DB_URL_FILE (an untracked local file naming the migration owner role on
# the test cluster) and never printed.
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
DB_URL_FILE=${DB_URL_FILE:-$HOME/.config/toolaah/test-pg-url}
cd "$ROOT"

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

DB_URL="$(tr -d '\r\n' < "$DB_URL_FILE")"

failed=0
run() {
  local show=$1
  shift
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$show"
}

echo
echo "\$ cargo test --locked -p toolaah-read --features postgres --test pg   (TOOLAAH_TEST_DB_URL=<test-pg-url>, TOOLAAH_REQUIRE_PG=1)"
out=$(TOOLAAH_TEST_DB_URL=$DB_URL TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-read --features postgres --test pg 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^test |test result|panicked|SKIP pg'
if echo "$out" | grep -q 'SKIP pg'; then
  echo "NOTE: a DB-backed test printed SKIP pg"
  failed=1
fi

run '^test |test result' cargo test --locked -p toolaah-read --features postgres --lib pg
run '^test .*provider|test result' cargo test --locked -p toolaah-read --test status_sse

echo
echo "\$ cargo test --locked -p toolaah-read --features postgres   (TOOLAAH_TEST_DB_URL unset: SKIP pg expected)"
out=$(env -u TOOLAAH_TEST_DB_URL -u TOOLAAH_REQUIRE_PG cargo test --locked -p toolaah-read --features postgres -- --nocapture 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^test read::|test result: [A-Za-z]+\. [1-9]|FAILED|panicked'
echo "SKIP pg lines: $(echo "$out" | grep -c 'SKIP pg')"

echo
echo "\$ git diff --name-only origin/main...HEAD   (expect only crates/toolaah-read/ and evidence/CR-133/)"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD | grep -vE '^(crates/toolaah-read/|evidence/CR-133/)' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
