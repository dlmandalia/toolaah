#!/usr/bin/env bash
# CR-158 evidence run: the core-bin wire_wa_flow, wire_wa_mount and bridge_seams tests against the
# compose.test.yml `db` profile (127.0.0.1:55432, primary with its streaming sync standby `vps`, so
# `PgDb::tx` passes its quorum pre-check), then the apply_deal unit tests (no database).
#
# Run: bash evidence/CR-158/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-158/<os>.log
# The login is the postgres owner, because each pg test applies contracts/sql files to its own
# schema. The password is read from tests/.secrets of the main checkout and never printed.
# TOOLAAH_REQUIRE_PG=1 is set, and a DB-backed test that prints SKIP fails the run.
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
    echo "\$ cargo test --locked $*   (TOOLAAH_REQUIRE_PG=1, TOOLAAH_TEST_DB_URL=$DB_URL, PGPASSWORD=<pg_super_password>)"
    out=$(TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=$DB_URL cargo test --locked "$@" 2>&1)
  else
    echo "\$ cargo test --locked $*   (TOOLAAH_TEST_DB_URL unset)"
    out=$(env -u TOOLAAH_TEST_DB_URL -u TOOLAAH_REQUIRE_PG cargo test --locked "$@" 2>&1)
  fi
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E '^test |test result|panicked|SKIP'
  if [ "$db" = db ] && echo "$out" | grep -q 'SKIP'; then
    skipped=1
  fi
}

# AC3-AC9: the live WaFlow cases through the router.
run db -p toolaah-core-bin --features postgres --test wire_wa_flow
# AC1: WaFlow set with a PgDb, no I/O at wire time; unset without one.
run db -p toolaah-core-bin --features postgres --test wire_wa_mount
# AC2: the router test, right bearer 200, wrong bearer 401/1005.
run db -p toolaah-core-bin --features postgres --test bridge_seams
# AC11: pure refusals, mapping, party count 2, statement order.
run nodb -p toolaah-core-bin --lib apply_deal

echo
if [ "$skipped" = 1 ]; then
  echo "NOTE: a DB-backed run printed SKIP"
  failed=1
fi
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
