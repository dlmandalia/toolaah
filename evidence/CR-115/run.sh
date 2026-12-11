#!/usr/bin/env bash
# CR-115 evidence run: the read test in toolaah-trade, the un-ignored wire_trades tests, the new
# shutdown test, the 3004 sweeps (pg_boot, e2e) and pg_slots with the test DB (no SKIP db allowed);
# then startup, wire_trades without a DB (SKIP db expected) and the toolaah-trade dependency check.
#
# Run: bash evidence/CR-115/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-115/<os>.log
# The DB is the compose.test.yml db profile on 127.0.0.1:55432 (primary with its streaming standby,
# so writes reach quorum). The login is the postgres owner, because the boot applies every
# contracts/sql file (evidence/U2.00z/defects.md D6). The password is read from tests/.secrets of
# the main checkout and never printed.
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

skipped=0
failed=0
db_run() {
  local pkg=$1 t=$2
  shift 2
  echo
  echo "\$ cargo nextest run --locked -p $pkg --features postgres --test $t --no-fail-fast --success-output immediate $*   (TOOLAAH_TEST_DB_URL=$DB_URL, PGPASSWORD=<pg_super_password>)"
  out=$(TOOLAAH_TEST_DB_URL=$DB_URL cargo nextest run --locked -p "$pkg" --features postgres --test "$t" \
    --no-fail-fast --success-output immediate "$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E '^\s+(PASS|FAIL|SKIP) |Summary|panicked|SKIP db|^\s+(e2e failures:|step [0-9])'
  if echo "$out" | grep -q 'SKIP db'; then
    skipped=1
  fi
}

db_run toolaah-trade pg -E 'test(pg_get_returns_current_version_and_not_found)'
db_run toolaah-core-bin wire_trades
db_run toolaah-core-bin pg_boot
db_run toolaah-core-bin e2e
db_run toolaah-core-bin pg_slots

echo
echo "\$ cargo test --locked -p toolaah-core-bin --test startup"
out=$(cargo test --locked -p toolaah-core-bin --test startup 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^test |test result'

echo
echo "\$ cargo nextest run --locked -p toolaah-core-bin --features postgres --test wire_trades --success-output immediate   (TOOLAAH_TEST_DB_URL unset: SKIP db expected)"
out=$(env -u TOOLAAH_TEST_DB_URL cargo nextest run --locked -p toolaah-core-bin --features postgres \
  --test wire_trades --success-output immediate 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^\s+(PASS|FAIL|SKIP) |Summary|SKIP db'

echo
echo "\$ cargo tree -p toolaah-trade --features postgres | grep -c toolaah-api"
cargo tree -p toolaah-trade --features postgres 2>/dev/null | grep -c toolaah-api

echo
if [ "$skipped" = 1 ]; then
  echo "NOTE: a DB-backed test printed SKIP db"
  failed=1
fi
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
