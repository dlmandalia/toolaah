#!/usr/bin/env bash
# U3.28 evidence run: the raw-SQL gate, its test list, the leftover-database query, the no-variable
# and feature-off runs, two concurrent gate runs, and the booking_post model.
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#          bash evidence/U3.28/run.sh <worktree>
# Needs cargo and psql on PATH. Prints the log body; the caller writes the header.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2

gate=(cargo test -p toolaah-outbox --features postgres -- raw_sql_constraints)
leftover="select count(*) from pg_database where datname like 'toolaah_rsc_%'"

step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s+(Compiling|Checking) '
  echo "exit=${PIPESTATUS[0]}"
}

echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $wt"
echo "rustc: $(rustc --version)"
echo "server: $(psql "$TOOLAAH_TEST_PG_URL" -Atc 'select version()')"

step "${gate[@]}"
step cargo test -p toolaah-outbox --features postgres --test raw_sql_constraints -- --list
step psql "$TOOLAAH_TEST_PG_URL" -Atc "$leftover"

echo
echo "# AC4: feature on, TOOLAAH_TEST_PG_URL unset (must fail, naming the variable)"
step env -u TOOLAAH_TEST_PG_URL "${gate[@]}"

echo
echo "# AC1: feature off, no variable (the target compiles empty)"
step env -u TOOLAAH_TEST_PG_URL cargo test -p toolaah-outbox -- raw_sql_constraints

echo
echo "# AC8: two gate runs started at the same time against the same server. Two cargo invocations"
echo "# serialise on the build-directory lock, so both runs start the gate's test binary directly with the"
echo "# gate filter (two processes, own pids, own databases)."
bin=$(cargo test -p toolaah-outbox --features postgres --test raw_sql_constraints --no-run 2>&1 \
  | sed -nE 's/.*Executable .*\((.*raw_sql_constraints-[^)]*)\).*/\1/p')
bin=$(realpath "$bin")
echo "binary: $bin"
out1=$(mktemp) out2=$(mktemp)
echo "start: $(date -u +%T.%N)"
(cd crates/toolaah-outbox && "$bin" raw_sql_constraints) >"$out1" 2>&1 &
p1=$!
(cd crates/toolaah-outbox && "$bin" raw_sql_constraints) >"$out2" 2>&1 &
p2=$!
wait "$p1"; e1=$?
wait "$p2"; e2=$?
echo "both done: $(date -u +%T.%N)"
for i in 1 2; do
  f=out$i e=e$i
  echo "run $i: exit=${!e}"
  if [[ ${!e} -eq 0 ]]; then
    grep -E 'raw_sql_constraints::|test result: .* [1-9][0-9]* passed' "${!f}"
  else
    cat "${!f}"
  fi
done
rm -f "$out1" "$out2"
step psql "$TOOLAAH_TEST_PG_URL" -Atc "$leftover"

echo
echo "# Model: ops/model-check-booking"
cd ops/model-check-booking || exit 2
step cargo test --release --locked -- --nocapture
