#!/usr/bin/env bash
# CR-150 evidence run: the toolaah-outbox `queue` target (MemStore), the `pg` target with
# pg-tests (live Postgres), and core-bin `bridge_seams` with TOOLAAH_REQUIRE_PG=1 (a SKIP db
# panics, so the live case must run), clippy on both crates, and the acceptance greps and diff.
# `red` removes the kind check from `complete_kinds` on both stores (MemStore matches by id only;
# the Postgres `kind = ANY($2)` filters become `$2 IS NOT NULL`, so `complete_kinds` behaves like
# `complete`), runs the new tests (expects failures) and restores the branch files.
#
# Run: bash evidence/CR-150/run.sh <red|linux|windows> [worktree] 2>&1 | tee evidence/CR-150/<run>.log
# The DB URL is read from the untracked ~/.config/toolaah/test-pg-url (the same file
# factory/checks.sh reads) and never printed; every output line is masked for postgres URLs.
set -uo pipefail

LABEL=${1:?red, linux or windows}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
URL_FILE=${URL_FILE:-"$HOME/.config/toolaah/test-pg-url"}
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

failed=0
LINES='^\s+Running |^test |^test result|panicked|SKIP db|^error|-->|left:|right:'
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local rc=$?
  echo "exit: $rc"
  [ "$rc" = 0 ] || failed=1
  echo "$out" | grep -E "$LINES" | cut -c1-240 | mask
}

if [ ! -r "$URL_FILE" ]; then
  echo "no $URL_FILE: live DB run not possible"
  exit 2
fi
TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
TOOLAAH_TEST_PG_URL="$TOOLAAH_TEST_DB_URL"
export TOOLAAH_TEST_DB_URL TOOLAAH_TEST_PG_URL
echo "test db url: set (not shown), TOOLAAH_REQUIRE_PG=1"

MEM=crates/toolaah-outbox/src/queue/mem.rs
PG=crates/toolaah-outbox/src/pg/queue.rs
BRIDGE=crates/toolaah-core-bin/src/bridge.rs

tests() {
  echo
  echo "## MemStore: the queue target (complete_kinds module)"
  run cargo test --locked -p toolaah-outbox --test queue
  echo
  echo "## live Postgres: the pg target with pg-tests (complete and complete_kinds cases)"
  run cargo test --locked -p toolaah-outbox --features pg-tests --test pg -- complete
  echo
  echo "## bridge_seams on the live DB (MemStore ack cases; the pg case on the test DB)"
  TOOLAAH_REQUIRE_PG=1 run cargo test --locked -p toolaah-core-bin --test bridge_seams
}

if [ "$LABEL" = red ]; then
  trap 'git checkout -q HEAD -- "$MEM" "$PG"' EXIT
  echo
  echo "## red: complete_kinds without the kind check (behaves like complete)"
  echo "\$ sed -i 's/r.id == id \&\& kinds.contains(\&r.kind)/r.id == id \&\& !kinds.is_empty()/' $MEM"
  sed -i 's/r.id == id \&\& kinds.contains(\&r.kind)/r.id == id \&\& !kinds.is_empty()/' "$MEM"
  echo "\$ sed -i 's/kind = ANY(\$2::text\[\])/\$2::text[] IS NOT NULL/' $PG"
  sed -i 's/kind = ANY(\$2::text\[\])/$2::text[] IS NOT NULL/' "$PG"
  git diff --stat -- "$MEM" "$PG"
  git diff -U0 -- "$MEM" "$PG" | grep -E '^[-+] '
  tests
  git checkout -q HEAD -- "$MEM" "$PG"
  trap - EXIT
  echo
  echo "\$ git status --porcelain -- $MEM $PG (expect none: branch files restored)"
  git status --porcelain -- "$MEM" "$PG"
  echo
  echo "result: $([ "$failed" = 1 ] && echo "RED (expected)" || echo "GREEN (unexpected)")"
  exit 0
fi

tests

echo
echo "## clippy"
LINES='^warning|^error|Finished' run cargo clippy --locked -p toolaah-outbox -p toolaah-core-bin --all-targets -- -D warnings
LINES='^warning|^error|Finished' run cargo clippy --locked -p toolaah-outbox --features pg-tests --all-targets -- -D warnings

echo
echo "## acceptance greps"
echo "\$ grep -n complete_kinds (store, Queue, MemStore, PgOutboxStore)"
grep -n "complete_kinds" crates/toolaah-outbox/src/queue/store.rs crates/toolaah-outbox/src/queue/mod.rs \
  "$MEM" "$PG" || failed=1
echo "\$ grep -n -A1 'const DONE_KINDS\|const EXISTS_KINDS' $PG"
grep -n -A1 'const DONE_KINDS\|const EXISTS_KINDS' "$PG" || failed=1
echo "\$ grep -n 'complete_kinds(id, &KINDS)' $BRIDGE"
grep -n 'complete_kinds(id, &KINDS)' "$BRIDGE" || failed=1
echo "\$ grep -n 'queue.complete(' $BRIDGE (expect none)"
grep -n 'queue.complete(' "$BRIDGE" && failed=1
echo "\$ git diff -U0 origin/main...HEAD -- crates/toolaah-outbox/src | grep -E '^[-+]' | grep -v '^[-+][-+]' (complete's body and DONE untouched: only added lines)"
git diff -U0 origin/main...HEAD -- crates/toolaah-outbox/src | grep -E '^[-+]' | grep -v '^[-+][-+]' > /tmp/cr150-diff.$$
echo "added lines: $(grep -c '^+' /tmp/cr150-diff.$$), removed lines: $(grep -c '^-' /tmp/cr150-diff.$$)"
grep '^-' /tmp/cr150-diff.$$
grep -q '^-' /tmp/cr150-diff.$$ && { grep '^-' /tmp/cr150-diff.$$ | grep -qv '^-/// ' && failed=1; }
rm -f /tmp/cr150-diff.$$
PAT='postgres:/''/[^*]'
echo "\$ grep -rn (unmasked postgres URL: scheme, then any char but '*') evidence/CR-150/ (expect none)"
grep -rn "$PAT" evidence/CR-150/ && failed=1
echo "\$ git diff --name-only origin/main...HEAD"
git diff --name-only origin/main...HEAD
git diff --name-only origin/main...HEAD |
  grep -vE '^(crates/toolaah-outbox/src/queue/(mod|store|mem)\.rs|crates/toolaah-outbox/src/pg/queue\.rs|crates/toolaah-outbox/tests/queue/.*|crates/toolaah-outbox/tests/pg/queue\.rs|crates/toolaah-core-bin/src/bridge\.rs|crates/toolaah-core-bin/tests/bridge_seams\.rs|evidence/CR-150/.*)$' && failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
