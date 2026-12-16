#!/usr/bin/env bash
# CR-168 evidence run (D-648), the isolated u322 method. Adapted from evidence/CR-166/run.sh.
# Holds the shared live-U3.22 lock (fixed host ports 18080 to 18083), makes the stack secrets,
# builds the four test images from this checkout, then TEMPORARILY edits compose.test.yml
# (top-level `name:` to toolaah-cr168, the two lines that publish 127.0.0.1:55432 removed) so the
# shared toolaah-test project and its Postgres are untouched. Core :18080 and the bridge :18082
# fake clocks are always advanced together, in steps of 20 s (as tests/e2e/replay/clock.rs
# `both()` does).
#
# Stack 1, parts (a) to (c):
#  (a) one trade that goes INCOMPLETE (awaits premium) at the core fake clock's now T0: its one
#      `reminder` row appears no later than T0 + N + 1 min (N = 30, the default), becomes one
#      `wa_reply` that the stub records, and that row is DONE.
#  (b) the stub stopped, one due `wa_reply`: CLAIMED, then NEW with attempts +1 after each lapsed
#      60 s lease (DB `now()`, so real time), re-leased, and DEAD after 10, with core's ERROR line
#      `outbox_dead_total=1`. About 20 real minutes.
#  (c) a requeue without the bearer is 401 and changes nothing; the stub started, the requeue with
#      the bridge bearer (read from the bridge container into a variable, never printed) returns
#      the row in `requeued`, and the row becomes DONE with the send recorded in the stub.
# Logs of core, bridge and stub are captured before `down -v`.
# Stack 2: a fresh stack for `cargo test -p toolaah-e2e notes -- --ignored --test-threads=1
# --nocapture` (10 of 10), with the scratch-only `default_issuer` setting as in CR-166.
# `git checkout -- compose.test.yml` runs on every exit path (trap).
#
# Run: bash evidence/CR-168/run.sh [worktree] 2>&1 | tee evidence/CR-168/run.log
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT="$ROOT/evidence/CR-168"
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR168_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash evidence/CR-168/run.sh $ROOT"
  CR168_LOCKED=1 exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr168 -f compose.test.yml --profile full)
CORE=http://127.0.0.1:18080
BRIDGE=http://127.0.0.1:18082
STUB=http://127.0.0.1:18083
STEP_MS=20000

cleanup() {
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr168 ps -a (expect empty)"
  docker compose -p toolaah-cr168 ps -a 2>&1
}
trap cleanup EXIT

psql_q() {
  "${DC[@]}" exec -T toolaah-postgres psql -X -v ON_ERROR_STOP=1 -U postgres -d toolaah_test "$@" 2>&1 | mask
}
# One value, unaligned, no header.
psql_v() {
  "${DC[@]}" exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$1" 2>&1 | mask
}
clock_post() { curl -s -X POST -H 'Content-Type: application/json' -d "$2" "$1/v1/test/clock"; }
# Core fake clock now, unix micros.
core_now() { clock_post "$CORE" '{"advance_ms":0}' | sed -E 's/.*"now_utc_micros":(-?[0-9]+).*/\1/'; }
# Advances core and bridge together by one 20 s step (core answers 200, the bridge 204); fails
# on any other status.
step() {
  for url in "$CORE" "$BRIDGE"; do
    code=$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' \
      -d "{\"advance_ms\":$STEP_MS}" "$url/v1/test/clock")
    case "$code" in 2??) ;; *) echo "clock $url: $code"; return 1 ;; esac
  done
}
utc() { date -u -d "@$(( $1 / 1000000 ))" +%FT%TZ; }

up_stack() {
  echo
  echo "## up --wait"
  echo "\$ ${DC[*]} up -d --wait"
  "${DC[@]}" up -d --wait 2>&1 | mask
  local up=${PIPESTATUS[0]}
  echo "up --wait exit: $up"
  "${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask
  return "$up"
}

echo "run: CR-168 live (isolated u322 method)"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "docker: $(docker version --format '{{.Server.Version}}')"

failed=0
fail() { echo "FAIL: $*"; failed=1; }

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
echo "\$ sed: name: toolaah-test -> toolaah-cr168; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr168/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' compose.test.yml
git diff --no-color -- compose.test.yml

echo
echo "# Stack 1: parts (a), (b), (c)"
up_stack || exit 1

# ------------------------------------------------------------------------------------------ (a)
echo
echo "## (a) one trade goes INCOMPLETE at the core fake clock's now T0"
t0=$(core_now)
echo "T0 = $t0 us ($(utc "$t0"), core fake clock)"
sql="with le as (insert into legal_entity (name, gstin) values ('CR168 LE', '24CRAAA0168A1Z5') returning id),
p as (insert into party (code, display_name, legal_entity_id) select 'CR168', 'CR-168 Party', id from le returning id)
insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, premium_paise,
  mcx_paise, tax_profile, price_state, serial, ref, void, source, trade_day, created_at)
select 'buy', 'regular', 'UNFIXED_MCX_LATER', p.id, (select id from commodity where code = 'silver'),
  300000, null, 7500000, '{}'::jsonb, 'OPEN_UNPRICED', 9168, 'CR168-T1', false, 'ui',
  (to_timestamp(0) + $t0 * interval '1 microsecond')::date,
  to_timestamp(0) + $t0 * interval '1 microsecond' from p returning id"
echo "\$ psql: insert legal_entity, party, trade CR168-T1 (premium NULL, mcx set, created_at = T0)"
trade=$(psql_v "$sql" | head -1)
echo "trade id: $trade"
[[ "$trade" =~ ^[0-9]+$ ]] || { fail "trade insert: $trade"; exit 1; }

rem_count="select count(*) from outbox where kind = 'reminder' and payload -> 'trade_id' = to_jsonb($trade::bigint)"
first_rem=""
limit=$(( t0 + (31 * 60 + 59) * 1000000 ))
echo "advancing core + bridge in 20 s steps up to T0 + 31 min 59 s"
while :; do
  step || { fail "clock step"; break; }
  sleep 0.5
  now=$(core_now)
  n=$(psql_v "$rem_count")
  if [ "$n" != 0 ] && [ -z "$first_rem" ]; then
    first_rem=$now
    echo "first reminder row seen at T0 + $(( (now - t0) / 1000000 )) s (fake), rows: $n"
  fi
  if [ "$n" != 0 ] && [ "$n" != 1 ]; then fail "$n reminder rows"; fi
  [ "$now" -ge "$limit" ] && break
done
[ -n "$first_rem" ] || fail "no reminder row by T0 + 31 min 59 s"
if [ -n "$first_rem" ]; then
  waited=$(( (first_rem - t0) / 1000000 ))
  if [ "$waited" -ge 1800 ] && [ "$waited" -le 1860 ]; then
    echo "check (a) timing: reminder at T0 + ${waited} s, within [N, N + 1 min] = [1800, 1860] s: ok"
  else
    fail "reminder at T0 + ${waited} s, outside [1800, 1860] s"
  fi
fi
echo "waiting (real time) for the reminder's wa_reply to be sent and DONE"
for _ in $(seq 1 30); do
  done_n=$(psql_v "select count(*) from outbox where kind = 'wa_reply' and state = 'DONE' and payload->>'text' like '%CR168-T1%'")
  [ "$done_n" = 1 ] && break
  step >/dev/null || true
  sleep 2
done
psql_q -c "select id, kind, state, attempts, payload::text from outbox order by id"
echo "\$ curl -s $STUB/test/sends"
curl -s "$STUB/test/sends"
echo
echo "check (a): reminder rows for the trade = $(psql_v "$rem_count") (expect 1); DONE wa_reply naming CR168-T1 = $done_n (expect 1)"
[ "$(psql_v "$rem_count")" = 1 ] || fail "(a) reminder rows"
[ "$done_n" = 1 ] || fail "(a) wa_reply not DONE"
curl -s "$STUB/test/sends" | grep -q 'CR168-T1' || fail "(a) stub has no send naming CR168-T1"

# ------------------------------------------------------------------------------------------ (b)
echo
echo "## (b) stub stopped, one due wa_reply"
echo "\$ ${DC[*]} stop toolaah-gowa-stub"
"${DC[@]}" stop toolaah-gowa-stub 2>&1 | mask
sql="insert into outbox (kind, payload) values ('wa_reply',
  jsonb_build_object('chat_jid', '120363000000000101@g.us', 'text', 'CR-168 (b): sent while the stub is down'))
  returning id"
row=$(psql_v "$sql" | head -1)
echo "wa_reply row id: $row"
[[ "$row" =~ ^[0-9]+$ ]] || { fail "row insert: $row"; exit 1; }
row_q="select state || ' attempts=' || attempts || ' claim_until=' || coalesce(to_char(claim_until at time zone 'UTC', 'HH24:MI:SS'), '-') || ' due_at=' || to_char(due_at at time zone 'UTC', 'HH24:MI:SS') from outbox where id = $row"
last=""
started=$(date +%s)
echo "advancing core + bridge 20 s per ~20 s real; logging each change of the row (DB times UTC)"
while :; do
  cur=$(psql_v "$row_q")
  if [ "$cur" != "$last" ]; then
    echo "$(date -u +%T) real +$(( $(date +%s) - started )) s: $cur"
    last=$cur
  fi
  case "$cur" in DEAD*) break ;; esac
  if [ $(( $(date +%s) - started )) -gt 2400 ]; then fail "(b) not DEAD after 40 min"; break; fi
  step >/dev/null || fail "clock step"
  sleep 19
done
psql_q -c "select id, kind, state, attempts, claim_until, due_at from outbox where id = $row"
echo "\$ ${DC[*]} logs --no-color toolaah-core | grep 'ERROR outbox row'"
"${DC[@]}" logs --no-color toolaah-core 2>&1 | grep 'ERROR outbox row' | mask
want="toolaah-core-bin: ERROR outbox row $row kind wa_reply DEAD after 10 attempts; outbox_dead_total=1"
if "${DC[@]}" logs --no-color toolaah-core 2>&1 | grep -qF "$want"; then
  echo "check (b): ERROR line '$want': ok"
else
  fail "(b) no ERROR line '$want'"
fi
[ "$(psql_v "select state || ':' || attempts from outbox where id = $row")" = "DEAD:10" ] || fail "(b) row not DEAD:10"
if "${DC[@]}" logs --no-color toolaah-core 2>&1 | grep 'ERROR outbox row' | grep -q 'CR-168 (b)'; then
  fail "(b) the ERROR line carries payload text"
fi

# ------------------------------------------------------------------------------------------ (c)
echo
echo "## (c) requeue the DEAD row"
echo "\$ ${DC[*]} start toolaah-gowa-stub && up -d --wait --no-deps toolaah-gowa-stub"
"${DC[@]}" start toolaah-gowa-stub 2>&1 | mask
"${DC[@]}" up -d --wait --no-deps toolaah-gowa-stub 2>&1 | mask
body="{\"ids\":[$row]}"
echo "\$ curl -s -X POST $CORE/v1/ops/outbox/requeue -H 'X-Actor: cr168-ops' -d '$body' (no bearer)"
curl -s -w ' HTTP %{http_code}\n' -X POST "$CORE/v1/ops/outbox/requeue" \
  -H 'Content-Type: application/json' -H 'X-Actor: cr168-ops' -d "$body"
[ "$(psql_v "select state from outbox where id = $row")" = DEAD ] || fail "(c) 401 call changed the row"
TOKEN=$("${DC[@]}" exec -T toolaah-wa-bridge cat /run/bridge-token/core_bridge_token 2>/dev/null)
[ -n "$TOKEN" ] || fail "(c) no bridge token read"
echo "\$ curl -s -X POST $CORE/v1/ops/outbox/requeue -H 'Authorization: Bearer ***' -H 'X-Actor: cr168-ops' -d '$body'"
resp=$(curl -s -w ' HTTP %{http_code}' -X POST "$CORE/v1/ops/outbox/requeue" \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' -H 'X-Actor: cr168-ops' -d "$body")
echo "$resp"
[ "$resp" = "{\"requeued\":[$row],\"unchanged\":[]} HTTP 200" ] || fail "(c) requeue answer"
echo "\$ (repeat) curl ... same call"
curl -s -w ' HTTP %{http_code}\n' -X POST "$CORE/v1/ops/outbox/requeue" \
  -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' -H 'X-Actor: cr168-ops' -d "$body"
unset TOKEN
echo "waiting (real time, clocks stepped) for the row to be sent and DONE"
for _ in $(seq 1 60); do
  st=$(psql_v "select state from outbox where id = $row")
  [ "$st" = DONE ] && break
  step >/dev/null || true
  sleep 2
done
psql_q -c "select id, kind, state, attempts, payload->'gowa_msg_ids' as gowa_msg_ids from outbox where id = $row"
echo "\$ curl -s $STUB/test/sends"
sends=$(curl -s "$STUB/test/sends")
echo "$sends"
[ "$st" = DONE ] || fail "(c) row not DONE"
echo "$sends" | grep -q 'CR-168 (b)' || fail "(c) the stub has no send of the requeued row"
echo "\$ ${DC[*]} logs --no-color toolaah-core | grep 'outbox requeue by'"
"${DC[@]}" logs --no-color toolaah-core 2>&1 | grep 'outbox requeue by' | mask

echo
echo "## container logs (stack 1)"
for svc in toolaah-core toolaah-wa-bridge toolaah-gowa-stub; do
  echo "\$ ${DC[*]} logs --no-color $svc > evidence/CR-168/$svc.log"
  "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
  echo "$(wc -l < "$OUT/$svc.log") lines"
done
echo "\$ ${DC[*]} down -v"
"${DC[@]}" down -v 2>&1 | mask

# ------------------------------------------------------------------------------------------ notes
echo
echo "# Stack 2: notes e2e on a fresh stack"
up_stack || fail "stack 2 up"
echo
echo "## scratch-only default_issuer (D-631), then restart toolaah-core, bridge and AI adapter"
psql_q -c "insert into setting (key, ver, value, set_by) values ('default_issuer', 1, '\"1\"', 'system') on conflict (key, ver) do nothing"
for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter; do
  "${DC[@]}" restart "$svc" 2>&1 | mask
  "${DC[@]}" up -d --wait --no-deps "$svc" 2>&1 | mask
  echo "$svc restart up --wait exit: ${PIPESTATUS[0]}"
done
echo
echo "\$ cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture"
cargo test -p toolaah-e2e notes -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "notes e2e exit: $e2e"
[ "$e2e" = 0 ] || fail "notes e2e"

echo
echo "## CR-070 e2e module on the scratch stack's Postgres (criterion 12)"
# `like outbox` needs the migrated table, which the factory test database lacks. The primary is
# reached on its container IP as `postgres` (password from the git-ignored
# tests/.secrets/pg_super_password); the URL is never printed.
PRIMARY=$("${DC[@]}" ps -q toolaah-postgres)
IP=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$PRIMARY")
echo "\$ TOOLAAH_TEST_DB_URL=postgres://*** cargo test -p toolaah-e2e cr_070_kind_claim -- --ignored --test-threads=1"
TOOLAAH_TEST_DB_URL="postgres://postgres:$(tr -d '\r\n' < tests/.secrets/pg_super_password)@$IP:5432/toolaah_test" \
  cargo test -p toolaah-e2e cr_070_kind_claim -- --ignored --test-threads=1 2>&1 \
  | grep -v '^\s*Compiling' | mask
cr070=${PIPESTATUS[0]}
echo "cr_070_kind_claim exit: $cr070"
[ "$cr070" = 0 ] || fail "cr_070_kind_claim"

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
