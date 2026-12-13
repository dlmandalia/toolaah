#!/usr/bin/env bash
# CR-139 evidence run: the wire_units_ingest and pg_slots tests of toolaah-core-bin.
#
# Run: bash evidence/CR-139/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-139/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-139/run.sh windows <worktree>
# With TOOLAAH_TEST_DB_URL set the real-Postgres test runs; without it, it prints `SKIP db`.
# The URL is never printed.
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"
if [ -n "${TOOLAAH_TEST_DB_URL:-}" ]; then
  echo "db: TOOLAAH_TEST_DB_URL set (not shown)"
else
  echo "db: TOOLAAH_TEST_DB_URL unset (the DB test prints SKIP db)"
fi

for t in wire_units_ingest pg_slots; do
  cmd="cargo test --locked -p toolaah-core-bin --test $t -- --nocapture"
  echo
  echo "\$ $cmd"
  set +e
  out=$($cmd 2>&1)
  rc=$?
  set -e
  echo "$out" | grep -E '^test |SKIP|^error|panicked|Finished|test result|running'
  echo "exit: $rc"
  [ "$rc" -eq 0 ] || exit "$rc"
done
