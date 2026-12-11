#!/usr/bin/env bash
# AI chain smoke on the PC (U2.13, M29): 04-lld/02-w2-wiring.md §5.
#
# Calls the adapter's POST /v1/extract (contracts/openapi/paths/extract.yaml) from the host and
# checks chain order (openai:gpt-6-luna -> claude:haiku -> local), the cloud window (5.45 s,
# s1 <= 3 s, s2 = rest >= 1 s), the local deadline, permits (cloud 2 / local 1) and the attempt_id
# fence. Cases a-f match ops/smoke/ai-chain.ps1 and toolaah-ai-adapter/tests/smoke_chain.rs.
#
# Usage: bash ops/smoke/ai-chain.sh [--config <file>]
# The host-reachable adapter URL is [ai_adapter] url in <file>, else in ai-chain.toml next to this
# script when that file exists, else http://localhost:8080 (ADR-014). deploy/site/pc/site.toml
# holds the in-Compose URL and is not read. Reads no environment variables. Never opens a secret
# file: the adapter reads its own keys. Inputs are fixed synthetic samples. Writes one CSV row of
# metadata per call (no prompt or response bodies) to evidence/U2.13/calls-linux.csv, overwritten
# each run.
#
# Prints one "PASS <case>" or "FAIL <case>: <reason>" line per check. Exit 0 when all pass, 1 when
# any fails, 2 on bad arguments or a missing --config file. When GET <url>/healthz gives no 200
# within 2 s, prints one "SKIP U2.13 ai-chain smoke: <reason>" line and exits 0.
# Needs bash, curl and python3 (run as python3 -I); jq is not used.
set -uo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CONFIG="$HERE/ai-chain.toml"
DEFAULT_URL="http://localhost:8080"
CSV="$ROOT/evidence/U2.13/calls-linux.csv"

if [[ $# -eq 2 && "$1" == "--config" ]]; then
  CONFIG="$2"
  if [[ ! -f "$CONFIG" ]]; then
    echo "ai-chain.sh: config $CONFIG not found" >&2
    exit 2
  fi
elif [[ $# -ne 0 ]]; then
  echo "usage: bash ops/smoke/ai-chain.sh [--config <file>]" >&2
  exit 2
fi

CLOUD_WINDOW_MS=5450
TASK_MS=20000
RESERVE_MS=2150
PROMPT_VER="v1"
SCHEMA_VER="v1"
DEFAULT_CHAIN='[{"provider":"openai:gpt-6-luna","cap_ms":3000},{"provider":"claude:haiku","cap_ms":null},{"provider":"local","cap_ms":null}]'
FALL_CHAIN='[{"provider":"openai:gpt-6-luna","cap_ms":1},{"provider":"claude:haiku","cap_ms":null},{"provider":"local","cap_ms":null}]'
LOCAL_CHAIN='[{"provider":"local","cap_ms":null}]'

skip() {
  echo "SKIP U2.13 ai-chain smoke: $1"
  exit 0
}

URL=""
if [[ -f "$CONFIG" ]]; then
  URL="$(awk '
    /^[[:space:]]*\[/ { sec = $0; gsub(/[[:space:]]/, "", sec); next }
    sec == "[ai_adapter]" && $1 == "url" { sub(/^[^=]*=[[:space:]]*/, ""); gsub(/"/, ""); sub(/[[:space:]]+$/, ""); print; exit }
  ' "$CONFIG" | tr -d '\r')"
fi
URL="${URL:-$DEFAULT_URL}"
URL="${URL%/}"
code="$(curl -s -o /dev/null -m 2 -w '%{http_code}' "$URL/healthz")"
if [[ "$code" != "200" ]]; then
  skip "GET $URL/healthz gave no 200 within 2 s (HTTP ${code:-none})"
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
FAILS=0
SEQ=0
RUN_START="$(date +%s%3N)"

# Python helpers (python3 -I): build a request, write a CSV row, run the checks.
read -r -d '' PY <<'EOF'
import json, sys

LUNA, HAIKU, LOCAL = "openai:gpt-6-luna", "claude:haiku", "local"
CHAIN = [LUNA, HAIKU, LOCAL]
INPUTS = {
    "wa_intent": {"text": "SMOKE 1 PETI 100000"},
    "doc_extract": {"text": "SMOKE INVOICE 0001 ITEM PETI QTY 1 RATE 100000"},
    "allot_extract": {"text": "SMOKE ALLOTMENT 0001 PETI 1 LOT A"},
}

def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)

def attempts(resp):
    return [(a.get("provider", ""), a.get("outcome", ""), int(a.get("ms", -1))) for a in resp.get("attempts") or []]

def text(resp):
    return "|".join(f"{p}:{o}:{ms}" for p, o, ms in attempts(resp))

def cmd_req(job, chain, key, attempt, cw, ld, pver, sver):
    print(json.dumps({
        "job": job, "prompt_ver": pver, "schema_ver": sver, "input": INPUTS[job], "ctx": {},
        "chain": json.loads(chain), "claim_key": key, "attempt_id": int(attempt),
        "cloud_window_ms": int(cw), "local_deadline_ms": int(ld),
    }, separators=(",", ":")))

def cmd_row(case, req_path, resp_path, csv_path):
    req, resp = load(req_path), load(resp_path)
    cols = [case, req["job"], req["claim_key"], str(req["attempt_id"]), str(resp.get("status") or ""),
            str(resp.get("provider") or ""), str(resp.get("model") or ""), str(resp.get("latency_ms", "")),
            str(resp.get("queue_ms", "")), text(resp)]
    with open(csv_path, "a", encoding="utf-8", newline="") as f:
        f.write(",".join(c.replace(",", ";") for c in cols) + "\n")

def timing(req, resp, wall):
    cw, ld = req["cloud_window_ms"], req["local_deadline_ms"]
    att = attempts(resp)
    cloud = sum(ms for p, o, ms in att if p != LOCAL and o != "skipped")
    if cloud > cw + 50:
        return f"cloud ms {cloud} over window {cw} + 50"
    s1 = next((ms for p, o, ms in att if p == LUNA), 0)
    if s1 > 3050:
        return f"{LUNA} ms {s1} over 3050"
    if any(p == HAIKU and o != "skipped" for p, o, ms in att) and cw - s1 < 1000:
        return f"{HAIKU} ran with {cw - s1} ms left"
    for p, o, ms in att:
        if p == LOCAL and o != "skipped" and ms > ld + 50:
            return f"local ms {ms} over deadline {ld} + 50"
    if wall > cw + ld + 200:
        return f"wall {wall} ms over {cw + ld + 200}"
    return None

def cmd_check(case, kind, req_path, resp_path, wall):
    req, resp = load(req_path), load(resp_path)
    att = attempts(resp)
    pairs = [(p, o) for p, o, ms in att]
    why = None
    if kind == "default":
        if resp.get("status") != "ok":
            why = f"status {resp.get('status')}"
        elif resp.get("json") is None:
            why = "json is null"
        elif resp.get("provider") == "mock":
            why = "provider is mock"
        elif not att or len(att) > 3 or [p for p, o in pairs] != CHAIN[:len(att)]:
            why = f"attempts not an in-order chain prefix: {text(resp)}"
    elif kind == "fall":
        if pairs[:2] != [(LUNA, "timeout"), (HAIKU, "ok")]:
            why = f"attempts {text(resp)}"
    elif kind == "local":
        if pairs != [(LUNA, "skipped"), (HAIKU, "skipped"), (LOCAL, "ok")]:
            why = f"attempts {text(resp)}"
    elif kind == "cloudbusy":
        if not any(p != LOCAL and o == "busy" for p, o in pairs):
            why = f"3rd call has no busy cloud attempt: {text(resp)}"
    elif kind == "localbusy":
        if (LOCAL, "busy") not in pairs:
            why = f"2nd call local not busy: {text(resp)}"
    elif kind == "fenced":
        if not any(o == "fenced" for p, o in pairs):
            why = f"no fenced attempt: {text(resp)}"
        elif resp.get("status") == "ok":
            why = "fenced call gave status ok"
    if why is None and kind != "fenced":
        why = timing(req, resp, int(wall))
    print(f"FAIL {case}: {why}" if why else f"PASS {case}")

cmd = sys.argv[1]
{"req": cmd_req, "row": cmd_row, "check": cmd_check}[cmd](*sys.argv[2:])
EOF

py() { python3 -I -c "$PY" "$@"; }
now_ms() { date +%s%3N; }
local_deadline() {
  local left=$(($1 + TASK_MS - $(now_ms) - RESERVE_MS))
  ((left > 12000)) && left=12000
  ((left < 0)) && left=0
  echo "$left"
}

# build <job> <chain> <claim_key> <attempt_id> <cloud_window_ms> <local_deadline_ms>: new call id
build() {
  SEQ=$((SEQ + 1))
  py req "$1" "$2" "$3" "$4" "$5" "$6" "$PROMPT_VER" "$SCHEMA_VER" >"$WORK/$SEQ.req"
  ID=$SEQ
}

# post <id>: POST the request, keep the body, the HTTP code and the client wall time.
post() {
  local t0 t1
  t0="$(now_ms)"
  curl -s -m 30 -o "$WORK/$1.resp" -w '%{http_code}' -H 'Content-Type: application/json' \
    --data-binary "@$WORK/$1.req" "$URL/v1/extract" >"$WORK/$1.code"
  t1="$(now_ms)"
  echo $((t1 - t0)) >"$WORK/$1.wall"
}

# finish <case> <id> <kind>: record the CSV row and run the checks for one call.
finish() {
  local code line
  code="$(cat "$WORK/$2.code")"
  if [[ "$code" != "200" ]] || ! python3 -I -c 'import json,sys; json.load(open(sys.argv[1]))' "$WORK/$2.resp" 2>/dev/null; then
    echo "FAIL $1: POST /v1/extract gave HTTP ${code:-none}"
    FAILS=$((FAILS + 1))
    return
  fi
  py row "$1" "$WORK/$2.req" "$WORK/$2.resp" "$CSV"
  line="$(py check "$1" "$3" "$WORK/$2.req" "$WORK/$2.resp" "$(cat "$WORK/$2.wall")")"
  echo "$line"
  [[ "$line" == PASS* ]] || FAILS=$((FAILS + 1))
}

key() { echo "smoke:u2.13:sh:$1:$(date +%s%N)"; }

mkdir -p "$(dirname "$CSV")"
echo "case,job,claim_key,attempt_id,status,provider,model,latency_ms,queue_ms,attempts" >"$CSV"

# (a) Jobs A, B, C once each with the default chain.
for job in wa_intent doc_extract allot_extract; do
  start="$(now_ms)"
  build "$job" "$DEFAULT_CHAIN" "$(key "a-$job")" 1 "$CLOUD_WINDOW_MS" "$(local_deadline "$start")"
  post "$ID"
  finish a "$ID" default
done

# (b) Fall-through (AT-FR-120-a): step 1 cap_ms 1.
start="$(now_ms)"
build wa_intent "$FALL_CHAIN" "$(key b)" 1 "$CLOUD_WINDOW_MS" "$(local_deadline "$start")"
post "$ID"
finish b "$ID" fall

# (c) Local path: cloud_window_ms 500 skips both cloud steps.
start="$(now_ms)"
build wa_intent "$DEFAULT_CHAIN" "$(key c)" 1 500 "$(local_deadline "$start")"
post "$ID"
finish c "$ID" local

# (d) Cloud permits: two calls, then a 3rd ~100 ms later with cloud_window_ms 1500.
start="$(now_ms)"
ld="$(local_deadline "$start")"
build wa_intent "$DEFAULT_CHAIN" "$(key d1)" 1 "$CLOUD_WINDOW_MS" "$ld"; d1=$ID
build wa_intent "$DEFAULT_CHAIN" "$(key d2)" 1 "$CLOUD_WINDOW_MS" "$ld"; d2=$ID
build wa_intent "$DEFAULT_CHAIN" "$(key d3)" 1 1500 "$ld"; d3=$ID
post "$d1" & post "$d2" &
sleep 0.1
post "$d3" &
wait
finish d "$d1" none
finish d "$d2" none
finish d "$d3" cloudbusy

# (e) Local permit: local-only chain, 2nd call ~100 ms later with local_deadline_ms 1500.
start="$(now_ms)"
build wa_intent "$LOCAL_CHAIN" "$(key e1)" 1 0 "$(local_deadline "$start")"; e1=$ID
build wa_intent "$LOCAL_CHAIN" "$(key e2)" 1 0 1500; e2=$ID
post "$e1" &
sleep 0.1
post "$e2" &
wait
finish e "$e1" none
finish e "$e2" localbusy

# (f) Fence: attempt_id 2 on claim_key K, then attempt_id 1 on K after it returns.
start="$(now_ms)"
k="$(key f)"
build wa_intent "$DEFAULT_CHAIN" "$k" 2 "$CLOUD_WINDOW_MS" "$(local_deadline "$start")"
post "$ID"
finish f "$ID" none
build wa_intent "$DEFAULT_CHAIN" "$k" 1 "$CLOUD_WINDOW_MS" "$(local_deadline "$start")"
post "$ID"
finish f "$ID" fenced

run_ms=$(($(now_ms) - RUN_START))
if ((run_ms <= 180000)); then
  echo "PASS run-time: ${run_ms} ms <= 180000"
else
  echo "FAIL run-time: ${run_ms} ms over 180000"
  FAILS=$((FAILS + 1))
fi

if ((FAILS > 0)); then
  echo "ai-chain smoke: $FAILS check(s) failed"
  exit 1
fi
echo "ai-chain smoke: all checks passed"
