#!/usr/bin/env bash
# Unclean primary restart check (U2.14, M33): ADR-018 and 03-hld-deploy.md §3.
#
# After a crash or power loss the primary starts fenced (default_transaction_read_only = on).
# Writes resume only if the primary's WAL end LSN >= the highest flush LSN of the reachable
# standbys; otherwise the standby with the highest flush LSN must be promoted (ops/promote.*).
#
# Usage: bash ops/restart-check.sh --primary <conninfo> --standby <name>=<conninfo> [--standby ...]
#   e.g. bash ops/restart-check.sh --primary "host=127.0.0.1 user=postgres passfile=/root/.pgpass" \
#          --standby "vps=host=toolaah-vps user=postgres passfile=/root/.pgpass"
# Credentials come only through libpq conninfo (for example passfile=). Reads no environment
# variables; calls psql from PATH.
#
# Primary WAL end: pg_current_wal_flush_lsn(). Standby flush LSN: pg_last_wal_receive_lsn().
# LSNs are compared as 64-bit numbers.
#
# Exit codes (the last line is "RESTART-CHECK: <OUTCOME> primary=<lsn> max_standby=<name>:<lsn>",
# plus "unreachable=<names>" when a standby could not be read):
#   0 RESUME          primary >= max reachable standby; fence cleared (ALTER SYSTEM + reload) and
#                     confirmed off from a new session, or writes were already allowed
#   3 PROMOTE <name>  primary behind; the fence is left on, or set if it was off
#   4 NO_STANDBY      no standby reachable; stays fenced
#   5 FENCE_STUCK     the fence still reads on after the clear
#   2                 usage error or primary connection error
set -uo pipefail

usage() {
  echo "usage: $0 --primary <conninfo> --standby <name>=<conninfo> [--standby <name>=<conninfo>...]" >&2
  exit 2
}
die() {
  echo "restart-check: $1" >&2
  exit 2
}

PRIMARY=
NAMES=()
CONNS=()
while [[ $# -gt 0 ]]; do
  case $1 in
    --primary)
      [[ $# -ge 2 && -n $2 ]] || usage
      PRIMARY=$2
      shift 2
      ;;
    --standby)
      [[ $# -ge 2 && $2 =~ ^([A-Za-z0-9_-]+)=(.+)$ ]] || usage
      NAMES+=("${BASH_REMATCH[1]}")
      CONNS+=("${BASH_REMATCH[2]}")
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $PRIMARY && ${#NAMES[@]} -gt 0 ]] || usage

# q <conninfo> <sql>...: one psql session, unaligned tuples only; strips \r.
q() {
  local conn=$1 args=() s out
  shift
  for s in "$@"; do args+=(-c "$s"); done
  out=$(psql -X -q -A -t -v ON_ERROR_STOP=1 -d "$conn" "${args[@]}") || return 1
  printf '%s\n' "${out//$'\r'/}"
}

is_lsn() { [[ $1 =~ ^[0-9A-Fa-f]{1,8}/[0-9A-Fa-f]{1,8}$ ]]; }
# lsn_ge <a> <b>: a >= b, comparing the high and low 32-bit halves as numbers.
lsn_ge() {
  local ah=$((16#${1%/*})) al=$((16#${1#*/})) bh=$((16#${2%/*})) bl=$((16#${2#*/}))
  ((ah > bh || (ah == bh && al >= bl)))
}

row=$(q "$PRIMARY" "select pg_current_wal_flush_lsn(), current_setting('default_transaction_read_only')") \
  || die "cannot read the primary"
P_LSN=${row%%|*}
FENCE=${row#*|}
is_lsn "$P_LSN" || die "primary returned no WAL LSN: [$row]"
echo "primary: wal_flush_lsn=$P_LSN default_transaction_read_only=$FENCE"

MAX_NAME=
MAX_LSN=
UNREACHABLE=()
for i in "${!NAMES[@]}"; do
  lsn=$(q "${CONNS[$i]}" "select pg_last_wal_receive_lsn()" 2>/dev/null) || lsn=
  if ! is_lsn "$lsn"; then
    echo "standby ${NAMES[$i]}: unreachable or not receiving WAL"
    UNREACHABLE+=("${NAMES[$i]}")
    continue
  fi
  echo "standby ${NAMES[$i]}: flush_lsn=$lsn"
  if [[ -z $MAX_LSN ]] || ! lsn_ge "$MAX_LSN" "$lsn"; then
    MAX_NAME=${NAMES[$i]}
    MAX_LSN=$lsn
  fi
done

result() {
  local line="RESTART-CHECK: $1 primary=$P_LSN max_standby="
  if [[ -n $MAX_NAME ]]; then line+="$MAX_NAME:$MAX_LSN"; else line+=none; fi
  if [[ ${#UNREACHABLE[@]} -gt 0 ]]; then line+=" unreachable=$(IFS=,; echo "${UNREACHABLE[*]}")"; fi
  echo "$line"
  exit "$2"
}

if [[ -z $MAX_NAME ]]; then
  result NO_STANDBY 4
fi

if ! lsn_ge "$P_LSN" "$MAX_LSN"; then
  if [[ $FENCE != on ]]; then
    q "$PRIMARY" "alter system set default_transaction_read_only = on" "select pg_reload_conf()" >/dev/null \
      || die "cannot set the fence on the primary"
  fi
  result "PROMOTE $MAX_NAME" 3
fi

if [[ $FENCE == on ]]; then
  q "$PRIMARY" "alter system set default_transaction_read_only = off" "select pg_reload_conf()" >/dev/null \
    || die "cannot clear the fence on the primary"
  # A new session reads the reloaded value; allow the postmaster up to 2 s to process the reload.
  for _ in 1 2 3 4 5 6 7 8 9 10; do
    FENCE=$(q "$PRIMARY" "show default_transaction_read_only") || die "cannot read the fence back"
    [[ $FENCE == off ]] && break
    sleep 0.2
  done
  [[ $FENCE == off ]] || result FENCE_STUCK 5
fi
result RESUME 0
