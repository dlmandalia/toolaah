#!/usr/bin/env bash
# U3.14 tests for ops/bench/c4/run.sh, against fakes only (no network, keys, model,
# docker or Postgres).
# Usage: bash ops/bench/c4/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
fixtures="$here/fixtures"
validator="$here/validate_summary.py"
committed="$here/../../../evidence/g7-c4/summary.json"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
errs=()

# setup: fresh case dir $C with fakes, the all-pass scenario and a bench.conf
# rendered from fixtures/fakes.conf; defects go to $C/defects.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  cp "$fixtures/scenario-pass.json" "$C/scenario.json"
  sed -e "s|@BIN@|$C/bin|g" -e "s|@C4@|$here|g" "$fixtures/fakes.conf" >"$C/bench.conf"
  echo "defects_dir=$C/defects" >>"$C/bench.conf"
  CONF="$C/bench.conf"
}

# scen <python statements>: edit $C/scenario.json; s is the scenario, m its messages.
scen() {
  python3 -I -c '
import json, sys
p = sys.argv[1]
s = json.load(open(p))
m = s["messages"]
exec(sys.argv[2])
json.dump(s, open(p, "w"))
' "$C/scenario.json" "$1"
}

# conf_set <key> <value>: replace a key in $CONF (an empty value unsets it).
conf_set() { sed -i "s|^$1=.*|$1=$2|" "$CONF"; }

# run_live: run the bench in live mode on the case config; sets rc.
run_live() {
  bash "$script" --live --config "$CONF" --out "$C/out" >"$C/out.log" 2>"$C/err"
  rc=$?
}

# sj <path>: print a summary.json value as JSON (path like numbers.gates.permits or
# numbers.messages.0.reply_ms); prints MISSING if absent.
sj() {
  python3 -I -c '
import json, sys
try:
    v = json.load(open(sys.argv[1]))
    for k in sys.argv[2].split("."):
        v = v[int(k)] if isinstance(v, list) else v[k]
    print(json.dumps(v))
except Exception:
    print("MISSING")
' "$C/out/summary.json" "$1"
}

# msg <suffix> <field>: a numbers.messages field for the message whose id ends in -<suffix>.
msg() {
  python3 -I -c '
import json, sys
try:
    ms = json.load(open(sys.argv[1]))["numbers"]["messages"]
    print(json.dumps(next(x for x in ms if x["msg_id"].endswith("-" + sys.argv[2]))[sys.argv[3]]))
except Exception:
    print("MISSING")
' "$C/out/summary.json" "$1" "$2"
}

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

is() { [[ $1 == "$2" ]]; }
rc_is() { [[ $rc == "$1" ]]; }
gate() { [[ $(sj "numbers.gates.$1") == "$2" ]]; }
has_out() { grep -qE -- "$1" "$C/out.log"; }
calls() { grep -cE -- "$1" "$C/calls.log"; }
# valid <summary.json>: the validator passes; prints its reason when it does not.
valid() {
  local o
  o=$(python3 -I "$validator" "$1") || { echo "  $o"; return 1; }
}

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    if [[ -n ${C:-} && -f $C/err ]]; then sed 's/^/  stderr: /' "$C/err"; fi
    failed=1
  fi
  errs=()
}

t_nfr_1() {
  setup
  run_live
  check "pass: exit 0 (got $rc)" rc_is 0
  check "pass: reply_60s gate true" gate reply_60s true
  check "pass: 5 messages" is "$(sj numbers.messages.4.case)" '"slow"'
  local s
  for s in B1 B2 B3 B4 S1; do
    check "pass: $s one final reply" is "$(msg "$s" final_replies)" 1
  done
  check "pass: B1 reply_ms 3100" is "$(msg B1 reply_ms)" 3100
  check "pass: summary source live" is "$(sj source)" '"live"'
  check "pass: summary pass true" is "$(sj pass)" true

  setup
  scen 'm["B2"]["sends"][0]["ms"] = 60000'
  run_live
  check "reply at 60000 ms: exit 1 (got $rc)" rc_is 1
  check "reply at 60000 ms: reply_60s gate false" gate reply_60s false
  check "reply at 60000 ms: pass false" is "$(sj pass)" false

  setup
  scen 'm["B3"]["sends"] = []'
  run_live
  check "missing reply: reply_60s gate false" gate reply_60s false
  check "missing reply: final_replies 0" is "$(msg B3 final_replies)" 0

  setup
  scen 'm["B4"]["sends"].append({"ms": 5200, "text": "C4 fake reply 4 again"})'
  run_live
  check "duplicate final reply: reply_60s gate false" gate reply_60s false
  check "duplicate final reply: final_replies 2" is "$(msg B4 final_replies)" 2

  setup
  scen 'm["B2"]["bridge_status"] = 503'
  run_live
  check "bridge 503: reply_60s gate false" gate reply_60s false
  check "bridge 503: one webhook call per message" is "$(calls '/test/webhook')" 5
  finish AT-NFR-1-a
}

t_fr_120() {
  setup
  run_live
  check "pass: permits gate true" gate permits true
  check "pass: fail_fast gate true" gate fail_fast true
  check "pass: peak_cloud 2" is "$(sj numbers.peak_cloud)" 2
  check "pass: peak_local 0 (Qwen off)" is "$(sj numbers.peak_local)" 0
  check "pass: permits verifiable" is "$(sj numbers.permits_verifiable)" true
  check "pass: busy_count 1" is "$(sj numbers.busy_count)" 1
  check "pass: busy exercised" is "$(sj numbers.busy_exercised)" true
  check "pass: B3 steps busy then haiku" is "$(msg B3 steps)" \
    '[{"provider": "gpt-6-luna", "outcome": "busy", "ms": 0, "queue_ms": 0}, {"provider": "claude-haiku", "outcome": "ok", "ms": 2100, "queue_ms": 2420}]'
  check "pass: B3 provider claude-haiku" is "$(msg B3 provider)" '"claude-haiku"'
  check "pass: B4 queue_ms_total 2530" is "$(msg B4 queue_ms_total)" 2530
  check "pass: no defect file" test ! -e "$C/defects"

  setup
  scen 'm["B4"]["attempts"][0]["start_ms"] = 100'
  run_live
  check "third cloud: permits gate false" gate permits false
  check "third cloud: peak_cloud 3" is "$(sj numbers.peak_cloud)" 3
  check "third cloud: exit 1 (got $rc)" rc_is 1
  check "third cloud: defect D-560 written" grep -q '^id: D-560 *found_by: U3.14 *fr: FR-120' "$C/defects/D-560.md"

  setup
  scen 'm["B1"]["attempts"].append({"provider": "qwen", "outcome": "ok", "start_ms": 2500, "ms": 8000, "queue_ms": 0})
m["B2"]["attempts"].append({"provider": "qwen", "outcome": "ok", "start_ms": 2600, "ms": 8000, "queue_ms": 0})'
  run_live
  check "second local: permits gate false" gate permits false
  check "second local: peak_local 2" is "$(sj numbers.peak_local)" 2

  setup
  scen 'm["B3"]["attempts"] = m["B3"]["attempts"][:1]
m["B3"]["sends"] = []'
  run_live
  check "busy without fall-through: fail_fast gate false" gate fail_fast false

  setup
  scen 'm["B3"]["attempts"] = m["B3"]["attempts"][:1]'
  run_live
  check "busy then ask-group reply: fail_fast gate true" gate fail_fast true

  setup
  scen 'm["B4"]["attempts"][0]["queue_ms"] = 5450'
  run_live
  check "cloud queue_ms 5450: fail_fast gate false" gate fail_fast false

  setup
  scen 'm["B1"]["attempts"].append({"provider": "qwen", "outcome": "ok", "start_ms": 2500, "ms": 8000, "queue_ms": 12000})'
  run_live
  check "local queue_ms 12000: fail_fast gate false" gate fail_fast false

  setup
  conf_set attempts_cmd ''
  run_live
  check "no start_ms: permits_verifiable false" is "$(sj numbers.permits_verifiable)" false
  check "no start_ms: permits gate false" gate permits false
  check "no start_ms: fail_fast still checked (true)" gate fail_fast true
  check "no start_ms: ai_attempt read by psql" test "$(calls '^psql .*from ai_attempt')" -ge 1
  check "no start_ms: observability defect written" grep -q '^symptom: .*no start time' "$C/defects/D-560.md"
  run_live
  check "no start_ms: re-run writes no duplicate defect" test ! -e "$C/defects/D-561.md"
  finish AT-FR-120-a
}

t_fr_11() {
  setup
  run_live
  check "pass: holding_45s gate true" gate holding_45s true
  check "pass: holding exercised" is "$(sj numbers.holding_exercised)" true
  check "pass: S1 holding_ms 45100" is "$(msg S1 holding_ms)" 45100
  check "pass: S1 holding_sent 1" is "$(msg S1 holding_sent)" 1
  check "pass: S1 reply_ms 50000" is "$(msg S1 reply_ms)" 50000
  check "pass: B1 holding_sent 0" is "$(msg B1 holding_sent)" 0

  setup
  scen 'm["S1"]["sends"] = m["S1"]["sends"][1:]'
  run_live
  check "no holding past 45 s: holding_45s gate false" gate holding_45s false

  setup
  scen 'm["S1"]["sends"][0]["ms"] = 40000'
  run_live
  check "holding at 40 s: holding_45s gate false" gate holding_45s false

  setup
  scen 'm["S1"]["sends"][0]["text"] = "Still working on it"'
  run_live
  check "holding without Q-nnn: holding_45s gate false" gate holding_45s false

  setup
  scen 'm["B1"]["sends"] = [{"ms": 30000, "text": "C4 fake reply 1"}, {"ms": 45000, "text": "Still working, ref Q-102", "holding": True}]'
  run_live
  check "holding for a message done at 30 s: holding_45s gate false" gate holding_45s false

  setup
  scen 'm["S1"]["sends"] = [{"ms": 20000, "text": "Asked the group to confirm, ref Q-101"}]'
  run_live
  check "nothing crosses 45 s: holding_exercised false" is "$(sj numbers.holding_exercised)" false
  check "nothing crosses 45 s: holding_45s gate false" gate holding_45s false

  setup
  conf_set slow_on_cmd ''
  conf_set slow_off_cmd ''
  run_live
  check "slow_on_cmd unset: holding_exercised false" is "$(sj numbers.holding_exercised)" false
  check "slow_on_cmd unset: holding_45s gate false" gate holding_45s false
  check "slow_on_cmd unset: reason logged" has_out 'slow case skipped: slow_on_cmd is not set'
  check "slow_on_cmd unset: 4 webhook calls" is "$(calls '/test/webhook')" 4
  finish AT-FR-11-a
}

t_claim() {
  setup
  run_live
  check "pass: claim_lease gate true" gate claim_lease true
  check "pass: S1 claim ASKED" is "$(msg S1 claim_state)" '"ASKED"'
  check "pass: B1 attempt_id 1" is "$(msg B1 attempt_id)" 1

  setup
  scen 'm["B2"]["claim"]["attempt_id"] = 2; m["B2"]["claim"]["attempts"] = 2'
  run_live
  check "attempt_id 2: claim_lease gate false" gate claim_lease false

  setup
  scen 'm["B3"]["claim"]["state"] = "IN_PROGRESS"'
  run_live
  check "final IN_PROGRESS: claim_lease gate false" gate claim_lease false

  setup
  scen 'm["B4"]["claim"]["state"] = "FAILED"'
  run_live
  check "final FAILED: claim_lease gate false" gate claim_lease false

  setup
  scen 'm["S1"]["attempts"][1]["ms"] = 55000'
  run_live
  check "attempt past t0+57850: claim_lease gate false" gate claim_lease false
  finish claim_lease
}

t_rss() {
  setup
  run_live
  check "pass: rss gate true" gate rss true
  check "pass: rss_peak_mb 455" is "$(sj numbers.rss_peak_mb)" 455.0
  check "pass: rss_flag false" is "$(sj numbers.rss_flag)" false
  check "pass: rss_cmd sampled" test "$(calls '^rss')" -ge 2

  setup
  scen 's["rss_mb"] = [500, 700]'
  run_live
  check "700 MB: flag line" has_out '^FLAG Lakshmana: core RSS peak 700 MB > 665 MB$'
  check "700 MB: rss_flag true" is "$(sj numbers.rss_flag)" true
  check "700 MB: rss gate true" gate rss true
  check "700 MB: exit 0 (got $rc)" rc_is 0

  setup
  scen 's["rss_mb"] = [500, 850]'
  run_live
  check "850 MB: rss gate false" gate rss false

  setup
  scen 's["rss_mb"] = []'
  run_live
  check "no samples: rss gate false" gate rss false
  check "no samples: rss_peak_mb null" is "$(sj numbers.rss_peak_mb)" null

  setup
  conf_set rss_cmd ''
  scen 's["rss_mb"] = [300, 610]'
  run_live
  check "metric_rss: read by psql" test "$(calls "^psql .*from metric_rss .*process = 'core'")" -ge 1
  check "metric_rss: rss_peak_mb 610" is "$(sj numbers.rss_peak_mb)" 610.0
  check "metric_rss: rss gate true" gate rss true
  finish rss
}

t_slow_off() {
  setup
  run_live
  check "pass: slow_on once" is "$(calls '^slow_on')" 1
  check "pass: slow_off once" is "$(calls '^slow_off')" 1

  setup
  scen 's["fail_webhook"] = ["S1"]'
  run_live
  check "fail after slow_on: exit non-zero (got $rc)" test "$rc" -ne 0
  check "fail after slow_on: slow_on once" is "$(calls '^slow_on')" 1
  check "fail after slow_on: slow_off once" is "$(calls '^slow_off')" 1
  check "fail after slow_on: no summary.json" test ! -e "$C/out/summary.json"

  setup
  scen 's["fail_webhook"] = ["B2"]'
  run_live
  check "fail before slow_on: no slow_on" is "$(calls '^slow_on')" 0
  check "fail before slow_on: no slow_off" is "$(calls '^slow_off')" 0
  finish slow_off_runs_once
}

t_no_config() {
  setup
  mkdir -p "$C/c4"
  cp -r "$here/"* "$C/c4/"
  rm -f "$C/c4/bench.conf"
  mkdir -p "$C/out"
  env -u TOOLAAH_C4_CONF bash "$C/c4/run.sh" --live --out "$C/out" >"$C/out.log" 2>"$C/err"
  rc=$?
  check "--live: exit 2 (got $rc)" rc_is 2
  check "--live: one-line reason" is "$(wc -l <"$C/err")" 1
  check "--live: no summary.json" test ! -e "$C/out/summary.json"
  TOOLAAH_C4_LIVE=1 TOOLAAH_C4_CONF="$C/missing.conf" bash "$C/c4/run.sh" --out "$C/out" >"$C/out.log" 2>"$C/err"
  rc=$?
  check "TOOLAAH_C4_LIVE=1, missing conf: exit 2 (got $rc)" rc_is 2
  check "TOOLAAH_C4_LIVE=1, missing conf: no summary.json" test ! -e "$C/out/summary.json"
  check "no call made" is "$(calls .)" 0
  finish no_live_config
}

t_default() {
  setup
  mkdir -p "$C/trip"
  local t
  for t in curl psql docker; do
    printf '#!/usr/bin/env bash\necho "%s $*" >>"%s/tripwire.log"\nexit 99\n' "$t" "$C" >"$C/trip/$t"
    chmod +x "$C/trip/$t"
  done
  local -a pre=()
  if unshare -rn true 2>/dev/null; then pre=(unshare -rn); fi
  env -u TOOLAAH_C4_LIVE -u TOOLAAH_C4_CONF PATH="$C/trip:$PATH" "${pre[@]}" \
    bash "$script" --out "$C/out" >"$C/out.log" 2>"$C/err"
  rc=$?
  check "exit 0 (got $rc)" rc_is 0
  check "no call to a non-fake binary" test ! -e "$C/tripwire.log"
  check "source fakes" is "$(sj source)" '"fakes"'
  check "pass false" is "$(sj pass)" false
  check "image_digests empty" is "$(sj image_digests)" '[]'
  local g
  for g in permits fail_fast reply_60s holding_45s claim_lease rss; do
    check "all-pass scenario: gate $g true" gate "$g" true
  done
  check "log says fakes" has_out 'source=fakes pass=false'
  finish default_mode_fakes_only
}

t_summary() {
  setup
  conf_set images 'toolaah-core:test,toolaah-ai-adapter:test'
  run_live
  check "live fakes run: valid" valid "$C/out/summary.json"
  check "live fakes run: 2 image digests" is "$(sj image_digests.1)" \
    "\"toolaah-ai-adapter:test@sha256:$(printf '%s' toolaah-ai-adapter:test | sha256sum | cut -d' ' -f1)\""
  check "commit is HEAD" is "$(sj commit)" "\"$(git -C "$here" rev-parse HEAD)\""
  check "unit U3.14" is "$(sj unit)" '"U3.14"'

  local d=$C/default
  env -u TOOLAAH_C4_LIVE bash "$script" --out "$d" >/dev/null 2>&1
  check "default run: valid" valid "$d/summary.json"
  check "committed evidence/g7-c4/summary.json: valid" valid "$committed"

  python3 -I -c '
import json, sys
s = json.load(open(sys.argv[1]))
del s["numbers"]["busy_count"]
json.dump(s, open(sys.argv[2], "w"))
s = json.load(open(sys.argv[1]))
s["pass"] = True
json.dump(s, open(sys.argv[3], "w"))
s = json.load(open(sys.argv[1]))
s["numbers"]["messages"][0]["reply_ms"] = "3100"
json.dump(s, open(sys.argv[4], "w"))
s = json.load(open(sys.argv[1]))
s["numbers"]["messages"] = s["numbers"]["messages"][:4]
json.dump(s, open(sys.argv[5], "w"))
' "$d/summary.json" "$C/missing.json" "$C/fakepass.json" "$C/badtype.json" "$C/four.json"
  check "missing numbers.busy_count: invalid" bash -c "! python3 -I '$validator' '$C/missing.json' >/dev/null"
  check "fakes with pass true: invalid" bash -c "! python3 -I '$validator' '$C/fakepass.json' >/dev/null"
  check "string reply_ms: invalid" bash -c "! python3 -I '$validator' '$C/badtype.json' >/dev/null"
  check "4 messages: invalid" bash -c "! python3 -I '$validator' '$C/four.json' >/dev/null"
  finish U3_14_evidence_summary_json_complete
}

t_help() {
  setup
  bash "$script" --help >"$C/out.log" 2>"$C/err"
  rc=$?
  check "exit 0 (got $rc)" rc_is 0
  local k
  for k in $(grep -oE '^[a-z_]+=' "$here/bench.conf.example" | tr -d =); do
    check "--help lists $k" grep -qE "^  $k " "$C/out.log"
    check "README lists $k" grep -qE "^\| \`$k\` \|" "$here/README.md"
  done
  for k in $(grep -oE '^  [a-z_]+ ' "$C/out.log" | tr -d ' '); do
    check "bench.conf.example has $k" grep -qE "^$k=" "$here/bench.conf.example"
  done
  finish help_lists_every_key
}

t_static() {
  setup
  # Patterns are split so this file never matches the acceptance greps itself.
  local keys='api[_-]?key|'"OPEN"'AI|'"ANTHRO"'PIC'
  check "no provider key read" bash -c "! grep -rniE '$keys' '$here' --exclude=README.md"
  check "no SQL write" bash -c "! grep -niE 'insert into|update [a-z_]+ set|delete from|alter table|truncate' '$script' '$here/c4.py'"
  check "no source/eval of the config" \
    bash -c "! grep -nE '(^|[;&|(]|then|do|else)[[:space:]]*(eval|source|\\.)[[:space:]]+[^[:space:]]|bash -c' '$script'"
  check "psql session is read-only" grep -q 'default_transaction_read_only=on' "$script"
  finish c4_reads_no_keys_and_writes_no_sql
}

if [[ ! -f $script ]]; then
  echo "missing $script"
fi
t_nfr_1
t_fr_120
t_fr_11
t_claim
t_rss
t_slow_off
t_no_config
t_default
t_summary
t_help
t_static
exit "$failed"
