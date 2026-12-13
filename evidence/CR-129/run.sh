#!/usr/bin/env bash
# CR-129 evidence run: the test-stack boot mode (cargo feature `test-clock` + `site = "test"`).
# The test_mode suite on default features (prod exit 4) and with the feature (slot list, fill,
# exit 4 on an unset slot without placeholder, placeholder reasons, other site exit 4, test site
# boot), the whole crate with the feature, clippy both ways, and a default release build whose
# binary must not contain the placeholder reason text. With TOOLAAH_TEST_DB_URL set it also runs
# the ignored Postgres boot test (the URL is never printed).
#
# Run: bash evidence/CR-129/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-129/<os>.txt
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

failed=0
run() {
  local show=$1
  shift
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$show"
}

TESTS='^test |test result|FAILED|panicked'

run "$TESTS" cargo test --locked -p toolaah-core-bin --test test_mode
run "$TESTS" cargo test --locked -p toolaah-core-bin --test test_mode --features test-clock
run "^test .*(test_clock|test_mode)|test result: [A-Za-z]+\. [1-9]|FAILED|panicked" cargo test --locked -p toolaah-core-bin --features test-clock
run 'Finished|^(warning|error)' cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings
run 'Finished|^(warning|error)' cargo clippy --locked -p toolaah-core-bin --all-targets --features test-clock -- -D warnings

if [ -n "${TOOLAAH_TEST_DB_URL:-}" ]; then
  run "$TESTS|SKIP|WARN|unset after|placeholders:|readyz" cargo test --locked -p toolaah-core-bin --test test_mode --features test-clock -- --include-ignored --nocapture
else
  echo
  echo "TOOLAAH_TEST_DB_URL unset: the ignored Postgres test was not run"
fi

run 'Finished|^error' cargo build --locked -p toolaah-core-bin --release

BIN=${CARGO_TARGET_DIR:-target}/release/toolaah-core-bin
[ -f "$BIN.exe" ] && BIN=$BIN.exe
echo
echo "\$ grep -c \"not wired in the test stack\" \$CARGO_TARGET_DIR/release/toolaah-core-bin   (expect 0)"
n=$(grep -c "not wired in the test stack" "$BIN")
echo "matches: $n"
[ "$n" = 0 ] || failed=1

echo
echo "\$ git diff --stat origin/main   (expect only the CR-129 owned paths)"
git diff --stat origin/main
git diff --name-only origin/main | grep -vE '^(crates/toolaah-core-bin/(src/app\.rs|src/test_mode\.rs|tests/test_mode\.rs)|evidence/CR-129/)' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
