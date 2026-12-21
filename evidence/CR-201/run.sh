#!/usr/bin/env bash
# CR-201 evidence run (D-681, G7 F-3): the 12 live pending-delivery e2e tests against a scratch
# stack whose core now mounts wire::contacts (POST /v1/parties/{id}/contacts was 404 in CR-195).
#
# Holds the shared live-U3.22 lock (fixed host ports 18080 to 18083), makes the stack secrets,
# builds the test images from this checkout, then TEMPORARILY edits compose.test.yml (top-level
# `name:` to toolaah-cr201, the two lines that publish 127.0.0.1:55432 removed) so the shared
# toolaah-test project and its Postgres are untouched; the suite's `docker compose -f
# compose.test.yml exec` sees the same edit. Brings the stack up with --wait, inserts one
# legal_entity (id 1, the suite's LEGAL_ENTITY_ID) only when that table is empty, then runs
#   cargo test -p toolaah-e2e pending_delivery:: -- --ignored --test-threads=1 --nocapture
# into e2e.log. On every exit path (trap) it saves the core log, runs `down -v` for
# toolaah-cr201 only, runs `git checkout -- compose.test.yml`, and shows that compose.test.yml
# is clean and that `docker compose -p toolaah-cr201 ps -a` is empty (tail of e2e.log), then
# writes summary.json from the logs (summary.py).
#
# Every compose call passes -p toolaah-cr201 (the DC array, and the trap's `ps -a`), so none relies
# on the file's `name:` line; the rename is kept for the suite's own compose calls. It refuses
# (refused:, exit 2) an empty project or toolaah-test before the lock, any mkdir, docker call
# or file edit. The trap is set before the rename and is safe there: its `down -v` can only
# reach toolaah-cr201, and `git checkout -- compose.test.yml` runs on every exit path (issue #955).
#
# Run: bash evidence/CR-201/run.sh [worktree]
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT="$ROOT/evidence/CR-201"
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
PROJECT=toolaah-cr201
# Guard (issue #955): before the lock, any mkdir, docker call or file edit.
case $PROJECT in
  '' | toolaah-test)
    echo "run.sh: refused: project '$PROJECT' is empty or the shared toolaah-test; use a scratch project such as toolaah-cr201" >&2
    exit 2 ;;
esac
cd "$ROOT"

if [ -z "${CR201_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash evidence/CR-201/run.sh $ROOT"
  CR201_LOCKED=1 exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
DC=(docker compose -p "$PROJECT" -f compose.test.yml --profile full)
E2E_LOG="$OUT/e2e.log"
CORE_LOG="$OUT/toolaah-core.log"

cleanup() {
  {
    echo
    echo "## core log (trap) -> evidence/CR-201/toolaah-core.log"
    "${DC[@]}" logs --no-color toolaah-core 2>&1 | mask >"$CORE_LOG"
    echo "toolaah-core.log: $(wc -l <"$CORE_LOG") lines"
    echo "quorum-lost (3001) lines in core log: $(grep -c QUORUM_LOST "$CORE_LOG")"
    echo "## postgres ERROR lines (trap) -> evidence/CR-201/postgres-errors.log"
    "${DC[@]}" logs --no-color toolaah-postgres 2>&1 | mask | grep -E 'ERROR|STATEMENT' >"$OUT/postgres-errors.log"
    echo "postgres-errors.log: $(wc -l <"$OUT/postgres-errors.log") lines"
    echo
    echo "## down (trap)"
    echo "\$ ${DC[*]} down -v"
    "${DC[@]}" down -v 2>&1 | mask
    echo "down exit: ${PIPESTATUS[0]}"
    echo "\$ git checkout -- compose.test.yml"
    git checkout -- compose.test.yml
    echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
    git status --porcelain -- compose.test.yml
    echo "\$ docker compose -p $PROJECT ps -a (expect empty)"
    docker compose -p "$PROJECT" ps -a 2>&1
  } 2>&1 | tee -a "$E2E_LOG"
  echo "\$ python3 -I evidence/CR-201/summary.py"
  python3 -I "$OUT/summary.py" "$OUT" >/dev/null && echo "summary.json written"
}

header() {
  echo "run: CR-201 live pending-delivery e2e (contacts mount)"
  echo "date: $(date -u +%FT%TZ)"
  echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
  echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
  echo "docker: $(docker version --format '{{.Server.Version}}')"
}

mkdir -p "$OUT"
header | tee "$E2E_LOG"
trap cleanup EXIT

{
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
  grep -E '^== build|naming to|Successfully tagged|ERROR' "$build_log" | cut -c1-200
  rm -f "$build_log"
  echo "build exit: $rc"
  [ "$rc" = 0 ] || exit 1

  echo
  echo "## temporary compose.test.yml edit (reverted by the trap)"
  echo "\$ sed: name: toolaah-test -> $PROJECT; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
  sed -i -e "s/^name: toolaah-test\$/name: $PROJECT/" \
    -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
  git diff --no-color -- compose.test.yml
  grep -q "^name: $PROJECT\$" compose.test.yml || { echo "compose name edit failed"; exit 1; }

  echo
  echo "## up --wait"
  echo "\$ ${DC[*]} up -d --wait"
  "${DC[@]}" up -d --wait 2>&1 | mask
  up=${PIPESTATUS[0]}
  echo "up --wait exit: $up"
  "${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask
  [ "$up" = 0 ] || exit 1
} 2>&1 | tee -a "$E2E_LOG"
[ "${PIPESTATUS[0]}" = 0 ] || exit 1

{
  # tests/site/seed.sql seeds no legal_entity, and the suite creates parties with
  # LEGAL_ENTITY_ID = 1 (evidence/CR-195/defects.md row d). One row, only when the table is
  # empty, so that it gets identity 1. No other write to the scratch DB.
  echo
  echo "## e2e precondition: legal_entity id 1"
  sql="insert into legal_entity (name, gstin) select 'CR201 LKS', '27AACCR0201L1Z5' where not exists (select 1 from legal_entity)"
  echo "\$ psql -U postgres -d toolaah_test -c \"$sql\""
  "${DC[@]}" exec -T toolaah-postgres psql -X -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$sql" 2>&1 | mask
  [ "${PIPESTATUS[0]}" = 0 ] || exit 1
  le=$("${DC[@]}" exec -T toolaah-postgres psql -X -At -U postgres -d toolaah_test -c "select name from legal_entity where id = 1")
  echo "legal_entity id 1: ${le:-<absent>}"
  [ -n "$le" ] || exit 1
} 2>&1 | tee -a "$E2E_LOG"
[ "${PIPESTATUS[0]}" = 0 ] || exit 1

{
  echo
  echo "## pending_delivery e2e (12 tests, run with --ignored)"
  echo "\$ cargo test -p toolaah-e2e pending_delivery:: -- --ignored --test-threads=1 --nocapture"
  cargo test -p toolaah-e2e pending_delivery:: -- --ignored --test-threads=1 --nocapture 2>&1 \
    | grep -v '^\s*Compiling' | mask
  e2e=${PIPESTATUS[0]}
  echo "pending_delivery e2e exit: $e2e"
  exit "$e2e"
} 2>&1 | tee -a "$E2E_LOG"
failed=${PIPESTATUS[0]}

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)" | tee -a "$E2E_LOG"
exit "$failed"
