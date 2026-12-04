#!/usr/bin/env bash
# U2.15 (M33) VPS standby check (NFR-22, NFR-8, NFR-18; 04-lld/02-w2-standby.md §2-3, gates.md
# G-VPS). Run on the VPS: Linux PG16 only (Docker Engine in WSL2, or a separate Linux host).
# Read-only: it queries the primary named by db.url as toolaah_mon (SELECT only, with
# default_transaction_read_only=on), times fdatasync with pg_test_fsync, reads the block-device
# write-cache mode and pings the primary over the tailnet. It changes nothing on either side.
#
# Usage: bash ops/standby/check.sh [--site <path>] [--out <path>] [--fsync-dir <dir>]
#   --site       site.toml to read (default /etc/toolaah/site.toml)
#   --out        where to write gvps.json (default /tmp/toolaah-gvps.json)
#   --fsync-dir  directory for pg_test_fsync's test file (default: the current directory)
# Needs psql, pg_test_fsync, tailscale (or tailscale.exe through WSL interop) and uname on PATH.
# Reads no environment variables and no secret beyond db.mon_password_file, which reaches psql
# only through a temporary 0600 passfile removed on exit. Standby names come from site.toml.
# Prints one PASS/FAIL/FLAG/INFO line per check and always writes gvps.json once the checks run,
# with the operator attestation fields null (ops/standby/README.md).
# Exit 0 = no FAIL; 1 = any FAIL (FLAG does not count); 2 = bad argument, site file or tool.
set -euo pipefail

# The whole script is one { } group so bash parses it once: run from /mnt/c (a Windows checkout
# through wsl), re-reading the file after every command is very slow.
{

# Thresholds and sample counts.
readonly pg_major=16                    # Linux PG16 only, B1 (04-lld/02-w2-standby.md §2)
readonly idle_lag_max_bytes=1048576     # idle lag < 1 MB (04-lld/02-w2-standby.md §2)
readonly slot_lag_max_bytes=1073741824  # slot lags > 1 GiB = alert, R2-3 (04-lld/02-w2-standby.md §2)
readonly reply_age_max_s=600            # standby absent > 10 min = alert, R2-3 (04-lld/02-w2-standby.md §2)
readonly fsync_p50_min_ms=0.2           # fsync < 0.2 ms = cache lying (04-lld/02-w2-standby.md §2)
readonly fsync_p99_max_ms=10            # fsync p99 > 10 ms = too slow (04-lld/02-w2-standby.md §2-3)
readonly rtt_p99_max_ms=40              # tailnet RTT p99 <= 40 ms, G-VPS (04-lld/02-w2-standby.md §2-3)
readonly commit_wait_flag_ms=50         # RTT + fsync > 50 ms = flag Lakshmana (04-lld/02-w2-standby.md §2)
readonly fsync_runs=20                  # pg_test_fsync runs, one fdatasync sample each
readonly ping_count=20                  # tailscale ping count
readonly mon_user=toolaah_mon

die() {
  echo "error: $*" >&2
  exit 2
}

site=/etc/toolaah/site.toml
out=/tmp/toolaah-gvps.json
fsync_dir=.
while [[ $# -gt 0 ]]; do
  case $1 in
    --site | --out | --fsync-dir)
      [[ $# -ge 2 ]] || die "$1 needs a value"
      case $1 in
        --site) site=$2 ;;
        --out) out=$2 ;;
        --fsync-dir) fsync_dir=$2 ;;
      esac
      shift 2
      ;;
    *) die "unknown argument: $1 (usage: bash check.sh [--site <path>] [--out <path>] [--fsync-dir <dir>])" ;;
  esac
done

command -v uname >/dev/null || die "tool not found on PATH: uname"
kernel=$(uname -s)
if [[ $kernel != Linux ]]; then
  die "needs Linux PG16 (Docker Engine in WSL2 or a Linux host); native Windows PG is unsupported (uname -s: $kernel)"
fi

[[ -e $site ]] || die "site file not found: $site"
[[ -f $site && -r $site ]] || die "site file not readable: $site"
[[ -d $fsync_dir && -w $fsync_dir ]] || die "--fsync-dir is not a writable directory: $fsync_dir"
out_dir=$(dirname -- "$out")
[[ -d $out_dir && -w $out_dir ]] || die "--out directory is not writable: $out_dir"

for tool in psql pg_test_fsync; do
  command -v "$tool" >/dev/null || die "tool not found on PATH: $tool"
done
if command -v tailscale >/dev/null; then
  ts=tailscale
elif command -v tailscale.exe >/dev/null; then
  ts=tailscale.exe
else
  die "tool not found on PATH: tailscale (or tailscale.exe)"
fi
psql_bin=$(command -v psql)

# toml_get <table> <key>: raw value of <key> in [<table>] ("" = top level), comment stripped.
# Covers the one-line strings and string arrays site.toml uses.
toml_get() {
  awk -v want_t="$1" -v want_k="$2" '
    { line = $0; sub(/\r$/, "", line) }
    line ~ /^[ \t]*\[/ { t = line; gsub(/^[ \t]*\[+[ \t]*|[ \t]*\]+[ \t]*(#.*)?$/, "", t); next }
    line ~ /^[ \t]*[A-Za-z0-9_-]+[ \t]*=/ {
      key = line; sub(/^[ \t]*/, "", key); sub(/[ \t]*=.*/, "", key)
      if (t != want_t || key != want_k) next
      v = line; sub(/^[^=]*=[ \t]*/, "", v)
      val = ""; q = ""
      for (i = 1; i <= length(v); i++) {
        c = substr(v, i, 1)
        if (q == "" && (c == "\"" || c == "\x27")) q = c
        else if (c == q) q = ""
        else if (q == "" && c == "#") break
        val = val c
      }
      sub(/[ \t]+$/, "", val); print val; exit
    }' "$site"
}

# toml_str <table> <key> <label>: the unquoted string value, or "" when the key is absent.
toml_str() {
  local raw
  raw=$(toml_get "$1" "$2")
  [[ -z $raw ]] && return 0
  if [[ $raw =~ ^\"([^\"]*)\"$ || $raw =~ ^\'([^\']*)\'$ ]]; then
    printf '%s' "${BASH_REMATCH[1]}"
  else
    die "$3 in $site is not a one-line string"
  fi
}

json_str() {
  local s=$1
  s=${s//\\/\\\\}
  s=${s//\"/\\\"}
  s=${s//$'\t'/\\t}
  s=$(printf '%s' "$s" | tr -d '\000-\010\012-\037')
  printf '"%s"' "$s"
}

json_num() {
  if [[ -n $1 ]]; then printf '%s' "$1"; else printf 'null'; fi
}

# fmt <number>: at most 3 decimals, trailing zeros dropped.
fmt() {
  awk -v x="$1" 'BEGIN { s = sprintf("%.3f", x); sub(/0+$/, "", s); sub(/\.$/, "", s); print s }'
}

gt() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a + 0 > b + 0) }'; }
lt() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a + 0 < b + 0) }'; }

# pctl <p> <file>: nearest-rank p-th percentile of the numbers in <file> (one per line).
pctl() {
  sort -g "$2" | awk -v p="$1" '{ a[NR] = $1 } END { if (NR == 0) exit; r = int((p * NR + 99) / 100); if (r < 1) r = 1; print a[r] }'
}

checks=()
fails=0
# report <PASS|FAIL|FLAG|INFO> <name> <value> <message>
report() {
  echo "$1 $2 $4"
  checks+=("{\"name\": $(json_str "$2"), \"result\": $(json_str "$1"), \"value\": $(json_str "$3")}")
  if [[ $1 == FAIL ]]; then
    fails=$((fails + 1))
  fi
}

# Site config (all read before any check runs).
sync_mode=$(toml_str db sync_mode db.sync_mode)
[[ -n $sync_mode ]] || die "db.sync_mode missing in $site"
url=$(toml_str db url db.url)
[[ -n $url ]] || die "db.url missing in $site"
if [[ ! $url =~ ^postgres(ql)?://([^@/?]*@)?([A-Za-z0-9._-]+)(:([0-9]+))?(/([^?]*))?(\?.*)?$ ]]; then
  die "db.url in $site is not postgresql://[user@]host[:port][/db]"
fi
peer=${BASH_REMATCH[3]}
port=${BASH_REMATCH[5]:-5432}
dbname=${BASH_REMATCH[7]}
[[ -z $dbname || $dbname =~ ^[A-Za-z0-9_]+$ ]] || die "db.url database name in $site is not [A-Za-z0-9_]+"

names=()
tmp=$(mktemp -d /tmp/toolaah-standby.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
if [[ $sync_mode == vps ]]; then
  standbys=$(toml_get db sync_standbys)
  [[ -n $standbys ]] || die "db.sync_standbys missing in $site (needed for sync_mode = \"vps\")"
  [[ $standbys =~ ^\[.*\]$ ]] || die "db.sync_standbys in $site is not a one-line array"
  while IFS= read -r n; do
    [[ $n =~ ^[a-z0-9_]+$ ]] || die "standby name '$n' in $site is not [a-z0-9_]+"
    names+=("$n")
  done < <(grep -oE '"[^"]*"|'\''[^'\'']*'\''' <<<"$standbys" | sed -e 's/^.//' -e 's/.$//')
  [[ ${#names[@]} -gt 0 ]] || die "db.sync_standbys in $site is empty"
  mon_file=$(toml_str db mon_password_file db.mon_password_file)
  [[ -n $mon_file ]] || die "db.mon_password_file missing in $site"
  [[ -f $mon_file && -r $mon_file ]] || die "db.mon_password_file not readable: $mon_file"
  pw=""
  IFS= read -r pw <"$mon_file" || true
  [[ -n $pw ]] || die "db.mon_password_file is empty: $mon_file"
  pw=${pw//\\/\\\\}
  pw=${pw//:/\\:}
  (umask 077 && printf '*:*:*:%s:%s\n' "$mon_user" "$pw" >"$tmp/pgpass")
  pw=""
fi

host_kind=linux
if grep -qiE 'microsoft|WSL' /proc/sys/kernel/osrelease 2>/dev/null; then
  host_kind=wsl2
fi
hostname=$(cat /proc/sys/kernel/hostname)
report INFO host_kind "$host_kind" "$host_kind ($hostname)"

# Replication checks on the primary (pg_stat_replication and slots exist only there).
conninfo="host=$peer port=$port user=$mon_user passfile=$tmp/pgpass connect_timeout=10 options='-c default_transaction_read_only=on'"
[[ -n $dbname ]] && conninfo+=" dbname=$dbname"

# primary_query <sql>: one SELECT on the primary; rows on stdout, psql's error in $tmp/psql.err.
# env -i keeps libpq from picking up a password or host from the environment.
primary_query() {
  env -i "$psql_bin" -X -q -A -t -F '|' -v ON_ERROR_STOP=1 -d "$conninfo" -c "$1" 2>"$tmp/psql.err"
}

case $sync_mode in
  async)
    report INFO sync_mode async "async: no standby required (RPO > 0); replication checks skipped"
    ;;
  vps)
    report INFO sync_mode vps "vps: checking standbys ${names[*]} on $peer:$port"
    if ! version=$(primary_query "select current_setting('server_version_num')"); then
      report FAIL primary_connect "$peer:$port" "cannot query the primary $peer:$port as $mon_user: $(head -n 1 "$tmp/psql.err")"
    else
      major=$((version / 10000))
      if [[ $major -eq $pg_major ]]; then
        report PASS primary_version "$major" "PostgreSQL $major"
      else
        report FAIL primary_version "$major" "PostgreSQL $major on the primary, want $pg_major"
      fi
      for n in "${names[@]}"; do
        row=$(primary_query "select r.sync_state, pg_wal_lsn_diff(pg_current_wal_lsn(), r.flush_lsn)::bigint,
            floor(extract(epoch from now() - r.reply_time))::bigint,
            (select pg_wal_lsn_diff(pg_current_wal_lsn(), s.restart_lsn)::bigint
               from pg_replication_slots s where s.slot_name = 'slot_$n')
          from (select 1) one
          left join lateral (select * from pg_stat_replication where application_name = '$n'
                              order by reply_time desc nulls last limit 1) r on true") || {
          report FAIL "sync_state[$n]" "" "cannot query the primary: $(head -n 1 "$tmp/psql.err")"
          continue
        }
        IFS='|' read -r state flush_lag reply_age slot_lag <<<"$row"
        if [[ -z $state ]]; then
          report FAIL "sync_state[$n]" "" "standby absent (no pg_stat_replication row for application_name=$n)"
        else
          if [[ $state == sync || $state == quorum ]]; then
            report PASS "sync_state[$n]" "$state" "$state"
          else
            report FAIL "sync_state[$n]" "$state" "$state (want sync or quorum)"
          fi
          if [[ -z $flush_lag ]]; then
            report FAIL "idle_lag[$n]" "" "no flush_lsn reported"
          elif [[ $flush_lag -lt $idle_lag_max_bytes ]]; then
            report PASS "idle_lag[$n]" "$flush_lag" "$flush_lag bytes"
          else
            report FAIL "idle_lag[$n]" "$flush_lag" "$flush_lag bytes, want < $idle_lag_max_bytes"
          fi
          if [[ -z $reply_age ]]; then
            report FAIL "reply_age[$n]" "" "no reply_time reported"
          elif [[ $reply_age -gt $reply_age_max_s ]]; then
            report FAIL "reply_age[$n]" "$reply_age" "$reply_age s since the last reply: absent > $((reply_age_max_s / 60)) min"
          else
            report PASS "reply_age[$n]" "$reply_age" "$reply_age s"
          fi
        fi
        if [[ -z $slot_lag ]]; then
          report FAIL "slot_lag[slot_$n]" "" "slot slot_$n absent or has no restart_lsn"
        elif [[ $slot_lag -gt $slot_lag_max_bytes ]]; then
          report FAIL "slot_lag[slot_$n]" "$slot_lag" "$slot_lag bytes, want <= $slot_lag_max_bytes"
        else
          report PASS "slot_lag[slot_$n]" "$slot_lag" "$slot_lag bytes"
        fi
      done
    fi
    ;;
  *)
    report FAIL sync_mode "$sync_mode" "$sync_mode: reserved/unsupported (04-lld/02-w2-standby.md §2)"
    ;;
esac

# fsync: repeated pg_test_fsync runs; each gives the fdatasync usecs/op of one 8kB write.
fsync_file="$fsync_dir/toolaah-pg_test_fsync.$$.tmp"
fsync_err=""
: >"$tmp/fsync_usecs"
for ((i = 1; i <= fsync_runs; i++)); do
  if ! run_out=$(pg_test_fsync -f "$fsync_file" -s 1 2>&1); then
    fsync_err="pg_test_fsync run $i failed: $(tail -n 1 <<<"$run_out")"
    break
  fi
  usecs=$(awk '/one 8kB write/ { s = 1 } s && $1 == "fdatasync" && /usecs\/op/ { print $(NF - 1); exit }' <<<"$run_out")
  if [[ ! $usecs =~ ^[0-9]+(\.[0-9]+)?$ ]]; then
    fsync_err="no fdatasync usecs/op in pg_test_fsync run $i"
    break
  fi
  printf '%s\n' "$usecs" >>"$tmp/fsync_usecs"
done
rm -f "$fsync_file"
awk '{ print $1 / 1000 }' "$tmp/fsync_usecs" >"$tmp/fsync_ms"
fsync_p50="" fsync_p99="" fsync_n=0
if [[ -n $fsync_err ]]; then
  report FAIL fsync "" "$fsync_err"
else
  fsync_n=$(wc -l <"$tmp/fsync_ms")
  fsync_p50=$(fmt "$(pctl 50 "$tmp/fsync_ms")")
  fsync_p99=$(fmt "$(pctl 99 "$tmp/fsync_ms")")
  if lt "$fsync_p50" "$fsync_p50_min_ms"; then
    report FAIL fsync_p50 "$fsync_p50" "$fsync_p50 ms < $fsync_p50_min_ms ms: cache is lying"
  else
    report PASS fsync_p50 "$fsync_p50" "$fsync_p50 ms ($fsync_n samples)"
  fi
  if gt "$fsync_p99" "$fsync_p99_max_ms"; then
    report FAIL fsync_p99 "$fsync_p99" "$fsync_p99 ms > $fsync_p99_max_ms ms: too slow"
  else
    report PASS fsync_p99 "$fsync_p99" "$fsync_p99 ms ($fsync_n samples)"
  fi
fi

# Disk write cache of the host block devices; write back needs power-loss protection.
cache_json=()
for f in /sys/block/*/queue/write_cache; do
  [[ -r $f ]] || continue
  dev=${f#/sys/block/}
  dev=${dev%%/*}
  case $dev in loop* | ram* | zram*) continue ;; esac
  mode=$(cat "$f")
  cache_json+=("$(json_str "$dev"): $(json_str "$mode")")
  report INFO "disk_write_cache[$dev]" "$mode" "$mode"
  if [[ $mode == "write back" ]]; then
    report FLAG "disk_write_cache[$dev]" "$mode" "write back: confirm power-loss protection and record it in disk_plp"
  fi
done

# Tailnet path to the primary: direct (no DERP) and RTT p99.
ping_out=$("$ts" ping -c "$ping_count" --until-direct=false "$peer" 2>&1) || true
ping_out=${ping_out//$'\r'/}
awk '/^pong from / && match($0, / in [0-9.]+(ms|s|µs|us)$/) {
       v = substr($0, RSTART + 4); u = v; sub(/[0-9.]+/, "", u); sub(/[a-zµ]+$/, "", v)
       if (u == "s") v *= 1000; else if (u != "ms") v /= 1000
       print v + 0 }' <<<"$ping_out" >"$tmp/rtt_ms"
rtt_n=$(wc -l <"$tmp/rtt_ms")
derp=$(grep -cE '^pong from .* via DERP\(' <<<"$ping_out" || true)
rtt_p50="" rtt_p99="" direct=false
if [[ $rtt_n -eq 0 ]]; then
  report FAIL tailnet_ping "$peer" "no pong from $peer: $(tail -n 1 <<<"$ping_out")"
else
  rtt_p50=$(fmt "$(pctl 50 "$tmp/rtt_ms")")
  rtt_p99=$(fmt "$(pctl 99 "$tmp/rtt_ms")")
  if [[ $derp -gt 0 ]]; then
    report FAIL tailnet_direct "$derp" "$derp of $rtt_n pongs via DERP: not direct"
  else
    direct=true
    report PASS tailnet_direct "$rtt_n" "direct ($rtt_n pongs, no DERP)"
  fi
  if gt "$rtt_p99" "$rtt_p99_max_ms"; then
    report FAIL rtt_p99 "$rtt_p99" "$rtt_p99 ms > $rtt_p99_max_ms ms (p50 $rtt_p50 ms, $rtt_n samples)"
  else
    report PASS rtt_p99 "$rtt_p99" "$rtt_p99 ms (p50 $rtt_p50 ms, $rtt_n samples)"
  fi
fi

commit_wait=""
if [[ -n $rtt_p99 && -n $fsync_p99 ]]; then
  commit_wait=$(fmt "$(awk -v a="$rtt_p99" -v b="$fsync_p99" 'BEGIN { print a + b }')")
  if gt "$commit_wait" "$commit_wait_flag_ms"; then
    report FLAG commit_wait "$commit_wait" "$commit_wait ms (RTT p99 + fsync p99) > $commit_wait_flag_ms ms: notify Lakshmana"
  else
    report INFO commit_wait "$commit_wait" "$commit_wait ms (RTT p99 + fsync p99)"
  fi
fi

measured_pass=false
[[ $fails -eq 0 ]] && measured_pass=true
checks_body=$(IFS=,; printf '%s' "${checks[*]}")
cache_body=$(IFS=,; printf '%s' "${cache_json[*]:-}")
{
  printf '{\n'
  printf '  "generated_at": %s,\n' "$(json_str "$(date -u +%Y-%m-%dT%H:%M:%SZ)")"
  printf '  "hostname": %s,\n' "$(json_str "$hostname")"
  printf '  "host_kind": %s,\n' "$(json_str "$host_kind")"
  printf '  "sync_mode": %s,\n' "$(json_str "$sync_mode")"
  printf '  "peer": %s,\n' "$(json_str "$peer")"
  printf '  "rtt_ms": {"p50": %s, "p99": %s, "samples": %s},\n' "$(json_num "$rtt_p50")" "$(json_num "$rtt_p99")" "$rtt_n"
  printf '  "direct": %s,\n' "$direct"
  printf '  "fsync_ms": {"p50": %s, "p99": %s, "samples": %s},\n' "$(json_num "$fsync_p50")" "$(json_num "$fsync_p99")" "$fsync_n"
  printf '  "commit_wait_ms": %s,\n' "$(json_num "$commit_wait")"
  printf '  "disk_write_cache": {%s},\n' "$cache_body"
  printf '  "checks": [%s],\n' "$checks_body"
  # Operator attestations (gates.md G-VPS): filled in by hand after the run under load.
  printf '  "same_city": null,\n'
  printf '  "under_load": null,\n'
  printf '  "nested_virt_confirmed": null,\n'
  printf '  "separate_host_approved_by_dipen": null,\n'
  printf '  "disk_plp": null,\n'
  printf '  "measured_pass": %s,\n' "$measured_pass"
  # Stays false until every attestation the gate needs is filled in and true.
  printf '  "gate_complete": false\n'
  printf '}\n'
} >"$out"
echo "INFO gvps.json written to $out (attestation fields are null; see ops/standby/README.md)"

if [[ $fails -gt 0 ]]; then
  exit 1
fi
exit 0
}
