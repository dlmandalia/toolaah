#!/usr/bin/env bash
# CR-156 evidence run: core boot hands `[ai_adapter] url` to the builder before `wire_all`. The
# core-bin app_config tests (no Postgres), then the acceptance greps.
#
# Run: bash evidence/CR-156/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-156/<os>.log
# Every output line is masked for postgres:// URLs.
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

failed=0
LINES='^test |^test result|panicked|^\s+(left|right):|assertion|^error'
# Runs "$@"; exit code, then the matching lines (masked). `expect` = the exit code that is a pass.
run() {
  local expect=$1
  shift
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = "$expect" ] || failed=1
  echo "$out" | grep -E "$LINES" | mask
}

run 0 cargo test --locked -p toolaah-core-bin --test app_config

echo
echo "## acceptance greps"
APP=crates/toolaah-core-bin/src/app.rs
echo "\$ grep -n \"pub ai_adapter_url: Option<String>\" $APP"
grep -n "pub ai_adapter_url: Option<String>" "$APP" || failed=1
echo "\$ grep -n \"set_ai_adapter_url\\|wire_all(&mut b, &deps)\" $APP"
grep -n "set_ai_adapter_url\|wire_all(&mut b, &deps)" "$APP"
set_at=$(grep -n "b.set_ai_adapter_url" "$APP" | head -1 | cut -d: -f1)
wire_at=$(grep -n "^    wire_all(&mut b, &deps);" "$APP" | head -1 | cut -d: -f1)
echo "set_ai_adapter_url call at line ${set_at:-none}, wire_all at line ${wire_at:-none}"
[ -n "$set_at" ] && [ -n "$wire_at" ] && [ "$set_at" -lt "$wire_at" ] || failed=1
echo "\$ grep -n \"^//!.*ai_adapter\" $APP"
grep -n "^//!.*ai_adapter" "$APP" || failed=1
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-core-bin/src/app\.rs|crates/toolaah-core-bin/tests/(app_config|common/mod)\.rs|evidence/CR-156/.*)$' && failed=1
echo "\$ git diff --numstat origin/main...HEAD -- crates/toolaah-core-bin/tests/common/mod.rs"
git diff --numstat origin/main...HEAD -- crates/toolaah-core-bin/tests/common/mod.rs

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
