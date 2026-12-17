#!/usr/bin/env bash
# CR-177 evidence run (D-657): the WA file path live, on a scratch stack. Modelled on
# evidence/CR-176/run.sh. Holds the shared live-U3.22 lock (fixed host ports 18080 to 18083), makes
# the stack secrets, builds the test images from this checkout, then TEMPORARILY edits
# compose.test.yml (top-level `name:` to toolaah-cr177, the two lines that publish 127.0.0.1:55432
# removed) so the shared toolaah-test project and its Postgres are untouched. It then:
#   1. runs the core-bin `wire_wa_media` and `wire_wa_flow` tests against the scratch Postgres (its
#      `vps` sync standby gives `Db::tx` its quorum) in require mode;
#   2. posts each shipped media webhook fixture once through the gowa-stub (`POST /test/webhook`
#      with `fixture`) and prints the reply each one gets;
#   3. drives N (default 220) PDF file messages through the stub, each `POST /test/webhook` with a
#      `payload` in the real flat GOWA shape, a unique `payload.id` and `document.path`
#      `statics/media/packing_list.pdf`. t0 is the stub's answer `t0`; the reply time is the
#      `received_at` of the `/test/sends` text whose `reply_message_id` is that id. It prints n,
#      p50, p95 and max in ms and the count of replies equal to the expected summary;
#   4. reads the asset, outbox and business tables, and the U3.02a driver's file path;
#   5. captures the core, bridge, ai-adapter and stub logs, then `down -v` (project toolaah-cr177
#      only) and `git checkout -- compose.test.yml` on every exit path (trap).
#
# Run: bash evidence/CR-177/run.sh [worktree] 2>&1 | tee evidence/CR-177/run.log
# CR177_OUT overrides where the <service>.log files go (default evidence/CR-177); CR177_N the count.
# Any Postgres URL is masked in the output; no password or token is printed.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR177_OUT:-"$ROOT/evidence/CR-177"}
N=${CR177_N:-220}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
STUB=http://127.0.0.1:18083
cd "$ROOT"

if [ -z "${CR177_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR177_LOCKED=1 CR177_OUT="$OUT" CR177_N="$N" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr177 -f compose.test.yml --profile full)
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
  echo "\$ docker compose -p toolaah-cr177 ps -a (expect no containers)"
  docker compose -p toolaah-cr177 ps -a 2>&1
}
trap cleanup EXIT

echo "run: WA file path live (CR-177): media webhooks through the stub, bridge download and PUT, core file path"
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
echo "\$ sed: name: toolaah-test -> toolaah-cr177; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr177/' \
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
echo "scratch toolaah-postgres container address: $pg_ip:5432"

echo
echo "## core-bin media route and wired-flow tests on the scratch Postgres (require mode)"
# The superuser: full_db applies every contracts/sql file, which creates roles and grants.
TOOLAAH_TEST_DB_URL="postgres://postgres:$(tr -d '\r\n' < tests/.secrets/pg_super_password)@$pg_ip:5432/toolaah_test"
export TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1
echo "(TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://*** for the next command)"
echo "\$ cargo test --locked -p toolaah-core-bin --test wire_wa_media --test wire_wa_flow"
wire_out=$(cargo test --locked -p toolaah-core-bin --test wire_wa_media --test wire_wa_flow 2>&1)
wire=$?
grep -E '^(test |running|test result|failures|---- |thread )|SKIP' <<<"$wire_out" | mask
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$wire_out")"
echo "wire tests exit: $wire"
[ "$wire" = 0 ] || failed=1
unset TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG

echo
echo "## the stub serves the media fixtures (CR-177 req. 15)"
for p in packing_list.pdf allotment.xlsx photo.jpeg ..%2fREADME.md; do
  echo "\$ curl -s -o /dev/null -w '%{http_code} %{content_type}' $STUB/statics/media/$p"
  curl -s -o /dev/null -w '%{http_code} %{content_type}' "$STUB/statics/media/$p"
  echo
done

echo
echo "## each shipped media webhook fixture once, and the reply it gets"
python3 -I - "$STUB" "$ROOT/toolaah-gowa-stub/fixtures" <<'PY'
import json, pathlib, sys, time, urllib.request
stub, fixtures = sys.argv[1], pathlib.Path(sys.argv[2])
def call(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(stub + path, data=data, method=method, headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.loads(r.read())
names = ["inbound_document_pdf", "inbound_image", "inbound_image_caption", "inbound_document_xlsx", "inbound_document_url_only"]
ids = {}
for n in names:
    ids[n] = json.loads((fixtures / f"{n}.json").read_text())["payload"]["id"]
    r = call("POST", "/test/webhook", {"fixture": n})
    print(f"{n}: bridge_status {r['bridge_status']}")
deadline = time.time() + 60
while time.time() < deadline:
    sends = call("GET", "/test/sends")
    got = {s["fields"].get("reply_message_id"): s for s in sends if s["kind"] == "text"}
    if all(i in got for i in ids.values()):
        break
    time.sleep(0.5)
for n, i in ids.items():
    s = got.get(i)
    print(f"{n}: reply {json.dumps(s['fields']['message']) if s else 'NONE'}")
PY

echo
echo "## live run: $N PDF file messages through the stub"
python3 -I - "$STUB" "$N" <<'PY'
import concurrent.futures, datetime, json, math, secrets, sys, time, urllib.request
stub, n = sys.argv[1], int(sys.argv[2])
EXPECTED = "File read: packing list, 3 bars. Checks passed."
def call(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(stub + path, data=data, method=method, headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())
def ts(s):
    return datetime.datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp() * 1000
nonce = secrets.token_hex(4).upper()
def one(i):
    mid = f"CR177{nonce}F{i:04d}"
    payload = {"event": "message", "device_id": "628000000000@s.whatsapp.net", "payload": {
        "id": mid, "chat_id": "120363000000000101@g.us", "from": "919800000001@s.whatsapp.net",
        "from_name": "Test Customer", "is_from_me": False, "body": "packing list",
        "document": {"path": "statics/media/packing_list.pdf", "caption": "packing list"}}}
    r = call("POST", "/test/webhook", {"payload": payload})
    return mid, r["bridge_status"], r["t0"]
sent = {}
statuses = {}
with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
    for mid, status, t0 in pool.map(one, range(1, n + 1)):
        sent[mid] = t0
        statuses[status] = statuses.get(status, 0) + 1
        time.sleep(0.02)
print(f"posted {len(sent)} webhooks, bridge_status counts {statuses}, nonce {nonce}")
deadline = time.time() + 180
while True:
    sends = call("GET", "/test/sends")
    replies = {}
    for s in sends:
        rid = s["fields"].get("reply_message_id")
        if s["kind"] == "text" and rid in sent and rid not in replies:
            replies[rid] = s
    if len(replies) == len(sent) or time.time() > deadline:
        break
    time.sleep(1)
lat = sorted(ts(replies[m]["received_at"]) - ts(sent[m]) for m in replies)
def pct(p):
    # Nearest rank: the ceil(p/100 * n)-th smallest.
    return lat[max(0, math.ceil(p / 100 * len(lat)) - 1)] if lat else None
ok = sum(1 for m in replies if replies[m]["fields"]["message"] == EXPECTED)
other = sorted({replies[m]["fields"]["message"] for m in replies} - {EXPECTED})
print(f"file messages n={len(sent)} replied={len(replies)} missing={len(sent) - len(replies)}")
print(f"latency t0 -> reply received_at (ms): p50={pct(50):.0f} p95={pct(95):.0f} max={lat[-1]:.0f} min={lat[0]:.0f}")
print(f"replies equal to {EXPECTED!r}: {ok} of {len(replies)}")
print(f"other reply texts: {other}")
print(f"p95 <= 15000 ms: {'yes' if lat and pct(95) <= 15000 else 'no'}")
sys.exit(0 if len(replies) == len(sent) and ok == len(sent) and pct(95) <= 15000 else 1)
PY
live=$?
echo "live run exit: $live"
[ "$live" = 0 ] || failed=1

echo
echo "## database after the run"
for sql in \
  "select state, mime, size, chunks, encode(sha256, 'hex') sha256 from asset order by mime" \
  "select state, http_status, count(*) from msg_claim where key like 'CR177%' group by 1, 2 order by 1, 2" \
  "select kind, state, count(*) from outbox group by 1, 2 order by 1, 2" \
  "select payload->>'text' text, count(*) from outbox where kind = 'wa_reply' group by 1 order by 2 desc" \
  "select (select count(*) from allocation) allocations, (select count(*) from event) events, (select count(*) from receipt) receipts, (select count(*) from doc_version) doc_versions"; do
  echo "\$ psql -c \"$sql\""
  "${PSQL[@]}" -c "$sql" 2>&1 | mask
done

echo
echo "## bridge media events and local media dir"
echo "\$ grep -c media_upload_failed (bridge log)"
"${DC[@]}" logs --no-color toolaah-wa-bridge 2>&1 | grep -c media_upload_failed
echo "\$ ls /var/lib/toolaah/waqueue/media (expect empty: uploaded files are deleted)"
"${DC[@]}" exec -T toolaah-wa-bridge ls -A /var/lib/toolaah/waqueue/media 2>&1 | wc -l

echo
echo "## U3.02a real-clock driver, file path (tests/e2e, read-only)"
echo "\$ grep -n 'Unsupported(other)' tests/e2e/latency/code_file/real_clock.rs"
grep -n 'Unsupported(other)' tests/e2e/latency/code_file/real_clock.rs

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
