#!/usr/bin/env bash
# CR-141 evidence run: the toolaah-core-bin suite (default features, no DB), wire_admin_mount and
# pg_slots against the test DB with TOOLAAH_REQUIRE_PG=1 (a SKIP db panics), the same two targets
# and the lib without the `postgres` feature, the ignored wire_admin cases (Req 6), and the
# acceptance greps and diffs.
#
# Run: bash evidence/CR-141/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-141/<os>.log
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
LINES='^\s+Running |^test |^test result|panicked|SKIP db|^live db:|^error'
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$LINES" | mask
}

# The whole suite: per-target totals and any failure, not every test name.
LINES='^\s+Running |^test result|FAILED|panicked|^error' run cargo test --locked -p toolaah-core-bin

if [ -r "$URL_FILE" ]; then
  TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
  export TOOLAAH_TEST_DB_URL
  echo
  echo "## live DB (TOOLAAH_TEST_DB_URL=postgres://*** from $URL_FILE, TOOLAAH_REQUIRE_PG=1)"
  TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test wire_admin_mount --test pg_slots -- --nocapture
  unset TOOLAAH_TEST_DB_URL
else
  echo "no $URL_FILE: live DB run not possible"
  failed=1
fi

echo
echo "## without the postgres feature (wire_docs / wire_trades do not compile there on origin/main; defects.md row 9)"
run cargo test --locked -p toolaah-core-bin --no-default-features --lib --test wire_admin_mount --test pg_slots

echo
echo "## Req 6: the ignored wire_admin cases (expected to fail; none is un-ignored)"
echo "\$ cargo test --locked -p toolaah-core-bin --test wire_admin -- --ignored"
cargo test --locked -p toolaah-core-bin --test wire_admin -- --ignored 2>&1 |
  grep -E '^test |^test result|panicked|^ *(left|right):|Asks is wired|recon eod|p\.(recon|sheet)' | mask

echo
echo "## acceptance greps"
echo "\$ grep -nE 'toolaah-(recon|sheet)' crates/toolaah-core-bin/Cargo.toml"
grep -nE 'toolaah-(recon|sheet)' crates/toolaah-core-bin/Cargo.toml
echo "\$ head -1 crates/toolaah-core-bin/src/wire/asks.rs; grep -c set_asks|OpenAnswer::new|PgAskStore::new"
head -1 crates/toolaah-core-bin/src/wire/asks.rs
grep -nE 'set_asks|OpenAnswer::new|PgAskStore::new' crates/toolaah-core-bin/src/wire/asks.rs
echo "\$ ls crates/toolaah-core-bin/src/wire/"
ls crates/toolaah-core-bin/src/wire/
echo "\$ grep -rn 'set_recon\|set_sheet' crates/toolaah-core-bin/src"
grep -rn 'set_recon\|set_sheet' crates/toolaah-core-bin/src
echo "\$ git diff origin/main...HEAD -- Cargo.lock"
git diff origin/main...HEAD -- Cargo.lock
echo "\$ git diff origin/main...HEAD -- crates/toolaah-core-bin/tests/pg_slots.rs crates/toolaah-core-bin/tests/wire_admin.rs"
git diff origin/main...HEAD -- crates/toolaah-core-bin/tests/pg_slots.rs crates/toolaah-core-bin/tests/wire_admin.rs
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(Cargo\.lock|crates/toolaah-core-bin/Cargo\.toml|crates/toolaah-core-bin/src/wire/asks\.rs|crates/toolaah-core-bin/tests/(wire_admin_mount|pg_slots|wire_admin)\.rs|evidence/CR-141/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
