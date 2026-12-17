#!/usr/bin/env bash
# CR-169 evidence run (D-649): the live U3.22 `notes` suite with the two FR-72 premium reminder ATs
# (tests/e2e/notes/fr72.rs: at_fr_72_e2e_a one reminder by T0 + N + 1 min and none for a priced
# trade; at_fr_72_e2e_b send failure with the stub stopped, then recovery by the normal retry).
# Modelled on evidence/CR-168/run.sh "Stack 2". Holds the shared live-U3.22 lock (fixed host ports
# 18080 to 18083), makes the stack secrets, builds the test images from this checkout, then
# TEMPORARILY edits compose.test.yml (top-level `name:` to toolaah-cr169, the two lines that
# publish 127.0.0.1:55432 removed) so the shared toolaah-test project and its Postgres are
# untouched; the suite's own `docker compose -f compose.test.yml exec`/`stop`/`up` see the same
# edit. Runs the full notes suite once, prints the FR-72 outbox rows, captures the core, bridge and
# stub logs, then `down -v` (project toolaah-cr169 only) and `git checkout -- compose.test.yml` on
# every exit path (trap).
#
# Run: bash evidence/CR-169/run.sh [worktree] 2>&1 | tee evidence/CR-169/run.log
# CR169_OUT overrides where the <service>.log files go (default evidence/CR-169).
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR169_OUT:-"$ROOT/evidence/CR-169"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR169_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR169_LOCKED=1 CR169_OUT="$OUT" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr169 -f compose.test.yml --profile full)
PSQL=("${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test)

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
  echo "\$ docker compose -p toolaah-cr169 ps -a (expect empty)"
  docker compose -p toolaah-cr169 ps -a 2>&1
}
trap cleanup EXIT

echo "run: live U3.22 notes with FR-72 (CR-169)"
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
echo "\$ sed: name: toolaah-test -> toolaah-cr169; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr169/' \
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
echo "## Settings reminder.premium_min (expect 0 rows: N is core's default)"
sql="select key, ver, value from setting where key = 'reminder.premium_min'"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## notes e2e, full run"
echo "\$ cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "notes e2e exit: $e2e"
[ "$e2e" = 0 ] || failed=1

echo
echo "## FR-72 outbox rows after the run"
sql="select id, kind, state, attempts, payload::text from outbox where kind = 'reminder' or (kind = 'wa_reply' and payload->>'text' like 'Premium pending for %') order by id"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## container logs"
mkdir -p "$OUT"
for svc in toolaah-core toolaah-wa-bridge toolaah-gowa-stub; do
  echo "\$ ${DC[*]} logs --no-color $svc > $OUT/$svc.log"
  "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
  echo "$(wc -l < "$OUT/$svc.log") lines"
done

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
