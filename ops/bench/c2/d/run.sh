#!/usr/bin/env bash
# toolaah G7 C2 local-path bench, second 500 messages (U3.12d, M35/M36):
# 04-lld/03-w3.md §3 row U3.12d, §1.3 evidence, §4 max reply, §5 budget.
#
#   bash ops/bench/c2/d/run.sh             (no flags)
#
# Sends messages 500..999 down the local AI path through the driver, one at a
# time, saves the d-only HdrHistogram as <out>/local-500.hdr, merges it with
# U3.12c's evidence/g7-c2c/local-500.hdr into <out>/local-merged.hdr and writes
# <out>/summary.json. The parsing, merge and gate are in c2d.py (python3
# standard library, run with -I -B), which imports ops/bench/c2/c/hdr.py
# read-only. README.md has the driver contract, HISTOGRAM.md the histograms.
#
# Test-only overrides: C2D_DRIVER, C2D_EVIDENCE_DIR, C2C_HISTOGRAM.
set -euo pipefail

DEFAULT_DRIVER=tests/e2e/latency/ai/run-local.sh # SEAM (U3.12d): local AI path driver, owned by U3.02b

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../../.." && pwd)

if (($#)); then
  echo "usage: bash ops/bench/c2/d/run.sh   (no flags; exit 0 pass, 1 gate fail or not run, 2 usage)" >&2
  exit 2
fi

driver=${C2D_DRIVER:-$root/$DEFAULT_DRIVER}
out=${C2D_EVIDENCE_DIR:-$root/evidence/g7-c2d}
c2c=${C2C_HISTOGRAM:-$root/evidence/g7-c2c/local-500.hdr}

host=linux
grep -qi microsoft /proc/sys/kernel/osrelease 2>/dev/null && host=windows

main() {
  echo "c2d: U3.12d local path, offset 500, count 500, out $out, host $host, $(date -u +%FT%TZ)"
  local commit services=() ids=() digests=() args=()
  commit=$(git -C "$root" rev-parse HEAD)
  if command -v docker >/dev/null; then
    mapfile -t services < <(docker compose -p toolaah ps --services --filter status=running 2>/dev/null || true)
    mapfile -t ids < <(docker compose -p toolaah ps -q 2>/dev/null || true)
    if ((${#ids[@]})); then
      mapfile -t digests < <(docker inspect --format '{{.Image}}' "${ids[@]}" | sort -u)
    fi
  fi
  for s in "${services[@]}"; do
    args+=(--service "$s")
  done
  for d in "${digests[@]}"; do
    args+=(--digest "$d")
  done
  echo "c2d: commit $commit, running services: ${services[*]:-none}, images: ${digests[*]:-none}"

  python3 -I -B "$here/c2d.py" run --driver "$driver" --out "$out" --c2c "$c2c" --commit "$commit" \
    --host "$host" "${args[@]}"
}

mkdir -p "$out"
main 2>&1 | tee -a "$out/$host.log"
exit "${PIPESTATUS[0]}"
