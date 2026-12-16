#!/usr/bin/env bash
# CR-168 test evidence: the unit and route tests of criteria 1-9, the Postgres store tests of
# criterion 10 and the unchanged checks of criterion 12, on the factory's scratch test database
# (TOOLAAH_TEST_PG_URL from /home/dipen/.config/toolaah/test-pg-url, as factory/checks.sh reads it;
# each test makes and drops its own schema). TOOLAAH_TEST_DB_URL is set to the same URL so the
# require-mode pg tests run instead of skipping.
# Any Postgres URL is masked in the output.
#
# Run: bash evidence/CR-168/tests.sh <label> [worktree] 2>&1 | tee evidence/CR-168/<label>.log
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"
mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

if [ -z "${TOOLAAH_TEST_PG_URL:-}" ] && [ -r /home/dipen/.config/toolaah/test-pg-url ]; then
  TOOLAAH_TEST_PG_URL="$(tr -d '\r\n' < /home/dipen/.config/toolaah/test-pg-url)"
fi
export TOOLAAH_TEST_PG_URL
export TOOLAAH_TEST_DB_URL="${TOOLAAH_TEST_PG_URL:-}"

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "test db: ${TOOLAAH_TEST_DB_URL:+set (masked)}"

failed=0
run() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -v '^\s*Compiling' | mask
  local rc=${PIPESTATUS[0]}
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
}

# Criteria 6 (metric)
run cargo test -p toolaah-metrics --test dead_rows
# Criteria 4-7 (MemStore + Queue)
run cargo test -p toolaah-outbox --test queue
# Criteria 1-3 (scheduler on FakeClock; the CR-145 live case runs on the test db)
run cargo test -p toolaah-core-bin --test scheduler_hooks -- --nocapture
# Criteria 8-9 (requeue route)
run cargo test -p toolaah-core-bin --test wire_outbox_requeue
# Criterion 10 (PgOutboxStore on the scratch db)
run cargo test -p toolaah-outbox --features pg-tests --test pg
# Criterion 12 (bridge unit tests and bridge seams; the CR-070 e2e module needs a migrated
# `outbox` table, so evidence/CR-168/run.sh runs it on the scratch stack's Postgres)
run cargo test -p toolaah-core-bin --lib bridge
run cargo test -p toolaah-core-bin --test bridge_seams
# Criterion 13
echo
echo "\$ grep -n \"30 min\" crates/toolaah-core-bin/src/workers/scheduler.rs (expect nothing)"
if grep -n "30 min" crates/toolaah-core-bin/src/workers/scheduler.rs; then failed=1; else echo "(none)"; fi

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
