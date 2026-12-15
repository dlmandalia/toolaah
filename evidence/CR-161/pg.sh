#!/usr/bin/env bash
# CR-161 evidence run: the M12 commit unit tests (fake store, fr124 and fr_85) and the live Postgres
# `pg` commit tests of toolaah-alloc.
#
# Run: bash evidence/CR-161/pg.sh [worktree] 2>&1 | tee evidence/CR-161/pg.log
# The DB URL is read from the untracked ~/.config/toolaah/test-pg-url (the same file
# factory/checks.sh reads) and never printed; every output line is masked for postgres:// URLs.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
URL_FILE=${URL_FILE:-"$HOME/.config/toolaah/test-pg-url"}
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: pg"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

failed=0
LINES='^test |^test result|SKIP|panicked|^\s+(left|right):|assertion|^error'
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$LINES" | mask
}

run cargo test --locked -p toolaah-alloc --test commit fr_124
run cargo test --locked -p toolaah-alloc --test commit fr_85
run cargo test --locked -p toolaah-alloc --test package_qty_stamp

if [ -r "$URL_FILE" ]; then
  TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
  export TOOLAAH_TEST_DB_URL
  export TOOLAAH_REQUIRE_PG=1
  echo
  echo "## live DB (TOOLAAH_TEST_DB_URL=postgres://*** from $URL_FILE, TOOLAAH_REQUIRE_PG=1)"
  run cargo test --locked -p toolaah-alloc --features postgres --test pg commit
  unset TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG
else
  echo "no $URL_FILE: live DB run not possible"
  failed=1
fi

echo
echo "## acceptance greps"
echo "\$ git diff --stat origin/main -- crates/toolaah-excess tests contracts 04-lld factory compose.test.yml (expect empty)"
git diff --stat origin/main -- crates/toolaah-excess tests contracts 04-lld factory compose.test.yml
echo "\$ grep -c \"a zero delta included\" crates/toolaah-alloc/src/commit/mod.rs (expect 0)"
grep -c "a zero delta included" crates/toolaah-alloc/src/commit/mod.rs && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
