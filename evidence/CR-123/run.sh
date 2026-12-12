#!/usr/bin/env bash
# CR-123 evidence run: the toolaah-wa-bridge suite (every existing test plus test/fake/), the
# test build keeping dist/fake/test_listener.js, the prod build dropping dist/fake with an empty
# grep of dist/ for the route and the listener, no prod source importing src/fake, and the
# changed-path and package.json checks.
#
# npm test is given the tap reporter so Node 22 and Node 24 print the same summary lines.
# Run: bash evidence/CR-123/run.sh <os label> [worktree] 2>&1 | tee evidence/CR-123/<os>.log
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(if [ -r /etc/os-release ]; then . /etc/os-release && echo "$PRETTY_NAME"; else cmd.exe //c ver | tr -d '\r' | grep .; fi)"
echo "node: $(node --version), npm $(npm --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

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
run '^not ok|^# (tests|suites|pass|fail|cancelled|skipped)|^ok [0-9]+ - .*(set|advance|healthz|404|405|role|cap|build:prod)' npm test -- --test-reporter=tap

run 'error' npm run build
echo
echo "\$ test -f dist/fake/test_listener.js   (the test build keeps the listener)"
if test -f dist/fake/test_listener.js; then echo "present"; else echo "MISSING"; failed=1; fi

run 'error' npm run build:prod
echo
echo "\$ test ! -e dist/fake"
if test -e dist/fake; then echo "dist/fake EXISTS"; failed=1; else echo "absent"; fi

echo
echo "\$ grep -rl -e '/v1/test/clock' -e 'startTestListener' dist   (expect nothing)"
if grep -rl -e '/v1/test/clock' -e 'startTestListener' dist; then failed=1; else echo "(no match)"; fi
rm -rf dist
cd ..

echo
echo "\$ git grep -n 'fake/' -- toolaah-wa-bridge/src ':!toolaah-wa-bridge/src/fake'   (expect nothing)"
if git grep -n 'fake/' -- toolaah-wa-bridge/src ':!toolaah-wa-bridge/src/fake'; then failed=1; else echo "(no match)"; fi

echo
echo "\$ git diff origin/main...HEAD -- toolaah-wa-bridge/package.json toolaah-wa-bridge/package-lock.json   (expect nothing)"
d=$(git diff origin/main...HEAD -- toolaah-wa-bridge/package.json toolaah-wa-bridge/package-lock.json)
if [ -n "$d" ]; then echo "$d"; failed=1; else echo "(no diff)"; fi

echo
echo "\$ git diff --name-only origin/main...HEAD   (expect only toolaah-wa-bridge/src/fake, toolaah-wa-bridge/test, evidence/CR-123)"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD | grep -vE '^(toolaah-wa-bridge/src/fake/|toolaah-wa-bridge/test/|toolaah-wa-bridge/package\.json$|evidence/CR-123/)' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
