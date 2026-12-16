#!/usr/bin/env bash
# CR-166 test evidence: the bridge `npm test`, the core-bin `bridge::tests` unit tests, then
# `bridge_seams` and `wire_wa_flow` on a live test database in require mode (a pg test may not
# skip). `wire_wa_flow` needs a primary whose sync standby `vps` is streaming (`Db::tx` checks
# quorum before BEGIN), and the factory's test-pg-url database has no standby, so this script
# brings up the compose.test.yml `db` profile (primary + `vps` standby) as the scratch project
# toolaah-cr166db, TEMPORARILY editing compose.test.yml (top-level `name:` to toolaah-cr166db, the
# two lines that publish 127.0.0.1:55432 removed) so the shared toolaah-test Postgres is untouched.
# The primary is reached on its container IP as `postgres` (password from the git-ignored
# tests/.secrets/pg_super_password). `down -v` and `git checkout -- compose.test.yml` run on every
# exit path (trap). Any Postgres URL is masked in the output.
#
# Run: bash evidence/CR-166/tests.sh <label> [worktree] 2>&1 | tee evidence/CR-166/<label>.log
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"
mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is named on the command line, so `down -v` never reaches the shared toolaah-test.
DC=(docker compose -p toolaah-cr166db -f compose.test.yml --profile db)

cleanup() {
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
}

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "node: $(node --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

rc=0
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local r=$?
  grep -v '^\s*Compiling' <<<"$out" | mask
  echo "exit: $r"
  [ "$r" = 0 ] || rc=1
}

run bash -c 'cd toolaah-wa-bridge && npm test 2>&1 | grep -E "^# (tests|pass|fail)|^not ok"'
run cargo test --locked -p toolaah-core-bin --lib bridge::tests

echo
echo "## scratch db (primary + vps standby)"
bash tests/stack-secrets.sh
trap cleanup EXIT
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr166db/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
git diff --no-color -- compose.test.yml
"${DC[@]}" up -d --wait 2>&1 | mask
echo "up --wait exit: ${PIPESTATUS[0]}"
PRIMARY=$("${DC[@]}" ps -q toolaah-postgres)
IP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$PRIMARY")
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d postgres -Atc \
  "select application_name, state, sync_state from pg_stat_replication"

TOOLAAH_TEST_DB_URL="postgres://postgres:$(tr -d '\r\n' < tests/.secrets/pg_super_password)@$IP:5432/postgres"
export TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1
echo
echo "(TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://*** for the next commands)"
run cargo test --locked -p toolaah-core-bin --features postgres --test bridge_seams
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$out")"
run cargo test --locked -p toolaah-core-bin --features postgres --test wire_wa_flow -- --nocapture
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$out")"
exit "$rc"
