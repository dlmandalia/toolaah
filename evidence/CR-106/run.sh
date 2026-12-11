#!/usr/bin/env bash
# CR-106 evidence run: bash evidence/CR-106/run.sh <linux|windows> <checkout>
# The postgres tests need TOOLAAH_TEST_DB_URL; it is read from $HOME/.config/toolaah/test-pg-url
# when unset and never echoed.
set -uo pipefail
cd "$2" || exit 1
if [ -z "${TOOLAAH_TEST_DB_URL:-}" ] && [ -r "$HOME/.config/toolaah/test-pg-url" ]; then
  TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$HOME/.config/toolaah/test-pg-url")"
fi
export TOOLAAH_TEST_DB_URL="${TOOLAAH_TEST_DB_URL:-}"
echo "run: $1"
echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
echo "TOOLAAH_TEST_DB_URL set: $([ -n "$TOOLAAH_TEST_DB_URL" ] && echo yes || echo no)"
step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -E '^(test |test result|running|     Running|error|warning: unused|ok|FAIL|SKIP)|passed|failed|panicked'
  echo "exit: ${PIPESTATUS[0]}"
}
step cargo test --locked -p toolaah-alloc
step cargo test --locked -p toolaah-alloc --features postgres
echo
echo "\$ grep -n \"SOLVER_MAX_BARS: usize = 128\" crates/toolaah-alloc/src/pg/cap.rs"
grep -n "SOLVER_MAX_BARS: usize = 128" crates/toolaah-alloc/src/pg/cap.rs
