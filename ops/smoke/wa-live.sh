#!/usr/bin/env bash
# wa-bridge <-> core live smoke (U2.12, M31; 04-lld/02-w2-wiring.md §4). Test name: wa_bridge_core_live_smoke.
#
# Injects one code-path booking message through the GOWA stub (the stub POSTs it to the bridge
# webhook, as GOWA does), then checks the stub recorded the bridge's 👀 reaction and the reply,
# with the reply within --budget-ms of the stub's t0 (NFR-1 code path).
#
# Usage: bash ops/smoke/wa-live.sh [--core-url URL] [--gowa-url URL] [--chat JID] [--text TEXT]
#                                  [--budget-ms N] [--log FILE]
#   --core-url   core base URL, checked with GET /readyz   (default http://127.0.0.1:18080)
#   --gowa-url   toolaah-gowa-stub base URL                (default http://127.0.0.1:18083)
#   --chat       chat JID of the injected message          (default 919800000001@s.whatsapp.net)
#   --text       message text, a code-path booking         (default "b 10 kg 7500")
#   --budget-ms  t0 -> reply limit in ms                   (default 6000)
#   --log        log file                                  (default evidence/U2.12/smoke-linux.log)
#
# Sends go only to the GOWA stub: the script uses its /test/* control routes, which a real GOWA
# does not have, so no real WhatsApp chat is reached unless such a target is passed on purpose.
# Reads no environment variables and no secret file. Needs curl and node on PATH.
# Prints "wa_bridge_core_live_smoke: PASS" or "wa_bridge_core_live_smoke: FAIL <reason>";
# exits 0 only on PASS.
set -uo pipefail

CORE_URL=http://127.0.0.1:18080
GOWA_URL=http://127.0.0.1:18083
CHAT=919800000001@s.whatsapp.net
TEXT='b 10 kg 7500'
BUDGET_MS=6000
LOG=evidence/U2.12/smoke-linux.log

usage() {
  echo "usage: $0 [--core-url URL] [--gowa-url URL] [--chat JID] [--text TEXT] [--budget-ms N] [--log FILE]" >&2
  exit 2
}
while [[ $# -gt 0 ]]; do
  [[ $# -ge 2 ]] || usage
  case $1 in
    --core-url) CORE_URL=$2 ;;
    --gowa-url) GOWA_URL=$2 ;;
    --chat) CHAT=$2 ;;
    --text) TEXT=$2 ;;
    --budget-ms) BUDGET_MS=$2 ;;
    --log) LOG=$2 ;;
    *) usage ;;
  esac
  shift 2
done
[[ $BUDGET_MS =~ ^[0-9]+$ ]] || usage

mkdir -p "$(dirname "$LOG")"
: >"$LOG"
log() { printf '%s\n' "$*" >>"$LOG"; }
finish() {
  local line="wa_bridge_core_live_smoke: $1"
  log "$line"
  echo "$line"
  [[ $1 == PASS ]]
  exit $?
}

log "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
log "os: $(uname -srm)"
log "core: $CORE_URL  gowa-stub: $GOWA_URL  budget_ms: $BUDGET_MS"

# 1 Stack up?
for probe in "$CORE_URL/readyz" "$GOWA_URL/healthz"; do
  code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 3 "$probe")
  log "GET $probe -> $code"
  [[ $code == 200 ]] || finish "FAIL stack not up: $probe answered ${code/000/no connection}"
done

# 2 Inject one message through the stub.
curl -s -o /dev/null --max-time 3 -X POST "$GOWA_URL/test/reset"
MSG_ID="SMOKE$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n' | tr a-f A-F)"
payload=$(node -e 'const [id, chat, text] = process.argv.slice(1);
  process.stdout.write(JSON.stringify({ payload: { chat_id: chat, sender_id: chat,
    timestamp: new Date().toISOString().replace(/\.\d+Z$/, "Z"), message: { id, text } } }));' "$MSG_ID" "$CHAT" "$TEXT")
inject=$(curl -s --max-time 10 -X POST -H 'content-type: application/json' -d "$payload" "$GOWA_URL/test/webhook")
log "POST /test/webhook msg_id=$MSG_ID -> $inject"
read -r bridge_status t0 < <(node -e 'try { const r = JSON.parse(process.argv[1]);
  console.log(`${r.bridge_status ?? "none"} ${r.t0 ?? "none"}`); } catch { console.log("none none"); }' "$inject")
[[ $bridge_status == 200 ]] || finish "FAIL webhook not accepted by the bridge (bridge_status=$bridge_status)"

# 3 Wait for 👀 and the reply, up to the budget plus 1 s of polling slack.
verdict=
for _ in $(seq 1 $(((BUDGET_MS + 1000) / 250))); do
  sends=$(curl -s --max-time 3 "$GOWA_URL/test/sends")
  verdict=$(node -e 'const [raw, id, t0, budget] = process.argv.slice(1);
    let s; try { s = JSON.parse(raw); } catch { console.log("WAIT sends not readable"); process.exit(); }
    const eyes = s.find((r) => r.kind === "reaction" && r.fields.message_id === id && r.fields.emoji === "\u{1F440}");
    const reply = s.find((r) => r.kind === "text" && r.fields.reply_message_id === id);
    if (!eyes || !reply) { console.log(`WAIT eyes=${!!eyes} reply=${!!reply}`); process.exit(); }
    const ms = Date.parse(reply.received_at) - Date.parse(t0);
    console.log(ms <= Number(budget) ? `PASS reply_ms=${ms}` : `FAIL reply after ${ms} ms > ${budget} ms`);' \
    "$sends" "$MSG_ID" "$t0" "$BUDGET_MS")
  [[ $verdict == WAIT* ]] || break
  sleep 0.25
done
log "GET /test/sends -> $sends"
log "check: $verdict"
case $verdict in
  PASS*) finish PASS ;;
  FAIL*) finish "${verdict}" ;;
  *) finish "FAIL no 👀 and reply within ${BUDGET_MS} ms (${verdict#WAIT })" ;;
esac
