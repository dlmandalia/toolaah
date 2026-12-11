#!/usr/bin/env bash
# Native, loopback-only Qwen for the adapter's local provider (CR-059; ops/qwen/README.md).
# Test name: qwen_native_check.
#
# Runs a user-level llama.cpp llama-server on the URL in ops/qwen/qwen.toml, which must be
# http://127.0.0.1:<port>. No Docker, no elevation, no system change, never downloads anything.
#
# Usage: bash ops/qwen/qwen.sh <start|health|stop|check> [--bin PATH] [--model PATH]
#                              [--load-timeout-s N] [--log FILE]
#   start   launch llama-server in the background and wait for GET /health = 200
#   health  GET <url>/health once; exit 0 only on 200
#   stop    stop the PID in the PID file only, then remove the file
#   check   attach to or start the server, check it listens on 127.0.0.1 only, run the
#           ignored live test (one completion within 12 s), stop the server if this run
#           started it
#   --bin             llama-server binary  (default ${XDG_DATA_HOME:-$HOME/.local/share}/toolaah/qwen/bin/llama-server)
#   --model           Qwen 3.5 4B Q4 GGUF  (default ${XDG_DATA_HOME:-$HOME/.local/share}/toolaah/qwen/models/qwen3.5-4b-q4_k_m.gguf)
#   --load-timeout-s  wait for health      (default 180)
#   --log             check's log file     (default evidence/CR-059/linux.log)
#
# PID file and server log: ${XDG_STATE_HOME:-$HOME/.local/state}/toolaah/qwen/.
# Result line: "<name>: PASS", "<name>: FAIL <reason>" or "<name>: BLOCKED <what is missing>",
# name qwen_start / qwen_health / qwen_stop / qwen_native_check.
# Exit codes: 0 PASS, 1 FAIL, 2 usage or config, 3 BLOCKED (binary or model file missing).
# Never: download, docker, elevation, system services, PATH edits, kill by process name, or a
# bind address other than 127.0.0.1. Needs curl, ss and (for check) cargo on PATH.
set -uo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
CONFIG=$ROOT/ops/qwen/qwen.toml
DATA_DIR=${XDG_DATA_HOME:-$HOME/.local/share}/toolaah/qwen
STATE_DIR=${XDG_STATE_HOME:-$HOME/.local/state}/toolaah/qwen
PID_FILE=$STATE_DIR/llama-server.pid
SERVER_LOG=$STATE_DIR/llama-server.log
BIN=$DATA_DIR/bin/llama-server
MODEL=$DATA_DIR/models/qwen3.5-4b-q4_k_m.gguf
LOAD_TIMEOUT_S=180
LOG=$ROOT/evidence/CR-059/linux.log

usage() {
  echo "usage: $0 <start|health|stop|check> [--bin PATH] [--model PATH] [--load-timeout-s N] [--log FILE]" >&2
  exit 2
}
[[ $# -ge 1 ]] || usage
CMD=$1
shift
case $CMD in
  start) NAME=qwen_start ;;
  health) NAME=qwen_health ;;
  stop) NAME=qwen_stop ;;
  check) NAME=qwen_native_check ;;
  *) usage ;;
esac
while [[ $# -gt 0 ]]; do
  [[ $# -ge 2 ]] || usage
  case $1 in
    --bin) BIN=$2 ;;
    --model) MODEL=$2 ;;
    --load-timeout-s) LOAD_TIMEOUT_S=$2 ;;
    --log) LOG=$2 ;;
    *) usage ;;
  esac
  shift 2
done
[[ $LOAD_TIMEOUT_S =~ ^[0-9]+$ ]] || usage

LOGGING=0
log() { if [[ $LOGGING == 1 ]]; then printf '%s\n' "$*" >>"$LOG"; fi; }
STARTED=0
finish() {
  # finish CODE RESULT: stop a server this run started, print the result line, exit CODE.
  if [[ $STARTED == 1 ]]; then
    log "stop: $(stop_server 2>&1)"
  fi
  local line="$NAME: $2"
  log "$line"
  echo "$line"
  exit "$1"
}

# The [local] url in qwen.toml, refused unless it is http://127.0.0.1:<port>[/].
URL=$(awk '/^\[/ { t = $0 } t == "[local]" && /^[[:space:]]*url[[:space:]]*=/ {
  sub(/^[^=]*=[[:space:]]*"/, ""); sub(/".*$/, ""); print; exit }' "$CONFIG" 2>/dev/null)
if [[ ! $URL =~ ^http://127\.0\.0\.1:([0-9]{1,5})/?$ ]] || ((BASH_REMATCH[1] < 1 || BASH_REMATCH[1] > 65535)); then
  finish 2 "FAIL config: $CONFIG [local] url ${URL:-missing} is not http://127.0.0.1:<port>"
fi
PORT=$((10#${BASH_REMATCH[1]}))
URL=http://127.0.0.1:$PORT

health_code() {
  local code
  code=$(curl -s --noproxy '*' --max-time 3 -w '\n%{http_code}' "$URL/health" 2>/dev/null | tail -n 1)
  echo "${code:-000}"
}

# PID from the PID file if that process is alive and is llama-server; else nothing.
live_pid() {
  local pid
  [[ -f $PID_FILE ]] || return 0
  pid=$(head -n 1 "$PID_FILE")
  [[ $pid =~ ^[0-9]+$ ]] || return 0
  [[ $(ps -p "$pid" -o comm= 2>/dev/null) == llama-server* ]] && echo "$pid"
}

stop_server() {
  local pid
  if [[ ! -f $PID_FILE ]]; then
    echo "not running (no pid file)"
    return 0
  fi
  pid=$(live_pid)
  if [[ -n $pid ]]; then
    kill -TERM "$pid" 2>/dev/null
    for _ in $(seq 1 40); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.25
    done
    kill -0 "$pid" 2>/dev/null && kill -KILL "$pid" 2>/dev/null
    echo "stopped pid $pid"
  else
    echo "pid file stale, nothing stopped"
  fi
  rm -f "$PID_FILE"
}

# Names the missing binary or model file, or prints nothing.
missing() {
  local what=()
  [[ -x $BIN ]] || what+=("llama-server binary $BIN")
  [[ -f $MODEL ]] || what+=("model file $MODEL")
  [[ ${#what[@]} -eq 0 ]] || printf '%s' "${what[0]}"
  [[ ${#what[@]} -lt 2 ]] || printf ' and %s' "${what[1]}"
}

physical_cores() {
  local n
  n=$(lscpu -p=Core,Socket 2>/dev/null | grep -v '^#' | sort -u | wc -l)
  [[ $n -ge 1 ]] || n=$(nproc)
  echo "$n"
}

# Launches llama-server on 127.0.0.1 and waits for health 200. Prints a FAIL reason on failure.
start_server() {
  local pid threads code
  threads=$(($(physical_cores) - 2))
  ((threads >= 1)) || threads=1
  mkdir -p "$STATE_DIR"
  log "launch: $BIN --host 127.0.0.1 --port $PORT -m $MODEL --threads $threads (server log $SERVER_LOG)"
  nohup "$BIN" --host 127.0.0.1 --port "$PORT" -m "$MODEL" --threads "$threads" >>"$SERVER_LOG" 2>&1 </dev/null &
  pid=$!
  disown "$pid" 2>/dev/null
  echo "$pid" >"$PID_FILE"
  STARTED=1
  log "started pid $pid"
  for _ in $(seq 1 $((LOAD_TIMEOUT_S * 2))); do
    code=$(health_code)
    [[ $code == 200 ]] && return 0
    if ! kill -0 "$pid" 2>/dev/null; then
      echo "llama-server exited during load (see $SERVER_LOG)"
      return 1
    fi
    sleep 0.5
  done
  echo "no health 200 within ${LOAD_TIMEOUT_S} s (last ${code/000/no connection})"
  return 1
}

# Every listener on PORT must be 127.0.0.1:PORT. Prints the listeners.
loopback_only() {
  local addrs
  command -v ss >/dev/null || { echo "ss not found"; return 1; }
  addrs=$(ss -ltnH "sport = :$PORT" | awk '{ print $4 }')
  echo "${addrs:-none}" | paste -sd ' '
  [[ -n $addrs ]] || return 1
  ! grep -qvx "127\.0\.0\.1:$PORT" <<<"$addrs"
}

case $CMD in
  health)
    code=$(health_code)
    [[ $code == 200 ]] && finish 0 "PASS $URL/health 200"
    finish 1 "FAIL $URL/health ${code/000/no connection}"
    ;;
  stop)
    finish 0 "PASS $(stop_server)"
    ;;
  start)
    pid=$(live_pid)
    [[ -z $pid ]] || finish 1 "FAIL already running pid $pid"
    [[ $(health_code) != 200 ]] || finish 1 "FAIL $URL already answers /health; not started"
    gone=$(missing)
    [[ -z $gone ]] || finish 3 "BLOCKED $gone not found"
    # start_server runs in a subshell, so finish stops the server only if it failed to come up.
    if ! reason=$(start_server); then
      STARTED=1
      finish 1 "FAIL $reason"
    fi
    finish 0 "PASS pid $(head -n 1 "$PID_FILE") on $URL"
    ;;
esac

# check
mkdir -p "$(dirname "$LOG")"
: >"$LOG"
LOGGING=1
log "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
log "os: $(uname -srm)"
log "commit: $(git -C "$ROOT" rev-parse HEAD 2>/dev/null || echo unknown)"
log "url: $URL  bin: $BIN  model: $MODEL  load_timeout_s: $LOAD_TIMEOUT_S"

# a Attach, or start (BLOCKED when a file is missing).
code=$(health_code)
log "GET $URL/health -> $code"
if [[ $code == 200 ]]; then
  log "attach: server already healthy, this run will not stop it"
else
  gone=$(missing)
  [[ -z $gone ]] || finish 3 "BLOCKED $gone not found"
  [[ -z $(live_pid) ]] || finish 1 "FAIL pid file names a live llama-server that is not healthy; run stop first"
  # start_server runs in a subshell here, so set STARTED for finish's cleanup.
  reason=$(start_server)
  rc=$?
  STARTED=1
  [[ $rc == 0 ]] || finish 1 "FAIL $reason"
  log "GET $URL/health -> 200"
fi

# b Loopback-only listen.
listeners=$(loopback_only)
rc=$?
log "listen on port $PORT: $listeners"
[[ $rc == 0 ]] || finish 1 "FAIL port $PORT not bound to 127.0.0.1 only: $listeners"
log "listen: loopback only (127.0.0.1:$PORT)"

# c One completion within the 12 s cap.
log "run: cargo test -p toolaah-ai-adapter --lib local::live -- --ignored --nocapture"
(cd "$ROOT" && cargo test -p toolaah-ai-adapter --lib local::live -- --ignored --nocapture) >>"$LOG" 2>&1
rc=$?
[[ $rc == 0 ]] || finish 1 "FAIL live test failed (exit $rc)"

# d, e
finish 0 PASS
