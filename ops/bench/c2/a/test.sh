#!/usr/bin/env bash
# U3.12a tests for ops/bench/c2/a/run.sh, against the fakes in fakes/ only (no
# stack, harness, docker or network).
# Usage: bash ops/bench/c2/a/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

PATHS=(code file ui_save reallot dashboard)
failed=0
errs=()

# setup: fresh case dir $C with the fakes in $C/bin and a c2a.conf whose five
# drivers print 1,000 fast samples each.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin" "$C/out"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  CONF="$C/c2a.conf"
  OUT="$C/out"
  {
    echo "core_url=http://127.0.0.1:1/v1"
    echo "compose_project=toolaah"
    echo "curl_bin=$C/bin/curl"
    echo "docker_bin=$C/bin/docker"
    for p in "${PATHS[@]}"; do echo "driver.$p=$C/bin/driver --ms 10,20,30"; done
  } >"$CONF"
}

# conf_set <key> <value>: replace or add a key in $CONF.
conf_set() {
  grep -vF -- "$1=" "$CONF" >"$CONF.new" || true
  printf '%s=%s\n' "$1" "$2" >>"$CONF.new"
  mv "$CONF.new" "$CONF"
}

# run_bench <args...>: run.sh with $CONF and $OUT; sets rc; log in $C/log, stderr in $C/err.
run_bench() {
  bash "$script" --config "$CONF" --out "$OUT" "$@" >"$C/log" 2>"$C/err"
  rc=$?
}

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

# js <python expression>: evaluate against $OUT/summary.json; d is the summary,
# n is d["numbers"], p is n["paths"], f is the failures joined by newlines.
js() {
  python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
n = d["numbers"]
p = n["paths"]
f = "\n".join(n["failures"])
sys.exit(0 if eval(sys.argv[2]) else 1)' "$OUT/summary.json" "$1" 2>/dev/null
}
rc_is() { [[ $rc == "$1" ]]; }
rc_not0() { [[ $rc != 0 ]]; }
drivers_ran() { grep -c '^driver ' "$C/calls.log" || true; }
drivers_ran_is() { [[ $(drivers_ran) == "$1" ]]; }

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

# ---- U3_12a_evidence_summary_json_complete -----------------------------------
setup
# A relative driver path resolves from the repo root.
top=$(git -C "$here" rev-parse --show-toplevel)
rel=$(python3 -I -c 'import os, sys; print(os.path.relpath(sys.argv[1], sys.argv[2]))' "$C/bin/driver" "$top")
conf_set driver.code "$rel --ms 10,20,30"
run_bench
check "exit 0" rc_is 0
check "exactly the five top-level keys" js 'sorted(d) == sorted(["unit", "commit", "image_digests", "pass", "numbers"])'
check "unit U3.12a" js 'd["unit"] == "U3.12a"'
check "pass true" js 'd["pass"] is True'
check "commit is HEAD" js "d['commit'] == '$(git -C "$here" rev-parse HEAD)'"
check "image digests of the compose images" js 'd["image_digests"] == ["toolaah-core:dev@sha256:" + "a" * 64, "toolaah-postgres:dev@sha256:" + "a" * 64]'
check "five paths, n >= 1000, numeric percentiles" js 'sorted(p) == sorted(["code", "file", "ui_save", "reallot", "dashboard"]) and all(v["n"] >= 1000 and all(isinstance(v[k], (int, float)) for k in ("p50_ms", "p95_ms", "p99_ms")) for v in p.values())'
check "nearest-rank p50/p95/p99 of 10,20,30" js 'all((v["p50_ms"], v["p95_ms"], v["p99_ms"]) == (20, 30, 30) for v in p.values())'
check "p99 labelled non-indicative" js 'all(v["p99_label"] == "non-indicative" for v in p.values())'
check "p95 targets" js '{k: v["p95_target_ms"] for k, v in p.items()} == {"code": 6000, "file": 15000, "ui_save": 300, "reallot": 1500, "dashboard": 1000}'
check "wall_s, runner_max_rss_mb numeric" js 'isinstance(n["wall_s"], (int, float)) and 0 < n["runner_max_rss_mb"] <= 512'
check "no failures, empty asserts" js 'n["failures"] == [] and n["asserts"] == {}'
check "each driver ran once with --n 1000" drivers_ran_is 5
check "drivers get --n 1000" grep -q -- '--n 1000$' "$C/calls.log"
check "no temp file left in --out" bash -c '[[ $(ls -A "$1") == summary.json ]]' _ "$OUT"
finish U3_12a_evidence_summary_json_complete

# ---- AT-NFR-1-a: code and file measured and gated on p95 ---------------------
# 94 of every 100 samples fast, 6 slow: p50 is fast, p95 is the slow value.
slow() { echo "100$(printf ',100%.0s' {1..93})$(printf ",$1%.0s" {1..6})"; }
setup
conf_set driver.code "$C/bin/driver --ms $(slow 7000)"
run_bench
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False'
check "code p50 100, p95 7000" js 'p["code"]["p50_ms"] == 100 and p["code"]["p95_ms"] == 7000'
check "failure names code" js '"p95 over target: code" in f'
check "only code fails" js 'len(n["failures"]) == 1'
setup
conf_set driver.file "$C/bin/driver --ms $(slow 16000)"
run_bench
check "file breach: exit non-zero" rc_not0
check "file breach: failure names file" js 'd["pass"] is False and "p95 over target: file" in f and len(n["failures"]) == 1'
setup
conf_set driver.code "$C/bin/driver --ms $(slow 6000)"
conf_set driver.file "$C/bin/driver --ms $(slow 15000)"
run_bench
check "p95 exactly on the target passes" js 'd["pass"] is True and p["code"]["p95_ms"] == 6000 and p["file"]["p95_ms"] == 15000'
finish AT-NFR-1-a

# ---- AT-NFR-2-a: ui_save, reallot, dashboard measured and gated on p95 -------
setup
conf_set driver.ui_save "$C/bin/driver --ms $(slow 301)"
run_bench
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False'
check "ui_save p95 301" js 'p["ui_save"]["p95_ms"] == 301'
check "failure names ui_save" js '"p95 over target: ui_save" in f and len(n["failures"]) == 1'
for case in reallot:1500.5 dashboard:1001; do
  setup
  conf_set "driver.${case%%:*}" "$C/bin/driver --ms $(slow "${case#*:}")"
  run_bench
  check "${case%%:*} breach: exit non-zero" rc_not0
  check "${case%%:*} breach: failure names it" js "d['pass'] is False and 'p95 over target: ${case%%:*}' in f and len(n['failures']) == 1"
done
finish AT-NFR-2-a

# ---- U3_12a_stack_not_up: readyz not 200, no driver runs ---------------------
setup
echo 503 >"$C/readyz.code"
run_bench
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False and d["unit"] == "U3.12a"'
check "failure: stack not up" js '"stack not up" in f'
check "no driver ran" drivers_ran_is 0
check "image_digests empty" js 'd["image_digests"] == []'
check "paths null" js 'all(v["n"] is None and v["p95_ms"] is None for v in p.values())'
check "curl asked for <core_url>/readyz" grep -q 'http://127.0.0.1:1/v1/readyz' "$C/calls.log"
finish U3_12a_stack_not_up

# ---- U3_12a_driver_missing: shipped c2a.conf, fake readyz --------------------
setup
cp "$here/c2a.conf" "$CONF"
conf_set curl_bin "$C/bin/curl"
conf_set docker_bin "$C/bin/docker"
run_bench
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False'
check "code and file missing, owner U3.02a" js 'all(f"driver missing: {k} (owner U3.02a)" in f for k in ("code", "file"))'
check "ui_save, reallot, dashboard missing, owner U3.02c" js 'all(f"driver missing: {k} (owner U3.02c)" in f for k in ("ui_save", "reallot", "dashboard"))'
check "no driver ran" drivers_ran_is 0
setup
conf_set driver.reallot "$C/bin/no-such-driver --x"
run_bench
check "unresolvable executable: failure names reallot" js 'd["pass"] is False and "driver missing: reallot (owner U3.02c)" in f and len(n["failures"]) == 1'
check "unresolvable executable: no driver ran" drivers_ran_is 0
finish U3_12a_driver_missing

# ---- U3_12a_999_samples ------------------------------------------------------
setup
conf_set driver.dashboard "$C/bin/driver --count 999"
run_bench
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False'
check "dashboard n 999" js 'p["dashboard"]["n"] == 999 and p["dashboard"]["p99_label"] == "indicative"'
check "failure names dashboard n" js '"n below 1000: dashboard" in f and len(n["failures"]) == 1'
finish U3_12a_999_samples

# ---- U3_12a_n_below_1000_never_passes ----------------------------------------
setup
for p in "${PATHS[@]}"; do conf_set "driver.$p" "$C/bin/driver --count 1000"; done
run_bench --n 10
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False'
check "failure names --n" js '"--n 10 below 1000" in f'
check "drivers get --n 10" grep -q -- '--n 10$' "$C/calls.log"
finish U3_12a_n_below_1000_never_passes

# ---- U3_12a_assert_fail ------------------------------------------------------
setup
conf_set driver.code "$C/bin/driver --assert lease_until=PASS --assert stale_attempt_2008=FAIL"
run_bench
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False'
check "asserts recorded" js 'n["asserts"] == {"lease_until": "PASS", "stale_attempt_2008": "FAIL"}'
check "failure names the assert" js '"assert failed: stale_attempt_2008 (code)" in f and len(n["failures"]) == 1'
check "ASSERT lines are not samples" js 'p["code"]["n"] == 1000'
finish U3_12a_assert_fail

# ---- U3_12a_driver_exit_nonzero ----------------------------------------------
setup
conf_set driver.file "$C/bin/driver --exit 3"
run_bench
check "exit non-zero" rc_not0
check "pass false" js 'd["pass"] is False'
check "failure names file and rc" js '"driver failed: file exit 3" in f'
check "later paths still measured" js 'p["dashboard"]["n"] == 1000'
setup
conf_set driver.ui_save "$C/bin/driver --junk"
run_bench
check "junk line: pass false" js 'd["pass"] is False and "driver output: ui_save" in f'
finish U3_12a_driver_exit_nonzero

# ---- U3_12a_wall_cap: the watchdog kills the driver --------------------------
setup
conf_set wall_cap_s 1
conf_set driver.file "$C/bin/driver --sleep 30"
start=$SECONDS
run_bench
check "exit non-zero" rc_not0
check "killed well before the driver's 30 s" [ $((SECONDS - start)) -lt 15 ]
check "failure: cap exceeded: wall" js 'd["pass"] is False and "cap exceeded: wall" in f'
check "later paths not run" js 'p["dashboard"]["n"] is None and p["code"]["n"] == 1000'
setup
conf_set wall_cap_s 7201
run_bench
check "wall_cap_s above 2 h is a config error" js 'd["pass"] is False and "wall_cap_s" in f'
check "config error: no driver ran" drivers_ran_is 0
finish U3_12a_wall_cap

# ---- U3_12a_help -------------------------------------------------------------
C=''
help=$(bash "$script" --help 2>&1)
rc=$?
check "exit 0" rc_is 0
for flag in --config --out --n; do
  check "usage names $flag" grep -q -- "$flag <" <<<"$help"
done
finish U3_12a_help

# ---- U3_12a_config_never_executed --------------------------------------------
setup
printf '%s\n' "x=\$(touch $C/pwned-x)" >>"$CONF"
conf_set driver.code "\$(touch $C/pwned-driver)"
conf_set core_url "http://127.0.0.1:1/\$(touch $C/pwned-url)"
run_bench
check "pass false" js 'd["pass"] is False'
check "unknown key reported as text" js '"unknown key x" in f'
check "nothing was executed" bash -c '! compgen -G "$1/pwned-*" >/dev/null' _ "$C"
setup
conf_set driver.code "\$(touch $C/pwned-driver)"
run_bench
check "driver word with \$( is a missing driver" js '"driver missing: code (owner U3.02a)" in f'
check "nothing was executed (driver)" bash -c '! compgen -G "$1/pwned-*" >/dev/null' _ "$C"
check "run.sh has no source/. line" bash -c '! grep -nE "^[[:space:]]*(source|\.)[[:space:]]" "$1"' _ "$script"
finish U3_12a_config_never_executed

exit "$failed"
