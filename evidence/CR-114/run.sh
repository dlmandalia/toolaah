#!/usr/bin/env bash
# CR-114 evidence run: bash evidence/CR-114/run.sh <linux|windows> <checkout>
# The postgres tests need TOOLAAH_TEST_PG_URL; it is read from $HOME/.config/toolaah/test-pg-url
# when unset and never echoed.
set -uo pipefail
cd "$2" || exit 1
if [ -z "${TOOLAAH_TEST_PG_URL:-}" ] && [ -r "$HOME/.config/toolaah/test-pg-url" ]; then
  TOOLAAH_TEST_PG_URL="$(tr -d '\r\n' < "$HOME/.config/toolaah/test-pg-url")"
fi
export TOOLAAH_TEST_PG_URL="${TOOLAAH_TEST_PG_URL:-}"
echo "run: $1"
echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
echo "TOOLAAH_TEST_PG_URL set: $([ -n "$TOOLAAH_TEST_PG_URL" ] && echo yes || echo no)"
step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -E '^(test |test result|running|     Running|error|ok|FAIL)|passed|failed|panicked'
  echo "exit: ${PIPESTATUS[0]}"
}
step cargo test --locked -p toolaah-idem --features pg-tests
step cargo test --locked -p toolaah-core-bin --test wire_wa
step cargo test --locked -p toolaah-core-bin --test pg_slots
echo
echo "\$ grep -n \"set_idem\" crates/toolaah-core-bin/src/wire/wa.rs"
grep -n "set_idem" crates/toolaah-core-bin/src/wire/wa.rs
echo
echo "\$ grep -rn \"no Postgres store yet\\|no \\\`msg_claim\\\`\" crates/toolaah-idem/src crates/toolaah-core-bin/src/wire/wa.rs"
grep -rn "no Postgres store yet\|no \`msg_claim\`" crates/toolaah-idem/src crates/toolaah-core-bin/src/wire/wa.rs
echo "exit: $? (1 = no match)"
