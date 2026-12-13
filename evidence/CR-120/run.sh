#!/usr/bin/env bash
# CR-120 evidence run: POST /v1/test/clock on core (cargo feature `test-clock` + `site = "test"`).
# The test_clock suite on default features (404 test) and with the feature (set/advance, 400 cases,
# other-site 404), the whole crate with the feature, clippy both ways, and a release build whose
# binary must not contain the route path.
#
# Run: bash evidence/CR-120/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-120/<os>.log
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

run "$TESTS" cargo test --locked -p toolaah-core-bin --test test_clock
run "$TESTS" cargo test --locked -p toolaah-core-bin --test test_clock --features test-clock
run "^test .*test_clock|test result: [A-Za-z]+\. [1-9]|FAILED|panicked" cargo test --locked -p toolaah-core-bin --features test-clock
run 'Finished|^(warning|error)' cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings
run 'Finished|^(warning|error)' cargo clippy --locked -p toolaah-core-bin --all-targets --features test-clock -- -D warnings
run 'Finished|^error' cargo build --locked -p toolaah-core-bin --release

BIN=${CARGO_TARGET_DIR:-target}/release/toolaah-core-bin
[ -f "$BIN.exe" ] && BIN=$BIN.exe
echo
echo "\$ grep -c \"/v1/test/clock\" $BIN   (expect 0)"
n=$(grep -c "/v1/test/clock" "$BIN")
echo "matches: $n"
[ "$n" = 0 ] || failed=1

echo
echo "\$ grep -n test-clock crates/toolaah-core-bin/Cargo.toml"
grep -n "test-clock\|^default" crates/toolaah-core-bin/Cargo.toml
grep -E '^default = .*test-clock' crates/toolaah-core-bin/Cargo.toml && failed=1

echo
echo "\$ git diff --name-only origin/main...HEAD   (expect only the CR-120 owned paths)"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD | grep -vE '^(crates/toolaah-core-bin/(src/wire/test_clock\.rs|src/app\.rs|src/main\.rs|Cargo\.toml|tests/test_clock\.rs)|contracts/openapi/paths/test\.yaml|evidence/CR-120/)' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
