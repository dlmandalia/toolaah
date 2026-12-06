#!/usr/bin/env bash
# U2.61 cargo evidence (spec Req 11, 13): cargo check --workspace, then the PostgreSQL suites of every
# crate whose tests apply contracts/sql (so 0214_delivery_net-0217 run inside them), with --include-ignored
# (core-bin without it: its ignored tests wait on unmounted routes and missing impls, not on a database).
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#        TOOLAAH_TEST_DB_URL=postgres://toolaah_app@127.0.0.1:55432/toolaah_test PGPASSWORD=<app password> \
#        bash evidence/U2.61/pg-suites.sh <worktree> <label>
# TOOLAAH_TEST_PG_URL: a superuser on a throwaway PostgreSQL 16 with trust auth (the raw-SQL harnesses log
# in as toolaah_app with no password). TOOLAAH_TEST_DB_URL: the compose.test.yml `db` profile, password
# from tests/.secrets/pg_app_password via PGPASSWORD (never printed). Prints the log body; exits non-zero
# if any step failed.
set -uo pipefail

wt=${1:?usage: pg-suites.sh <worktree> <label>}
label=${2:-linux}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
: "${TOOLAAH_TEST_DB_URL:?set TOOLAAH_TEST_DB_URL}"
cd "$wt" || exit 2

CRATES=(toolaah-outbox toolaah-docs toolaah-delivery toolaah-asks toolaah-read toolaah-notes toolaah-do toolaah-trade
  toolaah-alloc toolaah-excess toolaah-stock toolaah-party toolaah-vault)

echo "run: $label"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $wt"
echo "TOOLAAH_TEST_PG_URL=$TOOLAAH_TEST_PG_URL (throwaway postgres:16, trust auth)"
echo "TOOLAAH_TEST_DB_URL=$TOOLAAH_TEST_DB_URL (compose.test.yml --profile db; PGPASSWORD from tests/.secrets/pg_app_password, not shown)"

failed=0
step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s+(Compiling|Checking|Blocking|Downloaded|Downloading) '
  local rc=${PIPESTATUS[0]}
  echo "exit=$rc"
  if (( rc != 0 )); then failed=1; fi
}

step cargo check --workspace --locked
for c in "${CRATES[@]}"; do
  step cargo test --locked -p "$c" --features postgres -- --include-ignored
done
step cargo test --locked -p toolaah-core-bin

echo
echo "result: $([[ $failed == 0 ]] && echo 'all steps passed' || echo 'a step failed')"
exit $failed
