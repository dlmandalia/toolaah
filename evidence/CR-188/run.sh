#!/usr/bin/env bash
# CR-188 evidence run (D-668): the live U3.01 replay (tests/e2e/replay, the CR-170 harness) with the
# FR-68 premium ask: a WA booking saved INCOMPLETE awaiting premium (GC-03a) opens one `ambiguous`
# ask with payload reason `premium` and queues one question reply. Copied from evidence/CR-178/run.sh
# with the project, output folder and lock variables renamed, the target-case trade table cut to
# GC-03a, and one more query: the premium asks and their question replies. Holds the shared live-U3.22
# lock (fixed host ports 18080 to 18083), makes the stack secrets, builds the test images from this
# checkout, then TEMPORARILY edits compose.test.yml (top-level `name:` to toolaah-cr188, the two
# lines that publish 127.0.0.1:55432 removed) so the shared toolaah-test project and its Postgres
# are untouched. Before the replay it adds `ai.chain.wa_intent` = [{"provider":"mock","cap_ms":null}]
# as a new Settings version through psql (no seed sets it; core reads Settings when it wires up, so
# core is restarted and waited on until healthy). It then runs the core-bin `wire_wa_flow` and
# `wa_intent_codec` tests against the scratch Postgres (its `vps` sync standby gives `Db::tx` its
# quorum) in require mode, and every replay test including the ignored stack tests. The DB is
# reached at the scratch Postgres container address (no port forwarder). Captures the core, bridge,
# ai-adapter and stub logs, then `down -v` (project toolaah-cr188 only) and
# `git checkout -- compose.test.yml` on every exit path (trap).
#
# Run: bash evidence/CR-188/run.sh [worktree] 2>&1 | tee evidence/CR-188/run.log
# CR188_OUT overrides where the <service>.log files go (default evidence/CR-188).
# Any Postgres URL is masked in the output; no password is printed.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR188_OUT:-"$ROOT/evidence/CR-188"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR188_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR188_LOCKED=1 CR188_OUT="$OUT" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr188 -f compose.test.yml --profile full)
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
  echo "\$ docker compose -p toolaah-cr188 ps -a (expect no containers)"
  docker compose -p toolaah-cr188 ps -a 2>&1
}
trap cleanup EXIT

echo "run: live U3.01 replay with the FR-68 premium ask for a booking saved awaiting premium (CR-188)"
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
echo "\$ sed: name: toolaah-test -> toolaah-cr188; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr188/' \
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
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
echo "\$ ${DC[*]} restart toolaah-core && ${DC[*]} up -d --wait --no-deps toolaah-core"
"${DC[@]}" restart toolaah-core 2>&1 | mask
"${DC[@]}" up -d --wait --no-deps toolaah-core 2>&1 | mask
echo "core restart exit: ${PIPESTATUS[0]}"

echo
echo "## core-bin wired-flow and codec tests on the scratch Postgres (require mode)"
# The superuser: full_db applies every contracts/sql file, which creates roles and grants.
TOOLAAH_TEST_DB_URL="postgres://postgres:$(tr -d '\r\n' < tests/.secrets/pg_super_password)@$pg_ip:5432/toolaah_test"
export TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1
echo "(TOOLAAH_REQUIRE_PG=1 TOOLAAH_TEST_DB_URL=postgres://*** for the next commands)"
echo "\$ cargo test --locked -p toolaah-core-bin --test wire_wa_flow --test wa_intent_codec"
wire_out=$(cargo test --locked -p toolaah-core-bin --test wire_wa_flow --test wa_intent_codec 2>&1)
wire=$?
grep -E '^(test |running|test result|failures|---- |thread )|SKIP' <<<"$wire_out" | mask
echo "SKIP db lines: $(grep -c 'SKIP db' <<<"$wire_out")"
echo "wire tests exit: $wire"
[ "$wire" = 0 ] || failed=1
unset TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG

echo
echo "## Settings before the replay (fr60_bullion_jid, default_issuer, ai.chain.wa_intent)"
sql="select key, ver, value from setting where key in ('fr60_bullion_jid', 'default_issuer', 'ai.chain.wa_intent') order by key, ver"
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
sql="select key, ver, value from setting where key in ('fr60_bullion_jid', 'default_issuer', 'ai.chain.wa_intent') order by key, ver"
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
sql="select kind, state, count(*) n, count(distinct claim_key) claim_keys, left($(printf "$fold" "payload::text"), 120) payload from ask where claim_key like '%RPL%' group by 1, 2, 5 order by 1, 2, 5"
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
       (select count(*) from ask a where a.claim_key in (select msg_id from c c2 where c2.k = m.k and c2.nonce in (select nonce from runs))) asks,
       (select string_agg(distinct left(o.payload->>'text', 60), ' | ') from outbox o where o.kind = 'wa_reply' and o.payload->>'reply_to' in (select msg_id from c c2 where c2.k = m.k and c2.nonce in (select nonce from runs))) reply_text
  from m left join c on c.k = m.k and c.nonce in (select nonce from runs)
 group by m.k, m.case_id, m.msg, m.path order by m.k"
echo "\$ psql -c \"<per-message claim, trade, 👍, reply and ask counts; query in run.sh>\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## CR-188 target case: the trades GC-03a wrote, over every full-corpus replay"
sql="with m(k, case_id, msg, path) as (values $map),
c as (select substring(key from '(RPL[0-9A-F]+N[0-9]+)') msg_id,
             substring(key from 'RPL([0-9A-F]+)N[0-9]+') nonce,
             substring(key from 'RPL[0-9A-F]+N([0-9]+)')::int k
        from msg_claim where key ~ 'RPL[0-9A-F]+N[0-9]+'),
runs as (select nonce from c group by nonce having max(k) >= (select max(k) from m))
select m.case_id, t.side, cm.code commodity, t.qty, cm.base_unit, t.qty_packages, t.pricing_type,
       t.trade_type, t.price_state, t.premium_paise, t.mcx_paise, t.gst_incl_price_paise,
       t.promised_date, left(t.tax_profile::text, 120) tax_profile, count(*) n
  from m join c on c.k = m.k and c.nonce in (select nonce from runs)
  join trade t on t.src_msg_id = c.msg_id join commodity cm on cm.id = t.commodity_id
 where m.case_id = 'GC-03a'
 group by 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14 order by 1"
echo "\$ psql -c \"<trade fields of the CR-188 target case; query in run.sh>\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## CR-188 premium asks: kind, state, payload and the question reply (replay ids folded to RPL*)"
sql="select a.kind, a.state, count(*) n, count(distinct a.claim_key) claim_keys, regexp_replace(left(a.payload::text, 120), '\"trade_id\": [0-9]+, \"trade_ref\": \"[^\"]*\"', '\"trade_id\": *, \"trade_ref\": *', 'g') payload, (select string_agg(distinct regexp_replace(o.payload->>'text', '^Q-[0-9]+', 'Q-*'), ' | ') from outbox o where o.kind = 'wa_reply' and o.payload->>'reply_to' in (select claim_key from ask a2 where a2.payload->>'reason' = 'premium')) question from ask a where a.payload->>'reason' = 'premium' group by 1, 2, 5 order by 1, 2"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask
sql="select (select count(*) from ask a where a.payload->>'reason' = 'premium') premium_asks, (select count(distinct a.payload->>'trade_id') from ask a where a.payload->>'reason' = 'premium') distinct_trades, (select count(*) from trade t where t.pricing_type = 'FIXED_MCX' and t.premium_paise is null and t.trade_type = 'INCOMPLETE' and t.source = 'wa') awaiting_wa_trades, (select count(*) from ask a join trade t on t.id = (a.payload->>'trade_id')::bigint where a.payload->>'reason' = 'premium' and (t.trade_type <> 'INCOMPLETE' or t.version <> 1)) changed_after_ask"
echo "\$ psql -c \"$sql\""
"${PSQL[@]}" -c "$sql" 2>&1 | mask

echo
echo "## wa_react reactions by emoji (replay messages)"
sql="select payload->>'emoji' emoji, count(*) from outbox where kind = 'wa_react' and payload->>'reply_to' like '%RPL%' group by 1 order by 1"
echo "\$ psql -c \"$sql\""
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
echo "## ai-adapter extract lines in the core log (job, claim key, provider, attempts)"
echo "\$ grep -c 'ai-adapter extract' $OUT/toolaah-core.log"
grep -c 'ai-adapter extract' "$OUT/toolaah-core.log"
echo "# Per corpus message (N<k> mapped to its case as in the diagnostics above): extract count and"
echo "# outcomes over every replay of it."
python3 -I - "$ROOT/tests/golden/booking" "$OUT/toolaah-core.log" <<'PY'
import collections, json, pathlib, re, sys
cases = [json.loads(p.read_text()) for p in pathlib.Path(sys.argv[1]).glob("gc-*.json")]
names, k = {}, 0
for c in sorted(cases, key=lambda c: c["id"]):
    msgs = c["wa_msg_json"] if isinstance(c["wa_msg_json"], list) else [c["wa_msg_json"]]
    for i, _ in enumerate(msgs, 1):
        k += 1
        names[k] = f"{c['id']} msg {i} ({c.get('path', '')})"
    if (c.get("given") or {}).get("seed_bars"):
        break
lines = collections.defaultdict(list)
for line in pathlib.Path(sys.argv[2]).read_text(errors="replace").splitlines():
    m = re.search(r"ai-adapter extract job=\S+ claim_key=RPL([0-9A-F]+)N([0-9]+) attempt_id=\d+: (.*)$", line)
    if m:
        lines[m.group(1)].append((int(m.group(2)), m.group(3)))
# Only runs that reached 3 or more distinct AI-path messages are full-corpus runs (numbered in
# corpus order); single-case tests number from N1 and are left out.
full = [n for n, ls in lines.items() if len({k for k, _ in ls}) >= 3]
print(f"full-corpus runs with extract lines: {len(full)} of {len(lines)} nonces")
seen = collections.defaultdict(collections.Counter)
for n in full:
    for k, outcome in lines[n]:
        if k in names:
            seen[k][outcome] += 1
for k in sorted(seen):
    for outcome, n in sorted(seen[k].items()):
        print(f"{names[k]:32} {n:3}x {outcome}")
PY
echo "\$ grep 'ai-adapter extract' $OUT/toolaah-core.log | sed 's/claim_key=[^ ]*/claim_key=*/' | sort | uniq -c"
grep 'ai-adapter extract' "$OUT/toolaah-core.log" | sed -E 's/^[^|]*\| //; s/claim_key=[^ ]*/claim_key=*/' | sort | uniq -c | sort -rn | head -20

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
