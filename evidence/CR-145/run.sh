#!/usr/bin/env bash
# CR-145 evidence run: the scheduler_hooks target against the test DB with TOOLAAH_REQUIRE_PG=1
# (a SKIP db panics, so the live case 7f must run), the existing scheduler test, the lib without
# the `postgres` feature, clippy on the touched targets and the acceptance greps and diffs.
# `red` runs only scheduler_hooks (for the unchanged `from_state`) and expects failures.
#
# Run: bash evidence/CR-145/run.sh <red|linux|windows> [worktree] 2>&1 | tee evidence/CR-145/<run>.log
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
LINES='^\s+Running |^test |^test result|panicked|SKIP db|^live db:|^reminders|^error|^toolaah-core-bin: scheduler'
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$LINES" | mask
}

if [ ! -r "$URL_FILE" ]; then
  echo "no $URL_FILE: live DB run not possible"
  exit 2
fi
TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
export TOOLAAH_TEST_DB_URL
echo "test db url: set (not shown), TOOLAAH_REQUIRE_PG=1"

if [ "$LABEL" = red ]; then
  echo
  echo "## red: the new tests on the unchanged Jobs::from_state (reminders: None)"
  echo "\$ grep -n 'reminders: None' crates/toolaah-core-bin/src/workers/scheduler.rs"
  grep -n 'reminders: None' crates/toolaah-core-bin/src/workers/scheduler.rs
  TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test scheduler_hooks
  echo
  echo "result: $([ "$failed" = 1 ] && echo "RED (expected)" || echo "GREEN (unexpected)")"
  exit 0
fi

echo
echo "## scheduler_hooks on the live DB (7a-7f)"
TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test scheduler_hooks -- --nocapture

echo
echo "## the whole core-bin suite with the test DB set (pg_app boots now build the reminders job)"
echo "## informational: the same targets fail on origin/main's scheduler.rs (defects.md row 7)"
echo "\$ cargo test --locked --no-fail-fast -p toolaah-core-bin"
out=$(cargo test --locked --no-fail-fast -p toolaah-core-bin 2>&1)
echo "exit: $?"
echo "$out" | grep -E '^\s+Running |^test result|FAILED|panicked|^error|QUORUM_LOST|QuorumLost|concurrently updated' |
  cut -c1-240 | mask

echo
echo "## the existing scheduler test, unchanged"
run cargo test --locked -p toolaah-core-bin --test workers scheduler_slots_once_no_burst

echo
echo "## without the postgres feature"
run cargo build --locked -p toolaah-core-bin --no-default-features --lib
run cargo test --locked -p toolaah-core-bin --no-default-features --test scheduler_hooks

echo
echo "## clippy"
LINES='^warning|^error|Finished' run cargo clippy --locked -p toolaah-core-bin --all-targets -- -D warnings

echo
echo "## acceptance greps"
F=crates/toolaah-core-bin/src/workers/scheduler.rs
echo "\$ grep -n 'PgAwaitingPremium::new' $F"
grep -n 'PgAwaitingPremium::new' "$F" || failed=1
echo "\$ grep -n 'digest: no source yet\|asset gc: no owner yet' $F"
grep -n 'digest: no source yet\|asset gc: no owner yet' "$F" || failed=1
echo "\$ grep -n 'REMINDER_EVERY: Duration = ...|RECON_AT_IST: (u32, u32) = (23, 30)' $F"
grep -n 'REMINDER_EVERY: Duration = Duration::from_secs(30 \* 60)\|RECON_AT_IST: (u32, u32) = (23, 30)' "$F" || failed=1
echo "\$ grep -n 'no Postgres impl' $F (expect none)"
grep -n 'no Postgres impl' "$F" && failed=1
echo "\$ grep -rniE 'sweep|gc|asset' crates/toolaah-vault/src crates/toolaah-ingest/src"
grep -rniE 'sweep|gc|asset' crates/toolaah-vault/src crates/toolaah-ingest/src
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-core-bin/src/workers/scheduler\.rs|crates/toolaah-core-bin/tests/scheduler_hooks\.rs|evidence/CR-145/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
