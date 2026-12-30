#!/usr/bin/env bash
# Upgrades the PC-only stack (CR-206d) to a new image pin, in this order:
# preflight; pre-upgrade backup with ops/pc-backup/backup.sh; record the
# previous pin and the backup in the state folder; ops/pc-deploy/migrate.sh;
# switch <state-dir>/current.pin to a copy of --pin; docker compose up -d; wait
# for GET /readyz 200. A failed backup changes nothing. A later failed step
# prints the rollback.sh command and does not roll back by itself. Never
# removes a volume. See docs/pc-deploy/RUNBOOK.md.
# Usage: bash ops/pc-deploy/upgrade.sh --pin FILE [--project NAME]
#   [--compose-file FILE] [--state-dir DIR] [--ready-timeout SECONDS]
#   [--secrets-dir DIR] [--backup-dir DIR] [--sql-dir DIR]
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
# upgrade.sh uses all of them.
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-deploy/upgrade.sh --pin FILE [--project NAME] [--compose-file FILE] [--state-dir DIR] [--ready-timeout SECONDS] [--secrets-dir DIR] [--backup-dir DIR] [--sql-dir DIR]" >&2
  exit 2
}
me=upgrade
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
backup_dir=/var/lib/toolaah/backups
sql_dir=
pin=

while (($#)); do
  case $1 in
    --pin | --project | --compose-file | --state-dir | --ready-timeout | --secrets-dir | --backup-dir | --sql-dir)
      (($# >= 2)) || usage
      case $1 in
        --pin) pin=$2 ;;
        --project) project=$2 ;;
        --compose-file) compose_file=$2 ;;
        --state-dir) state_dir=$2 ;;
        --ready-timeout) ready_timeout=$2 ;;
        --secrets-dir) secrets_dir=$2 ;;
        --backup-dir) backup_dir=$2 ;;
        --sql-dir) sql_dir=$2 ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $pin && -n $project && -n $compose_file && -n $state_dir && -n $secrets_dir && -n $backup_dir ]] || usage
[[ $ready_timeout =~ ^[1-9][0-9]{0,5}$ ]] || usage

[[ -f $compose_file ]] || die 2 "compose file $compose_file not found"
[[ -f $pin ]] || die 2 "pin $pin not found"
for f in ops/pc-backup/backup.sh ops/pc-deploy/migrate.sh deploy/images/pin-check.sh; do
  [[ -f $REPO/$f ]] || die 2 "$REPO/$f not found"
done
[[ -d $secrets_dir ]] || die 2 "secrets dir $secrets_dir not found"
[[ -d $backup_dir ]] || die 2 "backup dir $backup_dir not found"
[[ -z $sql_dir || -d $sql_dir ]] || die 2 "sql dir $sql_dir not found"
command -v docker > /dev/null || die 1 "docker not found on PATH"
secrets_dir=$(cd "$secrets_dir" && pwd -P)
backup_dir=$(cd "$backup_dir" && pwd -P)
[[ -z $sql_dir ]] || sql_dir=$(cd "$sql_dir" && pwd -P)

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

# step_failed NAME RC: a step after the backup failed; print the rollback
# command with this run's paths and exit RC. No automatic rollback.
step_failed() {
  echo "$me: step $1 failed" >&2
  echo "$me: to go back to the previous pin and the pre-upgrade backup, run:" >&2
  printf '  bash %q --project %q --compose-file %q --state-dir %q --secrets-dir %q --confirm\n' \
    "$REPO/ops/pc-deploy/rollback.sh" "$project" "$compose_file" "$state_dir" "$secrets_dir" >&2
  exit "$2"
}

# 1. Preflight: both pins valid, the stack up. Nothing is changed.
current=$state_dir/current.pin
[[ -f $current ]] || die 4 "no recorded pin in $state_dir; start the stack with start.sh --pin first"
validate "$current" "$tmp/current.yaml"
validate "$pin" "$tmp/new.yaml"
running=$(compose "$tmp/current.yaml" ps --status running -q toolaah-postgres 2> "$tmp/err") ||
  die 1 "docker compose ps failed: $(head -n 1 "$tmp/err")"
[[ -n $running ]] || die 4 "toolaah-postgres is not running; start the stack with start.sh first"

# 2. Backup, before any write to the state folder.
MOUNTS=(-v "$backup_dir:$backup_dir")
if ! db_run "$tmp/current.yaml" pc-backup/backup.sh --secrets-dir "$secrets_dir" --out-dir "$backup_dir" > "$tmp/backup.out"; then
  die 5 "step backup failed; nothing changed"
fi
backup=$(sed -n 's/^backup: //p' "$tmp/backup.out" | tail -n 1)
[[ $backup == /* && -f $backup/CHECKSUMS.sha256 ]] || die 5 "step backup failed (no backup dir with CHECKSUMS.sha256 reported); nothing changed"
echo "$me: pre-upgrade backup $backup"

# 3. Record the previous pin and the backup.
printf '%s\n' "$backup" > "$tmp/pre-upgrade-backup"
put "$current" previous.pin && put "$tmp/pre-upgrade-backup" pre-upgrade-backup || {
  echo "$me: step record failed; cannot write $state_dir" >&2
  exit 1
}

# 4. Migrate.
MOUNTS=()
[[ -z $sql_dir ]] || MOUNTS=(-v "$sql_dir:$sql_dir:ro")
args=(--secrets-dir "$secrets_dir")
[[ -z $sql_dir ]] || args+=(--sql-dir "$sql_dir")
db_run "$tmp/current.yaml" pc-deploy/migrate.sh "${args[@]}" || step_failed migrate 1

# 5. Switch the pin, only after the migration succeeded.
put "$pin" current.pin || step_failed switch 1
echo "$me: current pin is now a copy of $pin; previous pin kept as $state_dir/previous.pin"

# 6. Restart: changed images are recreated.
compose "$tmp/new.yaml" up -d 2> "$tmp/err" || {
  echo "$me: docker compose up failed: $(tail -n 1 "$tmp/err")" >&2
  step_failed restart 1
}

# 7. Wait.
wait_ready "$tmp/new.yaml" || {
  echo "$me: toolaah-core not ready within $ready_timeout s: $PROBE" >&2
  step_failed wait 3
}
echo "$me: done, ready (readyz: 200)"
