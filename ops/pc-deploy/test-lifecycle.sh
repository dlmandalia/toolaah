#!/usr/bin/env bash
# Self-test for the PC-only lifecycle scripts (CR-206d): start.sh, stop.sh,
# status.sh, upgrade.sh and rollback.sh. Runs the stack in
# ops/pc-deploy/test-lifecycle/compose.yaml as Compose project
# toolaah-pclife-test (own network and volume, no host port) with stand-in
# images pinned by digest: postgres:16 as toolaah-postgres and busybox httpd
# as toolaah-core (pin A busybox:1, pin B busybox:1.36), and busybox true as
# the one-shot toolaah-secrets-init. The real migrate.sh, backup.sh and
# restore.sh run unchanged, migrate.sh through db-run.sh (CR-214). Secrets are
# synthetic and live in a mktemp dir with the state and backup folders.
# Touches no other project.
# Usage: bash ops/pc-deploy/test-lifecycle.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
PROJECT=toolaah-pclife-test
LABEL=com.docker.compose.project=$PROJECT
NET=${PROJECT}_default
W=$(mktemp -d)
FAILS=0

teardown() {
  docker compose -p "$PROJECT" -f "$W/compose.yaml" -f "$W/teardown.yaml" down -v --remove-orphans > /dev/null 2>&1 || true
}
trap 'teardown; chmod -R u+w -- "$W" 2> /dev/null; rm -rf -- "$W"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

for t in docker sha256sum; do
  command -v "$t" > /dev/null || { echo "test: $t not found" >&2; exit 2; }
done

# Digest-pinned stand-in images, pulled when missing.
digest() {
  docker image inspect "$1" > /dev/null 2>&1 || docker pull -q "$1" > /dev/null
  docker image inspect --format '{{index .RepoDigests 0}}' "$1"
}
PG_IMG=$(digest postgres:16)
CORE_A=$(digest busybox:1)
CORE_B=$(digest busybox:1.36)
[[ $CORE_A != "$CORE_B" ]] || { echo "test: busybox:1 and busybox:1.36 have the same digest" >&2; exit 2; }

rand() { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24; }

# Synthetic secrets, mode 600. The superuser one has ':' and '\'.
mkdir -p "$W/secrets" "$W/out" "$W/backups" "$W/pins"
chmod 700 "$W/secrets"
SU_A=$(rand) SU_B=$(rand) APP_PW=$(rand) MON_PW=$(rand) REPL_PW=$(rand)
SU_PW="${SU_A}:\\${SU_B}"
(
  umask 077
  printf '%s\n' "$SU_PW" > "$W/secrets/pg_superuser_password"
  printf '%s\n' "$APP_PW" > "$W/secrets/pg_app_password"
  printf '%s\n' "$MON_PW" > "$W/secrets/pg_mon_password"
  printf '%s\n' "$REPL_PW" > "$W/secrets/pg_repl_password"
)
SECRETS=("$SU_PW" "$SU_A" "$SU_B" "$APP_PW" "$MON_PW" "$REPL_PW")

# The compose file is copied so ./secrets resolves to this run's secrets.
cp "$HERE/test-lifecycle/compose.yaml" "$W/compose.yaml"
printf 'services:\n  toolaah-postgres:\n    image: "%s"\n  toolaah-core:\n    image: "%s"\n  toolaah-secrets-init:\n    image: "%s"\n' \
  "$PG_IMG" "$CORE_A" "$CORE_A" > "$W/teardown.yaml"

# Pins in the images.lock format of ops/pc-deploy/build-images.sh.
pin() { printf '# test pin %s\ntoolaah-postgres %s\ntoolaah-secrets-init %s\ntoolaah-core %s\n' "$1" "$PG_IMG" "$CORE_A" "$2" > "$W/pins/$1"; }
pin A "$CORE_A"
pin B "$CORE_B"
# Never ready: the postgres image has no httpd, so core exits at once.
pin never "$PG_IMG"
pin zero "${CORE_A%@*}@sha256:0000000000000000000000000000000000000000000000000000000000000000"
pin tag busybox:1.36
PIN_A=$W/pins/A PIN_B=$W/pins/B

# SQL dir for the upgrade: contracts/sql plus one test migration.
cp -R "$REPO/contracts/sql" "$W/sql"
printf 'CREATE TABLE lifecycle_9990 (i int);\n' > "$W/sql/9990_lifecycle_test.sql"

ST=$W/state
COMMON=(--project "$PROJECT" --compose-file "$W/compose.yaml")
UP_ARGS=(--secrets-dir "$W/secrets" --backup-dir "$W/backups" --sql-dir "$W/sql")

# run TAG SCRIPT ARGS...: runs ops/pc-deploy/SCRIPT (or a full path); sets RC,
# OUT and ERR.
run() {
  local tag=$1 script=$2
  shift 2
  [[ $script == /* ]] || script=$REPO/ops/pc-deploy/$script
  OUT=$W/out/$tag.out ERR=$W/out/$tag.err
  set +e
  bash "$script" "$@" > "$OUT" 2> "$ERR"
  RC=$?
  set -e
}

# cid SERVICE: container id of a service of the test project.
cid() { docker ps -aq --filter "label=$LABEL" --filter "label=com.docker.compose.service=$1"; }
# q DB SQL: one value from the test DB over the container's local socket.
q() { docker exec -i -u postgres "$(cid toolaah-postgres)" psql -X -q -d "$1" -tA -v ON_ERROR_STOP=1 -c "$2"; }
core_image() { docker inspect --format '{{.Config.Image}}' "$(cid toolaah-core)"; }
# ids: the long-running containers; the one-shot toolaah-secrets-init runs again on every up.
ids() {
  docker ps -aq --filter "label=$LABEL" | sort | xargs -r docker inspect \
    --format '{{index .Config.Labels "com.docker.compose.service"}} {{.Id}} {{.State.StartedAt}}' | grep -v '^toolaah-secrets-init '
}
# snap DIR: names, modes and contents of a state folder, for "unchanged".
snap() {
  if [[ -d $1 ]]; then
    (cd "$1" && find . -printf '%p %m %s\n' | LC_ALL=C sort && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum)
  else
    echo absent
  fi
}
dbs() { q postgres "SELECT string_agg(datname, ',' ORDER BY datname) FROM pg_database"; }

# migrate.sh through the operator's DB runner ops/pc-deploy/db-run.sh (CR-214): a throwaway
# container of the running toolaah-postgres image on the project network, as the calling user.
# --secrets-dir goes in ARGS here; t_db_run_refusals covers it before SCRIPT too.
migrate() {
  bash "$REPO/ops/pc-deploy/db-run.sh" --project "$PROJECT" pc-deploy/migrate.sh --secrets-dir "$W/secrets" \
    > "$W/out/migrate-direct.out" 2> "$W/out/migrate-direct.err"
}

fail() { echo "  $*" >&2; exit 1; }
want_rc() { [[ $RC -eq $1 ]] || fail "exit $RC, want $1: $(head -n 3 "$ERR")"; }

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

t_bad_option() {
  local s
  for s in start stop status upgrade rollback db-run; do
    run "bogus-$s" "$s.sh" --bogus
    want_rc 2
    grep -q '^usage: ' "$ERR" || fail "$s.sh: no usage line"
  done
}

t_zero_pin_refused() {
  local p
  for p in zero tag; do
    run "pin-$p" start.sh "${COMMON[@]}" --state-dir "$ST" --pin "$W/pins/$p"
    want_rc 2
    [[ $(wc -l < "$ERR") -eq 1 ]] || fail "$p: not one stderr line: $(cat "$ERR")"
    grep -q '^start: pin .*busybox' "$ERR" || fail "$p: does not name the image: $(cat "$ERR")"
    [[ -z $(docker ps -aq --filter "label=$LABEL") ]] || fail "$p: a container exists"
    [[ ! -e $ST/current.pin ]] || fail "$p: current.pin written"
  done
}

t_missing_dependency_refused() {
  local c=$W/repo-copy before
  mkdir -p "$c/ops/pc-deploy" "$c/ops/pc-backup" "$c/deploy/images"
  cp "$REPO"/ops/pc-deploy/{start,stop,status,upgrade,rollback,migrate}.sh "$c/ops/pc-deploy/"
  cp "$REPO/ops/pc-backup/restore.sh" "$c/ops/pc-backup/"
  cp "$REPO/deploy/images/pin-check.sh" "$c/deploy/images/"
  before=$(snap "$ST")
  run missing-dep "$c/ops/pc-deploy/upgrade.sh" "${COMMON[@]}" --state-dir "$ST" --pin "$PIN_B" "${UP_ARGS[@]}"
  want_rc 2
  grep -q '^upgrade: .*ops/pc-backup/backup.sh not found' "$ERR" || fail "does not name backup.sh: $(cat "$ERR")"
  [[ $(snap "$ST") == "$before" ]] || fail "state folder changed"
}

t_start_ready() {
  run start-a start.sh "${COMMON[@]}" --state-dir "$ST" --pin "$PIN_A"
  want_rc 0
  cmp -s "$PIN_A" "$ST/current.pin" || fail "current.pin is not a copy of pin A"
  [[ $(stat -c %a "$ST") == 700 ]] || fail "state dir mode $(stat -c %a "$ST")"
  run status-a status.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
  grep -qx "toolaah-postgres running $PG_IMG" "$OUT" || fail "status postgres line: $(cat "$OUT")"
  grep -qx "toolaah-core running $CORE_A" "$OUT" || fail "status core line: $(cat "$OUT")"
  grep -qx "toolaah-secrets-init exited(0) $CORE_A" "$OUT" || fail "status secrets-init line: $(cat "$OUT")"
  grep -qx 'readyz: 200' "$OUT" || fail "no readyz: 200"
  [[ $(core_image) == "$CORE_A" ]] || fail "core runs $(core_image)"
}

t_start_twice_noop() {
  local before
  before=$(ids)
  run start-again start.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
  [[ $(ids) == "$before" ]] || fail "containers recreated or restarted"
}

t_pin_conflict_refused() {
  local before ids_before
  before=$(snap "$ST") ids_before=$(ids)
  run conflict start.sh "${COMMON[@]}" --state-dir "$ST" --pin "$PIN_B"
  want_rc 4
  grep -q 'use upgrade.sh to change the pin' "$ERR" || fail "message: $(cat "$ERR")"
  [[ $(snap "$ST") == "$before" && $(ids) == "$ids_before" ]] || fail "something changed"
}

t_not_ready_times_out() {
  local t0=$SECONDS
  run never start.sh "${COMMON[@]}" --state-dir "$W/state-never" --pin "$W/pins/never" --ready-timeout 10
  want_rc 3
  ((SECONDS - t0 >= 10)) || fail "gave up after $((SECONDS - t0)) s"
  grep -q 'not ready within 10 s' "$ERR" || fail "message: $(cat "$ERR")"
  [[ $(docker inspect --format '{{range .Mounts}}{{.Type}} {{end}}' "$(cid toolaah-core)") != *volume* ]] ||
    fail "core has a volume mount"
  run never-status status.sh "${COMMON[@]}" --state-dir "$W/state-never"
  ((RC != 0)) || fail "status.sh exit 0"
  grep -q '^readyz: ' "$OUT" || fail "no readyz line"
  # Back to the main flow on pin A.
  run restore-a start.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
  [[ $(core_image) == "$CORE_A" ]] || fail "core runs $(core_image)"
}

# CR-214: db-run.sh refuses a script it does not run, ARGS that set --host or --port, and a
# missing --secrets-dir given before SCRIPT or in ARGS.
t_db_run_refusals() {
  run db-run-script db-run.sh --project "$PROJECT" --secrets-dir "$W/secrets" pc-deploy/start.sh
  want_rc 2
  grep -q '^usage: ' "$ERR" || fail "unknown script: no usage line"
  run db-run-host db-run.sh --project "$PROJECT" --secrets-dir "$W/secrets" pc-deploy/migrate.sh --host x
  want_rc 2
  grep -q -- '--host is set by db-run.sh' "$ERR" || fail "message: $(cat "$ERR")"
  run db-run-secrets-before db-run.sh --project "$PROJECT" --secrets-dir "$W/nope" pc-deploy/migrate.sh
  want_rc 2
  grep -qF "secrets dir $W/nope not found" "$ERR" || fail "message: $(cat "$ERR")"
  run db-run-secrets-args db-run.sh --project "$PROJECT" pc-deploy/migrate.sh --secrets-dir "$W/nope"
  want_rc 2
  grep -qF "secrets dir $W/nope not found" "$ERR" || fail "message: $(cat "$ERR")"
}

t_stop_keeps_data() {
  local vol
  migrate || fail "migrate.sh: $(cat "$W/out/migrate-direct.err")"
  q toolaah "CREATE TABLE lifecycle_marker (m text); INSERT INTO lifecycle_marker VALUES ('M1')" > /dev/null
  vol=$(docker volume ls -q --filter "label=$LABEL")
  [[ -n $vol ]] || fail "no project volume"
  run stop-1 stop.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
  run stop-2 stop.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
  run status-stopped status.sh "${COMMON[@]}" --state-dir "$ST"
  ((RC != 0)) || fail "status.sh exit 0 on a stopped stack"
  [[ $(docker volume ls -q --filter "label=$LABEL") == "$vol" ]] || fail "volume gone"
  run start-after-stop start.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
  [[ $(q toolaah "SELECT string_agg(m, ',') FROM lifecycle_marker") == M1 ]] || fail "M1 missing after restart"
}

t_backup_failure_aborts() {
  local before
  mkdir -p "$W/ro-backups"
  chmod 555 "$W/ro-backups"
  before=$(snap "$ST")
  run backup-fail upgrade.sh "${COMMON[@]}" --state-dir "$ST" --pin "$PIN_B" \
    --secrets-dir "$W/secrets" --backup-dir "$W/ro-backups" --sql-dir "$W/sql"
  want_rc 5
  grep -qx 'upgrade: step backup failed; nothing changed' "$ERR" || fail "message: $(cat "$ERR")"
  [[ $(snap "$ST") == "$before" ]] || fail "state folder changed"
  [[ -z $(ls -A "$W/ro-backups") ]] || fail "something written to the backup dir"
  [[ $(core_image) == "$CORE_A" ]] || fail "core runs $(core_image)"
  [[ $(docker inspect --format '{{.State.Status}}' "$(cid toolaah-core)") == running ]] || fail "core not running"
}

t_upgrade_ok() {
  local b
  run upgrade upgrade.sh "${COMMON[@]}" --state-dir "$ST" --pin "$PIN_B" "${UP_ARGS[@]}"
  want_rc 0
  mapfile -t b < <(find "$W/backups" -mindepth 1 -maxdepth 1)
  [[ ${#b[@]} -eq 1 && -f ${b[0]}/CHECKSUMS.sha256 ]] || fail "backups: ${b[*]}"
  [[ $(cat "$ST/pre-upgrade-backup") == "${b[0]}" ]] || fail "pre-upgrade-backup: $(cat "$ST/pre-upgrade-backup")"
  cmp -s "$ST/previous.pin" "$PIN_A" || fail "previous.pin is not pin A"
  cmp -s "$ST/current.pin" "$PIN_B" || fail "current.pin is not pin B"
  [[ $(q toolaah "SELECT count(*) FROM schema_migrations WHERE filename = '9990_lifecycle_test.sql'") == 1 ]] ||
    fail "no 9990 row"
  [[ $(core_image) == "$CORE_B" ]] || fail "core runs $(core_image)"
  run status-b status.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
  grep -qx "toolaah-core running $CORE_B" "$OUT" || fail "status core line: $(cat "$OUT")"
  q toolaah "INSERT INTO lifecycle_marker VALUES ('M2')" > /dev/null
}

t_rollback_needs_confirm() {
  local before dbs_before
  before=$(snap "$ST") dbs_before=$(dbs)
  run rollback-noconfirm rollback.sh "${COMMON[@]}" --state-dir "$ST" --secrets-dir "$W/secrets"
  want_rc 4
  grep -qF "$(cat "$ST/pre-upgrade-backup")" "$OUT" || fail "does not name the backup: $(cat "$OUT")"
  grep -q 'archive database' "$OUT" || fail "does not mention the archive: $(cat "$OUT")"
  grep -q -- '--confirm' "$ERR" || fail "message: $(cat "$ERR")"
  [[ $(snap "$ST") == "$before" && $(dbs) == "$dbs_before" ]] || fail "something changed"
  [[ $(docker inspect --format '{{.State.Status}}' "$(cid toolaah-core)") == running ]] || fail "core stopped"
}

t_rollback_ok() {
  local archive
  run rollback rollback.sh "${COMMON[@]}" --state-dir "$ST" --secrets-dir "$W/secrets" --confirm
  want_rc 0
  [[ $(q toolaah "SELECT string_agg(m, ',' ORDER BY m) FROM lifecycle_marker") == M1 ]] || fail "toolaah markers"
  [[ $(q toolaah "SELECT to_regclass('public.lifecycle_9990') IS NULL") == t ]] || fail "9990 table present"
  [[ $(q toolaah "SELECT count(*) FROM schema_migrations WHERE filename LIKE '9990_%'") == 0 ]] || fail "9990 row present"
  archive=$(q postgres "SELECT string_agg(datname, ',') FROM pg_database WHERE datname LIKE 'toolaah\_pre\_rollback\_%'")
  [[ $archive =~ ^toolaah_pre_rollback_[0-9]{8}T[0-9]{6}Z$ ]] || fail "archive databases: $archive"
  grep -qF "$archive" "$OUT" || fail "archive name not printed"
  [[ $(q "$archive" "SELECT string_agg(m, ',' ORDER BY m) FROM lifecycle_marker") == M1,M2 ]] || fail "archive lacks M2"
  [[ $(q postgres "SELECT count(*) FROM pg_database WHERE datname = 'toolaah_rollback'") == 0 ]] || fail "staging db left"
  cmp -s "$ST/current.pin" "$PIN_A" || fail "current.pin is not pin A"
  [[ ! -e $ST/previous.pin && ! -e $ST/pre-upgrade-backup ]] || fail "record not removed"
  [[ $(core_image) == "$CORE_A" ]] || fail "core runs $(core_image)"
  run status-rolled status.sh "${COMMON[@]}" --state-dir "$ST"
  want_rc 0
}

t_rollback_without_record_refused() {
  local before dbs_before
  before=$(snap "$ST") dbs_before=$(dbs)
  run rollback-again rollback.sh "${COMMON[@]}" --state-dir "$ST" --secrets-dir "$W/secrets" --confirm
  want_rc 4
  grep -q 'no recorded pre-upgrade backup' "$ERR" || fail "message: $(cat "$ERR")"
  [[ $(snap "$ST") == "$before" && $(dbs) == "$dbs_before" ]] || fail "something changed"
}

t_reupgrade_after_rollback() {
  run reupgrade upgrade.sh "${COMMON[@]}" --state-dir "$ST" --pin "$PIN_B" "${UP_ARGS[@]}"
  want_rc 0
  grep -q '^apply 9990_lifecycle_test.sql' "$OUT" || fail "9990 not applied again: $(cat "$OUT")"
  [[ $(q toolaah "SELECT count(*) FROM schema_migrations WHERE filename = '9990_lifecycle_test.sql'") == 1 ]] ||
    fail "no 9990 row"
  [[ $(find "$W/backups" -mindepth 1 -maxdepth 1 | wc -l) -eq 2 ]] || fail "no second backup"
  [[ $(core_image) == "$CORE_B" ]] || fail "core runs $(core_image)"
}

t_no_volume_removal() {
  if grep -nE 'down +-v|--volumes|volume +(rm|prune)|system +prune|rm +-v' \
    "$REPO"/ops/pc-deploy/{start,stop,status,upgrade,rollback}.sh; then
    fail "volume removal found"
  fi
}

t_no_secret_in_output() {
  local c s
  mkdir -p "$W/logs"
  for c in $(docker ps -aq --filter "label=$LABEL"); do
    docker logs "$c" > "$W/logs/$c.log" 2>&1 || true
  done
  for s in "${SECRETS[@]}"; do
    if grep -rqF -- "$s" "$W/out" "$W/logs" "$ST" "$W/state-never"; then
      fail "a secret appears in captured output, container logs or the state folder"
    fi
    if [[ -d $REPO/evidence/CR-206d ]] && grep -rqF -- "$s" "$REPO/evidence/CR-206d"; then
      fail "a secret appears in evidence/CR-206d"
    fi
  done
}

t_teardown_clean() {
  teardown
  [[ -z $(docker ps -aq --filter "label=$LABEL") ]] || fail "container left"
  [[ -z $(docker network ls -q --filter "label=$LABEL") && -z $(docker network ls -q --filter "name=^$PROJECT") ]] ||
    fail "network left"
  [[ -z $(docker volume ls -q --filter "label=$LABEL") && -z $(docker volume ls -q --filter "name=^$PROJECT") ]] ||
    fail "volume left"
}

check bad_option
check zero_pin_refused
check missing_dependency_refused
check start_ready
check start_twice_noop
check pin_conflict_refused
check not_ready_times_out
check db_run_refusals
check stop_keeps_data
check backup_failure_aborts
check upgrade_ok
check rollback_needs_confirm
check rollback_ok
check rollback_without_record_refused
check reupgrade_after_rollback
check no_volume_removal
check no_secret_in_output
check teardown_clean

if ((FAILS)); then
  echo "test: $FAILS case(s) failed"
  exit 1
fi
echo "test: all cases passed"
