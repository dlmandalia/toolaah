#!/usr/bin/env bash
# U3.30 evidence run: the two raw-SQL targets (spec AC1-AC2, timed together), the two models
# (AC4-AC5, timed together), the gate filter list (AC6), the no-variable run (AC7), the leftover
# database count (AC9), and the raw_sql_dest_jid stop (AC3, requirement 7).
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#          bash evidence/U3.30/run.sh <worktree>
# Needs cargo and psql (or docker exec into the server container, PSQL="docker exec -i <c> psql -U
# postgres") on PATH. Prints the log body; the caller writes the header.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2
read -r -a psql <<<"${PSQL:-psql $TOOLAAH_TEST_PG_URL}"

inv=(cargo test -p toolaah-docs --features postgres --test raw_sql_invoice -- --include-ignored)
qe=(cargo test -p toolaah-outbox --features postgres --test raw_sql_query_escalate -- --include-ignored)
leftover="select count(*) from pg_database where datname like 'toolaah_u330_%'"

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
echo "# Build first, so the timings below are test time only."
cargo test -p toolaah-docs --features postgres --test raw_sql_invoice --no-run -q 2>&1 | tail -1
cargo test -p toolaah-outbox --features postgres --test raw_sql_query_escalate --no-run -q 2>&1 | tail -1

echo
echo "# AC1 + AC2: the raw-SQL targets, timed together (budget < 30 s)"
start=$(date +%s.%N)
step "${inv[@]}"
step "${qe[@]}"
echo "raw-SQL wall time: $(echo "$(date +%s.%N) - $start" | bc) s"

echo
echo "# AC3: raw_sql_dest_jid is not written (requirement 7): toolaah-settings has no PostgreSQL client"
step grep -nE 'sqlx|postgres' crates/toolaah-settings/Cargo.toml
step ls crates/toolaah-settings/tests/raw_sql_dest_jid

echo
echo "# AC9: no database left behind"
step "${psql[@]}" -Atc "$leftover"

echo
echo "# AC6: the gate filter lists every raw_sql_invoice test"
step cargo test -p toolaah-docs --features postgres -- raw_sql_invoice --include-ignored --list

echo
echo "# AC7: TOOLAAH_TEST_PG_URL unset (must fail, naming the variable)"
step env -u TOOLAAH_TEST_PG_URL "${inv[@]}"

echo
echo "# AC4 + AC5: the models, timed together (budget 10 min)"
start=$(date +%s.%N)
step cargo test --locked --manifest-path ops/model-check-invoice/Cargo.toml -- --nocapture
step cargo test --locked --manifest-path ops/model-check-query/Cargo.toml -- --nocapture
echo "model wall time: $(echo "$(date +%s.%N) - $start" | bc) s"
