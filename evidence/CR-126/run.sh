#!/usr/bin/env bash
# CR-126 evidence run: the toolaah-wa-bridge suite (including test/fake/main.test.ts, which runs
# the compiled entry point), the test build emitting dist/main.js that starts the listener and
# refuses other roles, the prod build dropping dist/main.js and dist/fake, and the main.ts
# import and env greps.
#
# npm test is given the tap reporter so Node 22 and Node 24 print the same summary lines.
# Run: bash evidence/CR-126/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-126/<os>.log
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(if [ -r /etc/os-release ]; then . /etc/os-release && echo "$PRETTY_NAME"; else cmd.exe //c ver | tr -d '\r' | grep .; fi)"
echo "node: $(node --version), npm $(npm --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current))"

failed=0
run() {
  local show=$1
  shift
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$show"
}

cd toolaah-wa-bridge
# `node --test` also collects dist/**/*.test.js, which cannot run from dist; start from no dist/.
echo
echo "\$ rm -rf dist"
rm -rf dist
run 'added|found' npm ci --prefer-offline
run '^not ok|^# (tests|suites|pass|fail|cancelled|skipped)|^ok [0-9]+ - (main |build:prod)' npm test -- --test-reporter=tap
echo
echo "\$ test ! -e dist   (npm test leaves no dist/ behind)"
if test -e dist; then echo "dist EXISTS"; failed=1; else echo "absent"; fi

run 'error' npm run build
echo
echo "\$ test -f dist/main.js"
if test -f dist/main.js; then echo "present"; else echo "MISSING"; failed=1; fi

echo
echo "\$ node dist/main.js --role test --host 127.0.0.1 --port 0 --queue-dir <tmp>; curl /healthz and POST /v1/test/clock"
q=$(mktemp -d)
node dist/main.js --role test --host 127.0.0.1 --port 0 --queue-dir "$q" > main.out 2>&1 &
pid=$!
port=
for _ in $(seq 1 50); do
  port=$(sed -n 's/^toolaah-wa-bridge test listener on 127\.0\.0\.1:\([0-9]*\)$/\1/p' main.out | tr -d '\r')
  [ -n "$port" ] && break
  sleep 0.1
done
cat main.out
h=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$port/healthz")
c=$(curl -s -o /dev/null -w '%{http_code}' -X POST -d '{"advance_ms":1000}' "http://127.0.0.1:$port/v1/test/clock")
echo "healthz: $h"
echo "clock advance_ms: $c"
[ "$h" = 200 ] && [ "$c" = 204 ] || failed=1
kill "$pid" 2>/dev/null
wait "$pid" 2>/dev/null
rm -rf "$q" main.out

for args in "--role primary" ""; do
  echo
  echo "\$ node dist/main.js $args; echo \$?"
  # shellcheck disable=SC2086
  node dist/main.js $args > main.out 2> main.err
  rc=$?
  cat main.err
  echo "exit: $rc; stdout lines: $(wc -l < main.out | tr -d ' ')"
  [ "$rc" = 2 ] && grep -q '^toolaah-wa-bridge: ' main.err && [ ! -s main.out ] || failed=1
  rm -f main.out main.err
done

run 'error' npm run build:prod
echo
echo "\$ test ! -e dist/main.js && test ! -e dist/fake"
if test -e dist/main.js || test -e dist/fake; then echo "PRESENT"; failed=1; else echo "absent"; fi
rm -rf dist

echo
echo "\$ grep -nE \"outbox_send|core_client|webhook_queue|live/|process.env|ts-expect-error\" src/main.ts   (expect nothing)"
if grep -nE "outbox_send|core_client|webhook_queue|live/|process.env|ts-expect-error" src/main.ts; then failed=1; else echo "(no match)"; fi
cd ..

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
