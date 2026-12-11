#!/usr/bin/env bash
# U2.64 evidence run: the three acceptance commands and the criterion 6 grep.
#
# Run: bash evidence/U2.64/run.sh <linux|windows|red> [worktree] 2>&1 | tee evidence/U2.64/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/U2.64/run.sh windows <worktree>
set -uo pipefail

RUN=${1:?linux, windows or red}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"

status=0
for cmd in \
  "cargo test --locked -p toolaah-notes -- net_settle_note" \
  "cargo test --locked -p toolaah-docs --test net_invoice_link" \
  "cargo test --locked -p toolaah-sheet --test net_col_t"; do
  echo
  echo "\$ $cmd"
  out=$($cmd 2>&1)
  rc=$?
  echo "$out" | grep -E '^(test |running [1-9])|^error|FAILED|test result' | grep -v ' 0 passed; 0 failed; 0 ignored; 0 measured; [1-9]'
  echo "exit=$rc"
  [ "$rc" -eq 0 ] || status=$rc
done

echo
echo "\$ grep -rn \"UPDATE trade\" crates/toolaah-notes/src/net_settle_note"
if grep -rn "UPDATE trade" crates/toolaah-notes/src/net_settle_note 2>/dev/null; then
  status=1
else
  echo "(no output)"
fi
exit $status
