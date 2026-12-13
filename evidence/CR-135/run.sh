#!/usr/bin/env bash
# CR-135 evidence run: the toolaah-notify tests (with the notifier binary listed) and clippy.
#
# Run: bash evidence/CR-135/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-135/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-135/run.sh windows <worktree>
# The impl is pure, so no database and no secret is needed.
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"

if cargo nextest --version >/dev/null 2>&1; then
  TEST="cargo nextest run --locked -p toolaah-notify --run-ignored all"
else
  TEST="cargo test --locked -p toolaah-notify -- --include-ignored"
fi

for cmd in \
  "$TEST" \
  "cargo clippy --locked -p toolaah-notify --all-targets -- -D warnings"; do
  echo
  echo "\$ $cmd"
  set +e
  out=$($cmd 2>&1)
  rc=$?
  set -e
  echo "$out" | grep -E 'notifier|Summary|^error|FAIL|warning: |Finished|test result'
  echo "exit: $rc"
  [ "$rc" -eq 0 ] || exit "$rc"
done

echo
echo "\$ grep -c '#\[ignore' crates/toolaah-notify/tests/notifier/main.rs"
grep -c '#\[ignore' crates/toolaah-notify/tests/notifier/main.rs || true
