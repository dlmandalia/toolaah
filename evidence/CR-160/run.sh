#!/usr/bin/env bash
# CR-160 evidence run (D-640): the live U3.22 notes suite against a scratch copy of the
# compose.test.yml stack, after the bridge learned the real GOWA webhook payload.
# Under the shared live-u322 lock (host ports 18080 to 18083 are shared): makes the stack secrets,
# builds the four test images from this checkout, TEMPORARILY renames the compose project to
# toolaah-cr160 and drops the 127.0.0.1:55432 publish (so the shared toolaah-test Postgres is
# untouched), brings the stack up with --wait, runs the notes ATs, then down -v and restores
# compose.test.yml (also on any exit).
#
# Run: bash evidence/CR-160/run.sh [worktree] 2>&1 | tee evidence/CR-160/live.log
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
if [ -z "${CR160_LOCKED:-}" ]; then
  echo "\$ flock $LOCK bash evidence/CR-160/run.sh $ROOT"
  mkdir -p "$(dirname "$LOCK")"
  CR160_LOCKED=1 exec flock "$LOCK" bash "${BASH_SOURCE[0]}" "$ROOT"
fi
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g; s#(Bearer )[A-Za-z0-9._~+/=-]+#\1***#g'; }

echo "lock: held $LOCK at $(date -u +%FT%TZ)"
echo "run: live U3.22 notes (CR-160)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"

DC=(docker compose -f compose.test.yml --profile full)
restore() {
  git checkout -- compose.test.yml
  echo "\$ git checkout -- compose.test.yml"
  echo "compose.test.yml restored: $(git diff --quiet -- compose.test.yml && echo yes || echo NO)"
}
trap restore EXIT

echo
echo "## secrets (names only)"
echo "\$ bash tests/stack-secrets.sh"
bash tests/stack-secrets.sh

echo
echo "## build the test images from this checkout"
echo "\$ bash deploy/images/test/build.sh"
build_log=$(mktemp)
bash deploy/images/test/build.sh >"$build_log" 2>&1
rc=$?
grep -E '^== build|naming to|ERROR' "$build_log" | cut -c1-200
rm -f "$build_log"
echo "build exit: $rc"
[ "$rc" = 0 ] || exit 1

echo
echo "## temporary compose.test.yml edit (scratch project, no 55432 publish)"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr160/' compose.test.yml
sed -i -e '/^  toolaah-postgres:$/,/^  [a-z]/{/^    ports:$/d;/^      - "127.0.0.1:55432:5432"$/d}' compose.test.yml
echo "\$ git diff -- compose.test.yml"
git diff -- compose.test.yml

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
echo "\$ ${DC[*]} ps -a"
"${DC[@]}" ps -a --format 'table {{.Name}}\t{{.Status}}' 2>&1 | mask

echo
echo "## notes ATs"
echo "\$ cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture 2>&1 | mask
ct=${PIPESTATUS[0]}
echo "cargo test exit: $ct"

echo
echo "## core, ai-adapter, bridge and stub logs (tail)"
echo "\$ ${DC[*]} logs --no-color --tail 80 toolaah-core"
"${DC[@]}" logs --no-color --no-log-prefix --tail 80 toolaah-core 2>&1 | mask | cut -c1-300
echo "\$ ${DC[*]} logs --no-color --tail 40 toolaah-ai-adapter"
"${DC[@]}" logs --no-color --no-log-prefix --tail 40 toolaah-ai-adapter 2>&1 | mask | cut -c1-300
echo "\$ curl -s http://127.0.0.1:18083/test/sends"
curl -s http://127.0.0.1:18083/test/sends | cut -c1-1500
echo
echo "\$ ${DC[*]} logs --no-color --tail 60 toolaah-wa-bridge"
"${DC[@]}" logs --no-color --no-log-prefix --tail 60 toolaah-wa-bridge 2>&1 | mask | cut -c1-300
echo "\$ ${DC[*]} logs --no-color --tail 60 toolaah-gowa-stub"
"${DC[@]}" logs --no-color --no-log-prefix --tail 60 toolaah-gowa-stub 2>&1 | mask | cut -c1-300
echo "\$ ${DC[*]} exec -T toolaah-wa-bridge cat /var/lib/toolaah/waqueue/queue.log"
"${DC[@]}" exec -T toolaah-wa-bridge cat /var/lib/toolaah/waqueue/queue.log 2>&1 | mask | cut -c1-300

echo
echo "## down"
echo "\$ ${DC[*]} down -v"
"${DC[@]}" down -v 2>&1 | mask
echo "down exit: ${PIPESTATUS[0]}"
echo "\$ docker compose -p toolaah-cr160 ps -a (expect empty)"
docker compose -p toolaah-cr160 ps -a 2>&1

echo
echo "result: up=$up cargo_test=$ct"
[ "$up" = 0 ] && [ "$ct" = 0 ]
