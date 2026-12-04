#!/usr/bin/env bash
# U3.24 settle bench, Linux entry point: runs the M38 settle bench, then the latency gate on
# its output, and exits with the gate's exit code (0 pass, 1 gate fail, 2 usage/input).
#   bash ops/bench/settle/run.sh [--out DIR] [--profile gvps|none] [--reps N] [--txns-per-rep N]
#                                [--rtt-p99-ms N] [--fsync-p99-ms N]
# Default --out is evidence/U3.24/run-linux. Flags and output: ops/bench/settle/README.md.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
out="$root/evidence/U3.24/run-linux"
args=()
while (($#)); do
  case $1 in
    --out)
      out=${2:?--out needs a value}
      shift 2
      ;;
    *)
      args+=("$1")
      shift
      ;;
  esac
done
mkdir -p "$out"
# cargo runs the bench from the crate directory, so pass an absolute path.
out=$(cd "$out" && pwd)

gate="$root/ops/bench/common/latency_gate.py"
[[ -f $gate ]] || gate="$here/latency_gate.py"

(cd "$root" && cargo bench -p toolaah-notes --features bench --bench settle --locked -- \
  --out "$out" ${args[@]+"${args[@]}"})

rc=0
python3 "$gate" "$out" || rc=$?
exit "$rc"
