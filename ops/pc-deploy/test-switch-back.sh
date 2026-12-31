#!/usr/bin/env bash
# Self-test for ops/pc-deploy/switch-back.sh (CR-206e). Runs the stack in
# ops/pc-deploy/test-lifecycle/compose.yaml as Compose project
# toolaah-swback-test (own network and volume, no host port), brought up with
# the real start.sh --pin from digest-pinned stand-ins: postgres:16 as
# toolaah-postgres, busybox httpd as toolaah-core and busybox true as the
# one-shot toolaah-secrets-init. A busybox sleep named
# toolaah-swback-test-sheet stands in for the sheet process, outside the
# project. Secrets are synthetic and live in a mktemp dir with the state
# folder. Touches no other project; removes only what it made, by exact name.
# Usage: bash ops/pc-deploy/test-switch-back.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
PROJECT=toolaah-swback-test
LABEL=com.docker.compose.project=$PROJECT
PGDATA=${PROJECT}_pgdata
SHEET=$PROJECT-sheet
READER=$PROJECT-reader
TAKEN=$PROJECT-taken
FAILCOPY=$PROJECT-failcopy
W=$(mktemp -d)
FAILS=0

teardown() {
  local v
  docker rm -f "$SHEET" "$READER" > /dev/null 2>&1 || true
  docker compose -p "$PROJECT" -f "$W/compose.yaml" -f "$W/teardown.yaml" down -v --remove-orphans > /dev/null 2>&1 || true
  touch "$W/archives"
  for v in "$TAKEN" "$FAILCOPY" $(cat "$W/archives"); do
    docker volume inspect -- "$v" > /dev/null 2>&1 || continue
    docker volume rm -- "$v" > /dev/null
  done
}
trap 'teardown; rm -rf -- "$W"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

for t in docker sha256sum; do
  command -v "$t" > /dev/null || { echo "test: $t not found" >&2; exit 2; }
done
REAL_DOCKER=$(command -v docker)

# Everything outside this test, for others_untouched.
others() {
  {
    docker ps -aq | xargs -r docker inspect --format 'c {{.Id}} {{.Name}} {{.State.StartedAt}} {{.State.Status}}'
    docker volume ls -q | sed 's/^/v /'
    docker network ls -q | xargs -r docker network inspect --format 'n {{.Id}} {{.Name}}'
  } | grep -v -E "^(c [0-9a-f]+ /|v |n [0-9a-f]+ )$PROJECT" | LC_ALL=C sort
}
OTHERS_BEFORE=$(others)

# Digest-pinned stand-in images, pulled when missing.
digest() {
  docker image inspect "$1" > /dev/null 2>&1 || docker pull -q "$1" > /dev/null
  docker image inspect --format '{{index .RepoDigests 0}}' "$1"
}
PG_IMG=$(digest postgres:16)
CORE=$(digest busybox:1)

rand() { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 24; }

mkdir -p "$W/secrets" "$W/out" "$W/bin"
chmod 700 "$W/secrets"
(umask 077 && rand > "$W/secrets/pg_superuser_password")
touch "$W/archives"

# The compose file is copied so ./secrets resolves to this run's secrets.
cp "$HERE/test-lifecycle/compose.yaml" "$W/compose.yaml"
# CR-214: busybox (true) also stands in for the one-shot toolaah-secrets-init.
printf 'services:\n  toolaah-postgres:\n    image: "%s"\n  toolaah-core:\n    image: "%s"\n  toolaah-secrets-init:\n    image: "%s"\n' \
  "$PG_IMG" "$CORE" "$CORE" > "$W/teardown.yaml"
printf '# test pin\ntoolaah-postgres %s\ntoolaah-secrets-init %s\ntoolaah-core %s\n' "$PG_IMG" "$CORE" "$CORE" > "$W/pin"

# A docker wrapper, first on PATH for copy_failure_leaves_original only, that
# fails the copy step and passes everything else to the real docker.
cat > "$W/bin/docker" << EOF
#!/usr/bin/env bash
for a in "\$@"; do
  [[ \$a != *"cp -a"* ]] || { echo "test wrapper: copy refused" >&2; exit 1; }
done
exec "$REAL_DOCKER" "\$@"
EOF
chmod 755 "$W/bin/docker"

ST=$W/state
COMMON=(--project "$PROJECT" --compose-file "$W/compose.yaml" --state-dir "$ST")

# run TAG SCRIPT ARGS...: runs ops/pc-deploy/SCRIPT; sets RC, OUT and ERR.
run() {
  local tag=$1 script=$REPO/ops/pc-deploy/$2
  shift 2
  OUT=$W/out/$tag.out ERR=$W/out/$tag.err
  set +e
  bash "$script" "$@" > "$OUT" 2> "$ERR"
  RC=$?
  set -e
}

# cid SERVICE: container id of a service of the test project.
cid() { docker ps -aq --filter "label=$LABEL" --filter "label=com.docker.compose.service=$1"; }
# q SQL: one value from the test DB over the container's local socket.
q() { docker exec -i -u postgres "$(cid toolaah-postgres)" psql -X -q -d postgres -tA -v ON_ERROR_STOP=1 -c "$1"; }
# ids: id, StartedAt and state of every project container and the sheet.
ids() {
  { docker ps -aq --filter "label=$LABEL" && docker ps -aq --filter "name=^$SHEET$"; } | sort |
    xargs -r docker inspect --format '{{.Id}} {{.Name}} {{.State.StartedAt}} {{.State.Status}}'
}
vols() { docker volume ls -q | LC_ALL=C sort; }
# snap DIR: names, modes and contents of a state folder, for "unchanged".
snap() {
  if [[ -d $1 ]]; then
    (cd "$1" && find . -printf '%p %m %s\n' | LC_ALL=C sort && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum)
  else
    echo absent
  fi
}
# manifest VOLUME: the test's own manifest of a volume (type, mode, owner,
# size, mtime, path and file sha256), read-only.
manifest() {
  docker run --rm --network none --tmpfs /var/lib/postgresql/data --entrypoint bash --mount "type=volume,src=$1,dst=/v,readonly" "$PG_IMG" -c \
    'cd /v && { find . -printf "%y %m %U %G %s %T@ %P\n"; find . -type f -print0 | xargs -0 -r sha256sum; } | LC_ALL=C sort'
}
running() { docker ps -q --filter "label=$LABEL"; }
sheet_state() { docker inspect --format '{{.Id}} {{.State.StartedAt}} {{.State.Status}}' "$SHEET"; }

fail() { echo "  $*" >&2; exit 1; }
want_rc() { [[ $RC -eq $1 ]] || fail "exit $RC, want $1: $(head -n 3 "$ERR")"; }
# unchanged BEFORE: containers, volume list and state folder as in BEFORE.
state() { printf '%s\n--\n%s\n--\n%s\n' "$(ids)" "$(vols)" "$(snap "$ST")"; }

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

# Setup: the stack on the real start.sh, the sheet stand-in, and a marker.
setup() {
  run start start.sh "${COMMON[@]}" --pin "$W/pin"
  [[ $RC -eq 0 ]] || { echo "test: start.sh exit $RC: $(head -n 3 "$ERR")" >&2; exit 2; }
  docker run -d --name "$SHEET" --network none "$CORE" sleep 86400 > /dev/null
}
setup

t_bad_input_refused() {
  local before a
  docker volume create "$TAKEN" > /dev/null
  before=$(state)
  run bogus switch-back.sh --bogus
  want_rc 2
  grep -q '^usage: ' "$ERR" || fail "--bogus: no usage line"
  for a in -bad 'a/b' '' 'x y'; do
    run bad-archive switch-back.sh "${COMMON[@]}" --archive "$a"
    want_rc 2
    grep -q '^usage: ' "$ERR" || fail "--archive '$a': no usage line"
  done
  run bad-project switch-back.sh --project "$PROJECT-nope" --compose-file "$W/compose.yaml" --state-dir "$ST"
  want_rc 4
  grep -q "^switch-back: no container of project $PROJECT-nope" "$ERR" || fail "unknown project: $(cat "$ERR")"
  run taken switch-back.sh "${COMMON[@]}" --archive "$TAKEN"
  want_rc 4
  grep -qF "$TAKEN already exists" "$ERR" || fail "existing archive: $(cat "$ERR")"
  [[ $(state) == "$before" ]] || fail "containers, volumes or state folder changed"
  [[ -n $(running) ]] || fail "the stack was stopped"
}

t_copy_failure_leaves_original() {
  local before
  run pre-stop stop.sh "${COMMON[@]}"
  want_rc 0
  before=$(manifest "$PGDATA")
  PATH=$W/bin:$PATH run copy-fail switch-back.sh "${COMMON[@]}" --archive "$FAILCOPY"
  want_rc 1
  grep -qx "switch-back: step copy failed; database volume $PGDATA unchanged; archive volume $FAILCOPY left for inspection: .*" "$ERR" ||
    fail "message: $(cat "$ERR")"
  [[ $(manifest "$PGDATA") == "$before" ]] || fail "the original volume changed"
  [[ ! -e $ST/switched-back ]] || fail "switched-back written"
  docker volume inspect "$FAILCOPY" > /dev/null || fail "incomplete archive removed"
}

t_switch_back_keeps_volume() {
  local mark sheet vols_before archive new v got i
  run restart start.sh "${COMMON[@]}"
  want_rc 0
  mark=$(rand)
  q "CREATE TABLE swback_marker (m text); INSERT INTO swback_marker VALUES ('$mark')" > /dev/null
  sheet=$(sheet_state) vols_before=$(vols)
  run switch-back switch-back.sh "${COMMON[@]}"
  want_rc 0
  [[ $(wc -l < "$OUT") -eq 1 ]] || fail "not one stdout line: $(cat "$OUT")"
  grep -qxE "switch-back: done; toolaah stopped; database volume $PGDATA archived as ${PGDATA}_switchback_[0-9]{8}T[0-9]{6}Z \([1-9][0-9]* files, [1-9][0-9]* bytes\); $PGDATA kept; nothing deleted" "$OUT" ||
    fail "done line: $(cat "$OUT")"
  archive=$(sed -E 's/.* archived as ([^ ]+) .*/\1/' "$OUT")
  echo "$archive" >> "$W/archives"
  [[ -z $(running) ]] || fail "a project container is running"
  new=$(comm -13 <(echo "$vols_before") <(vols))
  [[ $new == "$archive" ]] || fail "new volumes: $new"
  for v in $vols_before; do
    docker volume inspect -- "$v" > /dev/null 2>&1 || fail "volume $v gone"
  done
  [[ $(docker volume inspect --format '{{index .Labels "toolaah.switch-back.source"}}' "$archive") == "$PGDATA" ]] ||
    fail "source label"
  [[ $(docker volume inspect --format '{{index .Labels "toolaah.switch-back.at"}}' "$archive") == "${archive##*_}" ]] ||
    fail "at label"
  [[ $(docker volume inspect --format '{{range $k, $v := .Labels}}{{$k}} {{end}}' "$archive") != *com.docker.compose.* ]] ||
    fail "archive has a com.docker.compose label"
  grep -qx "$archive" "$ST/switched-back" || fail "switched-back: $(cat "$ST/switched-back")"
  docker volume inspect "$PGDATA" > /dev/null || fail "original pgdata gone"
  [[ $(sheet_state) == "$sheet" ]] || fail "sheet container changed"
  # The marker, read from the archive by a throwaway postgres:16.
  docker run -d --name "$READER" --network none --mount "type=volume,src=$archive,dst=/var/lib/postgresql/data" \
    "$PG_IMG" > /dev/null
  for ((i = 0; i < 60; i++)); do
    docker exec "$READER" pg_isready -q -U postgres > /dev/null 2>&1 && break
    sleep 1
  done
  got=$(docker exec -u postgres "$READER" psql -X -q -d postgres -tA -c 'SELECT m FROM swback_marker')
  docker rm -f "$READER" > /dev/null
  [[ $got == "$mark" ]] || fail "marker not in the archive"
}

t_second_run_noop() {
  local before last
  before=$(state) last=$(tail -n 1 "$ST/switched-back")
  run again switch-back.sh "${COMMON[@]}"
  want_rc 0
  grep -qx "switch-back: already switched back; archive volume $last; nothing changed" "$OUT" ||
    fail "message: $(cat "$OUT")"
  [[ $(state) == "$before" ]] || fail "containers, volumes or state folder changed"
}

t_no_volume_removal() {
  if grep -v '^[[:space:]]*#' "$REPO/ops/pc-deploy/switch-back.sh" |
    grep -nE '\bdown\b|compose +rm|docker +rm|(^|[ ;|&(])rm |volume +(rm|p[r]une)|system +p[r]une|--volumes|(^| )-v( |$)'; then
    fail "removal command found"
  fi
}

t_others_untouched() {
  [[ $(others) == "$OTHERS_BEFORE" ]] || fail "outside the test: $(diff <(echo "$OTHERS_BEFORE") <(others) | head -n 5)"
}

t_teardown_clean() {
  teardown
  [[ -z $(docker ps -aq --filter "label=$LABEL") && -z $(docker ps -aq --filter "name=^$PROJECT") ]] ||
    fail "container left"
  [[ -z $(docker network ls -q --filter "label=$LABEL") && -z $(docker network ls -q --filter "name=^$PROJECT") ]] ||
    fail "network left"
  [[ -z $(docker volume ls -q --filter "label=$LABEL") && -z $(docker volume ls -q --filter "name=^$PROJECT") ]] ||
    fail "volume left"
}

check bad_input_refused
check copy_failure_leaves_original
check switch_back_keeps_volume
check second_run_noop
check no_volume_removal
check others_untouched
check teardown_clean

if ((FAILS)); then
  echo "test: $FAILS case(s) failed"
  exit 1
fi
echo "test: all cases passed"
