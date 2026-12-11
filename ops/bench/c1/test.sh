#!/usr/bin/env bash
# U3.11 tests for ops/bench/c1/run.sh, against fakes only (no Postgres, VPS,
# docker or network).
# Usage: bash ops/bench/c1/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
fixtures="$here/fixtures"
validator="$here/validate_summary.py"
evidence="$here/../../../evidence/g7-c1/summary.json"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
errs=()

# setup <scenario lines...>: fresh case dir $C with fakes and a bench.conf.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin" "$C/out"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  printf '%s\n' "$@" >"$C/scenario"
  sed -e "s|@BIN@|$C/bin|g" -e "s|@FIX@|$fixtures|g" "$fixtures/bench.conf.in" >"$C/bench.conf"
  CONF="$C/bench.conf"
  OUT="$C/out"
}

# conf_set <key> <value>: replace or add a key in $CONF.
conf_set() {
  sed -i "/^$1=/d" "$CONF"
  printf '%s=%s\n' "$1" "$2" >>"$CONF"
}

# run_bench <args...>: run.sh with $CONF and $OUT; sets rc; log in $C/log, stderr in $C/err.
run_bench() {
  env -u TOOLAAH_C1_CONF bash "$script" --config "$CONF" --out "$OUT" "$@" >"$C/log" 2>"$C/err"
  rc=$?
}

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

# js <python expression>: evaluate against $OUT/summary.json; d is the summary,
# c1 and c2 are numbers.config1 and numbers.config2.
js() {
  python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
c1 = d["numbers"]["config1"]
c2 = d["numbers"]["config2"]
sys.exit(0 if eval(sys.argv[2]) else 1)' "$OUT/summary.json" "$1" 2>/dev/null
}
has_log() { grep -qE -- "$1" "$C/log"; }
lacks_log() { ! grep -qE -- "$1" "$C/log"; }
calls() { grep -cE -- "$1" "$C/calls.log" || true; }
calls_is() { [[ $(calls "$1") == "$2" ]]; }
rc_is() { [[ $rc == "$1" ]]; }
has_summary() { [[ -f $OUT/summary.json ]]; }
no_summary() { [[ ! -e $OUT/summary.json ]]; }
valid() { python3 -I "$validator" "$1" >/dev/null 2>&1; }
invalid() { ! valid "$1"; }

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

C2_KEYS='["block_3001","readyz_503_during_outage","no_degrade","stay_down","flap","inflight_3006","deadline_3006","late_commit_not_done","recovery_gated"]'

t_p99() {
  # Pass: p99 at the 300 ms limit; n < 1,000 is indicative.
  setup save_ms=300
  run_bench --config-only 1
  check "300 ms: summary written" has_summary
  check "300 ms: p50/p95/p99 = 300" js 'c1["save_p50_ms"] == c1["save_p95_ms"] == c1["save_p99_ms"] == 300'
  check "300 ms: n = 20" js 'c1["n"] == 20'
  check "300 ms: indicative true (n < 1000)" js 'c1["indicative"] is True'
  check "300 ms: no fallback" js 'c1["fallback"] is None'
  check "300 ms: gate line PASS" has_log '^check save_p99: PASS'
  check "300 ms: indicative in log" has_log 'indicative'
  check "300 ms: config 1 PASS" has_log '^config 1: PASS$'
  check "300 ms: chunk_kb recorded" js 'c1["chunk_kb"] == 64'
  check "300 ms: no fallback line" lacks_log 'chunks 32 KB or wider gap'

  # Pass: n >= 1,000 is not indicative; nearest-rank over a mixed sample.
  setup "save_ms=$(printf '10,%.0s' {1..989})500,500,500,500,500,500,500,500,500,500,500,10"
  conf_set saves_min 1000
  run_bench --config-only 1
  check "n 1000: n = 1000" js 'c1["n"] == 1000'
  check "n 1000: indicative false" js 'c1["indicative"] is False'
  check "n 1000: p50 = 10" js 'c1["save_p50_ms"] == 10'
  check "n 1000: p99 = 500 (rank 990 of 11 x 500)" js 'c1["save_p99_ms"] == 500'
  check "n 1000: fallback named" js 'c1["fallback"] == "chunks 32 KB or wider gap"'

  # Fail: p99 over 300 ms names the LLD fallback and changes nothing.
  setup save_ms=301
  run_bench --config-only 1
  check "301 ms: exit 1 (got $rc)" rc_is 1
  check "301 ms: p99 = 301" js 'c1["save_p99_ms"] == 301'
  check "301 ms: pass false" js 'd["pass"] is False'
  check "301 ms: gate line FAIL" has_log '^check save_p99: FAIL'
  check "301 ms: fallback in log" has_log 'chunks 32 KB or wider gap'
  check "301 ms: fallback in summary" js 'c1["fallback"] == "chunks 32 KB or wider gap"'
  check "301 ms: config 1 FAIL" has_log '^config 1: FAIL$'
  finish AT-NFR-2-a
}

t_upload() {
  setup
  run_bench --config-only 1
  check "ok: upload_ok true" js 'c1["upload_ok"] is True'
  check "ok: upload sent to /allotments/manual" test "$(calls '^curl .*-X POST .*/v1/allotments/manual')" -ge 1
  check "ok: config 1 PASS" has_log '^config 1: PASS$'

  setup upload=partial
  run_bench --config-only 1
  check "partial: upload_ok false" js 'c1["upload_ok"] is False'
  check "partial: check line FAIL" has_log '^check upload_complete: FAIL'
  check "partial: config 1 FAIL" has_log '^config 1: FAIL$'

  setup upload=ok,fail
  run_bench --config-only 1
  check "second upload fails: upload_ok false" js 'c1["upload_ok"] is False'
  check "second upload fails: config 1 FAIL" has_log '^config 1: FAIL$'
  finish AT-NFR-18-a
}

t_outage() {
  setup
  run_bench --config-only 2
  check "pass: every config 2 check true" js "all(c2[k] is True for k in $C2_KEYS)"
  check "pass: recovery_ms recorded" js 'isinstance(c2["recovery_ms"], int) and c2["recovery_ms"] >= 0'
  check "pass: config 2 PASS" has_log '^config 2: PASS$'
  check "pass: outage twice (outage + flap)" calls_is '^outage ' 2
  check "pass: restore twice" calls_is '^restore ' 2
  check "pass: at least 5 stay-down probes" test "$(grep -c '^probe stay_down' "$C/log")" -ge 5
  check "pass: deadline save carries X-Budget-Ms" test "$(calls 'Idempotency-Key: [^ ]*-deadline-.*X-Budget-Ms: ')" -ge 1
  check "pass: synchronous_standby_names read" test "$(calls 'synchronous_standby_names')" -ge 3
  check "pass: DONE rows queried" test "$(calls 'msg_claim')" -ge 1
  check "pass: flap row in log" has_log '^check flap: PASS'

  setup outage_write=200
  run_bench --config-only 2
  check "2xx write in outage: block_3001 false" js 'c2["block_3001"] is False'
  check "2xx write in outage: stay_down false" js 'c2["stay_down"] is False'
  check "2xx write in outage: flap false" js 'c2["flap"] is False'
  check "2xx write in outage: config 2 FAIL" has_log '^config 2: FAIL$'

  setup 'sync_names=FIRST 1 (vps),EMPTY'
  run_bench --config-only 2
  check "degrade: no_degrade false" js 'c2["no_degrade"] is False'
  check "degrade: config 2 FAIL" has_log '^config 2: FAIL$'

  setup catchup_ready=200
  run_bench --config-only 2
  check "200 while catching up: recovery_gated false" js 'c2["recovery_gated"] is False'
  check "200 while catching up: config 2 FAIL" has_log '^config 2: FAIL$'

  setup catchup_write=200
  run_bench --config-only 2
  check "2xx write while catching up: recovery_gated false" js 'c2["recovery_gated"] is False'

  setup inflight=200
  run_bench --config-only 2
  check "in-flight 200: inflight_3006 false" js 'c2["inflight_3006"] is False'
  check "in-flight 200: deadline_3006 false" js 'c2["deadline_3006"] is False'
  check "in-flight 200: config 2 FAIL" has_log '^config 2: FAIL$'

  setup late_done=1
  run_bench --config-only 2
  check "late DONE: late_commit_not_done false" js 'c2["late_commit_not_done"] is False'
  check "late DONE: config 2 FAIL" has_log '^config 2: FAIL$'

  setup catchup_samples=1000
  conf_set recovery_timeout_s 2
  run_bench --config-only 2
  check "no recovery in time: recovery_gated false" js 'c2["recovery_gated"] is False'
  check "no recovery in time: recovery_ms null" js 'c2["recovery_ms"] is None'
  finish AT-NFR-8-a
}

t_commit_wait() {
  setup lag_ms=60
  run_bench --config-only 1
  check "60 ms: FLAG line" has_log '^FLAG Lakshmana: commit-wait p99 60 ms > 50 ms$'
  check "60 ms: commit_wait_flag true" js 'c1["commit_wait_flag"] is True'
  check "60 ms: commit_wait_p99_ms = 60" js 'c1["commit_wait_p99_ms"] == 60'
  check "60 ms: flag alone keeps config 1 PASS" has_log '^config 1: PASS$'

  setup lag_ms=20
  run_bench --config-only 1
  check "20 ms: no FLAG line" lacks_log 'FLAG Lakshmana'
  check "20 ms: commit_wait_flag false" js 'c1["commit_wait_flag"] is False'
  check "20 ms: commit_wait_p99_ms = 20" js 'c1["commit_wait_p99_ms"] == 20'
  finish U3_11_commit_wait_flag
}

t_restore() {
  # The bench is stopped mid-outage: the EXIT trap runs restore_cmd once.
  setup
  env -u TOOLAAH_C1_CONF bash "$script" --config "$CONF" --out "$OUT" --config-only 2 >"$C/log" 2>"$C/err" &
  local pid=$! i
  for i in $(seq 200); do
    grep -q '^outage ' "$C/calls.log" && break
    sleep 0.05
  done
  check "outage started before the stop" grep -q '^outage ' "$C/calls.log"
  kill -TERM "$pid" 2>/dev/null
  wait "$pid"
  rc=$?
  check "stopped run exits non-zero (got $rc)" test "$rc" -ne 0
  check "restore ran exactly once" calls_is '^restore ' 1
  check "log says the trap restored" has_log 'restore_cmd from the exit trap'

  # A run that finishes runs restore_cmd once per outage, none from the trap.
  setup
  run_bench --config-only 2
  check "normal run: restores = outages" test "$(calls '^restore ')" -eq "$(calls '^outage ')"
  check "normal run: no trap restore" lacks_log 'restore_cmd from the exit trap'
  finish U3_11_restore_runs_once
}

t_noconfig() {
  setup
  mkdir -p "$C/copy/ops/bench/c1"
  cp "$script" "$C/copy/ops/bench/c1/run.sh" 2>/dev/null
  env -u TOOLAAH_C1_CONF bash "$C/copy/ops/bench/c1/run.sh" --out "$OUT" >"$C/log" 2>"$C/err"
  rc=$?
  check "default: exit 2 (got $rc)" rc_is 2
  check "default: one-line reason on stderr" test "$(wc -l <"$C/err")" -eq 1
  check "default: no summary.json" no_summary

  TOOLAAH_C1_CONF="$C/missing.conf" bash "$script" --out "$OUT" >"$C/log" 2>"$C/err"
  rc=$?
  check "TOOLAAH_C1_CONF missing file: exit 2 (got $rc)" rc_is 2
  check "TOOLAAH_C1_CONF missing file: no summary.json" no_summary

  bash "$script" --config "$C/missing.conf" --out "$OUT" >"$C/log" 2>"$C/err"
  rc=$?
  check "--config missing file: exit 2 (got $rc)" rc_is 2
  check "--config missing file: no summary.json" no_summary

  TOOLAAH_C1_CONF="$CONF" bash "$script" --out "$OUT" --config-only 1 >"$C/log" 2>"$C/err"
  rc=$?
  check "TOOLAAH_C1_CONF set: summary.json written" has_summary

  setup
  echo 'bogus_key=1' >>"$CONF"
  run_bench
  check "unknown key: exit 2 (got $rc)" rc_is 2
  check "unknown key: no summary.json" no_summary
  setup
  sed -i '/^outage_cmd=/d' "$CONF"
  run_bench --config-only 2
  check "config 2 without outage_cmd: exit 2 (got $rc)" rc_is 2
  check "config 2 without outage_cmd: no command run" test ! -s "$C/calls.log"
  finish U3_11_no_config_exit_2
}

t_summary() {
  setup
  run_bench
  check "fakes run: summary valid" valid "$OUT/summary.json"
  check "fakes run: source fakes" js 'd["source"] == "fakes"'
  check "fakes run: every check holds" js "c1['upload_ok'] and all(c2[k] is True for k in $C2_KEYS)"
  check "fakes run: pass false" js 'd["pass"] is False'
  check "fakes run: exit 1 (got $rc)" rc_is 1
  check "fakes run: unit U3.11" js 'd["unit"] == "U3.11"'
  check "fakes run: two image digests" js 'len(d["image_digests"]) == 2'
  check "committed evidence/g7-c1/summary.json valid" valid "$evidence"

  local bad="$C/bad.json" k
  for k in unit commit image_digests source pass; do
    python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); del d[sys.argv[3]]; json.dump(d, open(sys.argv[2], "w"))' "$OUT/summary.json" "$bad" "$k" 2>/dev/null
    check "missing $k rejected" invalid "$bad"
  done
  for k in config1.save_p99_ms config1.commit_wait_flag config1.fallback config2.flap config2.recovery_ms; do
    python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); a,b=sys.argv[3].split("."); del d["numbers"][a][b]; json.dump(d, open(sys.argv[2], "w"))' "$OUT/summary.json" "$bad" "$k" 2>/dev/null
    check "missing numbers.$k rejected" invalid "$bad"
  done
  python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); d["pass"]=True; json.dump(d, open(sys.argv[2], "w"))' "$OUT/summary.json" "$bad" 2>/dev/null
  check "fakes with pass true rejected" invalid "$bad"
  python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); d["numbers"]["config1"]["n"]="20"; json.dump(d, open(sys.argv[2], "w"))' "$OUT/summary.json" "$bad" 2>/dev/null
  check "string n rejected" invalid "$bad"
  python3 -I -c 'import json,sys; d=json.load(open(sys.argv[1])); d["commit"]="abc"; json.dump(d, open(sys.argv[2], "w"))' "$OUT/summary.json" "$bad" 2>/dev/null
  check "short commit rejected" invalid "$bad"
  finish U3_11_evidence_summary_json_complete
}

t_help() {
  local out k keys
  out=$(bash "$script" --help 2>&1)
  rc=$?
  check "--help exit 0 (got $rc)" rc_is 0
  keys=$(grep -oE '^#? ?[a-z_]+=' "$here/bench.conf.example" 2>/dev/null | tr -d '# =' | sort -u)
  check "bench.conf.example has keys" test -n "$keys"
  for k in $keys; do
    check "--help lists $k" grep -qE "^  $k " <<<"$out"
    check "README lists $k" grep -qF "\`$k\`" "$here/README.md"
  done
  finish U3_11_help_lists_every_key
}

t_safety() {
  check "run.sh has no promote / site.toml / sync mode write / ALTER SYSTEM" \
    bash -c "! grep -nE 'promote|site\\.toml|sync_mode *=|ALTER SYSTEM' '$script'"
  check "run.sh has no eval/source" \
    bash -c "! grep -nE '(^|[;&|(]|then|do|else)[[:space:]]*(eval|source|\\.)[[:space:]]' '$script'"
  check "run.sh has no bash -c" bash -c "! grep -n 'bash -c' '$script'"
  setup
  local marker="$C/pwned"
  conf_set base_url "\$(touch $marker)"
  conf_set outage_cmd "$C/bin/outage; touch $marker"
  run_bench
  check "config values are never run through a shell" test ! -e "$marker"
  check "writes only summary.json in --out" test "$(ls -A "$OUT")" = summary.json
  finish U3_11_bench_is_read_only
}

if [[ ! -f $script ]]; then
  echo "missing $script"
fi
t_p99
t_upload
t_outage
t_commit_wait
t_restore
t_noconfig
t_summary
t_help
t_safety
exit "$failed"
