#!/usr/bin/env bash
# CR-144 evidence run: the bridge_seams target against the test DB with TOOLAAH_REQUIRE_PG=1
# (a SKIP db panics, so the live case must run), the existing pg_boot and wire_notes_mount targets,
# clippy on core-bin, and the acceptance greps and diff.
# `red` puts evidence/CR-144/stub_bridge.rs in place of src/bridge.rs (verify always false, then
# always true; outbox always an empty page; ack always Ok), runs only bridge_seams (expects
# failures) and restores the branch file.
#
# Run: bash evidence/CR-144/run.sh <red|linux|windows> [worktree] 2>&1 | tee evidence/CR-144/<run>.log
# The DB URL is read from the untracked ~/.config/toolaah/test-pg-url (the same file
# factory/checks.sh reads) and never printed; every output line is masked for postgres URLs.
# The token tests write their own temp files; no token value is printed.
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
LINES='^\s+Running |^test |^test result|panicked|SKIP db|^error|-->|toolaah-core-bin: (wa outbox|bridge token)'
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

F=crates/toolaah-core-bin/src/bridge.rs
STUB=evidence/CR-144/stub_bridge.rs

if [ "$LABEL" = red ]; then
  trap 'git checkout -q HEAD -- "$F"' EXIT
  for verify in false true; do
    echo
    echo "## red: the tests on the stub (verify always $verify, outbox always empty, ack always Ok)"
    echo "\$ sed 's/STUB_VERIFY: bool = false/STUB_VERIFY: bool = $verify/' $STUB > $F"
    sed "s/STUB_VERIFY: bool = false/STUB_VERIFY: bool = $verify/" "$STUB" > "$F"
    TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test bridge_seams
  done
  echo
  echo "result: $([ "$failed" = 1 ] && echo "RED (expected)" || echo "GREEN (unexpected)")"
  exit 0
fi

echo
echo "## bridge_seams on the live DB (token, MemStore outbox and router cases; the pg case on the test DB)"
TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test bridge_seams -- --nocapture

echo
echo "## the existing targets, unchanged: pg_boot (401 on the bridge paths) and wire_notes_mount"
TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test pg_boot
run cargo test --locked -p toolaah-core-bin --test wire_notes_mount

echo
echo "## clippy"
LINES='^warning|^error|Finished' run cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings

echo
echo "## acceptance greps"
echo "\$ grep -n 'eprintln' $F"
grep -n 'eprintln' "$F" || failed=1
echo "\$ grep -n -A4 'eprintln' $F"
grep -n -A4 'eprintln' "$F"
echo "\$ grep -n 'core_bridge_token' crates/toolaah-core-bin/src/app.rs"
grep -n 'core_bridge_token' crates/toolaah-core-bin/src/app.rs || failed=1
echo "\$ grep -n 'stay unset; each is listed' crates/toolaah-core-bin/src/app.rs (expect none)"
grep -n 'stay unset; each is listed' crates/toolaah-core-bin/src/app.rs && failed=1
echo "\$ grep -n 'always, on this base' crates/toolaah-core-bin/src/app.rs (expect none)"
grep -n 'always, on this base' crates/toolaah-core-bin/src/app.rs && failed=1
echo "\$ grep -n 'tokio::time\|std::time::Instant\|SystemTime' $F (expect none)"
grep -n 'tokio::time\|std::time::Instant\|SystemTime' "$F" && failed=1
PAT='postgres:/''/[^*]'
echo "\$ grep -rn (unmasked postgres URL: scheme, then any char but '*') evidence/CR-144/ (expect none)"
grep -rn "$PAT" evidence/CR-144/ && failed=1
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-core-bin/src/(app|bridge)\.rs|crates/toolaah-core-bin/tests/bridge_seams\.rs|evidence/CR-144/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
