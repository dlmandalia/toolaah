#!/usr/bin/env bash
# U2.00q evidence run: the core-bin suite with the test DB (no SKIP db allowed), core-bin clippy and
# the workspace tests as factory/checks.sh runs them.
#
# Run: bash evidence/U2.00q/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/U2.00q/<run>.log
# Windows: powershell.exe -NoProfile -Command "wsl.exe -e bash -lc 'bash <worktree>/evidence/U2.00q/run.sh windows <worktree>'"
# The DB is the compose.test.yml db profile on 127.0.0.1:55432 (primary and standby up). The login is
# the postgres owner, because the e2e applies every contracts/sql file and toolaah_app cannot apply
# 0110 or 0204 (evidence/U2.00z/defects.md D6). The password is read from tests/.secrets of the main
# checkout and never printed.
set -uo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRETS=${SECRETS:-/mnt/c/toolaah/tests/.secrets}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
if [ "$RUN" = windows ]; then
  echo "windows: $(powershell.exe -NoProfile -Command '[Environment]::OSVersion.VersionString' | tr -d '\r')"
  echo "note: no Windows-native cargo on this host; cargo runs in the WSL2 VM of the Windows host. WSL2 counts as the Windows host."
fi
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

PGPASSWORD="$(cat "$SECRETS/pg_super_password")"
export PGPASSWORD
DB_URL=postgres://postgres@127.0.0.1:55432/toolaah_test

echo
echo "\$ cargo nextest run --locked -p toolaah-core-bin --features postgres --no-fail-fast   (TOOLAAH_TEST_DB_URL=$DB_URL, PGPASSWORD=<pg_super_password>)"
out=$(TOOLAAH_TEST_DB_URL=$DB_URL cargo nextest run --locked -p toolaah-core-bin --features postgres --no-fail-fast 2>&1)
echo "exit: $?"
echo "$out" | grep -E '^\s+(PASS|FAIL) |Summary|^\s+(e2e failures:|step |DO doc|invoice [0-9]|do_collector|extra-billed|receipt rows|bar rows|allocation rows|RELEASED|paths answering)'
if echo "$out" | grep -q 'SKIP db'; then
  echo "NOTE: a test printed SKIP db"
else
  echo "no test printed SKIP db"
fi

echo
echo "\$ cargo clippy --locked -p toolaah-core-bin --all-targets --features postgres -- -D warnings"
out=$(cargo clippy --locked -p toolaah-core-bin --all-targets --features postgres -- -D warnings 2>&1)
echo "exit: $?"
echo "$out" | grep -E '^(error|warning)|Finished'

echo
echo "\$ cargo test --workspace --locked   (as factory/checks.sh: TOOLAAH_TEST_DB_URL unset)"
out=$(env -u TOOLAAH_TEST_DB_URL cargo test --workspace --locked 2>&1)
echo "exit: $?"
echo "$out" | grep -E '^test result:' | awk '{p+=$4; f+=$6; i+=$8} END {print "test result totals: " NR " targets, " p " passed, " f " failed, " i " ignored"}'
echo "$out" | grep -E '^test result: FAILED|^failures:|panicked' | head -20
