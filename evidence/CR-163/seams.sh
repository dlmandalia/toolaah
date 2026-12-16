#!/usr/bin/env bash
# CR-163 seams evidence: `crates/toolaah-core-bin/tests/bridge_seams.rs` on the live test database in
# require mode (a pg test may not skip), including `bridge_seams_pg_outbox_waits_on_real_time`. The
# URL comes from $HOME/.config/toolaah/test-pg-url (the same file factory/checks.sh reads) and is
# masked in the output.
#
# Run: bash evidence/CR-163/seams.sh <label> [worktree] 2>&1 | tee evidence/CR-163/<label>.log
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

TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$HOME/.config/toolaah/test-pg-url")"
export TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1
echo
echo "\$ TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://*** cargo test --locked -p toolaah-core-bin --test bridge_seams -- --nocapture"
out=$(cargo test --locked -p toolaah-core-bin --test bridge_seams -- --nocapture 2>&1)
rc=$?
grep -v '^\s*Compiling' <<<"$out" | mask
echo "exit: $rc"
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$out")"
exit "$rc"
