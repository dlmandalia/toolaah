#!/usr/bin/env bash
# CR-153 evidence run: GET /v1/events served from the event ledger. The toolaah-read status_sse and
# pg test binaries, then core-bin wire_read_events and wire_read against the compose.test.yml
# Postgres, and the acceptance greps.
#
# Run: bash evidence/CR-153/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-153/<os>.log
# The DB URL is read from the untracked ~/.config/toolaah/test-pg-url (the same file
# factory/checks.sh reads) and never printed; every output line is masked for postgres:// URLs.
set -uo pipefail

LABEL=${1:-linux}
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
LINES='^test |^test result|SKIP|panicked|^\s+(left|right):|assertion|within 5 s|^/v1/|^error'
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

if [ -r "$URL_FILE" ]; then
  TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
  export TOOLAAH_TEST_DB_URL
  echo
  echo "## live DB (TOOLAAH_TEST_DB_URL=postgres://*** from $URL_FILE, TOOLAAH_REQUIRE_PG=1)"
  export TOOLAAH_REQUIRE_PG=1
  run 0 cargo test --locked -p toolaah-read --features postgres --test status_sse
  run 0 cargo test --locked -p toolaah-read --features postgres --test pg
  run 0 cargo test --locked -p toolaah-core-bin --test wire_read wire_read_events -- --include-ignored
  echo
  echo "# wire_read: expected to fail only at /v1/trades/{id}/events (defects.md row 1), after the"
  echo "# /v1/events line of its loop, so exit 101 is the expected result."
  run 101 cargo test --locked -p toolaah-core-bin --test wire_read wire_read -- --exact --include-ignored --nocapture
  unset TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG
else
  echo "no $URL_FILE: live DB run not possible"
  failed=1
fi

echo
echo "## acceptance greps"
echo "\$ rg -n \"events not served\" crates/ (no output = none found)"
rg -n "events not served" crates/ && failed=1
echo "\$ rg -n PgEventStore crates/toolaah-core-bin/src/wire/read_metrics.rs"
rg -n "PgEventStore" crates/toolaah-core-bin/src/wire/read_metrics.rs
echo "\$ rg -n \"format!\" crates/toolaah-read/src/pg/event_store.rs (no output = none found)"
rg -n "format!" crates/toolaah-read/src/pg/event_store.rs && failed=1
echo "\$ rg -n \"const EVENTS_SQL|BEGIN_SQL|\\.bind|map_err\\(db\\)\" crates/toolaah-read/src/pg/event_store.rs"
rg -n "const EVENTS_SQL|BEGIN_SQL|\.bind|map_err\(db\)" crates/toolaah-read/src/pg/event_store.rs
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-read/src/(status_sse|pg)/.*|crates/toolaah-read/tests/.*|crates/toolaah-core-bin/src/wire/read_metrics\.rs|crates/toolaah-core-bin/tests/wire_read\.rs|evidence/CR-153/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
