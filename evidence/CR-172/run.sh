#!/usr/bin/env bash
# CR-172 evidence run (D-652): the U3.02a code and file paths on the PC stack with the real-clock
# driver (tests/e2e/latency/code_file/real_clock.rs; live test code_file::live::at_nfr_1_a_real_clock,
# n = SAMPLE_N = 200 per path, code first). Modelled on evidence/CR-169/run.sh. Holds the shared
# live-U3.22 lock (fixed host ports 18080 to 18083), makes the stack secrets, builds the test images
# from this checkout, then TEMPORARILY edits compose.test.yml (top-level `name:` to toolaah-cr172,
# the two lines that publish 127.0.0.1:55432 removed) so the shared toolaah-test project and its
# Postgres are untouched. The driver needs no seed rows: its code-path message (golden GC-01d,
# `path: code`, price stepped per sample) goes to the stack's allowlisted LKS Bullion group
# (fr60_bullion_jid, tests/site/seed.sql), which core answers with a quoted text reply. No fake
# clock is set or moved by this script or the driver. Captures the core, bridge and stub logs, then `down -v` (project
# toolaah-cr172 only) and `git checkout -- compose.test.yml` on every exit path (trap).
#
# Run: bash evidence/CR-172/run.sh [worktree] 2>&1 | tee evidence/CR-172/run.log
# CR172_OUT overrides where the <service>.log files and summary.json go (default evidence/CR-172).
# The summary is written only when both paths ran; it never goes to evidence/U3.02a/.
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR172_OUT:-"$ROOT/evidence/CR-172"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR172_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR172_LOCKED=1 CR172_OUT="$OUT" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr172 -f compose.test.yml --profile full)
IMAGES=(toolaah-core toolaah-ai-adapter toolaah-wa-bridge toolaah-gowa-stub)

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
  echo "\$ docker compose -p toolaah-cr172 ps -a (expect empty)"
  docker compose -p toolaah-cr172 ps -a 2>&1
}
trap cleanup EXIT

echo "run: U3.02a code and file paths, real clock, n = 200 per path (CR-172)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
COMMIT=$(git rev-parse HEAD)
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
DIGESTS=""
for img in "${IMAGES[@]}"; do
  id=$(docker image inspect --format '{{.Id}}' "$img:test")
  echo "image $img:test $id"
  DIGESTS="${DIGESTS:+$DIGESTS,}$img:test@$id"
done

echo
echo "## temporary compose.test.yml edit (reverted by the trap)"
echo "\$ sed: name: toolaah-test -> toolaah-cr172; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr172/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
git diff --no-color -- compose.test.yml

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
[ "$up" = 0 ] || exit 1
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## U3.02a live run (real clock; code then file)"
mkdir -p "$OUT"
SUMMARY="$OUT/summary.json"
rm -f "$SUMMARY"
echo "\$ U302A_COMMIT=$COMMIT U302A_IMAGE_DIGESTS=<4 image ids above> U302A_SUMMARY_OUT=$SUMMARY cargo test -p toolaah-e2e code_file::live -- --ignored --test-threads=1 --nocapture"
echo "load before: $(uptime)"
start=$(date +%s)
U302A_COMMIT=$COMMIT U302A_IMAGE_DIGESTS=$DIGESTS U302A_SUMMARY_OUT=$SUMMARY \
  cargo test -p toolaah-e2e code_file::live -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "live test exit: $e2e ($(( $(date +%s) - start )) s)"
echo "load after: $(uptime)"
[ "$e2e" = 0 ] || failed=1
if [ -f "$SUMMARY" ]; then echo "summary: $SUMMARY"; cat "$SUMMARY"; echo; else echo "summary: not written (a path did not run)"; fi

echo
echo "## stub send counts after the run"
curl -s http://127.0.0.1:18083/test/sends | python3 -I -c '
import collections, json, sys
recs = json.load(sys.stdin)
kinds = collections.Counter((r["kind"], r["fields"].get("emoji", "")) for r in recs)
print("sends:", len(recs), dict(kinds))'
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## container logs"
for svc in toolaah-core toolaah-wa-bridge toolaah-gowa-stub; do
  echo "\$ ${DC[*]} logs --no-color $svc > $OUT/$svc.log"
  "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
  echo "$(wc -l < "$OUT/$svc.log") lines"
done

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
