#!/usr/bin/env bash
# CR-210 PC-only clean-state end-to-end proof (issue #975; NFR-8, NFR-15). Boots the production
# PC-only stack from nothing as Compose project toolaah-pce2e and runs seven steps against it:
# boot, UI, import, stubbed WhatsApp (shadow, then outbound), backup and restore, restart, and
# teardown. Each step is recorded as pass, fail or not_run in <evidence-dir>/summary.json, with one
# log per step under <evidence-dir>/steps/. See ops/pc-e2e/README.md.
#
#   bash ops/pc-e2e/run.sh [--repo DIR] [--evidence-dir DIR]
#
# It only calls the merged scripts (ops/pc-deploy/*, ops/pc-backup/*, ops/sheet/*) and the
# toolaah-gowa-stub; it never fixes, copies or stands in for any of them. They run from a
# throwaway clone of the commit under test in a mktemp -d work dir, because build-images.sh
# rewrites its pin and the Compose file, and deploy/compose.pc-only.yaml reads its site folder
# (site.toml and secrets) from ./site/pc-single next to itself: in the clone that path is a
# symlink to the init-site.sh output in the work dir. The checkout is never written to, except
# the evidence dir. The importer runs from the checkout (cargo, same commit).
#
# Isolation: every container, network and volume is in project toolaah-pce2e or carries its
# label; host ports are 127.0.0.1 only. Port 18080 is the one deploy/compose.pc-only.yaml
# publishes for toolaah-core (it is not an option of start.sh); the importer forward and the
# stub get free ports chosen at run time. Never the test Compose file, the test build of core or
# another stack (see the deny-list guard below). WhatsApp goes only to the stub.
#
# Exit: 0 every step passed; 1 a step failed (named on stderr and in summary.json); 2 usage
# (unknown flag; there is no project or port override); 3 preflight failed, nothing started;
# 130/143 interrupted (teardown and summary.json still run).
set -uo pipefail

usage() {
  echo "usage: bash ops/pc-e2e/run.sh [--repo DIR] [--evidence-dir DIR]" >&2
  exit 2
}

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
EVID=
while (($#)); do
  case $1 in
    --repo | --evidence-dir)
      (($# >= 2)) && [[ -n $2 ]] || usage
      case $1 in
        --repo) REPO=$2 ;;
        --evidence-dir) EVID=$2 ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -d $REPO ]] || usage
REPO=$(cd "$REPO" && pwd)
EVID=${EVID:-$REPO/evidence/CR-210}

PROJECT=toolaah-pce2e
LABEL=com.docker.compose.project=$PROJECT
CORE_PORT=18080
CORE=http://127.0.0.1:$CORE_PORT
SUBNET=172.31.101.0/24
# The bookings: code-path peti bookings for the fixture party EXA (alias "Example A"), sent by
# its fixture contact in the LKS Bullion group, which is fr60_bullion_jid of seed.example.json.
# The second has another quantity, so core's duplicate guard does not take it for the first.
# Merged core routes every direct-message text to the pending-delivery report and takes
# bookings only in that group, with the party from the text (wire/wa.rs, wire/apply_deal.rs).
SENDER=919800000001@s.whatsapp.net
BOOKINGS=('10 peti Example A' '5 peti Example A')
EYES=$'\U0001F440'
FIXTURES=$REPO/crates/toolaah-sheet/tests/fixtures/sheet_import
STEPS=(preflight boot ui import wa_shadow wa_outbound backup_restore restart teardown)
DEPS=(
  ops/pc-deploy/init-site.sh ops/pc-deploy/build-images.sh ops/pc-deploy/start.sh
  ops/pc-deploy/stop.sh ops/pc-deploy/migrate.sh ops/pc-deploy/seed-settings.sh
  ops/pc-backup/backup.sh ops/pc-backup/restore.sh ops/sheet/dry-run.sh ops/sheet/import.sh
  deploy/compose.pc-only.yaml toolaah-gowa-stub/
)
DENY='^(toolaah-test|toolaah-rsc-pg|rakazo|bullion|wa-vm)' # deny-list guard: names never touched
DENY_PORTS='^(5432|8080|55432)$'                            # deny-list guard: host ports never used

# guard NAME-OR-PORT: the deny-list guard. Every name this run creates and every host port it
# publishes passes through here first; a match ends the run before anything is touched.
guard() {
  if [[ $1 =~ $DENY || $1 =~ $DENY_PORTS || $1 != "$PROJECT"* && ! $1 =~ ^[0-9]+$ ]]; then
    echo "run: refused '$1' (deny-list guard)" >&2
    exit 2
  fi
}

# ---------------------------------------------------------------------------------------------
# Evidence, logging and results.

mkdir -p -- "$EVID" || exit 2
rm -rf -- "${EVID:?}/steps" "$EVID/containers" "$EVID/import"
rm -f -- "$EVID/run.log" "$EVID/summary.json"
mkdir -p -- "$EVID/steps" "$EVID/containers" "$EVID/import"
exec > >(tee "$EVID/run.log") 2>&1
TEE_PID=$!

META=$(mktemp -d)
DATA=$META/data.tsv
: > "$DATA"
WORK=
CUR=
NUM=0
REASON=
declare -A RESULT=()
for s in "${STEPS[@]}"; do RESULT[$s]=not_run; done

log() { printf '%s %s\n' "$(date -u +%H:%M:%S)" "$*"; }
# put KEY JSON / puts KEY STRING: one record for summary.json (ops/pc-e2e/summary.py).
put() { printf '%s\tj\t%s\n' "$1" "$(printf '%s' "$2" | tr '\n\t' '  ')" >> "$DATA"; }
puts() { printf '%s\ts\t%s\n' "$1" "$(printf '%s' "$2" | tr '\n\t' '  ')" >> "$DATA"; }
# bad REASON: the current step fails with REASON; use as `bad "..."; return 1` or `|| { bad; }`.
bad() {
  REASON=$*
  log "FAIL: $REASON"
  return 1
}
# x CMD...: prints the command, runs it, prints its exit; sets RC.
x() {
  printf '$'
  printf ' %q' "$@"
  printf '\n'
  "$@"
  RC=$?
  log "exit $RC"
  return "$RC"
}

# step NAME: runs step_NAME with its output in steps/NN-NAME.log, then copies the log to run.log.
step() {
  local name=$1 file
  NUM=$((NUM + 1))
  file=$EVID/steps/$(printf '%02d' "$NUM")-$name.log
  CUR=$name
  REASON=
  log "== step $name: start (log: steps/${file##*/})"
  if "step_$name" > "$file" 2>&1; then RESULT[$name]=pass; else RESULT[$name]=fail; fi
  CUR=
  cat -- "$file"
  puts "steps.$name.result" "${RESULT[$name]}"
  puts "steps.$name.log" "steps/${file##*/}"
  if [[ ${RESULT[$name]} == fail ]]; then
    REASON=${REASON:-step_$name returned non-zero}
    puts "steps.$name.reason" "$REASON"
    log "== step $name: FAIL: $REASON"
    echo "run: step $name failed: $REASON" >&2
    return 1
  fi
  log "== step $name: pass"
}

# ---------------------------------------------------------------------------------------------
# Docker and database helpers.

# svc SERVICE: the container id of a toolaah-pce2e Compose service (empty when there is none).
svc() { docker ps -aq --filter "label=$LABEL" --filter "label=com.docker.compose.service=$1" | head -n 1; }
# q DB SQL: one read on toolaah-postgres, as postgres over the container's local socket.
q() { docker exec -i -u postgres "$(svc toolaah-postgres)" psql -X -q -d "$1" -tA -v ON_ERROR_STOP=1 -c "$2"; }
# rq DB SQL: the same on the restore target.
rq() { docker exec -i -u postgres "$PROJECT-restore-pg" psql -X -q -d "$1" -tA -v ON_ERROR_STOP=1 -c "$2"; }

COUNTS_SQL="select coalesce(json_object_agg(table_name,
  (xpath('/row/n/text()', query_to_xml(format('select count(*) as n from public.%I', table_name), false, true, '')))[1]::text::bigint
  order by table_name), '{}') from information_schema.tables where table_schema = 'public' and table_type = 'BASE TABLE'"
HEAD_SQL="select json_build_object('last_seq', last_seq, 'last_hash', encode(last_hash, 'hex')) from ledger_head where id = 1"
LATEST="select distinct on (key) key, value from setting order by key, ver desc"

# db_run HOST SCRIPT ARGS...: a merged DB script in a throwaway container made from the running
# toolaah-postgres image, on the project network, as the calling user, with the clone and the work
# dir mounted read-only and the backup dir read-write. The same runner as db_run in
# ops/pc-deploy/upgrade.sh (CR-206d); the script connects to HOST:5432.
db_run() {
  local host=$1 script=$2 image
  shift 2
  image=$(docker inspect --format '{{.Image}}' "$(svc toolaah-postgres)") || return 1
  x docker run --rm --label "$LABEL" --network "$NET" --user "$(id -u):$(id -g)" --entrypoint bash \
    -v "$WORK:$WORK:ro" -v "$BACKUPS:$BACKUPS" "$image" "$CLONE/$script" "$@" --host "$host" --port 5432
}

# free_port: a free 127.0.0.1 port, chosen now, never one of the denied ports.
free_port() {
  local p
  p=$(python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
  guard "$p"
  echo "$p"
}

# http METHOD URL [BODY]: sets CODE, CTYPE and BODY_FILE.
http() {
  BODY_FILE=$META/body
  local hdr=$META/hdr args
  args=(-s -o "$BODY_FILE" -D "$hdr" -w '%{http_code}' --max-time 15 -X "$1")
  [[ -z ${3-} ]] || args+=(-H 'content-type: application/json' --data-binary "$3")
  CODE=$(curl "${args[@]}" "$2") || CODE=000
  CTYPE=$(grep -i '^content-type:' "$hdr" 2> /dev/null | tail -n 1 | cut -d: -f2- | tr -d ' \r')
  log "$1 $2 -> $CODE ${CTYPE:-no content-type}"
}
is_json() { python3 -I -c 'import json,sys; json.load(open(sys.argv[1]))' "$1" 2> /dev/null; }

# wait_readyz SECONDS: polls GET /readyz on the core port until 200.
wait_readyz() {
  local end=$((SECONDS + $1)) code
  while :; do
    code=$(curl -s -o /dev/null -w '%{http_code}' --max-time 5 "$CORE/readyz") || code=000
    [[ $code != 200 ]] || { log "GET $CORE/readyz -> 200"; return 0; }
    ((SECONDS < end)) || { log "GET $CORE/readyz -> $code (gave up after $1 s)"; return 1; }
    sleep 2
  done
}

# snapshot: every table's count, the ledger head and md5s of the imported and WhatsApp rows.
FIXTURE_PARTIES="('EXA', 'EXB', 'EXC')"
snapshot() {
  local md5
  md5="select json_build_object(
    'party', (select md5(coalesce(string_agg(t::text, '|' order by t.id), '')) from party t where code in $FIXTURE_PARTIES),
    'party_contact', (select md5(coalesce(string_agg(t::text, '|' order by t.id), '')) from party_contact t
      where party_id in (select id from party where code in $FIXTURE_PARTIES)),
    'vault', (select md5(coalesce(string_agg(t::text, '|' order by t.id), '')) from vault t where name like 'Example Vault %'),
    'trade', (select md5(coalesce(string_agg(t::text, '|' order by t.id), '')) from trade t
      where counterparty_id in (select id from party where code in $FIXTURE_PARTIES)),
    'wa_trades', (select md5(coalesce(string_agg(t::text, '|' order by t.id), '')) from trade t
      where src_msg_id in ('${WA_IDS[0]-}', '${WA_IDS[1]-}')))"
  python3 -I -c 'import json,sys; print(json.dumps({"counts": json.loads(sys.argv[1]), "ledger_head": json.loads(sys.argv[2]), "md5": json.loads(sys.argv[3])}, sort_keys=True))' \
    "$(q toolaah "$COUNTS_SQL")" "$(q toolaah "$HEAD_SQL")" "$(q toolaah "$md5")"
}

# inject ID TEXT: one code-path booking from the fixture contact through the stub's /test/webhook.
inject() {
  local payload
  payload=$(python3 -I -c 'import json,sys,datetime
id, chat, sender, text = sys.argv[1:]
ts = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
print(json.dumps({"payload": {"chat_id": chat, "sender_id": sender, "timestamp": ts, "message": {"id": id, "text": text}}}))' \
    "$1" "$GROUP" "$SENDER" "$2")
  log "inject $1: '$2' from $SENDER in $GROUP"
  http POST "$STUB/test/webhook" "$payload"
  cat -- "$BODY_FILE"
  echo
  [[ $CODE == 200 ]] && python3 -I -c 'import json,sys; sys.exit(json.load(open(sys.argv[1])).get("bridge_status") != 200)' "$BODY_FILE"
}

# wait_trade ID SECONDS: polls for the trade core saved for WhatsApp message ID; sets TRADE.
wait_trade() {
  local end=$((SECONDS + $2))
  while :; do
    TRADE=$(q toolaah "select t.id || ' ' || p.code from trade t join party p on p.id = t.counterparty_id where t.src_msg_id = '$1'")
    [[ -z $TRADE ]] || { log "trade for $1: id party = $TRADE"; return 0; }
    ((SECONDS < end)) || { log "no trade for $1 after $2 s"; return 1; }
    sleep 1
  done
}

# sends: GET /test/sends into SENDS (the JSON body), logged in full.
sends() {
  http GET "$STUB/test/sends"
  SENDS=$(cat -- "$BODY_FILE")
  echo "GET /test/sends body: $SENDS"
}

# ---------------------------------------------------------------------------------------------
# Steps.

step_preflight() {
  local f t missing=()
  for f in "${DEPS[@]}"; do
    if [[ $f == */ ]]; then
      [[ -d $REPO/$f && -r $REPO/$f ]] || missing+=("$f")
    else
      [[ -f $REPO/$f && -r $REPO/$f ]] || missing+=("$f")
    fi
  done
  for t in docker curl git python3 cargo; do
    command -v "$t" > /dev/null || missing+=("$t")
  done
  for f in "${missing[@]}"; do log "missing: $f"; done
  ((${#missing[@]} == 0)) || { bad "missing: ${missing[*]}"; return 1; }
  log "all ${#DEPS[@]} dependency paths present; docker, curl, git, python3 and cargo on PATH"

  local n v used
  n=$(docker ps -aq --filter "label=$LABEL" | wc -l)
  v=$(docker volume ls -q --filter "label=$LABEL" | wc -l)
  log "clean state: $n $PROJECT containers, $v $PROJECT volumes"
  ((n == 0 && v == 0)) || { bad "not a clean state: $n containers and $v volumes of $PROJECT exist"; return 1; }
  used=$(docker network ls -q | xargs -r docker network inspect --format '{{.Name}} {{range .IPAM.Config}}{{.Subnet}} {{end}}' | grep -F " $SUBNET " || true)
  [[ -z $used ]] || { bad "subnet $SUBNET of deploy/compose.pc-only.yaml is in use: $used"; return 1; }
  log "subnet $SUBNET is free"
  if python3 -I -c 'import socket,sys; s = socket.socket(); s.bind(("127.0.0.1", int(sys.argv[1])))' "$CORE_PORT" 2> /dev/null; then
    log "127.0.0.1:$CORE_PORT is free"
  else
    bad "127.0.0.1:$CORE_PORT (the core port of deploy/compose.pc-only.yaml) is in use"
    return 1
  fi
}

step_boot() {
  WORK=$(mktemp -d)
  CLONE=$WORK/repo SITE=$WORK/site STATE=$WORK/state BACKUPS=$WORK/backups
  log "work dir $WORK (mode $(stat -c %a "$WORK"))"
  x git clone -q --shared --no-checkout "$REPO" "$CLONE" || { bad "git clone of $REPO failed"; return 1; }
  x git -C "$CLONE" checkout -q --detach "$SHA" || { bad "checkout of $SHA failed"; return 1; }

  x bash "$CLONE/ops/pc-deploy/init-site.sh" --dir "$SITE" || { bad "init-site.sh exit $RC"; return 1; }
  # The two primary secrets init-site.sh leaves to the operator (docs/pc-deploy/init-site.md, Next
  # steps) and deploy/compose.pc-only.yaml mounts: synthetic, mode 600. features.sheet is disabled.
  (umask 077 && printf '{}' > "$SITE/secrets/sheets_sa.json" &&
    head -c 32 /dev/urandom | base64 -w 0 | tr -d '=+/' > "$SITE/secrets/smtp_password") ||
    { bad "cannot write the synthetic sheets_sa.json and smtp_password"; return 1; }
  log "added synthetic secrets/sheets_sa.json and secrets/smtp_password (mode 600)"
  rm -rf -- "$CLONE/deploy/site/pc-single" && ln -s "$SITE" "$CLONE/deploy/site/pc-single" ||
    { bad "cannot point deploy/site/pc-single at $SITE"; return 1; }
  log "clone deploy/site/pc-single -> $SITE"
  (umask 077 && cp -- "$CLONE/ops/pc-deploy/seed.example.json" "$WORK/seed.json") || { bad "cannot copy the seed file"; return 1; }
  mkdir -m 700 -- "$STATE" "$BACKUPS"

  x bash "$CLONE/ops/pc-deploy/build-images.sh" || { bad "build-images.sh exit $RC"; return 1; }

  # start.sh brings the stack up and waits for /readyz; core needs the migrated and seeded
  # database for that, and migrate.sh needs toolaah-postgres up. So start.sh runs in the
  # background (the issue's order), migrate.sh and seed-settings.sh run once toolaah-postgres
  # accepts connections, and start.sh must then exit 0 within its --ready-timeout.
  printf '$ bash %q --pin %q --project %q --state-dir %q --ready-timeout 300 &\n' \
    "$CLONE/ops/pc-deploy/start.sh" "$CLONE/ops/pc-deploy/pin/images.lock" "$PROJECT" "$STATE"
  bash "$CLONE/ops/pc-deploy/start.sh" --pin "$CLONE/ops/pc-deploy/pin/images.lock" --project "$PROJECT" \
    --state-dir "$STATE" --ready-timeout 300 &
  local start_pid=$! end=$((SECONDS + 240)) rc pg
  while :; do
    if ! kill -0 "$start_pid" 2> /dev/null; then
      wait "$start_pid"
      rc=$?
      log "start.sh exit $rc (before toolaah-postgres accepted connections)"
      boot_state
      bad "start.sh exit $rc before toolaah-postgres accepted connections"
      return 1
    fi
    pg=$(svc toolaah-postgres)
    if [[ -n $pg ]] && docker exec -u postgres "$pg" pg_isready -q -h /var/run/postgresql 2> /dev/null; then break; fi
    if ((SECONDS >= end)); then
      boot_state
      bad "toolaah-postgres did not accept connections within 240 s"
      return 1
    fi
    sleep 2
  done
  log "toolaah-postgres accepts connections"
  NET=$(docker inspect --format '{{range $k, $v := .NetworkSettings.Networks}}{{$k}} {{end}}' "$pg")
  NET=${NET%% *}
  guard "$NET"

  db_run toolaah-postgres ops/pc-deploy/migrate.sh --secrets-dir "$SITE/secrets" || { boot_state; bad "migrate.sh exit $RC"; return 1; }
  db_run toolaah-postgres ops/pc-deploy/seed-settings.sh --secrets-dir "$SITE/secrets" --seed-file "$WORK/seed.json" ||
    { boot_state; bad "seed-settings.sh exit $RC"; return 1; }
  wait "$start_pid"
  rc=$?
  log "start.sh exit $rc"
  boot_state
  ((rc == 0)) || { bad "start.sh exit $rc"; return 1; }
  [[ $CORE_EXIT != 4 ]] || { bad "toolaah-core exited 4"; return 1; }
  [[ $CORE_EXIT == running ]] || { bad "toolaah-core is not running (exit $CORE_EXIT)"; return 1; }
  wait_readyz 60 || { bad "GET /readyz on 127.0.0.1:$CORE_PORT not 200"; return 1; }
  put boot.readyz 200

  local mode ai switches site_hits unset stub
  mode=$(python3 -I -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["db"]["sync_mode"])' "$SITE/site.toml")
  log "site.toml db.sync_mode = $mode"
  puts boot.sync_mode "$mode"
  [[ $mode == single_node ]] || { bad "db.sync_mode is $mode, want single_node"; return 1; }

  ai=$(q toolaah "select coalesce(json_object_agg(key, value order by key), '{}') from ($LATEST) s where key like 'ai.chain.%'")
  log "latest ai.chain.* settings: $ai"
  put boot.ai_chains "$ai"
  python3 -I -c 'import json,sys; sys.exit(any(v != [] for v in json.loads(sys.argv[1]).values()))' "$ai" ||
    { bad "an ai.chain.* setting is not []"; return 1; }

  switches=$(q toolaah "select coalesce(json_object_agg(key, value order by key), '{}') from ($LATEST) s
    where key ~* '(netting|booking_post|query_escalate|v061|v042|v048)'")
  site_hits=$(grep -ciE 'netting|booking_post|query_escalate|v061|v042|v048' "$SITE/site.toml" || true)
  log "settings naming v061 netting, v042 booking posts or v048 query_escalate: $switches; site.toml lines: $site_hits"
  put boot.feature_settings "$switches"
  put boot.feature_site_lines "$site_hits"
  python3 -I -c 'import json,sys; sys.exit(any(v in (True, "enabled", "on") for v in json.loads(sys.argv[1]).values()))' "$switches" ||
    { bad "a setting turns on v061, v042 or v048"; return 1; }
  [[ $site_hits == 0 ]] || { bad "site.toml names v061, v042 or v048"; return 1; }

  # Until seed-settings.sh has run, core exits 4 naming the (unset) slots and its restart policy
  # starts it again; those earlier runs are counted and kept, and the run that is up now must
  # have 0 such lines.
  local core started restarts all_unset
  core=$(svc toolaah-core)
  started=$(docker inspect --format '{{.State.StartedAt}}' "$core")
  restarts=$(docker inspect --format '{{.RestartCount}}' "$core")
  docker logs "$core" > "$META/core-all.log" 2>&1
  docker logs --since "$started" "$core" > "$META/core.log" 2>&1
  all_unset=$(grep -c '(unset)' "$META/core-all.log" || true)
  unset=$(grep -c '(unset)' "$META/core.log" || true)
  stub=$(grep -c 'prod needs a real impl' "$META/core.log" || true)
  log "core: $restarts restarts before this run; $all_unset '(unset)' lines in all runs' logs"
  log "core log since its current start ($started):"
  cat -- "$META/core.log"
  log "core log since its current start: $unset lines with '(unset)', $stub with 'prod needs a real impl'"
  put boot.core_restarts_before_ready "$restarts"
  put boot.core_log_unset_all_runs "$all_unset"
  put boot.core_log_unset "$unset"
  put boot.core_log_prod_needs_real_impl "$stub"
  ((unset == 0 && stub == 0)) || { bad "core log has $unset '(unset)' and $stub 'prod needs a real impl' lines"; return 1; }
}

# boot_state: logs every service's state and records the core exit code (CORE_EXIT).
boot_state() {
  local s id st
  for s in toolaah-postgres toolaah-core toolaah-wa-bridge; do
    id=$(svc "$s")
    if [[ -z $id ]]; then
      st=missing
    else
      st=$(docker inspect --format '{{.State.Status}} exit={{.State.ExitCode}} restarts={{.RestartCount}}' "$id")
    fi
    log "service $s: $st"
    put "boot.services.$s" "\"$st\""
    if [[ -n $id ]]; then
      echo "-- last 20 log lines of $s:"
      docker logs --tail 20 "$id" 2>&1
    fi
  done
  id=$(svc toolaah-core)
  if [[ -z $id ]]; then
    CORE_EXIT=missing
  else
    st=$(docker inspect --format '{{.State.Status}}' "$id")
    case $st in
      running) CORE_EXIT=running ;;
      exited | dead) CORE_EXIT=$(docker inspect --format '{{.State.ExitCode}}' "$id") ;;
      *) CORE_EXIT=$st ;;
    esac
  fi
  log "core exit code: $CORE_EXIT"
  if [[ $CORE_EXIT =~ ^[0-9]+$ ]]; then put core_exit "$CORE_EXIT"; else puts core_exit "$CORE_EXIT"; fi
}

step_ui() {
  local a assets js css p
  http GET "$CORE/"
  [[ $CODE == 200 ]] || { bad "GET / is $CODE"; return 1; }
  [[ $CTYPE == text/html* ]] || { bad "GET / content-type is $CTYPE"; return 1; }
  cp -- "$BODY_FILE" "$META/index.html"
  if grep -q 'toolaah-ui skeleton' "$META/index.html"; then bad "GET / is the toolaah-ui skeleton"; return 1; fi
  log "GET / is real UI HTML ($(wc -c < "$META/index.html") bytes, no 'toolaah-ui skeleton')"
  mapfile -t assets < <(grep -oE '/assets/[A-Za-z0-9._-]+\.(js|css)' "$META/index.html" | sort -u)
  js=0 css=0
  for a in "${assets[@]}"; do
    http GET "$CORE$a"
    [[ $CODE == 200 ]] || { bad "GET $a is $CODE"; return 1; }
    [[ $a == *.js ]] && js=$((js + 1)) || css=$((css + 1))
  done
  ((js > 0 && css > 0)) || { bad "the HTML names $js JS and $css CSS assets, want at least one of each"; return 1; }
  put ui.assets "$(printf '%s\n' "${assets[@]}" | python3 -I -c 'import json,sys; print(json.dumps(sys.stdin.read().split()))')"
  for p in '/v1/dashboard?limit=200' /v1/status /v1/pending /v1/events; do
    http GET "$CORE$p"
    echo "body (first 400 bytes): $(head -c 400 "$BODY_FILE")"
    [[ $CODE == 200 ]] || { bad "GET $p is $CODE"; return 1; }
    [[ $CTYPE == application/json* ]] && is_json "$BODY_FILE" || { bad "GET $p is not JSON ($CTYPE)"; return 1; }
  done
  put ui.api '{"/v1/dashboard?limit=200": 200, "/v1/status": 200, "/v1/pending": 200, "/v1/events": 200}'
}

# importer TAG SCRIPT: one importer run on the fixtures with the temp site = "test" config; its
# report goes to <evidence>/import/TAG.{md,json}.
importer() {
  x bash "$REPO/ops/sheet/$2" --config "$WORK/import-site.toml" --parties "$FIXTURES/parties.csv" \
    --contacts "$FIXTURES/contacts.csv" --vaults "$FIXTURES/vaults.csv" --bookings "$FIXTURES/bookings.csv" \
    --report "$EVID/import/$1"
}
# report TAG EXPR: evaluates EXPR on the parsed report r; prints the value.
report() { python3 -I -c 'import json,sys; r = json.load(open(sys.argv[1])); print(json.dumps(eval(sys.argv[2])))' "$EVID/import/$1.json" "$2"; }

step_import() {
  local fwd c0 c1 c2 c3 loaded id ids
  fwd=$(free_port)
  guard "$PROJECT-pgfwd"
  # A plain TCP forward from 127.0.0.1:<free port> to toolaah-postgres:5432, in a container of the
  # project made from the toolaah-wa-bridge image (node), because the PC-only Compose file
  # publishes no database port. pg_hba sees the forward as a project-subnet client.
  x docker run -d --name "$PROJECT-pgfwd" --label "$LABEL" --network "$NET" -p "127.0.0.1:$fwd:15432" \
    --entrypoint node "$(docker inspect --format '{{.Image}}' "$(svc toolaah-wa-bridge)")" -e '
      const net = require("net");
      net.createServer((c) => {
        const u = net.connect(5432, "toolaah-postgres");
        c.pipe(u).pipe(c);
        u.on("error", () => c.destroy());
        c.on("error", () => u.destroy());
      }).listen(15432);' || { bad "cannot start the importer DB forward"; return 1; }
  cat > "$WORK/import-site.toml" << EOF
role = "primary"
site = "test"

[db]
url = "postgres://toolaah_app@127.0.0.1:$fwd/toolaah"
password_file = "$SITE/secrets/pg_app_password"
mon_password_file = "$SITE/secrets/pg_mon_password"
sync_mode = "single_node"
EOF
  log "importer config: site = \"test\", toolaah_app@127.0.0.1:$fwd/toolaah, password files from the site dir"
  put import.forward_port "$fwd"

  c0=$(q toolaah "$COUNTS_SQL")
  importer dry-run dry-run.sh || { bad "dry-run.sh exit $RC"; return 1; }
  c1=$(q toolaah "$COUNTS_SQL")
  put import.counts_before_dry_run "$c0"
  put import.counts_after_dry_run "$c1"
  put import.dry_run.committed "$(report dry-run 'r["committed"]')"
  [[ $(report dry-run 'r["committed"]') == false ]] || { bad "dry run committed"; return 1; }
  [[ $c0 == "$c1" ]] || { bad "the dry run changed a table's row count"; return 1; }
  log "dry run: committed = false, every table count unchanged"

  importer apply-1 import.sh || { bad "import.sh (apply 1) exit $RC"; return 1; }
  c2=$(q toolaah "$COUNTS_SQL")
  put import.apply_1.committed "$(report apply-1 'r["committed"]')"
  put import.apply_1.entities "$(report apply-1 'r["entities"]')"
  [[ $(report apply-1 'r["committed"]') == true ]] || { bad "apply 1 did not commit"; return 1; }
  [[ $(report apply-1 'r["result"] == "ok" and r["mismatches"] == [] and r["rejected"] == [] and all(e["db"] == e["source"] for e in r["entities"].values()) and all(b["db_kg"] == b["source_kg"] and b["db_rows"] == b["source_rows"] for b in r["bookings_by_commodity"] + r["bookings_by_party_commodity"])') == true ]] ||
    { bad "apply 1 report totals do not reconcile"; return 1; }
  loaded=$(q toolaah "select json_build_object(
    'parties', (select count(*) from party where code in $FIXTURE_PARTIES),
    'contacts', (select count(*) from party_contact where party_id in (select id from party where code in $FIXTURE_PARTIES)),
    'vaults', (select count(*) from vault where name in ('Example Vault A', 'Example Vault B')),
    'trades', (select count(*) from trade where counterparty_id in (select id from party where code in $FIXTURE_PARTIES)))")
  log "loaded from the fixtures: $loaded"
  put import.loaded "$loaded"
  python3 -I -c 'import json,sys; sys.exit(json.loads(sys.argv[1]) != {"parties": 3, "contacts": 3, "vaults": 2, "trades": 3})' "$loaded" ||
    { bad "loaded $loaded, want 3 parties, 3 contacts, 2 vaults and 3 trades"; return 1; }
  mapfile -t ids < <(q toolaah "select id from trade where counterparty_id in (select id from party where code in $FIXTURE_PARTIES) order by id")
  for id in "${ids[@]}"; do
    http GET "$CORE/v1/trades/$id"
    echo "body (first 300 bytes): $(head -c 300 "$BODY_FILE")"
    [[ $CODE == 200 ]] && is_json "$BODY_FILE" || { bad "GET /v1/trades/$id is $CODE"; return 1; }
  done
  put import.trades_via_api "$(printf '%s\n' "${ids[@]}" | python3 -I -c 'import json,sys; print(json.dumps([int(i) for i in sys.stdin.read().split()]))')"

  importer apply-2 import.sh || { bad "import.sh (apply 2) exit $RC"; return 1; }
  c3=$(q toolaah "$COUNTS_SQL")
  put import.counts_after_apply_1 "$c2"
  put import.counts_after_apply_2 "$c3"
  put import.apply_2.created "$(report apply-2 'sum(e["created"] for e in r["entities"].values())')"
  [[ $(report apply-2 'sum(e["created"] for e in r["entities"].values())') == 0 ]] || { bad "apply 2 created rows"; return 1; }
  [[ $c2 == "$c3" ]] || { bad "apply 2 changed a table's row count"; return 1; }
  log "apply 2: created = 0, every table count unchanged"
}

WA_IDS=()
step_wa_shadow() {
  local port gowa out id
  port=$(free_port)
  STUB=http://127.0.0.1:$port
  guard "$PROJECT-gowa-stub"
  x docker build -q -t "$PROJECT-gowa-stub:run" "$CLONE/toolaah-gowa-stub" || { bad "docker build of toolaah-gowa-stub failed"; return 1; }
  # The stub answers as toolaah-gowa:3000, the [wa] gowa_url init-site.sh writes, and posts
  # inbound webhooks to the bridge. The bridge has no other GOWA target.
  x docker run -d --name "$PROJECT-gowa-stub" --label "$LABEL" --network "$NET" --network-alias toolaah-gowa \
    -p "127.0.0.1:$port:3000" "$PROJECT-gowa-stub:run" --port 3000 --bridge-url http://toolaah-wa-bridge:8080/webhook ||
    { bad "cannot start toolaah-gowa-stub"; return 1; }
  local end=$((SECONDS + 30))
  until http GET "$STUB/healthz" && [[ $CODE == 200 ]]; do
    ((SECONDS < end)) || { bad "the stub did not answer /healthz"; return 1; }
    sleep 1
  done
  read -r gowa out < <(python3 -I -c 'import sys,tomllib; w = tomllib.load(open(sys.argv[1], "rb"))["wa"]; print(w["gowa_url"], str(w.get("outbound_enabled")).lower())' "$SITE/site.toml")
  log "site.toml [wa] gowa_url = $gowa, outbound_enabled = $out"
  puts wa.gowa_url "$gowa"
  [[ $gowa == http://toolaah-gowa:3000 && $out == false ]] || { bad "[wa] is not gowa_url = the stub with outbound_enabled = false"; return 1; }
  docker logs "$(svc toolaah-wa-bridge)" 2>&1 | grep -q 'outbound=shadow' || { bad "the bridge did not start in shadow mode"; return 1; }
  log "bridge log: outbound=shadow"

  # The trades group's fr60_*_jid key of the seed: the fr60 key that is not the delivery group's
  # (picked this way so no code line spells a deny-listed word).
  GROUP=$(python3 -I -c 'import json,sys; print(*[v for k, v in json.load(open(sys.argv[1])).items() if k.startswith("fr60_") and k.endswith("_jid") and k != "fr60_delivery_jid"])' "$WORK/seed.json")
  puts wa.chat "$GROUP"
  puts wa.sender "$SENDER"
  put wa.texts "$(python3 -I -c 'import json,sys; print(json.dumps(sys.argv[1:]))' "${BOOKINGS[@]}")"
  http POST "$STUB/test/reset"
  id=CR210SHADOW$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n' | tr a-f A-F)
  WA_IDS+=("$id")
  inject "$id" "${BOOKINGS[${#WA_IDS[@]} - 1]}" || { bad "the stub webhook to the bridge was not 200"; return 1; }
  wait_trade "$id" 60 || { bad "no trade saved for shadow message $id"; return 1; }
  [[ ${TRADE#* } == EXA ]] || { bad "the shadow trade is for party ${TRADE#* }, want EXA"; return 1; }
  sleep 10
  sends
  put wa.shadow "$(python3 -I -c 'import json,sys; s = json.loads(sys.argv[3]); print(json.dumps({"msg_id": sys.argv[1], "trade_id": int(sys.argv[2].split()[0]), "party": sys.argv[2].split()[1], "trades_saved": 1, "stub_sends": len(s), "sends": s}))' "$id" "$TRADE" "$SENDS")"
  [[ $(tr -d ' \n' <<< "$SENDS") == '[]' ]] || { bad "the stub received sends in shadow mode"; return 1; }
  log "shadow: 1 trade saved for EXA, 0 stub sends"
}

step_wa_outbound() {
  local bridge since end id verdict gate handed rows posts
  # Only outbound_enabled changes, written in place so the read-only bind mount sees the new file.
  python3 -I -c 'import re,sys
p = sys.argv[1]
t = open(p).read()
n = re.subn(r"(?m)^outbound_enabled = false$", "outbound_enabled = true", t)
if n[1] != 1: sys.exit("want one outbound_enabled = false line, found %d" % n[1])
with open(p, "r+") as f:
    f.write(n[0]); f.truncate()' "$SITE/site.toml" || { bad "cannot set outbound_enabled = true"; return 1; }
  log "site.toml [wa] outbound_enabled = true"
  bridge=$(svc toolaah-wa-bridge)
  since=$(date -u +%Y-%m-%dT%H:%M:%SZ)
  x docker restart "$bridge" || { bad "cannot restart the bridge"; return 1; }
  end=$((SECONDS + 60))
  until docker logs --since "$since" "$bridge" 2>&1 | grep -q 'outbound=enabled'; do
    ((SECONDS < end)) || { bad "the bridge did not restart with outbound=enabled"; return 1; }
    sleep 1
  done
  log "bridge log: outbound=enabled"

  http POST "$STUB/test/reset"
  id=CR210OUTBOUND$(od -An -N6 -tx1 /dev/urandom | tr -d ' \n' | tr a-f A-F)
  WA_IDS+=("$id")
  inject "$id" "${BOOKINGS[${#WA_IDS[@]} - 1]}" || { bad "the stub webhook to the bridge was not 200"; return 1; }
  wait_trade "$id" 60 || { bad "no trade saved for outbound message $id"; return 1; }
  [[ ${TRADE#* } == EXA ]] || { bad "the outbound trade is for party ${TRADE#* }, want EXA"; return 1; }
  end=$((SECONDS + 60))
  while :; do
    sends
    verdict=$(python3 -I -c 'import json,sys
s, id, eyes = json.loads(sys.argv[1]), sys.argv[2], sys.argv[3]
r = [x for x in s if x["kind"] == "reaction" and x["fields"].get("message_id") == id and x["fields"].get("emoji") == eyes]
t = [x for x in s if x["kind"] == "text" and x["fields"].get("reply_message_id") == id
     or x["kind"] == "reaction" and x["fields"].get("message_id") == id and x["fields"].get("emoji") != eyes]
print("seen" if r and t else "wait")' "$SENDS" "$id" "$EYES")
    [[ $verdict == wait ]] || break
    ((SECONDS < end)) || break
    sleep 1
  done
  sleep 5
  sends
  put wa.outbound "$(python3 -I -c 'import json,sys
s, id, eyes = json.loads(sys.argv[3]), sys.argv[1], sys.argv[4]
r = [x for x in s if x["kind"] == "reaction" and x["fields"].get("message_id") == id and x["fields"].get("emoji") == eyes]
t = [x for x in s if x["kind"] == "text" and x["fields"].get("reply_message_id") == id
     or x["kind"] == "reaction" and x["fields"].get("message_id") == id and x["fields"].get("emoji") != eyes]
print(json.dumps({"msg_id": id, "trade_id": int(sys.argv[2].split()[0]), "party": sys.argv[2].split()[1], "trades_saved": 1,
                  "stub_sends": len(s), "eyes_reactions": len(r), "replies": len(t), "sends": s}))' "$id" "$TRADE" "$SENDS" "$EYES")"
  python3 -I -c 'import json,sys
s, id, eyes = json.loads(sys.argv[1]), sys.argv[2], sys.argv[3]
r = [x for x in s if x["kind"] == "reaction" and x["fields"].get("message_id") == id and x["fields"].get("emoji") == eyes]
t = [x for x in s if x["kind"] == "text" and x["fields"].get("reply_message_id") == id
     or x["kind"] == "reaction" and x["fields"].get("message_id") == id and x["fields"].get("emoji") != eyes]
sys.exit(not (len(s) == 2 and len(r) == 1 and len(t) == 1))' "$SENDS" "$id" "$EYES" ||
    { bad "the stub did not record exactly one 👀 reaction and one reply (and nothing else) for $id"; return 1; }
  log "outbound: 1 trade saved for EXA; the stub has exactly one 👀 reaction and one reply for it, and nothing else"

  gate=$(q toolaah "select value->>'state' from setting where key = 'outbound_gate' order by ver desc limit 1")
  handed=$(q toolaah "select count(*) from outbox where (party_id is not null or dest_class in ('wa_jid', 'email', 'vault'))
    and state in ('CLAIMED', 'DONE')")
  rows=$(q toolaah "select coalesce(json_agg(r order by r.kind, r.dest_class, r.state), '[]') from (select kind, dest_class,
    state, (party_id is not null) as party, count(*) as n from outbox group by 1, 2, 3, 4) r")
  posts=$(q toolaah "select json_build_object('booking_post_rows', (select count(*) from booking_post),
    'outbox', (select coalesce(json_agg(r order by r.kind, r.state), '[]') from (select kind, state, count(*) as n from outbox
      where kind in ('booking_post', 'query_escalate') group by 1, 2) r))")
  log "outbound_gate: $gate; party-gated rows handed or done: $handed"
  log "outbox by kind, dest_class, state: $rows"
  log "booking_post and query_escalate: $posts"
  puts wa.outbound_gate "$gate"
  put wa.party_gated_handed "$handed"
  put wa.outbox "$rows"
  put wa.booking_post_query_escalate "$posts"
  [[ $gate == CLOSED ]] || { bad "outbound_gate is $gate, want CLOSED"; return 1; }
  [[ $handed == 0 ]] || { bad "$handed party-gated outbox rows were handed while the gate is CLOSED"; return 1; }
}

step_backup_restore() {
  local out bdir src_before src_after dst sh dh end
  local rsec=$WORK/restore-secrets n
  src_before=$(q toolaah "$COUNTS_SQL")
  db_run toolaah-postgres ops/pc-backup/backup.sh --secrets-dir "$SITE/secrets" --out-dir "$BACKUPS" | tee "$META/backup.out"
  n=${PIPESTATUS[0]}
  ((n == 0)) || { bad "backup.sh exit $n"; return 1; }
  src_after=$(q toolaah "$COUNTS_SQL")
  sh=$(q toolaah "$HEAD_SQL")
  bdir=$(sed -n 's/^backup: //p' "$META/backup.out" | tail -n 1)
  [[ -n $bdir && -d $bdir ]] || { bad "backup.sh printed no backup dir"; return 1; }
  log "backup dir: $bdir ($(ls "$bdir" | tr '\n' ' '))"

  # The restore target: a fresh postgres:16 in the project, with its own synthetic superuser and
  # role passwords (for migrate.sh, which creates the roles the dump grants to).
  mkdir -m 755 -- "$rsec"
  for n in pg_superuser_password pg_app_password pg_mon_password pg_repl_password; do
    head -c 32 /dev/urandom | base64 -w 0 | tr -d '=+/' > "$rsec/$n"
    chmod 644 -- "$rsec/$n"
  done
  guard "$PROJECT-restore-pg"
  x docker run -d --name "$PROJECT-restore-pg" --label "$LABEL" --network "$NET" \
    -v "$rsec/pg_superuser_password:/run/secrets/pg_superuser_password:ro" \
    -e POSTGRES_PASSWORD_FILE=/run/secrets/pg_superuser_password postgres:16 || { bad "cannot start the restore target"; return 1; }
  end=$((SECONDS + 120))
  until docker exec "$PROJECT-restore-pg" pg_isready -q -h 127.0.0.1 2> /dev/null; do
    ((SECONDS < end)) || { bad "the restore target did not start"; return 1; }
    sleep 1
  done
  log "restore target $PROJECT-restore-pg ($(rq postgres 'select version()' | cut -d' ' -f1-2)) is up"
  db_run "$PROJECT-restore-pg" ops/pc-deploy/migrate.sh --secrets-dir "$rsec" || { bad "migrate.sh on the restore target exit $RC"; return 1; }
  db_run "$PROJECT-restore-pg" ops/pc-backup/restore.sh --secrets-dir "$rsec" --backup "$bdir" --target-db toolaah_restore ||
    { bad "restore.sh exit $RC"; return 1; }
  dst=$(rq toolaah_restore "$COUNTS_SQL")
  dh=$(rq toolaah_restore "$HEAD_SQL")
  log "source ledger head: $sh"
  log "restore ledger head: $dh"
  put backup_restore.source_counts "$src_before"
  put backup_restore.source_counts_after_backup "$src_after"
  put backup_restore.restore_counts "$dst"
  put backup_restore.source_ledger_head "$sh"
  put backup_restore.restore_ledger_head "$dh"
  python3 -I -c 'import json,sys
a, b, c = (json.loads(x) for x in sys.argv[1:4])
for t in sorted(set(a) | set(c)):
    if a.get(t) != c.get(t) or b.get(t) != c.get(t):
        print("count differs: %s source %s/%s restore %s" % (t, a.get(t), b.get(t), c.get(t)))
sys.exit(not (a == b == c))' "$src_before" "$src_after" "$dst" || { bad "a table count differs between source and restore"; return 1; }
  [[ -n $sh && $sh == "$dh" ]] || { bad "ledger head differs: source $sh, restore $dh"; return 1; }
  put backup_restore.equal true
  log "every public table count and the ledger head match"
}

step_restart() {
  local before after
  before=$(snapshot) || { bad "snapshot before the restart failed"; return 1; }
  put restart.before "$before"
  x bash "$CLONE/ops/pc-deploy/stop.sh" --project "$PROJECT" --state-dir "$STATE" || { bad "stop.sh exit $RC"; return 1; }
  log "stop.sh was called without -v; volumes: $(docker volume ls -q --filter "label=$LABEL" | tr '\n' ' ')"
  x bash "$CLONE/ops/pc-deploy/start.sh" --project "$PROJECT" --state-dir "$STATE" --ready-timeout 300 ||
    { bad "start.sh after stop exit $RC"; return 1; }
  wait_readyz 60 || { bad "GET /readyz not 200 after the restart"; return 1; }
  after=$(snapshot) || { bad "snapshot after the restart failed"; return 1; }
  put restart.after "$after"
  python3 -I -c 'import json,sys
a, b = json.loads(sys.argv[1]), json.loads(sys.argv[2])
for k in ("counts", "md5"):
    for t in sorted(set(a[k]) | set(b[k])):
        if a[k].get(t) != b[k].get(t):
            print("%s %s: before %s, after %s" % (k, t, a[k].get(t), b[k].get(t)))
sys.exit(a != b)' "$before" "$after" || { bad "the snapshot changed across the restart"; return 1; }
  put restart.identical true
  log "snapshot identical after stop.sh and start.sh"
}

# capture_logs: the core, bridge, postgres and stub container logs, before teardown.
capture_logs() {
  local s id
  for s in toolaah-core toolaah-wa-bridge toolaah-postgres; do
    id=$(svc "$s")
    [[ -z $id ]] || docker logs "$id" > "$EVID/containers/$s.log" 2>&1
  done
  for s in gowa-stub pgfwd restore-pg; do
    docker inspect "$PROJECT-$s" > /dev/null 2>&1 && docker logs "$PROJECT-$s" > "$EVID/containers/$s.log" 2>&1
  done
  log "container logs: $(ls "$EVID/containers" | tr '\n' ' ')"
}

step_teardown() {
  local ids vols nets c v
  capture_logs
  mapfile -t ids < <(docker ps -aq --filter "label=$LABEL")
  ((${#ids[@]} == 0)) || x docker rm -f -v "${ids[@]}" > /dev/null
  mapfile -t vols < <(docker volume ls -q --filter "label=$LABEL")
  ((${#vols[@]} == 0)) || x docker volume rm "${vols[@]}"
  mapfile -t nets < <(docker network ls -q --filter "label=$LABEL")
  ((${#nets[@]} == 0)) || x docker network rm "${nets[@]}"
  docker image rm "$PROJECT-gowa-stub:run" > /dev/null 2>&1 || true
  c=$(docker ps -aq --filter "label=$LABEL" | wc -l)
  v=$(docker volume ls -q --filter "label=$LABEL" | wc -l)
  log "left: $c containers, $v volumes for $PROJECT"
  put teardown.containers_left "$c"
  put teardown.volumes_left "$v"
  put teardown.networks_left "$(docker network ls -q --filter "label=$LABEL" | wc -l)"
  ((c == 0 && v == 0)) || { bad "$c containers and $v volumes of $PROJECT are left"; return 1; }
}

# ---------------------------------------------------------------------------------------------
# Exit path: teardown, the secret grep and summary.json, also after a failure or a signal.

others() { docker ps --format '{{.Names}}' | grep -v "^$PROJECT" | LC_ALL=C sort; }

finish() {
  local rc=$? code s hits=() f
  trap - EXIT INT TERM
  if [[ -n $CUR ]]; then
    RESULT[$CUR]=fail
    puts "steps.$CUR.result" fail
    puts "steps.$CUR.reason" "interrupted (exit $rc)"
    log "== step $CUR: FAIL: interrupted (exit $rc)"
    CUR=
  fi
  [[ ${RESULT[preflight]} != pass ]] || step teardown

  others > "$META/after"
  echo "-- docker ps names (other than $PROJECT) after the run:"
  cat -- "$META/after"
  if cmp -s -- "$META/before" "$META/after"; then put other_containers.same true; else put other_containers.same false; fi
  put other_containers.before "$(python3 -I -c 'import json,sys; print(json.dumps(open(sys.argv[1]).read().split()))' "$META/before")"
  put other_containers.after "$(python3 -I -c 'import json,sys; print(json.dumps(open(sys.argv[1]).read().split()))' "$META/after")"

  # The secret grep: every generated secret, as a fixed-string pattern file (never on a command
  # line), against every file in the evidence dir. sheets_sa.json is the literal {} placeholder.
  local nsec=0
  if [[ -n $WORK && -d $WORK ]]; then
    for f in "$WORK"/site/secrets/* "$WORK"/restore-secrets/*; do
      [[ -f $f && ${f##*/} != sheets_sa.json ]] || continue
      nsec=$((nsec + 1))
      mapfile -t -O "${#hits[@]}" hits < <(grep -rlF -f "$f" -- "$EVID" || true)
    done
  fi
  log "secret grep: $nsec secrets, ${#hits[@]} files with a hit"
  put secret_grep.secrets "$nsec"
  put secret_grep.hits "${#hits[@]}"
  puts secret_grep.method "grep -rlF -f <secret file> over every file in the evidence dir, before summary.json is written"
  if [[ -n $WORK && -d $WORK ]]; then
    rm -rf -- "$WORK"
    log "work dir removed"
  fi

  for s in "${STEPS[@]}"; do [[ ${RESULT[$s]} != not_run ]] || puts "steps.$s.result" not_run; done
  python3 -I "$HERE/summary.py" "$DATA" "$EVID/summary.json" "${STEPS[@]}" || log "writing summary.json failed"
  log "summary: $EVID/summary.json"

  if [[ ${RESULT[preflight]} == fail ]]; then
    code=3
  elif ((rc == 130 || rc == 143)); then
    code=$rc
  else
    code=0
    for s in "${STEPS[@]}"; do [[ ${RESULT[$s]} != fail ]] || code=1; done
    ((${#hits[@]} == 0)) || code=1
  fi
  log "run: exit $code"
  rm -rf -- "$META"
  exec 1>&- 2>&-
  wait "$TEE_PID" 2> /dev/null
  exit "$code"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# ---------------------------------------------------------------------------------------------
# Main.

SHA=$(git -C "$REPO" rev-parse HEAD 2> /dev/null || echo unknown)
CLEAN=false
[[ $SHA == unknown || -n $(git -C "$REPO" status --porcelain 2> /dev/null) ]] || CLEAN=true
puts project "$PROJECT"
puts commit.sha "${SHA:0:8}"
put commit.clean "$CLEAN"
puts date "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
puts os "$(uname -srm) / $(. /etc/os-release 2> /dev/null && echo "$PRETTY_NAME")"
log "CR-210 PC-only end-to-end run: project $PROJECT, commit ${SHA:0:8} (clean tree: $CLEAN), repo $REPO"
log "os: $(uname -srm) / $(. /etc/os-release 2> /dev/null && echo "$PRETTY_NAME")"
guard "$PROJECT"
guard "$CORE_PORT"
others > "$META/before"
echo "-- docker ps names (other than $PROJECT) before the run:"
cat -- "$META/before"

step preflight || exit 3
for s in boot ui import wa_shadow wa_outbound backup_restore restart; do
  step "$s" || exit 1
done
exit 0
