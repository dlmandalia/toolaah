#!/usr/bin/env bash
# Stops the PC-only stack (CR-206d) with docker compose stop, using the
# recorded image pin <state-dir>/current.pin. Containers, networks and volumes
# stay, and so does the data in them; a stopped stack stops again with exit 0.
# Never removes a volume. See docs/pc-deploy/RUNBOOK.md.
# Usage: bash ops/pc-deploy/stop.sh [--project NAME] [--compose-file FILE]
#   [--state-dir DIR]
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
# stop.sh uses 0, 1, 2 and 4 (it never waits for /readyz).
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-deploy/stop.sh [--project NAME] [--compose-file FILE] [--state-dir DIR]" >&2
  exit 2
}
die() {
  local rc=$1
  shift
  echo "stop: $*" >&2
  exit "$rc"
}

REPO=$(cd "$(dirname "$0")/../.." && pwd)
project=toolaah
compose_file=$REPO/deploy/compose.pc-only.yaml
state_dir=/var/lib/toolaah/pc-deploy

while (($#)); do
  case $1 in
    --project | --compose-file | --state-dir)
      (($# >= 2)) || usage
      case $1 in
        --project) project=$2 ;;
        --compose-file) compose_file=$2 ;;
        --state-dir) state_dir=$2 ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $project && -n $compose_file && -n $state_dir ]] || usage

[[ -f $compose_file ]] || die 2 "compose file $compose_file not found"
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

current=$state_dir/current.pin
[[ -f $current ]] || die 4 "no recorded pin in $state_dir; nothing to stop"
validate "$current" "$tmp/current.yaml"

compose "$tmp/current.yaml" stop 2> "$tmp/err" || die 1 "docker compose stop failed: $(tail -n 1 "$tmp/err")"
echo "stop: stopped; volumes kept"
