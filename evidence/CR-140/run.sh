#!/usr/bin/env bash
# CR-140 evidence run: the AppState SSE hub's seq, replay history and subscribe (core-bin lib tests,
# plus the unchanged workers test), and the edge timeout classes read 5 s / save 1.5 s / wa_in 1 s /
# poll 30 s / sse none (toolaah-api edge_read), plus the trades route tests and the changed-path check.
# No database and no secret is read.
#
# Run: bash evidence/CR-140/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-140/<os>.log
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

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

run '^test |test result' cargo test --locked -p toolaah-core-bin --lib sse_hub
run '^test |test result' cargo test --locked -p toolaah-core-bin --test workers sse_hub
run '^test |test result' cargo test --locked -p toolaah-api --test edge_read
run 'test result' cargo test --locked -p toolaah-api --test trades

echo
echo "\$ git diff --name-only origin/main...HEAD   (expect only the CR-140 owned paths)"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-api/src/edge/|crates/toolaah-api/tests/|crates/toolaah-api/src/routes/trades\.rs$|crates/toolaah-core-bin/src/workers/sse_hub\.rs$|crates/toolaah-core-bin/src/state\.rs$|evidence/CR-140/)' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
