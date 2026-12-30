#!/usr/bin/env bash
# Self-test for ops/pc-deploy/migrate.sh and seed-settings.sh (CR-206). Runs
# postgres:16 as Compose project toolaah-pcdeploy-test (no host port) and runs
# both scripts in a throwaway postgres:16 runner container on that project's
# network, with the repo mounted read-only. Secrets and seed files are
# synthetic and live in a mktemp dir. Touches no other Compose project.
# Usage: bash ops/pc-deploy/test.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
PROJECT=toolaah-pcdeploy-test
COMPOSE=(docker compose -p "$PROJECT" -f "$HERE/test/compose.yaml")
LABEL=com.docker.compose.project=$PROJECT
NET=${PROJECT}_default
W=$(mktemp -d)
FAILS=0

teardown() {
  "${COMPOSE[@]}" --project-directory "$W" down -v --remove-orphans > /dev/null 2>&1 || true
}
trap 'teardown; rm -rf -- "$W"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

for t in docker sha256sum python3; do
  command -v "$t" > /dev/null || { echo "test: $t not found" >&2; exit 2; }
done

rand() { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24; }

# Synthetic secrets, mode 600. The superuser one has ':' and '\' to exercise
# the pgpass escaping; the app one ends in CRLF and the mon one has a second
# line, to exercise the first-line rule.
mkdir -p "$W/secrets" "$W/out" "$W/tmpls" "$W/sql"
SU_A=$(rand) SU_B=$(rand) APP_PW=$(rand) MON_PW=$(rand) REPL_PW=$(rand)
SU_PW="${SU_A}:\\${SU_B}"
(
  umask 077
  printf '%s\n' "$SU_PW" > "$W/secrets/pg_superuser_password"
  printf '%s\r\n' "$APP_PW" > "$W/secrets/pg_app_password"
  printf '%s\nsecond-line\n' "$MON_PW" > "$W/secrets/pg_mon_password"
  printf '%s\n' "$REPL_PW" > "$W/secrets/pg_repl_password"
)
SECRETS=("$SU_PW" "$SU_A" "$SU_B" "$APP_PW" "$MON_PW" "$REPL_PW")

# Wrapper run inside the runner: runs the command, then records what is left
# in the container's /tmp (where the scripts make their pgpass dir).
cat > "$W/wrap.sh" << 'EOF'
#!/bin/bash
tag=$1
shift
rc=0
"$@" || rc=$?
ls -A /tmp > "/work/tmpls/$tag"
exit "$rc"
EOF

# run TAG SCRIPT ARGS...: runs ops/pc-deploy/SCRIPT in the runner against
# service db; sets RC, OUT and ERR.
run() {
  local tag=$1 script=$2
  shift 2
  OUT=$W/out/$tag.out ERR=$W/out/$tag.err
  set +e
  docker run --rm --label "$LABEL" --network "$NET" \
    -v "$REPO:/repo:ro" -v "$W:/work" postgres:16 \
    bash /work/wrap.sh "$tag" bash "/repo/ops/pc-deploy/$script" --host db --port 5432 "$@" \
    > "$OUT" 2> "$ERR"
  RC=$?
  set -e
}
migrate() { run "$1" migrate.sh --secrets-dir /work/secrets "${@:2}"; }
seed() { run "$1" seed-settings.sh --secrets-dir /work/secrets --seed-file "/work/$2"; }

# q DB SQL: one value from the test DB over the container's local socket.
q() { "${COMPOSE[@]}" --project-directory "$W" exec -T db psql -X -q -U postgres -d "$1" -tA -v ON_ERROR_STOP=1 -c "$2"; }

fail() { echo "  $*" >&2; exit 1; }

# Each case runs in a subshell with errexit on, outside any condition, so a
# failing command or fail() ends the case.
check() {
  local name=$1 rc=0
  set +e
  (set -e; "t_$name")
  rc=$?
  set -e
  if ((rc == 0)); then
    echo "PASS $name"
  else
    echo "FAIL $name"
    FAILS=$((FAILS + 1))
  fi
}

seed_rows() { q toolaah "SELECT count(*) FROM setting WHERE set_by = 'pc-deploy-seed'"; }

t_unknown_db_refused() {
  q postgres "CREATE DATABASE toolaah" > /dev/null
  q toolaah "CREATE TABLE stray (i int)" > /dev/null
  migrate unknown
  [[ $RC -eq 4 ]] || fail "exit $RC, want 4: $(cat "$ERR")"
  grep -q 'not made by this runner' "$ERR" || fail "message: $(cat "$ERR")"
  [[ $(q toolaah "SELECT to_regclass('public.schema_migrations') IS NULL") == t ]] || fail "schema_migrations created"
  [[ $(q postgres "SELECT count(*) FROM pg_roles WHERE rolname IN ('toolaah_app', 'toolaah_mon', 'replicator')") == 0 ]] ||
    fail "roles created"
  cp "$REPO/ops/pc-deploy/seed.example.json" "$W/seed-ok.json"
  seed seed_unmigrated seed-ok.json
  [[ $RC -eq 6 ]] || fail "seed on unmigrated DB exit $RC, want 6"
  grep -q 'run migrate.sh first' "$ERR" || fail "seed message: $(cat "$ERR")"
  q postgres "DROP DATABASE toolaah" > /dev/null
}

t_fresh_apply() {
  local n
  n=$(find "$REPO/contracts/sql" -maxdepth 1 -name '[0-9][0-9][0-9][0-9]_*.sql' | wc -l)
  migrate fresh
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  [[ $(grep -c '^apply ' "$OUT") -eq $n ]] || fail "apply lines $(grep -c '^apply ' "$OUT"), want $n"
  [[ $(q toolaah "SELECT count(*) FROM schema_migrations") -eq $n ]] || fail "schema_migrations rows != $n"
  grep -qx "migrate: done, $n applied, 0 skipped" "$OUT" || fail "no done line"
  local r
  for r in toolaah_app toolaah_mon replicator; do
    grep -qx "role $r: created" "$OUT" || fail "no 'role $r: created'"
  done
  [[ $(q postgres "SELECT string_agg(rolname || ':' || rolcanlogin::int || rolreplication::int, ',' ORDER BY rolname)
      FROM pg_roles WHERE rolname IN ('toolaah_app', 'toolaah_mon', 'replicator')") == \
    'replicator:11,toolaah_app:10,toolaah_mon:10' ]] || fail "role attributes"
  [[ $(q toolaah "SELECT datdba::regrole FROM pg_database WHERE datname = 'toolaah'") == postgres ]] || fail "db owner"
  # 0213 (self-wrapped) and 0214 order: byte order of the names.
  [[ $(grep '^apply 0214_' "$OUT" | tr '\n' ' ') == 'apply 0214_delivery_net.sql apply 0214_note_settlement_nullable.sql ' ]] ||
    fail "0214 order"
  # toolaah_app logs in with its secret (first line, CRLF stripped).
  docker run --rm --label "$LABEL" --network "$NET" -v "$W:/work:ro" postgres:16 bash -c '
    set -euo pipefail
    umask 077
    IFS= read -r pw < /work/secrets/pg_app_password
    printf "*:*:*:toolaah_app:%s\n" "${pw%$'"'"'\r'"'"'}" > /tmp/pp
    psql -X -q -v ON_ERROR_STOP=1 -tA -d "host=db dbname=toolaah user=toolaah_app passfile=/tmp/pp" -c "SELECT current_user"' \
    > "$W/out/app_login.out" 2> "$W/out/app_login.err" || fail "toolaah_app login failed: $(cat "$W/out/app_login.err")"
  grep -qx toolaah_app "$W/out/app_login.out" || fail "toolaah_app login output"
}

t_rerun_noop() {
  local before n
  n=$(q toolaah "SELECT count(*) FROM schema_migrations")
  before=$(q toolaah "SELECT string_agg(filename || '=' || applied_at, ',' ORDER BY filename) FROM schema_migrations")
  migrate rerun
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  grep -qx "migrate: done, 0 applied, $n skipped" "$OUT" || fail "done line: $(tail -n1 "$OUT")"
  ! grep -q '^apply ' "$OUT" || fail "applied a file"
  for r in toolaah_app toolaah_mon replicator; do
    grep -qx "role $r: kept" "$OUT" || fail "no 'role $r: kept'"
  done
  [[ $(q toolaah "SELECT string_agg(filename || '=' || applied_at, ',' ORDER BY filename) FROM schema_migrations") == "$before" ]] ||
    fail "applied_at changed"
}

t_upgrade_new_file() {
  cp "$REPO"/contracts/sql/[0-9][0-9][0-9][0-9]_*.sql "$W/sql/"
  echo 'CREATE TABLE pcdeploy_t9990 (i int);' > "$W/sql/9990_test_new.sql"
  migrate upgrade --sql-dir /work/sql
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  [[ $(grep '^apply ' "$OUT") == 'apply 9990_test_new.sql' ]] || fail "apply lines: $(grep '^apply ' "$OUT")"
  grep -q 'migrate: done, 1 applied, ' "$OUT" || fail "done line"
  [[ $(q toolaah "SELECT to_regclass('pcdeploy_t9990') IS NOT NULL") == t ]] || fail "table missing"
  [[ $(q toolaah "SELECT sha256 FROM schema_migrations WHERE filename = '9990_test_new.sql'") == \
    "$(sha256sum < "$W/sql/9990_test_new.sql" | cut -d' ' -f1)" ]] || fail "recorded sha256"
}

t_checksum_mismatch_refused() {
  cp "$W/sql/0002_party.sql" "$W/0002.orig"
  echo '-- changed' >> "$W/sql/0002_party.sql"
  echo 'CREATE TABLE pcdeploy_t9991 (i int);' > "$W/sql/9991_test_after.sql"
  migrate mismatch --sql-dir /work/sql
  [[ $RC -eq 3 ]] || fail "exit $RC, want 3: $(cat "$ERR")"
  grep -q '0002_party.sql' "$ERR" || fail "file not named: $(cat "$ERR")"
  [[ $(q toolaah "SELECT count(*) FROM schema_migrations WHERE filename = '9991_test_after.sql'") == 0 ]] || fail "9991 recorded"
  [[ $(q toolaah "SELECT to_regclass('pcdeploy_t9991') IS NULL") == t ]] || fail "9991 applied"
  # A recorded file missing from the dir is refused the same way.
  cp "$W/0002.orig" "$W/sql/0002_party.sql"
  mv "$W/sql/9990_test_new.sql" "$W/9990.away"
  migrate missing --sql-dir /work/sql
  [[ $RC -eq 3 ]] || fail "missing file exit $RC, want 3"
  grep -q '9990_test_new.sql' "$ERR" || fail "missing file not named"
  mv "$W/9990.away" "$W/sql/9990_test_new.sql"
  rm -f "$W/sql/9991_test_after.sql"
}

t_failing_migration_no_row() {
  printf 'CREATE TABLE pcdeploy_t9992 (i int);\nSELECT 1 / 0;\n' > "$W/sql/9992_test_fail.sql"
  echo 'CREATE TABLE pcdeploy_t9993 (i int);' > "$W/sql/9993_test_later.sql"
  migrate failing --sql-dir /work/sql
  [[ $RC -eq 5 ]] || fail "exit $RC, want 5: $(cat "$ERR")"
  grep -q '9992_test_fail.sql' "$ERR" || fail "file not named"
  [[ $(q toolaah "SELECT count(*) FROM schema_migrations WHERE filename IN ('9992_test_fail.sql', '9993_test_later.sql')") == 0 ]] ||
    fail "row left"
  [[ $(q toolaah "SELECT to_regclass('pcdeploy_t9992') IS NULL AND to_regclass('pcdeploy_t9993') IS NULL") == t ]] ||
    fail "partial or later file applied"
  rm -f "$W/sql/9992_test_fail.sql" "$W/sql/9993_test_later.sql"
}

t_seed_missing_key_refused() {
  local before
  before=$(q toolaah "SELECT count(*) FROM setting")
  python3 -I -c 'import json,sys;d=json.load(open(sys.argv[1]));del d["fr60_bullion_jid"];json.dump(d,open(sys.argv[2],"w"))' \
    "$W/seed-ok.json" "$W/seed-missing.json"
  seed seed_missing seed-missing.json
  [[ $RC -eq 6 ]] || fail "exit $RC, want 6: $(cat "$ERR")"
  grep -q 'fr60_bullion_jid' "$ERR" || fail "key not named: $(cat "$ERR")"
  [[ $(q toolaah "SELECT count(*) FROM setting") == "$before" ]] || fail "rows written"
}

t_seed_bad_input_refused() {
  local before
  before=$(q toolaah "SELECT count(*) FROM setting")
  printf '{"default_issuer": 1, oops\n' > "$W/seed-badjson.json"
  seed seed_badjson seed-badjson.json
  [[ $RC -eq 6 ]] || fail "bad JSON exit $RC, want 6"
  python3 -I -c 'import json,sys;d=json.load(open(sys.argv[1]));d["outbound_gate"]="x";json.dump(d,open(sys.argv[2],"w"))' \
    "$W/seed-ok.json" "$W/seed-extra.json"
  seed seed_extra seed-extra.json
  [[ $RC -eq 6 ]] && grep -q 'outbound_gate' "$ERR" || fail "extra key: exit $RC $(cat "$ERR")"
  python3 -I -c 'import json,sys;d=json.load(open(sys.argv[1]));d["default_issuer"]="0";json.dump(d,open(sys.argv[2],"w"))' \
    "$W/seed-ok.json" "$W/seed-type.json"
  seed seed_type seed-type.json
  [[ $RC -eq 6 ]] && grep -q 'default_issuer' "$ERR" || fail "bad default_issuer: exit $RC $(cat "$ERR")"
  python3 -I -c 'import json,sys;d=json.load(open(sys.argv[1]));d["features.sheet"]="";json.dump(d,open(sys.argv[2],"w"))' \
    "$W/seed-ok.json" "$W/seed-empty.json"
  seed seed_empty seed-empty.json
  [[ $RC -eq 6 ]] && grep -q 'features.sheet' "$ERR" || fail "empty string: exit $RC $(cat "$ERR")"
  [[ $(q toolaah "SELECT count(*) FROM setting") == "$before" ]] || fail "rows written"
}

t_seed_ok_and_rerun_noop() {
  local total
  seed seed_ok seed-ok.json
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  grep -qx 'seed-settings: done, 6 inserted, 0 unchanged' "$OUT" || fail "done line: $(cat "$OUT")"
  [[ $(seed_rows) == 6 ]] || fail "seed rows $(seed_rows), want 6"
  [[ $(q toolaah "SELECT count(*) FROM setting WHERE set_by = 'pc-deploy-seed' AND ver = 1
      AND value = CASE key WHEN 'default_issuer' THEN '1'::jsonb
                           WHEN 'do.number.default_format' THEN '\"{inv_no}\"'
                           WHEN 'features.sheet' THEN '\"disabled\"'
                           WHEN 'features.recon_eod' THEN '\"disabled\"'
                           ELSE '\"000000000000-0000000000@g.us\"' END") == 6 ]] || fail "seed values"
  total=$(q toolaah "SELECT count(*) FROM setting")
  seed seed_rerun seed-ok.json
  [[ $RC -eq 0 ]] || fail "rerun exit $RC: $(cat "$ERR")"
  grep -qx 'seed-settings: done, 0 inserted, 6 unchanged' "$OUT" || fail "rerun done line: $(cat "$OUT")"
  [[ $(q toolaah "SELECT count(*) FROM setting") == "$total" ]] || fail "rerun wrote rows"
  [[ $(q toolaah "SELECT count(*) || ':' || max(ver) || ':' || (array_agg(value ->> 'state'))[1]
      FROM setting WHERE key = 'outbound_gate'") == '1:1:CLOSED' ]] || fail "outbound_gate changed"
}

t_seed_conflict_refused() {
  local total
  total=$(q toolaah "SELECT count(*) FROM setting")
  python3 -I -c 'import json,sys;d=json.load(open(sys.argv[1]));d["fr60_delivery_jid"]="000000000000-0000000001@g.us";json.dump(d,open(sys.argv[2],"w"))' \
    "$W/seed-ok.json" "$W/seed-conflict.json"
  seed seed_conflict seed-conflict.json
  [[ $RC -eq 6 ]] || fail "exit $RC, want 6: $(cat "$ERR")"
  grep -q 'fr60_delivery_jid' "$ERR" || fail "key not named"
  grep -q 'change it through the core API' "$ERR" || fail "no core API hint"
  ! grep -q '0000000001@g.us' "$OUT" "$ERR" || fail "value printed"
  [[ $(q toolaah "SELECT count(*) FROM setting") == "$total" ]] || fail "rows written"
}

t_no_secret_in_output() {
  "${COMPOSE[@]}" --project-directory "$W" logs --no-color db > "$W/out/db.log" 2>&1
  local s
  for s in "${SECRETS[@]}"; do
    ! grep -rqF -- "$s" "$W/out" || fail "secret value in captured output"
    if [[ -d $REPO/evidence/CR-206 ]]; then
      ! grep -rqF -- "$s" "$REPO/evidence/CR-206" || fail "secret value in evidence/CR-206"
    fi
  done
}

t_pgpass_removed() {
  local tag
  for tag in fresh rerun failing mismatch seed_ok seed_conflict; do
    [[ -f $W/tmpls/$tag ]] || fail "no /tmp listing for $tag"
    [[ ! -s $W/tmpls/$tag ]] || fail "left in /tmp after $tag: $(cat "$W/tmpls/$tag")"
  done
  [[ $(cat "$W/out/fresh.err" "$W/out/failing.err" | grep -c 'pgpass') -eq 0 ]] || fail "pgpass named in output"
}

teardown
"${COMPOSE[@]}" --project-directory "$W" up -d --wait --quiet-pull > "$W/out/up.log" 2>&1 || {
  cat "$W/out/up.log" >&2
  echo "test: could not start $PROJECT" >&2
  exit 1
}

for c in unknown_db_refused fresh_apply rerun_noop upgrade_new_file checksum_mismatch_refused \
  failing_migration_no_row seed_missing_key_refused seed_bad_input_refused seed_ok_and_rerun_noop \
  seed_conflict_refused no_secret_in_output pgpass_removed; do
  check "$c"
done

teardown
left_c=$(docker ps -a --filter "label=$LABEL" -q)
left_v=$(docker volume ls --filter "label=$LABEL" -q)
if [[ -z $left_c && -z $left_v ]]; then
  echo "PASS teardown_clean"
else
  echo "FAIL teardown_clean"
  FAILS=$((FAILS + 1))
fi

if ((FAILS)); then
  echo "test: $FAILS case(s) failed"
  exit 1
fi
echo "test: all cases passed"
