#!/usr/bin/env bash
# CR-076 evidence run: the pg_delivery_net test target on the real database, plus the repo checks
# of acceptance criterion 14.
#
# Run: bash evidence/CR-076/run.sh <linux|windows|red> [worktree] 2>&1 | tee evidence/CR-076/<run>.log
# Windows: from PowerShell, wsl -- bash -l <worktree>/evidence/CR-076/run.sh windows <worktree>
#
# Needs the compose.test.yml `db` profile up (docker compose -f compose.test.yml --profile db up -d).
# TOOLAAH_TEST_DB_URL names the migration owner role (evidence/U2.62/defects.md g); its password is
# read from the git-ignored secret file into PGPASSWORD and never printed.
set -uo pipefail

RUN=${1:?linux, windows or red}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
SECRET=${CR076_PG_SECRET:-/mnt/c/toolaah/tests/.secrets/pg_super_password}
cd "$ROOT" || exit 1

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
echo "\$ cargo test -p toolaah-delivery --features postgres --test pg_delivery_net -- --nocapture"
out=$(cargo test -p toolaah-delivery --features postgres --test pg_delivery_net -- --nocapture 2>&1)
status=$?
if [ "$RUN" = red ]; then
  grep -E '^(error|warning: unused)|^ *--> |^test |test result|Running' <<<"$out"
else
  grep -E '^(test |running|test result)|Running|SKIP|panicked' <<<"$out"
fi
echo "exit: $status"
echo "SKIP lines: $(grep -c 'SKIP db' <<<"$out" || true)"
[ "$RUN" = red ] && exit 0

echo
echo "\$ git diff origin/main --name-only"
git diff origin/main --name-only
echo
# The pattern is split so this file never matches it.
pat="with_delivery_net""(true"
echo "\$ git grep -n \"$pat\" -- ':!crates/toolaah-delivery/tests'"
git grep -n "$pat" -- ':!crates/toolaah-delivery/tests' || echo "(no match)"
echo
echo "\$ diff of PgDelivery::new signature against origin/main"
sig() { sed -n '/pub fn new(/,/) -> PgDelivery<E>/p'; }
if diff <(git show origin/main:crates/toolaah-delivery/src/pg/service.rs | sig) <(sig < crates/toolaah-delivery/src/pg/service.rs); then
  echo "PgDelivery::new signature unchanged"
fi
exit "$status"
