#!/usr/bin/env bash
# CR-122 evidence run: the Postgres tests of spec requirements 9-11 against the compose.test.yml
# `db` profile (127.0.0.1:55432, primary with its streaming sync standby `vps`, so `PgDb::tx`
# passes its quorum pre-check), then the no-DB wiring tests and the unchanged suites.
#
# Run: bash evidence/CR-122/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-122/<os>.log
# The login is the postgres owner, because the router test applies every contracts/sql file
# (evidence/U2.00z/defects.md D6). The password is read from tests/.secrets of the main checkout
# and never printed. A DB-backed test that prints SKIP fails the run.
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
  echo "$out" | grep -E '^test |test result|panicked|SKIP|^qty-cut|^confirm|^GET|^sql:'
  if [ "$db" = db ] && echo "$out" | grep -q 'SKIP'; then
    skipped=1
  fi
}

# Requirement 9 / AC5: the five PgCutStore cases.
run db -p toolaah-trade --features postgres --test pg -- cut::
# Requirement 10 / AC6: the M38 store suite with the chain-matches-event_hash_v1 test.
run db -p toolaah-notes --features postgres --test store
# Requirements 11-12 / AC3-AC4: the router flow (no SKIP) and the wiring tests.
run db -p toolaah-core-bin --test notes_pg -- --nocapture --test-threads 1
# AC3: the wiring tests with no DB (the router flow prints SKIP db).
run nodb -p toolaah-core-bin --test notes_pg
# AC8-AC10: the unchanged suites.
run nodb -p toolaah-notes --lib
run nodb -p toolaah-core-bin --test wire_notes --test wire_notes_mount --test pg_slots
run nodb -p toolaah-trade

echo
echo "\$ cargo tree -p toolaah-core-bin -e features -i toolaah-notes | grep 'toolaah-notes feature'"
cargo tree -p toolaah-core-bin -e features -i toolaah-notes 2>/dev/null | grep 'toolaah-notes feature'

echo
if [ "$skipped" = 1 ]; then
  echo "NOTE: a DB-backed run printed SKIP"
  failed=1
fi
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
