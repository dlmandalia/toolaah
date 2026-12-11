#!/usr/bin/env bash
# U3.32 evidence run (spec AC1-AC8): the no-feature build, the delivery_net_g7 filter list, the
# standard run, the full 10^6-case G-61-2 run, the no-variable run, the leftover database count and
# the role / assertion greps. No timing is taken (spec requirement 11).
#
# Linux (bash):
#   TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres bash evidence/U3.32/run.sh <worktree>
# Windows: from PowerShell, through WSL2 (no Rust toolchain on the Windows host):
#   wsl -e bash -lc 'TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres bash <worktree>/evidence/U3.32/run.sh <worktree>'
# Needs cargo and psql (or docker exec into the server container, PSQL="docker exec -i <c> psql -U
# postgres") on PATH. The server is a PostgreSQL 16 trust cluster (crates/toolaah-read/tests/
# delivery_net_g7/README.md). Prints the log body; the caller writes the header.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2
read -r -a psql <<<"${PSQL:-psql $TOOLAAH_TEST_PG_URL}"

target=(cargo test -p toolaah-read --features postgres --test delivery_net_g7 --)
leftover="select count(*) from pg_database where datname like 'toolaah_u332_%'"
dir=crates/toolaah-read/tests/delivery_net_g7

step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s+(Compiling|Checking) '
  echo "exit=${PIPESTATUS[0]}"
}

echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $wt"
echo "rustc: $(rustc --version)"
echo "server: $("${psql[@]}" -Atc 'select version()')"

echo
echo "# AC1: without the postgres feature: 1 ignored test; run, it fails naming the feature and the variable"
step cargo test -p toolaah-read --test delivery_net_g7
step cargo test -p toolaah-read --test delivery_net_g7 -- --include-ignored

echo
echo "# AC2: the gate filter lists only delivery_net_g7 tests"
step cargo test -p toolaah-read --features postgres -- delivery_net_g7 --include-ignored --list

echo
echo "# AC3: the standard run"
step "${target[@]}" delivery_net_g7 --include-ignored --skip g61_2_remainder_full

echo
echo "# AC4: the full G-61-2 run (10^6 cases, fixed seed)"
step "${target[@]}" delivery_net_g7::remainder::g61_2_remainder_full_1e6 --include-ignored --exact --nocapture

echo
echo "# AC5: TOOLAAH_TEST_PG_URL unset (every test must fail, naming the variable)"
step env -u TOOLAAH_TEST_PG_URL "${target[@]}" delivery_net_g7 --include-ignored --skip g61_2_remainder_full

echo
echo "# AC6: no database left behind"
step "${psql[@]}" -Atc "$leftover"

echo
echo "# AC7: owner connections (su) only seed fixtures or read; attacks use app()"
step grep -n 'db.su()' "$dir"/*.rs

echo
echo "# AC8: no bare is_err; every expect_err names a SQLSTATE and a token"
step grep -n 'is_err()' "$dir"/*.rs
step grep -c 'expect_err(' "$dir"/*.rs
