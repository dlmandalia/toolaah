#!/usr/bin/env bash
# U2.62 evidence run: the delivery_net test target without and with the real database.
#
# Run: bash evidence/U2.62/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/U2.62/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/U2.62/run.sh windows <worktree>
#
# Needs the compose.test.yml `db` profile up (docker compose -f compose.test.yml --profile db up -d).
# TOOLAAH_TEST_DB_URL names the migration owner role (defects.md g); its password is read from the
# git-ignored secret file into PGPASSWORD and never printed.
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRET=${U262_PG_SECRET:-/mnt/c/toolaah/tests/.secrets/pg_super_password}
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
echo "\$ cargo test -p toolaah-delivery -- delivery_net   # the issue's command, no database"
env -u TOOLAAH_TEST_DB_URL cargo test -p toolaah-delivery -- delivery_net 2>&1 | grep -E '^(test |running|test result)|Running'

echo
echo "\$ cargo test -p toolaah-delivery --features postgres --test delivery_net"
out=$(cargo test -p toolaah-delivery --features postgres --test delivery_net -- --nocapture 2>&1)
grep -E '^(test |running|test result)|Running|SKIP' <<<"$out"
echo "SKIP lines: $(grep -c 'SKIP db' <<<"$out" || true)"
