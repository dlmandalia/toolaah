#!/usr/bin/env bash
# CR-154 evidence run (D-634): the bridge runtime in compose.test.yml --profile full.
# Makes the stack secrets, builds the four test images from this checkout, brings the stack up with
# --wait under its own project name, then checks acceptance criteria 5 to 10 of the spec: the
# bridge-token one-shot output, the stub POST /test/webhook bridge_status, the bridge queue.log
# marks for CR154A1 and no 401 inbound_failed, core /v1/wa/outbox without and with the bearer (status
# codes only), the clock and health routes, and that the token is in no evidence file. Then down -v.
#
# Run: bash evidence/CR-154/run.sh [worktree] 2>&1 | tee evidence/CR-154/stack.log
# The token is read only into a shell variable for the final grep and is never printed.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
PROJECT=toolaah-cr154
cd "$ROOT"

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }

echo "run: stack"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"

failed=0
check() { # check <label> <got> <want-regex>
  if [[ "$2" =~ $3 ]]; then echo "PASS $1"; else echo "FAIL $1 (got: $2)"; failed=1; fi
}
DC=(docker compose -p "$PROJECT" -f compose.test.yml --profile full)

echo
echo "## secrets (names only)"
echo "\$ bash tests/stack-secrets.sh"
bash tests/stack-secrets.sh

echo
echo "## build the test images from this checkout"
echo "\$ bash deploy/images/test/build.sh"
build_log=$(mktemp)
bash deploy/images/test/build.sh > "$build_log" 2>&1
rc=$?
grep -E '^== build|naming to|ERROR' "$build_log" | cut -c1-200
rm -f "$build_log"
echo "build exit: $rc"
[ "$rc" = 0 ] || failed=1

echo
echo "## criterion 5: up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
check "up --wait exits 0" "$up" '^0$'
echo "\$ ${DC[*]} ps -a"
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask
echo "\$ ${DC[*]} logs --no-color --no-log-prefix toolaah-bridge-token"
tok_log=$("${DC[@]}" logs --no-color --no-log-prefix toolaah-bridge-token 2>&1)
echo "$tok_log"
check "toolaah-bridge-token logs only created/kept" "$tok_log" '^bridge-token: (created|kept)$'

echo
echo "## criterion 6: stub POST /test/webhook with a mapper-shaped group message"
payload='{"payload":{"event":"message","chat_id":"120363000000000000@g.us","sender_id":"919800000001@s.whatsapp.net","timestamp":"2026-12-14T10:00:00Z","message":{"id":"CR154A1","text":"hi"}}}'
echo "\$ curl -s -X POST http://127.0.0.1:18083/test/webhook -H 'content-type: application/json' -d '$payload'"
resp=$(curl -s -X POST http://127.0.0.1:18083/test/webhook -H 'content-type: application/json' -d "$payload")
echo "$resp"
check "bridge_status 200" "$resp" '"bridge_status": ?200'

echo
echo "## criterion 7: queue.log marks for CR154A1 and no 401 inbound_failed"
for _ in $(seq 1 30); do
  q=$("${DC[@]}" exec -T toolaah-wa-bridge cat /var/lib/toolaah/waqueue/queue.log 2>&1)
  grep -q '"k":"S","msg_id":"CR154A1"' <<<"$q" && break
  sleep 1
done
echo "\$ ${DC[*]} exec -T toolaah-wa-bridge cat /var/lib/toolaah/waqueue/queue.log"
echo "$q" | cut -c1-300
first_q=$(grep -n '"k":"Q","msg_id":"CR154A1"' <<<"$q" | head -n1 | cut -d: -f1)
later=$(grep -n '"k":"S","msg_id":"CR154A1","state":"\(CLAIMED\|DONE\|HELD\|FAILED\)"' <<<"$q" | head -n1 | cut -d: -f1)
check "CR154A1 QUEUED" "${first_q:-none}" '^[0-9]+$'
check "a later CR154A1 mark after the QUEUED line" "$([ -n "$first_q" ] && [ -n "$later" ] && [ "$later" -gt "$first_q" ] && echo yes || echo no)" '^yes$'
echo "\$ ${DC[*]} logs --no-color toolaah-wa-bridge"
blog=$("${DC[@]}" logs --no-color --no-log-prefix toolaah-wa-bridge 2>&1)
echo "$blog" | tail -n 20 | cut -c1-240
n401=$(grep -c '"event":"inbound_failed","msg_id":"CR154A1".*"status":401' <<<"$blog")
check "no inbound_failed 401 for CR154A1" "$n401" '^0$'

echo
echo "## criterion 8: core /v1/wa/outbox from inside the bridge, without and with the bearer"
probe="const t=require('fs').readFileSync('/run/bridge-token/core_bridge_token','utf8').trim();
const u='http://toolaah-core:8080/v1/wa/outbox?wait_ms=0';
(async()=>{const a=await fetch(u);const b=await fetch(u,{headers:{Authorization:'Bearer '+t}});
console.log('no bearer: '+a.status);console.log('with bearer: '+b.status);})().catch(e=>{console.log('probe error: '+e.name);process.exit(1);});"
echo "\$ ${DC[*]} exec -T toolaah-wa-bridge node -e '<probe: prints the two status codes only>'"
codes=$("${DC[@]}" exec -T toolaah-wa-bridge node -e "$probe" 2>&1)
echo "$codes"
check "no bearer -> 401" "$(grep '^no bearer:' <<<"$codes")" '^no bearer: 401$'
check "with bearer -> not 401" "$(grep '^with bearer:' <<<"$codes")" '^with bearer: ([02-9][0-9][0-9]|4(0[02-9]|[1-9][0-9]))$'

echo
echo "## criterion 9: bridge clock and health routes on 127.0.0.1:18082"
echo "\$ curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:18082/v1/test/clock -d '{\"advance_ms\":0}'"
c=$(curl -s -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:18082/v1/test/clock -d '{"advance_ms":0}')
echo "$c"
check "clock 204" "$c" '^204$'
echo "\$ curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18082/healthz"
h=$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:18082/healthz)
echo "$h"
check "healthz 200" "$h" '^200$'

echo
echo "## criterion 10: the token is in no evidence file"
token=$("${DC[@]}" exec -T toolaah-wa-bridge cat /run/bridge-token/core_bridge_token 2>/dev/null)
if [ -z "$token" ]; then
  echo "token read failed"
  failed=1
else
  echo "\$ grep -rF \"\$(${DC[*]} exec -T toolaah-wa-bridge cat /run/bridge-token/core_bridge_token)\" evidence/CR-154/"
  grep -rqF "$token" evidence/CR-154/
  g=$?
  echo "grep exit: $g (1 = no match)"
  check "token not in evidence" "$g" '^1$'
fi
unset token

echo
echo "## down"
echo "\$ ${DC[*]} down -v"
"${DC[@]}" down -v 2>&1 | mask
echo "down exit: ${PIPESTATUS[0]}"
echo "\$ docker compose -p $PROJECT ps -a (expect empty)"
docker compose -p "$PROJECT" ps -a 2>&1

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
