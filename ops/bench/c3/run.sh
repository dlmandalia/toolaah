#!/usr/bin/env bash
# U3.13 G7 C3 burst bench (04-lld/03-w3.md §3, 00-bench-hooks.md §2 F17), two configs:
#   config 1  normal stack: write burst, 5-edit re-allot burst, overload past ConcurrencyLimit
#   config 2  VPS outage: 3001 block, stay down, in-flight 3006, gated recovery, link flap
# Read-only against the stack apart from the bench's own writes; see ops/bench/c3/README.md.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../../.." && pwd)

usage() {
  cat <<'EOF'
Usage: bash ops/bench/c3/run.sh [--config <file>] [--config-only 1|2] [--out <dir>]

  --config <file>     key=value config (default: $TOOLAAH_C3_CONF, then ops/bench/c3/bench.conf)
  --config-only 1|2   run one config only (pass stays false)
  --out <dir>         evidence dir for summary.json (default: evidence/g7-c3)
  --help              print this text

Config keys (key=value, # comments, never sourced; "required" = no default):
  source              live | fakes (default: live); pass can be true only for live
  base_url            core API base, e.g. http://127.0.0.1:8080/v1 (required)
  readyz_url          readiness URL, e.g. http://127.0.0.1:8080/v1/readyz (required)
  save_trade_ids      comma list of >= 20 trade ids, one per parallel writer (required)
  save_body_file      PATCH /trades/{id} body for the burst saves; @ROUND@ = round (required)
  reallot_trade_id    trade for the re-allot PATCH and the 5-edit burst (required)
  edit_body_files     comma list of 5 PATCH bodies with different values (required)
  burst_rounds        write burst rounds (default: 50; 20 x 50 = 1,000 saves)
  edit_rounds         5-edit rounds (default: 40; 5 x 40 = 200 re-allots)
  hold_path           long-poll that holds a slot (default: /wa/outbox?wait_ms=20000)
  probe_path          fast probe request (default: /healthz)
  concurrency_limit   edge ConcurrencyLimit (default: 64)
  bridge_token_file   file holding the bridge bearer (required)
  claim_body_file     POST /wa/inbound body; @MSG_ID@ and @TS@ are filled in (required)
  claim_n             parallel claims in the write burst (default: 20)
  race_bar_path       path of the bar allocation race, e.g. /allotments/manual (required)
  race_bar_body_file  body that allocates one bar (required)
  race_do_path        path of the doc number race, e.g. /dos (required)
  race_do_body_file   body of one DO create (required)
  race_n              parallel requests per race (default: 20)
  psql_bin            psql binary (default: psql)
  pg_dsn              primary DSN for read-only queries (required)
  standby_app_name    pg_stat_replication application_name of the standby (default: vps)
  docker_bin          docker binary (default: docker)
  core_container      core container for docker stats (default: toolaah-core-1)
  rss_steady_mb       steady RSS flag line in MB (default: 665)
  rss_alarm_mb        peak RSS that fails the gate in MB (default: 850)
  outage_cmd          command that cuts the VPS standby off, split on spaces (config 2)
  restore_cmd         command that brings it back, split on spaces (config 2)
  recovery_timeout_s  max seconds from restore to ready (default: 300)
  curl_bin            curl binary (default: curl)
  images              comma list of images whose digests go in summary.json (default: none)

Exit: 0 every gate run is PASS, 1 a gate FAILED, 2 usage or config error, 3 a tool failed.
EOF
}

keys=(source base_url readyz_url save_trade_ids save_body_file reallot_trade_id edit_body_files
  burst_rounds edit_rounds hold_path probe_path concurrency_limit bridge_token_file claim_body_file
  claim_n race_bar_path race_bar_body_file race_do_path race_do_body_file race_n psql_bin pg_dsn
  standby_app_name docker_bin core_container rss_steady_mb rss_alarm_mb outage_cmd restore_cmd
  recovery_timeout_s curl_bin images)
declare -A cfg=(
  [source]=live [burst_rounds]=50 [edit_rounds]=40 [hold_path]='/wa/outbox?wait_ms=20000'
  [probe_path]=/healthz [concurrency_limit]=64 [claim_n]=20 [race_n]=20 [psql_bin]=psql
  [standby_app_name]=vps [docker_bin]=docker [core_container]=toolaah-core-1 [rss_steady_mb]=665
  [rss_alarm_mb]=850 [outage_cmd]='' [restore_cmd]='' [recovery_timeout_s]=300 [curl_bin]=curl
  [images]=''
)
required=(base_url readyz_url save_trade_ids save_body_file reallot_trade_id edit_body_files
  bridge_token_file claim_body_file race_bar_path race_bar_body_file race_do_path race_do_body_file pg_dsn)
numeric=(burst_rounds edit_rounds concurrency_limit claim_n race_n rss_steady_mb rss_alarm_mb recovery_timeout_s)

die() {
  echo "run.sh: $*" >&2
  exit 2
}
fatal() {
  echo "run.sh: $*" >&2
  exit 3
}

conf=${TOOLAAH_C3_CONF:-$here/bench.conf}
out=$repo/evidence/g7-c3
only=''
while (($#)); do
  case $1 in
    --help | -h)
      usage
      exit 0
      ;;
    --config) conf=${2:?}; shift ;;
    --config-only) only=${2:?}; shift ;;
    --out) out=${2:?}; shift ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
  shift
done
[[ -z $only || $only == 1 || $only == 2 ]] || die "--config-only takes 1 or 2"
[[ -f $conf ]] || die "no config file at $conf (pass --config or set TOOLAAH_C3_CONF)"

# Parse key=value lines; the file is data and is never sourced.
declare -A seen=()
lineno=0
while IFS= read -r line || [[ -n $line ]]; do
  lineno=$((lineno + 1))
  line=${line%$'\r'}
  [[ $line =~ ^[[:space:]]*(#|$) ]] && continue
  [[ $line =~ ^([a-z_]+)=(.*)$ ]] || die "$conf:$lineno: not key=value"
  k=${BASH_REMATCH[1]} v=${BASH_REMATCH[2]}
  [[ -v cfg[$k] || " ${required[*]} " == *" $k "* ]] || die "$conf:$lineno: unknown key $k"
  [[ -z ${seen[$k]:-} ]] || die "$conf:$lineno: duplicate key $k"
  seen[$k]=1
  cfg[$k]=$v
done <"$conf"
for k in "${required[@]}"; do
  [[ -n ${cfg[$k]:-} ]] || die "$conf: missing required key $k"
done
for k in "${numeric[@]}"; do
  [[ ${cfg[$k]} =~ ^[1-9][0-9]*$ ]] || die "$conf: $k is not a positive integer"
done
[[ ${cfg[source]} == live || ${cfg[source]} == fakes ]] || die "$conf: source must be live or fakes"
[[ ${cfg[standby_app_name]} =~ ^[A-Za-z0-9_.-]+$ ]] || die "$conf: bad standby_app_name"
IFS=, read -r -a save_ids <<<"${cfg[save_trade_ids]}"
((${#save_ids[@]} >= 20)) || die "$conf: save_trade_ids needs at least 20 ids"
IFS=, read -r -a edit_files <<<"${cfg[edit_body_files]}"
((${#edit_files[@]} == 5)) || die "$conf: edit_body_files needs exactly 5 files"
for id in "${save_ids[@]}" "${cfg[reallot_trade_id]}"; do
  [[ $id =~ ^[0-9]+$ ]] || die "$conf: trade id $id is not a number"
done
for f in "${cfg[save_body_file]}" "${edit_files[@]}" "${cfg[bridge_token_file]}" "${cfg[claim_body_file]}" \
  "${cfg[race_bar_body_file]}" "${cfg[race_do_body_file]}"; do
  [[ -r $f ]] || die "$conf: cannot read $f"
done

base=${cfg[base_url]%/}
curl_bin=${cfg[curl_bin]} psql_bin=${cfg[psql_bin]} docker_bin=${cfg[docker_bin]}
rid=${cfg[reallot_trade_id]}
limit=${cfg[concurrency_limit]}
run_id="c3-$(date +%s)-$$"
max_time=30

tmp=$(mktemp -d)
mkdir -p "$tmp/b" "$tmp/h" "$tmp/r" "$tmp/q"
bg=()
holds=()
outage_active=0

run_cmd() {
  # run_cmd <outage_cmd|restore_cmd>: the configured command, split on spaces, no shell.
  local argv
  read -r -a argv <<<"${cfg[$1]}"
  echo "run $1: ${cfg[$1]}"
  "${argv[@]}"
}
cleanup() {
  local p
  for p in "${bg[@]}" "${holds[@]}"; do kill "$p" 2>/dev/null || true; done
  if ((outage_active)); then
    outage_active=0
    echo "safety: restoring the VPS standby before exit"
    run_cmd restore_cmd || echo "safety: restore_cmd failed; restore the standby by hand" >&2
  fi
  rm -rf "$tmp"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# Bridge bearer: read from bridge_token_file only, handed to curl as a header file.
tok=$(head -n 1 "${cfg[bridge_token_file]}" | tr -d '\r\n')
[[ -n $tok ]] || die "${cfg[bridge_token_file]} is empty"
(umask 077 && printf 'Authorization: Bearer %s\n' "$tok" >"$tmp/auth.hdr")
unset tok

now() {
  local t=${EPOCHREALTIME/./}
  NOW=$((t / 1000))
}

# req <tag> <method> <url> <body|-> [header...]: one timed request. Writes
# "<http> <ms> <start_ms> <end_ms>" to $tmp/r/<tag>; body in $tmp/b, headers in $tmp/h.
req() {
  local tag=$1 method=$2 url=$3 body=$4 w code t s f t0 h
  shift 4
  local args=(-sS -o "$tmp/b/$tag" -D "$tmp/h/$tag" -w '%{http_code} %{time_total}' -X "$method" --max-time "$max_time")
  [[ $body == - ]] || args+=(-H 'Content-Type: application/json' --data-binary "@$body")
  for h in "$@"; do args+=(-H "$h"); done
  now
  t0=$NOW
  w=$("$curl_bin" "${args[@]}" "$url" 2>/dev/null) || true
  now
  code=${w%% *} t=${w##* }
  [[ $code =~ ^[0-9]{3}$ ]] || code=000
  [[ $t =~ ^[0-9]+(\.[0-9]+)?$ ]] || t=0
  s=${t%%.*} f=0000
  [[ $t == *.* ]] && f=${t#*.}0000
  printf '%s %s %s %s\n' "$code" $((10#$s * 1000 + 10#${f:0:3} + (10#${f:3:1} >= 5))) "$t0" "$NOW" >"$tmp/r/$tag"
}
res() { read -r R_CODE R_MS R_START R_END <"$tmp/r/$1"; }
# jnum <file> <key> / jstr <file> <key>: first top-level-looking JSON value for key.
jnum() { grep -oE "\"$2\"[[:space:]]*:[[:space:]]*-?[0-9]+" "$1" 2>/dev/null | head -n 1 | grep -oE -- '-?[0-9]+$' || true; }
jstr() { grep -oE "\"$2\"[[:space:]]*:[[:space:]]*\"[^\"]*\"" "$1" 2>/dev/null | head -n 1 | sed -E 's/.*"([^"]*)"$/\1/' || true; }
has_key() { grep -qE "\"$2\"[[:space:]]*:" "$1" 2>/dev/null; }

# pct <file> <p>: nearest-rank percentile (rank = ceil(p/100 * n)) of one number per line, or null.
pct() {
  sort -n "$1" 2>/dev/null | awk -v p="$2" '{a[NR] = $1} END {
    if (NR == 0) { print "null"; exit }
    r = int((p * NR + 99) / 100); if (r < 1) r = 1; print a[r] }'
}
count() { if [[ -s $1 ]]; then wc -l <"$1" | tr -d ' '; else echo 0; fi; }
maxof() { if [[ -s $1 ]]; then sort -n "$1" | tail -n 1; else echo null; fi; }

psqlq() {
  # psqlq <tag> <sql>: one read-only query, tagged /* c3:<tag> */; unaligned, tuples only.
  "$psql_bin" -X -A -t -q -v ON_ERROR_STOP=1 -d "${cfg[pg_dsn]}" -c "/* c3:$1 */ $2"
}
q() { psqlq "$@" || fatal "psql query $1 failed"; }

repl_sql="SELECT state || '|' || coalesce((extract(epoch FROM flush_lag) * 1000)::bigint, 0)
  FROM pg_stat_replication WHERE application_name = '${cfg[standby_app_name]}'"
# repl: sets REPL_STATE and REPL_LAG (ms) for the standby; state "none" when absent.
repl() {
  local r
  r=$(q repl "$repl_sql" | head -n 1)
  REPL_STATE=${r%%|*} REPL_LAG=${r##*|}
  [[ -n $r ]] || REPL_STATE=none REPL_LAG=''
}
caught_up() { [[ $REPL_STATE == streaming && $REPL_LAG =~ ^[0-9]+$ ]] && ((REPL_LAG <= 50)); }
show_sync() { q sync_names 'SHOW synchronous_standby_names' | head -n 1; }

# subst <src> <dst> <round> [msg_id]: fill @ROUND@, @MSG_ID@ and @TS@ in a body file.
subst() {
  sed -e "s/@ROUND@/$3/g" -e "s/@MSG_ID@/${4:-}/g" -e "s/@TS@/$(date -u +%Y-%m-%dT%H:%M:%SZ)/g" "$1" >"$2"
}

# version <trade id> <tag>: current version from GET /trades/{id} (body, then ETag) into $tmp/v/<id>.
version() {
  local v
  req "$2" GET "$base/trades/$1" -
  v=$(jnum "$tmp/b/$2" version)
  [[ -n $v ]] || v=$(grep -i '^etag:' "$tmp/h/$2" 2>/dev/null | tr -dc '0-9' || true)
  echo "${v:-0}" >"$tmp/v/$1"
}

rss_sample() {
  local u
  u=$("$docker_bin" stats --no-stream --format '{{.MemUsage}}' "${cfg[core_container]}" 2>/dev/null | head -n 1) || return 0
  u=${u%%/*}
  u=$(awk -v u="${u// /}" 'BEGIN {
    n = u + 0; s = u; sub(/^[0-9.]+/, "", s)
    if (s ~ /^(GiB|GB)$/) n *= 1024; else if (s ~ /^(KiB|kB|KB)$/) n /= 1024; else if (s == "B") n /= 1048576
    else if (s !~ /^(MiB|MB)$/) exit
    printf "%d", n + 0.5 }')
  [[ -n $u ]] || return 0
  now
  echo "$NOW $u" >>"$tmp/rss"
}
cw_sample() {
  local r
  r=$(psqlq repl "$repl_sql" 2>/dev/null | head -n 1) || return 0
  [[ $r == streaming\|* ]] && echo "${r##*|}" >>"$tmp/cw"
  return 0
}

failed=0
declare -A gates=()
# gate <name> <0 ok|1 fail> <detail>: one PASS/FAIL line.
gate() {
  if [[ $2 == 0 ]]; then
    echo "PASS $1 $3"
    gates[$1]=true
  else
    echo "FAIL $1 $3"
    gates[$1]=false
    failed=1
  fi
}
b() { [[ ${gates[$1]:-false} == true ]] && echo true || echo false; }
jn() { [[ -n ${1:-} && $1 != null ]] && echo "$1" || echo null; }

mkdir -p "$tmp/v"
pids=()
# burst <prefix> <round> [extra header for the re-allot PATCH]: read versions, then start
# the 20 saves and the 1 re-allot PATCH back to back in the background (pids in $pids).
burst() {
  local p=$1 r=$2 id v vp=()
  shift 2
  for id in "${save_ids[@]}" "$rid"; do
    version "$id" "${p}_v${r}_$id" &
    vp+=($!)
  done
  wait "${vp[@]}"
  subst "${cfg[save_body_file]}" "$tmp/save_$p$r.json" "$r"
  pids=()
  for id in "${save_ids[@]}"; do
    req "${p}_${r}_$id" PATCH "$base/trades/$id" "$tmp/save_$p$r.json" \
      "Idempotency-Key: $run_id-$p$r-$id" "If-Match: $(<"$tmp/v/$id")" &
    pids+=($!)
  done
  req "${p}_${r}_re" PATCH "$base/trades/$rid" "$tmp/save_$p$r.json" \
    "Idempotency-Key: $run_id-$p$r-re" "If-Match: $(<"$tmp/v/$rid")" "$@" &
  pids+=($!)
}

# claims <prefix> <n>: n parallel POST /wa/inbound with fresh msg ids (pids appended to $pids).
claims() {
  local i k
  for ((i = 1; i <= $2; i++)); do
    k="$run_id-$1$i"
    subst "${cfg[claim_body_file]}" "$tmp/claim_$1$i.json" 0 "$k"
    req "$1$i" POST "$base/wa/inbound" "$tmp/claim_$1$i.json" "@$tmp/auth.hdr" \
      "Idempotency-Key: $k" "X-Elapsed-Ms: 100" "X-Budget-Ms: 57850" &
    pids+=($!)
  done
}

# ---------------------------------------------------------------- config 1
c1_ran=0
save_p50=null save_p95=null save_p99=null save_n=0 indicative=true
re_p50=null re_p95=null re_n=0
busy_count=0 first_busy=null busy_below=false
claim_max=null claim_p95=null
lease_attempt=false lease_within=false lease_dup=false
rss_peak=null rss_steady=null rss_flag=false cw_p99=null cw_flag=false

config1() {
  c1_ran=1
  echo "== config 1: normal stack (standby ${cfg[standby_app_name]})"
  local r i id code n

  req pre_ready GET "${cfg[readyz_url]}" -
  res pre_ready
  repl
  if [[ $R_CODE != 200 || $REPL_STATE != streaming ]]; then
    gate precheck 1 "readyz HTTP $R_CODE, standby state $REPL_STATE (need 200 and streaming)"
    return 0
  fi
  gate precheck 0 "readyz 200, standby streaming, flush lag $REPL_LAG ms"

  (while :; do
    rss_sample
    cw_sample
    sleep 1
  done) &
  bg+=($!)

  # Phase A: write burst + claims + races.
  echo "-- phase A: ${#save_ids[@]} parallel saves + 1 re-allot x ${cfg[burst_rounds]} rounds"
  local a0 a1 stale=0 bad=0 mid=$(((cfg[burst_rounds] + 1) / 2))
  : >"$tmp/save_ms"
  now
  a0=$NOW
  for ((r = 1; r <= cfg[burst_rounds]; r++)); do
    burst a "$r"
    if ((r == 1)); then
      for ((i = 1; i <= cfg[race_n]; i++)); do
        req "rb$i" POST "$base${cfg[race_bar_path]}" "${cfg[race_bar_body_file]}" "Idempotency-Key: $run_id-rb$i" &
        pids+=($!)
        req "rd$i" POST "$base${cfg[race_do_path]}" "${cfg[race_do_body_file]}" "Idempotency-Key: $run_id-rd$i" &
        pids+=($!)
      done
    fi
    ((r == mid)) && claims c "${cfg[claim_n]}"
    wait "${pids[@]}"
    for id in "${save_ids[@]}" re; do
      res "a_${r}_$id"
      if ((R_CODE / 100 == 2)); then
        [[ $id == re ]] || echo "$R_MS" >>"$tmp/save_ms"
      elif [[ $R_CODE == 409 ]]; then
        stale=$((stale + 1))
      else
        bad=$((bad + 1))
        echo "save error: round $r trade ${id/re/$rid} HTTP $R_CODE $(jstr "$tmp/b/a_${r}_$id" code)"
      fi
    done
    rss_sample
    cw_sample
  done
  now
  a1=$NOW
  save_n=$(count "$tmp/save_ms")
  save_p50=$(pct "$tmp/save_ms" 50) save_p95=$(pct "$tmp/save_ms" 95) save_p99=$(pct "$tmp/save_ms" 99)
  ((save_n >= 1000)) && indicative=false
  local ind=''
  [[ $indicative == true ]] && ind=' (indicative, n < 1000)'
  echo "saves: n=$save_n p50=$save_p50 p95=$save_p95 p99=$save_p99 ms$ind; 409 stale=$stale; errors=$bad"
  if ((save_n > 0 && bad == 0 && save_p99 <= 500)); then
    gate save_p99 0 "p99 $save_p99 ms <= 500 ms, n=$save_n$ind"
  else
    gate save_p99 1 "p99 $save_p99 ms (limit 500), n=$save_n, errors=$bad"
  fi

  # Claim acquire.
  : >"$tmp/claim_ms"
  local cbad=0 cbusy=0
  for ((i = 1; i <= cfg[claim_n]; i++)); do
    res "c$i"
    echo "$R_MS" >>"$tmp/claim_ms"
    [[ $R_CODE == 202 || $R_CODE == 200 ]] || cbad=$((cbad + 1))
    [[ $(jnum "$tmp/b/c$i" code_num) == 3004 || $(jstr "$tmp/b/c$i" code) == BUSY ]] && cbusy=$((cbusy + 1))
  done
  claim_max=$(maxof "$tmp/claim_ms") claim_p95=$(pct "$tmp/claim_ms" 95)
  if ((cbad == 0 && cbusy == 0 && claim_max <= 250)); then
    gate claim_acquire 0 "max $claim_max ms <= 250 ms, p95 $claim_p95 ms, n=${cfg[claim_n]}, no BUSY"
  else
    gate claim_acquire 1 "max $claim_max ms (limit 250), BUSY=$cbusy, non-202=$cbad"
  fi

  # Claim / lease rows (03-w3.md §4, the parts a short run can see).
  local keys='' rows k att atts lease t0 exp d okk=0 okl=1 ok_a=1
  for ((i = 1; i <= cfg[claim_n]; i++)); do keys+="${keys:+,}'$run_id-c$i'"; done
  rows=$(q claims "SELECT key || '|' || attempt_id || '|' || attempts || '|' ||
    (extract(epoch FROM lease_until) * 1000)::bigint FROM msg_claim WHERE key IN ($keys)")
  declare -A atts_of=()
  while IFS='|' read -r k att atts lease; do
    [[ -n $k ]] || continue
    okk=$((okk + 1))
    atts_of[$k]=$atts
    [[ $att == 1 ]] || ok_a=0
    i=${k##*-c}
    res "c$i"
    exp=$((R_START + 62850 - 100))
    d=$((lease - exp))
    ((d < 0)) && d=$((-d))
    ((d <= 1000)) || {
      okl=0
      echo "lease: $k lease_until off by $d ms"
    }
  done <<<"$rows"
  ((okk == cfg[claim_n])) || {
    ok_a=0 okl=0
    echo "lease: $okk of ${cfg[claim_n]} msg_claim rows found"
  }
  k="$run_id-c1"
  req cdup POST "$base/wa/inbound" "$tmp/claim_c1.json" "@$tmp/auth.hdr" \
    "Idempotency-Key: $k" "X-Elapsed-Ms: 100" "X-Budget-Ms: 57850"
  res cdup
  local dup_ok=1
  [[ $R_CODE == 202 && $(jstr "$tmp/b/cdup" state) == IN_PROGRESS ]] || dup_ok=0
  rows=$(q claims "SELECT key || '|' || attempt_id || '|' || attempts || '|' ||
    (extract(epoch FROM lease_until) * 1000)::bigint FROM msg_claim WHERE key IN ('$k')")
  IFS='|' read -r _ _ atts _ <<<"$rows"
  [[ -n ${atts_of[$k]:-} && $atts == "${atts_of[$k]}" ]] || dup_ok=0
  ((ok_a)) && lease_attempt=true
  ((okl)) && lease_within=true
  ((dup_ok)) && lease_dup=true
  if ((ok_a && okl && dup_ok)); then
    gate claim_lease 0 "attempt_id 1, lease within 1 s of claim + (62.85 s - elapsed), duplicate 202 IN_PROGRESS with no re-run"
  else
    gate claim_lease 1 "attempt_id_1=$lease_attempt lease_within_1s=$lease_within dup_in_progress_no_rerun=$lease_dup (dup HTTP $R_CODE, attempts ${atts_of[$k]:-?} -> ${atts:-?})"
  fi
  echo "not_applicable: task_deadline_57_85s take_over sweeper holding_reply_45s (minute-long waits; U2.19 and e2e)"

  # Exactly one winner.
  local w2=0 w4=0 wx=0 dx=0 dup
  for ((i = 1; i <= cfg[race_n]; i++)); do
    res "rb$i"
    case $R_CODE in 2??) w2=$((w2 + 1)) ;; 4??) w4=$((w4 + 1)) ;; *) wx=$((wx + 1)) ;; esac
    res "rd$i"
    [[ $R_CODE == 2?? || $R_CODE == 4?? ]] || dx=$((dx + 1))
  done
  dup=$(q alloc_dup "SELECT count(*) FROM (SELECT bar_id FROM allocation WHERE state <> 'REVERSED'
    GROUP BY bar_id HAVING count(*) > 1) d" | head -n 1)
  if ((w2 == 1 && wx == 0 && dup == 0)); then
    gate one_winner_bar 0 "1 of ${cfg[race_n]} won, $w4 conflicts, 0 bars with 2 live allocations"
  else
    gate one_winner_bar 1 "$w2 of ${cfg[race_n]} won, $wx not 2xx/4xx, $dup bars with 2+ live allocations"
  fi
  dup=$(q doc_dup "SELECT count(*) FROM (SELECT kind, issuer_id, number FROM doc WHERE number IS NOT NULL
    GROUP BY kind, issuer_id, number HAVING count(*) > 1) d" | head -n 1)
  if ((dx == 0 && dup == 0)); then
    gate one_winner_doc_no 0 "0 duplicate (kind, issuer_id, number) after ${cfg[race_n]} parallel creates"
  else
    gate one_winner_doc_no 1 "$dup duplicate doc numbers, $dx creates not 2xx/4xx"
  fi

  # Phase B: 5-edit burst on one trade, SSE held open.
  echo "-- phase B: 5 edits x ${cfg[edit_rounds]} rounds on trade $rid"
  : >"$tmp/sse"
  "$curl_bin" -sS -N -o "$tmp/sse" --max-time 3600 -H 'Accept: text/event-stream' \
    "$base/trades/$rid/events" 2>/dev/null &
  local sse=$!
  bg+=($sse)
  sleep 0.3
  local b0 b1 e v off=() v5=() ebad=0 last_body
  now
  b0=$NOW
  for ((r = 1; r <= cfg[edit_rounds]; r++)); do
    off[r]=$(wc -c <"$tmp/sse")
    version "$rid" "bv$r"
    v=$(<"$tmp/v/$rid")
    for ((e = 1; e <= 5; e++)); do
      subst "${edit_files[e - 1]}" "$tmp/edit_$r$e.json" "$r"
      req "b_${r}_$e" PATCH "$base/trades/$rid" "$tmp/edit_$r$e.json" \
        "Idempotency-Key: $run_id-b$r-$e" "If-Match: $v"
      res "b_${r}_$e"
      if ((R_CODE / 100 != 2)); then
        ebad=$((ebad + 1))
        echo "edit error: round $r edit $e HTTP $R_CODE"
      fi
      n=$(jnum "$tmp/b/b_${r}_$e" version)
      [[ -n $n ]] || n=$(grep -i '^etag:' "$tmp/h/b_${r}_$e" 2>/dev/null | tr -dc '0-9' || true)
      v=${n:-$v}
    done
    v5[r]=$v
    last_body=$tmp/edit_${r}5.json
    for ((i = 0; i < 60; i++)); do
      sse_events "${off[r]}" "$(wc -c <"$tmp/sse")" | awk -v v="$v" '$1 == "DONE" && $2 >= v {f = 1} END {exit !f}' && break
      sleep 0.05
    done
    sleep 0.2
  done
  now
  b1=$NOW
  off[r]=$(wc -c <"$tmp/sse")
  kill "$sse" 2>/dev/null || true
  local lw=1 lastv
  for ((r = 1; r <= cfg[edit_rounds]; r++)); do
    lastv=$(sse_events "${off[r]}" "${off[r + 1]}" | awk '$1 == "DONE" {v = $2} END {print v}')
    if [[ -z $lastv ]] || ((lastv < v5[r])); then
      lw=0
      echo "latest-wins: round $r last DONE version ${lastv:-none} < 5th edit version ${v5[r]}"
    fi
  done
  for ((i = 0; i < 30; i++)); do
    req bfinal GET "$base/trades/$rid" -
    [[ $(jstr "$tmp/b/bfinal" reallot_state) == DONE ]] && break
    sleep 0.1
  done
  if ! python3 -I -c 'import json, sys
b = json.load(open(sys.argv[1])); g = json.load(open(sys.argv[2]))
sys.exit(0 if g.get("reallot_state") == "DONE" and all(g.get(k) == v for k, v in b.items()) else 1)' \
    "$last_body" "$tmp/b/bfinal" 2>/dev/null; then
    lw=0
    echo "latest-wins: GET /trades/$rid does not show the 5th edit with reallot_state DONE"
  fi
  ((ebad == 0)) || lw=0
  if ((lw)); then
    gate reallot_latest_wins 0 "every round ends on a DONE at or past the 5th edit's version; GET shows the 5th edit"
    reallot_latest_wins=true
  else
    gate reallot_latest_wins 1 "a stale version was shown last (or an edit failed: $ebad)"
  fi
  q reallot "SELECT t_visible - t_commit FROM metric_latency WHERE t_alloc_commit IS NOT NULL
    AND t_visible IS NOT NULL AND t_commit BETWEEN $b0 AND $b1" | grep -E '^-?[0-9]+$' >"$tmp/re_ms" || true
  re_n=$(count "$tmp/re_ms")
  re_p50=$(pct "$tmp/re_ms" 50) re_p95=$(pct "$tmp/re_ms" 95)
  echo "re-allot visible (metric_latency t_visible - t_commit): n=$re_n p50=$re_p50 p95=$re_p95 ms"
  if ((re_n > 0 && re_p95 <= 1500)); then
    gate reallot_p95 0 "p95 $re_p95 ms <= 1500 ms, n=$re_n"
  else
    gate reallot_p95 1 "p95 $re_p95 ms (limit 1500), n=$re_n"
  fi

  # Phase C: overload past ConcurrencyLimit.
  echo "-- phase C: hold slots on ${cfg[hold_path]}, probe ${cfg[probe_path]} (limit $limit)"
  local obad=0 noretry=0 at
  hold_to() {
    while ((${#holds[@]} < $1)); do
      "$curl_bin" -sS -o /dev/null --max-time 60 -H "@$tmp/auth.hdr" "$base${cfg[hold_path]}" 2>/dev/null &
      holds+=($!)
    done
    sleep 0.5
    local p
    for p in "${holds[@]}"; do kill -0 "$p" 2>/dev/null || return 1; done
  }
  probe() {
    at=$((${#holds[@]} + 1))
    req "o$at" GET "$base${cfg[probe_path]}" -
    res "o$at"
    if [[ $R_CODE == 503 && ($(jstr "$tmp/b/o$at" code) == BUSY || $(jnum "$tmp/b/o$at" code_num) == 3004) ]]; then
      busy_count=$((busy_count + 1))
      [[ $first_busy == null ]] && first_busy=$at
      has_key "$tmp/b/o$at" retry_after_ms || noretry=$((noretry + 1))
      echo "probe at $at in flight: 503 BUSY"
      return 0
    fi
    echo "probe at $at in flight: HTTP $R_CODE"
    return 1
  }
  local ramp=$((limit / 2)) okc=1
  for n in "$ramp" $((limit - 1)) "$limit"; do
    if ! hold_to "$n"; then
      okc=0
      echo "overload: a hold returned before the probe at $((n + 1)) (not in flight)"
      break
    fi
    if probe; then
      ((at <= limit)) && busy_below=true
    elif ((at > limit)); then
      okc=0
      echo "overload: no BUSY at $at in flight"
    fi
  done
  for i in "${holds[@]}"; do kill "$i" 2>/dev/null || true; done
  wait "${holds[@]}" 2>/dev/null || true
  holds=()
  if ((okc == 1)) && [[ $busy_below == false ]] && ((noretry == 0 && busy_count > 0)); then
    gate overload 0 "BUSY first at $first_busy in flight (limit $limit), with retry_after_ms"
  else
    gate overload 1 "busy_below_limit=$busy_below first_busy_inflight=$first_busy busy_count=$busy_count missing retry_after_ms=$noretry"
  fi

  kill "${bg[@]}" 2>/dev/null || true
  # RSS and commit-wait.
  local peak
  if [[ -s $tmp/rss ]]; then
    rss_peak=$(awk '{print $2}' "$tmp/rss" | sort -n | tail -n 1)
    awk -v m=$(((a0 + a1) / 2)) -v e="$a1" '$1 >= m && $1 <= e {print $2}' "$tmp/rss" >"$tmp/rss_steady"
    [[ -s $tmp/rss_steady ]] || awk '{print $2}' "$tmp/rss" >"$tmp/rss_steady"
    rss_steady=$(pct "$tmp/rss_steady" 50)
    echo "core RSS: peak $rss_peak MB, steady $rss_steady MB ($(count "$tmp/rss") samples)"
    if ((rss_steady > cfg[rss_steady_mb])); then
      echo "FLAG RSS steady $rss_steady MB > ${cfg[rss_steady_mb]} MB"
      rss_flag=true
    fi
    if ((rss_peak < cfg[rss_alarm_mb])); then
      gate rss_peak 0 "peak $rss_peak MB < ${cfg[rss_alarm_mb]} MB"
    else
      gate rss_peak 1 "peak $rss_peak MB >= ${cfg[rss_alarm_mb]} MB"
    fi
  else
    gate rss_peak 1 "no RSS samples from ${cfg[docker_bin]} stats ${cfg[core_container]}"
  fi
  cw_p99=$(pct "$tmp/cw" 99)
  echo "commit-wait (flush_lag of ${cfg[standby_app_name]}): p99 $cw_p99 ms, n=$(count "$tmp/cw")"
  if [[ $cw_p99 != null ]] && ((cw_p99 > 50)); then
    echo "FLAG Lakshmana: commit-wait p99 $cw_p99 ms > 50 ms"
    cw_flag=true
  fi
}
reallot_latest_wins=false

# sse_events <from byte> <to byte>: "<STATE> <version>" per SSE data line in that range.
sse_events() {
  tail -c +$(($1 + 1)) "$tmp/sse" | head -c $(($2 - $1)) | awk '/^data:/ {
    s = ""; v = ""
    if (match($0, /"reallot_state"[ \t]*:[ \t]*"[A-Z]+"/)) { s = substr($0, RSTART, RLENGTH); gsub(/.*:[ \t]*"|"$/, "", s) }
    if (match($0, /"version"[ \t]*:[ \t]*[0-9]+/)) { v = substr($0, RSTART, RLENGTH); gsub(/[^0-9]/, "", v) }
    if (s != "" && v != "") print s, v }'
}

# ---------------------------------------------------------------- config 2
c2_ran=0
recovery_ms=null

outage() {
  outage_active=1
  now
  T_OUT=$NOW
  run_cmd outage_cmd || fatal "outage_cmd failed"
  now
  T_OUT_DONE=$NOW
}
restore() {
  run_cmd restore_cmd || fatal "restore_cmd failed"
  outage_active=0
}
# refused <tag>: the response is 503 with code_num 3001 (QUORUM_LOST).
refused() {
  res "$1"
  [[ $R_CODE == 503 && $(jnum "$tmp/b/$1" code_num) == 3001 ]]
}
# probe2 <tag>: one write probe + one /readyz; sets P_WRITE (http code) and P_READY.
probe2() {
  version "$rid" "${1}_v"
  subst "${cfg[save_body_file]}" "$tmp/save_$1.json" 0
  req "${1}_w" PATCH "$base/trades/$rid" "$tmp/save_$1.json" "Idempotency-Key: $run_id-$1" "If-Match: $(<"$tmp/v/$rid")"
  req "${1}_r" GET "${cfg[readyz_url]}" -
  res "${1}_w"
  P_WRITE=$R_CODE
  res "${1}_r"
  P_READY=$R_CODE
}
# wait_down: poll /readyz every 250 ms until 503 (the outage is seen), up to recovery_timeout_s.
wait_down() {
  local i
  for ((i = 0; i < cfg[recovery_timeout_s] * 4; i++)); do
    req down GET "${cfg[readyz_url]}" -
    res down
    [[ $R_CODE == 503 ]] && return 0
    sleep 0.25
  done
  return 1
}
# recover <tag> [norestore]: restore (unless norestore), then poll every 250 ms: a replication
# sample, /readyz and one write. Sets REC_OK, REC_MS, REC_GATED and OUTBOX_AT_READY.
recover() {
  local tag=$1 t0 i caught=0 wrote=0
  REC_OK=0 REC_MS=null REC_GATED=1 OUTBOX_AT_READY=''
  now
  t0=$NOW
  [[ ${2:-} == norestore ]] || restore
  for ((i = 1; i <= cfg[recovery_timeout_s] * 4; i++)); do
    repl
    caught_up && caught=1
    req "${tag}_r$i" GET "${cfg[readyz_url]}" -
    res "${tag}_r$i"
    if [[ $R_CODE == 200 ]]; then
      if ((!caught)); then
        REC_GATED=0
        echo "recovery: /readyz 200 while the standby is $REPL_STATE (lag ${REPL_LAG:-?} ms)"
      elif [[ $REC_MS == null ]]; then
        now
        REC_MS=$((NOW - t0))
        OUTBOX_AT_READY=$(q outbox_max 'SELECT coalesce(max(id), 0) FROM outbox' | head -n 1)
      fi
    fi
    version "$rid" "${tag}_v$i"
    subst "${cfg[save_body_file]}" "$tmp/save_${tag}$i.json" 0
    req "${tag}_w$i" PATCH "$base/trades/$rid" "$tmp/save_${tag}$i.json" \
      "Idempotency-Key: $run_id-$tag-w$i" "If-Match: $(<"$tmp/v/$rid")"
    res "${tag}_w$i"
    if ((R_CODE / 100 == 2)); then
      if ((!caught)); then
        REC_GATED=0
        echo "recovery: write HTTP $R_CODE while the standby is $REPL_STATE"
      else
        wrote=1
      fi
    fi
    if [[ $REC_MS != null ]] && ((wrote)); then
      REC_OK=1
      echo "recovery ($tag): ready after $REC_MS ms, first write accepted after a caught-up sample"
      return 0
    fi
    sleep 0.25
  done
  echo "recovery ($tag): not ready within ${cfg[recovery_timeout_s]} s"
}

config2() {
  c2_ran=1
  echo "== config 2: VPS outage"
  if [[ -z ${cfg[outage_cmd]} || -z ${cfg[restore_cmd]} ]]; then
    for g in block_3001 readyz_503_during_outage no_degrade stay_down inflight_3006 deadline_3006 \
      late_commit_not_done recovery_gated flap; do
      gate "$g" 1 "outage_cmd and restore_cmd must both be set for config 2"
    done
    return 0
  fi
  local sync0 sync1 r id n2xx=0 nbad=0 rz=1 i nd=1

  sync0=$(show_sync)
  echo "synchronous_standby_names before: '$sync0'"
  [[ -n $sync0 ]] || nd=0

  echo "-- block"
  outage
  wait_down || {
    rz=0
    echo "block: /readyz never went 503 within ${cfg[recovery_timeout_s]} s"
  }
  burst x 1
  wait "${pids[@]}"
  for id in "${save_ids[@]}" re; do
    res "x_1_$id"
    ((R_CODE / 100 == 2)) && n2xx=$((n2xx + 1))
    refused "x_1_$id" || nbad=$((nbad + 1))
  done
  req xr GET "${cfg[readyz_url]}" -
  res xr
  [[ $R_CODE == 503 ]] || rz=0
  if ((n2xx == 0 && nbad == 0)); then
    gate block_3001 0 "all $((${#save_ids[@]} + 1)) writes 503 / 3001 QUORUM_LOST, 0 x 2xx"
  else
    gate block_3001 1 "$n2xx writes 2xx, $nbad writes not 503 / 3001"
  fi
  sync1=$(show_sync)
  [[ $sync1 == "$sync0" ]] || {
    nd=0
    echo "no-degrade: synchronous_standby_names changed to '$sync1' during the outage"
  }

  echo "-- stay down"
  local sd=1
  for ((i = 1; i <= 5; i++)); do
    sleep 0.25
    probe2 "sd$i"
    refused "sd${i}_w" || sd=0
    [[ $P_READY == 503 ]] || {
      sd=0
      rz=0
    }
    echo "stay down probe $i: write HTTP $P_WRITE, readyz HTTP $P_READY"
  done
  ((sd)) && gate stay_down 0 "5 probes: writes 3001, /readyz 503" || gate stay_down 1 "a probe during the outage was not 3001 / 503"

  echo "-- recovery"
  local gated=1
  recover rec
  ((REC_GATED)) || gated=0
  recovery_ms=$REC_MS
  local rec_ok=$REC_OK

  echo "-- in-flight COMMIT and client deadline"
  local m1 m2 n3006=0 ibad=0
  m1=$(q outbox_max 'SELECT coalesce(max(id), 0) FROM outbox' | head -n 1)
  burst y 1 "X-Elapsed-Ms: 0" "X-Budget-Ms: 500"
  claims yc 3
  sleep 0.05
  outage
  wait "${pids[@]}"
  for id in "${save_ids[@]}"; do
    res "y_1_$id"
    local cn
    cn=$(jnum "$tmp/b/y_1_$id" code_num)
    if ((R_CODE / 100 == 2)); then
      ((R_END <= T_OUT)) || {
        ibad=$((ibad + 1))
        echo "in-flight: trade $id HTTP $R_CODE returned after the outage started"
      }
    elif [[ $R_CODE == 503 && $cn == 3006 ]]; then
      n3006=$((n3006 + 1))
    elif [[ $R_CODE == 503 && $cn == 3001 ]]; then
      :
    else
      ibad=$((ibad + 1))
      echo "in-flight: trade $id HTTP $R_CODE code_num ${cn:-none}"
    fi
  done
  if ((ibad == 0 && n3006 > 0)); then
    gate inflight_3006 0 "$n3006 in-flight saves 503 / 3006 HELD, none 2xx after the outage"
  else
    gate inflight_3006 1 "$ibad saves not 3006 / 3001 / early 2xx, $n3006 x 3006"
  fi
  res y_1_re
  if [[ $R_CODE == 503 && $(jnum "$tmp/b/y_1_re" code_num) == 3006 ]]; then
    gate deadline_3006 0 "request with X-Budget-Ms 500 expired in the outage: 503 / 3006 HELD"
  else
    gate deadline_3006 1 "deadline request HTTP $R_CODE code_num $(jnum "$tmp/b/y_1_re" code_num)"
  fi
  wait_down || true
  recover rec2
  ((REC_GATED)) || gated=0
  ((REC_OK)) || rec_ok=0
  m2=${OUTBOX_AT_READY:-$m1}
  sleep 1
  # Claims answered 2xx before the outage may finish legitimately; only the refused or held ones count.
  local keys="'-'" late
  for ((i = 1; i <= 3; i++)); do
    res "yc$i"
    ((R_CODE / 100 == 2)) || keys+=",'$run_id-yc$i'"
  done
  late=$(q late_done "SELECT (SELECT count(*) FROM msg_claim WHERE key IN ($keys) AND state = 'DONE')
    + (SELECT count(*) FROM outbox WHERE id > $m1 AND id <= $m2 AND state = 'DONE')" | head -n 1)
  if [[ $late == 0 ]]; then
    gate late_commit_not_done 0 "no msg_claim or outbox row of the in-flight requests is DONE"
  else
    gate late_commit_not_done 1 "$late msg_claim / outbox rows of the in-flight requests are DONE"
  fi

  echo "-- link flap"
  local fl=1
  outage
  restore
  probe2 flap
  refused flap_w || fl=0
  [[ $P_READY == 503 ]] || fl=0
  echo "flap probe: write HTTP $P_WRITE, readyz HTTP $P_READY"
  recover flaprec norestore
  ((REC_GATED)) || gated=0
  ((REC_OK)) || fl=0
  ((fl)) && gate flap 0 "outage + restore back to back: 3001 / 503, then gated recovery" ||
    gate flap 1 "flap probe write $P_WRITE readyz $P_READY, recovered=$REC_OK"

  sync1=$(show_sync)
  [[ $sync1 == "$sync0" ]] || {
    nd=0
    echo "no-degrade: synchronous_standby_names is '$sync1' after recovery"
  }
  ((nd)) && gate no_degrade 0 "synchronous_standby_names stayed '$sync0'" || gate no_degrade 1 "synchronous_standby_names changed or empty"
  ((rz)) && gate readyz_503_during_outage 0 "/readyz 503 for the whole outage" || gate readyz_503_during_outage 1 "/readyz was not 503 during the outage"
  if ((gated && rec_ok)); then
    gate recovery_gated 0 "readyz 200 and writes only after streaming with flush lag <= 50 ms; ready in $recovery_ms ms"
  else
    gate recovery_gated 1 "gated=$gated ready_within_timeout=$rec_ok"
  fi
}

# ---------------------------------------------------------------- run
echo "U3.13 C3 burst bench, source=${cfg[source]}, run $run_id"
echo "config: $conf"
[[ $only == 2 ]] || config1
[[ $only == 1 ]] || config2

digests=()
if [[ -n ${cfg[images]} ]]; then
  IFS=, read -r -a imgs <<<"${cfg[images]}"
  for img in "${imgs[@]}"; do
    if d=$("$docker_bin" image inspect --format '{{.Id}}' "$img" 2>/dev/null | head -n 1) && [[ -n $d ]]; then
      digests+=("$img@$d")
    else
      echo "image digest: $img not found"
    fi
  done
fi
commit=$(git -C "$repo" rev-parse HEAD 2>/dev/null || echo unknown)

pass=false
if [[ ${cfg[source]} == live ]] && ((failed == 0 && c1_ran && c2_ran)); then pass=true; fi

mkdir -p "$out"
dj=''
for d in "${digests[@]}"; do dj+="${dj:+, }\"$d\""; done
cat >"$out/summary.json" <<EOF
{
  "unit": "U3.13",
  "commit": "$commit",
  "image_digests": [$dj],
  "source": "${cfg[source]}",
  "pass": $pass,
  "numbers": {
    "config1": {
      "save_p50_ms": $(jn "$save_p50"),
      "save_p95_ms": $(jn "$save_p95"),
      "save_p99_ms": $(jn "$save_p99"),
      "save_n": $save_n,
      "indicative": $indicative,
      "reallot_visible_p50_ms": $(jn "$re_p50"),
      "reallot_visible_p95_ms": $(jn "$re_p95"),
      "reallot_n": $re_n,
      "reallot_latest_wins": $reallot_latest_wins,
      "busy_count": $busy_count,
      "first_busy_inflight": $(jn "$first_busy"),
      "busy_below_limit": $busy_below,
      "claim_acquire_max_ms": $(jn "$claim_max"),
      "claim_acquire_p95_ms": $(jn "$claim_p95"),
      "one_winner_bar": $(b one_winner_bar),
      "one_winner_doc_no": $(b one_winner_doc_no),
      "claim_lease_checks": {"attempt_id_1": $lease_attempt, "lease_within_1s": $lease_within, "dup_in_progress_no_rerun": $lease_dup},
      "not_applicable": ["task_deadline_57_85s", "take_over", "sweeper", "holding_reply_45s"],
      "rss_peak_mb": $(jn "$rss_peak"),
      "rss_steady_mb": $(jn "$rss_steady"),
      "rss_flag": $rss_flag,
      "commit_wait_p99_ms": $(jn "$cw_p99"),
      "commit_wait_flag": $cw_flag
    },
    "config2": {
      "block_3001": $(b block_3001),
      "readyz_503_during_outage": $(b readyz_503_during_outage),
      "no_degrade": $(b no_degrade),
      "stay_down": $(b stay_down),
      "flap": $(b flap),
      "inflight_3006": $(b inflight_3006),
      "deadline_3006": $(b deadline_3006),
      "late_commit_not_done": $(b late_commit_not_done),
      "recovery_gated": $(b recovery_gated),
      "recovery_ms": $(jn "$recovery_ms")
    }
  }
}
EOF
echo "summary: $out/summary.json (source=${cfg[source]}, pass=$pass)"
((failed == 0)) && echo "result: every gate run is PASS" || echo "result: a gate FAILED"
exit "$failed"
