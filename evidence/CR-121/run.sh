#!/usr/bin/env bash
# CR-121 evidence run: the trade_view builder tests in toolaah-read, the PgTradeView pg tests with the
# test DB (no SKIP pg allowed) and without it (SKIP pg expected), the toolaah-api trades suite with
# the getTrade stock tests, regen_is_clean and fixtures_match_openapi, core-bin compiling unchanged,
# and the dependency edges.
#
# Run: bash evidence/CR-121/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-121/<os>.log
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

TESTS='^test .*(trade_view|cr_121|regen_is_clean|fixtures_match_openapi)|test result: [A-Za-z]+\. [1-9]|FAILED|panicked|SKIP pg'

run "$TESTS" cargo test --locked -p toolaah-read trade_view

echo
echo "\$ cargo test --locked -p toolaah-read --features postgres --test pg   (TOOLAAH_TEST_DB_URL=<test-pg-url>)"
out=$(TOOLAAH_TEST_DB_URL=$DB_URL TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-read --features postgres --test pg 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^test |test result|panicked|SKIP pg'
if echo "$out" | grep -q 'SKIP pg'; then
  echo "NOTE: a DB-backed test printed SKIP pg"
  failed=1
fi

echo
echo "\$ cargo test --locked -p toolaah-read --features postgres --test pg trade_view -- --nocapture   (TOOLAAH_TEST_DB_URL unset: SKIP pg expected)"
out=$(env -u TOOLAAH_TEST_DB_URL -u TOOLAAH_REQUIRE_PG cargo test --locked -p toolaah-read --features postgres --test pg trade_view -- --nocapture 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^test |test result|SKIP pg'

run '^test |test result' cargo test --locked -p toolaah-api --test trades
run "$TESTS" cargo test --locked -p toolaah-api regen_is_clean
run "$TESTS" cargo test --locked -p toolaah-api fixtures_match_openapi
run 'Finished|error' cargo check --locked -p toolaah-core-bin

echo
echo "\$ git diff --stat origin/main...HEAD   (expect only crates/toolaah-api, crates/toolaah-read, contracts/openapi, evidence/CR-121, Cargo.lock)"
git diff --stat origin/main...HEAD
git diff --name-only origin/main...HEAD | grep -vE '^(crates/toolaah-api/|crates/toolaah-read/|contracts/openapi/|evidence/CR-121/|Cargo\.lock$)' && failed=1

echo
echo "\$ grep -n 'peti' crates/toolaah-api/tests/trades/fakes.rs   (the count is only v.peti_count from trade_view::build)"
grep -n 'peti' crates/toolaah-api/tests/trades/fakes.rs

echo
echo "\$ cargo tree -p toolaah-api -e normal --depth 1 | grep -E 'toolaah-(read|stock)'   (expect nothing)"
cargo tree --locked -p toolaah-api -e normal --depth 1 | grep -E 'toolaah-(read|stock)' && failed=1

echo
echo "\$ cargo tree -p toolaah-read -e normal --depth 1 | grep toolaah-stock"
cargo tree --locked -p toolaah-read -e normal --depth 1 | grep toolaah-stock || failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
