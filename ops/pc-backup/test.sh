#!/usr/bin/env bash
# Self-test for ops/pc-backup/backup.sh and restore.sh (CR-205). Runs
# postgres:16 as Compose project toolaah-pcbackup-test (no host port), builds
# the real schema with ops/pc-deploy/migrate.sh, seeds synthetic rows and runs
# both scripts in a throwaway postgres:16 runner container on that project's
# network, as the calling user, with the repo mounted read-only. Secrets are
# synthetic and live in a mktemp dir. Touches no other Compose project.
# Usage: bash ops/pc-backup/test.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
PROJECT=toolaah-pcbackup-test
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

for t in docker sha256sum; do
  command -v "$t" > /dev/null || { echo "test: $t not found" >&2; exit 2; }
done

rand() { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24; }

# Synthetic secrets, mode 600. The superuser one has ':' and '\' to exercise
# the pgpass and conninfo escaping. The other three are only for migrate.sh.
mkdir -p "$W/secrets" "$W/out" "$W/tmpls" "$W/backups" "$W/fakebin"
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

# Wrapper run inside the runner: runs the command, then records what is left
# in the container's /tmp (where the scripts make their pgpass dir). With
# --fake-date, a date that always prints FAKE_STAMP comes first on PATH.
FAKE_STAMP=20000101T000000Z
cat > "$W/wrap.sh" << 'EOF'
#!/bin/bash
tag=$1
shift
if [[ $1 == --fake-date ]]; then
  PATH=/work/fakebin:$PATH
  shift
fi
rc=0
"$@" || rc=$?
ls -A /tmp > "/work/tmpls/$tag"
exit "$rc"
EOF
printf '#!/bin/sh\necho %s\n' "$FAKE_STAMP" > "$W/fakebin/date"
chmod 755 "$W/fakebin/date"

# run TAG [--fake-date] SCRIPT ARGS...: runs SCRIPT (a repo path) in the runner
# against service db; sets RC, OUT and ERR.
run() {
  local tag=$1 fake=()
  shift
  if [[ $1 == --fake-date ]]; then
    fake=(--fake-date)
    shift
  fi
  local script=$1
  shift
  OUT=$W/out/$tag.out ERR=$W/out/$tag.err
  set +e
  docker run --rm --label "$LABEL" --network "$NET" --user "$(id -u):$(id -g)" \
    -v "$REPO:/repo:ro" -v "$W:/work" postgres:16 \
    bash /work/wrap.sh "$tag" "${fake[@]}" bash "/repo/$script" --secrets-dir /work/secrets --host db "$@" \
    > "$OUT" 2> "$ERR"
  RC=$?
  set -e
}
backup() {
  local tag=$1
  shift
  local fake=()
  if [[ ${1:-} == --fake-date ]]; then
    fake=(--fake-date)
    shift
  fi
  run "$tag" "${fake[@]}" ops/pc-backup/backup.sh "$@"
}
restore() { run "$1" ops/pc-backup/restore.sh "${@:2}"; }

# q DB SQL: one value from the test DB over the container's local socket.
q() { "${COMPOSE[@]}" --project-directory "$W" exec -T db psql -X -q -U postgres -d "$1" -tA -v ON_ERROR_STOP=1 -c "$2"; }

# snapshot DB: "<table>|<rows>|<md5 of the rows' text in text order>" for every
# table in public, then the ledger head.
snapshot() {
  "${COMPOSE[@]}" --project-directory "$W" exec -T db psql -X -q -U postgres -d "$1" -tA -v ON_ERROR_STOP=1 << 'SQL'
SELECT format('SELECT %L, count(*), md5(coalesce(string_agg(t::text, E''\n'' ORDER BY t::text), '''')) FROM public.%I t',
              c.relname, c.relname)
FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p')
ORDER BY c.relname \gexec
SELECT 'ledger_head', last_seq, encode(last_hash, 'hex') FROM ledger_head WHERE id = 1;
SQL
}
db_exists() { q postgres "SELECT count(*) FROM pg_database WHERE datname = '$1'"; }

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

# Source: the real schema and roles from migrate.sh, then a 5-event hash chain
# with ledger_head on its last row, and party rows.
setup_source() {
  run migrate ops/pc-deploy/migrate.sh
  [[ $RC -eq 0 ]] || { cat "$ERR" >&2; return 1; }
  q toolaah "DO \$\$
DECLARE prev bytea := decode(repeat('00', 32), 'hex'); h bytea;
BEGIN
  FOR i IN 1..5 LOOP
    h := sha256(prev || convert_to('pc-backup-test ' || i, 'UTF8'));
    INSERT INTO event (seq, prev_hash, hash, at, actor, source, action, object_type, object_id, after, version)
    VALUES (i, prev, h, now(), 'pc-backup-test', 'system', 'test.seed', 'test', i::text, jsonb_build_object('i', i), 1);
    prev := h;
  END LOOP;
  UPDATE ledger_head SET last_seq = 5, last_hash = prev WHERE id = 1;
  INSERT INTO legal_entity (name, gstin) VALUES ('Synthetic Entity A', '00AAAAA0000A0Z0');
  INSERT INTO party (code, display_name, legal_entity_id)
  SELECT 'SYN' || g, 'Synthetic Party ' || g, (SELECT min(id) FROM legal_entity) FROM generate_series(1, 3) g;
END \$\$" > /dev/null
  snapshot toolaah > "$W/source.snap"
}

# The backup made by backup_manifest_verifies (cases run in subshells).
first_backup() {
  BK=$(find "$W/backups" -mindepth 1 -maxdepth 1 -name 'toolaah-*' | head -n 1)
  [[ -n $BK ]] || fail "no backup from backup_manifest_verifies"
}

t_backup_manifest_verifies() {
  backup backup_ok --out-dir /work/backups
  [[ $RC -eq 0 && ! -s $ERR ]] || fail "backup exit $RC: $(cat "$ERR")"
  local name
  name=$(ls -A "$W/backups")
  [[ $name =~ ^toolaah-[0-9]{8}T[0-9]{6}Z$ ]] || fail "backups dir holds '$name'"
  local BK=$W/backups/$name
  grep -qx "backup: /work/backups/$name" "$OUT" || fail "stdout: $(cat "$OUT")"
  [[ -f $BK/toolaah.dump && -f $BK/CHECKSUMS.sha256 ]] || fail "dump or manifest missing"
  [[ $(cut -c67- "$BK/CHECKSUMS.sha256" | LC_ALL=C sort) == \
    "$(ls -A "$BK" | grep -vx CHECKSUMS.sha256 | LC_ALL=C sort)" ]] || fail "manifest does not list exactly the other files"
  (cd "$BK" && sha256sum -c --quiet CHECKSUMS.sha256) || fail "sha256sum -c failed"
  [[ $(snapshot toolaah) == "$(cat "$W/source.snap")" ]] || fail "source changed by the backup"

  # Each tampered copy is refused with exit 3 and no target DB is created.
  local t
  for t in byte extra deleted nomanifest; do
    cp -a "$BK" "$W/tamper-$t"
  done
  local before after
  before=$(sha256sum < "$W/tamper-byte/toolaah.dump")
  printf 'X' | dd of="$W/tamper-byte/toolaah.dump" bs=1 seek=200 conv=notrunc status=none
  after=$(sha256sum < "$W/tamper-byte/toolaah.dump")
  if [[ $before == "$after" ]]; then
    printf 'Y' | dd of="$W/tamper-byte/toolaah.dump" bs=1 seek=200 conv=notrunc status=none
  fi
  echo extra > "$W/tamper-extra/notes.txt"
  rm "$W/tamper-deleted/toolaah.dump"
  rm "$W/tamper-nomanifest/CHECKSUMS.sha256"
  local want
  for t in byte extra deleted nomanifest; do
    restore "tamper_$t" --backup "/work/tamper-$t" --target-db "toolaah_tamper_$t"
    [[ $RC -eq 3 ]] || fail "tamper $t: exit $RC, want 3: $(cat "$ERR")"
    case $t in
      byte) want='file toolaah.dump in .* does not match the manifest' ;;
      extra) want='file notes.txt in .* is not in the manifest' ;;
      deleted) want='listed file toolaah.dump is missing' ;;
      nomanifest) want='manifest .*CHECKSUMS.sha256 is missing' ;;
    esac
    [[ $(wc -l < "$ERR") -eq 1 ]] && grep -qE "^restore: $want" "$ERR" || fail "tamper $t message: $(cat "$ERR")"
    [[ $(db_exists "toolaah_tamper_$t") == 0 ]] || fail "tamper $t: target database exists"
  done
}

t_backup_never_overwrites() {
  mkdir -p "$W/backups-fixed/toolaah-$FAKE_STAMP"
  echo keep > "$W/backups-fixed/toolaah-$FAKE_STAMP/marker"
  local before
  before=$(cd "$W/backups-fixed" && find . | LC_ALL=C sort && cat "toolaah-$FAKE_STAMP/marker")
  backup exists --fake-date --out-dir /work/backups-fixed
  [[ $RC -eq 3 ]] || fail "exit $RC, want 3: $(cat "$ERR")"
  [[ $(cat "$ERR") == "backup: backup dir /work/backups-fixed/toolaah-$FAKE_STAMP already exists; nothing written" ]] ||
    fail "message: $(cat "$ERR")"
  [[ $(cd "$W/backups-fixed" && find . | LC_ALL=C sort && cat "toolaah-$FAKE_STAMP/marker") == "$before" ]] ||
    fail "existing dir changed or a staging dir left"
  [[ ! -s $OUT ]] || fail "stdout on refusal: $(cat "$OUT")"

  # The fake clock with a free out dir gives exactly that name, via the rename.
  mkdir -p "$W/backups-fake"
  backup fake_ok --fake-date --out-dir /work/backups-fake
  [[ $RC -eq 0 ]] || fail "fake-clock backup exit $RC: $(cat "$ERR")"
  [[ $(ls -A "$W/backups-fake") == "toolaah-$FAKE_STAMP" ]] || fail "fake-clock dir: $(ls -A "$W/backups-fake")"

  # Failures leave neither a toolaah-* nor a .partial dir: unreachable server,
  # and a dump failure after the staging dir is made (no such database).
  local tag
  for tag in backup_fail backup_fail_db; do
    mkdir -p "$W/$tag"
    if [[ $tag == backup_fail ]]; then
      backup "$tag" --out-dir "/work/$tag" --port 5433
    else
      backup "$tag" --out-dir "/work/$tag" --dbname toolaah_missing
    fi
    [[ $RC -eq 1 ]] || fail "$tag exit $RC, want 1: $(cat "$ERR")"
    [[ $(wc -l < "$ERR") -eq 1 ]] && grep -q '^backup: ' "$ERR" || fail "$tag stderr: $(cat "$ERR")"
    [[ -z $(ls -A "$W/$tag") ]] || fail "$tag left: $(ls -A "$W/$tag")"
  done
}

t_restore_roundtrip_isolated() {
  first_backup
  [[ $(db_exists toolaah_restore) == 0 ]] || fail "toolaah_restore exists before the restore"
  restore restore_ok --backup "/work/backups/${BK##*/}" --target-db toolaah_restore
  [[ $RC -eq 0 && ! -s $ERR ]] || fail "exit $RC: $(cat "$ERR")"
  grep -qx "restore: toolaah_restore restored from /work/backups/${BK##*/}" "$OUT" || fail "stdout: $(cat "$OUT")"
  [[ $(q postgres "SELECT pg_get_userbyid(datdba) FROM pg_database WHERE datname = 'toolaah_restore'") == postgres ]] ||
    fail "owner is not postgres"
  [[ $(snapshot toolaah_restore) == "$(cat "$W/source.snap")" ]] || fail "restored tables differ from the source"
  [[ $(grep -c . "$W/source.snap") -gt 20 ]] || fail "source snapshot has too few tables"
  grep -q '^event|5|' "$W/source.snap" || fail "source has no 5-event chain"
  [[ $(q toolaah_restore "SELECT last_seq || ':' || encode(last_hash, 'hex') FROM ledger_head") == \
    "$(q toolaah "SELECT last_seq || ':' || encode(last_hash, 'hex') FROM ledger_head")" ]] || fail "ledger_head differs"
  [[ $(q toolaah_restore "SELECT h.last_seq = 5 AND h.last_hash = e.hash FROM ledger_head h JOIN event e ON e.seq = h.last_seq") == t ]] ||
    fail "ledger_head is not the last event"
}

t_restore_refuses_non_empty() {
  first_backup
  q toolaah_restore "DELETE FROM party WHERE code = 'SYN3'" > /dev/null
  local before
  before=$(snapshot toolaah_restore)
  restore restore_refused --backup "/work/backups/${BK##*/}" --target-db toolaah_restore
  [[ $RC -eq 4 ]] || fail "exit $RC, want 4: $(cat "$ERR")"
  [[ $(cat "$ERR") == 'restore: target toolaah_restore is not empty; pass --clean to replace its objects' ]] ||
    fail "message: $(cat "$ERR")"
  [[ $(snapshot toolaah_restore) == "$before" ]] || fail "refused restore changed the target"
  restore restore_clean --backup "/work/backups/${BK##*/}" --target-db toolaah_restore --clean
  [[ $RC -eq 0 && ! -s $ERR ]] || fail "--clean exit $RC: $(cat "$ERR")"
  [[ $(snapshot toolaah_restore) == "$(cat "$W/source.snap")" ]] || fail "--clean restore differs from the source"
}

t_no_secret_in_output() {
  "${COMPOSE[@]}" --project-directory "$W" logs --no-color db > "$W/out/db.log" 2>&1
  local s d
  for s in "${SECRETS[@]}"; do
    for d in "$W/out" "$W/backups" "$W/backups-fake"; do
      ! grep -rqaF -- "$s" "$d" || fail "secret value in $d"
    done
    if [[ -d $REPO/evidence/CR-205 ]]; then
      ! grep -rqaF -- "$s" "$REPO/evidence/CR-205" || fail "secret value in evidence/CR-205"
    fi
  done
}

t_pgpass_removed() {
  local tag
  for tag in backup_ok restore_ok backup_fail backup_fail_db restore_refused tamper_byte; do
    [[ -f $W/tmpls/$tag ]] || fail "no /tmp listing for $tag"
    [[ ! -s $W/tmpls/$tag ]] || fail "left in /tmp after $tag: $(cat "$W/tmpls/$tag")"
  done
  ! grep -q pgpass "$W"/out/*.err || fail "pgpass named in output"
}

teardown
"${COMPOSE[@]}" --project-directory "$W" up -d --wait --quiet-pull > "$W/out/up.log" 2>&1 || {
  cat "$W/out/up.log" >&2
  echo "test: could not start $PROJECT" >&2
  exit 1
}
setup_source || {
  echo "test: could not build the source database" >&2
  exit 1
}

for c in backup_manifest_verifies backup_never_overwrites restore_roundtrip_isolated \
  restore_refuses_non_empty no_secret_in_output pgpass_removed; do
  check "$c"
done

teardown
left=$(
  docker ps -a --filter "label=$LABEL" -q
  docker ps -a --filter "name=$PROJECT" -q
  docker network ls --filter "label=$LABEL" -q
  docker network ls --filter "name=$PROJECT" -q
  docker volume ls --filter "label=$LABEL" -q
  docker volume ls --filter "name=$PROJECT" -q
)
if [[ -z $left ]]; then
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
