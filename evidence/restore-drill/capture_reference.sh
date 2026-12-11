#!/usr/bin/env bash
# U3.21: capture the restore drill reference files (U1.106 reference format) read-only.
#
# Usage:
#   capture_reference.sh --standby <conninfo> --primary <conninfo> --mark <04-mark.json>
#                        --drill-conf <drill.conf> [--out <dir>]
#   capture_reference.sh --recheck --standby <conninfo> [--out <dir>]
#
# Writes <out>/reference-latest.txt and <out>/reference-pitr.txt (default out: this script's dir).
# Latest (standby, right before the drill): ledger_head last_seq and hash, rows.<t> = count(*)
# for every base table in the public schema, and flush_lsn = pg_stat_replication.flush_lsn for
# application_name 'vps' read on the primary. The standby replay LSN and the newest backup label
# and stop time from `pgbackrest info` go in as # comment lines (the drill skips comments).
# PITR (from the U2.24 mark): target_name = name, flush_lsn = primary_lsn, ledger_last_seq =
# max(seq) of standby events with at <= time_utc and its hash (0 and 32 zero bytes if none),
# rows.event = that seq, plus every other table's count only when the standby head is still at
# that seq (no write since the mark).
# --recheck re-reads the standby ledger_head and exits 1 when it moved since reference-latest.txt.
#
# Every psql call runs SELECTs inside BEGIN READ ONLY. pgbackrest runs only `info`. Connection
# passwords come from the conninfo's passfile or ~/.pgpass, never from the environment.
set -euo pipefail

readonly LSN_RE='^[0-9A-Fa-f]{1,8}/[0-9A-Fa-f]{1,8}$'
readonly ZERO_HASH=0000000000000000000000000000000000000000000000000000000000000000

die() { echo "capture_reference: $*" >&2; exit 1; }

STANDBY='' PRIMARY='' MARK='' DRILL_CONF='' RECHECK=no
OUT=$(cd "$(dirname "$0")" && pwd)
while (($#)); do
  case $1 in
    --standby) STANDBY=${2-} ;;
    --primary) PRIMARY=${2-} ;;
    --mark) MARK=${2-} ;;
    --drill-conf) DRILL_CONF=${2-} ;;
    --out) OUT=${2-} ;;
    --recheck) RECHECK=yes; shift; continue ;;
    *) die "unknown argument $1" ;;
  esac
  shift 2 || die "$1 needs a value"
done
[[ -n $STANDBY ]] || die "--standby is required"
command -v psql >/dev/null || die "psql not found"

# q <conninfo> [-v name=value ...]: run the SQL on stdin with plain, quiet, unaligned output.
q() {
  local conn=$1
  shift
  env -i PATH="$PATH" HOME="${HOME:-/}" LC_ALL=C psql -X -q -A -t -v ON_ERROR_STOP=1 -d "$conn" "$@"
}

# The standby's latest reference lines, ordered: seq, hash, rows, then the replay LSN comment.
standby_latest() {
  q "$STANDBY" <<'SQL'
BEGIN READ ONLY;
SELECT line FROM (
  SELECT 1 AS ord, 'ledger_last_seq=' || last_seq AS line FROM ledger_head WHERE id = 1
  UNION ALL
  SELECT 2, 'ledger_last_hash=' || encode(last_hash, 'hex') FROM ledger_head WHERE id = 1
  UNION ALL
  SELECT 3, 'rows.' || table_name || '=' || (xpath('/row/c/text()', query_to_xml(
      format('select count(*) as c from %I.%I', table_schema, table_name), false, true, '')))[1]::text
    FROM information_schema.tables WHERE table_schema = 'public' AND table_type = 'BASE TABLE'
  UNION ALL
  SELECT 4, '# standby_replay_lsn=' || pg_last_wal_replay_lsn()
) l ORDER BY ord, line;
COMMIT;
SQL
}

head_line() {
  q "$STANDBY" <<'SQL'
BEGIN READ ONLY;
SELECT last_seq || ' ' || encode(last_hash, 'hex') FROM ledger_head WHERE id = 1;
COMMIT;
SQL
}

if [[ $RECHECK == yes ]]; then
  ref=$OUT/reference-latest.txt
  [[ -r $ref ]] || die "no $ref to recheck"
  want="$(sed -n 's/^ledger_last_seq=//p' "$ref") $(sed -n 's/^ledger_last_hash=//p' "$ref")"
  got=$(head_line)
  echo "recheck: reference head $want"
  echo "recheck: standby head   $got"
  if [[ $got != "$want" ]]; then
    echo "recheck: standby ledger_head moved; reference-latest.txt is stale, re-capture and re-run"
    exit 1
  fi
  echo "recheck: unchanged"
  exit 0
fi

[[ -n $PRIMARY ]] || die "--primary is required"
[[ -r $MARK ]] || die "cannot read mark file $MARK"
[[ -r $DRILL_CONF ]] || die "cannot read drill config $DRILL_CONF"

# Mark fields, one per line: name, time_utc, primary_lsn.
mapfile -t M < <(python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
for k in ("name", "time_utc", "primary_lsn"):
    print(d[k])
' "$MARK") || die "cannot parse $MARK"
((${#M[@]} == 3)) || die "mark file needs name, time_utc and primary_lsn"
MARK_NAME=${M[0]} MARK_TIME=${M[1]} MARK_LSN=${M[2]}
[[ $MARK_NAME =~ ^[A-Za-z0-9_.:-]{1,63}$ ]] || die "invalid mark name"
[[ $MARK_LSN =~ $LSN_RE ]] || die "invalid mark primary_lsn"

# Drill config keys for `pgbackrest info` (parsed, never sourced).
conf() { sed -n "s/^$1=//p" "$DRILL_CONF" | tail -n 1; }
BR_BIN=$(conf pgbackrest_bin)
BR_ARGS=(--config="$(conf pgbackrest_config)" --config-include-path="$(conf secret_dir)" --stanza="$(conf stanza)")

# Newest backup label and stop time from the text output (U1.106 reads the label the same way).
info=$(env -i PATH="$PATH" HOME="${HOME:-/}" LC_ALL=C "$BR_BIN" "${BR_ARGS[@]}" info) \
  || die "pgbackrest info failed"
label='' stop=''
while IFS= read -r line; do
  if [[ $line =~ (^|[[:space:]])backup:[[:space:]]+([^[:space:]]+)[[:space:]]*$ ]]; then
    label=${BASH_REMATCH[2]}
    stop=''
  elif [[ $line =~ timestamp\ start/stop:\ .*\ /\ (.+)$ ]]; then
    stop=${BASH_REMATCH[1]}
  fi
done <<<"$info"
[[ -n $label ]] || die "no backup in pgbackrest info"

# Latest: primary flush LSN for the sync standby, then the standby head, counts and replay LSN.
flush=$(q "$PRIMARY" <<'SQL'
BEGIN READ ONLY;
SELECT flush_lsn FROM pg_stat_replication WHERE application_name = 'vps';
COMMIT;
SQL
)
[[ $flush =~ $LSN_RE ]] || die "no single flush_lsn for application_name vps on the primary"
latest=$(standby_latest)
grep -q '^ledger_last_seq=' <<<"$latest" || die "no ledger_head row on the standby"
grep -qE '^# standby_replay_lsn=[0-9A-Fa-f]+/[0-9A-Fa-f]+$' <<<"$latest" || die "standby is not in recovery"
{
  echo "# U3.21 latest reference, captured $(date -u +%Y-%m-%dT%H:%M:%SZ) on the standby"
  echo "# backup_label=$label"
  echo "# backup_stop=$stop"
  echo "flush_lsn=$flush"
  printf '%s\n' "$latest"
} >"$OUT/reference-latest.txt"

# PITR: the chain prefix up to the mark time, and the current head to see if anything was written.
read -r s_mark h_mark head_seq < <(q "$STANDBY" -F ' ' -v t="$MARK_TIME" <<'SQL'
BEGIN READ ONLY;
SELECT coalesce(m.seq, 0),
       coalesce((SELECT encode(hash, 'hex') FROM event WHERE seq = m.seq), repeat('0', 64)),
       (SELECT last_seq FROM ledger_head WHERE id = 1)
  FROM (SELECT max(seq) AS seq FROM event WHERE at <= :'t'::timestamptz) m;
COMMIT;
SQL
)
[[ -n ${h_mark-} ]] || die "cannot read the event chain at the mark"
[[ $s_mark == 0 ]] && h_mark=$ZERO_HASH
{
  echo "# U3.21 PITR reference, captured $(date -u +%Y-%m-%dT%H:%M:%SZ) from $(basename "$MARK")"
  echo "# mark_time_utc=$MARK_TIME standby_head_seq=$head_seq"
  echo "target_name=$MARK_NAME"
  echo "flush_lsn=$MARK_LSN"
  echo "ledger_last_seq=$s_mark"
  echo "ledger_last_hash=$h_mark"
  echo "rows.event=$s_mark"
  if [[ $head_seq == "$s_mark" ]]; then
    grep '^rows\.' <<<"$latest" | grep -v '^rows\.event='
  fi
} >"$OUT/reference-pitr.txt"
echo "capture_reference: wrote $OUT/reference-latest.txt and $OUT/reference-pitr.txt"
