#!/usr/bin/env bash
# U3.12b tests for ops/bench/c2/b/run.sh, against the fakes in fakes/ only (no
# stack, network, keys or paid call).
# Usage: bash ops/bench/c2/b/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
root=$(cd "$here/../../../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
errs=()
WEBHOOK=http://127.0.0.1:1/webhook
CHAT=120363000000000001@g.us

# setup: fresh case dir $C with the fakes in $C/bin, an empty calls log and
# evidence dir $OUT. PL is the case's plan-limits file (see limits).
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin" "$C/out"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  OUT="$C/out"
  PL="$C/plan-limits.json"
}

# limits <calls> <tokens> [<step>.<key>=<json> ...]: write $PL with both steps
# filled (source, read_on, window_hours 5) and the given overrides; <json> may
# be "DROP" to leave the key out.
limits() {
  python3 -I -c '
import json, sys
calls, tokens = json.loads(sys.argv[2]), json.loads(sys.argv[3])
steps = [
    {"step": "s1", "provider": "codex_cli", "model": "gpt-6-luna"},
    {"step": "s2", "provider": "claude_cli", "model": "Claude Haiku"},
]
for s in steps:
    s.update(limit_calls_per_window=calls, limit_tokens_per_window=tokens, window_hours=5,
             source="https://example.test/plan-limits", read_on="2026-12-01")
for o in sys.argv[4:]:
    k, v = o.split("=", 1)
    step, key = k.split(".", 1)
    s = steps[int(step[1]) - 1]
    if v == "DROP":
        s.pop(key)
    else:
        s[key] = json.loads(v)
json.dump({"unit": "U3.12b", "steps": steps}, open(sys.argv[1], "w"), indent=2)' "$PL" "$@"
}

# expect_ipc [<messages jsonl>]: the expected input_per_call, computed here from
# the file sizes: ceil(1.5 * B / 3), B = four job A prompt files + the §3 header
# block of docs/ai-prompts.md + 2048 + the longest input.text in bytes.
expect_ipc() {
  local msgs=${1:-$root/prompts/job_a/v1/golden.jsonl} files header
  files=$(cat "$root"/prompts/job_a/v1/{system.txt,schema.json,examples.jsonl,user.tmpl} | wc -c)
  header=$(awk '/^## 3\./ { s = 1; next } s && /^```/ { if (in_b) exit; in_b = 1; next } in_b' "$root/docs/ai-prompts.md" | wc -c)
  python3 -I -c '
import json, math, sys
b = int(sys.argv[1]) + int(sys.argv[2]) + 2048 + max(len(json.loads(l)["input"]["text"].encode()) for l in open(sys.argv[3]) if l.strip())
print(math.ceil(1.5 * b / 3))' "$files" "$header" "$msgs"
}

# gen [--new N] [--slow K] [--missing-t7 K] [--dup K] [--local K]: write the
# fake DB rows into $C. Baseline: 5 cloud rows (e2e 99 s) in both before and
# after, 3 code-path rows (e2e 70 s) in after only. New cloud row i (1..N) has
# hops t0..t6 of 1 ms each and e2e t0->t7 = i * 10 ms. Attempts per message i:
# i <= 70% of N: s1 ok 1000 tokens; else s1 timeout (tokens null) + s2 ok 800.
gen() {
  python3 -I - "$C" "$@" <<'PY'
import json, sys
c, args = sys.argv[1], sys.argv[2:]
opt = {"--new": 1000, "--slow": 0, "--missing-t7": 0, "--dup": 0, "--local": 0}
for i in range(0, len(args), 2):
    opt[args[i]] = int(args[i + 1])
n = opt["--new"]
def row(path, t0, e2e_us):
    r = {"path": path, "outcome": "ok", "t0": t0}
    for h in range(1, 7):
        r[f"t{h}"] = t0 + h * 1000
    r["t7"] = t0 + e2e_us
    return r
base = [row("cloud", 10**9 + k * 10**8, 99 * 10**6) for k in range(5)]
code = [row("code", 5 * 10**9 + k * 10**8, 70 * 10**6) for k in range(3)]
new = []
for i in range(1, n + 1):
    r = row("cloud", 10**11 + i * 10**8, i * 10000)
    if i == opt["--slow"]:
        r["t7"] = r["t0"] + 61 * 10**6
    if i == opt["--missing-t7"]:
        r["t7"] = None
    new.append(r)
new.reverse()
json.dump(base, open(f"{c}/metric_before.json", "w"))
json.dump(base[:2] + new + code + base[2:], open(f"{c}/metric_after.json", "w"))
att = []
for i in range(1, n + 1):
    key = "{prefix}%06d" % i
    if i <= n * 7 // 10:
        att.append({"claim_key": key, "attempt_id": 1, "provider": "codex_cli", "model": "gpt-6-luna", "outcome": "ok", "ms": 2000, "queue_ms": 5, "tokens": 1000})
    else:
        att.append({"claim_key": key, "attempt_id": 1, "provider": "codex_cli", "model": "gpt-6-luna", "outcome": "timeout", "ms": 3000, "queue_ms": 5, "tokens": None})
        att.append({"claim_key": key, "attempt_id": 1, "provider": "claude_cli", "model": "Claude Haiku", "outcome": "ok", "ms": 1400, "queue_ms": 5, "tokens": 800})
    if i == opt["--dup"]:
        att.append({"claim_key": key, "attempt_id": 2, "provider": "claude_cli", "model": "Claude Haiku", "outcome": "ok", "ms": 1400, "queue_ms": 5, "tokens": 800})
    if i == opt["--local"]:
        att.append({"claim_key": key, "attempt_id": 1, "provider": "local_qwen", "model": "qwen", "outcome": "ok", "ms": 9000, "queue_ms": 5, "tokens": 500})
json.dump(att, open(f"{c}/attempts.json", "w"))
PY
}

# run_bench <args...>: run.sh with the fakes first on PATH and --evidence-dir
# $OUT; sets rc; stdout in $C/log, stderr in $C/err.
run_bench() {
  PATH="$C/bin:$PATH" bash "$script" --evidence-dir "$OUT" "$@" >"$C/log" 2>"$C/err"
  rc=$?
}
# use_base: point C, OUT and rc at the clean 1000-message live run of AT-NFR-1-a.
use_base() {
  C=$BASE_C OUT=$BASE_OUT rc=$BASE_RC
}
# run_live <args...>: a valid live run (fakes on PATH, no --fake).
run_live() { run_bench --plan-limits "$PL" --live --webhook-url "$WEBHOOK" --chat-jid "$CHAT" "$@"; }

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

# jf <file> <python expression>: evaluate against the JSON in <file> as d.
jf() {
  python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
sys.exit(0 if eval(sys.argv[2]) else 1)' "$1" "$2" 2>/dev/null
}
# cj / sj / hj <expr>: cost.json / summary.json / hops.json; sj has n = numbers.
cj() { jf "$OUT/cost.json" "$1"; }
sj() {
  python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
n = d["numbers"]
sys.exit(0 if eval(sys.argv[2]) else 1)' "$OUT/summary.json" "$1" 2>/dev/null
}
hj() { jf "$OUT/hops.json" "$1"; }
rc_is() { [[ $rc == "$1" ]]; }
rc_not0() { [[ $rc != 0 ]]; }
no_calls() { [[ ! -s $C/calls.log ]]; }
sends() { grep -c '^curl ' "$C/calls.log" || true; }
sends_is() { [[ $(sends) == "$1" ]]; }
flagged() { grep -q "flag Lakshmana (A25).*$1" "$C/log"; }

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    if [[ -n ${C:-} && -s $C/err ]]; then sed 's/^/  stderr: /' "$C/err" | head -n 5; fi
    if [[ -n ${C:-} && -s $C/log ]]; then grep '^c2b: FAIL ' "$C/log" | sed 's/^/  log: /' | head -n 5; fi
    failed=1
  fi
  errs=()
}

# ---- U3_12b_cost_estimate_arithmetic -----------------------------------------
setup
limits 1000000 1000000000
ipc=$(expect_ipc)
run_bench --plan-limits "$PL"
check "dry proceed exits 0" rc_is 0
check "input_per_call = ceil(1.5 * B / 3) = $ipc" cj "d['tokens']['input_per_call'] == $ipc"
check "margin 1.5, output_cap 80, ctx 2048" cj "d['tokens']['margin'] == 1.5 and d['tokens']['output_cap'] == 80 and d['tokens']['bytes']['ctx_allowance'] == 2048"
check "calls 1000, fall_through upper bound" cj "d['calls'] == 1000 and d['fall_through'] == 'every call pays s1 and s2 (upper bound)'"
check "usage: every call pays s1 and s2" cj "[(u['step'], u['est_calls'], u['est_tokens']) for u in d['usage']] == [('s1', 1000, 1000 * ($ipc + 80)), ('s2', 1000, 1000 * ($ipc + 80))]"
check "actual usage null before the run" cj "all(u['actual_calls'] is None and u['actual_tokens'] is None for u in d['usage'])"
check "total_usd and limit_usd present and null" cj "'total_usd' in d and d['total_usd'] is None and 'limit_usd' in d and d['limit_usd'] is None"
check "status proceed, reason null" cj "d['status'] == 'proceed' and d['reason'] is None"
check "unit, generated_at UTC" cj "d['unit'] == 'U3.12b' and d['generated_at'].endswith('Z')"
check "models copied from the plan" cj "[(m['step'], m['provider'], m['model'], m['limit_calls_per_window'], m['source'], m['read_on']) for m in d['models']] == [('s1', 'codex_cli', 'gpt-6-luna', 1000000, 'https://example.test/plan-limits', '2026-12-01'), ('s2', 'claude_cli', 'Claude Haiku', 1000000, 'https://example.test/plan-limits', '2026-12-01')]"
python3 -I -c 'import json; print(json.dumps({"input": {"text": "x" * 5000, "sender": "+91 90000 20001"}}))' >"$C/msgs.jsonl"
ipc_long=$(expect_ipc "$C/msgs.jsonl")
run_bench --plan-limits "$PL" --fake --messages "$C/msgs.jsonl" --n 1200
check "longest message counts: input_per_call = $ipc_long" cj "d['tokens']['input_per_call'] == $ipc_long and d['tokens']['bytes']['longest_message'] == 5000"
check "--n 1200 plans 1200 calls" cj "d['calls'] == 1200 and d['usage'][0]['est_calls'] == 1200"
run_bench --plan-limits "$PL" --messages "$C/msgs.jsonl"
check "--messages without --fake is a usage error" rc_is 2
check "no call made" no_calls
finish U3_12b_cost_estimate_arithmetic

# ---- U3_12b_gate_proceed_at_limit ---------------------------------------------
setup
limits 1000 $((1000 * (ipc + 80)))
run_bench --plan-limits "$PL"
check "exit 0" rc_is 0
check "estimate exactly on both limits proceeds" cj "d['status'] == 'proceed' and d['reason'] is None"
check "dry summary: pass false, flag null" sj "d['mode'] == 'dry' and d['pass'] is False and d['flag'] is None"
check "no call made" no_calls
finish U3_12b_gate_proceed_at_limit

# ---- U3_12b_gate_stop_over_limit ------------------------------------------------
for case in "1000 $((1000 * (ipc + 80) - 1))" "999 $((1000 * (ipc + 80)))"; do
  setup
  limits $case
  run_bench --plan-limits "$PL"
  check "[$case] exit non-zero" rc_not0
  check "[$case] status stop, reason over_limit" cj "d['status'] == 'stop' and d['reason'] == 'over_limit'"
  check "[$case] flag line names over_limit" flagged over_limit
  check "[$case] summary flag" sj "d['flag'] is not None and 'flag Lakshmana (A25)' in d['flag'] and 'over_limit' in d['flag'] and d['pass'] is False"
  run_live
  check "[$case] --live: exit non-zero" rc_not0
  check "[$case] --live: flag line names over_limit" flagged over_limit
  check "[$case] no call made" no_calls
done
finish U3_12b_gate_stop_over_limit

# ---- U3_12b_gate_stop_missing_plan_limit ----------------------------------------
setup
run_bench
check "shipped plan-limits.json: exit non-zero" rc_not0
check "shipped: stop / missing" cj "d['status'] == 'stop' and d['reason'] == 'missing'"
check "shipped: flag line names missing" flagged missing
for o in s1.limit_calls_per_window=null 's2.limit_tokens_per_window="many"' s1.window_hours=DROP s2.limit_calls_per_window=true s1.window_hours=0 s2.model='""'; do
  setup
  limits 1000000 1000000000 "$o"
  run_live
  check "[$o] exit non-zero" rc_not0
  check "[$o] stop / missing" cj "d['status'] == 'stop' and d['reason'] == 'missing'"
  check "[$o] flag line names missing" flagged missing
  check "[$o] no call made" no_calls
done
setup
run_bench --plan-limits "$C/nope.json"
check "plan-limits file absent: stop / missing" cj "d['status'] == 'stop' and d['reason'] == 'missing' and d['models'] == []"
echo '{not json' >"$PL"
run_bench --plan-limits "$PL"
check "plan-limits file unparseable: stop / missing" cj "d['status'] == 'stop' and d['reason'] == 'missing'"
check "no call made" no_calls
finish U3_12b_gate_stop_missing_plan_limit

# ---- U3_12b_gate_stop_missing_cost_json -----------------------------------------
# The read-back seam: --fake --cost-json <file> makes the gate read <file>.
cost_case() {
  # cost_case <label> <reason> <python that edits d or writes the file>
  setup
  gen
  limits 1000000 1000000000
  run_bench --plan-limits "$PL"
  cp "$OUT/cost.json" "$C/good.json"
  python3 -I -c '
import json, sys
p = sys.argv[1]
d = json.load(open(p))
exec(sys.argv[2])
if d is not None:
    json.dump(d, open(p, "w"))' "$C/good.json" "$3"
  run_bench --plan-limits "$PL" --fake --live --webhook-url "$WEBHOOK" --chat-jid "$CHAT" --cost-json "$C/good.json"
  check "[$1] exit non-zero" rc_not0
  check "[$1] flag line names $2" flagged "$2"
  check "[$1] summary flag names $2" sj "'flag Lakshmana (A25)' in d['flag'] and '$2' in d['flag'] and d['pass'] is False"
  check "[$1] no call made" no_calls
}
cost_case "file missing" cost_json_missing 'import os; os.remove(p); d = None'
cost_case "file unparseable" cost_json_invalid 'open(p, "w").write("{\"unit\": "); d = None'
cost_case "status left out" cost_json_incomplete 'del d["status"]'
cost_case "tokens.output_cap left out" cost_json_incomplete 'del d["tokens"]["output_cap"]'
cost_case "calls 999" calls_mismatch 'd["calls"] = 999'
cost_case "model changed" models_mismatch 'd["models"][1]["model"] = "Claude Opus"'
cost_case "usage over the limit" over_limit 'd["usage"][0]["est_tokens"] = 10**12'
setup
limits 1000000 1000000000
run_bench --plan-limits "$PL" --cost-json "$C/x.json"
check "--cost-json without --fake is a usage error" rc_is 2
finish U3_12b_gate_stop_missing_cost_json

# ---- U3_12b_gate_stop_price_no_source ---------------------------------------------
for o in s1.source=null s2.source=DROP 's1.source="plan page"' 's2.source=""'; do
  setup
  limits 1000000 1000000000 "$o"
  run_live
  check "[$o] exit non-zero" rc_not0
  check "[$o] stop / missing" cj "d['status'] == 'stop' and d['reason'] == 'missing'"
  check "[$o] flag line names missing" flagged missing
  check "[$o] no call made" no_calls
done
finish U3_12b_gate_stop_price_no_source

# ---- U3_12b_gate_stop_price_no_date -----------------------------------------------
for o in s2.read_on=null s1.read_on=DROP 's1.read_on="2026-13-01"' 's2.read_on="01-12-2026"' 's1.read_on=20261201'; do
  setup
  limits 1000000 1000000000 "$o"
  run_live
  check "[$o] exit non-zero" rc_not0
  check "[$o] stop / missing" cj "d['status'] == 'stop' and d['reason'] == 'missing'"
  check "[$o] flag line names missing" flagged missing
  check "[$o] no call made" no_calls
done
finish U3_12b_gate_stop_price_no_date

# ---- U3_12b_no_paid_call_without_live ---------------------------------------------
setup
gen
limits 1000000 1000000000
run_bench --plan-limits "$PL" --webhook-url "$WEBHOOK" --chat-jid "$CHAT"
check "proceed without --live: exit 0 (dry run)" rc_is 0
check "dry run line" grep -q 'dry run' "$C/log"
check "summary mode dry, pass false" sj "d['mode'] == 'dry' and d['pass'] is False"
check "no call made" no_calls
run_bench --plan-limits "$PL" --fake --webhook-url "$WEBHOOK" --chat-jid "$CHAT"
check "--fake without --live: exit 0" rc_is 0
check "--fake without --live: no call made" no_calls
check "--fake without --live: no hops.json" test ! -e "$OUT/hops.json"
finish U3_12b_no_paid_call_without_live

# ---- U3_12b_no_call_on_any_stop ---------------------------------------------------
# One run per stop reason; the fake call log must stay empty each time.
stops=(
  "shipped|"
  "over_limit|limits 1000 1"
  "no source|limits 1000000 1000000000 s1.source=null"
  "no date|limits 1000000 1000000000 s2.read_on=null"
  "non-numeric|limits 1000000 1000000000 s1.limit_calls_per_window=\"x\""
)
for s in "${stops[@]}"; do
  setup
  gen
  label=${s%%|*}
  cmd=${s#*|}
  if [[ -n $cmd ]]; then
    $cmd
    run_live
  else
    run_bench --live --webhook-url "$WEBHOOK" --chat-jid "$CHAT"
  fi
  check "[$label] exit non-zero" rc_not0
  check "[$label] no curl, psql or docker call" no_calls
  check "[$label] no hops.json" test ! -e "$OUT/hops.json"
done
setup
limits 1000000 1000000000
run_live --n 999
check "--live --n 999 refused (usage error)" rc_is 2
check "--live --n 999: no call made" no_calls
run_bench --plan-limits "$PL" --live --chat-jid "$CHAT"
check "--live without --webhook-url refused" rc_is 2
check "--live without --webhook-url: no call made" no_calls
finish U3_12b_no_call_on_any_stop

# ---- U3_12b_live_stops_at_planned_count -------------------------------------------
setup
gen
limits 1000000 1000000000
printf '%s\n' 5 500 >"$C/curl.fail"
run_bench --plan-limits "$PL" --fake --live --webhook-url "$WEBHOOK" --chat-jid "$CHAT"
check "exactly 1000 sends" sends_is 1000
check "every message id sent once (no retry)" bash -c '[[ $(grep "^curl " "$1" | grep -o "\"id\": \"c2b-[0-9a-z-]*\"" | sort -u | wc -l) == 1000 ]]' _ "$C/calls.log"
check "all sends POST to the webhook" bash -c '[[ $(grep "^curl " "$1" | grep -c -- "-X POST .*http://127.0.0.1:1/webhook$") == 1000 ]]' _ "$C/calls.log"
check "the two failed sends are counted, not retried" sj "n['sent'] == 1000 and n['send_failed'] == 2"
check "failed sends fail the gate" sj "any('send failed' in f for f in n['failures'])"
check "fake mode: pass false" sj "d['mode'] == 'fake' and d['pass'] is False"
finish U3_12b_live_stops_at_planned_count

# ---- U3_12b_wall_cap ----------------------------------------------------------------
setup
gen
limits 1000000 1000000000
echo 0.4 >"$C/curl.sleep"
start=$SECONDS
run_live --wall-cap-s 1
check "exit non-zero" rc_not0
check "stopped well before 1000 sends" bash -c '(( $(grep -c "^curl " "$1") < 10 ))' _ "$C/calls.log"
check "returned within 15 s" [ $((SECONDS - start)) -lt 15 ]
check "failure: cap exceeded" sj "d['pass'] is False and any('cap exceeded' in f for f in n['failures'])"
run_live --wall-cap-s 3601
check "--wall-cap-s above 1 h is a usage error" rc_is 2
finish U3_12b_wall_cap

# ---- U3_12b_keys_never_printed --------------------------------------------------------
keys_case() {
  OPENAI_API_KEY=sentinel-openai-0001 ANTHROPIC_API_KEY=sentinel-anthropic-0002 \
    PGPASSWORD=sentinel-pg-0003 BRIDGE_TOKEN=sentinel-token-0004 "$@"
}
setup
gen
limits 1000000 1000000000
keys_case run_bench --plan-limits "$PL" --fake --live --webhook-url "$WEBHOOK" --chat-jid "$CHAT" --cost-json "$C/none.json"
cp "$C/log" "$C/log.stop"
keys_case run_bench --help
cp "$C/log" "$C/log.help"
keys_case run_live
check "the live fake run reached the DB" grep -q '^psql ' "$C/calls.log"
check "no sentinel in stdout, stderr, cost.json, summary.json, hops.json" bash -c '! grep -rq "sentinel-" "$1/log" "$1/log.stop" "$1/log.help" "$1/err" "$1/out"' _ "$C"
check "curl and docker get no key, token or PG* variable" bash -c '! grep -qE "^ENV-LEAK (curl|docker)" "$1"' _ "$C/calls.log"
check "psql gets no key or token variable" bash -c '! grep -q "^ENV-LEAK psql" "$1"' _ "$C/calls.log"
check "the bench reads no variable by name and no secret file" bash -c '! grep -nE "getenv|environ\.get|environ\[|PGPASSWORD|secrets/" "$1"/run.sh "$1"/c2b.py' _ "$here"
finish U3_12b_keys_never_printed

# ---- AT-NFR-1-a: nearest-rank percentiles from the fixture timings -----------------------
# New cloud rows have e2e i * 10 ms, i = 1..1000: rank ceil(q * 1000) gives
# p50 5000, p95 9500, p99 9900 ms. Baseline rows (99 s) are not this run's.
setup
gen
limits 1000000 1000000000
run_live
# This clean run is reused by AT-NFR-7-a, AT-FR-13-a and the summary case.
BASE_C=$C BASE_OUT=$OUT BASE_RC=$rc
check "exit 0" rc_is 0
check "n 1000 (baseline rows excluded)" sj "n['n'] == 1000"
check "p50 5000, p95 9500, p99 9900 ms" sj "(n['p50_ms'], n['p95_ms'], n['p99_ms']) == (5000, 9500, 9900)"
check "p99 non-indicative at n = 1000" sj "n['p99_indicative'] is False"
check "hops.json: seven hops and t0_t7" hj "sorted(d['hops']) == sorted(['t0_t1', 't1_t2', 't2_t3', 't3_t4', 't4_t5', 't5_t6', 't6_t7', 't0_t7'])"
check "hops.json: t0_t1 1 ms everywhere" hj "d['hops']['t0_t1']['n'] == 1000 and d['hops']['t0_t1']['p50_ms'] == 1 and d['hops']['t0_t1']['max_ms'] == 1"
check "hops.json: t0_t7 matches summary" hj "(d['hops']['t0_t7']['p50_ms'], d['hops']['t0_t7']['p99_ms']) == (5000, 9900)"
check "hops.json: histogram counts sum to n" hj "all(sum(b['count'] for b in h['histogram']) == h['n'] for h in d['hops'].values())"
check "hops.json: cross-host hops marked" hj "d['hops']['t1_t2']['cross_host'] and d['hops']['t6_t7']['cross_host'] and not d['hops']['t0_t1']['cross_host']"
setup
gen --new 1200
limits 1000000 1000000000
run_live --n 1200
check "n 1200: p50 6000, p95 11400, p99 11880" sj "(n['n'], n['p50_ms'], n['p95_ms'], n['p99_ms']) == (1200, 6000, 11400, 11880)"
finish AT-NFR-1-a

# ---- AT-NFR-7-a: actual usage next to the estimate --------------------------------------
use_base
check "cost.json usage: actual next to estimate" cj "[(u['step'], u['est_calls'], u['actual_calls'], u['actual_tokens']) for u in d['usage']] == [('s1', 1000, 1000, 700000), ('s2', 1000, 300, 240000)]"
check "cost.json: estimate kept" cj "d['usage'][0]['est_tokens'] == 1000 * ($ipc + 80) and d['status'] == 'proceed'"
check "cost.json: s1 attempts with null tokens counted" cj "d['usage'][0]['tokens_unknown'] == 300 and d['usage'][1]['tokens_unknown'] == 0"
check "summary actual_tokens 940000" sj "n['actual_tokens'] == 940000"
check "summary usage mirrors cost.json" sj "[(u['step'], u['est_tokens'], u['actual_tokens']) for u in n['usage']] == [('s1', 1000 * ($ipc + 80), 700000), ('s2', 1000 * ($ipc + 80), 240000)]"
check "no money figure: est/actual cost null" sj "n['est_cost_usd'] is None and n['actual_cost_usd'] is None"
finish AT-NFR-7-a

# ---- AT-FR-13-a: cloud rows only, providers reported, §4 violations fail -----------------
use_base
check "clean live run: exit 0, pass true" sj "d['pass'] is True and d['mode'] == 'live' and n['failures'] == []"
check "SQL filters path = 'cloud'" grep -q "path = 'cloud'" "$C/calls.log"
check "code-path rows (70 s) not counted" sj "n['n'] == 1000 and n['checks']['reply_le_60s'] is True"
check "s1 / s2 providers and models reported" sj "[(p['provider'], p['model'], p['attempts']) for p in n['providers']] == [('claude_cli', 'Claude Haiku', 300), ('codex_cli', 'gpt-6-luna', 1000)]"
check "no dial of the local model (Qwen off)" bash -c '! grep -qE "18091|toolaah-qwen" "$1"' _ "$C/calls.log"
check "image digests from docker" sj "d['image_digests'] == ['toolaah-ai-adapter:dev@sha256:' + 'b' * 64, 'toolaah-core:dev@sha256:' + 'b' * 64]"
for v in "--slow 17|reply_le_60s|reply over 60 s" "--missing-t7 3|reply_le_60s|no reply" "--dup 9|one_committed_attempt|more than one committed attempt" "--local 4|no_local_step|local step"; do
  IFS='|' read -r g key msg <<<"$v"
  setup
  # shellcheck disable=SC2086
  gen $g
  limits 1000000 1000000000
  run_live
  check "[$g] exit non-zero" rc_not0
  check "[$g] pass false" sj "d['pass'] is False"
  check "[$g] checks.$key false" sj "n['checks']['$key'] is False"
  check "[$g] failure: $msg" sj "any('$msg' in f for f in n['failures'])"
done
finish AT-FR-13-a

# ---- U3_12b_evidence_summary_json_complete ----------------------------------------------
KEYS="['commit', 'flag', 'image_digests', 'mode', 'numbers', 'pass', 'unit']"
NUM="['n', 'p50_ms', 'p95_ms', 'p99_ms', 'p99_indicative', 'wall_s', 'runner_max_rss_mb', 'est_cost_usd', 'actual_cost_usd', 'actual_tokens']"
shape() {
  # shape <label>: every R9 key with the right type.
  check "[$1] exactly the R9 top-level keys" sj "sorted(d) == $KEYS"
  check "[$1] unit, commit HEAD, digests list, pass bool" sj "d['unit'] == 'U3.12b' and d['commit'] == '$(git -C "$here" rev-parse HEAD)' and isinstance(d['image_digests'], list) and isinstance(d['pass'], bool)"
  check "[$1] flag string or null" sj "d['flag'] is None or isinstance(d['flag'], str)"
  check "[$1] numbers has every R9 key" sj "all(k in n for k in $NUM)"
  check "[$1] numeric keys are numbers or null" sj "all(n[k] is None or (isinstance(n[k], (int, float)) and not isinstance(n[k], bool)) for k in $NUM if k != 'p99_indicative')"
  check "[$1] p99_indicative bool or null" sj "n['p99_indicative'] is None or isinstance(n['p99_indicative'], bool)"
  check "[$1] wall_s and runner_max_rss_mb measured" sj "n['wall_s'] >= 0 and 0 < n['runner_max_rss_mb'] <= 512"
}
setup
run_bench
shape "dry, stop"
check "[dry, stop] mode dry, pass false, flag set, run numbers null" sj "d['mode'] == 'dry' and d['pass'] is False and 'flag Lakshmana (A25)' in d['flag'] and n['n'] is None and n['actual_tokens'] is None"
setup
limits 1000000 1000000000
run_bench --plan-limits "$PL"
shape "dry, proceed"
check "[dry, proceed] pass false, flag null" sj "d['mode'] == 'dry' and d['pass'] is False and d['flag'] is None and d['image_digests'] == []"
setup
gen
limits 1000000 1000000000
run_bench --plan-limits "$PL" --fake --live --webhook-url "$WEBHOOK" --chat-jid "$CHAT"
shape fake
check "[fake] exit 0, pass false although every gate holds" sj "d['mode'] == 'fake' and d['pass'] is False and n['failures'] == [] and n['n'] == 1000"
check "[fake] exit 0" rc_is 0
use_base
shape live
check "[live] pass true" sj "d['mode'] == 'live' and d['pass'] is True and d['flag'] is None"
check "no temp file left in the evidence dir" bash -c '[[ $(ls -A "$1" | tr "\n" " ") == "cost.json hops.json summary.json " ]]' _ "$OUT"
finish U3_12b_evidence_summary_json_complete

# ---- U3_12b_help ------------------------------------------------------------------------
C=''
help=$(bash "$script" --help 2>&1)
rc=$?
check "exit 0" rc_is 0
for flag in --n --plan-limits --evidence-dir --live --fake --webhook-url --chat-jid --wall-cap-s --cost-json --messages; do
  check "usage names $flag" grep -q -- "$flag" <<<"$help"
done
check "usage states the A25 flag" grep -q 'flag Lakshmana (A25)' <<<"$help"
finish U3_12b_help

exit "$failed"
