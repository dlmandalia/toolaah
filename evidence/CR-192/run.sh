#!/usr/bin/env bash
# CR-192 evidence run (D-672): live U3.01 replay on a scratch stack after the replay runner
# attribution fix (a message's t7 and its 👀 / result wait use only its own sends: a send that
# targets an earlier message of the case is dropped, and a send with no matching target counts
# only from the message's t0 on). A copy of evidence/CR-187/run.sh with these changes: project
# toolaah-cr192, env CR192_LOCKED / CR192_OUT, and in the re-allot section the psql-inserted extra
# `reallot` outbox row is gone (since CR-186 a save enqueues its own reallot rows; CR-187
# defects row 3): the script waits until every reallot row of the saved trade is DONE.
# Holds the shared live-U3.22 lock (fixed host ports 18080 to 18083), makes the stack secrets,
# builds the test images from this checkout, then TEMPORARILY edits compose.test.yml (top-level
# `name:` to toolaah-cr192, the two lines that publish 127.0.0.1:55432 removed) so the shared
# toolaah-test project and its Postgres are untouched. It then:
#   1. adds `ai.chain.wa_intent` = [{"provider":"mock","cap_ms":null}] as a new Settings version
#      (as CR-176 did, so the cloud cases reach the AI) and restarts core;
#   2. runs every replay test including the ignored stack tests, with the DB at the scratch
#      Postgres container address, prints `metric_latency` by path before and after, and the
#      QUORUM_LOST and 503/504 counts of the core and bridge logs;
#   3. creates a counterparty and a trade, saves it with PATCH /v1/trades/{id}, moves the fake
#      clock 1 s at a time (at most 30 times) until every `reallot` outbox row the save enqueued
#      is DONE, and prints the trade, all those outbox rows and the `reallot` / `ui_save` rows.
#      The section fails only if the save enqueued no reallot row or one of them is not DONE;
#   4. captures the core, bridge, ai-adapter and stub logs, then `down -v` (project toolaah-cr192
#      only) and `git checkout -- compose.test.yml` on every exit path (trap).
#
# Run: CR192_OUT=evidence/CR-192/run-1 bash evidence/CR-192/run.sh "$PWD" > evidence/CR-192/run-1/run.log 2>&1
# CR192_OUT overrides where the <service>.log files go (default evidence/CR-192).
# Any Postgres URL is masked in the output; no password or token is printed.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR192_OUT:-"$ROOT/evidence/CR-192"}
case "$OUT" in /*) ;; *) OUT="$ROOT/$OUT" ;; esac
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
CORE=http://127.0.0.1:18080
cd "$ROOT"

if [ -z "${CR192_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR192_LOCKED=1 CR192_OUT="$OUT" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr192 -f compose.test.yml --profile full)
PSQL=("${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test)

cleanup() {
  echo
  echo "## container logs"
  mkdir -p "$OUT"
  for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter toolaah-gowa-stub; do
    echo "\$ ${DC[*]} logs --no-color $svc > $OUT/$svc.log"
    "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
    echo "$(wc -l < "$OUT/$svc.log") lines"
  done
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr192 ps -a (expect no containers)"
  docker compose -p toolaah-cr192 ps -a 2>&1
}
trap cleanup EXIT

psql_c() {
  echo "\$ psql -c \"$1\""
  "${PSQL[@]}" -c "$1" 2>&1 | mask
}

echo "run: live U3.01 replay after the replay runner attribution fix (CR-192, D-672), a UI save and a re-allot"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"

failed=0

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
[ "$rc" = 0 ] || exit 1

echo
echo "## temporary compose.test.yml edit (reverted by the trap)"
echo "\$ sed: name: toolaah-test -> toolaah-cr192; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr192/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
git diff --no-color -- compose.test.yml

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
[ "$up" = 0 ] || exit 1
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}\t{{.Ports}}' 2>&1 | mask
echo "\$ ss -ltn | grep -c ':55432 ' (expect 0: 55432 is not published)"
ss -ltn 2>/dev/null | grep -c ':55432 '

pg_id=$("${DC[@]}" ps -q toolaah-postgres)
pg_ip=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' "$pg_id" | awk '{print $1}')
export TOOLAAH_REPLAY_DB_ADDR="$pg_ip:5432"
echo "TOOLAAH_REPLAY_DB_ADDR=$TOOLAAH_REPLAY_DB_ADDR (scratch toolaah-postgres container)"

echo
echo "## ai.chain.wa_intent for the mock provider (new Settings version), then restart core"
sql="insert into setting (key, ver, value, set_by) select 'ai.chain.wa_intent', coalesce(max(ver), 0) + 1, '[{\"provider\":\"mock\",\"cap_ms\":null}]'::jsonb, 'system' from setting where key = 'ai.chain.wa_intent' returning key, ver, value"
psql_c "$sql"
echo "\$ ${DC[*]} restart toolaah-core && ${DC[*]} up -d --wait --no-deps toolaah-core"
"${DC[@]}" restart toolaah-core 2>&1 | mask
"${DC[@]}" up -d --wait --no-deps toolaah-core 2>&1 | mask
echo "core restart exit: ${PIPESTATUS[0]}"

echo
echo "## metric_latency before the replay"
psql_c "select path, outcome, count(*) from metric_latency group by 1, 2 order by 1, 2"

echo
echo "## replay e2e, every test including the ignored stack tests"
echo "\$ cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1 --show-output"
cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1 --show-output 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "replay e2e exit: $e2e"

echo
echo "## run validity: QUORUM_LOST and 503/504 in the core and bridge logs, core health"
echo "\$ ${DC[*]} logs --no-color toolaah-core | grep -c QUORUM_LOST"
quorum=$("${DC[@]}" logs --no-color toolaah-core 2>&1 | grep -c QUORUM_LOST)
echo "QUORUM_LOST count: $quorum"
for svc in toolaah-core toolaah-wa-bridge; do
  for code in 503 504; do
    n=$("${DC[@]}" logs --no-color "$svc" 2>&1 | grep -cE "\"status\": ?$code\\b|status $code\\b|\\b$code (Service Unavailable|Gateway Timeout)")
    echo "$svc $code count: $n"
  done
done
echo "\$ curl -s -o /dev/null -w '%{http_code}' $CORE/healthz"
echo "core health after the replay: $(curl -s -o /dev/null -w '%{http_code}' "$CORE/healthz")"

echo
echo "## metric_latency after the replay (WA rows)"
psql_c "select path, outcome, count(*) from metric_latency group by 1, 2 order by 1, 2"
psql_c "select count(*) filter (where t0 is not null and t1 is not null and t2 is not null and t3 is not null and t4 is not null and t5 is not null and t6 is not null and t7 is not null) all_eight, count(*) filter (where t0 <= t1 and t6 <= t7 and t2 <= t3 and t3 <= t4 and t4 <= t5 and t5 <= t6) ordered, count(*) rows from metric_latency where path in ('code', 'cloud', 'file')"
psql_c "select path, t0, t1, t2, t3, t4, t5, t6, t7, outcome from metric_latency where path in ('code', 'cloud', 'file') order by t0 limit 8"
echo "\$ grep -c 'metrics: .* row not written' (core log)"
"${DC[@]}" logs --no-color toolaah-core 2>&1 | grep -c 'metrics: .* row not written'

echo
echo "## UI save, then a re-allot of that save"
sql="insert into legal_entity (name, gstin) select 'CR192 LKS', '24AAAAA0000A1Z5' where not exists (select 1 from legal_entity where name = 'CR192 LKS'); select id from legal_entity where name = 'CR192 LKS';"
echo "\$ psql -At -c \"$sql\""
LE=$("${DC[@]}" exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$sql" 2>&1 | mask | tail -n 1)
echo "legal_entity id: $LE"
python3 -I - "$CORE" "$LE" <<'PY' > /tmp/cr192-save.out
import json, secrets, sys, urllib.error, urllib.request
core, le = sys.argv[1], int(sys.argv[2])
nonce = secrets.token_hex(4)
def call(method, path, body, if_match=None):
    h = {"Accept": "application/json", "X-Source": "ui", "X-Actor": "ui",
         "Idempotency-Key": f"cr192-{nonce}-{method}-{path}", "Content-Type": "application/json"}
    if if_match is not None:
        h["If-Match"] = if_match
    req = urllib.request.Request(core + path, data=json.dumps(body).encode(), method=method, headers=h)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()[:300]
st, party = call("POST", "/v1/parties", {"code": f"CR192{nonce}", "display_name": f"CR-192 {nonce}",
                                        "legal_entity_id": le, "roles": ["client", "supplier"]})
print(f"POST /v1/parties -> {st}", file=sys.stderr)
st, trade = call("POST", "/v1/trades", {"side": "buy", "pricing_type": "FIXED_MCX", "trade_type": "NORMAL",
    "counterparty_id": party["id"], "commodity_id": 1, "qty": {"value": "300000", "unit_code": "kg"},
    "premium_paise": "50000", "mcx_paise": "15016900", "promised_date": "2026-12-01"})
print(f"POST /v1/trades -> {st} id {trade['id']} version {trade['version']}", file=sys.stderr)
st, saved = call("PATCH", f"/v1/trades/{trade['id']}", {"premium_paise": "50050"}, str(trade["version"]))
print(f"PATCH /v1/trades/{trade['id']} (If-Match {trade['version']}) -> {st} version {saved['version']} reallot_state {saved.get('reallot_state')}", file=sys.stderr)
print(trade["id"], saved["version"])
PY
save=$?
cat /tmp/cr192-save.out
read -r TRADE VER < /tmp/cr192-save.out
rm -f /tmp/cr192-save.out
echo "save exit: $save"
[ "$save" = 0 ] || failed=1

echo "\$ until every reallot row of trade $TRADE is DONE: curl -s -X POST $CORE/v1/test/clock -d '{\"advance_ms\":1000}' (at most 30 times)"
rows=0
notdone=0
for i in $(seq 1 30); do
  curl -s -o /dev/null -X POST "$CORE/v1/test/clock" -H 'content-type: application/json' -d '{"advance_ms":1000}'
  sleep 0.5
  counts=$("${PSQL[@]}" -At -F ' ' -c "select count(*), count(*) filter (where state <> 'DONE') from outbox where kind = 'reallot' and payload->>'trade_id' = '$TRADE'" 2>&1 | mask)
  read -r rows notdone <<< "$counts"
  [ "${rows:-0}" -ge 1 ] && [ "${notdone:-1}" = 0 ] && break
done
echo "reallot rows of trade $TRADE after $i advance(s): ${rows:-?} row(s), ${notdone:-?} not DONE"
if [ "${rows:-0}" -lt 1 ]; then
  echo "reallot: FAIL (the save enqueued no reallot row)"
  failed=1
elif [ "${notdone:-1}" != 0 ]; then
  echo "reallot: FAIL (${notdone} of the save's own reallot row(s) not DONE)"
  failed=1
else
  echo "reallot: ok (every reallot row of the save is DONE)"
fi
psql_c "select id, version from trade where id = $TRADE"
psql_c "select id, state, payload from outbox where kind = 'reallot' and payload->>'trade_id' = '$TRADE' order by id"

echo
echo "## metric_latency re-allot and UI save rows"
psql_c "select path, t_commit, t_pickup, t_solve0, t_solve1, t_alloc_commit, t_visible, outcome from metric_latency where path in ('reallot','ui_save')"
psql_c "select path, count(*) from metric_latency group by path order by path"
ok=$("${PSQL[@]}" -At -c "select count(*) from metric_latency where path = 'reallot' and outcome = 'ok' and t_commit is not null and t_pickup is not null and t_solve0 is not null and t_solve1 is not null and t_alloc_commit is not null and t_visible is not null and t_commit <= t_pickup and t_pickup <= t_solve0 and t_solve0 <= t_solve1 and t_solve1 <= t_alloc_commit and t_alloc_commit <= t_visible" 2>&1 | mask)
saves=$("${PSQL[@]}" -At -c "select count(*) from metric_latency where path = 'ui_save'" 2>&1 | mask)
echo "reallot rows ok with all six points non-null and non-decreasing: $ok"
echo "ui_save rows: $saves"
[ "${ok:-0}" -ge 1 ] && [ "${saves:-0}" -ge 1 ] || failed=1

echo
echo "## the U3.02c real-clock driver's re-allot points (tests/e2e, read-only)"
echo "\$ grep -n 'fn reallot_points\|Unsupported::reallot' tests/e2e/latency/ui/real_clock.rs"
grep -n 'fn reallot_points\|Unsupported::reallot' tests/e2e/latency/ui/real_clock.rs

echo
echo "replay e2e exit: $e2e"
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL) (live re-allot / save checks; the replay suite exit is above)"
exit "$failed"
