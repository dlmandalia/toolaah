#!/usr/bin/env bash
# U2.63 evidence run: the four verify commands (criteria 1-4) and the no-float grep (criterion 17).
#
# Run: bash evidence/U2.63/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/U2.63/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/U2.63/run.sh windows <worktree>
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"

for cmd in \
  "cargo test --locked -p toolaah-wa-parse -- net_fix" \
  "cargo test --locked -p toolaah-core-bin --test wire_net_fix" \
  "cargo test --locked -p toolaah-notify -- net_ask" \
  "cargo test --locked -p toolaah-delivery -- net_ask"; do
  echo
  echo "\$ $cmd"
  $cmd 2>&1 | grep -E '^(test |running [1-9])|^error|FAILED' | grep -v ' 0 passed'
done

echo
echo "\$ grep -rn \"f32\\|f64\\|as f\" crates/toolaah-*/src/net_ask crates/toolaah-wa-parse/src/net_fix crates/toolaah-core-bin/src/wire/net_fix.rs"
if grep -rn "f32\|f64\|as f" crates/toolaah-*/src/net_ask crates/toolaah-wa-parse/src/net_fix crates/toolaah-core-bin/src/wire/net_fix.rs; then
  echo "FAIL: float found"
  exit 1
fi
echo "(no output)"
