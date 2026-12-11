#!/usr/bin/env bash
# CR-107 evidence run: bash evidence/CR-107/run.sh <linux|windows> <checkout>
# Needs TOOLAAH_TEST_DB_URL for the pg tests (value is never printed).
set -uo pipefail
cd "$2" || exit 1
echo "run: $1"
echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "node: $(node --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
echo "TOOLAAH_TEST_DB_URL: ${TOOLAAH_TEST_DB_URL:+set (value not logged)}"
rc=0
step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s*(Compiling|Blocking|Downloaded|Updating) '
  local s=${PIPESTATUS[0]}
  echo "exit=$s"
  [ "$s" -eq 0 ] || rc=1
}
step grep -n 'RATE_MISSING: &str = "rate_missing"' crates/toolaah-do/src/checks/rules.rs
step cargo test -p toolaah-do --locked --test checks
step cargo test -p toolaah-do --locked --features postgres --test pg -- cr087 cr107
step cargo test -p toolaah-api --locked --test docs_do
step grep -n "required: \[name, invoice_net_paise\]" contracts/openapi/paths/do.yaml
step grep -n rate_missing contracts/openapi/paths/do.yaml 04-lld/00-contracts-api.md
step grep -n "allotted_paise?:" toolaah-ui/src/api/gen/schema.d.ts
step bash -c "cd toolaah-ui && npx vitest run tests/do/do.test.tsx"
echo
echo "\$ grep -rn 'cr087_missing_rate_gives_no_warning\|cr087_missing_rate_no_warning_no_block' crates/"
grep -rn 'cr087_missing_rate_gives_no_warning\|cr087_missing_rate_no_warning_no_block' crates/
echo "exit=$? (1 = no match, expected)"
echo
echo "overall=$rc"
exit $rc
