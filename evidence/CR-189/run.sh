#!/usr/bin/env bash
# CR-189 evidence run (D-669): the live U3.22 `notes` suite, or one test of it, on the scratch
# project toolaah-cr189, with the allocation, bar, trade and `reallot` outbox rows dumped.
# A copy of evidence/CR-169/run.sh (same lock, secrets, image build, TEMPORARY compose.test.yml
# edit, log capture and trap). The differences: the scratch project is toolaah-cr189, the env
# names are CR189_*, the output dir defaults to evidence/CR-189, CR189_FILTER picks the cargo test
# filter (default `notes`, the full suite; `notes::sc15::at_fr_124_b` runs that test alone), and
# the FR-72 outbox dump is replaced by the re-allot dumps:
# - while the e2e test runs, a poller prints the trade, allocation, bar and `reallot` outbox rows
#   once a second, only when they changed, with the wall time (so the rows before the explicit
#   `POST /v1/allotments/run` are kept); CR189_POLL=0 turns it off (the full suite);
# - after the run, the same rows once more, the `reallot` outbox totals by state and attempts, and
#   the core log lines of the re-allot worker (the logs are taken with --timestamps).
#
# Run: bash evidence/CR-189/run.sh [worktree] 2>&1 | tee evidence/CR-189/run.log
# CR189_OUT overrides where the <service>.log files go (default evidence/CR-189).
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR189_OUT:-"$ROOT/evidence/CR-189"}
FILTER=${CR189_FILTER:-notes}
POLL=${CR189_POLL:-1}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR189_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR189_LOCKED=1 CR189_OUT="$OUT" CR189_FILTER="$FILTER" CR189_POLL="$POLL" \
    exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr189 -f compose.test.yml --profile full)
PSQL=("${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test)

ROWS_SQL=(
  -c "select id, side, counterparty_id as party, to_char(promised_date, 'YYYY-MM-DD') as promised, qty, version, to_char(created_at, 'HH24:MI:SS.MS') as created from trade order by id"
  -c "select id, bar_id, trade_id, state, pinned, version, to_char(delivery_date, 'YYYY-MM-DD') as delivery, to_char(created_at, 'HH24:MI:SS.MS') as created, to_char(updated_at, 'HH24:MI:SS.MS') as updated from allocation order by id"
  -c "select b.id, b.commodity_id, b.weight, b.receipt_id, r.trade_id as receipt_trade, b.version from bar b join receipt r on r.id = b.receipt_id order by b.id"
  -c "select id, state, attempts, payload::text, to_char(due_at, 'HH24:MI:SS') as due from outbox where kind = 'reallot' order by id"
)

poller() {
  local last="" now
  while :; do
    now=$("${PSQL[@]}" "${ROWS_SQL[@]}" 2>&1 | mask)
    if [ "$now" != "$last" ]; then
      echo "### poll $(date -u +%T.%3N)"
      echo "$now"
      last=$now
    fi
    sleep 1
  done
}

POLL_PID=""
cleanup() {
  [ -n "$POLL_PID" ] && kill "$POLL_PID" 2>/dev/null
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr189 ps -a (expect empty)"
  docker compose -p toolaah-cr189 ps -a 2>&1
}
trap cleanup EXIT

echo "run: live U3.22 notes, filter '$FILTER' (CR-189)"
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
echo "\$ sed: name: toolaah-test -> toolaah-cr189; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr189/' \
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

if [ "$POLL" = 1 ]; then
  echo
  echo "## poller: trade, allocation, bar and reallot outbox rows, printed when they change"
  echo "\$ psql ${ROWS_SQL[*]}"
  poller &
  POLL_PID=$!
fi

echo
echo "## notes e2e, filter '$FILTER'"
echo "\$ cargo test -p toolaah-e2e $FILTER -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e "$FILTER" -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "notes e2e exit: $e2e"
[ "$e2e" = 0 ] || failed=1
sleep 2
[ -n "$POLL_PID" ] && kill "$POLL_PID" 2>/dev/null
POLL_PID=""

echo
echo "## rows after the run"
echo "\$ psql ${ROWS_SQL[*]}"
"${PSQL[@]}" "${ROWS_SQL[@]}" 2>&1 | mask

echo
echo "## reallot outbox totals"
sql1="select state, attempts, count(*) from outbox where kind = 'reallot' group by 1, 2 order by 1, 2"
sql2="select count(*) as reallot_rows, count(*) filter (where attempts > 0) as retried_rows from outbox where kind = 'reallot'"
echo "\$ psql -c \"$sql1\" -c \"$sql2\""
"${PSQL[@]}" -c "$sql1" -c "$sql2" 2>&1 | mask
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## container logs"
mkdir -p "$OUT"
for svc in toolaah-core toolaah-wa-bridge toolaah-gowa-stub; do
  echo "\$ ${DC[*]} logs --no-color $svc > $OUT/$svc.log"
  "${DC[@]}" logs --no-color --timestamps "$svc" 2>&1 | mask > "$OUT/$svc.log"
  echo "$(wc -l < "$OUT/$svc.log") lines"
done
echo "\$ grep -F 'reallot' $OUT/toolaah-core.log"
grep -F 'reallot' "$OUT/toolaah-core.log"
echo "\$ grep -c 're-allot infeasible' $OUT/toolaah-core.log"
grep -c 're-allot infeasible' "$OUT/toolaah-core.log"

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
