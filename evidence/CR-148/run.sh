#!/usr/bin/env bash
# CR-148 evidence run (D-628): root /healthz and /readyz aliases.
# `red` puts origin/main's router.rs in place, runs only root_alias (expects failures) and restores
# the branch file. `linux` / `windows` run the whole edge_read target, toolaah-core-bin, clippy,
# the acceptance greps and the diff. `stack` builds toolaah-core:test from this checkout, brings up
# compose.test.yml --profile full with --wait under its own project name, records ps, the HTTP
# codes of the four health paths on 127.0.0.1:18080 and the core logs, then runs down -v.
#
# Run: bash evidence/CR-148/run.sh <red|linux|windows|stack> [worktree] 2>&1 | tee evidence/CR-148/<run>.log
# The stack secrets are the git-ignored tests/.secrets/ files (tests/stack-secrets.sh prints names
# only); no value or DB URL is printed, and every output line is masked for postgres:// URLs.
set -uo pipefail

LABEL=${1:?red, linux, windows or stack}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
PROJECT=toolaah-cr148
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

failed=0
LINES='^\s+Running |^test |^test result|panicked|left:|right:|^error|-->'
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$LINES" | cut -c1-240 | mask
}

F=crates/toolaah-api/src/router.rs

if [ "$LABEL" = stack ]; then
  echo "docker: $(docker version --format '{{.Server.Version}}')"
  DC=(docker compose -p "$PROJECT" -f compose.test.yml --profile full)
  echo
  echo "## secrets (names only)"
  bash tests/stack-secrets.sh
  echo
  echo "## build toolaah-core:test from this checkout"
  echo "\$ docker build -f deploy/images/test/toolaah-core.Dockerfile -t toolaah-core:test ."
  docker build -q -f deploy/images/test/toolaah-core.Dockerfile -t toolaah-core:test . 2>&1 | tail -n 5
  echo "build exit: ${PIPESTATUS[0]}"
  echo
  echo "## up"
  echo "\$ ${DC[*]} up -d --wait"
  "${DC[@]}" up -d --wait 2>&1 | mask
  up=${PIPESTATUS[0]}
  echo "up --wait exit: $up"
  [ "$up" = 0 ] || failed=1
  echo
  echo "## ps"
  echo "\$ ${DC[*]} ps"
  "${DC[@]}" ps --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask
  echo
  echo "## health paths on 127.0.0.1:18080"
  for path in /readyz /healthz /v1/readyz /v1/healthz; do
    code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:18080$path")
    echo "GET $path -> $code"
    case "$path" in */readyz) [ "$code" = 200 ] || failed=1 ;; esac
  done
  echo
  echo "## core logs"
  "${DC[@]}" logs --no-color toolaah-core 2>&1 | tail -n 40 | cut -c1-240 | mask
  echo
  echo "## down"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ docker compose -p $PROJECT ps -a (expect empty)"
  docker compose -p "$PROJECT" ps -a 2>&1
  echo
  echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
  exit "$failed"
fi

echo "rust: $(rustc --version)"

if [ "$LABEL" = red ]; then
  echo
  echo "## red: the new tests on origin/main's router.rs (no root aliases)"
  trap 'git checkout -q HEAD -- "$F"' EXIT
  echo "\$ git checkout origin/main -- $F"
  git checkout -q origin/main -- "$F"
  echo "\$ grep -n '\"/healthz\"\\|\"/readyz\"' $F (expect none)"
  grep -n '"/healthz"\|"/readyz"' "$F"
  run cargo test --locked -p toolaah-api --test edge_read root_alias
  echo
  echo "result: $([ "$failed" = 1 ] && echo "RED (expected)" || echo "GREEN (unexpected)")"
  exit 0
fi

echo
echo "## the new root_alias tests"
run cargo test --locked -p toolaah-api --test edge_read root_alias

echo
echo "## the whole edge_read target (fr_1, errors, nfr_2 unchanged)"
run cargo test --locked -p toolaah-api --test edge_read

echo
echo "## toolaah-core-bin (startup.rs /v1/readyz)"
LINES='^test result|panicked|^error' run cargo test --locked -p toolaah-core-bin

echo
echo "## clippy"
LINES='^warning|^error|Finished' run cargo clippy --locked -p toolaah-api --all-targets -- -D warnings

echo
echo "## acceptance greps"
echo "\$ grep -n '\"/healthz\"\\|\"/readyz\"\\|\"/v1/healthz\"\\|\"/v1/readyz\"' $F"
grep -n '"/healthz"\|"/readyz"\|"/v1/healthz"\|"/v1/readyz"' "$F" || failed=1
echo "\$ sed -n 1,6p $F"
sed -n 1,6p "$F"
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-api/src/router\.rs|crates/toolaah-api/tests/.*|evidence/CR-148/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
