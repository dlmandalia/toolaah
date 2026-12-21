#!/usr/bin/env bash
# CR-195 evidence run (D-675, G7 F-3 / C-053): the 12 live pending-delivery e2e tests, then the
# 5-yr EXPLAIN + burst20 bench (ops/bench/pending_delivery) on the same scratch stack.
#
# Holds the shared live-U3.22 lock (fixed host ports 18080 to 18083), makes the stack secrets,
# builds the test images from this checkout, then TEMPORARILY edits compose.test.yml (top-level
# `name:` to toolaah-cr195, the two lines that publish 127.0.0.1:55432 removed) so the shared
# toolaah-test project and its Postgres are untouched; the suite's `docker compose -f
# compose.test.yml exec` sees the same edit. Brings the stack up with --wait, runs
#   cargo test -p toolaah-e2e pending_delivery:: -- --ignored --test-threads=1 --nocapture
# into e2e.log (before the seed: the tests make their own parties on a fresh stack; the one
# legal_entity row they need is made first by `run.sh toolaah-cr195 --e2e-precondition`), then
#   ops/bench/pending_delivery/run.sh toolaah-cr195 --out evidence/CR-195
# into bench.log. On every exit path (trap) it saves the core log, runs `down -v` for
# toolaah-cr195 only, runs `git checkout -- compose.test.yml`, and shows that compose.test.yml
# is clean and that `docker compose -p toolaah-cr195 ps -a` is empty (tail of bench.log).
#
# Every compose call passes -p toolaah-cr195 (the DC array, and the trap's `ps -a`), so none relies
# on the file's `name:` line; the rename is kept for the suite's own compose calls. It refuses
# (refused:, exit 2) an empty project or toolaah-test before the lock, any mkdir, docker call
# or file edit. The trap is set before the rename and is safe there: its `down -v` can only
# reach toolaah-cr195, and `git checkout -- compose.test.yml` runs on every exit path (issue #955).
#
# Run: bash evidence/CR-195/run.sh [worktree]
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT="$ROOT/evidence/CR-195"
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
PROJECT=toolaah-cr195
# Guard (issue #955): before the lock, any mkdir, docker call or file edit.
case $PROJECT in
  '' | toolaah-test)
    echo "run.sh: refused: project '$PROJECT' is empty or the shared toolaah-test; use a scratch project such as toolaah-cr195" >&2
    exit 2 ;;
esac
CORE=http://127.0.0.1:18080
cd "$ROOT"

if [ -z "${CR195_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash evidence/CR-195/run.sh $ROOT"
  CR195_LOCKED=1 exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
DC=(docker compose -p "$PROJECT" -f compose.test.yml --profile full)
E2E_LOG="$OUT/e2e.log"
BENCH_LOG="$OUT/bench.log"

cleanup() {
  {
    echo
    echo "## core log (trap) -> evidence/CR-195/toolaah-core.log"
    "${DC[@]}" logs --no-color toolaah-core 2>&1 | mask >"$OUT/toolaah-core.log"
    echo "toolaah-core.log: $(wc -l <"$OUT/toolaah-core.log") lines"
    echo "quorum-lost (3001) lines in core log: $(grep -c QUORUM_LOST "$OUT/toolaah-core.log")"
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
  } 2>&1 | tee -a "$BENCH_LOG"
}

header() {
  echo "run: CR-195 live pending-delivery e2e + 5-yr bench"
  echo "date: $(date -u +%FT%TZ)"
  echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
  echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
  echo "docker: $(docker version --format '{{.Server.Version}}')"
}

mkdir -p "$OUT"
: >"$E2E_LOG"
: >"$BENCH_LOG"
header | tee "$E2E_LOG" >"$BENCH_LOG"
trap cleanup EXIT

failed=0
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
  # LEGAL_ENTITY_ID = 1 (defects.md row d). The bench script makes that one row; it is
  # the only script that writes to the scratch DB.
  echo
  echo "## e2e precondition: legal_entity id 1"
  echo "\$ bash ops/bench/pending_delivery/run.sh $PROJECT --e2e-precondition"
  bash ops/bench/pending_delivery/run.sh "$PROJECT" --e2e-precondition 2>&1 | mask
  pre=${PIPESTATUS[0]}
  echo "precondition exit: $pre"
  exit "$pre"
} 2>&1 | tee -a "$E2E_LOG"
[ "${PIPESTATUS[0]}" = 0 ] || exit 1

{
  echo
  echo "## pending_delivery e2e (12 tests, run with --ignored; the CR-073 ignore reason is stale, defects.md row a)"
  echo "\$ cargo test -p toolaah-e2e pending_delivery:: -- --ignored --test-threads=1 --nocapture"
  cargo test -p toolaah-e2e pending_delivery:: -- --ignored --test-threads=1 --nocapture 2>&1 \
    | grep -v '^\s*Compiling' | mask
  e2e=${PIPESTATUS[0]}
  echo "pending_delivery e2e exit: $e2e"
  echo "quorum-lost (3001) lines in core log so far: $("${DC[@]}" logs --no-color toolaah-core 2>&1 | grep -c QUORUM_LOST)"
  exit "$e2e"
} 2>&1 | tee -a "$E2E_LOG"
[ "${PIPESTATUS[0]}" = 0 ] || failed=1

{
  # Black-box shape of the route the 10 failing tests need (defects.md row b): a mounted
  # route, the contacts route (GET, then the POST that api.rs add_contact sends), and a path
  # that no router serves. Status, content type and the first 200 bytes of each body.
  echo
  echo "## route probe (core $CORE)"
  probe() { # probe <method> <path> [json body]
    local code
    if [ -n "${3:-}" ]; then
      code=$(curl -s -o /tmp/cr195-probe.body -w '%{http_code} %{content_type}' -X "$1" \
        -H 'X-Source: ui' -H 'X-Actor: holdout-e2e' -H "Idempotency-Key: cr195-probe-$RANDOM" \
        -H 'Content-Type: application/json' --data "$3" "$CORE$2")
    else
      code=$(curl -s -o /tmp/cr195-probe.body -w '%{http_code} %{content_type}' -X "$1" \
        -H 'X-Source: ui' -H 'X-Actor: holdout-e2e' "$CORE$2")
    fi
    echo "$1 $2 -> $code body[$(wc -c </tmp/cr195-probe.body) B]: $(head -c 200 /tmp/cr195-probe.body)"
  }
  pid=$("${DC[@]}" exec -T toolaah-postgres psql -X -At -U postgres -d toolaah_test -c "select min(id) from party")
  probe GET "/v1/parties/$pid"
  probe GET "/v1/parties/$pid/contacts"
  probe POST "/v1/parties/$pid/contacts" '{"number":"+919800000195","nickname":"CR195 probe","source_msg_id":"cr195-probe"}'
  probe GET "/v1/cr195-no-such-route"
  rm -f /tmp/cr195-probe.body
} 2>&1 | tee -a "$E2E_LOG"

{
  echo
  echo "## bench (seed, ANALYZE, EXPLAIN x2, serial x2, burst20)"
  echo "\$ bash ops/bench/pending_delivery/run.sh $PROJECT --out evidence/CR-195"
  bash ops/bench/pending_delivery/run.sh "$PROJECT" --out "$OUT" 2>&1 | mask
  b=${PIPESTATUS[0]}
  echo "bench exit: $b"
  exit "$b"
} 2>&1 | tee -a "$BENCH_LOG"
[ "${PIPESTATUS[0]}" = 0 ] || failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)" | tee -a "$BENCH_LOG"
exit "$failed"
