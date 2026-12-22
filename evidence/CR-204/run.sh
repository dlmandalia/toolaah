#!/usr/bin/env bash
# CR-204 evidence run (#962, D-684, G7 F-3): party_contact.number in the FR-74 normalized form.
#
# Writes three logs next to this file:
#   party.log         cargo test -p toolaah-party (no postgres feature, TOOLAAH_TEST_DB_URL unset)
#   party-pg.log      cargo test -p toolaah-party --features postgres against PG16 with
#                     TOOLAAH_TEST_DB_URL set; the PG tests (pg::contacts_normalize included) run,
#                     not SKIP pg. Each test makes and drops its own schema.
#   wire-contacts.log cargo test -p toolaah-core-bin --test wire_contacts (unchanged crate, still green)
#
# Run: TOOLAAH_TEST_DB_URL=postgres://... bash evidence/CR-204/run.sh [worktree]
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT="$ROOT/evidence/CR-204"
cd "$ROOT"
: "${TOOLAAH_TEST_DB_URL:?set TOOLAAH_TEST_DB_URL to a PG16 database}"
DB_URL=$TOOLAAH_TEST_DB_URL
unset TOOLAAH_TEST_DB_URL

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

header() {
  echo "run: CR-204 $1"
  echo "date: $(date -u +%FT%TZ)"
  echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
  echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
  echo "rustc: $(rustc --version)"
}

# run <log> <label> <env...> -- <cmd...>
run() {
  local log=$1 label=$2
  shift 2
  {
    header "$label"
    echo
    echo "\$ $*" | mask
  } >"$OUT/$log"
  env "$@" 2>&1 | grep -v '^\s*Compiling' | mask >>"$OUT/$log"
  local rc=${PIPESTATUS[0]}
  # Drop cargo's trailing blank lines so the log ends on its last `test result:` line.
  sed -i -e :a -e '/^\n*$/{$d;N;ba' -e '}' "$OUT/$log"
  echo "$log: exit $rc"
  return "$rc"
}

failed=0
run party.log "toolaah-party without postgres" \
  cargo test -p toolaah-party || failed=1
run party-pg.log "toolaah-party with postgres (PG16)" \
  TOOLAAH_TEST_DB_URL="$DB_URL" \
  cargo test -p toolaah-party --features postgres || failed=1
run wire-contacts.log "toolaah-core-bin wire_contacts" \
  cargo test -p toolaah-core-bin --test wire_contacts || failed=1

for f in party.log party-pg.log wire-contacts.log; do
  echo "$f: $(grep -c '^test result: ok' "$OUT/$f") passing test result lines, $(grep -c 'SKIP pg' "$OUT/$f") SKIP pg"
done
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
