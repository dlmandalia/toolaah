#!/usr/bin/env bash
# CR-164 test evidence: `crates/toolaah-core-bin/tests/wire_vaults.rs` twice, first on the live test
# database in require mode (the DB case may not skip), then without `TOOLAAH_TEST_DB_URL` (the DB
# case prints `SKIP db`, the MockDb case still answers 503 / 3004). The URL comes from
# $HOME/.config/toolaah/test-pg-url (the same file factory/checks.sh reads) and is masked.
#
# Run: bash evidence/CR-164/tests.sh <label> [worktree] 2>&1 | tee evidence/CR-164/<label>.log
set -uo pipefail

LABEL=${1:-linux}
ROOT=${2:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"
mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

failed=0
url="$(tr -d '\r\n' < "$HOME/.config/toolaah/test-pg-url")"

echo
echo "\$ TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://*** cargo test --locked -p toolaah-core-bin --test wire_vaults -- --nocapture"
out=$(TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL="$url" \
  cargo test --locked -p toolaah-core-bin --test wire_vaults -- --nocapture 2>&1)
rc=$?
grep -v '^\s*Compiling' <<<"$out" | mask
echo "exit: $rc"
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$out")"
[ "$rc" = 0 ] || failed=1

echo
echo "\$ env -u TOOLAAH_TEST_DB_URL cargo test --locked -p toolaah-core-bin --test wire_vaults -- --nocapture"
out=$(env -u TOOLAAH_TEST_DB_URL -u TOOLAAH_REQUIRE_PG \
  cargo test --locked -p toolaah-core-bin --test wire_vaults -- --nocapture 2>&1)
rc=$?
grep -v '^\s*Compiling' <<<"$out" | mask
echo "exit: $rc"
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$out")"
[ "$rc" = 0 ] || failed=1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
