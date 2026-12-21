#!/usr/bin/env bash
# CR-198 evidence run: the invoice_g7_races tests (R14, the x100 races, the lock order; AC2, AC7)
# with the pg_locks snapshots in evidence/CR-198/pg_locks.txt, the benches (AC8, also with
# CR198_BENCH_N=199), the no-variable run (AC3), the leftover database count (AC4), then
# evidence/CR-198/summary.json from this run's output.
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#          bash evidence/CR-198/run.sh <worktree>
# Needs cargo, python3 and psql (or docker exec into the server container, PSQL="docker exec -i <c>
# psql -U postgres") on PATH. Prints the log body; the caller writes the header.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2
read -r -a psql <<<"${PSQL:-psql $TOOLAAH_TEST_PG_URL}"
ev=evidence/CR-198

races=(cargo test -p toolaah-docs --features postgres --test invoice_g7_races -- invoice_g7_races
  --include-ignored --nocapture)
leftover="select count(*) from pg_database where datname like 'toolaah_cr198_%'"
races_log=$(mktemp)

step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s+(Compiling|Checking) '
  echo "exit=${PIPESTATUS[0]}"
}

checkout="$(git rev-parse --short HEAD) ($(git branch --show-current))"
server=$("${psql[@]}" -Atc 'select version()')
echo "checkout: $checkout, $wt"
echo "rustc: $(rustc --version)"
echo "server: $server"

echo
echo "# Build first, so the runs below are test time only."
cargo test -p toolaah-docs --features postgres --test invoice_g7_races --no-run -q 2>&1 | tail -1

echo
echo "# AC2 + AC7: R14, the x100 races and the lock order; pg_locks snapshots to $ev/pg_locks.txt"
: >"$ev/pg_locks.txt"
step env CR198_PG_LOCKS_OUT="$wt/$ev/pg_locks.txt" "${races[@]}" | tee "$races_log"

echo
echo "# AC8: the benches (n = 200), bench.json to $ev/"
step bash ops/bench/invoice/run.sh "$ev"

echo
echo "# AC8: CR198_BENCH_N=199 (must fail)"
step env CR198_BENCH_N=199 bash ops/bench/invoice/run.sh "$(mktemp -d)"

echo
echo "# AC3: TOOLAAH_TEST_PG_URL unset (every test must fail, naming the variable)"
step env -u TOOLAAH_TEST_PG_URL "${races[@]}"

echo
echo "# AC4: no database left behind"
step "${psql[@]}" -Atc "$leftover"
count=$("${psql[@]}" -Atc "$leftover")

python3 -I - "$races_log" "$ev/bench.json" "$ev/summary.json" "$server" "$checkout" "$count" <<'EOF'
import json, re, sys
log, bench, out, server, checkout, count = sys.argv[1:]
text = open(log).read()
suites = {}
for m in re.finditer(r"^invoice_g7_races (\S+) rounds=(\d+) overlapped=(\d+) violations=(\d+)", text, re.M):
    suites[m.group(1)] = {"rounds": int(m.group(2)), "overlapped": int(m.group(3)),
                          "violations": int(m.group(4))}
results = {m.group(1): m.group(2) == "ok"
           for m in re.finditer(r"^test invoice_g7_races::(\S+) \.\.\. (ok|FAILED)", text, re.M)}
try:
    bench_obj = json.load(open(bench))
except OSError:
    bench_obj = None
summary = {
    "pg_version": server,
    "checkout": checkout,
    "races": suites,
    "r14": {k: v for k, v in results.items() if k.startswith("r14_")},
    "lock_order": {k: v for k, v in results.items() if k.startswith("lock_order_")},
    "race_tests": {k: v for k, v in results.items() if "_x100" in k},
    "leftover_databases": int(count),
    "bench": bench_obj,
}
with open(out, "w") as f:
    json.dump(summary, f, indent=2)
    f.write("\n")
EOF
rm -f "$races_log"
echo
echo "# summary: $ev/summary.json"
cat "$ev/summary.json"
