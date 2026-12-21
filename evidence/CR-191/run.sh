#!/usr/bin/env bash
# CR-191 evidence run (D-671): rerun of U3.02b W2/W3 mock evidence (W2 n=200, W3 delay 200, W3 hang
# 200) with the W3 one-off container's Docker healthcheck off (CR-190 D1: `docker top` listed the
# 5 s `node -e fetch(...)` healthcheck exec as a container process). A copy of
# evidence/CR-190/run.sh (same lock, secrets, build, temporary compose.test.yml edit restored by the
# trap, `down -v` for the scratch project only, the W3 container toolaah-cr174-w3-adapter, port
# 18084, the CR174_* test env names that live.rs reads and the curl readiness loop).
# The differences, and only these:
#   1. the scratch compose project is toolaah-cr191 (the sed of `name:`, `-p` and the trap's `ps -a`);
#   2. the output dir defaults to evidence/CR-191 (env CR191_OUT, was CR190_OUT);
#   3. the W3 `compose run` alone adds `-f evidence/CR-191/compose.w3.override.yml`
#      (healthcheck.disable: true); every other compose call uses DC without it;
#   4. once W3 is ready, `docker inspect --format '{{json .Config.Healthcheck}}'` must print
#      {"Test":["NONE"]}; if the compose-run container does not, it is replaced by
#      `docker run -d --no-healthcheck` (same image, name, port, mounts, args, scratch network) and
#      checked again; a second mismatch exits 1 before anything is measured;
#   5. the generated evidence/U3.02b/README.md says the W3 healthcheck was off, how and why, and
#      points to evidence/CR-191/ for the logs;
#   6. this header comment.
#
# Run: bash evidence/CR-191/run.sh [worktree] 2>&1 | tee evidence/CR-191/run.log
# CR191_OUT overrides where stack.log / w3-adapter.log go (default evidence/CR-191).
# CR174_U302B_DIR overrides where the U3.02b W2/W3 files go (default evidence/U3.02b); they are
# written only when every live test passes. Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR191_OUT:-"$ROOT/evidence/CR-191"}
U302B=${CR174_U302B_DIR:-"$ROOT/evidence/U3.02b"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
W3=toolaah-cr174-w3-adapter
cd "$ROOT"

if [ -z "${CR174_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR174_LOCKED=1 CR191_OUT="$OUT" CR174_U302B_DIR="$U302B" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr191 -f compose.test.yml --profile full)

cleanup() {
  echo
  echo "## cleanup (trap)"
  echo "\$ docker rm -f $W3"
  docker rm -f "$W3" 2>&1
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr191 ps -a (expect empty)"
  docker compose -p toolaah-cr191 ps -a 2>&1
  echo "\$ docker ps -a --filter name=$W3 (expect header only)"
  docker ps -a --filter "name=$W3" --format 'table {{.Names}}\t{{.Status}}' 2>&1
}
trap cleanup EXIT

echo "run: U3.02b W2/W3 mock evidence (CR-174, G7 deferral 17-12)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"
echo "nproc: $(nproc), mem: $(free -g | awk '/^Mem/{print $2" GiB total, "$7" GiB available"}'), load: $(cut -d' ' -f1-3 /proc/loadavg)"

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
echo "## build the tests before the stack is up (compile time is not in the run wall time)"
echo "\$ cargo test -p toolaah-e2e latency::ai::w2w3 --no-run"
cargo test -p toolaah-e2e latency::ai::w2w3 --no-run 2>&1 | grep -v '^\s*Compiling' | tail -3

echo
echo "## temporary compose.test.yml edit (reverted by the trap)"
echo "\$ sed: name: toolaah-test -> toolaah-cr191; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr191/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
git diff --no-color -- compose.test.yml

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
[ "$up" = 0 ] || exit 1
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}\t{{.Ports}}' 2>&1 | mask

echo
echo "## W3 adapter (one-off, scratch project only)"
# Only this call adds the scratch override (healthcheck.disable: true); compose.test.yml stays the
# first -f so the relative mounts resolve from the repo root.
W3_RUN=(docker compose -p toolaah-cr191 -f compose.test.yml -f evidence/CR-191/compose.w3.override.yml --profile full run -d --no-deps --name "$W3" -p 127.0.0.1:18084:8080
  -v "$ROOT/tests/e2e/latency/ai/fixtures:/etc/toolaah/cr174-fixtures:ro"
  toolaah-ai-adapter --config /etc/toolaah/site.toml --prompts /etc/toolaah/prompts
  --mock-fixtures /etc/toolaah/cr174-fixtures)
echo "\$ ${W3_RUN[*]}"
"${W3_RUN[@]}" 2>&1 | mask
echo "run exit: ${PIPESTATUS[0]}"
w3_ready() {
  healthy=0
  for _ in $(seq 1 60); do
    code=$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18084/healthz)
    if [ "$code" = 200 ]; then healthy=1; break; fi
    sleep 1
  done
  echo "\$ curl http://127.0.0.1:18084/healthz -> ${code:-none} (healthy=$healthy)"
  [ "$healthy" = 1 ]
}
w3_healthcheck() {
  echo "\$ docker inspect --format '{{json .Config.Healthcheck}}' $W3"
  HC=$(docker inspect --format '{{json .Config.Healthcheck}}' "$W3" 2>&1)
  echo "$HC"
}
w3_ready || exit 1
w3_healthcheck
W3_HOW=override
if [ "$HC" != '{"Test":["NONE"]}' ]; then
  echo "healthcheck not {\"Test\":[\"NONE\"]} on the compose run container: fallback docker run --no-healthcheck"
  echo "\$ docker rm -f $W3"
  docker rm -f "$W3" 2>&1
  W3_RUN=(docker run -d --no-healthcheck --name "$W3" --network toolaah-cr191_default
    -p 127.0.0.1:18084:8080
    -v "$ROOT/tests/site/stack.toml:/etc/toolaah/site.toml:ro"
    -v "$ROOT/prompts:/etc/toolaah/prompts:ro"
    -v "$ROOT/tests/ai-fixtures:/etc/toolaah/ai-fixtures:ro"
    -v "$ROOT/tests/e2e/latency/ai/fixtures:/etc/toolaah/cr174-fixtures:ro"
    toolaah-ai-adapter:test --config /etc/toolaah/site.toml --prompts /etc/toolaah/prompts
    --mock-fixtures /etc/toolaah/cr174-fixtures)
  echo "\$ ${W3_RUN[*]}"
  "${W3_RUN[@]}" 2>&1
  echo "run exit: $?"
  w3_ready || exit 1
  w3_healthcheck
  W3_HOW=no-healthcheck
fi
if [ "$HC" != '{"Test":["NONE"]}' ]; then
  echo "healthcheck still on: not measured"
  exit 1
fi
echo "w3 healthcheck off: $HC ($W3_HOW)"
docker ps --filter "name=$W3" --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}'
echo "\$ docker top $W3"
docker top "$W3"

COMMIT=$(git rev-parse HEAD)
DIGESTS=$(docker image inspect --format '{{.Id}}' toolaah-ai-adapter:test toolaah-core:test | tr '\n' ' ')
echo
echo "commit: $COMMIT"
echo "image digests (toolaah-ai-adapter:test toolaah-core:test): $DIGESTS"

echo
echo "## W2 + W3 live tests"
test_log=$(mktemp)
stage_dir=$(mktemp -d)
echo "\$ CR174_COMMIT=$COMMIT CR174_IMAGE_DIGESTS='$DIGESTS' CR174_U302B_DIR=<stage> cargo test -p toolaah-e2e latency::ai::w2w3 -- --ignored --test-threads=1 --nocapture"
CR174_COMMIT="$COMMIT" CR174_IMAGE_DIGESTS="$DIGESTS" CR174_U302B_DIR="$stage_dir" \
  cargo test -p toolaah-e2e latency::ai::w2w3 -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask | tee "$test_log"
e2e=${PIPESTATUS[0]}
echo "w2w3 live exit: $e2e"
[ "$e2e" = 0 ] || failed=1

echo
echo "## leak readings after the run (W3 container)"
echo "\$ docker top $W3"
docker top "$W3" 2>&1
echo "\$ docker exec $W3 grep -E 'VmRSS|Threads' /proc/1/status"
docker exec "$W3" grep -E 'VmRSS|Threads' /proc/1/status 2>&1

echo
echo "## logs"
mkdir -p "$OUT"
echo "\$ ${DC[*]} logs --no-color > $OUT/stack.log"
"${DC[@]}" logs --no-color 2>&1 | mask > "$OUT/stack.log"
echo "$(wc -l < "$OUT/stack.log") lines"
echo "\$ docker logs $W3 > $OUT/w3-adapter.log"
docker logs "$W3" 2>&1 | mask > "$OUT/w3-adapter.log"
echo "$(wc -l < "$OUT/w3-adapter.log") lines"

echo
echo "## U3.02b W2/W3 evidence"
if [ "$failed" = 0 ] && [ -s "$stage_dir/w2w3-summary.json" ]; then
  mkdir -p "$U302B"
  if [ "$W3_HOW" = override ]; then
    HOW_MD='that `compose run` container.'
  else
    HOW_MD='`docker run --no-healthcheck` (same image, name, port, mounts and args), as the `compose run` container did not give exactly `{"Test":["NONE"]}`.'
  fi
  cp "$stage_dir/w2w3-summary.json" "$U302B/w2w3-summary.json"
  cp "$test_log" "$U302B/w2w3-linux.log"
  cat > "$U302B/README.md" <<EOF
# U3.02b W2/W3 mock evidence (G7 deferral, 17-12)

This folder holds **W2/W3 mock evidence** under Indrajit's G7 ruling on U3.02b of 17-12. The
real-clock U3.02b run is **deferred, not waived**: it is not here.

- **W4 is still owed.** Before Codex cloud or Qwen local is turned on, a real-clock U3.02b run is
  needed: n >= 200, p50/p99, cold + warm, and Indrajit's sign-off. Its files are
  \`summary.json\`, \`linux.log\` and \`windows.log\`; none is written here, so the gate
  \`U3_02b_evidence_summary_json_complete\` stays red.
- **What ran.** W2: 200 \`POST /v1/extract\` calls, one at a time, to the test-stack adapter with
  the U3.01 \`mock\` provider; our overhead = (t4 - t3) - (attempts[0].ms - queue_ms) * 1000.
  W3: 200 runs each of a 30 s mock delay and a hang (\`delay_ms\` 4294967295) on a second adapter
  in the scratch project, each ending as \`timeout\` at the 5450 ms window, with an adapter
  \`mock:ok\` probe and a core \`/healthz\` probe during every wait, and a leak check.
- **Only t3/t4 were measured.** Core has no AI fallback on this base
  (\`crates/toolaah-wa-flow/src/inbound_flow/mod.rs\`: "Not implemented yet: the AI fallback"),
  so no WA message reaches the adapter. t0..t2 and t5..t7 (core render included) are not
  measurable and are not in the numbers.
- **Budget rows used.** \`04-lld/01-budgets-edge.md\` row M29: own overhead p50 2 ms, p99 10 ms,
  max 50 ms; cloud window 5.45 s (W3 band 5450..5500 ms). \`04-lld/02-w2-wiring.md\` row U2.09:
  core \`/healthz\` max 2.5 s. \`04-lld/03-w3.md\` §5 row U3.02b: run cap 1 h.
- **Leak tolerance** (fixed in code before the run): process count equal to baseline, threads
  <= baseline + 2, VmRSS <= baseline + 16 384 KiB, read from the W3 container; then two
  concurrent \`mock:ok\` calls must both be \`ok\` with \`queue_ms\` 0 and no \`busy\` attempt.
- **Leak reading rule (CR-190).** Every reading runs \`docker top\` before \`docker exec\`, so the
  reader's own exec is never counted. After the 200 runs of each W3 case the process count is
  read 13 times, 5 s apart, from 15 s to 75 s after the last run, each with its full
  \`docker top\` rows in the log. Processes pass only when the last 3 readings all equal the
  baseline (\`leak_processes_delta\` is the 75 s count minus the baseline). Threads and VmRSS are
  read at the 15 s reading with the tolerances above. No row is filtered from the count.
- **W3 healthcheck off (CR-191).** The W3 container ran with its Docker healthcheck disabled. The
  runner first starts it by \`compose run\` with \`evidence/CR-191/compose.w3.override.yml\`
  (\`healthcheck.disable: true\`); this run used $HOW_MD
  (\`docker inspect\` \`.Config.Healthcheck\`: \`$HC\`). Why: \`docker top\` listed the 5 s
  \`node -e fetch(...)\` healthcheck exec of the \`toolaah-ai-adapter\` service as a container
  process (CR-190 D1). The rule "processes equal to baseline" and all tolerances are unchanged.
- **Commit:** \`$COMMIT\`
- **Image digests** (toolaah-ai-adapter:test, toolaah-core:test): \`$DIGESTS\`

Files: \`w2w3-summary.json\` (written by the test from the run), \`w2w3-linux.log\` (the run's
test output). Run log, stack and W3 adapter logs: \`evidence/CR-191/\` (\`run.log\`, \`stack.log\`,
\`w3-adapter.log\`; runner \`evidence/CR-191/run.sh\`).
EOF
  echo "wrote $U302B/{w2w3-summary.json,w2w3-linux.log,README.md}"
else
  echo "not written: the live run failed (see defects.md)"
fi
rm -rf "$stage_dir" "$test_log"

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
