#!/usr/bin/env bash
# Switches the PC-only stack (CR-206e) off so the team can go back to the
# sheets: stops it with ops/pc-deploy/stop.sh, then makes a verified, dated
# archive copy of the project's database volume (<project>_pgdata). Docker
# cannot rename a volume, so the archive is a new volume labelled
# toolaah.switch-back.source and toolaah.switch-back.at, filled in a throwaway
# container with the source mounted read-only, and checked against a manifest
# of both trees. The original volume and waqueue stay as they are. Never
# deletes or removes a container or volume, never connects to the database
# (no WhatsApp message, outbound_gate untouched), and touches nothing outside
# the project. A second run on a stopped stack is a no-op.
# See packaging/ROLLBACK.md.
# Usage: bash ops/pc-deploy/switch-back.sh [--project NAME]
#   [--compose-file FILE] [--state-dir DIR] [--archive NAME]
# --archive defaults to <pgdata volume>_switchback_<UTC yyyymmddThhmmssZ>,
# for example toolaah_pgdata_switchback_20270105T093000Z.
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
# switch-back.sh uses 0, 1, 2 and 4; 4 also covers a missing project, a
# missing or ambiguous pgdata volume and an existing archive name. A failing
# stop.sh passes its own exit code on.
set -euo pipefail
export LC_ALL=C

usage() {
  echo "usage: bash ops/pc-deploy/switch-back.sh [--project NAME] [--compose-file FILE] [--state-dir DIR] [--archive NAME]" >&2
  exit 2
}
me=switch-back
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
archive=
NAME_RE='^[A-Za-z0-9][A-Za-z0-9_.-]*$'

while (($#)); do
  case $1 in
    --project | --compose-file | --state-dir | --archive)
      (($# >= 2)) || usage
      case $1 in
        --project) project=$2 ;;
        --compose-file) compose_file=$2 ;;
        --state-dir) state_dir=$2 ;;
        --archive)
          [[ $2 =~ $NAME_RE ]] || usage
          archive=$2
          ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $project && -n $compose_file && -n $state_dir ]] || usage

stop=$REPO/ops/pc-deploy/stop.sh
[[ -f $compose_file ]] || die 2 "compose file $compose_file not found"
[[ -f $stop ]] || die 2 "$stop not found"
type -P docker > /dev/null || die 1 "docker not found on PATH"

LABEL=com.docker.compose.project=$project

# running: sets RUN to the ids of the project's containers that are still
# running.
running() {
  RUN=$(docker ps -q --filter "label=$LABEL" 2>&1) || die 1 "docker ps failed: $(head -n 1 <<< "$RUN")"
}

# 1. Preflight. Nothing is changed.
all=$(docker ps -aq --filter "label=$LABEL" 2>&1) || die 1 "docker ps failed: $(head -n 1 <<< "$all")"
[[ -n $all ]] || die 4 "no container of project $project; nothing to switch back"
vols=$(docker volume ls -q --filter "label=$LABEL" --filter label=com.docker.compose.volume=pgdata 2>&1) ||
  die 1 "docker volume ls failed: $(head -n 1 <<< "$vols")"
[[ -n $vols && $(wc -l <<< "$vols") -eq 1 ]] ||
  die 4 "project $project does not have exactly one pgdata volume; nothing changed"
pgdata=$vols

# A stopped stack whose last recorded archive still exists was switched back
# already.
record=$state_dir/switched-back
running
if [[ -z $RUN && -f $record ]]; then
  last=$(tail -n 1 -- "$record")
  if [[ $last =~ $NAME_RE ]] && docker volume inspect -- "$last" > /dev/null 2>&1; then
    echo "$me: already switched back; archive volume $last; nothing changed"
    exit 0
  fi
fi

stamp=$(date -u +%Y%m%dT%H%M%SZ)
[[ -n $archive ]] || archive=${pgdata}_switchback_$stamp
if docker volume inspect -- "$archive" > /dev/null 2>&1; then
  die 4 "archive volume $archive already exists; nothing changed"
fi

# The copy and verify containers run the image of the project's own
# toolaah-postgres container, so nothing is pulled.
pg=$(docker ps -aq --filter "label=$LABEL" --filter label=com.docker.compose.service=toolaah-postgres)
[[ -n $pg && $(wc -l <<< "$pg") -eq 1 ]] || die 4 "project $project has no single toolaah-postgres container; nothing changed"
image=$(docker inspect --format '{{.Image}}' "$pg") || die 1 "cannot inspect the toolaah-postgres container"

# 2. Stop through stop.sh.
rc=0
out=$(bash "$stop" --project "$project" --compose-file "$compose_file" --state-dir "$state_dir" 2>&1) || rc=$?
((rc == 0)) || die "$rc" "stop.sh failed: $(tail -n 1 <<< "$out")"
running
[[ -z $RUN ]] || die 1 "a container of project $project is still running after stop.sh; no archive made"

# step NAME CAUSE: the one failure line once the archive volume may exist.
step() {
  die 1 "step $1 failed; database volume $pgdata unchanged; archive volume $archive left for inspection: $(tail -n 1 <<< "$2")"
}

# box MOUNT ARGS...: a throwaway container from the postgres image, as root,
# with no network; the image's data VOLUME is a tmpfs so no anonymous volume is
# made. The source volume is always mounted read-only.
box() {
  local m=$1
  shift
  docker run --rm --pull never --network none --user 0:0 --tmpfs /var/lib/postgresql/data \
    --mount "type=volume,src=$pgdata,dst=/from,readonly" --mount "type=volume,src=$archive,dst=/to$m" \
    --entrypoint bash "$image" -c "$@"
}

# 3. Archive volume, with no com.docker.compose.* label.
out=$(docker volume create --label "toolaah.switch-back.source=$pgdata" --label "toolaah.switch-back.at=$stamp" \
  -- "$archive" 2>&1) || step create "$out"

# 4. Copy, keeping owner, mode and timestamps.
out=$(box "" 'cp -a /from/. /to/' 2>&1) || step copy "$out"

# 5. Verify: the manifests of both trees (type, mode, uid, gid, size and
# path of every entry, then the sha256 of every regular file, sorted) must be
# byte-identical. Directory sizes are left out: they depend on the filesystem,
# not on the data. Prints "<files> <bytes>".
VERIFY='set -euo pipefail
export LC_ALL=C
m() {
  cd "$1"
  {
    find . -type d -printf "d %m %U %G - %P\n"
    find . ! -type d -printf "%y %m %U %G %s %P\n"
    find . -type f -print0 | xargs -0 -r sha256sum
  } | sort
}
a=$(m /from)
b=$(m /to)
[[ $a == "$b" ]] || { echo "manifests of the two volumes differ"; exit 1; }
n=0 s=0
while read -r z; do n=$((n + 1)) s=$((s + z)); done < <(find /from -type f -printf "%s\n")
echo "$n $s"'
out=$(box ",readonly" "$VERIFY" 2>&1) || step verify "$out"
counts=$(tail -n 1 <<< "$out")
[[ $counts =~ ^([0-9]+)\ ([0-9]+)$ ]] || step verify "$out"
files=${BASH_REMATCH[1]} bytes=${BASH_REMATCH[2]}

# 6. Record: append the archive name to <state-dir>/switched-back through a
# temp file in the same folder and mv.
t=$(mktemp "$state_dir/.switched-back.XXXXXX") || die 1 "step record failed: cannot write in $state_dir; archive volume $archive is complete"
{ [[ ! -f $record ]] || cat -- "$record"; } > "$t" && echo "$archive" >> "$t" && mv -f -- "$t" "$record" ||
  die 1 "step record failed: cannot write $record; archive volume $archive is complete"

echo "$me: done; toolaah stopped; database volume $pgdata archived as $archive ($files files, $bytes bytes); $pgdata kept; nothing deleted"
