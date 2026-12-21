#!/usr/bin/env bash
# CR-195 (D-675, G7 F-3 / C-053): 5-yr pending-delivery bench on an existing compose stack.
#
#   bash ops/bench/pending_delivery/run.sh <project> [--out <dir>] [--trades N] [--parties N]
#        [--callers N] [--burst-n N] [--serial-n N] [--core-url URL]
#
# On the stack of compose project <project> (containers labelled
# com.docker.compose.project=<project>, nothing else is touched) it:
#   1. seeds, as postgres in toolaah-postgres, a 5-year regular-trade set (plain SQL,
#      triggers enabled; skipped if this bench's rows are already there), then ANALYZE;
#   2. runs EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT) of the statement in
#      crates/toolaah-read/src/pending_delivery/report.sql as toolaah_app, inside the
#      report transaction (BEGIN_SQL + STATEMENT_TIMEOUT_SQL, read from store.rs), all
#      parties ($1 null) and the seeded party with the most trades;
#   3. times the party-filtered report transaction serially in SQL, the all-party HTTP
#      route serially, then burst20 over HTTP while sampling pg_stat_activity;
#   4. writes <out>/summary.json (pd.py summary) and the raw inputs next to it.
#
# Thresholds: only 04-lld/10-delta-v053-budgets.md §1 (non-queued p95 <= 1 s, 2 permits).
# Exit: 0 pass, 1 a verdict failed, 2 usage or guard error (no file written), 3 a tool failed.
# Any Postgres URL is masked in the output.
set -uo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../.." && pwd)
driver="$here/pd.py"
REPORT_SQL_FILE="$root/crates/toolaah-read/src/pending_delivery/report.sql"
STORE_RS="$root/crates/toolaah-read/src/pending_delivery/store.rs"
DB=toolaah_test

die() { echo "run.sh: $1" >&2; exit "${2:-3}"; }
mask() { sed -E 's#postgres(ql)?://[^ "]*#postgres://***#g'; }
usage() {
  cat <<'EOF'
Usage: bash ops/bench/pending_delivery/run.sh <project> [options]

  <project>        compose project of a running test stack (required); refused:
                   toolaah-test, rakazo*, bullion*, toolaah-rsc-pg
  --out <dir>      output dir (default evidence/CR-195)
  --trades N       seeded trades, >= 50000 (default 50400)
  --parties N      seeded client parties, >= 50 (default 60)
  --callers N      burst callers (default 20)
  --burst-n N      burst requests, >= 200 (default 200)
  --serial-n N     serial runs per pass, >= 20 (default 20)
  --core-url URL   core base URL (default: the host port docker publishes for
                   the project's toolaah-core 8080/tcp)
  --e2e-precondition
                   only make sure legal_entity id 1 exists (the e2e suite's
                   LEGAL_ENTITY_ID; tests/site/seed.sql has none), then exit 0;
                   run it before the e2e suite, before the seed

Exit: 0 pass, 1 a verdict failed, 2 usage or guard error, 3 a tool failed.
EOF
}

# ---------------------------------------------------------------- args (no writes)
project=''
out="$root/evidence/CR-195"
trades=50400
parties=60
callers=20
burst_n=200
serial_n=20
core_url=''
precondition=0
while (($#)); do
  case $1 in
    -h | --help) usage; exit 0 ;;
    --e2e-precondition) precondition=1; shift ;;
    --out | --trades | --parties | --callers | --burst-n | --serial-n | --core-url)
      (($# >= 2)) || { usage >&2; die "$1 needs a value" 2; }
      case $1 in
        --out) out=$2 ;;
        --trades) trades=$2 ;;
        --parties) parties=$2 ;;
        --callers) callers=$2 ;;
        --burst-n) burst_n=$2 ;;
        --serial-n) serial_n=$2 ;;
        --core-url) core_url=$2 ;;
      esac
      shift 2 ;;
    -*) usage >&2; die "unknown option $1" 2 ;;
    *)
      [[ -z $project ]] || die "one project only (got $project and $1)" 2
      project=$1
      shift ;;
  esac
done
[[ -n $project ]] || { usage >&2; die "missing <project>" 2; }
[[ $project =~ ^[a-z0-9][a-z0-9_-]*$ ]] || die "refused: project name '$project' is not a compose project name" 2

# Guard (spec Requirement 3): never the shared or foreign stacks.
case $project in
  toolaah-test | rakazo* | bullion* | toolaah-rsc-pg)
    die "refused: project '$project' is protected (toolaah-test, rakazo*, bullion*, toolaah-rsc-pg); use a scratch project such as toolaah-cr195" 2 ;;
esac

for v in trades parties callers burst_n serial_n; do
  [[ ${!v} =~ ^[0-9]+$ ]] || die "--${v//_/-} must be a whole number" 2
done
((trades >= 50000)) || die "--trades must be >= 50000 (issue #936)" 2
((parties >= 50)) || die "--parties must be >= 50" 2
((callers >= 1)) || die "--callers must be >= 1" 2
((burst_n >= 200)) || die "--burst-n must be >= 200 (issue #936)" 2
((serial_n >= 20)) || die "--serial-n must be >= 20" 2
[[ -z $core_url || $core_url =~ ^http://[A-Za-z0-9.:-]+$ ]] || die "--core-url must be http://host:port" 2

# ---------------------------------------------------------------- stack
command -v python3 >/dev/null || die "python3 not found" 3
command -v docker >/dev/null || die "docker not found" 3

container() {
  docker ps -q --filter "label=com.docker.compose.project=$project" \
    --filter "label=com.docker.compose.service=$1"
}
pg=$(container toolaah-postgres) || die "docker ps failed" 3
core=$(container toolaah-core) || die "docker ps failed" 3
[[ -n $pg ]] || die "project $project has no running toolaah-postgres (bring the stack up first)" 2
[[ -n $core ]] || die "project $project has no running toolaah-core (bring the stack up first)" 2
[[ $(wc -w <<<"$pg") == 1 ]] || die "project $project has more than one toolaah-postgres" 3
if [[ -z $core_url ]]; then
  hp=$(docker port "$core" 8080/tcp | head -1) || die "docker port failed" 3
  [[ -n $hp ]] || die "toolaah-core of $project publishes no 8080/tcp port; pass --core-url" 2
  core_url="http://${hp/0.0.0.0/127.0.0.1}"
fi

# The exact report text and transaction prologue the product uses.
[[ -f $REPORT_SQL_FILE && -f $STORE_RS ]] || die "report.sql / store.rs not found under $root/crates" 3
report_sql=$(python3 -I -c 'import sys; s = open(sys.argv[1]).read().strip(); print(s[:-1] if s.endswith(";") else s)' "$REPORT_SQL_FILE") || die "cannot read report.sql" 3
begin_sql=$(sed -nE 's/^pub const BEGIN_SQL: &str = "(.*)";$/\1/p' "$STORE_RS")
timeout_sql=$(sed -nE 's/^pub const STATEMENT_TIMEOUT_SQL: &str = "(.*)";$/\1/p' "$STORE_RS")
[[ -n $begin_sql && -n $timeout_sql ]] || die "BEGIN_SQL / STATEMENT_TIMEOUT_SQL not found in store.rs" 3
# pg_stat_activity marker: the first non-empty line of report.sql, whitespace-normalised, cut
# to 60 characters. Core sends report.sql inside an outer projection
# (`select r.g_party = 1 ... from ( <report.sql> ) r`), so the line is in the first 1 kB.
marker=$(python3 -I -c '
import sys
ls = [l for l in open(sys.argv[1]).read().splitlines() if l.strip()]
print(" ".join(ls[0].split())[:60] if ls else "")' "$REPORT_SQL_FILE") || die "cannot read report.sql" 3
[[ -n $marker ]] || die "report.sql is empty" 3

psql_as() { # psql_as <role> [psql args]: stdin script against the project's primary
  local role=$1
  shift
  docker exec -i "$pg" psql -X -q -v ON_ERROR_STOP=1 -U "$role" -d "$DB" "$@"
}

# ---------------------------------------------------------------- e2e precondition
# tests/e2e/outbound/api.rs creates parties with LEGAL_ENTITY_ID = 1 ("seeded legal entity the
# stack provides"), but tests/site/seed.sql seeds no legal_entity, so on a fresh stack every
# POST /v1/parties is 422 legal_entity_id unknown (evidence/CR-195/defects.md row d). One
# row, only when the table is empty, so that it gets identity 1. No other write.
if ((precondition)); then
  sql="insert into legal_entity (name, gstin) select 'CR195 LKS', '27AACCR0195L1Z5' where not exists (select 1 from legal_entity)"
  echo "\$ psql -U postgres -c \"$sql\""
  psql_as postgres -c "$sql" || die "precondition insert failed" 3
  le=$(psql_as postgres -At -c "select id || ' ' || name from legal_entity where id = 1") || die "psql failed" 3
  [[ -n $le ]] || die "legal_entity id 1 is absent and the table is not empty" 3
  echo "legal_entity id 1: ${le#* }"
  exit 0
fi

mkdir -p "$out" || die "cannot create $out" 3
commit=$(git -C "$root" rev-parse HEAD 2>/dev/null || echo unknown)
run_date=$(date -u +%FT%TZ)
os_name="$(uname -srm) / $( (. /etc/os-release && echo "$PRETTY_NAME") 2>/dev/null)"

echo "bench: CR-195 pending-delivery (04-lld/10-delta-v053-budgets.md §1)"
echo "project: $project  core: $core_url  postgres: $(docker inspect -f '{{.Name}} {{.Config.Image}}' "$pg" | sed 's#^/##')"
echo "commit: $commit  date: $run_date  os: $os_name"
echo "BEGIN_SQL: $begin_sql"
echo "STATEMENT_TIMEOUT_SQL: $timeout_sql"
echo "report.sql: $(wc -c <"$REPORT_SQL_FILE") bytes, sha256 $(sha256sum "$REPORT_SQL_FILE" | cut -c1-16)"

# ---------------------------------------------------------------- 1. seed
echo
echo "## seed (as postgres, plain SQL, triggers enabled)"
present=$(psql_as postgres -At -c "select count(*) from trade where ref like 'CR195-%'") || die "psql failed" 3
if ((present > 0)); then
  echo "seed present: $present CR195 trades on this stack, not re-seeded"
else
  t0=$(date +%s)
  psql_as postgres -v trades="$trades" -v parties="$parties" <<'SQL' 2>&1 | mask
\set ON_ERROR_STOP 1
BEGIN;
SELECT setseed(0.195);

-- Bench-owned legal entity and client parties CR195P001..
CREATE TEMP TABLE cr195_le ON COMMIT DROP AS
  WITH le AS (INSERT INTO legal_entity (name, gstin) VALUES ('CR195 BENCH', '27AACCR0195B1Z5') RETURNING id)
  SELECT id FROM le;
CREATE TEMP TABLE cr195_party ON COMMIT DROP AS
  WITH p AS (
    INSERT INTO party (code, display_name, legal_entity_id)
    SELECT 'CR195P' || lpad(g::text, 3, '0'), 'CR195 BENCH ' || lpad(g::text, 3, '0'), le.id
    FROM generate_series(1, :parties) g, cr195_le le
    RETURNING id, code)
  SELECT row_number() OVER (ORDER BY id) AS n, id FROM p;
INSERT INTO party_role (party_id, role) SELECT id, 'client' FROM cr195_party;

-- Trade plan: trade_day uniform over the 5 years ending today; party skewed (party 1
-- busiest); ~5% 'No date'; promised 0..30 days after the trade day; qty 1..100 kg
-- (1 kg = 10000). Delivery mode: older than 90 days -> 95% delivered, else 50/50
-- pending / part; the last 90 days -> 40% pending, 40% part, 20% delivered.
CREATE TEMP TABLE cr195_plan ON COMMIT DROP AS
SELECT g,
       p.id AS party_id,
       CASE WHEN r.side < 0.5 THEN 'buy' ELSE 'sell' END AS side,
       r.day AS trade_day,
       CASE WHEN r.nodate < 0.05 THEN NULL ELSE r.day + (r.prom * 30)::int END AS promised,
       (1 + floor(r.kg * 100))::bigint * 10000 AS qty,
       CASE
         WHEN r.day < current_date - 90 THEN
           CASE WHEN r.mode < 0.95 THEN 'delivered' WHEN r.mode < 0.975 THEN 'pending' ELSE 'part' END
         ELSE
           CASE WHEN r.mode < 0.4 THEN 'pending' WHEN r.mode < 0.8 THEN 'part' ELSE 'delivered' END
       END AS mode,
       r.split < 0.5 AS two_bars,
       0.2 + 0.6 * r.frac AS frac
FROM generate_series(1, :trades) g
CROSS JOIN LATERAL (
  SELECT random() AS side, random() AS nodate, random() AS prom, random() AS kg,
         random() AS mode, random() AS split, random() AS frac,
         (current_date - (interval '5 years')::interval)::date
           + floor(random() * ((current_date - (current_date - interval '5 years')::date) + 1))::int AS day,
         1 + floor(power(random(), 2) * :parties)::int AS pn
  WHERE g > 0) r
JOIN cr195_party p ON p.n = r.pn;

INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty,
                   tax_profile, promised_date, price_state, serial, ref, source, trade_day)
SELECT side, 'regular', 'FIXED_MCX', party_id, 1, qty, '{}'::jsonb, promised, 'OPEN_UNPRICED',
       2100000000 - g, 'CR195-' || g, 'ui', trade_day
FROM cr195_plan ORDER BY g;

-- Bars: delivered = 1 or 2 bars summing to qty; part = one bar of 20..80% of qty.
CREATE TEMP TABLE cr195_bar ON COMMIT DROP AS
SELECT row_number() OVER (ORDER BY t.id, b.k) AS seq, t.id AS trade_id, t.counterparty_id,
       b.weight, LEAST(current_date, p.trade_day + 2 + b.k) AS delivery_date
FROM cr195_plan p
JOIN trade t ON t.ref = 'CR195-' || p.g
CROSS JOIN LATERAL (
  SELECT 1 AS k, CASE
           WHEN p.mode = 'part' THEN GREATEST(1, LEAST(p.qty - 1, floor(p.qty * p.frac)::bigint))
           WHEN p.two_bars AND p.qty >= 20000 THEN p.qty / 2
           ELSE p.qty END AS weight
  UNION ALL
  SELECT 2, p.qty - p.qty / 2 WHERE p.mode = 'delivered' AND p.two_bars AND p.qty >= 20000) b
WHERE p.mode <> 'pending';

CREATE TEMP TABLE cr195_receipt ON COMMIT DROP AS
  WITH r AS (
    INSERT INTO receipt (trade_id, received_at)
    SELECT DISTINCT trade_id, now() FROM cr195_bar
    RETURNING id, trade_id)
  SELECT id, trade_id FROM r;

INSERT INTO bar (commodity_id, lot, seq, weight, receipt_id, brand, supplier_party_id)
SELECT 1, 'CR195', b.seq, b.weight, r.id, 'CR195', b.counterparty_id
FROM cr195_bar b JOIN cr195_receipt r USING (trade_id)
ORDER BY b.seq;

INSERT INTO allocation (bar_id, trade_id, state, delivery_date)
SELECT x.id, b.trade_id, 'RELEASED', b.delivery_date
FROM cr195_bar b JOIN bar x ON x.lot = 'CR195' AND x.seq = b.seq;

COMMIT;
SQL
  [[ ${PIPESTATUS[0]} == 0 ]] || die "seed failed" 3
  echo "seed: $(($(date +%s) - t0)) s"
fi
echo "\$ ANALYZE"
psql_as postgres -c 'ANALYZE' || die "ANALYZE failed" 3

# Seed counts from the rows themselves (RELEASED allocations vs booked qty).
seed_json=$(psql_as postgres -At <<'SQL'
WITH t AS (
  SELECT t.id, t.counterparty_id, t.side, t.trade_day, t.promised_date, t.qty,
         COALESCE((SELECT sum(b.weight) FROM allocation a JOIN bar b ON b.id = a.bar_id
                   WHERE a.trade_id = t.id AND a.state = 'RELEASED'), 0) AS delivered
  FROM trade t WHERE t.ref LIKE 'CR195-%'),
top AS (SELECT counterparty_id, count(*) AS n FROM t GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 1)
SELECT json_build_object(
  'trades', count(*),
  'parties', count(DISTINCT counterparty_id),
  'buy', count(*) FILTER (WHERE side = 'buy'),
  'sell', count(*) FILTER (WHERE side = 'sell'),
  'delivered', count(*) FILTER (WHERE delivered >= qty),
  'part_delivered', count(*) FILTER (WHERE delivered > 0 AND delivered < qty),
  'pending', count(*) FILTER (WHERE delivered = 0),
  'no_date', count(*) FILTER (WHERE promised_date IS NULL),
  'older_than_90d', count(*) FILTER (WHERE trade_day < current_date - 90),
  'older_than_90d_delivered', count(*) FILTER (WHERE trade_day < current_date - 90 AND delivered >= qty),
  'date_from', min(trade_day),
  'date_to', max(trade_day),
  'years', round(((max(trade_day) - min(trade_day)) / 365.25)::numeric, 2),
  'released_allocations', (SELECT count(*) FROM allocation a JOIN trade x ON x.id = a.trade_id
                           WHERE x.ref LIKE 'CR195-%' AND a.state = 'RELEASED'),
  'db_trades_total', (SELECT count(*) FROM trade),
  'top_party_id', (SELECT counterparty_id FROM top),
  'top_party_trades', (SELECT n FROM top))
FROM t;
SQL
) || die "seed count query failed" 3
printf '%s\n' "$seed_json" >"$out/seed.json"
echo "seed: $seed_json"
top_party=$(python3 -I -c 'import json,sys; print(int(json.load(open(sys.argv[1]))["top_party_id"]))' "$out/seed.json") \
  || die "no top party in seed.json" 3
counts=$(python3 -I -c '
import json, sys
s = json.load(open(sys.argv[1]))
print("trades=%(trades)s parties=%(parties)s delivered=%(delivered)s part_delivered=%(part_delivered)s "
      "pending=%(pending)s no_date=%(no_date)s range=%(date_from)s..%(date_to)s (%(years)s years)" % s)
' "$out/seed.json")

# ---------------------------------------------------------------- 2. EXPLAIN as toolaah_app
# plan_cache_mode = force_custom_plan: the prepared statement is planned with its
# actual $1, as the product's unnamed extended-protocol statement is.
explain() { # explain <file> <param literal> <title>
  {
    echo "# CR-195 5-yr pending-delivery EXPLAIN: $3"
    echo "# dataset: $counts"
    echo "# commit: $commit  date: $run_date  project: $project"
    echo "# statement: crates/toolaah-read/src/pending_delivery/report.sql, \$1 = $2"
    echo "# transaction: BEGIN; $begin_sql; $timeout_sql; EXECUTE; COMMIT"
    echo
    psql_as toolaah_app -e <<SQL 2>&1
select current_user;
SET plan_cache_mode = force_custom_plan;
PREPARE pd_report AS
$report_sql;
BEGIN;
$begin_sql;
$timeout_sql;
EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT) EXECUTE pd_report($2);
COMMIT;
SQL
  } >"$1"
}
echo
echo "## EXPLAIN as toolaah_app"
explain "$out/explain_5yr_all.txt" NULL "all parties (\$1 null)" || die "EXPLAIN all failed (see $out/explain_5yr_all.txt)" 3
explain "$out/explain_5yr_party.txt" "$top_party" "party-filtered (\$1 = $top_party, the seeded party with the most trades)" \
  || die "EXPLAIN party failed (see $out/explain_5yr_party.txt)" 3
grep -H -E 'Execution Time|^ toolaah_app$' "$out/explain_5yr_all.txt" "$out/explain_5yr_party.txt" | sed "s#^$out/##"

# ---------------------------------------------------------------- 3a. serial SQL, party-filtered
echo
echo "## serial party-filtered report transaction in SQL (n=$serial_n, toolaah_app; HTTP takes no party, R8)"
{
  echo "select current_user;"
  echo "SET plan_cache_mode = force_custom_plan;"
  echo "PREPARE pd_report AS"
  echo "$report_sql;"
  echo '\o /dev/null'
  echo '\timing on'
  for ((i = 0; i < serial_n; i++)); do
    echo "\\echo @run $i"
    echo "BEGIN;"
    echo "$begin_sql;"
    echo "$timeout_sql;"
    echo "EXECUTE pd_report($top_party);"
    echo "COMMIT;"
  done
} | psql_as toolaah_app >"$out/serial_sql.txt" 2>&1 || die "serial SQL failed (see $out/serial_sql.txt)" 3

# ---------------------------------------------------------------- 3b. serial HTTP, all-party
echo
echo "## serial all-party HTTP (n=$serial_n, one at a time)"
python3 -I "$driver" serial --url "$core_url" --n "$serial_n" --out "$out/serial_http.jsonl" || die "serial HTTP driver failed" 3

# ---------------------------------------------------------------- 3c. burst
echo
echo "## burst20: $callers callers, n=$burst_n, pg_stat_activity sampled every 50 ms"
timeouts_sql="select count(*) from event where action = 'pending_delivery_timeout'"
tb=$(psql_as postgres -At -c "$timeouts_sql") || die "event count failed" 3
# A report statement is an active toolaah_app backend whose (1 kB, truncated) query text holds
# the marker line of report.sql.
echo "report marker: ${marker}"
docker exec -i -e PGAPPNAME=cr195_sampler "$pg" psql -X -q -At -U postgres -d "$DB" -v marker="$marker" \
  >"$out/activity.txt" 2>&1 <<'SQL' &
select '@act', extract(epoch from clock_timestamp()), count(*) from pg_stat_activity
 where pid <> pg_backend_pid() and backend_type = 'client backend' and state = 'active'
   and usename = 'toolaah_app' and strpos(regexp_replace(query, '\s+', ' ', 'g'), :'marker') > 0
\watch 0.05
SQL
sampler=$!
sleep 0.5
python3 -I "$driver" burst --url "$core_url" --callers "$callers" --n "$burst_n" --out "$out/burst.jsonl"
brc=$?
sleep 0.2
psql_as postgres -At -c "select count(pg_terminate_backend(pid)) from pg_stat_activity where application_name = 'cr195_sampler'" >/dev/null
wait "$sampler" 2>/dev/null
ta=$(psql_as postgres -At -c "$timeouts_sql") || die "event count failed" 3
[[ $brc == 0 ]] || die "burst driver failed" 3
timeouts=$((ta - tb))
echo "pending_delivery_timeout events: before $tb, after $ta"

# ---------------------------------------------------------------- 4. summary
echo
echo "## summary ($out/summary.json)"
python3 -I "$driver" summary --in "$out" --timeouts "$timeouts" --callers "$callers" \
  --commit "$commit" --date "$run_date" --os "$os_name" --project "$project" --out "$out/summary.json"
rc=$?
echo "exit: $rc"
exit "$rc"
