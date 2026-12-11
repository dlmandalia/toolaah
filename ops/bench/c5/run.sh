#!/usr/bin/env bash
# toolaah G7 C5 hook runner (U3.15, M35/M36): 04-lld/03-w3.md §3 row U3.15,
# 04-lld/00-bench-hooks.md §2-3.
#
#   bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] [--hook <name>]... [--allow-paid]
#   bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] fsync-arm|fsync-verify
#
# Hooks: H-CLI (cloud provider p95 via the ai-adapter /extract), H-QWEN (local
# model p95 and llama-server flags), H-TS (tailnet path, RTT, UDP 41641, VPS
# WAL fsync under load and a 10 MB upload, per host), H-FSYNC (power-pull
# rounds on the primary PC, armed and verified by a person) and H-WSL
# (.wslconfig memory, sleep off). Each gets PASS, FAIL or NOT-RUN with a
# reason in <out>/summary.json. Reads only, except the H-FSYNC bench table in
# fsync_dsn and the round files in fsync_state_dir. Never cuts power and never
# changes a host, model, Postgres or Tailscale setting.
# Config: key=value lines, # comments and blank lines. Parsed, never sourced.
# Keys and defaults: --help and ops/bench/c5/README.md.
#
# Exit codes: 0 the selected hooks ran (whatever their gates), 1 fsync-arm or
# fsync-verify refused or failed, 2 usage or config error (no summary.json).
set -euo pipefail

N_MIN=100
FSYNC_ROUNDS_FLOOR=10
CLI_MAX_TIME_S=30
QWEN_MAX_TIME_S=120
ALL_HOOKS=(cli qwen ts fsync wsl)

KEYS=(curl_bin docker_bin psql_bin tailscale_bin powercfg_bin images
  adapter_url cli_providers cli_request_file cli_n
  qwen_url qwen_request_file qwen_n qwen_container physical_cores
  ts_peers ts_ping_n ts_load_cmd ts_upload_cmd pg_dsn standby_app_name
  fsync_dsn fsync_state_dir fsync_workers fsync_rounds_min
  wslconfig_path wsl_memory_min_gb proc_version_file)
declare -A DEFAULTS=(
  [curl_bin]=curl
  [docker_bin]=docker
  [psql_bin]=psql
  [tailscale_bin]=tailscale
  [powercfg_bin]=powercfg.exe
  [images]=''
  [adapter_url]=''
  [cli_providers]=openai:gpt-6-luna,claude:haiku
  [cli_request_file]=''
  [cli_n]=100
  [qwen_url]=''
  [qwen_request_file]=''
  [qwen_n]=100
  [qwen_container]=toolaah-qwen
  [physical_cores]=''
  [ts_peers]=vps,wa-vm
  [ts_ping_n]=1000
  [ts_load_cmd]=''
  [ts_upload_cmd]=''
  [pg_dsn]=''
  [standby_app_name]=vps
  [fsync_dsn]=''
  [fsync_state_dir]=''
  [fsync_workers]=4
  [fsync_rounds_min]=10
  [wslconfig_path]=''
  [wsl_memory_min_gb]=20
  [proc_version_file]=/proc/version
)
NUMERIC=(cli_n qwen_n ts_ping_n fsync_workers fsync_rounds_min wsl_memory_min_gb)

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../../.." && pwd)

usage() {
  cat <<'EOF'
Usage: bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] [--hook <name>]... [--allow-paid]
       bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] fsync-arm
       bash ops/bench/c5/run.sh [--config <file>] [--out <dir>] fsync-verify
       bash ops/bench/c5/run.sh --help

G7 C5 hooks. Each hook gets PASS, FAIL or NOT-RUN with a reason:
  cli    H-CLI   n >= 100 /extract calls per provider (one-step chain), p95 reported
  qwen   H-QWEN  n >= 100 llama-server completions, p95 <= 10 s; --threads =
                 physical cores - 2, --mlock, warm-up on
  ts     H-TS    under ts_load_cmd and ts_upload_cmd: tailscale ping direct (DERP =
                 FAIL + ALERT), RTT p99 <= 40 ms, UDP 41641, VPS WAL fsync p99 <= 10 ms;
                 one result per host (linux, windows); PASS needs both
  fsync  H-FSYNC >= 10 verified power-pull rounds, 0 acked txns missing
  wsl    H-WSL   .wslconfig [wsl2] memory >= 20 GB, sleep off (AC index 0)

  --config <file>   default $TOOLAAH_C5_CONF, then ops/bench/c5/bench.conf
  --out <dir>       default evidence/g7-c5; summary.json is written there
  --hook <name>     run only these hooks (repeatable); the others keep their
                    last result in <out>/summary.json, else NOT-RUN "not selected"
  --allow-paid      allow paid provider calls (H-CLI); without it H-CLI is NOT-RUN

Subcommands (H-FSYNC power-pull drill, primary PC only; a person pulls the power):
  fsync-arm         record fsync settings, start the insert workload, print the
                    PULL THE POWER NOW prompt; runs until the power goes
  fsync-verify      after the restart: count acked ids missing from the DB for
                    the armed round and append it to rounds.jsonl

Config keys (key=value; # comments; parsed, never sourced):
  curl_bin            default curl
  docker_bin          default docker
  psql_bin            default psql
  tailscale_bin       default tailscale (Windows host: tailscale.exe via WSL interop)
  powercfg_bin        default powercfg.exe
  images              default none; image names, space separated, for image_digests
  adapter_url         H-CLI, required  ai-adapter base, e.g. http://127.0.0.1:8090/v1
  cli_providers       default openai:gpt-6-luna,claude:haiku
  cli_request_file    H-CLI, required  /extract body without chain, claim_key, attempt_id
  cli_n               default 100
  qwen_url            H-QWEN, required  llama-server base, e.g. http://127.0.0.1:18091
  qwen_request_file   H-QWEN, required  /completion body (n_predict 128)
  qwen_n              default 100
  qwen_container      default toolaah-qwen
  physical_cores      default from lscpu: cores per socket x sockets
  ts_peers            default vps,wa-vm
  ts_ping_n           default 1000
  ts_load_cmd         H-TS, required  load command, run in the background
  ts_upload_cmd       H-TS, required  command that uploads 10 MB, run in the background
  pg_dsn              H-TS, required  primary DSN; read-only queries only
  standby_app_name    default vps
  fsync_dsn           H-FSYNC, required  scratch database on the primary
  fsync_state_dir     default <out>/fsync
  fsync_workers       default 4
  fsync_rounds_min    default 10; values below 10 are refused
  wslconfig_path      default %USERPROFILE%\.wslconfig via cmd.exe and wslpath
  wsl_memory_min_gb   default 20
  proc_version_file   default /proc/version (WSL detection; a test seam)

A hook whose required keys are missing is NOT-RUN "missing config: <key>".
Commands run as words split on spaces, without a shell.
summary.json: per hook result (PASS|FAIL|NOT-RUN), reason and source (live, or
fakes when a tool is a test fake). pass is true only when every hook is PASS
from a live run, or FAIL with an open defects/D-57x.md that names it.
Exit codes: 0 the selected hooks ran, 1 fsync-arm/fsync-verify refused or
failed, 2 usage or config error (no summary.json).
EOF
}

# die <reason>: usage or config error; one line on stderr, exit 2.
die() {
  echo "c5: $1" >&2
  exit 2
}

# refuse <reason>: fsync-arm / fsync-verify refused; one line on stderr, exit 1.
refuse() {
  echo "c5: $1" >&2
  exit 1
}

# ---- arguments --------------------------------------------------------------
config=''
out="$repo/evidence/g7-c5"
sub=''
allow_paid=false
hooks=()
while (($# > 0)); do
  case $1 in
    --help)
      usage
      exit 0
      ;;
    --allow-paid)
      allow_paid=true
      shift
      ;;
    --config | --out | --hook)
      (($# >= 2)) && [[ -n $2 ]] || die "$1 needs a value"
      case $1 in
        --config) config=$2 ;;
        --out) out=$2 ;;
        --hook)
          [[ " ${ALL_HOOKS[*]} " == *" $2 "* ]] || die "unknown hook: $2 (cli, qwen, ts, fsync, wsl)"
          hooks+=("$2")
          ;;
      esac
      shift 2
      ;;
    fsync-arm | fsync-verify)
      [[ -z $sub ]] || die "one subcommand only"
      sub=$1
      shift
      ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
done
[[ -z $sub || ${#hooks[@]} -eq 0 ]] || die "--hook does not apply to $sub"
((${#hooks[@]} > 0)) || hooks=("${ALL_HOOKS[@]}")
if [[ -z $config ]]; then
  if [[ -n ${TOOLAAH_C5_CONF:-} ]]; then
    config=$TOOLAAH_C5_CONF
  elif [[ -f $here/bench.conf ]]; then
    config=$here/bench.conf
  else
    die "no config file: --config not given, TOOLAAH_C5_CONF unset and $here/bench.conf not found"
  fi
fi
[[ -f $config && -r $config ]] || die "config file not found or not readable: $config"

# ---- config (parsed line by line, never sourced) ----------------------------
declare -A cfg=()
lineno=0
while IFS= read -r line || [[ -n $line ]]; do
  lineno=$((lineno + 1))
  line=${line%$'\r'}
  [[ $line =~ ^[[:space:]]*(#.*)?$ ]] && continue
  [[ $line =~ ^([a-z_]+)=(.*)$ ]] || die "$config:$lineno: not a key=value line"
  key=${BASH_REMATCH[1]}
  [[ " ${KEYS[*]} " == *" $key "* ]] || die "$config:$lineno: unknown key $key"
  [[ ! -v cfg[$key] ]] || die "$config:$lineno: duplicate key $key"
  cfg[$key]=${BASH_REMATCH[2]}
done <"$config"
for key in "${!DEFAULTS[@]}"; do
  [[ -n ${cfg[$key]:-} ]] || cfg[$key]=${DEFAULTS[$key]}
done
for key in "${NUMERIC[@]}"; do
  [[ ${cfg[$key]} =~ ^[0-9]+$ ]] || die "$config: $key must be digits only"
  cfg[$key]=$((10#${cfg[$key]}))
done
[[ -z ${cfg[physical_cores]} || ${cfg[physical_cores]} =~ ^[0-9]+$ ]] || die "$config: physical_cores must be digits only"
((cfg[fsync_rounds_min] >= FSYNC_ROUNDS_FLOOR)) || die "$config: fsync_rounds_min must be >= $FSYNC_ROUNDS_FLOOR (04-lld/03-w3.md §3)"
((cfg[fsync_workers] >= 1)) || die "$config: fsync_workers must be >= 1"
[[ ${cfg[standby_app_name]} =~ ^[A-Za-z0-9_.-]+$ ]] || die "$config: standby_app_name has characters outside [A-Za-z0-9_.-]"
[[ ${cfg[ts_peers]} =~ ^[A-Za-z0-9_.,-]+$ ]] || die "$config: ts_peers has characters outside [A-Za-z0-9_.,-]"
[[ -n ${cfg[fsync_state_dir]} ]] || cfg[fsync_state_dir]=$out/fsync
read -r -a load_words <<<"${cfg[ts_load_cmd]}"
read -r -a upload_words <<<"${cfg[ts_upload_cmd]}"
read -r -a images <<<"${cfg[images]}"
state=${cfg[fsync_state_dir]}

mkdir -p "$out" || die "cannot create --out dir: $out"
tmp=$(mktemp -d)
run_id="$(date -u +%Y%m%dT%H%M%SZ)-$$"

log() { printf '%s\n' "$*"; }

cleanup() {
  local rc=$? pids
  pids=$(jobs -p)
  [[ -z $pids ]] || kill $pids 2>/dev/null || true
  rm -rf "$tmp"
  exit "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# ---- helpers ------------------------------------------------------------------

py() { python3 -I "$here/c5.py" "$@"; }

# is_fake <command>: the command resolves to a file marked toolaah-bench-fake.
is_fake() {
  local path
  path=$(command -v "$1" 2>/dev/null) || return 1
  [[ -f $path ]] && grep -qs 'toolaah-bench-fake' "$path"
}

# source_of <command>...: fakes when any command is a test fake, else live.
source_of() {
  local c
  for c in "$@"; do
    [[ -n $c ]] && is_fake "$c" && echo fakes && return
  done
  echo live
}

# pg <dsn> <sql>: one statement; unaligned, tuples only, | separated.
pg() {
  "${cfg[psql_bin]}" -d "$1" -tAXq -F '|' -v ON_ERROR_STOP=1 -c "$2" 2>>"$tmp/psql.err"
}

# is_wsl: WSL kernel or WSL_DISTRO_NAME set.
is_wsl() {
  grep -qis microsoft "${cfg[proc_version_file]}" || [[ -n ${WSL_DISTRO_NAME:-} ]]
}

# notrun <hook> <reason> <source> [key=<json>]...
notrun() {
  local hook=$1 reason=$2 src=$3
  shift 3
  py notrun "$tmp/hooks/$hook.json" "$hook" "$reason" "$src" "$@"
  log "$hook: NOT-RUN $reason"
}

# need <hook> <source> <key>... [-- key=<json>...]: NOT-RUN on the first empty key.
need() {
  local hook=$1 src=$2 k
  shift 2
  local extra=()
  for k in "$@"; do
    [[ $k == *=* ]] && extra+=("$k")
  done
  for k in "$@"; do
    [[ $k == *=* ]] && continue
    if [[ -z ${cfg[$k]} ]]; then
      notrun "$hook" "missing config: $k" "$src" "${extra[@]}"
      return 1
    fi
  done
}

# ---- H-CLI ------------------------------------------------------------------
hook_cli() {
  log ''
  log '== H-CLI: cloud providers via ai-adapter POST /extract (one-step chain)'
  local src
  src=$(source_of "${cfg[curl_bin]}")
  if [[ $allow_paid != true ]]; then
    notrun cli 'paid provider calls not enabled (--allow-paid)' "$src"
    return
  fi
  need cli "$src" adapter_url cli_request_file allow_paid=true || return 0
  [[ -r ${cfg[cli_request_file]} ]] || {
    notrun cli "cli_request_file not readable: ${cfg[cli_request_file]}" "$src" allow_paid=true
    return
  }
  local providers p idx=0 i res rc code args=()
  IFS=, read -r -a providers <<<"${cfg[cli_providers]}"
  for p in "${providers[@]}"; do
    idx=$((idx + 1))
    local d="$tmp/cli/$idx"
    mkdir -p "$d"
    : >"$d/calls.tsv"
    py cli-bodies "${cfg[cli_request_file]}" "$p" "${cfg[cli_n]}" "$d" "$run_id" "p$idx"
    log "H-CLI $p: ${cfg[cli_n]} calls to ${cfg[adapter_url]}/extract"
    for ((i = 1; i <= cfg[cli_n]; i++)); do
      rc=0
      res=$("${cfg[curl_bin]}" -sS --max-time "$CLI_MAX_TIME_S" -o "$d/resp-$i.json" -w '%{http_code} %{time_total}' \
        -X POST -H 'Content-Type: application/json' --data-binary "@$d/body-$i.json" \
        "${cfg[adapter_url]}/extract" 2>>"$tmp/curl.err") || rc=$?
      code=${res%% *}
      [[ $code =~ ^[0-9]{3}$ ]] || code=000
      printf '%s %s %s %s\n' "$i" "$code" "$rc" "$d/resp-$i.json" >>"$d/calls.tsv"
      if [[ $rc == 6 || $rc == 7 ]]; then
        log "H-CLI $p: adapter unreachable (curl exit $rc); stopping this provider"
        break
      fi
    done
    args+=("$p" "$d/calls.tsv")
  done
  py cli "$tmp/hooks/cli.json" "$src" "${args[@]}"
}

# ---- H-QWEN -----------------------------------------------------------------

# detect_cores: physical cores from lscpu (cores per socket x sockets).
detect_cores() {
  local info cps sockets
  info=$(lscpu 2>/dev/null) || return 1
  cps=$(sed -nE 's/^Core\(s\) per socket:[[:space:]]*([0-9]+).*/\1/p' <<<"$info")
  sockets=$(sed -nE 's/^Socket\(s\):[[:space:]]*([0-9]+).*/\1/p' <<<"$info")
  [[ $cps =~ ^[0-9]+$ && $sockets =~ ^[0-9]+$ ]] || return 1
  echo $((cps * sockets))
}

hook_qwen() {
  log ''
  log '== H-QWEN: local model (llama-server) latency and flags'
  local src cores
  src=$(source_of "${cfg[curl_bin]}" "${cfg[docker_bin]}")
  need qwen "$src" qwen_url qwen_request_file || return 0
  [[ -r ${cfg[qwen_request_file]} ]] || {
    notrun qwen "qwen_request_file not readable: ${cfg[qwen_request_file]}" "$src"
    return
  }
  cores=${cfg[physical_cores]}
  if [[ -z $cores ]]; then
    [[ $src == fakes ]] || src=$(source_of lscpu)
    if ! cores=$(detect_cores); then
      notrun qwen 'missing config: physical_cores' "$src"
      return
    fi
    log "H-QWEN: physical cores $cores (lscpu)"
  fi
  "${cfg[docker_bin]}" inspect "${cfg[qwen_container]}" >"$tmp/qwen-inspect.json" 2>>"$tmp/docker.err" || : >"$tmp/qwen-inspect.json"
  : >"$tmp/qwen.txt"
  local i res rc calls=0
  log "H-QWEN: ${cfg[qwen_n]} sequential completions to ${cfg[qwen_url]}/completion"
  for ((i = 1; i <= cfg[qwen_n]; i++)); do
    rc=0
    res=$("${cfg[curl_bin]}" -sS --max-time "$QWEN_MAX_TIME_S" -o "$tmp/qwen-resp.json" -w '%{http_code} %{time_total}' \
      -X POST -H 'Content-Type: application/json' --data-binary "@${cfg[qwen_request_file]}" \
      "${cfg[qwen_url]}/completion" 2>>"$tmp/curl.err") || rc=$?
    ((rc == 0)) || res="000 0"
    calls=$((calls + 1))
    printf '%s\n' "$res" >>"$tmp/qwen.txt"
    if [[ $rc == 6 || $rc == 7 ]]; then
      log "H-QWEN: llama-server unreachable (curl exit $rc); stopping"
      break
    fi
  done
  py qwen "$tmp/hooks/qwen.json" "$src" "$tmp/qwen.txt" "$calls" "$tmp/qwen-inspect.json" "${cfg[qwen_container]}" "$cores"
}

# ---- H-TS -------------------------------------------------------------------

# wal_sample: one standby fsync sample in ms (flush_lag - write_lag), or "missing".
wal_sample() {
  local v
  v=$(pg "${cfg[pg_dsn]}" "select round((extract(epoch from coalesce(flush_lag, interval '0') - coalesce(write_lag, interval '0')) * 1000)::numeric, 3) from pg_stat_replication where application_name = '${cfg[standby_app_name]}' limit 1") || v=''
  if [[ $v =~ ^-?[0-9]+(\.[0-9]+)?$ ]]; then echo "$v"; else echo missing; fi
}

# ts_phase <phase> <command words...>: run the command in the background and
# ping, netcheck and sample the standby while it runs.
ts_phase() {
  local phase=$1 d="$tmp/ts/$1" peers peer cmd_pid sampler
  shift
  mkdir -p "$d"
  IFS=, read -r -a peers <<<"${cfg[ts_peers]}"
  log "H-TS $phase: start $*"
  "$@" >"$d/cmd.out" 2>&1 &
  cmd_pid=$!
  : >"$d/wal.txt"
  (
    while :; do
      wal_sample >>"$d/wal.txt"
      sleep 1
    done
  ) &
  sampler=$!
  for peer in "${peers[@]}"; do
    log "H-TS $phase: ${cfg[tailscale_bin]} ping --until-direct=false --c ${cfg[ts_ping_n]} $peer"
    "${cfg[tailscale_bin]}" ping --until-direct=false --c "${cfg[ts_ping_n]}" "$peer" >"$d/ping-$peer.out" 2>&1 || true
  done
  "${cfg[tailscale_bin]}" netcheck >"$d/netcheck.out" 2>&1 || true
  kill "$sampler" 2>/dev/null || true
  wait "$sampler" 2>/dev/null || true
  wal_sample >>"$d/wal.txt"
  if kill -0 "$cmd_pid" 2>/dev/null; then
    kill -TERM "$cmd_pid" 2>/dev/null || true
    log "H-TS $phase: stopped the command"
  else
    log "H-TS $phase: the command had already ended (see the load/upload output)"
  fi
  wait "$cmd_pid" 2>/dev/null || true
}

hook_ts() {
  log ''
  local host=linux src
  is_wsl && host=windows
  log "== H-TS: tailnet path and VPS WAL fsync under load and a 10 MB upload (host $host)"
  src=$(source_of "${cfg[tailscale_bin]}" "${cfg[psql_bin]}" "${load_words[0]:-}" "${upload_words[0]:-}")
  need ts "$src" pg_dsn "host=\"$host\"" || return 0
  if ((${#load_words[@]} == 0 || ${#upload_words[@]} == 0)); then
    notrun ts 'load/upload command not configured' "$src" "host=\"$host\""
    return
  fi
  ts_phase load "${load_words[@]}"
  ts_phase upload "${upload_words[@]}"
  py ts "$tmp/hooks/ts.json" "$host" "$src" "${cfg[ts_peers]}" "$tmp/ts"
}

# ---- H-FSYNC ----------------------------------------------------------------
hook_fsync() {
  log ''
  log "== H-FSYNC: power-pull rounds in $state"
  local src
  src=$(source_of "${cfg[psql_bin]}")
  need fsync "$src" fsync_dsn || return 0
  py fsync "$tmp/hooks/fsync.json" "$state" "${cfg[fsync_rounds_min]}" "$src"
}

# next_round: 1 + the highest round in rounds.jsonl.
next_round() {
  local last
  last=$(grep -oE '"round": *[0-9]+' "$state/rounds.jsonl" 2>/dev/null | grep -oE '[0-9]+$' | sort -n | tail -n 1) || true
  echo $((${last:-0} + 1))
}

# fsync_line <file> <text>: append one line and fsync the file.
fsync_line() {
  printf '%s\n' "$2" | dd of="$1" conv=notrunc,fsync oflag=append status=none
}

# fsync_worker <round> <worker> <acked file>: one INSERT per transaction; the
# id is appended (fsynced) only after COMMIT returned.
fsync_worker() {
  local k=$1 w=$2 acked=$3 id
  while :; do
    id=$(pg "${cfg[fsync_dsn]}" "insert into c5_fsync_ack (round, worker, payload) values ($k, $w, 'c5-$run_id') returning id") || {
      log "H-FSYNC worker $w: insert failed: $(tail -n 1 "$tmp/psql.err" 2>/dev/null)"
      return 1
    }
    [[ $id =~ ^[0-9]+$ ]] || {
      log "H-FSYNC worker $w: unexpected insert result: $id"
      return 1
    }
    fsync_line "$acked" "$id"
  done
}

fsync_arm() {
  [[ -n ${cfg[fsync_dsn]} ]] || die "fsync-arm needs fsync_dsn in $config"
  mkdir -p "$state"
  local armed s v k acked w i
  armed=$(find "$state" -maxdepth 1 -name 'round-*.armed' -printf '%f\n' | head -n 1)
  [[ -z $armed ]] || refuse "fsync-arm: refused: $armed is armed and not verified; run fsync-verify first"
  declare -A pgset=()
  for s in fsync synchronous_commit full_page_writes synchronous_standby_names; do
    v=$(pg "${cfg[fsync_dsn]}" "show $s") || refuse "fsync-arm: refused: SHOW $s failed: $(tail -n 1 "$tmp/psql.err" 2>/dev/null)"
    pgset[$s]=$v
  done
  log "H-FSYNC settings: fsync ${pgset[fsync]}, synchronous_commit ${pgset[synchronous_commit]}, full_page_writes ${pgset[full_page_writes]}, synchronous_standby_names '${pgset[synchronous_standby_names]}'"
  for s in fsync full_page_writes; do
    if [[ ${pgset[$s]} == off ]]; then
      log "H-FSYNC FAIL $s is off; refusing to arm"
      exit 1
    fi
  done
  pg "${cfg[fsync_dsn]}" 'create table if not exists c5_fsync_ack (id bigserial primary key, round int not null, worker int not null, payload text not null)' >/dev/null ||
    refuse "fsync-arm: refused: cannot create c5_fsync_ack: $(tail -n 1 "$tmp/psql.err" 2>/dev/null)"
  k=$(next_round)
  acked="$state/round-$k.acked"
  : >"$acked"
  fsync_line "$state/round-$k.armed" "round $k armed $(date -u +%Y-%m-%dT%H:%M:%SZ) workers ${cfg[fsync_workers]}"
  log "H-FSYNC round $k: armed; ${cfg[fsync_workers]} workers insert into c5_fsync_ack; acked ids go to $acked"
  for ((w = 1; w <= cfg[fsync_workers]; w++)); do
    fsync_worker "$k" "$w" "$acked" &
  done
  for ((i = 0; i < 600; i++)); do
    [[ -s $acked ]] && break
    [[ -n $(jobs -rp) ]] || refuse "fsync-arm: every worker stopped before an id was acked"
    sleep 0.1
  done
  [[ -s $acked ]] || refuse "fsync-arm: no id acked within 60 s"
  log ">>> H-FSYNC round $k: PULL THE POWER NOW (workload running). After restart run: bash ops/bench/c5/run.sh fsync-verify"
  wait || true
  refuse "fsync-arm: every worker stopped (round $k stays armed; run fsync-verify)"
}

fsync_verify() {
  [[ -n ${cfg[fsync_dsn]} ]] || die "fsync-verify needs fsync_dsn in $config"
  local armed k n
  n=$(find "$state" -maxdepth 1 -name 'round-*.armed' 2>/dev/null | wc -l) || true
  ((n > 0)) || refuse "fsync-verify: refused: no round armed in $state"
  ((n == 1)) || refuse "fsync-verify: refused: $n rounds armed in $state"
  armed=$(find "$state" -maxdepth 1 -name 'round-*.armed' -printf '%f\n')
  k=${armed#round-}
  k=${k%.armed}
  pg "${cfg[fsync_dsn]}" "select id from c5_fsync_ack where round = $k" >"$tmp/present" ||
    refuse "fsync-verify: refused: query failed: $(tail -n 1 "$tmp/psql.err" 2>/dev/null)"
  py fsync-verify "$state" "$k" "$state/round-$k.acked" "$tmp/present" "$(source_of "${cfg[psql_bin]}")" || exit 1
  rm -f "$state/$armed"
}

# ---- H-WSL ------------------------------------------------------------------
hook_wsl() {
  log ''
  log '== H-WSL: .wslconfig memory and sleep off'
  local src path up prc=0
  src=$(source_of "${cfg[powercfg_bin]}")
  [[ ${cfg[proc_version_file]} == /proc/version ]] || src=fakes
  if ! is_wsl; then
    notrun wsl 'not a WSL host' "$src" wsl=false
    return
  fi
  path=${cfg[wslconfig_path]}
  if [[ -z $path ]]; then
    up=$(cd /mnt/c 2>/dev/null && cmd.exe /c 'echo %USERPROFILE%' 2>/dev/null | tr -d '\r') || up=''
    if [[ -n $up ]] && path=$(wslpath -u "$up" 2>/dev/null); then
      path=$path/.wslconfig
    else
      notrun wsl 'missing config: wslconfig_path' "$src" wsl=true
      return
    fi
  fi
  "${cfg[powercfg_bin]}" /query SCHEME_CURRENT SUB_SLEEP STANDBYIDLE >"$tmp/powercfg.out" 2>&1 || prc=$?
  py wsl "$tmp/hooks/wsl.json" "$src" "${cfg[wsl_memory_min_gb]}" "$path" "$tmp/powercfg.out" "$prc"
}

# ---- run --------------------------------------------------------------------
case $sub in
  fsync-arm)
    fsync_arm
    exit 0
    ;;
  fsync-verify)
    fsync_verify
    exit 0
    ;;
esac

mkdir -p "$tmp/hooks"
commit=$(git -C "$here" rev-parse HEAD 2>/dev/null) || commit=''
log "c5: start $(date -u +%Y-%m-%dT%H:%M:%SZ)"
log "c5: config $config; commit ${commit:-unknown}; hooks ${hooks[*]}; allow-paid $allow_paid"

: >"$tmp/digests"
if command -v "${cfg[docker_bin]}" >/dev/null 2>&1; then
  for img in "${images[@]}"; do
    if id=$("${cfg[docker_bin]}" image inspect --format '{{.Id}}' "$img" 2>/dev/null) && [[ $id =~ ^sha256:[0-9a-f]{64}$ ]]; then
      echo "$img@$id" >>"$tmp/digests"
      log "image $img@$id"
    else
      log "image $img: docker image inspect failed"
    fi
  done
else
  log "images: ${cfg[docker_bin]} not available; image_digests is empty"
fi

for h in "${hooks[@]}"; do
  "hook_$h"
done

host=linux
is_wsl && host=windows
selected=$(
  IFS=,
  echo "${hooks[*]}"
)
py summary "$out/summary.json" "$tmp/hooks" "$selected" "$commit" "$tmp/digests" "$repo/defects" "$host"
log "c5: summary $out/summary.json"
exit 0
