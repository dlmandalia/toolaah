#!/usr/bin/env bash
# CR-147 evidence run: the outbox_reminder target against the test DB with TOOLAAH_REQUIRE_PG=1
# (a SKIP db panics, so the live case must run), the existing workers target, clippy on core-bin
# and the acceptance greps and diff.
# `red` puts origin/main's outbox.rs in place, runs only outbox_reminder (expects failures) and
# restores the branch file.
#
# Run: bash evidence/CR-147/run.sh <red|linux|windows> [worktree] 2>&1 | tee evidence/CR-147/<run>.log
# The DB URL is read from the untracked ~/.config/toolaah/test-pg-url (the same file
# factory/checks.sh reads) and never printed; every output line is masked for postgres:// URLs.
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
LINES='^\s+Running |^test |^test result|panicked|SKIP db|^live db:|^error|-->|toolaah-core-bin: outbox'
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
export TOOLAAH_TEST_DB_URL
echo "test db url: set (not shown), TOOLAAH_REQUIRE_PG=1"

F=crates/toolaah-core-bin/src/workers/outbox.rs

if [ "$LABEL" = red ]; then
  echo
  echo "## red: the new tests on origin/main's outbox.rs (reminder: no payload contract)"
  trap 'git checkout -q HEAD -- "$F"' EXIT
  echo "\$ git checkout origin/main -- $F"
  git checkout -q origin/main -- "$F"
  echo "\$ grep -n 'no payload contract' $F"
  grep -n 'no payload contract' "$F"
  TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test outbox_reminder
  echo
  echo "result: $([ "$failed" = 1 ] && echo "RED (expected)" || echo "GREEN (unexpected)")"
  exit 0
fi

echo
echo "## outbox_reminder on the live DB ((a)-(e) on MemStore, the live case on the test DB)"
TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test outbox_reminder -- --nocapture

echo
echo "## the existing workers target, unchanged (outbox_routes_sheet_mirror_to_port)"
run cargo test --locked -p toolaah-core-bin --test workers

echo
echo "## clippy"
LINES='^warning|^error|Finished' run cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings

echo
echo "## acceptance greps"
echo "\$ grep -n 'reminder' $F"
grep -n 'reminder' "$F" || failed=1
echo "\$ grep -n 'with_db' $F"
grep -n 'with_db' "$F" || failed=1
echo "\$ grep -rn 'WaReply' $F"
grep -rn 'WaReply' "$F" || failed=1
echo "\$ grep -n 'hyper\|reqwest\|TcpStream' $F (expect none)"
grep -n 'hyper\|reqwest\|TcpStream' "$F" && failed=1
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-core-bin/src/workers/outbox\.rs|crates/toolaah-core-bin/tests/outbox_reminder\.rs|evidence/CR-147/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
