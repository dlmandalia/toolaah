#!/usr/bin/env bash
# CR-198 invoice benches (04-lld/09-delta-v048-budgets.md §1) on a local PostgreSQL 16: runs the
# invoice_g7_bench test, writes its CR198_BENCH_JSON object to <out_dir>/bench.json, prints a
# table and exits with the cargo exit code. Not the G-VPS gate; see README.md.
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#          bash ops/bench/invoice/run.sh [out_dir]      (default evidence/CR-198/)
# CR198_BENCH_N sets the iterations per operation (default 200; below 200 fails).
set -uo pipefail

root=$(cd "$(dirname "$0")/../../.." && pwd)
out=${1:-$root/evidence/CR-198}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
mkdir -p "$out" || exit 2
cd "$root" || exit 2

log=$(mktemp)
cargo test -p toolaah-docs --features postgres --test invoice_g7_races -- invoice_g7_bench \
  --include-ignored --nocapture --test-threads=1 2>&1 | tee "$log"
rc=${PIPESTATUS[0]}
json=$(grep -o 'CR198_BENCH_JSON {.*' "$log" | head -1 | sed 's/^CR198_BENCH_JSON //')
rm -f "$log"

if [ -z "$json" ]; then
  echo "bench: no CR198_BENCH_JSON line, nothing written" >&2
  [ "$rc" -eq 0 ] && rc=1
  exit "$rc"
fi
printf '%s\n' "$json" >"$out/bench.json"
echo
echo "bench: wrote $out/bench.json"
python3 -I - "$out/bench.json" <<'EOF'
import json, sys
d = json.load(open(sys.argv[1]))
print(f"server {d['pg_version']}")
cols = ["n", "errors", "p50_ms", "p95_ms", "p99_ms", "max_ms", "budget_p99_ms", "cap_p99_ms"]
print(f"{'op':<18}" + "".join(f"{c:>14}" for c in cols) + "  p99 vs budget")
for op in ["ingest", "first_current", "confirm", "confirm_dn_adjust"]:
    o = d[op]
    p99, budget = o["p99_ms"], o["budget_p99_ms"]
    verdict = "no timing" if p99 is None else ("within" if p99 <= budget else "OVER")
    print(f"{op:<18}" + "".join(f"{json.dumps(o[c]):>14}" for c in cols) + f"  {verdict}")
EOF
exit "$rc"
