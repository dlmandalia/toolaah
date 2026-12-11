#!/usr/bin/env bash
# CR-062 evidence run: the toolaah-read unit tests, the pg suite (no SKIP pg allowed) and clippy.
#
# Run: bash evidence/CR-062/run.sh <linux|windows> [worktree] 2>&1 | tee evidence/CR-062/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-062/run.sh windows <worktree>
# The pg suite needs the compose.test.yml db (profile db) on 127.0.0.1:55432; the owner password is
# read from tests/.secrets/pg_super_password of the main checkout and never printed.
set -euo pipefail

RUN=${1:?linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRETS=${SECRETS:-/mnt/c/toolaah/tests/.secrets}
cd "$ROOT"

echo "run: $RUN"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $ROOT"

PGPASSWORD="$(cat "$SECRETS/pg_super_password")"
export PGPASSWORD
export TOOLAAH_TEST_DB_URL=postgres://postgres@127.0.0.1:55432/toolaah_test

for cmd in \
  "cargo test --locked -p toolaah-read" \
  "cargo test --locked -p toolaah-read --features postgres --test pg" \
  "cargo clippy --locked -p toolaah-read --features postgres --all-targets -- -D warnings"; do
  echo
  echo "\$ $cmd   (TOOLAAH_TEST_DB_URL=$TOOLAAH_TEST_DB_URL, PGPASSWORD=<pg_super_password>)"
  out=$($cmd 2>&1) || { echo "$out"; exit 1; }
  echo "$out" | grep -E '^(test |running [1-9])|^error|FAILED|SKIP|warning: |Finished' | grep -v ' 0 passed'
  if echo "$out" | grep -q 'SKIP pg'; then
    echo "FAIL: a pg test was skipped"
    exit 1
  fi
done

echo
echo "\$ grep -c ';' crates/toolaah-read/src/pending_delivery/report.sql"
grep -c ';' crates/toolaah-read/src/pending_delivery/report.sql || true
