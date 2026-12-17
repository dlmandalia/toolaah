#!/usr/bin/env bash
# CR-170 evidence run (D-650): the live U3.01 replay suite (tests/e2e/replay) with the golden `given`
# honoured (once-per-process stack seed, superuser isolation per case, clocks from each message's
# timestamp, seed_bars / party_tds / no_prior_trade_for / alloc_run_after) and the new
# replay_corpus_twice_same_result. Modelled on evidence/CR-169/run.sh. Holds the shared live-U3.22
# lock (fixed host ports 18080 to 18083), makes the stack secrets, builds the test images from this
# checkout, then TEMPORARILY edits compose.test.yml (top-level `name:` to toolaah-cr170, the two lines
# that publish 127.0.0.1:55432 removed) so the shared toolaah-test project and its Postgres are
# untouched; the harness's own `docker compose -f compose.test.yml exec`/`restart`/`up` see the same
# edit. The DB is reached at the scratch Postgres container address through TOOLAAH_REPLAY_DB_ADDR
# (no port forwarder). Runs every replay test including the ignored stack tests, queries the outbox
# for "repeat of an earlier trade" replies, captures the core, bridge, AI adapter and stub logs, then
# `down -v` (project toolaah-cr170 only) and `git checkout -- compose.test.yml` on every exit path
# (trap).
#
# Run: bash evidence/CR-170/run.sh [worktree] 2>&1 | tee evidence/CR-170/run.log
# CR170_OUT overrides where the <service>.log files go (default evidence/CR-170).
# Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR170_OUT:-"$ROOT/evidence/CR-170"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR170_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR170_LOCKED=1 CR170_OUT="$OUT" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr170 -f compose.test.yml --profile full)
PSQL=("${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test)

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
  echo "\$ docker compose -p toolaah-cr170 ps -a (expect no containers)"
  docker compose -p toolaah-cr170 ps -a 2>&1
}
trap cleanup EXIT

echo "run: live U3.01 replay with golden given (CR-170)"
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
echo "\$ sed: name: toolaah-test -> toolaah-cr170; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr170/' \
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
echo "## Settings before the run (fr60_bullion_jid, default_issuer)"
sql="select key, ver, value from setting where key in ('fr60_bullion_jid', 'default_issuer') order by key, ver"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## replay e2e, every test including the ignored stack tests"
echo "\$ cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1"
cargo test -p toolaah-e2e replay -- --include-ignored --test-threads=1 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "replay e2e exit: $e2e"
[ "$e2e" = 0 ] || failed=1

echo
echo "## Settings and seed parties after the run"
sql="select key, ver, value from setting where key in ('fr60_bullion_jid', 'default_issuer') order by key, ver"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
sql="select p.code, p.display_name, p.tds_rate_bp, (select string_agg(role, ',' order by role) from party_role r where r.party_id = p.id) roles, (select string_agg(alias_norm, ',' order by alias_norm) from party_alias a where a.party_id = p.id) aliases from party p where p.code like 'GC-%' order by p.id"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## outbox replies containing \"repeat of an earlier trade\" (expect 0)"
sql="select count(*) as repeat_replies from outbox where payload::text ilike '%repeat of an earlier trade%'"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
sql="select kind, state, count(*) from outbox group by kind, state order by kind, state"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
sql="select source, void, count(*) from trade group by source, void order by source, void"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## diagnostics: replies, claims and asks (replay ids folded to RPL*)"
fold="regexp_replace(%s, 'RPL[0-9A-F]+N[0-9]+', 'RPL*', 'g')"
sql="select count(*) n, left($(printf "$fold" "payload::text"), 260) payload from outbox where kind = 'wa_reply' group by 2 order by 1 desc, 2 limit 40"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
sql="select state, count(*) n, left($(printf "$fold" "coalesce(result::text, '')"), 200) result from msg_claim where key like '%RPL%' group by 1, 3 order by 2 desc limit 40"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
sql="select kind, state, chat_jid, count(*) from ask group by 1, 2, 3 order by 1, 2, 3"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
sql="select object_type, count(*) from event group by 1 order by 1"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## diagnostics: per corpus message, over every full-corpus replay"
echo "# A runner numbers its ids RPL<nonce>N<k> in corpus order (cases sorted by id), so N<k> maps to"
echo "# one corpus message. Only nonces whose claims reach the last message up to the first seed_bars"
echo "# case are counted (that case takes an extra id). Bodies are not printed."
map=$(python3 -I - "$ROOT/tests/golden/booking" <<'PY'
import json, pathlib, sys
cases = [json.loads(p.read_text()) for p in pathlib.Path(sys.argv[1]).glob("gc-*.json")]
rows, k = [], 0
for c in sorted(cases, key=lambda c: c["id"]):
    msgs = c["wa_msg_json"] if isinstance(c["wa_msg_json"], list) else [c["wa_msg_json"]]
    for i, _ in enumerate(msgs, 1):
        k += 1
        rows.append(f"({k}, '{c['id']}', {i}, '{c.get('path', '')}')")
    if (c.get("given") or {}).get("seed_bars"):
        break
print(", ".join(rows))
PY
)
sql="with m(k, case_id, msg, path) as (values $map),
c as (select substring(key from '(RPL[0-9A-F]+N[0-9]+)') msg_id,
             substring(key from 'RPL([0-9A-F]+)N[0-9]+') nonce,
             substring(key from 'RPL[0-9A-F]+N([0-9]+)')::int k, state, http_status
        from msg_claim where key ~ 'RPL[0-9A-F]+N[0-9]+'),
runs as (select nonce from c group by nonce having max(k) >= (select max(k) from m))
select m.case_id, m.msg, m.path, count(c.msg_id) runs,
       string_agg(distinct c.state || ' ' || coalesce(c.http_status::text, '-'), ',') claim,
       (select count(*) from trade t where t.src_msg_id in (select msg_id from c c2 where c2.k = m.k and c2.nonce in (select nonce from runs))) trades,
       (select count(*) from outbox o where o.kind = 'wa_react' and o.payload->>'reply_to' in (select msg_id from c c2 where c2.k = m.k and c2.nonce in (select nonce from runs))) thumbs,
       (select count(*) from outbox o where o.kind = 'wa_reply' and o.payload->>'reply_to' in (select msg_id from c c2 where c2.k = m.k and c2.nonce in (select nonce from runs))) replies,
       (select string_agg(distinct left(o.payload->>'text', 60), ' | ') from outbox o where o.kind = 'wa_reply' and o.payload->>'reply_to' in (select msg_id from c c2 where c2.k = m.k and c2.nonce in (select nonce from runs))) reply_text
  from m left join c on c.k = m.k and c.nonce in (select nonce from runs)
 group by m.k, m.case_id, m.msg, m.path order by m.k"
echo "\$ psql -c \"<per-message claim, trade, 👍 and reply counts; query in run.sh>\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## container logs"
mkdir -p "$OUT"
for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter toolaah-gowa-stub; do
  echo "\$ ${DC[*]} logs --no-color $svc > $OUT/$svc.log"
  "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
  echo "$(wc -l < "$OUT/$svc.log") lines"
done

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
