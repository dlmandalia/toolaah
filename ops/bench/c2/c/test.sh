#!/usr/bin/env bash
# U3.12c tests for ops/bench/c2/c/run.sh and hdr.py, against the fakes in
# fakes/ only (no stack, no local model, no driver). Never touches evidence/.
# Usage: bash ops/bench/c2/c/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
errs=()
IMG_A=sha256:$(printf '%064d' 0 | tr 0 a)
IMG_B=sha256:$(printf '%064d' 0 | tr 0 b)

# setup: fresh case dir $C with the fakes in $C/bin, an empty calls log, a
# running toolaah stack of three containers on two images and evidence dir $OUT.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin" "$C/out"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  printf '%s\n' "c1 $IMG_B" "c2 $IMG_A" "c3 $IMG_B" >"$C/containers"
  OUT="$C/out"
}

# gen <n> [<i>=<path>:<ms> ...]: write the driver fixture $C/lines.tsv, n
# lines "m<offset+i>\tlocal\t<ms>" with ms = 6000 + (i * 7919) % 5000, then
# apply the overrides to line i (0-based).
gen() {
  python3 -I - "$C/lines.tsv" "$@" <<'PY'
import sys
out, n, overrides = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
rows = [["m%d" % i, "local", str(6000 + (i * 7919) % 5000)] for i in range(n)]
for o in overrides:
    i, v = o.split("=", 1)
    rows[int(i)][1:] = v.split(":", 1)
open(out, "w").write("".join("\t".join(r) + "\n" for r in rows))
PY
}

# rank <pct>: nearest-rank value of the fixture's ms column.
rank() {
  python3 -I -c '
import math, sys
v = sorted(int(l.split("\t")[2]) for l in open(sys.argv[1]))
print(v[max(1, math.ceil(float(sys.argv[2]) * len(v) / 100)) - 1])' "$C/lines.tsv" "$1"
}

# run_bench <args...>: run.sh from the case dir (not the repo) with the fakes
# first on PATH, the fake driver and --out $OUT; sets rc; stdout in $C/log,
# stderr in $C/err.
run_bench() {
  (cd "$C" && PATH="$C/bin:$PATH" bash "$script" --driver "$C/bin/run-local.sh" --out "$OUT" "$@" >"$C/log" 2>"$C/err")
  rc=$?
}

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

# sj <python expression>: evaluate against summary.json as d, d["numbers"] as n.
sj() {
  python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
n = d["numbers"]
sys.exit(0 if eval(sys.argv[2]) else 1)' "$OUT/summary.json" "$1" 2>/dev/null
}
# py <code> [args...]: run python with hdr.py importable; exit status is the result.
py() {
  local code=$1
  shift
  python3 -I -c "import sys; sys.path.insert(0, '$here'); import hdr
$code" "$@"
}
rc_is() { [[ $rc == "$1" ]]; }
in_log() { grep -qF -- "$1" "$C/log"; }
in_err() { grep -qF -- "$1" "$C/err"; }
no_driver_call() { ! grep -q '^driver' "$C/calls.log"; }
five_keys() { sj "sorted(d) == ['commit', 'image_digests', 'numbers', 'pass', 'unit']"; }
host_log() { [[ -s $OUT/linux.log || -s $OUT/windows.log ]]; }

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    if [[ -n ${C:-} && -s $C/err ]]; then sed 's/^/  stderr: /' "$C/err" | head -n 5; fi
    failed=1
  fi
  errs=()
}

# ---- AT-NFR-1-a ---------------------------------------------------------------
setup
gen 500
run_bench
BASE_C=$C BASE_OUT=$OUT BASE_RC=$rc
check "clean 500-sample run exits 0" rc_is 0
check "n = 500" sj "n['n'] == 500"
check "p50_ms = nearest rank $(rank 50)" sj "n['p50_ms'] == $(rank 50)"
check "p95_ms = nearest rank $(rank 95)" sj "n['p95_ms'] == $(rank 95)"
check "max_ms = $(rank 100)" sj "n['max_ms'] == $(rank 100)"
check "no p99 number" sj "'p99_ms' not in n"
check "max reply asserted" sj "n['claim_checks']['max_reply_60s'] == 'asserted'"
setup
gen 500 "123=local:60000"
run_bench
check "a 60,000 ms sample exits 1" rc_is 1
check "pass false" sj "d['pass'] is False"
check "reason names max reply" sj "'max reply' in n['reason']"
finish AT-NFR-1-a

# ---- AT-FR-120-a --------------------------------------------------------------
C=$BASE_C
check "driver called once as --path local --offset 0 --count 500" \
  [ "$(grep '^driver' "$C/calls.log")" = "driver --path local --offset 0 --count 500" ]
setup
gen 500 "7=cloud:7000"
run_bench
check "a cloud line exits 1" rc_is 1
check "wrong_path = 1" sj "n['wrong_path'] == 1"
check "the cloud sample is not in n" sj "n['n'] == 499"
check "pass false" sj "d['pass'] is False"
finish AT-FR-120-a

# ---- U3_12c_evidence_summary_json_complete ------------------------------------
C=$BASE_C OUT=$BASE_OUT rc=$BASE_RC
check "exactly the five keys" five_keys
check "unit U3.12c" sj "d['unit'] == 'U3.12c'"
check "commit is a sha" sj "len(d['commit']) == 40 and int(d['commit'], 16) >= 0"
check "image_digests sorted unique" sj "d['image_digests'] == ['$IMG_A', '$IMG_B']"
check "pass true" sj "d['pass'] is True"
check "n 500 with p50 and p95" sj "n['n'] == 500 and isinstance(n['p50_ms'], int) and isinstance(n['p95_ms'], int)"
check "status ran, no reason" sj "n['status'] == 'ran' and 'reason' not in n"
check "counters zero" sj "n['wrong_path'] == 0 and n['bad_lines'] == 0 and n['clamped'] == 0"
check "wall_s and peak_rss_mb recorded" sj "0 <= n['wall_s'] <= 7200 and 0 < n['peak_rss_mb'] <= 512"
check "offset 0, count 500" sj "n['offset'] == 0 and n['count'] == 500"
check "hdr parameters" sj "n['histogram'] == 'local-500.hdr' and n['hdr'] == {'lowest': 1, 'highest': 120000, 'digits': 3, 'unit': 'ms'}"
check "histogram decodes to count 500 with the stated parameters" py '
h = hdr.decode(open(sys.argv[1]).read())
sys.exit(0 if (h.total(), h.lowest, h.highest, h.digits) == (500, 1, 120000, 3) else 1)' "$OUT/local-500.hdr"
check "log written for this host" host_log
finish U3_12c_evidence_summary_json_complete

# ---- U3_12c_hdr_roundtrip -----------------------------------------------------
check "encode -> decode round-trips counts and parameters" py '
h = hdr.Histogram()
for v in [0, 1, 1, 2047, 2048, 2049, 6000, 6001, 9999, 59999, 120000] + [7000] * 40:
    h.record(v)
d = hdr.decode(hdr.encode(h))
sys.exit(0 if (d.counts, d.lowest, d.highest, d.digits, d.total()) == (h.counts, 1, 120000, 3, 51) else 1)'
check "V2 compressed cookie" py '
import base64, struct
c = struct.unpack(">i", base64.b64decode(hdr.encode(hdr.Histogram()))[:4])[0]
sys.exit(0 if c & ~0xF0 == 0x1C849304 else 1)'
finish U3_12c_hdr_roundtrip

# ---- U3_12c_hdr_percentiles ---------------------------------------------------
check "decoded percentiles match raw nearest rank within 3 digits" py '
import math
raw = sorted(3000 + (i * 7919) % 57000 for i in range(500))
h = hdr.Histogram()
for v in raw:
    h.record(v)
d = hdr.decode(hdr.encode(h))
for p in (1, 25, 50, 90, 95, 99, 100):
    r = raw[max(1, math.ceil(p * len(raw) / 100)) - 1]
    if abs(hdr.value_at_percentile(d, p) - r) > max(1, r / 1000):
        sys.exit(1)'
finish U3_12c_hdr_percentiles

# ---- U3_12c_hdr_merge ---------------------------------------------------------
check "merge of two 500-count histograms is 1000" py '
a, b = hdr.Histogram(), hdr.Histogram()
for i in range(500):
    a.record(6000 + i)
    b.record(9000 + i)
m = hdr.merge(hdr.decode(hdr.encode(a)), hdr.decode(hdr.encode(b)))
sys.exit(0 if m.total() == 1000 and hdr.value_at_percentile(m, 50) == 6499 and hdr.value_at_percentile(m, 100) == m.highest_equivalent(9499) else 1)'
check "merge refuses mismatched digits" py '
try:
    hdr.merge(hdr.Histogram(), hdr.Histogram(digits=2))
except ValueError as e:
    sys.exit(0 if "mismatch" in str(e) else 1)
sys.exit(1)'
check "merge refuses mismatched range" py '
try:
    hdr.merge(hdr.Histogram(), hdr.Histogram(highest=60000))
except ValueError as e:
    sys.exit(0 if "mismatch" in str(e) else 1)
sys.exit(1)'
finish U3_12c_hdr_merge

# ---- U3_12c_missing_driver ----------------------------------------------------
setup
gen 500
(cd "$C" && PATH="$C/bin:$PATH" bash "$script" --driver "$C/nope.sh" --out "$OUT" >"$C/log" 2>"$C/err")
rc=$?
check "exit 1" rc_is 1
check "names the driver" in_log "driver not found: $C/nope.sh (U3.02b local path driver)"
check "five keys" five_keys
check "pass false, status not-run" sj "d['pass'] is False and n['status'] == 'not-run' and 'driver not found' in n['reason']"
check "driver not started" no_driver_call
finish U3_12c_missing_driver

# ---- U3_12c_stack_not_up ------------------------------------------------------
setup
gen 500
: >"$C/containers"
run_bench
check "exit 1" rc_is 1
check "stack not up" in_log "stack not up: compose project toolaah has no running containers"
check "pass false, status not-run, no digests" sj "d['pass'] is False and n['status'] == 'not-run' and d['image_digests'] == []"
check "driver not started" no_driver_call
finish U3_12c_stack_not_up

# ---- U3_12c_short_run ---------------------------------------------------------
setup
gen 499
run_bench
check "499 lines exits 1" rc_is 1
check "pass false, reason names n" sj "d['pass'] is False and n['n'] == 499 and 'n 499 != 500' in n['reason']"
finish U3_12c_short_run

# ---- U3_12c_count_not_500 -----------------------------------------------------
setup
gen 10
run_bench --count 10
check "--count 10 exits 1" rc_is 1
check "driver asked for 10" [ "$(grep '^driver' "$C/calls.log")" = "driver --path local --offset 0 --count 10" ]
check "pass false, reason names count" sj "d['pass'] is False and n['n'] == 10 and 'count 10 != 500' in n['reason']"
finish U3_12c_count_not_500

# ---- U3_12c_bad_line_and_driver_exit ------------------------------------------
setup
gen 500
printf 'garbage\n' >>"$C/lines.tsv"
echo 3 >"$C/exit"
run_bench
check "exit 1" rc_is 1
check "bad_lines 1, n 500" sj "n['bad_lines'] == 1 and n['n'] == 500"
check "reason names bad lines and driver exit" sj "'bad_lines 1' in n['reason'] and 'driver exit 3' in n['reason']"
finish U3_12c_bad_line_and_driver_exit

# ---- U3_12c_usage -------------------------------------------------------------
setup
run_bench --help
check "--help exits 0" rc_is 0
for f in --driver --out --count --offset; do
  check "--help names $f" in_log "$f"
done
run_bench --bogus
check "unknown flag exits 2" rc_is 2
check "usage on stderr" in_err "usage:"
check "nothing written" [ ! -e "$OUT/summary.json" ]
finish U3_12c_usage

exit "$failed"
