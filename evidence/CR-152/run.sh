#!/usr/bin/env bash
# CR-152 evidence run: the core-bin wire_trades test binary with the test DB (no SKIP db allowed),
# with the CR-152 get_view tests, plus clippy on toolaah-core-bin, the get_view / PgTradeView
# greps and the owned-paths diff.
#
# Run: bash evidence/CR-152/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-152/<os>.log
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

echo
echo "\$ cargo test --locked -p toolaah-core-bin --test wire_trades -- --nocapture   (TOOLAAH_TEST_DB_URL=<test-pg-url>, TOOLAAH_REQUIRE_PG=1)"
out=$(TOOLAAH_TEST_DB_URL=$DB_URL TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-core-bin --test wire_trades -- --nocapture 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^test |test result|panicked|SKIP db'
if echo "$out" | grep -q 'SKIP db'; then
  echo "NOTE: a DB-backed test printed SKIP db"
  failed=1
fi
for t in cr_152_get_trade_peti_count_silver_and_gold cr_152_get_trade_lists_live_bars; do
  echo "$out" | grep -q "^test $t \.\.\. ok" || { echo "NOTE: $t not ok"; failed=1; }
done

echo
echo "\$ cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings"
out=$(cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings 2>&1)
rc=$?
echo "exit: $rc"
[ "$rc" = 0 ] || failed=1
echo "$out" | grep -E '^(warning|error)|Finished'

echo
echo "\$ grep -n 'fn get_view\|PgTradeView::new(pg.reads().clone())' crates/toolaah-core-bin/src/wire/trades.rs"
grep -n 'fn get_view\|PgTradeView::new(pg.reads().clone())' crates/toolaah-core-bin/src/wire/trades.rs || failed=1

echo
echo "\$ git diff --name-only origin/main...HEAD   (expect only wire/trades.rs, tests/wire_trades.rs, evidence/CR-152)"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD | grep -vE '^(crates/toolaah-core-bin/src/wire/trades\.rs|crates/toolaah-core-bin/tests/wire_trades\.rs|evidence/CR-152/)' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
