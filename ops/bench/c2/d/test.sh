#!/usr/bin/env bash
# U3.12d tests for ops/bench/c2/d/run.sh and c2d.py, against the fakes in
# fakes/ and the U3.12c fixtures in fixtures/ only (no stack, no local model,
# no driver). Never touches evidence/ or ops/bench/c2/c/.
# Usage: bash ops/bench/c2/d/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
#
# fixtures/c2c-local-500.hdr is ops/bench/c2/c/hdr.py's encoding of the 500
# values 1000..1499 ms (one each). The other c2c-*.hdr files are the same
# values with one parameter changed (lowest 2, highest 60000, digits 2), 499
# values (1000..1498), or not a histogram at all.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
script="$here/run.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
errs=()
IMG_A=sha256:$(printf '%064d' 0 | tr 0 a)
IMG_B=sha256:$(printf '%064d' 0 | tr 0 b)
C2C_FIXTURE=$here/fixtures/c2c-local-500.hdr

# setup: fresh case dir $C with the fakes in $C/bin, an empty calls log, a
# running toolaah stack (core, ai-adapter, qwen on two images), the U3.12c
# fixture and evidence dir $OUT.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin" "$C/out"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  printf '%s\n' core ai-adapter qwen >"$C/services"
  printf '%s\n' "c1 $IMG_B" "c2 $IMG_A" "c3 $IMG_B" >"$C/containers"
  OUT="$C/out"
  C2C=$C2C_FIXTURE
}

# gen <n> [<i>=<path>:<ms> ...]: write the driver fixture $C/lines.tsv, n
# lines "m<500+i>\tlocal\t<ms>" with ms = 1500 + (i * 7919) % 500 (for n = 500
# each of 1500..1999 once, shuffled), then apply the overrides to line i.
gen() {
  python3 -I -B - "$C/lines.tsv" "$@" <<'PY'
import sys
out, n, overrides = sys.argv[1], int(sys.argv[2]), sys.argv[3:]
rows = [["m%d" % (500 + i), "local", str(1500 + (i * 7919) % 500)] for i in range(n)]
for o in overrides:
    i, v = o.split("=", 1)
    rows[int(i)][1:] = v.split(":", 1)
open(out, "w").write("".join("\t".join(r) + "\n" for r in rows))
PY
}

# run_bench [args...]: run.sh from the case dir (not the repo) with the fakes
# first on PATH and the three test overrides; sets rc; stdout in $C/log,
# stderr in $C/err.
run_bench() {
  (cd "$C" && PATH="$C/bin:$PATH" C2D_DRIVER="${DRIVER:-$C/bin/run-local.sh}" C2D_EVIDENCE_DIR="$OUT" \
    C2C_HISTOGRAM="$C2C" bash "$script" "$@" >"$C/log" 2>"$C/err")
  rc=$?
}

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

# sj <python expression> [file]: evaluate against summary.json as d,
# d["numbers"] as n.
sj() {
  python3 -I -B -c '
import json, sys
d = json.load(open(sys.argv[1]))
n = d["numbers"]
sys.exit(0 if eval(sys.argv[2]) else 1)' "${2:-$OUT/summary.json}" "$1" 2>/dev/null
}
# py <code> [args...]: run python with hdr.py and c2d.py importable; exit
# status is the result.
py() {
  local code=$1
  shift
  python3 -I -B -c "import sys; sys.dont_write_bytecode = True; sys.path[:0] = ['$root/ops/bench/c2/c', '$here']; import hdr, c2d
$code" "$@"
}
rc_is() { [[ $rc == "$1" ]]; }
in_log() { grep -qF -- "$1" "$C/log"; }
no_driver_call() { ! grep -q '^driver' "$C/calls.log"; }
five_keys() { sj "sorted(d) == ['commit', 'image_digests', 'numbers', 'pass', 'unit']" "$@"; }
not_run() { sj "d['pass'] is False and n['status'] == 'not-run' and $1"; }
failed_run() { sj "d['pass'] is False and n['status'] == 'run' and $1"; }
host_log() { [[ -s $OUT/linux.log || -s $OUT/windows.log ]]; }
NUMBER_KEYS="['host', 'd_n', 'd_p50_ms', 'd_p95_ms', 'merged_n', 'merged_p50_ms', 'merged_p95_ms', 'merged_p99_ms',
  'merged_p99_label', 'samples_over_12s', 'clamped_samples', 'wall_time_s', 'peak_rss_mb', 'claim_lease_asserts',
  'histograms', 'status']"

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

# ---- U3_12d_evidence_summary_json_complete -------------------------------------
setup
gen 500
run_bench
BASE_C=$C BASE_OUT=$OUT
check "clean run exits 0" rc_is 0
check "exactly the five keys" five_keys
check "unit U3.12d" sj "d['unit'] == 'U3.12d'"
check "commit is a sha" sj "len(d['commit']) == 40 and int(d['commit'], 16) >= 0"
check "image_digests sorted unique" sj "d['image_digests'] == ['$IMG_A', '$IMG_B']"
check "pass true" sj "d['pass'] is True"
check "every numbers key" sj "all(k in n for k in $NUMBER_KEYS)"
check "status run, no reason" sj "n['status'] == 'run' and 'reason' not in n"
check "d_n 500, merged_n 1000" sj "n['d_n'] == 500 and n['merged_n'] == 1000"
check "host linux or windows" sj "n['host'] in ('linux', 'windows')"
check "wall_time_s and peak_rss_mb recorded" sj "0 <= n['wall_time_s'] <= 7200 and 0 < n['peak_rss_mb'] <= 512"
check "counters zero" sj "n['samples_over_12s'] == 0 and n['clamped_samples'] == 0"
check "claim_lease_asserts is a map with max reply pass" sj "n['claim_lease_asserts']['max_reply_60s'] == 'pass'"
check "histograms names d, c2c and merged" sj "sorted(n['histograms']) == ['c2c', 'd', 'merged']"
check "every histogram path exists and decodes" py '
import json, os
n = json.load(open(sys.argv[1]))["numbers"]
want = {"d": 500, "c2c": 500, "merged": 1000}
for k, p in n["histograms"].items():
    p = p if os.path.isabs(p) else os.path.join(sys.argv[2], p)
    h = hdr.decode(open(p).read())
    if (h.total(), h.params()) != (want[k], (1, 120000, 3)):
        sys.exit(1)' "$OUT/summary.json" "$root"
check "own files are local-500.hdr and local-merged.hdr" [ -s "$OUT/local-500.hdr" -a -s "$OUT/local-merged.hdr" ]
check "no toolaah-hist-v1 JSON" [ -z "$(find "$OUT" -name '*.json' ! -name summary.json)" ]
check "log written for this host" host_log
CS=$root/evidence/g7-c2d/summary.json
check "committed summary.json exists" [ -f "$CS" ]
check "committed summary.json five keys, unit U3.12d" sj "sorted(d) == ['commit', 'image_digests', 'numbers', 'pass', 'unit'] and d['unit'] == 'U3.12d'" "$CS"
check "committed summary.json pass with full numbers, or not-run with a reason" sj "(
(d['pass'] is True and all(k in n for k in $NUMBER_KEYS) and n['merged_n'] == 1000)
or (d['pass'] is False and n['status'] == 'not-run' and bool(n.get('reason'))))" "$CS"
finish U3_12d_evidence_summary_json_complete

# ---- AT-NFR-1-a -----------------------------------------------------------------
# Merged values are 1000..1999 ms once each (all below 2048, so exact at 3
# digits): nearest rank p50 = rank 500 = 1499, p95 = rank 950 = 1949, p99 =
# rank 990 = 1989. d-only is 1500..1999: p50 = rank 250 = 1749, p95 = rank 475
# = 1974.
C=$BASE_C OUT=$BASE_OUT
check "fixture is 1000..1499 once each" py '
h = hdr.decode(open(sys.argv[1]).read())
want = hdr.Histogram()
for v in range(1000, 1500):
    want.record(v)
sys.exit(0 if h.counts == want.counts and h.params() == (1, 120000, 3) else 1)' "$C2C_FIXTURE"
check "merged p50 1499" sj "n['merged_p50_ms'] == 1499"
check "merged p95 1949" sj "n['merged_p95_ms'] == 1949"
check "merged p99 1989" sj "n['merged_p99_ms'] == 1989"
check "merged p99 labelled non-indicative" sj "n['merged_p99_label'] == 'non-indicative'"
check "d-only p50 1749, p95 1974" sj "n['d_p50_ms'] == 1749 and n['d_p95_ms'] == 1974"
check "no d-only p99" sj "'d_p99_ms' not in n"
setup
gen 500 "1=local:12001" "2=local:12000" "3=local:130000"
run_bench
check "samples over 12 s counted (12001 and 130000, not 12000)" sj "n['samples_over_12s'] == 2"
check "sample above 120000 clamped and counted" sj "n['clamped_samples'] == 1"
check "a 130000 ms sample fails max reply" failed_run "n['claim_lease_asserts']['max_reply_60s'] == 'fail' and 'max reply' in n['reason']"
check "exit 1" rc_is 1
finish AT-NFR-1-a

# ---- AT-FR-120-a ----------------------------------------------------------------
C=$BASE_C
check "driver called once as --path local --offset 500 --count 500, no --permits" \
  [ "$(grep '^driver' "$C/calls.log")" = "driver --path local --offset 500 --count 500" ]
setup
gen 500 "7=cloud:1700"
run_bench
check "a cloud line exits 1" rc_is 1
check "the cloud sample is not in d_n" sj "n['d_n'] == 499"
check "reason names wrong path" failed_run "'wrong_path 1' in n['reason']"
finish AT-FR-120-a

# ---- U3_12d_merge_counts ----------------------------------------------------------
check "two known histograms merge to the expected counts and total" py '
a, b = hdr.Histogram(), hdr.Histogram()
for v in (1000, 1000, 1500, 9000):
    a.record(v)
for v in (1000, 2000, 9000, 9000, 9000):
    b.record(v)
m = c2d.merge(hdr.decode(hdr.encode(a)), hdr.decode(hdr.encode(b)))
got = {m.value_at(i): c for i, c in enumerate(m.counts) if c}
sys.exit(0 if got == {1000: 3, 1500: 1, 2000: 1, 9000: 4} and m.total() == 9 else 1)'
C=$BASE_C OUT=$BASE_OUT
check "merged file is the c2c fixture plus the d-only file" py '
c, d, m = (hdr.decode(open(p).read()) for p in sys.argv[1:4])
sys.exit(0 if m.counts == [x + y for x, y in zip(c.counts, d.counts)] and m.total() == 1000 else 1)' \
  "$C2C_FIXTURE" "$OUT/local-500.hdr" "$OUT/local-merged.hdr"
finish U3_12d_merge_counts

# ---- U3_12d_c2c_missing -----------------------------------------------------------
setup
gen 500
C2C=$C/nope/local-500.hdr
run_bench
check "exit 1" rc_is 1
check "names evidence/g7-c2c/local-500.hdr" in_log "evidence/g7-c2c/local-500.hdr"
check "five keys" five_keys
check "pass false, not-run, reason names the file" not_run "'evidence/g7-c2c/local-500.hdr' in n['reason']"
check "driver not started" no_driver_call
finish U3_12d_c2c_missing

# ---- U3_12d_c2c_incompatible ------------------------------------------------------
for f in lowest-2:lowest highest-60000:highest digits-2:digits count-499:count; do
  setup
  gen 500
  C2C=$here/fixtures/c2c-${f%%:*}.hdr
  run_bench
  field=${f#*:}
  check "$field: exit 1" rc_is 1
  check "$field: line names the field" in_log "U3.12c histogram incompatible: $field"
  check "$field: pass false, not-run" not_run "'$field' in n['reason']"
  check "$field: driver not started" no_driver_call
done
finish U3_12d_c2c_incompatible

# ---- U3_12d_c2c_unparseable -------------------------------------------------------
setup
gen 500
C2C=$here/fixtures/c2c-garbage.hdr
run_bench
check "exit 1" rc_is 1
check "says it does not decode" in_log "U3.12c histogram does not decode"
check "pass false, not-run" not_run "'does not decode' in n['reason']"
check "driver not started" no_driver_call
finish U3_12d_c2c_unparseable

# ---- U3_12d_short_run -------------------------------------------------------------
setup
gen 499
run_bench
check "499 samples exits 1" rc_is 1
check "pass false, reason names d_n" failed_run "n['d_n'] == 499 and 'd_n 499 != 500' in n['reason']"
check "merged_n 999 fails too" failed_run "n['merged_n'] == 999 and 'merged_n 999 != 1000' in n['reason']"
finish U3_12d_short_run

# ---- U3_12d_missing_driver --------------------------------------------------------
setup
gen 500
DRIVER=$C/nope.sh run_bench
check "exit 1" rc_is 1
check "names U3.02b and the path" in_log "driver not found: $C/nope.sh (U3.02b local path driver"
check "five keys" five_keys
check "pass false, not-run" not_run "'U3.02b' in n['reason']"
check "no histograms written" [ ! -e "$OUT/local-500.hdr" -a ! -e "$OUT/local-merged.hdr" ]
finish U3_12d_missing_driver

# ---- U3_12d_qwen_not_running ------------------------------------------------------
setup
gen 500
printf '%s\n' core ai-adapter >"$C/services"
run_bench
check "exit 1" rc_is 1
check "names qwen" in_log "stack not up: compose project toolaah services not running: qwen"
check "pass false, not-run" not_run "'qwen' in n['reason']"
check "driver not started" no_driver_call
finish U3_12d_qwen_not_running

# ---- U3_12d_bad_line_and_driver_exit ----------------------------------------------
setup
gen 500
printf 'assert lease_until fail\n' >>"$C/lines.tsv"
echo 3 >"$C/exit"
run_bench
check "exit 1" rc_is 1
check "bad_lines 1, d_n 500" failed_run "n['bad_lines'] == 1 and n['d_n'] == 500"
check "reason names bad lines and driver exit" failed_run "'bad_lines 1' in n['reason'] and 'driver exit 3' in n['reason']"
finish U3_12d_bad_line_and_driver_exit

# ---- U3_12d_cap_exceeded ----------------------------------------------------------
check "wall time over 2 h fails" py '
f = c2d.gate(d_n=500, merged_n=1000, d_saved=500, merged_saved=1000, wrong=0, bad=0, driver_exit=0, slow=0, wall_s=7200.1, rss_mb=100)
sys.exit(0 if f == ["wall_time_s 7200.1 > 7200"] else 1)'
check "peak RSS over 512 MB fails" py '
f = c2d.gate(d_n=500, merged_n=1000, d_saved=500, merged_saved=1000, wrong=0, bad=0, driver_exit=0, slow=0, wall_s=10, rss_mb=512.5)
sys.exit(0 if f == ["peak_rss_mb 512.5 > 512"] else 1)'
check "at the caps passes" py '
sys.exit(0 if c2d.gate(d_n=500, merged_n=1000, d_saved=500, merged_saved=1000, wrong=0, bad=0, driver_exit=0, slow=0, wall_s=7200, rss_mb=512) == [] else 1)'
check "unsaved histograms fail" py '
f = c2d.gate(d_n=500, merged_n=1000, d_saved=None, merged_saved=None, wrong=0, bad=0, driver_exit=0, slow=0, wall_s=1, rss_mb=1)
sys.exit(0 if f == ["d-only histogram reload None != 500", "merged histogram reload None != 1000"] else 1)'
finish U3_12d_cap_exceeded

# ---- U3_12d_c2c_read_only ---------------------------------------------------------
setup
gen 500
cp "$C2C_FIXTURE" "$C/c2c.hdr"
before=$(sha256sum <"$C/c2c.hdr")
c_before=$(find "$root/ops/bench/c2/c" -exec stat -c '%n %s %Y' {} + | sort)
C2C=$C/c2c.hdr
run_bench
check "run exits 0" rc_is 0
check "U3.12c file byte-identical after the run" [ "$(sha256sum <"$C/c2c.hdr")" = "$before" ]
check "nothing else written next to it" [ "$(ls "$C" | tr '\n' ' ')" = "bin c2c.hdr calls.log containers err lines.tsv log out services " ]
check "ops/bench/c2/c unchanged by the run (no bytecode)" [ "$(find "$root/ops/bench/c2/c" -exec stat -c '%n %s %Y' {} + | sort)" = "$c_before" ]
check "no bytecode written into ops/bench/c2/d" [ -z "$(find "$here" -name '*.pyc')" ]
finish U3_12d_c2c_read_only

# ---- U3_12d_usage -----------------------------------------------------------------
setup
run_bench --offset 0
check "any argument exits 2" rc_is 2
check "usage on stderr" grep -qF "usage:" "$C/err"
check "nothing written" [ ! -e "$OUT/summary.json" ]
finish U3_12d_usage

exit "$failed"
