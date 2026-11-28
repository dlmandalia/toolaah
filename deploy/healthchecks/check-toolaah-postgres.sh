#!/usr/bin/env bash
# toolaah-postgres container healthcheck (NFR-21): pg_isready over the local socket, then
# pg_is_in_recovery() must match --role (primary: f, standby: t). No password is used.
# Exit 0 when healthy (no output), else exit 1 with one "<script>: <reason>" line on stderr.
# Flags only, no env (ADR-014); see README.md.
set -euo pipefail

me=${0##*/}
fail() {
  printf '%s: %s\n' "$me" "$1" >&2
  exit 1
}

bin_dir=/usr/lib/postgresql/16/bin
socket_dir=/var/run/postgresql
port=5432
user=postgres
role=primary
timeout_ms=200
while [ $# -gt 0 ]; do
  case $1 in
    --bin-dir | --socket-dir | --port | --user | --role | --timeout-ms) [ $# -ge 2 ] || fail 'bad arguments' ;;
    *) fail 'bad arguments' ;;
  esac
  case $1 in
    --bin-dir) bin_dir=$2 ;;
    --socket-dir) socket_dir=$2 ;;
    --port) port=$2 ;;
    --user) user=$2 ;;
    --role) role=$2 ;;
    --timeout-ms) timeout_ms=$2 ;;
  esac
  shift 2
done
[ -n "$socket_dir" ] && [ -n "$user" ] || fail 'bad arguments'
[[ $port =~ ^[0-9]{1,5}$ ]] && ((10#$port >= 1 && 10#$port <= 65535)) || fail 'bad arguments'
[[ $timeout_ms =~ ^[0-9]{1,7}$ ]] && ((10#$timeout_ms > 0)) || fail 'bad arguments'
case $role in
  primary) want=f ;;
  standby) want=t ;;
  *) fail 'bad arguments' ;;
esac

pg_isready=$bin_dir/pg_isready
psql=$bin_dir/psql
[[ -f $pg_isready && -x $pg_isready && -f $psql && -x $psql ]] || fail 'tool missing'
command -v timeout >/dev/null || fail 'tool missing'
secs=$((10#$timeout_ms / 1000)).$(printf '%03d' $((10#$timeout_ms % 1000)))

rc=0
timeout -k 1 "$secs" "$pg_isready" -h "$socket_dir" -p "$port" >/dev/null 2>&1 || rc=$?
case $rc in
  0) ;;
  2) fail 'connection refused' ;;
  124 | 137) fail 'timed out' ;;
  126 | 127) fail 'tool missing' ;;
  *) fail 'not ready' ;;
esac

rc=0
out=$(timeout -k 1 "$secs" "$psql" -h "$socket_dir" -p "$port" -U "$user" -d postgres -XAtqc 'select pg_is_in_recovery()' 2>/dev/null) || rc=$?
case $rc in
  0) ;;
  124 | 137) fail 'timed out' ;;
  126 | 127) fail 'tool missing' ;;
  *) fail 'not ready' ;;
esac
out=${out%$'\r'}
[ "$out" = "$want" ] || fail 'wrong role'
