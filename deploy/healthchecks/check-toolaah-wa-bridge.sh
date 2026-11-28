#!/usr/bin/env bash
# toolaah-wa-bridge container healthcheck (NFR-21): GET /healthz must answer 200 and the
# queue dir must be a writable directory (checked with access(2), no file is created).
# Exit 0 when healthy (no output), else exit 1 with one "<script>: <reason>" line on stderr.
# Flags only, no env (ADR-014); see README.md.
set -euo pipefail

me=${0##*/}
fail() {
  printf '%s: %s\n' "$me" "$1" >&2
  exit 1
}

host=127.0.0.1
port=8080
bin_dir=/usr/bin
timeout_ms=200
queue_dir=/var/lib/toolaah/waqueue
while [ $# -gt 0 ]; do
  case $1 in
    --host | --port | --bin-dir | --timeout-ms | --queue-dir) [ $# -ge 2 ] || fail 'bad arguments' ;;
    *) fail 'bad arguments' ;;
  esac
  case $1 in
    --host) host=$2 ;;
    --port) port=$2 ;;
    --bin-dir) bin_dir=$2 ;;
    --timeout-ms) timeout_ms=$2 ;;
    --queue-dir) queue_dir=$2 ;;
  esac
  shift 2
done
[[ -n $host && $host != *[[:space:]/]* ]] || fail 'bad arguments'
[[ $port =~ ^[0-9]{1,5}$ ]] && ((10#$port >= 1 && 10#$port <= 65535)) || fail 'bad arguments'
[[ $timeout_ms =~ ^[0-9]{1,7}$ ]] && ((10#$timeout_ms > 0)) || fail 'bad arguments'
[ -n "$queue_dir" ] || fail 'bad arguments'

curl=$bin_dir/curl
[[ -f $curl && -x $curl ]] || fail 'tool missing'
command -v timeout >/dev/null || fail 'tool missing'
secs=$((10#$timeout_ms / 1000)).$(printf '%03d' $((10#$timeout_ms % 1000)))

rc=0
code=$(timeout -k 1 "$secs" "$curl" -sS -o /dev/null -w '%{http_code}' --max-time "$secs" "http://$host:$port/healthz" 2>/dev/null) || rc=$?
code=${code%$'\r'}
case $rc in
  0) ;;
  7) fail 'connection refused' ;;
  28 | 124 | 137) fail 'timed out' ;;
  126 | 127) fail 'tool missing' ;;
  *) [[ -n $code && $code != 000 ]] || fail 'connection refused' ;;
esac
[ "$code" = 200 ] || fail "http status ${code:-000}"

[ -d "$queue_dir" ] || fail 'queue missing'
[ -w "$queue_dir" ] || fail 'queue not writable'
