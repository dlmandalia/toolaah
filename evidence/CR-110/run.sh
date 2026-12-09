#!/usr/bin/env bash
# CR-110 evidence run: the ported wire_stock_alloc and wire_docs tests and the e2e (helpers moved to
# tests/common) with the test DB (no SKIP db allowed), then the workspace tests as factory/checks.sh
# runs them.
#
# Run: bash evidence/CR-110/run.sh [worktree] 2>&1 | tee evidence/CR-110/linux.log
# The DB is the compose.test.yml db profile on 127.0.0.1:55432. The login is the postgres owner,
# because the boot applies every contracts/sql file and toolaah_app cannot apply 0110 or 0204
# (evidence/U2.00z/defects.md D6). The password is read from tests/.secrets of the main checkout and
# never printed.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRETS=${SECRETS:-/mnt/c/toolaah/tests/.secrets}
cd "$ROOT"

echo "run: linux"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

PGPASSWORD="$(cat "$SECRETS/pg_super_password")"
export PGPASSWORD
DB_URL=postgres://postgres@127.0.0.1:55432/toolaah_test

skipped=0
for t in wire_stock_alloc wire_docs e2e; do
  echo
  echo "\$ cargo nextest run --locked -p toolaah-core-bin --features postgres --test $t --no-fail-fast --success-output immediate   (TOOLAAH_TEST_DB_URL=$DB_URL, PGPASSWORD=<pg_super_password>)"
  out=$(TOOLAAH_TEST_DB_URL=$DB_URL cargo nextest run --locked -p toolaah-core-bin --features postgres --test "$t" --no-fail-fast --success-output immediate 2>&1)
  echo "exit: $?"
  echo "$out" | grep -E '^\s+(PASS|FAIL|SKIP) |Summary|panicked|^\s+(e2e failures:|step [0-9])'
  if echo "$out" | grep -q 'SKIP db'; then
    skipped=1
  fi
done
echo
if [ "$skipped" = 1 ]; then
  echo "NOTE: a test printed SKIP db"
else
  echo "no test printed SKIP db"
fi

echo
echo "\$ cargo test --workspace --locked   (as factory/checks.sh: TOOLAAH_TEST_DB_URL unset)"
out=$(env -u TOOLAAH_TEST_DB_URL cargo test --workspace --locked 2>&1)
echo "exit: $?"
echo "$out" | grep -E '^test result:' | awk '{p+=$4; f+=$6; i+=$8} END {print "test result totals: " NR " targets, " p " passed, " f " failed, " i " ignored"}'
echo "$out" | grep -E '^test result: FAILED|^failures:|panicked' | head -20
