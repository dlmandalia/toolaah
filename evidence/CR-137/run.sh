#!/usr/bin/env bash
# CR-137 evidence run: the toolaah-outbox `pg` target (PgAwaitingPremium and the other Postgres
# stores) against a live Postgres, and clippy with the pg-tests feature.
#
# Run: bash evidence/CR-137/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-137/<run>.log
# Needs TOOLAAH_TEST_PG_URL (else TOOLAAH_TEST_DB_URL) set, or the untracked file
# ~/.config/toolaah/test-pg-url that factory/checks.sh reads. The URL is never printed.
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

if [ -z "${TOOLAAH_TEST_PG_URL:-}" ] && [ -z "${TOOLAAH_TEST_DB_URL:-}" ] \
  && [ -r "$HOME/.config/toolaah/test-pg-url" ]; then
  TOOLAAH_TEST_PG_URL="$(tr -d '\r\n' < "$HOME/.config/toolaah/test-pg-url")"
  export TOOLAAH_TEST_PG_URL
fi
if [ -n "${TOOLAAH_TEST_PG_URL:-}${TOOLAAH_TEST_DB_URL:-}" ]; then
  echo "test db url: set (not shown)"
else
  echo "test db url: unset" >&2
  exit 2
fi

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"

if cargo nextest --version >/dev/null 2>&1; then
  TEST="cargo nextest run --locked -p toolaah-outbox --features pg-tests --test pg --run-ignored all"
else
  TEST="cargo test --locked -p toolaah-outbox --features pg-tests --test pg -- --include-ignored"
fi

for cmd in \
  "$TEST" \
  "cargo clippy --locked -p toolaah-outbox --features pg-tests --all-targets -- -D warnings"; do
  echo
  echo "\$ $cmd"
  set +e
  out=$($cmd 2>&1)
  rc=$?
  set -e
  echo "$out" | grep -E 'awaiting|Summary|^error|FAIL|warning: |Finished|test result'
  echo "exit: $rc"
  [ "$rc" -eq 0 ] || exit "$rc"
done

echo
echo "\$ grep -c '#\[ignore' crates/toolaah-outbox/tests/pg/awaiting.rs"
grep -c '#\[ignore' crates/toolaah-outbox/tests/pg/awaiting.rs || true
