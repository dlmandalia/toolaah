#!/usr/bin/env bash
# CR-089 evidence run (spec requirement 6): the two G7 tests alone, the delivery_net_g7 suite
# (without g61_2_remainder_full), the tests/pg net tests (CR-062), route_repro.sh on the round 1
# route list and the core-bin route tests. Round 2 (ADR-032): a16 and g61_5 expect the §7 tuples;
# g61_12 (CR-090, #682) is expected to fail, so the run does not stop on a failing step.
#
# Linux (bash):
#   TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres bash evidence/CR-089/run.sh <worktree>
# Windows: from PowerShell, through WSL2 (no Rust toolchain on the Windows host):
#   wsl -e bash -lc 'TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres bash <worktree>/evidence/CR-089/run.sh <worktree>'
# The server is a PostgreSQL 16 trust cluster (crates/toolaah-read/tests/delivery_net_g7/README.md).
# The tests/pg suite reads TOOLAAH_TEST_DB_URL; it defaults to TOOLAAH_TEST_PG_URL (a superuser, so
# it may apply every migration in its own schema). Needs psql on PATH, or PSQL='docker exec -i
# <container> psql' (see route_repro.sh). A `SKIP pg` or `SKIP db` line fails the run.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
export TOOLAAH_TEST_DB_URL=${TOOLAAH_TEST_DB_URL:-$TOOLAAH_TEST_PG_URL}
cd "$wt" || exit 2
read -r -a psql <<<"${PSQL:-psql}"
skipped=0

step() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  rc=$?
  echo "$out" | grep -vE '^\s+(Compiling|Checking|Downloaded|Downloading) '
  echo "exit=$rc"
  if echo "$out" | grep -qE 'SKIP (pg|db)'; then
    skipped=1
  fi
}

echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rustc: $(rustc --version)"
echo "checkout: $(git rev-parse HEAD) ($(git branch --show-current)), $wt"
if [[ -n ${PSQL:-} ]]; then
  server=$("${psql[@]}" -U "$(sed -E 's#^[a-z]+://([^:@/]+).*#\1#' <<<"$TOOLAAH_TEST_PG_URL")" -d postgres -Atc 'select version()')
else
  server=$(psql "$TOOLAAH_TEST_PG_URL" -Atc 'select version()')
fi
echo "server: $server"

g7=(cargo test -p toolaah-read --features postgres --locked --test delivery_net_g7 --)

echo
echo "# the two G7 tests of the issue"
step "${g7[@]}" --ignored a16_shared_trade_shows_once
step "${g7[@]}" --ignored g61_5_members_pending_zero_and_fulfilled_gone

echo
echo "# the delivery_net_g7 suite (spec AC 2 command)"
step "${g7[@]}" delivery_net_g7 --include-ignored --skip g61_2_remainder_full

echo
echo "# tests/pg net tests (CR-062, crates/toolaah-read/tests/pg/net.rs)"
step cargo test -p toolaah-read --features postgres --locked --test pg -- net:: --nocapture

echo
echo "# failure 3: REPORT_SQL on the route test's 14-migration schema (list as of 942db5ec)"
step bash evidence/CR-089/route_repro.sh "$wt"

echo
echo "# failure 3 on this checkout: the route tests (every migration since PR #672)"
step cargo test -p toolaah-core-bin --features postgres --locked --test pending_delivery_route -- pg:: --include-ignored --nocapture

echo
if [[ $skipped -eq 1 ]]; then
  echo "FAIL: a pg test was skipped"
  exit 1
fi
echo "skip check: no pg test skipped"
