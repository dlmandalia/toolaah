#!/usr/bin/env bash
# toolaah G7 C2 local-path bench, first 500 messages (U3.12c, M35/M36):
# 04-lld/03-w3.md §3 row U3.12c, §1.3 evidence, §4 max reply, §5 budget.
#
#   bash ops/bench/c2/c/run.sh [flags]     (--help lists them)
#
# Sends --count messages down the local AI path through the driver, one at a
# time, saves the HdrHistogram as <out>/local-500.hdr and writes
# <out>/summary.json. The parsing, histogram and gate are in hdr.py (python3
# standard library, run with -I). README.md has the driver and histogram contracts.
set -euo pipefail

DEFAULT_DRIVER=tests/e2e/latency/ai/run-local.sh # SEAM (U3.12c): local AI path driver, owned by U3.02b

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../../.." && pwd)

usage() {
  cat <<EOF
usage: bash ops/bench/c2/c/run.sh [--driver <path>] [--out <dir>] [--count <n>] [--offset <n>]

  --driver <path>  local path driver (default: $DEFAULT_DRIVER in the repo)
  --out <dir>      evidence dir (default: evidence/g7-c2c in the repo)
  --count <n>      messages to send (default: 500; any other value never passes)
  --offset <n>     first message index (default: 0)
  --help           print this and exit 0

Exit codes: 0 pass, 1 gate fail or not run, 2 usage error.
EOF
}

driver=$root/$DEFAULT_DRIVER
out=$root/evidence/g7-c2c
count=500
offset=0
while (($#)); do
  case $1 in
    --help)
      usage
      exit 0
      ;;
    --driver | --out | --count | --offset)
      if (($# < 2)); then
        usage >&2
        exit 2
      fi
      case $1 in
        --driver) driver=$2 ;;
        --out) out=$2 ;;
        --count) count=$2 ;;
        --offset) offset=$2 ;;
      esac
      shift 2
      ;;
    *)
      usage >&2
      exit 2
      ;;
  esac
done
if [[ ! $count =~ ^[1-9][0-9]*$ || ! $offset =~ ^[0-9]+$ ]]; then
  usage >&2
  exit 2
fi

log=linux.log
grep -qi microsoft /proc/version 2>/dev/null && log=windows.log

# not_run <reason>: write the not-run summary.json and exit 1.
not_run() {
  echo "c2c: NOT RUN: $1"
  if command -v python3 >/dev/null; then
    python3 -I "$here/hdr.py" not-run --out "$out" --count "$count" --offset "$offset" \
      --commit "$commit" --reason "$1" "${digest_args[@]}"
  else
    # No python3: the same summary shape, written by hand.
    local reason=${1//\\/\\\\} images=
    reason=${reason//\"/\\\"}
    ((${#digests[@]})) && images=$(printf '"%s", ' "${digests[@]}") && images=${images%, }
    printf '{\n  "unit": "U3.12c",\n  "commit": "%s",\n  "image_digests": [%s],\n  "pass": false,\n  "numbers": {"status": "not-run", "reason": "%s", "n": 0, "offset": %d, "count": %d}\n}\n' \
      "$commit" "$images" "$reason" "$offset" "$count" >"$out/summary.json"
  fi
  exit 1
}

main() {
  echo "c2c: U3.12c local path, offset $offset, count $count, out $out, $(date -u +%FT%TZ)"
  commit=$(git -C "$root" rev-parse HEAD)
  rm -f "$out/local-500.hdr"

  local ids=() digests=()
  digest_args=()
  if command -v docker >/dev/null; then
    mapfile -t ids < <(docker ps -q --filter label=com.docker.compose.project=toolaah 2>/dev/null || true)
    if ((${#ids[@]})); then
      mapfile -t digests < <(docker inspect --format '{{.Image}}' "${ids[@]}" | sort -u)
    fi
  fi
  for d in "${digests[@]}"; do
    digest_args+=(--digest "$d")
  done
  echo "c2c: commit $commit, ${#ids[@]} toolaah containers, images: ${digests[*]:-none}"

  [[ -f $driver && -x $driver ]] || not_run "driver not found: $driver (U3.02b local path driver)"
  command -v python3 >/dev/null || not_run "python3 not found"
  ((${#ids[@]})) || not_run "stack not up: compose project toolaah has no running containers"

  python3 -I "$here/hdr.py" run --driver "$driver" --out "$out" --count "$count" --offset "$offset" \
    --commit "$commit" "${digest_args[@]}"
}

mkdir -p "$out"
main 2>&1 | tee "$out/$log"
exit "${PIPESTATUS[0]}"
