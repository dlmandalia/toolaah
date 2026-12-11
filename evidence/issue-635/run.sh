#!/usr/bin/env bash
# Issue #635 evidence run: the carry_settle_ask test target without and with the real database.
#
# Run: bash evidence/issue-635/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/issue-635/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/issue-635/run.sh windows <worktree>
#
# Needs the compose.test.yml `db` profile up (docker compose -f compose.test.yml --profile db up -d).
# TOOLAAH_TEST_DB_URL names the migration owner role (U2.62 defects.md g); its password is read from
# the git-ignored secret file into PGPASSWORD and never printed.
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRET=${I635_PG_SECRET:-/mnt/c/toolaah/tests/.secrets/pg_super_password}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"

PGPASSWORD="$(cat "$SECRET")"
export PGPASSWORD
export TOOLAAH_TEST_DB_URL=postgres://postgres@127.0.0.1:55432/toolaah_test
echo "TOOLAAH_TEST_DB_URL=$TOOLAAH_TEST_DB_URL (compose.test.yml --profile db; PGPASSWORD from tests/.secrets, not shown)"

echo
echo "\$ cargo test -p toolaah-delivery -- carry_settle_ask   # the T056 verify command, no database"
env -u TOOLAAH_TEST_DB_URL cargo test -p toolaah-delivery -- carry_settle_ask 2>&1 | grep -E '^(test |running|test result)|Running'

echo
echo "\$ cargo test -p toolaah-delivery --features postgres --test carry_settle_ask"
out=$(cargo test -p toolaah-delivery --features postgres --test carry_settle_ask -- --nocapture 2>&1)
grep -E '^(test |running|test result)|Running|SKIP' <<<"$out"
echo "SKIP lines: $(grep -c 'SKIP db' <<<"$out" || true)"
