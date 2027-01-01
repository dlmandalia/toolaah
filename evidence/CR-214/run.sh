#!/usr/bin/env bash
# CR-214 evidence run: a fresh, isolated PC-only stack from a throwaway clone of the branch.
# Usage: bash evidence/CR-214/run.sh <commit-ish>   (from the repo root; writes evidence/CR-214/)
# Unique Compose project toolaah-cr214-<random>, fresh volumes, its own state and backup folders,
# init-site.sh with its default --dir inside the clone, synthetic sheets_sa.json and
# smtp_password. No WhatsApp: outbound_enabled = false and no gowa service. The clone is not
# changed. Every step logs to evidence/CR-214/steps/NN-<step>.log; no secret value is printed.
set -uo pipefail

REPO=$(cd "$(dirname "$0")/../.." && pwd)
EV=$REPO/evidence/CR-214
REF=${1:?usage: run.sh <commit-ish>}
TAG=$(head -c 4 /dev/urandom | od -An -tx1 | tr -d ' \n')
P=toolaah-cr214-$TAG
W=$(mktemp -d)
C=$W/toolaah
ST=$W/state
BK=$W/backups
PORT=18080
mkdir -p "$EV/steps" "$EV/containers" "$ST" "$BK"
chmod 700 "$ST" "$BK"
: > "$EV/run.log"
FAILED=()

log() { printf '%s %s\n' "$(date -u +%H:%M:%SZ)" "$*" | tee -a "$EV/run.log"; }
# step NN NAME: start a step log; S is its path.
step() { S=$EV/steps/$1-$2.log; : > "$S"; log "step $1 $2"; }
# x CMD...: run, log the command and its output to the step log, return its code.
x() {
  local rc=0
  printf '$ %s\n' "$*" >> "$S"
  "$@" >> "$S" 2>&1 || rc=$?
  printf '[exit %s]\n' "$rc" >> "$S"
  return "$rc"
}
want() { # LABEL CONDITION...: record PASS/FAIL for one check
  local label=$1
  shift
  if "$@"; then
    printf 'CHECK PASS %s\n' "$label" | tee -a "$S" "$EV/run.log"
  else
    printf 'CHECK FAIL %s\n' "$label" | tee -a "$S" "$EV/run.log"
    FAILED+=("$label")
  fi
}
dc() { docker compose -p "$P" -f "$C/deploy/compose.pc-only.yaml" "$@"; }
cid() { docker ps -aq --filter "label=com.docker.compose.project=$P" --filter "label=com.docker.compose.service=$1"; }
health() { docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}' "$(cid "$1")"; }
# wait_health SERVICE WANT SECONDS
wait_health() {
  local end=$((SECONDS + $3)) h
  while :; do
    h=$(health "$1" 2> /dev/null)
    [[ $h == "$2" ]] && return 0
    ((SECONDS < end)) || { echo "$1 health $h after $3 s, want $2" >> "$S"; return 1; }
    sleep 2
  done
}
psql_su() { docker exec -i -u postgres "$(cid toolaah-postgres)" psql -X -q -tA -v ON_ERROR_STOP=1 "$@"; }
readyz() { curl -s -o /dev/null -w '%{http_code}' --max-time 3 "http://127.0.0.1:$PORT/readyz"; }
counts() { # DB: "<table> <rows>" for every user table, sorted
  psql_su -d "$1" -c "SELECT format('%s %s', c.relname, (xpath('/row/n/text()', query_to_xml(format('SELECT count(*) AS n FROM %I.%I', n.nspname, c.relname), false, true, '')))[1]::text) FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind = 'r' AND n.nspname NOT IN ('pg_catalog', 'information_schema') ORDER BY 1"
}
STACK=(--project "$P" --compose-file "$C/deploy/compose.pc-only.yaml" --state-dir "$ST")
DBRUN=(bash "$C/ops/pc-deploy/db-run.sh" --project "$P")

# teardown: container logs, the secret grep over everything written, then the project is removed
# (down -v: a throwaway stack) and the clone with its secrets deleted.
teardown() {
  local s n hits
  trap - EXIT
  step 98 secret-grep
  for s in toolaah-postgres toolaah-core toolaah-wa-bridge toolaah-secrets-init; do
    [[ -n $(cid "$s") ]] && docker logs "$(cid "$s")" > "$EV/containers/$s.log" 2>&1
  done
  n=0
  if [[ -d ${SD:-} ]]; then
    for f in "$SD"/*; do cat "$f"; echo; n=$((n + 1)); done > "$W/secret-values"
  fi
  hits=$( (grep -rF -c -f "$W/secret-values" "$EV" 2> /dev/null || true) | awk -F: '{s += $NF} END {print s + 0}')
  echo "secrets checked: $n; hits in evidence/CR-214/: $hits" >> "$S"
  want "no secret value in evidence/CR-214 ($n secrets checked)" test "$n" -gt 0 -a "$hits" == 0
  rm -f -- "$W/secret-values"
  step 99 teardown
  x dc down -v --remove-orphans
  want "teardown: 0 containers" test -z "$(docker ps -aq --filter "label=com.docker.compose.project=$P")"
  want "teardown: 0 volumes" test -z "$(docker volume ls -q --filter "label=com.docker.compose.project=$P")"
  chmod -R u+rwx "$W" 2> /dev/null
  rm -rf -- "$W"
  log "done: ${#FAILED[@]} failed check(s)${FAILED[*]:+: ${FAILED[*]}}"
  ((${#FAILED[@]} == 0))
  exit
}
trap teardown EXIT

# --------------------------------------------------------------------------------------------
step 01 preflight
x git -C "$REPO" rev-parse "$REF"
x git clone -q --no-hardlinks "$REPO" "$C"
x git -C "$C" checkout -q --detach "$REF"
x git -C "$C" log --oneline -1
x docker version --format '{{.Server.Version}}'
x docker compose version
x docker info --format '{{.DriverStatus}}'
want "no buildx plugin" bash -c '! docker buildx version > /dev/null 2>&1'
want "port $PORT free on 127.0.0.1" bash -c "! ss -ltnH 'sport = :$PORT' | grep -q ."
want "subnet 172.31.101.0/24 unused" bash -c "! docker network ls -q | xargs -r docker network inspect --format '{{range .IPAM.Config}}{{.Subnet}} {{end}}' | grep -qw 172.31.101.0/24"
echo "project $P, clone $C at $(git -C "$C" rev-parse HEAD)" >> "$S"
for img in $(awk '!/^#/ {print $2}' "$C/ops/pc-deploy/pin/images.lock" | sort -u); do
  want "image $img present" docker image inspect "$img" > /dev/null
done

step 02 init-site
x bash "$C/ops/pc-deploy/init-site.sh"
SD=$C/deploy/site/pc-single/secrets
rnd() { head -c 24 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c 28; }
(
  umask 077
  printf '{"type":"service_account","project_id":"synthetic-cr214","private_key":"%s"}' "$(rnd)" > "$SD/sheets_sa.json"
  printf '%s' "$(rnd)" > "$SD/smtp_password"
)
x bash "$C/ops/pc-deploy/init-site.sh" --help
x stat -c '%a %U %n' "$SD" "$SD"/*
want "secrets dir 700, files 600, owned by $(id -un)" bash -c "[[ \$(stat -c '%a %U' '$SD') == '700 $(id -un)' ]] && ! stat -c '%a %U' '$SD'/* | grep -vqx '600 $(id -un)'"
x git -C "$C" status --porcelain
want "clone unchanged (secrets/ is git-ignored)" test -z "$(git -C "$C" status --porcelain)"

# --------------------------------------------------------------------------------------------
# First install (RUNBOOK.md): Postgres alone first, so core never starts on an empty database.
step 03 boot-postgres
x dc up -d toolaah-postgres
want "postgres healthy" wait_health toolaah-postgres healthy 180
want "core not started yet" test -z "$(cid toolaah-core)"
x dc ps -a
step 04 migrate-seed
x "${DBRUN[@]}" pc-deploy/migrate.sh
want "db-run migrate.sh exit 0" test "$(tail -n 1 "$S")" == '[exit 0]'
cp "$C/ops/pc-deploy/seed.example.json" "$W/seed.json"
x "${DBRUN[@]}" pc-deploy/seed-settings.sh --seed-file "$W/seed.json"
want "db-run seed-settings.sh exit 0" test "$(tail -n 1 "$S")" == '[exit 0]'
step 05 ready
x bash "$C/ops/pc-deploy/start.sh" "${STACK[@]}" --pin "$C/ops/pc-deploy/pin/images.lock" --ready-timeout 600
want "start.sh exit 0 (readyz 200)" test "$(tail -n 1 "$S")" == '[exit 0]'
want "core healthy" wait_health toolaah-core healthy 120
want "bridge healthy" wait_health toolaah-wa-bridge healthy 120
x dc ps -a --format 'table {{.Service}}\t{{.Status}}'
want "secrets-init exited (0)" bash -c "[[ \$(docker inspect --format '{{.State.Status}} {{.State.ExitCode}}' $(cid toolaah-secrets-init)) == 'exited 0' ]]"
x bash "$C/ops/pc-deploy/status.sh" "${STACK[@]}"
want "status.sh exit 0" test "$(tail -n 1 "$S")" == '[exit 0]'
code=$(readyz)
echo "GET http://127.0.0.1:$PORT/readyz -> $code" >> "$S"
want "GET /readyz 200 on 127.0.0.1:$PORT" test "$code" == 200
x docker inspect --format '{{json .HostConfig.PortBindings}}' "$(cid toolaah-core)"
want "core port bound to 127.0.0.1 only" bash -c "docker inspect --format '{{json .HostConfig.PortBindings}}' $(cid toolaah-core) | grep -q '\"HostIp\":\"127.0.0.1\"' && ! docker inspect --format '{{json .HostConfig.PortBindings}}' $(cid toolaah-core) | grep -q '\"HostIp\":\"\"'"
x docker inspect --format '{{json .HostConfig.PortBindings}}' "$(cid toolaah-postgres)"
want "postgres publishes no port" test "$(docker inspect --format '{{len .HostConfig.PortBindings}}' "$(cid toolaah-postgres)")" == 0
docker logs "$(cid toolaah-core)" > "$W/core.log" 2>&1
# Exit 4 (ADR-051) prints "prod needs a real impl for every port: ..." and exits; restart
# unless-stopped would then show restarts.
x grep -c 'prod needs a real impl for every port' "$W/core.log"
want "core log has no exit 4 (no unset-port line)" bash -c "! grep -q 'prod needs a real impl for every port' '$W/core.log'"
x docker inspect --format 'RestartCount={{.RestartCount}} ExitCode={{.State.ExitCode}} Status={{.State.Status}}' "$(cid toolaah-core)"
want "core never restarted or exited" test "$(docker inspect --format '{{.RestartCount}} {{.State.ExitCode}}' "$(cid toolaah-core)")" == '0 0'

step 06 postgres
x docker exec "$(cid toolaah-postgres)" ps -o user=,pid=,args= -C postgres
want "every postgres process runs as postgres" bash -c "[[ -n \$(docker exec $(cid toolaah-postgres) ps -o user= -C postgres) ]] && ! docker exec $(cid toolaah-postgres) ps -o user= -C postgres | grep -vqx postgres"
x docker top "$(cid toolaah-postgres)" -o user,pid,comm
x psql_su -d postgres -c 'SHOW listen_addresses' -c 'SHOW hba_file' -c 'SHOW config_file'
want "listen_addresses from the mounted postgresql.conf" test "$(psql_su -d postgres -c 'SHOW listen_addresses')" == '127.0.0.1,172.31.101.10'
want "hba_file is the mounted pg_hba.conf" test "$(psql_su -d postgres -c 'SHOW hba_file')" == /etc/toolaah/pg/pg_hba.conf
x psql_su -d postgres -c "SELECT type, database, user_name, address, netmask, auth_method FROM pg_hba_file_rules ORDER BY line_number"
x psql_su -d postgres -c "SELECT usename, datname, client_addr, application_name FROM pg_stat_activity WHERE datname = 'toolaah' AND backend_type = 'client backend' ORDER BY 1, 3"
CORE_IP=$(docker inspect --format '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' "$(cid toolaah-core)")
USERS=$(psql_su -d postgres -c "SELECT string_agg(DISTINCT usename, ',' ORDER BY usename) FROM pg_stat_activity WHERE client_addr = '$CORE_IP'")
echo "core $CORE_IP session users: $USERS" >> "$S"
want "core's sessions log in as toolaah_app (monitor pool: toolaah_mon), never postgres" bash -c "[[ '$USERS' == toolaah_app || '$USERS' == toolaah_app,toolaah_mon ]]"
x docker run --rm --network "${P}_default" --entrypoint bash "$(docker inspect --format '{{.Image}}' "$(cid toolaah-postgres)")" \
  -c 'PGCONNECT_TIMEOUT=3 psql -X -h toolaah-postgres -U postgres -d postgres -w -c "select 1"'
want "postgres over TCP without a password is refused" test "$(tail -n 1 "$S")" != '[exit 0]'
want "max_wal_senders is 0 (ADR-052 addendum)" test "$(psql_su -d postgres -c 'SHOW max_wal_senders')" == 0
x docker run --rm --network "${P}_default" --entrypoint bash -v "$SD/pg_superuser_password:/s/pw:ro" \
  "$(docker inspect --format '{{.Image}}' "$(cid toolaah-postgres)")" \
  -c 'PGPASSWORD=$(cat /s/pw) PGCONNECT_TIMEOUT=3 psql -X "host=toolaah-postgres user=postgres dbname=toolaah replication=database" -c IDENTIFY_SYSTEM'
want "logical replication as postgres over the project network is refused" test "$(tail -n 1 "$S")" != '[exit 0]'

step 07 secrets
x docker run --rm --network none --entrypoint stat -v "${P}_core-secrets:/v:ro" \
  "$(docker inspect --format '{{.Image}}' "$(cid toolaah-postgres)")" -c '%a %u:%g %n' /v /v/core_bridge_token /v/pg_app_password /v/pg_mon_password /v/sheets_sa.json /v/smtp_password
x docker run --rm --network none --entrypoint ls -v "${P}_core-secrets:/v:ro" "$(docker inspect --format '{{.Image}}' "$(cid toolaah-postgres)")" -A /v
want "core /run/secrets holds only its five files, 400 65532:65532" bash -c "
  img=\$(docker inspect --format '{{.Image}}' $(cid toolaah-postgres))
  [[ \$(docker run --rm --network none --entrypoint ls -v ${P}_core-secrets:/v:ro \$img -A /v | tr '\n' ' ') == 'core_bridge_token pg_app_password pg_mon_password sheets_sa.json smtp_password ' ]] &&
  ! docker run --rm --network none --entrypoint bash -v ${P}_core-secrets:/v:ro \$img -c 'stat -c \"%a %u:%g\" /v/*' | grep -vqx '400 65532:65532'"
x docker inspect --format '{{range .Mounts}}{{.Type}} {{.Name}} {{.Destination}} rw={{.RW}}{{println}}{{end}}' "$(cid toolaah-core)"
want "core mounts core-secrets read-only at /run/secrets" bash -c "docker inspect --format '{{range .Mounts}}{{.Name}} {{.Destination}} {{.RW}}{{println}}{{end}}' $(cid toolaah-core) | grep -qx '${P}_core-secrets /run/secrets false'"
x docker exec "$(cid toolaah-wa-bridge)" id
x docker exec "$(cid toolaah-wa-bridge)" stat -c '%a %U:%G %n' /run/secrets /run/secrets/core_bridge_token
x docker exec "$(cid toolaah-wa-bridge)" ls -A /run/secrets
want "bridge /run/secrets holds only core_bridge_token, 400 node" bash -c "[[ \$(docker exec $(cid toolaah-wa-bridge) ls -A /run/secrets) == core_bridge_token && \$(docker exec $(cid toolaah-wa-bridge) stat -c '%a %U' /run/secrets/core_bridge_token) == '400 node' ]]"
x docker exec "$(cid toolaah-wa-bridge)" stat -c '%a %U:%G %n' /var/lib/toolaah/waqueue
want "bridge waqueue owned by node" test "$(docker exec "$(cid toolaah-wa-bridge)" stat -c %U /var/lib/toolaah/waqueue)" == node
x docker exec "$(cid toolaah-postgres)" ls -A /run/secrets
want "postgres /run/secrets holds only pg_superuser_password" test "$(docker exec "$(cid toolaah-postgres)" ls -A /run/secrets)" == pg_superuser_password
x docker inspect --format '{{.HostConfig.NetworkMode}} {{.Config.User}}' "$(cid toolaah-secrets-init)"
x docker logs "$(cid toolaah-secrets-init)"

# --------------------------------------------------------------------------------------------
step 08 backup-restore
x "${DBRUN[@]}" pc-backup/backup.sh --out-dir "$BK"
want "db-run backup.sh exit 0" test "$(tail -n 1 "$S")" == '[exit 0]'
B=$(sed -n 's/^backup: //p' "$S" | tail -n 1)
x "${DBRUN[@]}" pc-backup/restore.sh --backup "$B" --target-db toolaah_cr214_restore
want "db-run restore.sh exit 0" test "$(tail -n 1 "$S")" == '[exit 0]'
counts toolaah > "$W/c1"
counts toolaah_cr214_restore > "$W/c2"
echo "tables: $(wc -l < "$W/c1"), rows in toolaah: $(awk '{s += $2} END {print s}' "$W/c1")" >> "$S"
x diff "$W/c1" "$W/c2"
want "row counts equal in every table ($(wc -l < "$W/c1") tables)" cmp -s "$W/c1" "$W/c2"

step 09 upgrade
x bash "$C/ops/pc-deploy/upgrade.sh" "${STACK[@]}" --pin "$C/ops/pc-deploy/pin/images.lock" --backup-dir "$BK"
want "upgrade.sh exit 0 (backup, migrate, switch, ready)" test "$(tail -n 1 "$S")" == '[exit 0]'
want "upgrade.sh got past backup" grep -q '^upgrade: pre-upgrade backup ' "$S"
want "upgrade.sh got past migrate" grep -q '^migrate: done' "$S"
step 10 rollback
x bash "$C/ops/pc-deploy/rollback.sh" "${STACK[@]}" --confirm
want "rollback.sh --confirm exit 0" test "$(tail -n 1 "$S")" == '[exit 0]'
want "rollback.sh got past restore" grep -q '^rollback: toolaah restored from ' "$S"
want "readyz 200 after rollback" test "$(readyz)" == 200
x psql_su -d postgres -c "SELECT datname FROM pg_database ORDER BY 1"

# --------------------------------------------------------------------------------------------
step 11 restart
psql_su -d toolaah -c "CREATE TABLE cr214_marker (m text); INSERT INTO cr214_marker VALUES ('kept-$TAG')" >> "$S" 2>&1
counts toolaah > "$W/r1"
x bash "$C/ops/pc-deploy/stop.sh" "${STACK[@]}"
want "stop.sh exit 0" test "$(tail -n 1 "$S")" == '[exit 0]'
x dc ps -a --format 'table {{.Service}}\t{{.Status}}'
x bash "$C/ops/pc-deploy/start.sh" "${STACK[@]}" --ready-timeout 300
want "start.sh exit 0 after stop" test "$(tail -n 1 "$S")" == '[exit 0]'
want "postgres healthy after restart" wait_health toolaah-postgres healthy 120
want "core healthy after restart" wait_health toolaah-core healthy 120
want "bridge healthy after restart" wait_health toolaah-wa-bridge healthy 120
x dc ps -a --format 'table {{.Service}}\t{{.Status}}'
counts toolaah > "$W/r2"
x diff "$W/r1" "$W/r2"
want "rows unchanged across stop/start" cmp -s "$W/r1" "$W/r2"
want "marker row kept" test "$(psql_su -d toolaah -c 'SELECT m FROM cr214_marker')" == "kept-$TAG"
x docker exec "$(cid toolaah-wa-bridge)" bash -c 'f=/var/lib/toolaah/waqueue/.cr214-probe && : > "$f" && rm -f "$f" && echo writable'
want "bridge can write its queue dir after restart" test "$(tail -n 1 "$S")" == '[exit 0]'
x dc restart
want "postgres healthy after compose restart" wait_health toolaah-postgres healthy 120
want "core healthy after compose restart" wait_health toolaah-core healthy 120
want "bridge healthy after compose restart" wait_health toolaah-wa-bridge healthy 120
want "marker row kept after compose restart" test "$(psql_su -d toolaah -c 'SELECT m FROM cr214_marker')" == "kept-$TAG"

# --------------------------------------------------------------------------------------------
step 12 unhealthy
x dc stop toolaah-postgres
x docker inspect --format '{{.State.Status}} {{.RestartCount}}' "$(cid toolaah-core)"
want "core unhealthy while postgres is stopped" wait_health toolaah-core unhealthy 120
x docker inspect --format '{{json .State.Health.Log}}' "$(cid toolaah-core)"
echo "readyz from the host while postgres is stopped: $(readyz)" >> "$S"
x dc start toolaah-postgres
want "postgres healthy again" wait_health toolaah-postgres healthy 120
# Not a CR-214 check: a running core does not reconnect its ack_gate replication read after a
# Postgres-only restart, so /readyz stays 503 and the probe keeps reporting it (README.md, finding).
if wait_health toolaah-core healthy 90; then
  echo "NOTE core recovered by itself after the Postgres restart" | tee -a "$S"
else
  echo "NOTE core still $(health toolaah-core) 90 s after Postgres is healthy again; readyz $(readyz)" | tee -a "$S"
  docker logs --since 60s "$(cid toolaah-core)" 2>&1 | sort | uniq -c | sort -rn | head -n 3 >> "$S"
  x dc restart toolaah-core
fi
want "core healthy again (after a core restart if needed)" wait_health toolaah-core healthy 180
x docker exec -u 0 "$(cid toolaah-wa-bridge)" chmod 555 /var/lib/toolaah/waqueue
want "bridge unhealthy while its queue dir is not writable" wait_health toolaah-wa-bridge unhealthy 120
x docker inspect --format '{{json .State.Health.Log}}' "$(cid toolaah-wa-bridge)"
x docker exec -u 0 "$(cid toolaah-wa-bridge)" chmod 755 /var/lib/toolaah/waqueue
want "bridge healthy again" wait_health toolaah-wa-bridge healthy 120
x dc ps -a --format 'table {{.Service}}\t{{.Status}}'

teardown
