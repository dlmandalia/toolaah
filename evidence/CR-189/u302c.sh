#!/usr/bin/env bash
# CR-189 evidence run (D-669), U3.02c: evidence/CR-186/run.sh copied unchanged but for the
# scratch project (toolaah-cr189), its env names (CR189U_*) and the output dir (default
# evidence/CR-189/u302c); it checks that the CR-189 re-allot changes keep U3.02c passing.
# The CR-186 header follows.
# CR-186 evidence run (D-666): the U3.02c flows on the PC stack with core on the real clock, on a
# scratch database seeded with free silver stock, re-allot triggered by the product (CR-185).
# A copy of evidence/CR-184/run.sh, itself a copy of evidence/CR-183/run.sh (same driver
# tests/e2e/latency/ui/real_clock.rs, live test latency_ui::ui::live::u3_02c_real_clock,
# SAMPLE_N = 200 attempts per flow, save then dashboard then re-allot; same U302C_* test env, lock,
# secrets, build, log capture and trap). The differences: the scratch project is toolaah-cr189,
# the script's own env names are CR189U_* (CR183_* there), the output dir defaults to
# evidence/CR-186, one stock seed step (440 bars here, 220 in CR-184), and the outbox checks
# after the run.
# The TEMPORARY compose.test.yml edit is the CR-183 one: the top-level `name:` becomes
# toolaah-cr189, the two lines that publish 127.0.0.1:55432 are removed (so the shared project
# and its Postgres are untouched), and toolaah-core gets `environment: TOOLAAH_TEST_REAL_CLOCK=1`
# (core keeps Mode::Test but runs AppState.clock on SystemClock, CR-183). The DB is reached at
# the scratch toolaah-postgres container address (TOOLAAH_REPLAY_DB_ADDR).
# Stock seed (CR-184): the driver's re-allot trade is one silver peti (qty "300000" = 30 kg at
# 1e-4 kg, SILVER_PETI_QTY_E4), and a re-allot is infeasible with no free bar (CR-183 defect a);
# tests/site/seed.sql seeds no stock. So after the legal_entity insert and before the live test,
# one psql transaction on the scratch DB (as postgres, through `docker compose exec -T
# toolaah-postgres psql`) inserts: one supplier party U302C-SUPPLIER under the run's legal entity
# and its party_role 'supplier'; one silver buy seed trade U302C-SEED (source 'ui') from it; one
# receipt on that trade; and 440 bars (generate_series), commodity 1, weight 300000, lot U302C-LOT
# seq 1..440, distinct bar_no, brand U302C, supplier_party_id = the party, receipt_id = the
# receipt. No allocation row is inserted. The script then logs the free 30 kg silver bar count
# and the allocation count, and stops before the live test when fewer than 440 bars are free.
# 440, not 220: since CR-185 every API trade takes one bar on its create's re-allot, and the
# save flow's 200 creates plus the re-allot flow's 200 creates need 400 (10% headroom kept).
# After the run it logs the COMMITTED allocation count and the free bars left.
# Re-allot trigger: the product's own. A trade create and a trade edit each write a `reallot`
# outbox row in the save transaction and wake the worker (CR-185); the driver writes nothing to
# the DB. It reads the `metric_latency` `path = 'reallot'` rows only: per sample it waits for the
# create's own row, re-reads the trade's version with GET /v1/trades/{id} (that re-allot bumps
# it), then PATCHes and takes the one new row; its pickup includes up to one 1 s worker recheck
# (holding::RECHECK). After the run the script prints the reallot outbox total, the API trade
# count, the duplicate (trade_id, version) count (expect 0) and the most reallot rows for one
# trade (expect at most 2: one create, one edit). No fake clock is set or moved by this script
# or the driver (no call to
# the test clock endpoint). The stack seeds no legal entity and core has no create route, so
# one master row is inserted by SQL and its id passed as U302C_LEGAL_ENTITY_ID.
# The script prints the composed toolaah-core environment, and the trap greps toolaah-core.log
# for core's real-clock boot line. The trap captures the core, bridge, ai-adapter and stub logs,
# then `down -v` (project toolaah-cr189 only) and `git checkout -- compose.test.yml` on every
# exit path, and prints the project's containers and volumes (expect none).
#
# Run: bash evidence/CR-189/u302c.sh [worktree] 2>&1 | tee evidence/CR-189/u302c/run.log
# CR189U_OUT overrides where the <service>.log files and summary.json go (default
# evidence/CR-186). The summary is written also when the run fails; it never goes to
# evidence/U3.02c/ from here. Any Postgres URL is masked in the output.
set -uo pipefail

ROOT=${1:-"$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"}
OUT=${CR189U_OUT:-"$ROOT/evidence/CR-189/u302c"}
LOCK=/home/dipen/.toolaah-factory/live-u322.lock
cd "$ROOT"

if [ -z "${CR189U_LOCKED:-}" ]; then
  mkdir -p "$(dirname "$LOCK")"
  echo "\$ flock $LOCK bash $0 $ROOT"
  CR189U_LOCKED=1 CR189U_OUT="$OUT" exec flock "$LOCK" bash "$0" "$ROOT"
fi

mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
# The start of core's CR-183 boot line (app.rs run_test_clock_prod).
BOOT='toolaah-core-bin: WARN clock: TOOLAAH_TEST_REAL_CLOCK=1, the test stack runs on the real SystemClock;'
# The project is always named on the command line, so `down -v` never reaches toolaah-test.
DC=(docker compose -p toolaah-cr189 -f compose.test.yml --profile full)

cleanup() {
  echo
  echo "## container logs (before down)"
  mkdir -p "$OUT"
  for svc in toolaah-core toolaah-wa-bridge toolaah-ai-adapter toolaah-gowa-stub; do
    echo "\$ ${DC[*]} logs --no-color $svc > $OUT/$svc.log"
    "${DC[@]}" logs --no-color "$svc" 2>&1 | mask > "$OUT/$svc.log"
    echo "$(wc -l < "$OUT/$svc.log") lines"
  done
  echo "\$ grep -F '$BOOT' $OUT/toolaah-core.log (expect the boot line once)"
  grep -F "$BOOT" "$OUT/toolaah-core.log"
  echo "boot line count: $(grep -cF "$BOOT" "$OUT/toolaah-core.log")"
  echo
  echo "## down (trap)"
  echo "\$ ${DC[*]} down -v"
  "${DC[@]}" down -v 2>&1 | mask
  echo "down exit: ${PIPESTATUS[0]}"
  echo "\$ git checkout -- compose.test.yml"
  git checkout -- compose.test.yml
  echo "\$ git status --porcelain -- compose.test.yml (expect empty)"
  git status --porcelain -- compose.test.yml
  echo "\$ docker compose -p toolaah-cr189 ps -a (expect no containers)"
  docker compose -p toolaah-cr189 ps -a 2>&1
  echo "\$ docker volume ls --filter label=com.docker.compose.project=toolaah-cr189 -q (expect empty)"
  docker volume ls --filter label=com.docker.compose.project=toolaah-cr189 -q 2>&1
}
trap cleanup EXIT

echo "run: U3.02c save, dashboard, re-allot, real clock, core on SystemClock, seeded silver stock, 200 attempts per flow (CR-189)"
echo "re-allot trigger: product-written \`reallot\` outbox rows of the trade create and the save, which wake the worker (CR-185); the driver writes nothing to the DB"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
COMMIT=$(git rev-parse HEAD)
echo "checkout: $COMMIT ($(git branch --show-current)), base origin/main $(git rev-parse --short origin/main)"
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
echo "\$ sed: name: toolaah-test -> toolaah-cr189; drop the toolaah-postgres ports: and 127.0.0.1:55432 lines; toolaah-core environment: TOOLAAH_TEST_REAL_CLOCK=1"
sed -i -e 's/^name: toolaah-test$/name: toolaah-cr189/' \
  -e '/^    ports:$/{N;/127\.0\.0\.1:55432:5432/d}' \
  -e '/^    image: toolaah-core:test$/a\    environment:\n      - TOOLAAH_TEST_REAL_CLOCK=1' compose.test.yml
git diff --no-color -- compose.test.yml
echo "\$ ${DC[*]} config toolaah-core (environment only)"
"${DC[@]}" config toolaah-core 2>&1 | mask | sed -n '/^    environment:/,/^    [a-z_]*:/p' | sed '$d'

echo
echo "## up --wait"
echo "\$ ${DC[*]} up -d --wait"
"${DC[@]}" up -d --wait 2>&1 | mask
up=${PIPESTATUS[0]}
echo "up --wait exit: $up"
[ "$up" = 0 ] || exit 1
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Image}}\t{{.Status}}' 2>&1 | mask
echo "\$ ss -ltn | grep -c ':55432 ' (expect 0: 55432 is not published)"
ss -ltn 2>/dev/null | grep -c ':55432 '

pg_id=$("${DC[@]}" ps -q toolaah-postgres)
pg_ip=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' "$pg_id" | awk '{print $1}')
export TOOLAAH_REPLAY_DB_ADDR="$pg_ip:5432"
echo "TOOLAAH_REPLAY_DB_ADDR=$TOOLAAH_REPLAY_DB_ADDR (scratch toolaah-postgres container)"

echo
echo "## image digests of the running containers (docker image inspect)"
DIGESTS=""
for c in $("${DC[@]}" ps -q); do
  name=$(docker inspect --format '{{.Name}}' "$c")
  ref=$(docker inspect --format '{{.Config.Image}}' "$c")
  id=$(docker image inspect --format '{{.Id}}' "$(docker inspect --format '{{.Image}}' "$c")")
  echo "$name $ref $id"
  case ",$DIGESTS," in *",$id,"*) ;; *) DIGESTS="${DIGESTS:+$DIGESTS,}$id" ;; esac
done

echo
echo "## legal entity for the run's counterparty (the stack seeds none)"
sql="insert into legal_entity (name, gstin) select 'U302C LKS', '24AAAAA0000A1Z5' where not exists (select 1 from legal_entity where name = 'U302C LKS'); select id from legal_entity where name = 'U302C LKS';"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -At -U postgres -d toolaah_test -c \"$sql\""
LE=$("${DC[@]}" exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$sql" 2>&1 | mask | tail -n 1)
echo "legal_entity id: $LE"
case "$LE" in ''|*[!0-9]*) echo "no legal entity id"; exit 1 ;; esac

echo
echo "## silver stock seed (CR-184; scratch DB only, one transaction, no allocation rows)"
seed_sql="begin;
with p as (
  insert into party (code, display_name, legal_entity_id)
  values ('U302C-SUPPLIER', 'U3.02c seed supplier', $LE) returning id
), pr as (
  insert into party_role (party_id, role) select id, 'supplier' from p returning party_id
), t as (
  insert into trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, qty_packages,
                     premium_paise, mcx_paise, tax_profile, price_state, serial, ref, source, trade_day)
  select 'buy', 'NORMAL', 'FIXED_MCX', p.id, 1, 132000000, 440, 50000, 15016900, '{}'::jsonb,
         'OPEN_PRICED',
         (select coalesce(max(serial), 0) + 1 from trade where commodity_id = 1 and side = 'buy'),
         'U302C-SEED', 'ui', current_date
  from p returning id, counterparty_id
), r as (
  insert into receipt (trade_id, received_at) select id, now() from t returning id
)
insert into bar (commodity_id, lot, seq, bar_no, weight, receipt_id, brand, supplier_party_id)
select 1, 'U302C-LOT', g, 'U302C-' || lpad(g::text, 3, '0'), 300000, r.id, 'U302C', t.counterparty_id
from r, t, generate_series(1, 440) as g;
commit;"
echo "\$ ${DC[*]} exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c \"$seed_sql\""
"${DC[@]}" exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$seed_sql" 2>&1 | mask
seed_rc=${PIPESTATUS[0]}
echo "seed exit: $seed_rc"
[ "$seed_rc" = 0 ] || exit 1

echo
echo "## seed check (before the live test)"
FREE_SQL="select count(*) from bar b where commodity_id = 1 and weight = 300000 and not exists (select 1 from allocation a where a.bar_id = b.id and a.state <> 'REVERSED')"
ALLOC_SQL="select count(*) from allocation"
echo "\$ psql -c \"$FREE_SQL\""
FREE=$("${DC[@]}" exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$FREE_SQL" 2>&1 | mask | tail -n 1)
echo "free silver bars (30 kg, no live allocation): $FREE"
echo "\$ psql -c \"$ALLOC_SQL\""
ALLOCS=$("${DC[@]}" exec -T toolaah-postgres psql -X -At -v ON_ERROR_STOP=1 -U postgres -d toolaah_test -c "$ALLOC_SQL" 2>&1 | mask | tail -n 1)
echo "allocation rows: $ALLOCS"
case "$FREE" in ''|*[!0-9]*) echo "free bar count unreadable"; exit 1 ;; esac
[ "$FREE" -ge 440 ] || { echo "fewer than 440 free silver bars; not starting the live test"; exit 1; }

echo
echo "## metric_latency and reallot outbox rows before the run"
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test \
  -c "select path, outcome, count(*) from metric_latency group by 1, 2 order by 1, 2" \
  -c "select state, count(*) from outbox where kind = 'reallot' group by 1 order by 1" 2>&1 | mask

echo
echo "## U3.02c live run (real clock; save, dashboard, re-allot)"
mkdir -p "$OUT"
SUMMARY="$OUT/summary.json"
rm -f "$SUMMARY"
echo "\$ U302C_COMMIT=$COMMIT U302C_IMAGE_DIGESTS=$DIGESTS U302C_SUMMARY_OUT=$SUMMARY U302C_LEGAL_ENTITY_ID=$LE cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture"
start=$(date +%s)
U302C_COMMIT=$COMMIT U302C_IMAGE_DIGESTS=$DIGESTS U302C_SUMMARY_OUT=$SUMMARY U302C_LEGAL_ENTITY_ID=$LE \
  cargo test -p toolaah-e2e latency_ui::ui::live -- --ignored --test-threads=1 --nocapture 2>&1 \
  | grep -v '^\s*Compiling' | mask
e2e=${PIPESTATUS[0]}
echo "live test exit: $e2e ($(( $(date +%s) - start )) s)"
[ "$e2e" = 0 ] || failed=1
if [ -f "$SUMMARY" ]; then echo "summary: $SUMMARY"; cat "$SUMMARY"; echo; else echo "summary: not written"; fi
"${DC[@]}" ps -a --format 'table {{.Service}}\t{{.Status}}' 2>&1 | mask

echo
echo "## metric_latency and reallot outbox rows after the run"
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test \
  -c "select path, outcome, count(*) from metric_latency group by 1, 2 order by 1, 2" \
  -c "select state, count(*) from outbox where kind = 'reallot' group by 1 order by 1" 2>&1 | mask

echo
echo "## allocations and free silver bars after the run (one bar COMMITTED per ok re-allot)"
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test \
  -c "select state, count(*) from allocation group by 1 order by 1" \
  -c "select count(*) as committed_allocations from allocation where state = 'COMMITTED'" \
  -c "select count(*) as free_silver_bars from bar b where commodity_id = 1 and weight = 300000 and not exists (select 1 from allocation a where a.bar_id = b.id and a.state <> 'REVERSED')" 2>&1 | mask

echo
echo "## reallot outbox checks after the run (product rows only: one per create, one per edit)"
"${DC[@]}" exec -T toolaah-postgres psql -X -U postgres -d toolaah_test \
  -c "select count(*) as reallot_outbox_rows from outbox where kind = 'reallot'" \
  -c "select count(*) as api_trades from trade where ref <> 'U302C-SEED'" \
  -c "select count(*) - count(distinct (payload->>'trade_id', payload->>'version')) as duplicate_rows from outbox where kind = 'reallot'" \
  -c "select coalesce(max(n), 0) as max_reallot_rows_per_trade from (select count(*) as n from outbox where kind = 'reallot' group by payload->>'trade_id') c" 2>&1 | mask

echo
echo "result: $([ "$failed" = 0 ] && echo PASS || echo FAIL)"
exit "$failed"
