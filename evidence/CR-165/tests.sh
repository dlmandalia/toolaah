#!/usr/bin/env bash
# CR-165 test evidence: the `toolaah-wa-flow` `inbound_flow` and `qty_cut` tests and the core-bin
# `bridge::tests` unit test, then `crates/toolaah-core-bin/tests/wire_wa_flow.rs` and
# `crates/toolaah-notes/tests/store.rs` on a live test database in require mode (a pg test may not
# skip). `wire_wa_flow` needs a primary whose sync standby `vps` is streaming (`Db::tx`
# checks quorum before BEGIN), so the URL file is an argument: the default
# $HOME/.config/toolaah/test-pg-url is the one factory/checks.sh reads. The URL is masked.
#
# Run: bash evidence/CR-165/tests.sh <label> [url-file] [worktree] 2>&1 | tee evidence/CR-165/<label>.log
set -uo pipefail

LABEL=${1:-linux}
URL_FILE=${2:-"$HOME/.config/toolaah/test-pg-url"}
ROOT=${3:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
cd "$ROOT"
mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: $LABEL"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"

rc=0
run() {
  echo
  echo "\$ $*"
  out=$("$@" 2>&1)
  local r=$?
  grep -v '^\s*Compiling' <<<"$out" | mask
  echo "exit: $r"
  [ "$r" = 0 ] || rc=1
}

run cargo test --locked -p toolaah-wa-flow --test inbound_flow --test qty_cut
run cargo test --locked -p toolaah-core-bin --lib bridge::tests

TOOLAAH_TEST_DB_URL="$(tr -d '\r\n' < "$URL_FILE")"
export TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1
echo
echo "(TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://*** for the next command)"
run cargo test --locked -p toolaah-core-bin --test wire_wa_flow -- --nocapture
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$out")"
run cargo test --locked -p toolaah-notes --features postgres --test store
echo "SKIP pg lines: $(grep -c 'SKIP pg' <<<"$out")"
exit "$rc"
