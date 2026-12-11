#!/usr/bin/env bash
# U3.13 tests for ops/bench/c3/run.sh, against fakes only (no Postgres, VPS, docker or network).
# Usage: bash ops/bench/c3/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
fixtures="$here/fixtures"
check_py="$here/summary_check.py"
evidence="$here/../../../evidence/g7-c3/summary.json"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
errs=()

# setup <scenario lines...>: fresh case dir $C with fakes, conf and scenario.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  printf '%s\n' "$@" >"$C/scenario"
  sed -e "s|@CASE@|$C|g" -e "s|@FIX@|$fixtures|g" "$fixtures/bench.conf.in" >"$C/bench.conf"
  CONF="$C/bench.conf"
  OUT="$C/out"
}

# run_bench <args...>: run.sh with the case config; sets rc; output in $C/stdout, $C/stderr.
run_bench() {
  env -u TOOLAAH_C3_CONF bash "$script" --config "$CONF" --out "$OUT" "$@" >"$C/stdout" 2>"$C/stderr"
  rc=$?
}

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

has_out() { grep -qE -- "$1" "$C/stdout"; }
lacks_out() { ! grep -qE -- "$1" "$C/stdout"; }
gate_pass() { grep -qE -- "^PASS $1( |$)" "$C/stdout"; }
gate_fail() { grep -qE -- "^FAIL $1( |$)" "$C/stdout"; }
rc_is() { [[ $rc == "$1" ]]; }
# val <a.b.c> <expected JSON>: summary.json field equals the expected value.
val() { [[ $(python3 -I "$check_py" get "$OUT/summary.json" "$1" 2>/dev/null) == "$2" ]]; }
num_le() { local v; v=$(python3 -I "$check_py" get "$OUT/summary.json" "$1" 2>/dev/null) && [[ $v != null ]] && (($(printf '%.0f' "$v") <= $2)); }
quiet() { "$@" >/dev/null 2>&1; }
calls() { grep -cE -- "$1" "$C/calls.log"; }

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    if [[ -n ${C:-} && -f $C/stderr ]]; then sed 's/^/  stderr: /' "$C/stderr" | head -n 5; fi
    failed=1
  fi
  errs=()
}

c2=(patch_sleep=0.2)

# One full happy run (both configs) shared by the pass variants.
setup "${c2[@]}"
run_bench
HAPPY=$C HAPPY_RC=$rc

use_happy() { C=$HAPPY OUT=$HAPPY/out rc=$HAPPY_RC; }

t_nfr2() {
  use_happy
  check "happy: exit 0 (got $rc)" rc_is 0
  check "happy: PASS save_p99" gate_pass save_p99
  check "happy: PASS reallot_p95" gate_pass reallot_p95
  check "happy: PASS reallot_latest_wins" gate_pass reallot_latest_wins
  check "happy: save_n 40" val numbers.config1.save_n 40
  check "happy: n < 1000 gives indicative true" val numbers.config1.indicative true
  check "happy: reallot_n 200" val numbers.config1.reallot_n 200
  check "happy: reallot p95 <= 1500" num_le numbers.config1.reallot_visible_p95_ms 1500
  check "happy: reallot_latest_wins true" val numbers.config1.reallot_latest_wins true

  setup
  sed -i 's/^burst_rounds=2$/burst_rounds=50/' "$CONF"
  run_bench --config-only 1
  check "n1000: save_n 1000" val numbers.config1.save_n 1000
  check "n1000: indicative false" val numbers.config1.indicative false

  setup slow_trades=105 save_slow_ms=600
  run_bench --config-only 1
  check "p99 600: exit 1 (got $rc)" rc_is 1
  check "p99 600: FAIL save_p99" gate_fail save_p99
  check "p99 600: save_p99_ms 600" val numbers.config1.save_p99_ms 600

  setup reallot_slow_n=20 reallot_slow_ms=2000
  run_bench --config-only 1
  check "reallot 2 s: exit 1 (got $rc)" rc_is 1
  check "reallot 2 s: FAIL reallot_p95" gate_fail reallot_p95

  setup reallot_stale=1
  run_bench --config-only 1
  check "stale last: exit 1 (got $rc)" rc_is 1
  check "stale last: FAIL reallot_latest_wins" gate_fail reallot_latest_wins
  check "stale last: reallot_latest_wins false" val numbers.config1.reallot_latest_wins false
  finish AT-NFR-2-a
}

t_overload() {
  use_happy
  check "happy: PASS overload" gate_pass overload
  check "happy: busy_count 1" val numbers.config1.busy_count 1
  check "happy: first_busy_inflight 65" val numbers.config1.first_busy_inflight 65
  check "happy: busy_below_limit false" val numbers.config1.busy_below_limit false

  setup busy_from=32
  run_bench --config-only 1
  check "busy at 33: FAIL overload" gate_fail overload
  check "busy at 33: busy_below_limit true" val numbers.config1.busy_below_limit true
  check "busy at 33: first_busy_inflight 33" val numbers.config1.first_busy_inflight 33

  setup busy_from=999
  run_bench --config-only 1
  check "no busy at 65: FAIL overload" gate_fail overload
  check "no busy at 65: busy_count 0" val numbers.config1.busy_count 0

  setup busy_retry=0
  run_bench --config-only 1
  check "no retry_after_ms: FAIL overload" gate_fail overload
  check "no retry_after_ms: reason named" has_out '^FAIL overload .*retry_after_ms'
  finish overload
}

t_claim() {
  use_happy
  check "happy: PASS claim_acquire" gate_pass claim_acquire
  check "happy: PASS claim_lease" gate_pass claim_lease
  check "happy: claim_acquire_max_ms 30" val numbers.config1.claim_acquire_max_ms 30
  check "happy: lease checks all true" val numbers.config1.claim_lease_checks \
    '{"attempt_id_1": true, "lease_within_1s": true, "dup_in_progress_no_rerun": true}'
  check "happy: not_applicable lists the minute-long checks" \
    val numbers.config1.not_applicable '["task_deadline_57_85s", "take_over", "sweeper", "holding_reply_45s"]'

  setup claim_ms=300
  run_bench --config-only 1
  check "acquire 300 ms: FAIL claim_acquire" gate_fail claim_acquire

  setup lease_off_ms=1500
  run_bench --config-only 1
  check "lease off 1.5 s: FAIL claim_lease" gate_fail claim_lease
  check "lease off 1.5 s: lease_within_1s false" val numbers.config1.claim_lease_checks.lease_within_1s false

  setup dup_rerun=1
  run_bench --config-only 1
  check "duplicate re-runs: FAIL claim_lease" gate_fail claim_lease
  check "duplicate re-runs: dup check false" val numbers.config1.claim_lease_checks.dup_in_progress_no_rerun false
  finish claim
}

t_nfr16() {
  use_happy
  check "happy: PASS one_winner_bar" gate_pass one_winner_bar
  check "happy: PASS one_winner_doc_no" gate_pass one_winner_doc_no

  setup bar_wins=2
  run_bench --config-only 1
  check "two 2xx on one bar: FAIL one_winner_bar" gate_fail one_winner_bar
  check "two 2xx on one bar: one_winner_bar false" val numbers.config1.one_winner_bar false

  setup alloc_dup=1
  run_bench --config-only 1
  check "duplicate live allocation: FAIL one_winner_bar" gate_fail one_winner_bar

  setup doc_dup=1
  run_bench --config-only 1
  check "duplicate doc number: FAIL one_winner_doc_no" gate_fail one_winner_doc_no
  check "duplicate doc number: one_winner_doc_no false" val numbers.config1.one_winner_doc_no false
  finish AT-NFR-16-a
}

t_nfr19() {
  use_happy
  check "happy: PASS rss_peak" gate_pass rss_peak
  check "happy: rss_flag false" val numbers.config1.rss_flag false

  setup rss_mb=400,400,900,400
  run_bench --config-only 1
  check "peak 900: exit 1 (got $rc)" rc_is 1
  check "peak 900: FAIL rss_peak" gate_fail rss_peak
  check "peak 900: rss_peak_mb 900" val numbers.config1.rss_peak_mb 900

  setup rss_mb=700
  run_bench --config-only 1
  check "steady 700: exit 0 (got $rc)" rc_is 0
  check "steady 700: PASS rss_peak" gate_pass rss_peak
  check "steady 700: FLAG line" has_out '^FLAG RSS steady 700 MB > 665 MB$'
  check "steady 700: rss_flag true" val numbers.config1.rss_flag true
  check "steady 700: rss_steady_mb 700" val numbers.config1.rss_steady_mb 700
  finish AT-NFR-19-a
}

t_commit_wait() {
  setup flush_ms=60
  run_bench --config-only 1
  check "60 ms: exit 0 (got $rc)" rc_is 0
  check "60 ms: FLAG Lakshmana line" has_out '^FLAG Lakshmana: commit-wait p99 60 ms > 50 ms$'
  check "60 ms: commit_wait_flag true" val numbers.config1.commit_wait_flag true
  check "60 ms: commit_wait_p99_ms 60" val numbers.config1.commit_wait_p99_ms 60

  setup flush_ms=20
  run_bench --config-only 1
  check "20 ms: no FLAG Lakshmana line" lacks_out 'FLAG Lakshmana'
  check "20 ms: commit_wait_flag false" val numbers.config1.commit_wait_flag false
  finish commit_wait
}

t_config2() {
  use_happy
  local g
  for g in block_3001 readyz_503_during_outage no_degrade stay_down inflight_3006 deadline_3006 \
    late_commit_not_done recovery_gated flap; do
    check "happy: PASS $g" gate_pass "$g"
    check "happy: $g true" val "numbers.config2.$g" true
  done
  check "happy: recovery_ms measured" bash -c "[[ \$(python3 -I '$check_py' get '$OUT/summary.json' numbers.config2.recovery_ms) =~ ^[0-9]+$ ]]"
  check "happy: every outage restored" test "$(calls '^outage ')" -eq "$(calls '^restore ')"
  check "happy: flap = outage then restore back to back" \
    bash -c "grep -E '^(outage|restore) ' '$C/calls.log' | tail -n 2 | tr '\n' ' ' | grep -qE '^outage .*restore '"

  setup "${c2[@]}" outage_write=200
  run_bench --config-only 2
  check "2xx in outage: FAIL block_3001" gate_fail block_3001

  setup "${c2[@]}" 'sync_in_outage=ANY 1 (vps)'
  run_bench --config-only 2
  check "changed sync names: FAIL no_degrade" gate_fail no_degrade

  setup "${c2[@]}" ready_early=1
  run_bench --config-only 2
  check "readyz 200 catching up: FAIL recovery_gated" gate_fail recovery_gated

  setup "${c2[@]}" inflight_code=200
  run_bench --config-only 2
  check "in-flight 200: FAIL inflight_3006" gate_fail inflight_3006

  setup "${c2[@]}" late_done=1
  run_bench --config-only 2
  check "late DONE: FAIL late_commit_not_done" gate_fail late_commit_not_done
  finish config2
}

t_restore_safety() {
  setup "${c2[@]}" psql_fail_in_outage=1
  run_bench --config-only 2
  check "mid-outage failure: exit non-zero (got $rc)" test "$rc" -ne 0
  check "one outage started" test "$(calls '^outage ')" -eq 1
  check "restore_cmd ran exactly once" test "$(calls '^restore ')" -eq 1
  finish restore_safety
}

t_no_config() {
  local d
  d=$(mktemp -d "$work/noconf.XXXXXX")
  (cd "$d" && env -u TOOLAAH_C3_CONF bash "$script" --config "$d/missing.conf" --out "$d/out") >"$d/o" 2>"$d/e"
  rc=$?
  check "missing --config: exit 2 (got $rc)" rc_is 2
  check "missing --config: one-line reason" test "$(wc -l <"$d/e")" -eq 1
  check "missing --config: no summary.json" test ! -e "$d/out/summary.json"
  if [[ ! -e $here/bench.conf ]]; then
    (cd "$d" && env -u TOOLAAH_C3_CONF bash "$script" --out "$d/out2") >"$d/o" 2>"$d/e"
    rc=$?
    check "no config: exit 2 (got $rc)" rc_is 2
    check "no config: one-line reason" test "$(wc -l <"$d/e")" -eq 1
    check "no config: no summary.json" test ! -e "$d/out2/summary.json"
  fi
  finish no_config
}

t_help() {
  local k missing=()
  bash "$script" --help >"$work/help" 2>&1
  rc=$?
  check "--help exit 0 (got $rc)" rc_is 0
  while IFS= read -r k; do
    grep -qE "(^|[^a-z_])$k([^a-z_]|$)" "$work/help" || missing+=("$k")
    grep -qE "\`$k\`" "$here/README.md" || missing+=("README:$k")
  done < <(grep -oE '^#? ?[a-z_0-9]+=' "$here/bench.conf.example" | tr -d '#= ')
  check "every bench.conf.example key in --help and README (${missing[*]:-})" test ${#missing[@]} -eq 0
  finish help_lists_keys
}

t_summary() {
  use_happy
  local s=$OUT/summary.json bad=$work/bad.json
  check "fakes run: validator passes" quiet python3 -I "$check_py" validate "$s"
  check "fakes run: source fakes" val source '"fakes"'
  check "fakes run: pass false" val pass false
  check "fakes run: unit U3.13" val unit '"U3.13"'
  check "committed evidence: validator passes" quiet python3 -I "$check_py" validate "$evidence"
  python3 -I -c 'import json,sys; s=json.load(open(sys.argv[1])); del s["numbers"]["config1"]["rss_flag"]; json.dump(s,open(sys.argv[2],"w"))' "$s" "$bad"
  check "missing field: validator fails" bash -c "! python3 -I '$check_py' validate '$bad' >/dev/null"
  python3 -I -c 'import json,sys; s=json.load(open(sys.argv[1])); s["pass"]=True; json.dump(s,open(sys.argv[2],"w"))' "$s" "$bad"
  check "fakes with pass true: validator fails" bash -c "! python3 -I '$check_py' validate '$bad' >/dev/null"
  finish U3_13_evidence_summary_json_complete
}

if [[ ! -f $script ]]; then
  echo "missing $script"
fi
t_nfr2
t_overload
t_claim
t_nfr16
t_nfr19
t_commit_wait
t_config2
t_restore_safety
t_no_config
t_help
t_summary
exit "$failed"
