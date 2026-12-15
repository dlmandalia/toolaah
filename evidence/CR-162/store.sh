#!/usr/bin/env bash
# CR-162 store evidence: the live Postgres `crates/toolaah-notes/tests/store.rs` suite in require
# mode (a pg test may not skip). The URL comes from $HOME/.config/toolaah/test-pg-url (the
# compose.test.yml `db` Postgres) and is masked in the output.
#
# Run: bash evidence/CR-162/store.sh <label> [worktree] 2>&1 | tee evidence/CR-162/<label>.log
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
echo "\$ TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://*** cargo test --locked -p toolaah-notes --features postgres --test store -- --nocapture"
out=$(cargo test --locked -p toolaah-notes --features postgres --test store -- --nocapture 2>&1)
rc=$?
grep -v '^\s*Compiling' <<<"$out" | mask
echo "exit: $rc"
echo "SKIP pg lines: $(grep -c 'SKIP pg' <<<"$out")"
exit "$rc"
