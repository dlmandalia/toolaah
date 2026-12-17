#!/usr/bin/env bash
# CR-180 evidence run (D-660): U3.02a code and file paths on the PC stack with the real-clock driver
# (tests/e2e/latency/code_file/real_clock.rs; live test code_file::live::at_nfr_1_a_real_clock,
# n = SAMPLE_N = 200 per path, code first). Modelled on evidence/CR-177/run.sh and
# evidence/CR-172/run.sh. Holds the shared live-U3.22 lock (fixed host ports 18080 to 18083), makes
# the stack secrets, builds the test images from this checkout, then TEMPORARILY edits
# compose.test.yml (top-level `name:` to toolaah-cr180, the two lines that publish 127.0.0.1:55432
# removed) so the shared toolaah-test project and its Postgres are untouched. It then:
#   1. seeds over psql, on the scratch project only, what the code-path body (golden GC-01d,
#      "2 peti with GST price <n> Parekh brothers Rajkot") needs to book: tests/e2e/notes/seed.sql
#      (legal entity `U322 LKS` and one issuer), the golden party PAREKH BROTHERS RAJKOT (role
#      client, aliases "parekh brothers" and "parekh brothers rajkot", as tests/golden/booking/
#      seed.toml), and tests/e2e/notes/default_issuer.sql; restarts core, bridge and AI adapter
#      when a setting was added (Settings are read at start);
#   2. posts one probe sample per path and prints the reply kind and text each gets;
#   3. runs the live test with U302A_COMMIT, U302A_IMAGE_DIGESTS (the running containers' image
#      ids) and U302A_SUMMARY_OUT (under OUT; never evidence/U3.02a/);
#   4. reads /test/sends and prints, per path, how many samples got which reply;
#   5. captures the core, bridge, ai-adapter and stub logs, then `down -v` (project toolaah-cr180
#      only) and `git checkout -- compose.test.yml` on every exit path (trap).
# No fake clock is set or moved by this script or the driver.
#
# Run: bash evidence/CR-180/run.sh [worktree] 2>&1 | tee evidence/CR-180/run.log
# CR180_OUT overrides where the <service>.log files and summary.json go (default evidence/CR-180).
# Any Postgres URL is masked in the output; no password or token is printed.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR180_OUT:-"$ROOT/evidence/CR-180"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
STUB=http://127.0.0.1:18083
SELF=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")
cd "$ROOT"

if [ -z "${CR180_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $SELF $ROOT"
  CR180_LOCKED=1 CR180_OUT="$OUT" exec flock "$LOCK" bash "$SELF" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr180 -f compose.test.yml --profile full)
PSQL=("${DC[@]}" exec -T toolaah-postgres psql -X -v ON_ERROR_STOP=1 -U postgres -d toolaah_test)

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
  echo "\$ docker compose -p toolaah-cr180 ps -a (expect no containers)"
  docker compose -p toolaah-cr180 ps -a 2>&1
}
trap cleanup EXIT

echo "run: U3.02a code and file paths, real clock, n = 200 per path (CR-180)"
echo "date: $(date -u +%FT%TZ)"
echo "host: $(hostname) / $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
COMMIT=$(git rev-parse HEAD)
echo "checkout: $COMMIT ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
echo "worktree changes: $(git status --porcelain | wc -l) paths"
git status --porcelain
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
echo "\$ sed: name: toolaah-test -> toolaah-cr180; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr180/' \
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

echo
echo "## code-path seed (psql, project toolaah-cr180 only)"
seed() { # $1 label, stdin SQL; prints the statements and the -A -t output
  local sql; sql=$(cat)
  echo "-- $1"
  printf '%s\n' "$sql"
  printf '%s\n' "$sql" | "${PSQL[@]}" -A -t 2>&1 | mask
  return "${PIPESTATUS[1]}"
}
seed "tests/e2e/notes/seed.sql (legal entity U322 LKS, one issuer)" < tests/e2e/notes/seed.sql || failed=1
seed "golden party PAREKH BROTHERS RAJKOT (tests/golden/booking/seed.toml)" <<'SQL' || failed=1
do $cr180$
declare pid bigint; le bigint;
begin
select id into le from legal_entity where name = 'U322 LKS' order by id limit 1;
if le is null then raise exception 'cr180 seed: legal entity U322 LKS is missing'; end if;
select id into pid from party where display_name = 'PAREKH BROTHERS RAJKOT' order by id limit 1;
if pid is null then
  insert into party (code, display_name, legal_entity_id)
  values ('GC-PAREKH-BROTHERS-RAJKOT', 'PAREKH BROTHERS RAJKOT', le) returning id into pid;
end if;
insert into party_role (party_id, role) values (pid, 'client') on conflict (party_id, role) do nothing;
insert into party_alias (party_id, alias_norm) values (pid, 'parekh brothers') on conflict (alias_norm) do nothing;
insert into party_alias (party_id, alias_norm) values (pid, 'parekh brothers rajkot') on conflict (alias_norm) do nothing;
end
$cr180$;
SQL
echo "-- tests/e2e/notes/default_issuer.sql (Settings default_issuer)"
cat tests/e2e/notes/default_issuer.sql
# -q: only the `returning` row (the issuer id) is printed, and only when the row was added.
issuer_out=$("${PSQL[@]}" -q -A -t < tests/e2e/notes/default_issuer.sql 2>&1) || failed=1
printf 'returning: %s\n' "${issuer_out:-<none>}" | mask
"${PSQL[@]}" -c "select p.id, p.code, p.display_name, string_agg(a.alias_norm, ', ' order by a.alias_norm) aliases from party p join party_alias a on a.party_id = p.id group by 1, 2, 3" 2>&1 | mask
"${PSQL[@]}" -c "select key, ver, value from setting where key in ('default_issuer', 'fr60_bullion_jid', 'lks_jid_allowlist') order by key, ver" 2>&1 | mask
"${PSQL[@]}" -c "select id, legal_co, fy_series from issuer order by id" 2>&1 | mask
if grep -qxE '[0-9]+' <<<"$issuer_out"; then
  echo "default_issuer added: restart core, bridge and AI adapter so core reads it"
  for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter; do
    echo "\$ ${DC[*]} restart $svc && up -d --wait --no-deps $svc"
    "${DC[@]}" restart "$svc" 2>&1 | mask
    "${DC[@]}" up -d --wait --no-deps "$svc" 2>&1 | mask
    echo "$svc up exit: ${PIPESTATUS[0]}"
  done
else
  echo "default_issuer already set: no restart"
fi
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## image ids of the running stack"
DIGESTS=""
for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter toolaah-gowa-stub; do
  cid=$("${DC[@]}" ps -q "$svc")
  img=$(docker inspect --format '{{.Config.Image}}@{{.Image}}' "$cid")
  echo "$svc $img"
  DIGESTS="${DIGESTS:+$DIGESTS,}$img"
done

PY_COMMON='
import json, sys, time, urllib.request
stub = sys.argv[1]
def call(method, path, body=None):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(stub + path, data=data, method=method, headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())
def target(s):
    f = s.get("fields", {})
    return f.get("reply_message_id") or f.get("message_id")
def kind(s):
    f = s.get("fields", {})
    if s["kind"] == "reaction":
        return "reaction " + f.get("emoji", "")
    return s["kind"] + " " + json.dumps(f.get("message", f.get("caption", "")))[:90]
'

echo
echo "## probe: one sample per path (driver payload shape), reply kind and text"
python3 -I - "$STUB" <<PY
$PY_COMMON
import datetime, secrets
nonce = secrets.token_hex(4).upper()
ts = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
base = {"event": "message", "device_id": "628000000000@s.whatsapp.net"}
msgs = {
  "code": dict(base, payload={"id": f"PROBE{nonce}C", "chat_id": "120363000000000101@g.us", "from": "919800000172@s.whatsapp.net",
      "from_name": "LKS member", "timestamp": ts, "is_from_me": False, "body": "2 peti with GST price 179999 Parekh brothers Rajkot"}),
  "file": dict(base, payload={"id": f"PROBE{nonce}F", "chat_id": "120363000000000101@g.us", "from": "919800000172@s.whatsapp.net",
      "from_name": "LKS member", "timestamp": ts, "is_from_me": False, "body": "packing list",
      "document": {"path": "statics/media/packing_list.pdf", "caption": "packing list"}}),
}
for path, m in msgs.items():
    r = call("POST", "/test/webhook", {"payload": m})
    print(f"probe {path}: id {m['payload']['id']} body {m['payload']['body']!r} bridge_status {r['bridge_status']}")
deadline = time.time() + 30
while time.time() < deadline:
    time.sleep(2)
    sends = call("GET", "/test/sends")
    done = all(any(target(s) == m["payload"]["id"] and not (s["kind"] == "reaction" and s["fields"].get("emoji") == "\U0001F440") for s in sends) for m in msgs.values())
    if done:
        time.sleep(2)
        break
sends = call("GET", "/test/sends")
for path, m in msgs.items():
    got = [kind(s) for s in sends if target(s) == m["payload"]["id"]]
    print(f"probe {path} replies: {got or ['NONE']}")
PY
echo "\$ psql: probe claims and trades"
"${PSQL[@]}" -c "select key, state, http_status from msg_claim where key like '%PROBE%' order by key" 2>&1 | mask
"${PSQL[@]}" -c "select count(*) trades from trade" 2>&1 | mask

echo
echo "## U3.02a live run (real clock; code then file)"
mkdir -p "$OUT"
SUMMARY="$OUT/summary.json"
rm -f "$SUMMARY"
echo "\$ U302A_COMMIT=$COMMIT U302A_IMAGE_DIGESTS=<4 image ids above> U302A_SUMMARY_OUT=$SUMMARY cargo test -p toolaah-e2e code_file::live -- --ignored --test-threads=1 --nocapture"
echo "load before: $(uptime)"
start=$(date +%s)
U302A_COMMIT=$COMMIT U302A_IMAGE_DIGESTS=$DIGESTS U302A_SUMMARY_OUT=$SUMMARY \
  cargo test -p toolaah-e2e code_file::live -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "live test exit: $e2e ($(( $(date +%s) - start )) s)"
echo "load after: $(uptime)"
[ "$e2e" = 0 ] || failed=1
if [ -f "$SUMMARY" ]; then echo "summary: $SUMMARY"; cat "$SUMMARY"; echo; else echo "summary: not written (a path did not run)"; fi

echo
echo "## reply breakdown per path (from /test/sends; driver ids LAT...)"
python3 -I - "$STUB" <<PY
$PY_COMMON
import collections
sends = call("GET", "/test/sends")
print(f"sends: {len(sends)}")
by_id = collections.defaultdict(list)
for s in sends:
    t = target(s)
    if t:
        by_id[t].append(s)
# Live-run ids are LAT<nonce>N<counter>S<seq> from one driver: code runs first, so counters
# 1..200 are code samples and 201..400 file samples (SAMPLE_N = 200).
import re
paths = {}
for i in by_id:
    m = re.fullmatch(r"LAT.*N(\d+)S(\d+)", i)
    if m:
        paths[i] = "code" if int(m.group(1)) <= 200 else "file"
for path in ("code", "file"):
    mine = [i for i in paths if paths[i] == path]
    c = collections.Counter()
    for i in mine:
        rs = by_id.get(i, [])
        non_eyes = [s for s in rs if not (s["kind"] == "reaction" and s["fields"].get("emoji") == "\U0001F440")]
        if not non_eyes:
            c["\U0001F440 only"] += 1
        else:
            c[" + ".join(kind(s) for s in non_eyes)] += 1
    c["no send at all"] += 200 - len(mine)
    print(f"{path}: {len(mine)} of 200 samples got a send")
    for k, v in c.most_common():
        print(f"  {v:4d}  {k}")
PY
echo "\$ psql: claims and trades after the run"
"${PSQL[@]}" -c "select state, http_status, count(*) from msg_claim where key like '%LAT%' group by 1, 2 order by 1, 2" 2>&1 | mask
"${PSQL[@]}" -c "select count(*) trades, count(*) filter (where source = 'wa') wa_trades from trade" 2>&1 | mask
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
