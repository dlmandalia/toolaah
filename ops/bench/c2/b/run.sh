#!/usr/bin/env bash
# toolaah G7 C2 cloud-path bench (U3.12b, M35/M36): 04-lld/03-w3.md §3 row
# U3.12b, §1.3 evidence, §4 claim/lease asserts, §5 budget and A25.
#
#   bash ops/bench/c2/b/run.sh [flags]     (--help lists them and the gate)
#
# Writes evidence/g7-c2b/cost.json (plan usage estimate) first, gates on it and
# sends nothing unless the gate holds and --live is passed. The logic is in
# c2b.py (python3 standard library, run with -I).
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
exec python3 -I "$here/c2b.py" "$@"
