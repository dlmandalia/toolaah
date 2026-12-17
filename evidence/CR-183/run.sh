#!/usr/bin/env bash
# CR-183 evidence run (D-663): the U3.02c flows on the PC stack with core on the real clock.
# A copy of evidence/CR-183/run.sh (same driver tests/e2e/latency/ui/real_clock.rs, live test
# latency_ui::ui::live::u3_02c_real_clock, SAMPLE_N = 200 attempts per flow, save then dashboard
# then re-allot; same U302C_* env, lock, log capture and trap). The differences: the scratch
# project is toolaah-cr183, the env names are CR183_*, the output dir defaults to
# evidence/CR-183, and the TEMPORARY compose.test.yml edit also gives the toolaah-core service
# `environment: TOOLAAH_TEST_REAL_CLOCK=1`, so the test-clock core with site = "test" keeps
# Mode::Test but runs AppState.clock on SystemClock (CR-183). The edit also sets the top-level
# `name:` to toolaah-cr183 and removes the two lines that publish 127.0.0.1:55432, so the shared
# toolaah-test project and its Postgres are untouched. The DB is reached at the scratch
# toolaah-postgres container address (TOOLAAH_REPLAY_DB_ADDR).
# Re-allot trigger: no product code enqueues a `reallot` outbox row after a save (CR-181 defect
# a), so the driver inserts one per sample after that sample's save and reads the one new
# `metric_latency` `path = 'reallot'` row; its pickup includes up to one 1 s worker recheck
# (holding::RECHECK). No fake clock is set or moved by this script or the driver (no
# /v1/test/clock call). The stack seeds no legal entity and core has no create route, so one
# master row is inserted by SQL and its id passed as U302C_LEGAL_ENTITY_ID.
# The script prints the composed toolaah-core environment, and the trap greps toolaah-core.log
# for core's real-clock boot line. The trap captures the core, bridge, ai-adapter and stub logs,
# then `down -v` (project toolaah-cr183 only) and `git checkout -- compose.test.yml` on every
# exit path.
#
# Run: bash evidence/CR-183/run.sh [worktree] 2>&1 | tee evidence/CR-183/run.log
# CR183_OUT overrides where the <service>.log files and summary.json go (default
# evidence/CR-183). The summary is written also when the run fails; it never goes to
# evidence/U3.02c/ from here. Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR183_OUT:-"$ROOT/evidence/CR-183"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR183_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR183_LOCKED=1 CR183_OUT="$OUT" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The start of core's CR-183 boot line (app.rs run_test_clock_prod).
BOOT='toolaah-core-bin: WARN clock: TOOLAAH_TEST_REAL_CLOCK=1, the test stack runs on the real SystemClock;'
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr183 -f compose.test.yml --profile full)

cleanup() {
  echo
  echo "## container logs (before down)"
  mkdir -p "$OUT"
  for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter toolaah-gowa-stub; do
    echo "\$ ${DC[*]} logs --no-color $svc > $OUT/$svc.log"
    "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
    echo "$(wc -l < "$OUT/$svc.log") lines"
  done
  echo "\$ grep -F '$BOOT' $OUT/toolaah-core.log (expect the boot line once)"
  grep -F "$BOOT" "$OUT/toolaah-core.log"
  echo "boot line count: $(grep -cF "$BOOT" "$OUT/toolaah-core.log")"
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr183 ps -a (expect no containers)"
  docker compose -p toolaah-cr183 ps -a 2>&1
}
trap cleanup EXIT

echo "run: U3.02c save, dashboard, re-allot, real clock, core on SystemClock, 200 attempts per flow (CR-183)"
echo "re-allot trigger: driver-inserted \`reallot\` outbox row after the save; no product code enqueues it (CR-181 defect a)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
COMMIT=$(git rev-parse HEAD)
echo "checkout: $COMMIT ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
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
echo "\$ sed: name: toolaah-test -> toolaah-cr183; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines; toolaah-core environment: TOOLAAH_TEST_REAL_CLOCK=1"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr183/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' \
  -e '/^    image: toolaah-core:test$/a\    environment:\n      - TOOLAAH_TEST_REAL_CLOCK=1' compose.test.yml
git diff --no-color -- compose.test.yml
echo "\$ ${DC[*]} config toolaah-core (environment only)"
"${DC[@]}" config toolaah-core 2>&1 | mask | sed -n '/^    environment:/,/^    [a-z_]*:/p' | sed '$d'

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
[ "$up" = 0 ] || exit 1
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Image}}\t{{.Status}}' 2>&1 | mask
echo "\$ ss -ltn | grep -c ':55432 ' (expect 0: 55432 is not published)"
ss -ltn 2>/dev/null | grep -c ':55432 '

pg_id=$("${DC[@]}" ps -q toolaah-postgres)
pg_ip=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' "$pg_id" | awk '{print $1}')
export TOOLAAH_REPLAY_DB_ADDR="$pg_ip:5432"
echo "TOOLAAH_REPLAY_DB_ADDR=$TOOLAAH_REPLAY_DB_ADDR (scratch toolaah-postgres container)"

echo
echo "## image digests of the running containers (docker image inspect)"
DIGESTS=""
for c in $("${DC[@]}" ps -q); do
  name=$(docker inspect --format '{{.Name}}' "$c")
  ref=$(docker inspect --format '{{.Config.Image}}' "$c")
  id=$(docker image inspect --format '{{.Id}}' "$(docker inspect --format '{{.Image}}' "$c")")
  echo "$name $ref $id"
  case ",$DIGESTS," in *",$id,"*) ;; *) DIGESTS="${DIGESTS:+$DIGESTS,}$id" ;; esac
done

echo
echo "## legal entity for the run's counterparty (the stack seeds none)"
sql="insert into legal_entity (name, gstin) select 'U302C LKS', '24AAAAA0000A1Z5' where not exists (select 1 from legal_entity where name = 'U302C LKS'); select id from legal_entity where name = 'U302C LKS';"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -At -U postgres -d toolaah_test -c \"$sql\""
LE=$("${DC[@]}" exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$sql" 2>&1 | mask | tail -n 1)
echo "legal_entity id: $LE"
case "$LE" in ''|*[!0-9]*) echo "no legal entity id"; exit 1 ;; esac

echo
echo "## metric_latency and reallot outbox rows before the run"
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test \
  -c "select path, outcome, count(*) from metric_latency group by 1, 2 order by 1, 2" \
  -c "select state, count(*) from outbox where kind = 'reallot' group by 1 order by 1" 2>&1 | mask

echo
echo "## U3.02c live run (real clock; save, dashboard, re-allot)"
mkdir -p "$OUT"
SUMMARY="$OUT/summary.json"
rm -f "$SUMMARY"
echo "\$ U302C_COMMIT=$COMMIT U302C_IMAGE_DIGESTS=$DIGESTS U302C_SUMMARY_OUT=$SUMMARY U302C_LEGAL_ENTITY_ID=$LE cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture"
start=$(date +%s)
U302C_COMMIT=$COMMIT U302C_IMAGE_DIGESTS=$DIGESTS U302C_SUMMARY_OUT=$SUMMARY U302C_LEGAL_ENTITY_ID=$LE \
  cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "live test exit: $e2e ($(( $(date +%s) - start )) s)"
[ "$e2e" = 0 ] || failed=1
if [ -f "$SUMMARY" ]; then echo "summary: $SUMMARY"; cat "$SUMMARY"; echo; else echo "summary: not written"; fi
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## metric_latency and reallot outbox rows after the run"
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test \
  -c "select path, outcome, count(*) from metric_latency group by 1, 2 order by 1, 2" \
  -c "select state, count(*) from outbox where kind = 'reallot' group by 1 order by 1" 2>&1 | mask

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
