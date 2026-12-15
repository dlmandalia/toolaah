#!/usr/bin/env bash
# CR-161 evidence run (D-641): the live U3.22 `notes` suite (SC-15 at_fr_124_a/b/c, at_fr_125_a and
# the rest) against a scratch copy of the compose.test.yml stack built from this checkout.
# Makes the stack secrets, builds the test images, then TEMPORARILY edits compose.test.yml (top-level
# `name: toolaah-cr161`, the two lines that publish 127.0.0.1:55432 removed) so the shared
# toolaah-test project and its Postgres are untouched, brings the stack up with --wait, runs the
# suite, then `down -v` on toolaah-cr161 only and `git checkout -- compose.test.yml`. The whole run
# holds `flock /home/dipen/.toolaah-factory/live-u322.lock`: host ports 18080 to 18083 are shared by
# every job.
#
# Run: bash evidence/CR-161/run.sh [worktree] 2>&1 | tee evidence/CR-161/u322.log
set -uo pipefail

LOCK=/home/dipen/.toolaah-factory/live-u322.lock
if [ -z "${CR161_LOCKED:-}" ]; then
  echo "\$ flock $LOCK bash $0 $*"
  exec env CR161_LOCKED=1 flock "$LOCK" bash "$0" "$@"
fi

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
PROJECT=toolaah-cr161
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: live U3.22 notes (lock held: $LOCK)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"

failed=0
DC=(docker compose -f compose.test.yml --profile full)

restore() {
  echo
  echo "## down (project $PROJECT only) and restore compose.test.yml"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p $PROJECT ps -a (expect empty)"
  docker compose -p "$PROJECT" ps -a 2>&1
}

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
if [ "$rc" != 0 ]; then
  echo "result: FAIL (build)"
  exit 1
fi

echo
echo "## temporary compose.test.yml edit: name $PROJECT, no 127.0.0.1:55432 publish"
echo "\$ sed -i -e 's/^name: toolaah-test\$/name: $PROJECT/' -e '/^    ports:\$/{N;/127\\.0\\.0\\.1:55432/d}' compose.test.yml"
sed -i -e "s/^name: toolaah-test\$/name: $PROJECT/" -e '/^    ports:$/{N;/127\.0\.0\.1:55432/d}' compose.test.yml
trap restore EXIT
echo "\$ git diff -- compose.test.yml"
git diff -- compose.test.yml
if ! grep -q "^name: $PROJECT\$" compose.test.yml || grep -q '"127.0.0.1:55432:5432"' compose.test.yml; then
  echo "result: FAIL (compose edit)"
  exit 1
fi

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
"${DC[@]}" ps -a --format 'table {{.Name}}\t{{.Service}}\t{{.Status}}' 2>&1 | mask
if [ "$up" != 0 ]; then
  echo "result: FAIL (up)"
  exit 1
fi

echo
echo "## live U3.22 notes suite"
echo "\$ cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture 2>&1 | mask
t=${PIPESTATUS[0]}
echo "cargo test exit: $t"
[ "$t" = 0 ] || failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
