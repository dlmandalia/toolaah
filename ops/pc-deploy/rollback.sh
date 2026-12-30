#!/usr/bin/env bash
# Rolls the PC-only stack (CR-206d) back to the state recorded by upgrade.sh:
# the previous pin and the pre-upgrade backup. With --confirm it stops
# toolaah-core, restores the backup with ops/pc-backup/restore.sh (checksums
# first) into a fresh database toolaah_rollback, then in one transaction
# renames toolaah to toolaah_pre_rollback_<UTC stamp> and toolaah_rollback to
# toolaah, switches current.pin back to previous.pin, starts the stack and
# waits for GET /readyz 200. No database is dropped: everything written since
# the backup stays in the archive database. Never removes a volume.
# See docs/pc-deploy/RUNBOOK.md.
# Usage: bash ops/pc-deploy/rollback.sh [--confirm] [--project NAME]
#   [--compose-file FILE] [--state-dir DIR] [--ready-timeout SECONDS]
#   [--secrets-dir DIR]
# Exit (the same table for all five lifecycle scripts; see RUNBOOK.md):
#   0 done
#   1 Docker/Compose or other runtime error, or an upgrade/rollback step
#     failed after changes began
#   2 usage or input error: unknown option, missing Compose file, pin or
#     called script, invalid pin
#   3 /readyz not 200 within --ready-timeout
#   4 refused by state: no recorded pin, a --pin that differs from the
#     recorded one, no recorded pre-upgrade backup, --confirm missing, stack
#     not up for upgrade
#   5 upgrade.sh only: the pre-upgrade backup failed, nothing was changed
# rollback.sh uses 0-4; 1 also covers a leftover toolaah_rollback database.
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-deploy/rollback.sh [--confirm] [--project NAME] [--compose-file FILE] [--state-dir DIR] [--ready-timeout SECONDS] [--secrets-dir DIR]" >&2
  exit 2
}
me=rollback
die() {
  local rc=$1
  shift
  echo "$me: $*" >&2
  exit "$rc"
}

REPO=$(cd "$(dirname "$0")/../.." && pwd)
project=toolaah
compose_file=$REPO/deploy/compose.pc-only.yaml
state_dir=/var/lib/toolaah/pc-deploy
ready_timeout=300
secrets_dir=/etc/toolaah/secrets
confirm=0

while (($#)); do
  case $1 in
    --project | --compose-file | --state-dir | --ready-timeout | --secrets-dir)
      (($# >= 2)) || usage
      case $1 in
        --project) project=$2 ;;
        --compose-file) compose_file=$2 ;;
        --state-dir) state_dir=$2 ;;
        --ready-timeout) ready_timeout=$2 ;;
        --secrets-dir) secrets_dir=$2 ;;
      esac
      shift 2
      ;;
    --confirm)
      confirm=1
      shift
      ;;
    *) usage ;;
  esac
done
[[ -n $project && -n $compose_file && -n $state_dir && -n $secrets_dir ]] || usage
[[ $ready_timeout =~ ^[1-9][0-9]{0,5}$ ]] || usage

[[ -f $compose_file ]] || die 2 "compose file $compose_file not found"
for f in ops/pc-backup/restore.sh deploy/images/pin-check.sh; do
  [[ -f $REPO/$f ]] || die 2 "$REPO/$f not found"
done
[[ -d $secrets_dir ]] || die 2 "secrets dir $secrets_dir not found"
command -v docker > /dev/null || die 1 "docker not found on PATH"
secrets_dir=$(cd "$secrets_dir" && pwd -P)

tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

ZERO=sha256:0000000000000000000000000000000000000000000000000000000000000000

# The pin is the images.lock format of ops/pc-deploy/build-images.sh (#992):
# "<service> <image>@sha256:<digest>" lines and # comments. pin_override PIN
# OUT writes the Compose override that sets each service's image: from it;
# compose() passes that override as the second -f. This is the only place
# that knows the pin format.
pin_override() {
  local pin=$1 out=$2 line svc ref rest n=0
  declare -A seen=()
  echo services: > "$out"
  while IFS= read -r line || [[ -n $line ]]; do
    n=$((n + 1))
    line=${line%$'\r'}
    [[ $line =~ ^[[:space:]]*(#|$) ]] && continue
    read -r svc ref rest <<< "$line"
    [[ -n $ref && -z $rest && $svc =~ ^[a-z0-9][a-z0-9_.-]*$ && $ref =~ ^[A-Za-z0-9._/:@-]+$ ]] ||
      die 2 "pin $pin line $n is not '<service> <image>'"
    [[ -z ${seen[$svc]+x} ]] || die 2 "pin $pin names service $svc twice"
    seen[$svc]=1
    [[ $ref != *"@$ZERO" ]] || die 2 "pin $pin: all-zero digest for $svc: $ref"
    printf '  %s:\n    image: "%s"\n' "$svc" "$ref" >> "$out"
  done < "$pin"
  local want
  want=$(docker compose -p "$project" -f "$compose_file" config --no-consistency --services 2> "$tmp/err") ||
    die 1 "docker compose config of $compose_file failed: $(head -n 1 "$tmp/err")"
  for svc in $want; do
    [[ -n ${seen[$svc]+x} ]] || die 2 "pin $pin has no image for service $svc"
    unset "seen[$svc]"
  done
  for svc in "${!seen[@]}"; do
    die 2 "pin $pin names service $svc, which $compose_file does not have"
  done
}

# validate PIN OUT: pin_override, then the resolved Compose config must pass
# deploy/images/pin-check.sh. Changes nothing.
validate() {
  pin_override "$1" "$2"
  docker compose -p "$project" -f "$compose_file" -f "$2" config > "$tmp/resolved.yaml" 2> "$tmp/err" ||
    die 2 "pin $1: docker compose config failed: $(head -n 1 "$tmp/err")"
  if ! bash "$REPO/deploy/images/pin-check.sh" "$tmp/resolved.yaml" 2> "$tmp/err"; then
    die 2 "pin $1: $(head -n 1 "$tmp/err" | sed 's/^[^:]*:[0-9]*: //')"
  fi
}

# compose OVERRIDE ARGS...: every Compose call goes through here.
compose() {
  local ov=$1
  shift
  docker compose -p "$project" -f "$compose_file" -f "$ov" "$@"
}

# probe OVERRIDE: one HTTP/1.0 GET /readyz to toolaah-core:8080 from inside
# toolaah-postgres (no host port; core is distroless). PROBE is set to 200 or
# the cause.
probe() {
  local out rc=0 code
  out=$(compose "$1" exec -T toolaah-postgres timeout 5 bash -c '
    exec 3<> /dev/tcp/toolaah-core/8080 || exit 7
    printf "GET /readyz HTTP/1.0\r\nHost: toolaah-core\r\n\r\n" >&3
    IFS= read -r line <&3 || exit 8
    printf "%s\n" "$line"' 2>&1) || rc=$?
  if ((rc == 0)) && [[ $out =~ ^HTTP/[0-9.]+\ ([0-9]{3}) ]]; then
    code=${BASH_REMATCH[1]}
    if [[ $code == 200 ]]; then PROBE=200; else PROBE="http $code"; fi
  elif ((rc == 124)); then
    PROBE="no answer within 5 s"
  elif [[ $out == *"Connection refused"* ]]; then
    PROBE="connection refused"
  elif [[ $out == *"not running"* || $out == *"No such container"* || $out == *"no container"* ]]; then
    PROBE="toolaah-postgres not running"
  elif [[ $out == *"Name or service not known"* || $out == *"name resolution"* ]]; then
    PROBE="toolaah-core not reachable"
  elif ((rc == 8)); then
    PROBE="empty answer"
  else
    PROBE="probe failed: $(head -n 1 <<< "$out")"
  fi
}

# wait_ready OVERRIDE: polls probe until 200 or --ready-timeout; returns 1 on
# timeout with PROBE holding the last result.
wait_ready() {
  local end=$((SECONDS + ready_timeout))
  while :; do
    probe "$1"
    [[ $PROBE != 200 ]] || return 0
    ((SECONDS < end)) || return 1
    sleep 2
  done
}

# put SRC NAME: byte copy of SRC to <state-dir>/NAME through a temp file in
# the same folder and mv, so NAME is never half-written. Returns 1 on failure.
put() {
  local t
  t=$(mktemp "$state_dir/.$2.XXXXXX") || return 1
  if ! cat -- "$1" > "$t" || ! mv -f -- "$t" "$state_dir/$2"; then
    rm -f -- "$t"
    return 1
  fi
}

# db_run OVERRIDE SCRIPT ARGS...: runs <repo>/ops/SCRIPT ARGS --host
# toolaah-postgres --port 5432 in a throwaway container made from the image of
# the running toolaah-postgres container, on its network, as the calling user.
# The repo and --secrets-dir are mounted read-only at their own paths; MOUNTS
# holds any further -v arguments. Secrets pass only as the folder path.
MOUNTS=()
db_run() {
  local ov=$1 script=$2 cid image net
  shift 2
  cid=$(compose "$ov" ps -q toolaah-postgres 2> "$tmp/err") && [[ -n $cid ]] || {
    echo "${me}: toolaah-postgres container not found" >&2
    return 1
  }
  image=$(docker inspect --format '{{.Image}}' "$cid") || return 1
  net=$(docker inspect --format '{{range $k, $v := .NetworkSettings.Networks}}{{$k}} {{end}}' "$cid") || return 1
  net=${net%% *}
  docker run --rm --label "com.docker.compose.project=$project" --network "$net" \
    --user "$(id -u):$(id -g)" --entrypoint bash \
    -v "$REPO:$REPO:ro" -v "$secrets_dir:$secrets_dir:ro" "${MOUNTS[@]}" \
    "$image" "$REPO/ops/$script" "$@" --host toolaah-postgres --port 5432
}

# psql_su ARGS...: psql as postgres over the local socket of toolaah-postgres
# (pg_hba "local all postgres peer"), connected to the postgres database.
psql_su() {
  compose "$tmp/previous.yaml" exec -T -u postgres toolaah-postgres psql -X -q -tA -v ON_ERROR_STOP=1 -d postgres "$@"
}

# 1. Preflight. Nothing is changed.
previous=$state_dir/previous.pin
record=$state_dir/pre-upgrade-backup
backup=
[[ ! -f $record ]] || IFS= read -r backup < "$record" || true
[[ -f $previous && $backup == /* && -d $backup ]] || die 4 "no recorded pre-upgrade backup in $state_dir; nothing to roll back"
validate "$previous" "$tmp/previous.yaml"
staging=$(psql_su -c "SELECT count(*) FROM pg_database WHERE datname = 'toolaah_rollback'" 2> "$tmp/err") ||
  die 1 "cannot query toolaah-postgres: $(head -n 1 "$tmp/err")"
[[ $staging == 0 ]] || die 1 "staging database toolaah_rollback already exists; rename or remove it by hand first; nothing changed"

# 2. Confirmation.
archive=toolaah_pre_rollback_$(date -u +%Y%m%dT%H%M%SZ)
echo "$me: restores the pre-upgrade backup $backup as database toolaah"
echo "$me: everything written to toolaah since that backup is moved to the archive database $archive and is no longer used"
echo "$me: switches back to the previous pin $previous"
((confirm)) || die 4 "pass --confirm to roll back; nothing changed"

# 3. Stop core.
compose "$tmp/previous.yaml" stop toolaah-core 2> "$tmp/err" ||
  die 1 "step stop failed: $(tail -n 1 "$tmp/err"); toolaah database unchanged"

# 4. Restore into the staging database, never into toolaah, and never --clean.
MOUNTS=(-v "$backup:$backup:ro")
db_run "$tmp/previous.yaml" pc-backup/restore.sh --secrets-dir "$secrets_dir" --backup "$backup" --target-db toolaah_rollback ||
  die 1 "step restore failed; toolaah database unchanged"

# 5. Swap both names in one transaction; refused while another session is on
# toolaah. No database is dropped.
psql_su -v archive="$archive" > /dev/null 2> "$tmp/err" << 'SQL' || die 1 "step swap failed, neither database renamed: $(head -n 1 "$tmp/err")"
BEGIN;
DO $$
BEGIN
  IF EXISTS (SELECT FROM pg_stat_activity WHERE datname IN ('toolaah', 'toolaah_rollback') AND pid <> pg_backend_pid()) THEN
    RAISE EXCEPTION 'another session is connected to toolaah or toolaah_rollback';
  END IF;
END
$$;
ALTER DATABASE toolaah RENAME TO :"archive";
ALTER DATABASE toolaah_rollback RENAME TO toolaah;
COMMIT;
SQL
echo "$me: toolaah restored from $backup; the post-upgrade data is in database $archive"

# 6. Pin: back to the previous one; the record is removed so a second
# rollback is refused.
put "$previous" current.pin || die 1 "step pin failed: cannot write $state_dir/current.pin"
rm -f -- "$previous" "$record" || die 1 "step pin failed: cannot remove the record in $state_dir"

# 7. Start and wait.
compose "$tmp/previous.yaml" up -d 2> "$tmp/err" || die 1 "step start failed: $(tail -n 1 "$tmp/err")"
wait_ready "$tmp/previous.yaml" || die 3 "toolaah-core not ready within $ready_timeout s: $PROBE"
echo "$me: done, ready (readyz: 200); archive database $archive"
