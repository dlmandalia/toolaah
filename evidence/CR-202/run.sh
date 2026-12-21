#!/usr/bin/env bash
# CR-202 evidence run (CR-198 D1 fixed by contracts/sql/0229): the CR-198 suite unchanged, the
# invoice_g7_races tests (R14, the x100 races, the lock order) with the pg_locks snapshots in
# evidence/CR-202/pg_locks.txt, the benches (also with CR198_BENCH_N=199), the no-variable run, then
# the write-once check as toolaah_app on invoice_bind_prompt, the leftover database count, and
# evidence/CR-202/summary.json from this run's output.
#
# Usage: TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:<port>/postgres \
#          bash evidence/CR-202/run.sh <worktree>
# Needs cargo, python3 and psql (or docker exec into the server container, PSQL="docker exec -i <c>
# psql -U postgres") on PATH. Prints the log body; the caller writes the header.
set -uo pipefail

wt=${1:?usage: run.sh <worktree>}
: "${TOOLAAH_TEST_PG_URL:?set TOOLAAH_TEST_PG_URL}"
cd "$wt" || exit 2
read -r -a psql <<<"${PSQL:-psql $TOOLAAH_TEST_PG_URL}"
ev=evidence/CR-202
wodb=toolaah_cr202_writeonce

races=(cargo test -p toolaah-docs --features postgres --test invoice_g7_races -- invoice_g7_races
  --include-ignored --nocapture)
leftover="select count(*) from pg_database where datname like 'toolaah_cr198_%' or datname = '$wodb'"
races_log=$(mktemp)
wo_json=$(mktemp)

step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s+(Compiling|Checking) '
  echo "exit=${PIPESTATUS[0]}"
}

checkout="$(git rev-parse --short HEAD) ($(git branch --show-current))"
server=$("${psql[@]}" -Atc 'select version()')
echo "checkout: $checkout, $wt"
echo "rustc: $(rustc --version)"
echo "server: $server"

echo
echo "# Build first, so the runs below are test time only."
cargo test -p toolaah-docs --features postgres --test invoice_g7_races --no-run -q 2>&1 | tail -1

echo
echo "# R14, the x100 races and the lock order; pg_locks snapshots to $ev/pg_locks.txt"
: >"$ev/pg_locks.txt"
step env CR198_PG_LOCKS_OUT="$wt/$ev/pg_locks.txt" "${races[@]}" | tee "$races_log"

echo
echo "# The benches (n = 200), bench.json to $ev/"
step bash ops/bench/invoice/run.sh "$ev"

echo
echo "# Control: CR198_BENCH_N=199 (must fail)"
step env CR198_BENCH_N=199 bash ops/bench/invoice/run.sh "$(mktemp -d)"

echo
echo "# Control: TOOLAAH_TEST_PG_URL unset (every test must fail, naming the variable)"
step env -u TOOLAAH_TEST_PG_URL "${races[@]}"

echo
echo "# Write-once check: $wodb, every contracts/sql/*.sql, one token row, then toolaah_app"
python3 -I - "$wodb" "$wo_json" "${psql[@]}" <<'EOF'
import glob, json, re, subprocess, sys
db, out, psql = sys.argv[1], sys.argv[2], sys.argv[3:]
TOKEN, OLD, NEW = "cr202-token", 920001, 920002
insert = re.search(r'pub const BIND_PROMPT_INSERT: &str = "([^"]*)";',
                   open("crates/toolaah-docs/src/invoice/sql.rs").read()).group(1)

def run(*cmds, user=None, dbname=db):
    """One psql session: \\connect, VERBOSITY verbose, then each -c in order."""
    args = psql + ["-X", "-q", "-At", "-v", "ON_ERROR_STOP=1"]
    if dbname:
        args += ["-c", f"\\connect {dbname} {user or ''}".strip()]
    args += ["-c", "\\set VERBOSITY verbose"]
    for c in cmds:
        args += ["-c", c]
    p = subprocess.run(args, capture_output=True, text=True)
    m = re.search(r"ERROR:\s+([0-9A-Z]{5}): (.*)", p.stderr)
    return p.returncode, p.stdout.splitlines(), (m.group(1), m.group(2).strip()) if m else (None, None)

def owner(*cmds, dbname=db):
    rc, rows, err = run(*cmds, dbname=dbname)
    if rc != 0:
        raise SystemExit(f"write_once: owner step failed: {err}")
    return rows

results = {}

def record(name, expected, actual):
    results[name] = {"expected": expected, "actual": actual, "pass": expected == actual}
    print(f"write_once {name}: expected {json.dumps(expected)} actual {json.dumps(actual)} "
          f"{'PASS' if expected == actual else 'FAIL'}")

def app(name, sql, expected_state, expected_msg=None):
    """Runs sql as toolaah_app after the identity check; records the SQLSTATE and message."""
    rc, rows, (state, msg) = run("select current_user || ' ' || session_user", sql,
                                 user="toolaah_app")
    who = rows[0] if rows else None
    print(f"write_once {name}: session {who!r}, sql {sql!r}, rc={rc}, sqlstate={state}, "
          f"message={msg!r}, rows={rows[1:]!r}")
    actual = {"session": who, "sqlstate": state or "00000"}
    expected = {"session": "toolaah_app toolaah_app", "sqlstate": expected_state}
    if expected_msg is not None:
        actual["message"], expected["message"] = msg, expected_msg
    record(name, expected, actual)
    return rows[1:]

try:
    owner(f"drop database if exists {db}", dbname=None)
    owner(f"create database {db}", dbname=None)
    files = sorted(glob.glob("contracts/sql/*.sql"))
    for f in files:
        owner(open(f).read())
    print(f"write_once: applied {len(files)} files, last {files[-1]}")
    owner(f"insert into invoice_bind_prompt (token, old_invoice_id, new_invoice_id, at) "
          f"values ('{TOKEN}', {OLD}, {NEW}, now())")
    print(f"write_once: owner inserted token {TOKEN!r} for ({OLD}, {NEW})")

    tok = f"token = '{TOKEN}'"
    app("for_share", f"begin; select old_invoice_id, new_invoice_id from invoice_bind_prompt "
        f"where {tok} for share; commit", "00000")
    app("update_at", f"update invoice_bind_prompt set at = now() where {tok}", "P0001",
        "toolaah:bind_prompt_immutable")
    app("update_new_invoice_id", f"update invoice_bind_prompt set new_invoice_id = "
        f"new_invoice_id + 1 where {tok}", "P0001", "toolaah:bind_prompt_immutable")
    denied = "permission denied for table invoice_bind_prompt"
    app("delete", "delete from invoice_bind_prompt", "42501", denied)
    app("truncate", "truncate invoice_bind_prompt", "42501", denied)
    rows = app("insert_on_conflict", f"prepare bp(text, bigint, bigint) as {insert}; "
               f"execute bp('cr202-token-new', {OLD}, {NEW})", "00000")
    record("insert_on_conflict_rows", 0, len(rows))
    stored = owner(f"select token from invoice_bind_prompt where old_invoice_id = {OLD} "
                   f"and new_invoice_id = {NEW}")
    record("token_unchanged", [TOKEN], stored)

    for role, granted in [("toolaah_app", {"SELECT", "INSERT", "UPDATE"}),
                          ("toolaah_ro", {"SELECT"})]:
        for priv in ["SELECT", "INSERT", "UPDATE", "DELETE", "TRUNCATE", "TRIGGER", "REFERENCES"]:
            got = owner(f"select has_table_privilege('{role}', 'invoice_bind_prompt', '{priv}')")
            record(f"privilege_{role}_{priv}", priv in granted, got == ["t"])
finally:
    rc, _, err = run(f"drop database if exists {db}", dbname=None)
    print(f"write_once: dropped {db} (rc={rc}{', ' + str(err) if rc else ''})")
    with open(out, "w") as f:
        json.dump(results, f)
print(f"write_once: {sum(r['pass'] for r in results.values())}/{len(results)} pass")
sys.exit(0 if results and all(r["pass"] for r in results.values()) else 1)
EOF
echo "exit=$?"

echo
echo "# No database left behind (toolaah_cr198_% and $wodb)"
step "${psql[@]}" -Atc "$leftover"
count=$("${psql[@]}" -Atc "$leftover")

python3 -I - "$races_log" "$ev/bench.json" "$ev/summary.json" "$server" "$checkout" "$count" \
  "$wo_json" <<'EOF'
import json, re, sys
log, bench, out, server, checkout, count, wo = sys.argv[1:]
text = open(log).read()
suites = {}
for m in re.finditer(r"^invoice_g7_races (\S+) rounds=(\d+) overlapped=(\d+) violations=(\d+)", text, re.M):
    suites[m.group(1)] = {"rounds": int(m.group(2)), "overlapped": int(m.group(3)),
                          "violations": int(m.group(4))}
results = {m.group(1): m.group(2) == "ok"
           for m in re.finditer(r"^test invoice_g7_races::(\S+) \.\.\. (ok|FAILED)", text, re.M)}
try:
    bench_obj = json.load(open(bench))
except OSError:
    bench_obj = None
summary = {
    "pg_version": server,
    "checkout": checkout,
    "races": suites,
    "r14": {k: v for k, v in results.items() if k.startswith("r14_")},
    "lock_order": {k: v for k, v in results.items() if k.startswith("lock_order_")},
    "race_tests": {k: v for k, v in results.items() if "_x100" in k},
    "leftover_databases": int(count),
    "bench": bench_obj,
    "write_once": json.load(open(wo)),
}
with open(out, "w") as f:
    json.dump(summary, f, indent=2)
    f.write("\n")
EOF
rm -f "$races_log" "$wo_json"
echo
echo "# summary: $ev/summary.json"
cat "$ev/summary.json"
