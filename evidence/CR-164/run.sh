#!/usr/bin/env bash
# CR-164 evidence run (D-644): the live U3.22 `notes` suite with core serving GET /v1/vaults
# (listVaults). Holds the shared live-U3.22 lock (fixed host ports 18080 to 18083), makes the stack
# secrets, builds the four test images from this checkout, then TEMPORARILY edits compose.test.yml
# (top-level `name:` to toolaah-cr164, the two lines that publish 127.0.0.1:55432 removed) so the
# shared toolaah-test project and its Postgres are untouched; the suite's
# `docker compose -f compose.test.yml exec` sees the same edit. Brings the stack up with --wait,
# shows GET /v1/vaults on the core, runs the notes e2e, captures the core, bridge and stub logs (also
# saved as evidence/CR-164/<service>.log), then `down -v` and `git checkout -- compose.test.yml` on
# every exit path (trap).
#
# Run: bash evidence/CR-164/run.sh [worktree] 2>&1 | tee evidence/CR-164/run.log
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT="$ROOT/evidence/CR-164"
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR164_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash evidence/CR-164/run.sh $ROOT"
  CR164_LOCKED=1 exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
DC=(docker compose -f compose.test.yml --profile full)

cleanup() {
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr164 ps -a (expect empty)"
  docker compose -p toolaah-cr164 ps -a 2>&1
}
trap cleanup EXIT

echo "run: live U3.22 notes (CR-164)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"

failed=0

echo
echo "## secrets (names only)"
echo "\$ bash tests/stack-secrets.sh"
bash tests/stack-secrets.sh

echo
echo "## build the test images from this checkout"
echo "\$ bash deploy/images/test/build.sh"
build_log=$(mktemp)
bash deploy/images/test/build.sh > "$build_log" 2>&1
rc=$?
grep -E '^== build|naming to|ERROR' "$build_log" | cut -c1-200
rm -f "$build_log"
echo "build exit: $rc"
[ "$rc" = 0 ] || exit 1

echo
echo "## temporary compose.test.yml edit (reverted by the trap)"
echo "\$ sed: name: toolaah-test -> toolaah-cr164; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr164/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
git diff --no-color -- compose.test.yml

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
[ "$up" = 0 ] || failed=1
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## GET /v1/vaults on the core"
echo "\$ curl -s -H 'X-Phone: 919800000001' -w ' %{http_code}' http://127.0.0.1:18080/v1/vaults"
curl -s -H 'X-Phone: 919800000001' -w ' %{http_code}' http://127.0.0.1:18080/v1/vaults
echo

echo
echo "## notes e2e"
echo "\$ cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "notes e2e exit: $e2e"
[ "$e2e" = 0 ] || failed=1

echo
echo "## container logs"
echo "\$ ${DC[*]} logs --no-color toolaah-core toolaah-wa-bridge toolaah-gowa-stub"
"${DC[@]}" logs --no-color toolaah-core toolaah-wa-bridge toolaah-gowa-stub 2>&1 | cut -c1-400 | mask
for svc in toolaah-core toolaah-wa-bridge toolaah-gowa-stub; do
  echo "\$ ${DC[*]} logs --no-color $svc > evidence/CR-164/$svc.log"
  "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
done

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
