#!/usr/bin/env bash
# CR-142 evidence run: the new wire_read_mount and the unchanged wire_read with no database, the
# existing targets that override Read in wire_extra, then wire_read_mount and wire_read with
# --run-ignored all against the compose.test.yml Postgres, and the acceptance greps and diffs.
#
# Run: bash evidence/CR-142/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-142/<os>.log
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
LINES='^\s+(PASS|FAIL|SKIP|Starting|Summary|retry:)|panicked|SKIP db|^\s+(left|right):|assertion|no ".*" within|^error'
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

echo
echo "## no database (AC3, AC4, AC5)"
(
  unset TOOLAAH_TEST_DB_URL
  run 0 cargo nextest run --locked -p toolaah-core-bin --test wire_read_mount
  run 0 cargo nextest run --locked -p toolaah-core-bin --test wire_read
  run 0 cargo nextest run --locked -p toolaah-core-bin --test pg_slots --test e2e --test notes_pg \
    --test status_rss --test workers --test wire_admin --test wire_notes_mount --test test_mode
  exit "$failed"
) || failed=1

if [ -r "$URL_FILE" ]; then
  TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
  export TOOLAAH_TEST_DB_URL
  echo
  echo "## live DB (TOOLAAH_TEST_DB_URL=postgres://*** from $URL_FILE, TOOLAAH_REQUIRE_PG=1)"
  export TOOLAAH_REQUIRE_PG=1
  run 0 cargo nextest run --locked -p toolaah-core-bin --test wire_read_mount --run-ignored all
  echo
  echo "# wire_read: at_fr_33_a, at_fr_62_a, at_nfr_2_a expected to pass; wire_read and"
  echo "# wire_read_sse_smoke expected to fail (defects.md), so exit 100 is the expected result."
  run 100 cargo nextest run --locked -p toolaah-core-bin --test wire_read --run-ignored all --no-fail-fast
  unset TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG
else
  echo "no $URL_FILE: live DB run not possible"
  failed=1
fi

echo
echo "## acceptance greps"
echo "\$ grep -n toolaah-metrics crates/toolaah-core-bin/Cargo.toml"
grep -n toolaah-metrics crates/toolaah-core-bin/Cargo.toml
echo "\$ head -1 crates/toolaah-core-bin/src/wire/read_metrics.rs"
head -1 crates/toolaah-core-bin/src/wire/read_metrics.rs
echo "\$ git diff origin/main...HEAD -- Cargo.toml"
git diff origin/main...HEAD -- Cargo.toml
echo "\$ git diff origin/main...HEAD -- Cargo.lock"
git diff origin/main...HEAD -- Cargo.lock
# AC9's secret grep; the pattern is split so this file does not match itself.
SECRET="pass""word|postgres://[^ ]*:[^ ]*@"
echo "\$ grep -rniE <AC9 secret pattern> evidence/CR-142/ (no output = none found)"
grep -rniE "$SECRET" evidence/CR-142/ && failed=1
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(Cargo\.lock|crates/toolaah-core-bin/Cargo\.toml|crates/toolaah-core-bin/src/wire/read_metrics\.rs|crates/toolaah-core-bin/tests/wire_read_mount\.rs|evidence/CR-142/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
