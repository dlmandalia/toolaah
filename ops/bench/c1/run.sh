#!/usr/bin/env bash
# toolaah G7 C1 upload bench (U3.11, M35/M36): 04-lld/03-w3.md §3 row U3.11,
# 04-lld/00-bench-hooks.md §2, 04-lld/02-w2-standby.md §6.
#
#   bash ops/bench/c1/run.sh [--config <file>] [--config-only 1|2] [--out <dir>]
#
# Config 1 (normal, standby streaming): field saves while a 10 MB upload runs;
#   save p99 <= 300 ms (nearest-rank); commit-wait p99 from flush_lag.
# Config 2 (VPS outage): outage_cmd, then 3001 block, stay down, in-flight and
#   deadline 3006, no degrade to async, late COMMIT never DONE; restore_cmd and
#   gated recovery; link flap.
# Reads the primary only (SELECT / SHOW); changes no setting. The run log goes
# to stdout; <out>/summary.json is the only file written outside a temp dir.
# Config: key=value lines, # comments and blank lines. Parsed, never sourced.
# Keys and defaults: --help and ops/bench/c1/README.md.
#
# Exit codes: 0 pass, 1 a check failed or the run used fakes, 2 usage or
# config error (no summary.json written).
set -euo pipefail

SAVE_P99_MAX_MS=300
COMMIT_WAIT_FLAG_MS=50
CAUGHT_UP_LAG_MS=50
P99_MIN_N=1000
STAY_DOWN_PROBES=5
POLL_S=0.25
SAMPLE_S=0.5
DEADLINE_BUDGET_MS=1000
REQ_MAX_TIME_S=60
FALLBACK='chunks 32 KB or wider gap'
XLSX='application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'

KEYS=(base_url readyz_url save_method save_path save_body_file upload_path upload_file
  saves_min chunk_kb psql_bin pg_dsn standby_app_name outage_cmd restore_cmd
  recovery_timeout_s curl_bin docker_bin images)
declare -A DEFAULTS=(
  [save_method]=PATCH
  [upload_path]=/allotments/manual
  [upload_file]=''
  [saves_min]=1000
  [chunk_kb]=64
  [psql_bin]=psql
  [standby_app_name]=vps
  [outage_cmd]=''
  [restore_cmd]=''
  [recovery_timeout_s]=300
  [curl_bin]=curl
  [docker_bin]=docker
)
REQUIRED=(base_url readyz_url save_path save_body_file pg_dsn images)
NUMERIC=(saves_min chunk_kb recovery_timeout_s)

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

usage() {
  cat <<'EOF'
Usage: bash ops/bench/c1/run.sh [--config <file>] [--config-only 1|2] [--out <dir>]
       bash ops/bench/c1/run.sh --help

G7 C1 upload bench against a live stack. Config 1: field saves during a 10 MB
upload, save p99 <= 300 ms, commit-wait p99 (flag > 50 ms). Config 2: VPS
outage via outage_cmd: 3001 block, /readyz 503, no degrade, in-flight and
deadline 3006, late COMMIT never DONE, gated recovery via restore_cmd, flap.

  --config <file>     default $TOOLAAH_C1_CONF, then ops/bench/c1/bench.conf
  --config-only 1|2   run one config only (pass is then false)
  --out <dir>         default evidence/g7-c1; summary.json is written there

Config keys (key=value; # comments; parsed, never sourced):
  base_url            required  core base URL, e.g. http://127.0.0.1:8080/v1
  readyz_url          required  e.g. http://127.0.0.1:8080/v1/readyz
  save_method         default PATCH
  save_path           required  field save path under base_url, e.g. /trades/1
  save_body_file      required  JSON body of each save
  upload_path         default /allotments/manual
  upload_file         default none: a 10 MB file is generated in a temp dir
  saves_min           default 1000
  chunk_kb            default 64 (recorded only; the server paces chunks)
  psql_bin            default psql
  pg_dsn              required  primary DSN; read-only queries only
  standby_app_name    default vps
  outage_cmd          required for config 2; cuts the VPS standby off
  restore_cmd         required for config 2; undoes outage_cmd
  recovery_timeout_s  default 300
  curl_bin            default curl
  docker_bin          default docker
  images              required  image names, space separated, for image_digests

Commands run as words split on spaces, without a shell.
summary.json: source is "fakes" when any tool or command is a test fake,
else "live"; pass is true only for a live run where every check holds.
Exit codes: 0 pass, 1 a check failed or the run used fakes, 2 usage or config error.
EOF
}

# die <reason>: usage or config error; one line on stderr, exit 2.
die() {
  echo "c1: $1" >&2
  exit 2
}

# ---- arguments --------------------------------------------------------------
config=''
only=''
out="$here/../../../evidence/g7-c1"
while (($# > 0)); do
  case $1 in
    --help)
      usage
      exit 0
      ;;
    --config | --config-only | --out)
      (($# >= 2)) && [[ -n $2 ]] || die "$1 needs a value"
      case $1 in
        --config) config=$2 ;;
        --config-only) only=$2 ;;
        --out) out=$2 ;;
      esac
      shift 2
      ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
done
[[ -z $only || $only == 1 || $only == 2 ]] || die "--config-only must be 1 or 2"
if [[ -z $config ]]; then
  if [[ -n ${TOOLAAH_C1_CONF:-} ]]; then
    config=$TOOLAAH_C1_CONF
  elif [[ -f $here/bench.conf ]]; then
    config=$here/bench.conf
  else
    die "no config file: --config not given, TOOLAAH_C1_CONF unset and $here/bench.conf not found"
  fi
fi
[[ -f $config && -r $config ]] || die "config file not found or not readable: $config"

# ---- config (parsed line by line, never sourced) ----------------------------
declare -A cfg=()
lineno=0
while IFS= read -r line || [[ -n $line ]]; do
  lineno=$((lineno + 1))
  [[ $line =~ ^[[:space:]]*(#.*)?$ ]] && continue
  [[ $line =~ ^([a-z_]+)=(.*)$ ]] || die "$config:$lineno: not a key=value line"
  key=${BASH_REMATCH[1]}
  [[ " ${KEYS[*]} " == *" $key "* ]] || die "$config:$lineno: unknown key $key"
  [[ ! -v cfg[$key] ]] || die "$config:$lineno: duplicate key $key"
  cfg[$key]=${BASH_REMATCH[2]}
done <"$config"
for key in "${REQUIRED[@]}"; do
  [[ -n ${cfg[$key]:-} ]] || die "$config: missing required key $key"
done
for key in "${!DEFAULTS[@]}"; do
  [[ -v cfg[$key] ]] || cfg[$key]=${DEFAULTS[$key]}
done
for key in "${NUMERIC[@]}"; do
  [[ ${cfg[$key]} =~ ^[0-9]+$ ]] || die "$config: $key must be digits only"
  cfg[$key]=$((10#${cfg[$key]}))
done
[[ ${cfg[standby_app_name]} =~ ^[A-Za-z0-9_.-]+$ ]] || die "$config: standby_app_name has characters outside [A-Za-z0-9_.-]"
[[ ${cfg[save_method]} =~ ^[A-Z]+$ ]] || die "$config: save_method must be an HTTP method name"
[[ -r ${cfg[save_body_file]} ]] || die "$config: save_body_file not readable: ${cfg[save_body_file]}"
[[ -z ${cfg[upload_file]} || -r ${cfg[upload_file]} ]] || die "$config: upload_file not readable: ${cfg[upload_file]}"
if [[ $only != 1 ]]; then
  [[ -n ${cfg[outage_cmd]} ]] || die "$config: config 2 needs outage_cmd"
  [[ -n ${cfg[restore_cmd]} ]] || die "$config: config 2 needs restore_cmd"
fi
read -r -a outage_words <<<"${cfg[outage_cmd]}"
read -r -a restore_words <<<"${cfg[restore_cmd]}"
read -r -a images <<<"${cfg[images]}"
save_url=${cfg[base_url]}${cfg[save_path]}
upload_url=${cfg[base_url]}${cfg[upload_path]}
app=${cfg[standby_app_name]}

mkdir -p "$out" || die "cannot create --out dir: $out"
tmp=$(mktemp -d)
run_id="$(date -u +%Y%m%dT%H%M%SZ)-$$"
outage_started=0
seq_no=0
etag=''

log() { printf '%s\n' "$*"; }

# restore_link: run restore_cmd once for the outage in progress.
restore_link() {
  outage_started=0
  log "run: ${cfg[restore_cmd]}"
  "${restore_words[@]}" || log "restore_cmd exited non-zero"
}

cleanup() {
  local rc=$?
  if ((outage_started)); then
    log "c1: stopped mid-outage; running restore_cmd from the exit trap"
    restore_link || true
  fi
  local pids
  pids=$(jobs -p)
  [[ -z $pids ]] || kill $pids 2>/dev/null || true
  rm -rf "$tmp"
  exit "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# ---- tools --------------------------------------------------------------------

# is_fake <command>: the command resolves to a file marked toolaah-bench-fake.
is_fake() {
  local path
  path=$(command -v "$1" 2>/dev/null) || return 1
  [[ -f $path ]] && grep -qs 'toolaah-bench-fake' "$path"
}

now_ms() { date +%s%3N; }

# http <name> <method> <url> [curl args...]: sets HTTP_CODE, HTTP_MS and
# HTTP_RC (curl exit code); body in $tmp/<name>.body, headers in $tmp/<name>.hdr.
http() {
  local name=$1 method=$2 url=$3 res
  shift 3
  HTTP_RC=0
  res=$("${cfg[curl_bin]}" -sS --max-time "$REQ_MAX_TIME_S" -o "$tmp/$name.body" -D "$tmp/$name.hdr" \
    -w '%{http_code} %{time_total}' -X "$method" "$@" "$url" 2>>"$tmp/curl.err") || HTTP_RC=$?
  HTTP_CODE=${res%% *}
  [[ $HTTP_CODE =~ ^[0-9]{3}$ ]] || HTTP_CODE=000
  HTTP_MS=$(awk -v t="${res#* }" 'BEGIN { printf "%.1f", t * 1000 }')
}

# code_num <name>: the problem+json code_num of the last <name> response, if any.
code_num() {
  grep -oE '"code_num"[[:space:]]*:[[:space:]]*[0-9]+' "$tmp/$1.body" 2>/dev/null | grep -oE '[0-9]+$' | head -n 1 || true
}

read_etag() {
  local v
  v=$(grep -i '^etag:' "$tmp/$1.hdr" 2>/dev/null | tail -n 1 | cut -d: -f2- | tr -d '\r') || true
  v=${v# }
  [[ -z $v ]] || etag=$v
}

fetch_etag() {
  http etag GET "$save_url" -H 'X-Source: ui'
  read_etag etag
}

# save <name> [curl args...]: one field save with a fresh Idempotency-Key
# c1-<run>-<name>-<seq>. A 2xx moves the ETag on; a 412 re-reads it.
save() {
  local name=$1
  shift
  seq_no=$((seq_no + 1))
  local args=(-H "Idempotency-Key: c1-$run_id-$name-$seq_no" -H 'X-Source: ui' -H 'Content-Type: application/json')
  [[ -z $etag ]] || args+=(-H "If-Match: $etag")
  http "$name" "${cfg[save_method]}" "$save_url" "${args[@]}" "$@" --data-binary "@${cfg[save_body_file]}"
  if [[ $HTTP_CODE == 2?? ]]; then
    read_etag "$name"
  elif [[ $HTTP_CODE == 412 ]]; then
    fetch_etag
  fi
}

# refused <name>: the last <name> response is HTTP 503 with code 3001.
refused() { [[ $HTTP_CODE == 503 && $(code_num "$1") == 3001 ]]; }

readyz() {
  http readyz GET "${cfg[readyz_url]}"
  READY_CODE=$HTTP_CODE
}

# pg <sql>: one read-only query on the primary; unaligned, | separated.
pg() {
  "${cfg[psql_bin]}" -d "${cfg[pg_dsn]}" -tAXq -F '|' -v ON_ERROR_STOP=1 -c "$1" 2>>"$tmp/psql.err"
}

# repl_sample: REPL_STATE and REPL_LAG (ms) of the standby, from pg_stat_replication.
repl_sample() {
  local row
  row=$(pg "select state, coalesce(round(extract(epoch from flush_lag) * 1000)::bigint, 0) from pg_stat_replication where application_name = '$app' limit 1") || row=''
  REPL_STATE=absent
  REPL_LAG=''
  if [[ $row =~ ^([a-z]+)\|([0-9]+)$ ]]; then
    REPL_STATE=${BASH_REMATCH[1]}
    REPL_LAG=${BASH_REMATCH[2]}
  fi
}

# caught_up: the last sample shows streaming with flush lag <= 50 ms.
caught_up() { [[ $REPL_STATE == streaming && -n $REPL_LAG ]] && ((REPL_LAG <= CAUGHT_UP_LAG_MS)); }

sync_names() { pg 'show synchronous_standby_names' || echo '<query failed>'; }

# marker <var prefix>: <prefix>_id = max(outbox.id), <prefix>_ts = now() on the primary.
marker() {
  local row
  row=$(pg 'select coalesce(max(id), 0), now() from outbox') || row=''
  if [[ $row =~ ^([0-9]+)\|([0-9][0-9 :.+-]*)$ ]]; then
    printf -v "$1_id" '%s' "${BASH_REMATCH[1]}"
    printf -v "$1_ts" '%s' "${BASH_REMATCH[2]}"
  else
    printf -v "$1_id" '%s' ''
    printf -v "$1_ts" '%s' ''
  fi
}

# pct <file> <percent>: nearest-rank percentile (rank = ceil(p * n / 100)).
pct() {
  sort -n "$1" | awk -v p="$2" '{ a[NR] = $1 } END {
    if (NR == 0) { print "null"; exit }
    r = int((p * NR + 99) / 100); if (r < 1) r = 1
    print a[r] + 0 }'
}

# check <name> <true|false> [detail]: one check line in the log.
check() {
  if [[ $2 == true ]]; then log "check $1: PASS${3:+ ($3)}"; else log "check $1: FAIL${3:+ ($3)}"; fi
}

# ---- config 1 ---------------------------------------------------------------
c1_p50=null c1_p95=null c1_p99=null c1_n=null c1_indicative=false c1_upload_ok=false
c1_cw_p99=null c1_cw_flag=false c1_fallback=null c1_pass=false

# start_upload <k>: the k-th 10 MB upload, in the background.
start_upload() {
  local k=$1
  (
    http "upload$k" POST "$upload_url" -H "Idempotency-Key: c1-$run_id-upload-$k" -H 'X-Source: ui' \
      -H "Content-Type: $XLSX" --data-binary "@$upload_file"
    echo "$HTTP_CODE $HTTP_RC" >"$tmp/upload$k.res"
  ) &
  upload_pid=$!
}

# upload_done <k>: true when upload k ended with 2xx, curl exit 0 and a whole
# JSON body (the stored plan; a cut body means partial state).
upload_done() {
  local k=$1 code rc
  read -r code rc <"$tmp/upload$k.res" || return 1
  log "upload $k: HTTP $code, curl exit $rc"
  [[ $code == 2?? && $rc == 0 ]] || return 1
  python3 -I -c 'import json, sys; d = json.load(open(sys.argv[1])); sys.exit(0 if d else 1)' \
    "$tmp/upload$k.body" 2>/dev/null
}

config1() {
  log ''
  log "== config 1: normal (standby $app streaming), field saves during a 10 MB upload"
  readyz
  repl_sample
  if [[ $READY_CODE != 200 ]]; then
    log "pre-check: /readyz returned $READY_CODE, want 200"
    log 'config 1: FAIL'
    return
  fi
  if [[ $REPL_STATE != streaming ]]; then
    log "pre-check: standby $app is not streaming (state $REPL_STATE)"
    log 'config 1: FAIL'
    return
  fi
  log "pre-check: /readyz 200, standby $app streaming, flush lag ${REPL_LAG} ms"

  if [[ -n ${cfg[upload_file]} ]]; then
    upload_file=${cfg[upload_file]}
  else
    upload_file=$tmp/upload.xlsx
    head -c $((10 * 1024 * 1024)) /dev/urandom >"$upload_file"
    log "upload_file not set: generated $(wc -c <"$upload_file") bytes in a temp dir"
  fi
  fetch_etag

  # Commit-wait: flush_lag of the standby, sampled every SAMPLE_S seconds.
  : >"$tmp/lag.txt"
  (
    while :; do
      repl_sample
      [[ -z $REPL_LAG ]] || echo "$REPL_LAG" >>"$tmp/lag.txt"
      sleep "$SAMPLE_S"
    done
  ) &
  local sampler=$! k=1 attempts=0 errors=0 uploads_ok=true
  : >"$tmp/saves.txt"
  start_upload "$k"
  while ((attempts < cfg[saves_min])); do
    # Keep a 10 MB upload in flight for every save: start the next when one ends.
    if ! kill -0 "$upload_pid" 2>/dev/null; then
      wait "$upload_pid" || true
      upload_done "$k" || uploads_ok=false
      k=$((k + 1))
      start_upload "$k"
    fi
    save c1save
    attempts=$((attempts + 1))
    if [[ $HTTP_CODE == 2?? ]]; then
      echo "$HTTP_MS" >>"$tmp/saves.txt"
    else
      errors=$((errors + 1))
    fi
  done
  wait "$upload_pid" || true
  upload_done "$k" || uploads_ok=false
  kill "$sampler" 2>/dev/null || true
  wait "$sampler" 2>/dev/null || true

  c1_n=$(wc -l <"$tmp/saves.txt")
  c1_p50=$(pct "$tmp/saves.txt" 50)
  c1_p95=$(pct "$tmp/saves.txt" 95)
  c1_p99=$(pct "$tmp/saves.txt" 99)
  ((c1_n < P99_MIN_N)) && c1_indicative=true
  c1_upload_ok=$uploads_ok
  log "saves: $attempts sent, n = $c1_n 2xx, $errors not 2xx, during $k upload(s) of $(wc -c <"$upload_file") bytes"
  log "save p50 $c1_p50 ms, p95 $c1_p95 ms, p99 $c1_p99 ms (nearest-rank)$([[ $c1_indicative == true ]] && echo ", p99 indicative: n = $c1_n < $P99_MIN_N")"
  log "chunk_kb ${cfg[chunk_kb]} (recorded only; the server paces chunks)"

  local gate=false saves_ok=false cw_ok=false
  if [[ $c1_p99 != null ]] && awk -v v="$c1_p99" -v m="$SAVE_P99_MAX_MS" 'BEGIN { exit !(v <= m) }'; then
    gate=true
  fi
  check save_p99 "$gate" "p99 $c1_p99 ms, limit $SAVE_P99_MAX_MS ms"
  if [[ $gate == false && $c1_p99 != null ]]; then
    c1_fallback="\"$FALLBACK\""
    log "fallback (04-lld/03-w3.md §3): $FALLBACK; the bench changed no setting"
  fi
  ((errors == 0)) && saves_ok=true
  check saves_2xx "$saves_ok" "$errors of $attempts saves not 2xx"
  check upload_complete "$uploads_ok" "$k upload(s)"

  if [[ -s $tmp/lag.txt ]]; then
    cw_ok=true
    c1_cw_p99=$(pct "$tmp/lag.txt" 99)
    log "commit-wait (flush_lag of $app, VPS RTT + fsync): p99 $c1_cw_p99 ms over $(wc -l <"$tmp/lag.txt") samples"
    if ((c1_cw_p99 > COMMIT_WAIT_FLAG_MS)); then
      c1_cw_flag=true
      log "FLAG Lakshmana: commit-wait p99 $c1_cw_p99 ms > $COMMIT_WAIT_FLAG_MS ms"
    fi
  fi
  check commit_wait_sampled "$cw_ok"

  if [[ $gate == true && $saves_ok == true && $uploads_ok == true && $cw_ok == true ]]; then
    c1_pass=true
    log 'config 1: PASS'
  else
    log 'config 1: FAIL'
  fi
}

# ---- config 2 ---------------------------------------------------------------
c2_block=false c2_readyz=false c2_no_degrade=false c2_stay_down=false c2_flap=false
c2_inflight=false c2_deadline=false c2_late=false c2_gated=false c2_rec_ms=null c2_pass=false

cut_link() {
  outage_started=1
  log "run: ${cfg[outage_cmd]}"
  "${outage_words[@]}" || log 'outage_cmd exited non-zero'
}

# probe <label>: one save and one /readyz while the link is out. Sets
# PROBE_3001 (save refused with 3001), PROBE_503 (/readyz 503) and PROBE_2XX.
probe() {
  save "$1"
  PROBE_2XX=false
  [[ $HTTP_CODE == 2?? ]] && PROBE_2XX=true
  PROBE_3001=false
  refused "$1" && PROBE_3001=true
  local s=$HTTP_CODE c
  c=$(code_num "$1")
  readyz
  PROBE_503=false
  [[ $READY_CODE == 503 ]] && PROBE_503=true
  log "probe $1: save HTTP $s code ${c:-none}, /readyz $READY_CODE"
}

# recover <label>: run restore_cmd and poll every POLL_S. Before a sample shows
# streaming with flush lag <= 50 ms, saves must get 3001 and /readyz 503.
# Ends at the first /readyz 200 plus a 2xx save. Sets REC_GATED, REC_MS
# (restore to first /readyz 200) and the m1 marker at the first /readyz 200.
recover() {
  local label=$1 t0 deadline seen=0 ready_ms='' wrote=0 bad=''
  restore_link
  t0=$(now_ms)
  deadline=$((t0 + cfg[recovery_timeout_s] * 1000))
  while :; do
    repl_sample
    caught_up && seen=1
    readyz
    if [[ $READY_CODE == 200 ]]; then
      ((seen)) || bad=${bad:-"/readyz 200 before streaming with flush lag <= $CAUGHT_UP_LAG_MS ms"}
      if [[ -z $ready_ms ]]; then
        ready_ms=$(($(now_ms) - t0))
        [[ $label != recovery ]] || marker m1
      fi
    elif ((!seen)) && [[ $READY_CODE != 503 ]]; then
      bad=${bad:-"/readyz $READY_CODE while catching up"}
    fi
    save "$label"
    if [[ $HTTP_CODE == 2?? ]]; then
      ((seen)) || bad=${bad:-"save $HTTP_CODE before streaming with flush lag <= $CAUGHT_UP_LAG_MS ms"}
      wrote=1
    elif ((!seen)) && ! refused "$label"; then
      bad=${bad:-"save HTTP $HTTP_CODE code $(code_num "$label") while catching up, want 503 / 3001"}
    fi
    [[ -n $ready_ms ]] && ((wrote)) && break
    if (($(now_ms) >= deadline)); then
      bad=${bad:-"not ready within ${cfg[recovery_timeout_s]} s"}
      ready_ms=''
      break
    fi
    sleep "$POLL_S"
  done
  log "$label: state $REPL_STATE, flush lag ${REPL_LAG:-none} ms; ready after ${ready_ms:-never} ms${bad:+; $bad}"
  REC_MS=${ready_ms:-null}
  REC_GATED=false
  if [[ -z $bad ]]; then REC_GATED=true; fi
}

config2() {
  log ''
  log "== config 2: VPS outage (standby $app)"
  readyz
  repl_sample
  if [[ $READY_CODE != 200 || $REPL_STATE != streaming ]]; then
    log "pre-check: /readyz $READY_CODE, standby $app $REPL_STATE; want 200 and streaming"
    log 'config 2: FAIL'
    return
  fi
  local sync_before sync_during sync_after
  sync_before=$(sync_names)
  log "pre-check: /readyz 200, standby $app streaming; synchronous_standby_names '$sync_before'"
  fetch_etag

  # In-flight COMMIT and client deadline: both saves start, then the link is cut.
  marker m0
  local k_inflight="c1-$run_id-inflight-$((seq_no + 1))" k_deadline="c1-$run_id-deadline-$((seq_no + 1))"
  (
    save inflight
    echo "$HTTP_CODE $(code_num inflight)" >"$tmp/inflight.res"
  ) &
  local p_inflight=$!
  (
    save deadline -H "X-Budget-Ms: $DEADLINE_BUDGET_MS"
    echo "$HTTP_CODE $(code_num deadline)" >"$tmp/deadline.res"
  ) &
  local p_deadline=$!
  cut_link
  wait "$p_inflight" || true
  wait "$p_deadline" || true
  local code num
  read -r code num <"$tmp/inflight.res" || true
  [[ $code == 503 && $num == 3006 ]] && c2_inflight=true
  check inflight_3006 "$c2_inflight" "in-flight save: HTTP ${code:-none} code ${num:-none}"
  read -r code num <"$tmp/deadline.res" || true
  [[ $code == 503 && $num == 3006 ]] && c2_deadline=true
  check deadline_3006 "$c2_deadline" "save with X-Budget-Ms $DEADLINE_BUDGET_MS: HTTP ${code:-none} code ${num:-none}"

  # Block (from streaming), then stay down for STAY_DOWN_PROBES probes.
  local writes_2xx=0 i down_ok=true down_503=true
  probe block
  [[ $PROBE_2XX == true ]] && writes_2xx=$((writes_2xx + 1))
  local block_ok=$PROBE_3001 block_503=$PROBE_503
  for ((i = 1; i <= STAY_DOWN_PROBES; i++)); do
    sleep "$POLL_S"
    probe stay_down
    [[ $PROBE_2XX == true ]] && writes_2xx=$((writes_2xx + 1))
    [[ $PROBE_3001 == true ]] || down_ok=false
    [[ $PROBE_503 == true ]] || down_503=false
  done
  ((writes_2xx == 0)) || block_ok=false
  c2_block=$block_ok
  [[ $block_503 == true && $down_503 == true ]] && c2_readyz=true
  [[ $block_ok == true && $down_ok == true && $c2_readyz == true ]] && c2_stay_down=true
  check block_3001 "$c2_block" "$writes_2xx writes 2xx during the outage"
  check readyz_503_during_outage "$c2_readyz"
  check stay_down "$c2_stay_down" "$((STAY_DOWN_PROBES + 1)) probes"
  sync_during=$(sync_names)

  # Recovery: refused while catching up, ready only once caught up.
  recover recovery
  c2_gated=$REC_GATED
  c2_rec_ms=$REC_MS
  check recovery_gated "$c2_gated" "restore to ready ${c2_rec_ms} ms"
  sync_after=$(sync_names)

  # Late COMMIT: no msg_claim or outbox row of the two requests, or created
  # between the markers (writes are refused in between), is DONE.
  [[ -n ${m1_id:-} ]] || marker m1
  local done_rows=''
  if [[ -n $m0_id && -n $m1_id ]]; then
    done_rows=$(pg "select (select count(*) from outbox where state = 'DONE' and id > $m0_id and id <= $m1_id) + (select count(*) from msg_claim where state = 'DONE' and (key in ('$k_inflight', '$k_deadline') or (updated_at > '$m0_ts' and updated_at <= '$m1_ts')))") || done_rows=''
  fi
  [[ $done_rows == 0 ]] && c2_late=true
  check late_commit_not_done "$c2_late" "DONE rows: ${done_rows:-query failed}"

  [[ -n $sync_before && $sync_before != '<query failed>' && $sync_during == "$sync_before" && $sync_after == "$sync_before" ]] && c2_no_degrade=true
  check no_degrade "$c2_no_degrade" "synchronous_standby_names during '$sync_during', after '$sync_after'"

  # Link flap: cut and restore back to back.
  local flap_ok=false
  cut_link
  probe flap
  [[ $PROBE_3001 == true && $PROBE_503 == true ]] && flap_ok=true
  recover flap_recovery
  [[ $flap_ok == true && $REC_GATED == true ]] && c2_flap=true
  check flap "$c2_flap"

  if [[ $c2_block == true && $c2_readyz == true && $c2_no_degrade == true && $c2_stay_down == true &&
    $c2_flap == true && $c2_inflight == true && $c2_deadline == true && $c2_late == true &&
    $c2_gated == true ]]; then
    c2_pass=true
    log 'config 2: PASS'
  else
    log 'config 2: FAIL'
  fi
}

# ---- run --------------------------------------------------------------------
origin=live
for c in "${cfg[curl_bin]}" "${cfg[psql_bin]}" "${cfg[docker_bin]}" "${outage_words[0]:-}" "${restore_words[0]:-}"; do
  [[ -n $c ]] && is_fake "$c" && origin=fakes
done
commit=$(git -C "$here" rev-parse HEAD 2>/dev/null) || commit=''

log "c1: start $(date -u +%Y-%m-%dT%H:%M:%SZ)"
log "c1: config $config; commit ${commit:-unknown}; tools are $origin"
log "c1: saves ${cfg[save_method]} $save_url; upload POST $upload_url; /readyz ${cfg[readyz_url]}"

digests_ok=true
digests=()
for img in "${images[@]}"; do
  if id=$("${cfg[docker_bin]}" image inspect --format '{{.Id}}' "$img" 2>/dev/null) && [[ $id =~ ^sha256:[0-9a-f]{64}$ ]]; then
    digests+=("$img@$id")
    log "image $img@$id"
  else
    digests_ok=false
    log "image $img: docker image inspect failed"
  fi
done

[[ $only == 2 ]] || config1
[[ $only == 1 ]] || config2

pass=false
if [[ $origin == live && $c1_pass == true && $c2_pass == true && $digests_ok == true && -n $commit ]]; then
  pass=true
fi

digests_json=''
for d in "${digests[@]}"; do
  digests_json+="${digests_json:+, }\"$d\""
done
cat >"$tmp/summary.json" <<EOF
{
  "unit": "U3.11",
  "commit": "$commit",
  "image_digests": [$digests_json],
  "source": "$origin",
  "pass": $pass,
  "numbers": {
    "config1": {
      "save_p50_ms": $c1_p50,
      "save_p95_ms": $c1_p95,
      "save_p99_ms": $c1_p99,
      "n": $c1_n,
      "indicative": $c1_indicative,
      "upload_ok": $c1_upload_ok,
      "chunk_kb": ${cfg[chunk_kb]},
      "commit_wait_p99_ms": $c1_cw_p99,
      "commit_wait_flag": $c1_cw_flag,
      "fallback": $c1_fallback
    },
    "config2": {
      "block_3001": $c2_block,
      "readyz_503_during_outage": $c2_readyz,
      "no_degrade": $c2_no_degrade,
      "stay_down": $c2_stay_down,
      "flap": $c2_flap,
      "inflight_3006": $c2_inflight,
      "deadline_3006": $c2_deadline,
      "late_commit_not_done": $c2_late,
      "recovery_gated": $c2_gated,
      "recovery_ms": $c2_rec_ms
    }
  }
}
EOF
mv "$tmp/summary.json" "$out/summary.json"

log ''
log "c1: summary $out/summary.json"
if [[ $pass == true ]]; then
  log 'c1: pass: true'
  exit 0
fi
[[ $origin == live ]] || log 'c1: pass: false (tools are test fakes; only a live run can pass)'
[[ $origin != live ]] || log 'c1: pass: false'
exit 1
