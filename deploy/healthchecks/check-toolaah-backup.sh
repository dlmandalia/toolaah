#!/usr/bin/env bash
# toolaah-backup container healthcheck (NFR-21): the newest regular file at depth 1 of the
# WAL archive (including the streaming .partial segment) must be younger than --max-age-s.
# Exit 0 when healthy (no output), else exit 1 with one "<script>: <reason>" line on stderr.
# Flags only, no env (ADR-014); see README.md.
set -euo pipefail

me=${0##*/}
fail() {
  printf '%s: %s\n' "$me" "$1" >&2
  exit 1
}

archive_dir=/var/lib/toolaah/walarchive
max_age_s=300
timeout_ms=200
while [ $# -gt 0 ]; do
  case $1 in
    --archive-dir | --max-age-s | --timeout-ms) [ $# -ge 2 ] || fail 'bad arguments' ;;
    *) fail 'bad arguments' ;;
  esac
  case $1 in
    --archive-dir) archive_dir=$2 ;;
    --max-age-s) max_age_s=$2 ;;
    --timeout-ms) timeout_ms=$2 ;;
  esac
  shift 2
done
[ -n "$archive_dir" ] || fail 'bad arguments'
[[ $max_age_s =~ ^[0-9]{1,9}$ ]] && ((10#$max_age_s > 0)) || fail 'bad arguments'
[[ $timeout_ms =~ ^[0-9]{1,7}$ ]] && ((10#$timeout_ms > 0)) || fail 'bad arguments'

command -v timeout >/dev/null && command -v find >/dev/null && command -v date >/dev/null || fail 'tool missing'
secs=$((10#$timeout_ms / 1000)).$(printf '%03d' $((10#$timeout_ms % 1000)))

[[ -d $archive_dir && -r $archive_dir && -x $archive_dir ]] || fail 'archive missing'
rc=0
mtimes=$(timeout -k 1 "$secs" find "$archive_dir" -mindepth 1 -maxdepth 1 -type f -printf '%Ts\n' 2>/dev/null) || rc=$?
case $rc in
  0) ;;
  124 | 137) fail 'timed out' ;;
  *) fail 'archive missing' ;;
esac

newest=
for t in $mtimes; do
  if [ -z "$newest" ] || ((t > newest)); then
    newest=$t
  fi
done
[ -n "$newest" ] || fail 'archive empty'
now=$(date +%s)
((now - newest < 10#$max_age_s)) || fail 'wal too old'
