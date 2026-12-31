#!/usr/bin/env bash
# Starts the PC-only stack (CR-206d) from the recorded image pin and waits for
# GET /readyz 200 from toolaah-core. The first start records a byte copy of
# --pin (ops/pc-deploy/pin/images.lock) as <state-dir>/current.pin; later
# starts use that copy and refuse a different pin (use upgrade.sh). On a stack
# that is already up nothing is recreated; only the one-shot
# toolaah-secrets-init runs again and refreshes the secret copies (CR-214).
# Never removes a volume.
# See docs/pc-deploy/RUNBOOK.md.
# Usage: bash ops/pc-deploy/start.sh [--pin FILE] [--project NAME]
#   [--compose-file FILE] [--state-dir DIR] [--ready-timeout SECONDS]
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
# start.sh uses 0-4.
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-deploy/start.sh [--pin FILE] [--project NAME] [--compose-file FILE] [--state-dir DIR] [--ready-timeout SECONDS]" >&2
  exit 2
}
die() {
  local rc=$1
  shift
  echo "start: $*" >&2
  exit "$rc"
}

REPO=$(cd "$(dirname "$0")/../.." && pwd)
project=toolaah
compose_file=$REPO/deploy/compose.pc-only.yaml
state_dir=/var/lib/toolaah/pc-deploy
ready_timeout=300
pin=

while (($#)); do
  case $1 in
    --pin | --project | --compose-file | --state-dir | --ready-timeout)
      (($# >= 2)) || usage
      case $1 in
        --pin) pin=$2 ;;
        --project) project=$2 ;;
        --compose-file) compose_file=$2 ;;
        --state-dir) state_dir=$2 ;;
        --ready-timeout) ready_timeout=$2 ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $project && -n $compose_file && -n $state_dir ]] || usage
[[ $ready_timeout =~ ^[1-9][0-9]{0,5}$ ]] || usage

[[ -f $compose_file ]] || die 2 "compose file $compose_file not found"
[[ -z $pin || -f $pin ]] || die 2 "pin $pin not found"
[[ -f $REPO/deploy/images/pin-check.sh ]] || die 2 "$REPO/deploy/images/pin-check.sh not found"
command -v docker > /dev/null || die 1 "docker not found on PATH"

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

current=$state_dir/current.pin
if [[ -f $current ]]; then
  if [[ -n $pin ]] && ! cmp -s -- "$pin" "$current"; then
    die 4 "pin $pin differs from the recorded $current; use upgrade.sh to change the pin"
  fi
  validate "$current" "$tmp/current.yaml"
else
  [[ -n $pin ]] || die 4 "no recorded pin in $state_dir; the first start needs --pin FILE"
  validate "$pin" "$tmp/current.yaml"
  if [[ ! -d $state_dir ]]; then
    mkdir -p -m 700 -- "$state_dir" || die 1 "cannot create state dir $state_dir"
  fi
  put "$pin" current.pin || die 1 "cannot write $current"
  echo "start: recorded pin $pin as $current"
fi

compose "$tmp/current.yaml" up -d 2> "$tmp/err" || die 1 "docker compose up failed: $(tail -n 1 "$tmp/err")"
wait_ready "$tmp/current.yaml" || die 3 "toolaah-core not ready within $ready_timeout s: $PROBE"
echo "start: ready (readyz: 200)"
