#!/usr/bin/env bash
# CR-195 offline tests for ops/bench/pending_delivery (no Docker, no network, no Postgres).
# Usage: bash ops/bench/pending_delivery/test.sh
# Prints one PASS/FAIL line per case; exits 1 if any case fails.
#
# Covers spec Requirement 8: nearest-rank percentiles, status classification
# (200, 503/3007, other), the summary.json verdicts and exit codes, and the
# forbidden-project guard of run.sh (exit 2, no file, no docker call).
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
driver="$here/pd.py"
readme="$here/README.md"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

failed=0
errs=()

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}
is() { [[ $1 == "$2" ]]; }
rc_is() { [[ $rc == "$1" ]]; }

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    failed=1
  fi
  errs=()
}

pd() { python3 -I "$driver" "$@" 2>/dev/null; }

# ---------------------------------------------------------------- percentiles
t_percentiles() {
  local hundred
  hundred=$(seq 1 100 | tr '\n' ' ')
  # shellcheck disable=SC2086
  {
    check "1..100 p50 = 50" is "$(pd pct 50 $hundred)" 50
    check "1..100 p95 = 95" is "$(pd pct 95 $hundred)" 95
    check "1..100 p99 = 99" is "$(pd pct 99 $hundred)" 99
    check "1..100 p100 = 100" is "$(pd pct 100 $hundred)" 100
  }
  # Unsorted input; nearest rank = ceil(p/100 * n), 1-based, no interpolation.
  check "[5 1 3] p50 = 3" is "$(pd pct 50 5 1 3)" 3
  check "[5 1 3] p95 = 5" is "$(pd pct 95 5 1 3)" 5
  check "[4 2] p50 = 2 (rank 1, not the mean 3)" is "$(pd pct 50 4 2)" 2
  check "single value p99 = itself" is "$(pd pct 99 7.5)" 7.5
  # n = 20: p95 rank = 19, p99 rank = 20.
  local twenty
  twenty=$(seq 10 10 200 | tr '\n' ' ')
  # shellcheck disable=SC2086
  {
    check "20 values p95 = 19th (190)" is "$(pd pct 95 $twenty)" 190
    check "20 values p99 = 20th (200)" is "$(pd pct 99 $twenty)" 200
  }
  # n = 200: p99 rank = 198 exactly (no float drift to 199).
  local two_hundred
  two_hundred=$(seq 1 200 | tr '\n' ' ')
  # shellcheck disable=SC2086
  check "1..200 p99 = 198" is "$(pd pct 99 $two_hundred)" 198
  check "empty list = null" is "$(pd pct 95)" null
  finish nearest_rank_percentiles
}

# ---------------------------------------------------------------- classify
t_classify() {
  check "200 -> ok" is "$(pd classify 200 '{"sections":[],"grand":[]}')" ok
  check "503 code_num 3007 -> 3007" is "$(pd classify 503 '{"code_num":3007,"code":"STATEMENT_TIMEOUT"}')" 3007
  check "503 code_num 3001 -> other" is "$(pd classify 503 '{"code_num":3001,"code":"QUORUM_LOST"}')" other
  check "503 non-JSON body -> other" is "$(pd classify 503 'Service Unavailable')" other
  check "503 empty body -> other" is "$(pd classify 503 '')" other
  check "200 with a 3007 body -> ok (class is by status first)" is "$(pd classify 200 '{"code_num":3007}')" ok
  check "400 3007 -> other (3007 counts only on 503)" is "$(pd classify 400 '{"code_num":3007}')" other
  check "504 -> other" is "$(pd classify 504 '{"code_num":3007}')" other
  check "500 -> other" is "$(pd classify 500 '{}')" other
  check "status 0 (connection error) -> other" is "$(pd classify 0 '')" other
  finish status_classification
}

# ---------------------------------------------------------------- summary fixtures
# mk <dir> <python statements>: write a full all-pass input set to <dir>, then run the
# statements to change it. Names: seed (dict), burst / serial (lists of request dicts),
# sql_ms (list of floats), act (list of ints), ex_all / ex_party (ms floats).
mk() {
  mkdir -p "$1"
  python3 -I - "$1" "$2" <<'PY'
import json, os, sys
d, edit = sys.argv[1], sys.argv[2]
seed = {"trades": 50400, "parties": 60, "delivered": 40000, "part_delivered": 3000,
        "pending": 7400, "no_date": 2500, "buy": 25200, "sell": 25200,
        "date_from": "2021-12-21", "date_to": "2026-12-21",
        "top_party_id": 17, "top_party_trades": 1300}
ok = {"status": 200, "code_num": None}
burst = [dict(ok, ms=float(10 + i)) for i in range(180)] + \
        [{"status": 503, "code_num": 3007, "ms": 2001.0} for _ in range(20)]
serial = [dict(ok, ms=float(100 + i)) for i in range(20)]
sql_ms = [float(50 + i) for i in range(20)]
act = [0, 1, 2, 2, 1, 0]
ex_all, ex_party = 420.5, 130.25
exec(edit)
json.dump(seed, open(os.path.join(d, "seed.json"), "w"))
for name, rows in (("burst.jsonl", burst), ("serial_http.jsonl", serial)):
    with open(os.path.join(d, name), "w") as f:
        for r in rows:
            f.write(json.dumps(r) + "\n")
with open(os.path.join(d, "serial_sql.txt"), "w") as f:
    # psql \timing transcript: one marker per run, then the Time: line of each
    # statement of the report transaction.
    for i, ms in enumerate(sql_ms):
        f.write("@run %d\nBEGIN\nTime: 0.100 ms\nSET\nTime: 0.050 ms\nSET\nTime: 0.050 ms\n" % i)
        f.write("Time: %.3f ms\nCOMMIT\nTime: 0.100 ms\n" % (ms - 0.3))
with open(os.path.join(d, "activity.txt"), "w") as f:
    for i, n in enumerate(act):
        f.write("@act|%d.%03d|%d\n" % (1766300000 + i // 20, (i * 50) % 1000, n))
for name, ms in (("explain_5yr_all.txt", ex_all), ("explain_5yr_party.txt", ex_party)):
    with open(os.path.join(d, name), "w") as f:
        f.write(" current_user \n--------------\n toolaah_app\n(1 row)\n\n")
        f.write("QUERY PLAN\n Sort  (cost=1.00..2.00 rows=1 width=8) (actual time=0.1..0.2 rows=1 loops=1)\n")
        f.write("   Buffers: shared hit=12\n Planning Time: 0.500 ms\n")
        if ms is not None:
            f.write(" Execution Time: %.3f ms\n" % ms)
PY
}

# summ <dir> [timeouts]: run pd.py summary on <dir>; sets rc; summary at <dir>/summary.json.
summ() {
  python3 -I "$driver" summary --in "$1" --timeouts "${2:-20}" --callers 20 \
    --commit 0123456789abcdef --date 2026-12-21T00:00:00Z --os "Linux test" \
    --project toolaah-cr195 --out "$1/summary.json" >"$1/out.log" 2>"$1/err"
  rc=$?
}

# sj <dir> <path>: a summary.json value as JSON (dotted path); MISSING if absent.
sj() {
  python3 -I -c '
import json, sys
try:
    v = json.load(open(sys.argv[1] + "/summary.json"))
    for k in sys.argv[2].split("."):
        v = v[int(k)] if isinstance(v, list) else v[k]
    print(json.dumps(v))
except Exception:
    print("MISSING")
' "$1" "$2"
}

t_summary_pass() {
  local d=$work/pass
  mk "$d" ''
  summ "$d"
  check "all-pass: exit 0 (got $rc)" rc_is 0
  check "all-pass: pass true" is "$(sj "$d" pass)" true
  local v
  for v in explain_within_nfr2 serial_p95_within_nfr2 semaphore_ok burst_no_unexpected_status; do
    check "all-pass: verdict $v true" is "$(sj "$d" "verdicts.$v")" true
  done
  check "burst n 200" is "$(sj "$d" burst.n)" 200
  check "burst callers 20" is "$(sj "$d" burst.callers)" 20
  check "burst 200 count 180" is "$(sj "$d" burst.status_200)" 180
  check "burst 3007 count 20" is "$(sj "$d" burst.status_503_3007)" 20
  check "burst other count 0" is "$(sj "$d" burst.status_other)" 0
  # 180 values 10..189 then 20 x 2001: rank 100 = 109, rank 190 = 2001, rank 198 = 2001.
  check "burst p50 109" is "$(sj "$d" burst.p50_ms)" 109.0
  check "burst p95 2001 (no threshold on burst)" is "$(sj "$d" burst.p95_ms)" 2001.0
  check "burst p99 2001" is "$(sj "$d" burst.p99_ms)" 2001.0
  check "burst max 2001" is "$(sj "$d" burst.max_ms)" 2001.0
  check "serial all-party n 20" is "$(sj "$d" serial_all_http.n)" 20
  check "serial all-party p95 118 (rank 19)" is "$(sj "$d" serial_all_http.p95_ms)" 118.0
  check "serial party n 20" is "$(sj "$d" serial_party_sql.n)" 20
  check "serial party p95 68 (txn = sum of its 5 Time lines)" is "$(sj "$d" serial_party_sql.p95_ms)" 68.0
  check "serial party max 69" is "$(sj "$d" serial_party_sql.max_ms)" 69.0
  check "explain all ms" is "$(sj "$d" explain.all_ms)" 420.5
  check "explain party ms" is "$(sj "$d" explain.party_ms)" 130.25
  check "semaphore max 2" is "$(sj "$d" semaphore.max_concurrent_report_statements)" 2
  check "semaphore samples 6" is "$(sj "$d" semaphore.samples)" 6
  check "timeout events 20" is "$(sj "$d" pending_delivery_timeout_events)" 20
  check "seed trades carried" is "$(sj "$d" seed.trades)" 50400
  check "seed no_date carried" is "$(sj "$d" seed.no_date)" 2500
  check "seed date_from carried" is "$(sj "$d" seed.date_from)" '"2021-12-21"'
  check "commit carried" is "$(sj "$d" commit)" '"0123456789abcdef"'
  check "os carried" is "$(sj "$d" os)" '"Linux test"'
  check "date carried" is "$(sj "$d" date)" '"2026-12-21T00:00:00Z"'
  check "summary parses with json.tool" python3 -m json.tool "$d/summary.json" /dev/null
  check "log prints pass line" grep -q 'pass=true' "$d/out.log"
  finish summary_all_pass
}

t_summary_verdicts() {
  local d
  d=$work/ex_edge
  mk "$d" 'ex_all = 1000.0'
  summ "$d"
  check "explain 1000.000 ms: within (<=)" is "$(sj "$d" verdicts.explain_within_nfr2)" true
  check "explain 1000.000 ms: exit 0 (got $rc)" rc_is 0

  d=$work/ex_all_over
  mk "$d" 'ex_all = 1000.5'
  summ "$d"
  check "explain all 1000.5: explain_within_nfr2 false" is "$(sj "$d" verdicts.explain_within_nfr2)" false
  check "explain all 1000.5: pass false" is "$(sj "$d" pass)" false
  check "explain all 1000.5: exit 1 (got $rc)" rc_is 1
  check "explain all 1000.5: summary still written" test -s "$d/summary.json"

  d=$work/ex_party_over
  mk "$d" 'ex_party = 1500.0'
  summ "$d"
  check "explain party 1500: explain_within_nfr2 false" is "$(sj "$d" verdicts.explain_within_nfr2)" false
  check "explain party 1500: exit 1 (got $rc)" rc_is 1

  d=$work/ex_missing
  mk "$d" 'ex_party = None'
  summ "$d"
  check "no Execution Time line: explain_within_nfr2 false" is "$(sj "$d" verdicts.explain_within_nfr2)" false
  check "no Execution Time line: party_ms null" is "$(sj "$d" explain.party_ms)" null
  check "no Execution Time line: exit 1 (got $rc)" rc_is 1

  d=$work/serial_http_over
  mk "$d" 'serial = serial[:18] + [dict(status=200, code_num=None, ms=1000.1), dict(status=200, code_num=None, ms=1200.0)]'
  summ "$d"
  check "serial all-party p95 1000.1: serial_p95_within_nfr2 false" is "$(sj "$d" verdicts.serial_p95_within_nfr2)" false
  check "serial all-party p95 1000.1: exit 1 (got $rc)" rc_is 1

  d=$work/serial_http_one_slow
  mk "$d" 'serial = serial[:19] + [dict(status=200, code_num=None, ms=5000.0)]'
  summ "$d"
  check "one slow of 20 (rank 20 > p95 rank 19): serial verdict true" is "$(sj "$d" verdicts.serial_p95_within_nfr2)" true
  check "one slow of 20: serial max 5000" is "$(sj "$d" serial_all_http.max_ms)" 5000.0

  d=$work/serial_sql_over
  mk "$d" 'sql_ms = sql_ms[:18] + [1001.0, 1001.0]'
  summ "$d"
  check "serial party p95 1001: serial_p95_within_nfr2 false" is "$(sj "$d" verdicts.serial_p95_within_nfr2)" false
  check "serial party p95 1001: exit 1 (got $rc)" rc_is 1

  d=$work/serial_too_few
  mk "$d" 'serial = serial[:19]'
  summ "$d"
  check "19 serial requests (< 20): serial verdict false" is "$(sj "$d" verdicts.serial_p95_within_nfr2)" false

  d=$work/serial_not_200
  mk "$d" 'serial[3] = dict(status=503, code_num=3007, ms=2001.0)'
  summ "$d"
  check "a serial (non-queued) 3007: serial verdict false" is "$(sj "$d" verdicts.serial_p95_within_nfr2)" false

  d=$work/sem3
  mk "$d" 'act = [0, 1, 2, 3, 2]'
  summ "$d"
  check "3 concurrent report statements: semaphore_ok false" is "$(sj "$d" verdicts.semaphore_ok)" false
  check "3 concurrent: max recorded 3" is "$(sj "$d" semaphore.max_concurrent_report_statements)" 3
  check "3 concurrent: exit 1 (got $rc)" rc_is 1

  d=$work/sem_none
  mk "$d" 'act = []'
  summ "$d"
  check "no activity samples: semaphore_ok false (not observed)" is "$(sj "$d" verdicts.semaphore_ok)" false
  check "no activity samples: exit 1 (got $rc)" rc_is 1

  d=$work/burst_504
  mk "$d" 'burst[5] = dict(status=504, code_num=None, ms=30000.0)'
  summ "$d"
  check "a 504 in the burst: burst_no_unexpected_status false" is "$(sj "$d" verdicts.burst_no_unexpected_status)" false
  check "a 504 in the burst: status_other 1" is "$(sj "$d" burst.status_other)" 1
  check "a 504 in the burst: exit 1 (got $rc)" rc_is 1

  d=$work/burst_3001
  mk "$d" 'burst[0] = dict(status=503, code_num=3001, ms=5.0)'
  summ "$d"
  check "a 503/3001 QUORUM_LOST in the burst: verdict false" is "$(sj "$d" verdicts.burst_no_unexpected_status)" false

  d=$work/burst_conn
  mk "$d" 'burst[1] = dict(status=0, code_num=None, ms=5000.0)'
  summ "$d"
  check "a connection error in the burst: verdict false" is "$(sj "$d" verdicts.burst_no_unexpected_status)" false

  d=$work/burst_all_3007
  mk "$d" 'burst = [dict(status=503, code_num=3007, ms=2000.0) for _ in range(200)]'
  summ "$d" 200
  check "all 200 burst requests 3007: no threshold, verdict true" is "$(sj "$d" verdicts.burst_no_unexpected_status)" true
  check "all 3007: pass true" is "$(sj "$d" pass)" true
  check "all 3007: exit 0 (got $rc)" rc_is 0

  d=$work/burst_small
  mk "$d" 'burst = burst[:150]'
  summ "$d"
  check "burst of 150 (pass is only the AND of the 4 verdicts): n recorded 150" is "$(sj "$d" burst.n)" 150
  check "burst of 150: pass = AND of verdicts (true)" is "$(sj "$d" pass)" true
  finish summary_verdicts_and_exit_codes
}

t_summary_bad_input() {
  local d=$work/bad
  mk "$d" ''
  rm -f "$d/burst.jsonl"
  summ "$d"
  check "missing burst.jsonl: exit 3 (got $rc)" rc_is 3
  check "missing burst.jsonl: no summary.json" test ! -e "$d/summary.json"
  finish summary_missing_input_is_tool_error
}

# ---------------------------------------------------------------- guard
# A fake docker/psql/curl/python-free tripwire: any call is logged.
tripwire() {
  T=$(mktemp -d "$work/trip.XXXXXX")
  mkdir -p "$T/bin"
  local t
  for t in docker psql curl; do
    printf '#!/usr/bin/env bash\necho "%s $*" >>"%s/calls.log"\nexit 99\n' "$t" "$T" >"$T/bin/$t"
    chmod +x "$T/bin/$t"
  done
  sleep 0.01
  touch "$T/.marker"
}

t_guard() {
  local p
  for p in toolaah-test rakazo rakazo-x rakazo_prod bullion bullion-x bullion-wa-pg toolaah-rsc-pg; do
    tripwire
    (cd "$T" && PATH="$T/bin:$PATH" bash "$script" "$p" --out "$T/out" >"$T/out.log" 2>"$T/err")
    rc=$?
    check "$p: exit 2 (got $rc)" rc_is 2
    check "$p: refusal printed" grep -qi 'refus' "$T/out.log" "$T/err"
    check "$p: no --out dir created" test ! -e "$T/out"
    check "$p: no other file created" is "$(cd "$T" && find . -newer "$T/.marker" -type f ! -name out.log ! -name err | wc -l)" 0
    check "$p: no docker/psql/curl call" test ! -e "$T/calls.log"
  done
  # The e2e precondition write is guarded the same way.
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" toolaah-test --e2e-precondition >"$T/out.log" 2>"$T/err")
  rc=$?
  check "toolaah-test --e2e-precondition: exit 2 (got $rc)" rc_is 2
  check "toolaah-test --e2e-precondition: no docker call" test ! -e "$T/calls.log"
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" bullion-x --e2e-precondition >"$T/out.log" 2>"$T/err")
  rc=$?
  check "bullion-x --e2e-precondition: exit 2 (got $rc)" rc_is 2
  check "bullion-x --e2e-precondition: no docker call" test ! -e "$T/calls.log"
  # Default --out must not be created either (no --out given).
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" toolaah-test >"$T/out.log" 2>"$T/err")
  rc=$?
  check "toolaah-test without --out: exit 2 (got $rc)" rc_is 2
  check "toolaah-test without --out: no docker call" test ! -e "$T/calls.log"
  finish guard_refuses_forbidden_projects
}

t_usage() {
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" >"$T/out.log" 2>"$T/err")
  rc=$?
  check "no project argument: exit 2 (got $rc)" rc_is 2
  check "no project argument: no docker call" test ! -e "$T/calls.log"
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" toolaah-cr195 --no-such-flag >"$T/out.log" 2>"$T/err")
  rc=$?
  check "unknown flag: exit 2 (got $rc)" rc_is 2
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" toolaah-cr195 --burst-n 199 --out "$T/out" >"$T/out.log" 2>"$T/err")
  rc=$?
  check "--burst-n 199: exit 2 (got $rc)" rc_is 2
  check "--burst-n 199: no --out dir" test ! -e "$T/out"
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" toolaah-cr195 --trades 49999 --out "$T/out" >"$T/out.log" 2>"$T/err")
  rc=$?
  check "--trades 49999: exit 2 (got $rc)" rc_is 2
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" toolaah-cr195 --serial-n 19 --out "$T/out" >"$T/out.log" 2>"$T/err")
  rc=$?
  check "--serial-n 19: exit 2 (got $rc)" rc_is 2
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" 'toolaah;rm' --out "$T/out" >"$T/out.log" 2>"$T/err")
  rc=$?
  check "project name with ';': exit 2 (got $rc)" rc_is 2
  check "project name with ';': no docker call" test ! -e "$T/calls.log"
  finish usage_errors_exit_2
}

t_tool_fail() {
  # docker fails: an allowed project gets exit 3 and no summary.json.
  tripwire
  (cd "$T" && PATH="$T/bin:$PATH" bash "$script" toolaah-cr195 --out "$T/out" >"$T/out.log" 2>"$T/err")
  rc=$?
  check "docker exits 99: exit 3 (got $rc)" rc_is 3
  check "docker exits 99: docker was called" test -s "$T/calls.log"
  check "docker exits 99: every docker call names toolaah-cr195 only" \
    bash -c "! grep -E 'toolaah-test|rakazo|bullion|toolaah-rsc-pg' '$T/calls.log'"
  check "docker exits 99: no summary.json" test ! -e "$T/out/summary.json"
  finish tool_failure_exit_3
}

# ---------------------------------------------------------------- static
t_static() {
  check "run.sh reads report.sql from the crate file" \
    grep -q 'crates/toolaah-read/src/pending_delivery/report.sql' "$script"
  check "run.sh reads BEGIN_SQL / STATEMENT_TIMEOUT_SQL from store.rs" \
    grep -q 'crates/toolaah-read/src/pending_delivery/store.rs' "$script"
  check "run.sh EXPLAINs with ANALYZE, BUFFERS, FORMAT TEXT" grep -q 'EXPLAIN (ANALYZE, BUFFERS, FORMAT TEXT)' "$script"
  check "run.sh records select current_user" grep -qi 'select current_user' "$script"
  check "run.sh runs ANALYZE after the seed" grep -qE '^[^#]*\bANALYZE\b[^(]' "$script"
  check "run.sh never disables triggers" bash -c "! grep -niE 'disable trigger|session_replication_role' '$script'"
  check "run.sh never runs compose down / rm" bash -c "! grep -nE 'compose[^#]*\\b(down|rm)\\b|docker (rm|stop|kill)\\b' '$script'"
  check "the e2e precondition writes only legal_entity, only into an empty table" \
    grep -q "insert into legal_entity (name, gstin) select 'CR195 LKS', '27AACCR0195L1Z5' where not exists (select 1 from legal_entity)" "$script"
  check "pd.py is stdlib only" bash -c "! grep -nE '^\\s*(import|from) (requests|psycopg|numpy|pandas|aiohttp|httpx)' '$driver'"
  check "the guard lists every forbidden name" bash -c "grep -q 'toolaah-test' '$script' && grep -q 'rakazo' '$script' && grep -q 'bullion' '$script' && grep -q 'toolaah-rsc-pg' '$script'"
  finish static_rules
}

t_readme() {
  check "README exists" test -f "$readme"
  local k
  for k in explain_within_nfr2 serial_p95_within_nfr2 semaphore_ok burst_no_unexpected_status pass \
    max_concurrent_report_statements pending_delivery_timeout_events status_503_3007 status_other \
    p50_ms p95_ms p99_ms max_ms serial_all_http serial_party_sql part_delivered no_date \
    toolaah-test rakazo bullion toolaah-rsc-pg 'nearest-rank' '10-delta-v053-budgets.md' 'R8' 'wsl'; do
    check "README mentions $k" grep -qi -- "$k" "$readme"
  done
  local c
  for c in 0 1 2 3; do
    check "README documents exit $c" grep -qE "(^|[^0-9])$c([^0-9]|$).*(pass|verdict|usage|guard|tool)" "$readme"
  done
  finish readme_documents_fields_guard_exit_codes
}

for f in "$script" "$driver" "$readme"; do
  [[ -f $f ]] || echo "missing $f"
done
t_percentiles
t_classify
t_summary_pass
t_summary_verdicts
t_summary_bad_input
t_guard
t_usage
t_tool_fail
t_static
t_readme
exit "$failed"
