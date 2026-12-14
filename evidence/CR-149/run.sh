#!/usr/bin/env bash
# CR-149 evidence run: core-bin `bridge_seams` with TOOLAAH_REQUIRE_PG=1 (a SKIP db panics, so the
# live case must run), clippy on core-bin, and the acceptance greps and diff.
# `red` restores origin/main's `src/bridge.rs` (the `queue.fail(row.id).await?` early return), runs
# `bridge_seams` (expects the mid-batch case to fail) and restores the branch file.
#
# Run: bash evidence/CR-149/run.sh <red|linux|windows> [worktree] 2>&1 | tee evidence/CR-149/<run>.log
# The DB URL is read from the untracked ~/.config/toolaah/test-pg-url (the same file
# factory/checks.sh reads) and never printed; every output line is masked for postgres URLs.
set -uo pipefail

LABEL=${1:?red, linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
URL_FILE=${URL_FILE:-"$HOME/.config/toolaah/test-pg-url"}
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

failed=0
LINES='^\s+Running |^test |^test result|panicked|SKIP db|^error|-->|left:|right:'
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$LINES" | cut -c1-240 | mask
}

if [ ! -r "$URL_FILE" ]; then
  echo "no $URL_FILE: live DB run not possible"
  exit 2
fi
TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
TOOLAAH_TEST_PG_URL="$TOOLAAH_TEST_DB_URL"
export TOOLAAH_TEST_DB_URL TOOLAAH_TEST_PG_URL
echo "test db url: set (not shown), TOOLAAH_REQUIRE_PG=1"

BRIDGE=crates/toolaah-core-bin/src/bridge.rs
MID=bridge_seams_outbox_fail_error_mid_batch_returns_collected

tests() {
  echo
  echo "## bridge_seams on the live DB (MemStore and fault-on-fail cases; the pg case on the test DB)"
  TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test bridge_seams
}

if [ "$LABEL" = red ]; then
  trap 'git checkout -q HEAD -- "$BRIDGE"' EXIT
  echo
  echo "## red: origin/main's bridge.rs (a fail error returns at once, dropping the collected rows)"
  echo "\$ git checkout origin/main -- $BRIDGE"
  git checkout -q origin/main -- "$BRIDGE"
  git diff --stat HEAD -- "$BRIDGE"
  tests
  echo "$out" | grep -q "^test $MID \.\.\. FAILED" || failed=0
  git checkout -q HEAD -- "$BRIDGE"
  trap - EXIT
  echo
  echo "\$ git status --porcelain -- $BRIDGE (expect none: branch file restored)"
  git status --porcelain -- "$BRIDGE"
  echo
  echo "result: $([ "$failed" = 1 ] && echo "RED (expected)" || echo "GREEN (unexpected)")"
  exit 0
fi

tests

echo
echo "## clippy"
LINES='^warning|^error|Finished' run cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings

echo
echo "## acceptance greps"
echo "\$ grep -n 'queue.fail(row.id).await?' $BRIDGE (expect none)"
grep -n 'queue.fail(row.id).await?' "$BRIDGE" && failed=1
echo "\$ grep -n -A6 'if let Err(e) = self.queue.fail(row.id)' $BRIDGE (the log formats the row id and e.code only)"
grep -n -A6 'if let Err(e) = self.queue.fail(row.id)' "$BRIDGE" || failed=1
PAT='postgres:/''/[^*]'
echo "\$ grep -rn (unmasked postgres URL: scheme, then any char but '*') evidence/CR-149/ (expect none)"
grep -rn "$PAT" evidence/CR-149/ && failed=1
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-core-bin/src/bridge\.rs|crates/toolaah-core-bin/tests/bridge_seams\.rs|evidence/CR-149/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
