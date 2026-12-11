#!/usr/bin/env bash
# toolaah G7 C2 non-AI paths bench (U3.12a, M35/M36): 04-lld/03-w3.md §3 row
# U3.12a, §1.3 evidence, §4 claim/lease asserts, §5 budget.
#
#   bash ops/bench/c2/a/run.sh [--config <file>] [--out <dir>] [--n <int>]
#
# Checks GET <core_url>/readyz and that all five drivers resolve, then runs the
# drivers one after another (code, file, ui_save, reallot, dashboard) as
# "<command> --n <N>" under a 2 h watchdog and GNU time. Each stdout line of a
# driver is a latency in ms or "ASSERT <name> PASS|FAIL" (README.md). Gates
# n >= 1000 and p95 per path against NFR-1 / NFR-2; p99 is recorded only.
# The run log goes to stdout; <out>/summary.json is written atomically on every
# run that gets past argument parsing, pass or not.
# Config: key=value lines, # comments and blank lines. Parsed, never sourced.
# Reads no environment variables for behaviour.
#
# Exit codes: 0 pass, 1 any pass rule failed, 2 usage error (no summary.json).
set -euo pipefail

UNIT=U3.12a
N_MIN=1000
WALL_CAP_S=7200
RSS_CAP_MB=512
READYZ_MAX_TIME_S=10
TIME_BIN=/usr/bin/time
PATHS=(code file ui_save reallot dashboard)
declare -A OWNER=([code]=U3.02a [file]=U3.02a [ui_save]=U3.02c [reallot]=U3.02c [dashboard]=U3.02c)
declare -A TARGET=([code]=6000 [file]=15000 [ui_save]=300 [reallot]=1500 [dashboard]=1000)

KEYS=(core_url compose_project driver.code driver.file driver.ui_save driver.reallot
  driver.dashboard curl_bin docker_bin wall_cap_s)
declare -A DEFAULTS=(
  [compose_project]=toolaah
  [driver.code]=''
  [driver.file]=''
  [driver.ui_save]=''
  [driver.reallot]=''
  [driver.dashboard]=''
  [curl_bin]=curl
  [docker_bin]=docker
  [wall_cap_s]=$WALL_CAP_S
)

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../../../.." && pwd)

usage() {
  cat <<'EOF'
Usage: bash ops/bench/c2/a/run.sh [--config <file>] [--out <dir>] [--n <int>]
       bash ops/bench/c2/a/run.sh --help

G7 C2 bench, non-AI paths (U3.12a): code, file, UI save, re-allot, dashboard,
n samples each, run one after another. Pass needs n >= 1000 on every path,
every driver exit 0, no ASSERT ... FAIL, wall <= 2 h, peak RSS <= 512 MB and
p95 within NFR-1 / NFR-2: code 6000, file 15000, ui_save 300, reallot 1500,
dashboard 1000 ms. p99 is recorded, labelled, never gated.

  --config <file>   default ops/bench/c2/a/c2a.conf
  --out <dir>       default evidence/g7-c2a; summary.json is written there
  --n <int>         samples per path, default 1000 (below 1000 never passes)

Config keys (key=value; # comments; parsed, never sourced):
  core_url           required  core base URL; preflight GETs <core_url>/readyz
  compose_project    default toolaah; image_digests come from its containers
  driver.code        driver command line (owner U3.02a)
  driver.file        driver command line (owner U3.02a)
  driver.ui_save     driver command line (owner U3.02c)
  driver.reallot     driver command line (owner U3.02c)
  driver.dashboard   driver command line (owner U3.02c)
  curl_bin           default curl
  docker_bin         default docker
  wall_cap_s         default 7200; watchdog, 1..7200

Driver contract: run as "<command> --n <N>" from the repo root, words split
on spaces without a shell. Each stdout line is a latency in ms (a non-negative
number) or "ASSERT <name> PASS|FAIL". A non-zero exit fails the run.
Exit codes: 0 pass, 1 a pass rule failed, 2 usage error.
EOF
}

# die <reason>: usage error; one line on stderr, exit 2, no summary.json.
die() {
  echo "c2a: $1" >&2
  exit 2
}

# ---- arguments --------------------------------------------------------------
config=$here/c2a.conf
out=$root/evidence/g7-c2a
n=1000
while (($# > 0)); do
  case $1 in
    --help)
      usage
      exit 0
      ;;
    --config | --out | --n)
      (($# >= 2)) && [[ -n $2 ]] || die "$1 needs a value"
      case $1 in
        --config) config=$2 ;;
        --out) out=$2 ;;
        --n) n=$2 ;;
      esac
      shift 2
      ;;
    *) die "unknown argument: $1 (see --help)" ;;
  esac
done
[[ $n =~ ^[0-9]+$ ]] && ((10#$n >= 1)) || die "--n must be a positive integer"
n=$((10#$n))
mkdir -p "$out" || die "cannot create --out dir: $out"

start_ns=$(date +%s%N)
tmp=$(mktemp -d)
summary_tmp=''
cleanup() {
  rm -rf "$tmp"
  [[ -z $summary_tmp ]] || rm -f "$summary_tmp"
}
trap cleanup EXIT

log() { printf 'c2a: %s\n' "$*"; }
failures=()
fail() {
  failures+=("$1")
  log "FAIL $1"
}
elapsed_s() { echo $((($(date +%s%N) - start_ns) / 1000000000)); }

# ---- config (parsed line by line, never sourced) ----------------------------
declare -A cfg=()
config_ok=true
if [[ -f $config && -r $config ]]; then
  lineno=0
  while IFS= read -r line || [[ -n $line ]]; do
    lineno=$((lineno + 1))
    line=${line%$'\r'}
    [[ $line =~ ^[[:space:]]*(#.*)?$ ]] && continue
    if [[ ! $line =~ ^([a-z_]+(\.[a-z_]+)?)=(.*)$ ]]; then
      fail "config: $config:$lineno: not a key=value line"
      config_ok=false
      continue
    fi
    key=${BASH_REMATCH[1]}
    if [[ " ${KEYS[*]} " != *" $key "* ]]; then
      fail "config: $config:$lineno: unknown key $key"
      config_ok=false
    elif [[ -v cfg[$key] ]]; then
      fail "config: $config:$lineno: duplicate key $key"
      config_ok=false
    else
      cfg[$key]=${BASH_REMATCH[3]}
    fi
  done <"$config"
else
  fail "config: file not found or not readable: $config"
  config_ok=false
fi
for key in "${!DEFAULTS[@]}"; do
  [[ -v cfg[$key] ]] || cfg[$key]=${DEFAULTS[$key]}
done
if $config_ok; then
  if [[ -z ${cfg[core_url]:-} ]]; then
    fail "config: $config: missing required key core_url"
    config_ok=false
  fi
  if [[ ! ${cfg[compose_project]} =~ ^[a-z0-9][a-z0-9_-]*$ ]]; then
    fail "config: $config: compose_project must match [a-z0-9][a-z0-9_-]*"
    config_ok=false
  fi
  if [[ ! ${cfg[wall_cap_s]} =~ ^[0-9]+$ ]] || ((10#${cfg[wall_cap_s]} < 1 || 10#${cfg[wall_cap_s]} > WALL_CAP_S)); then
    fail "config: $config: wall_cap_s must be 1..$WALL_CAP_S"
    config_ok=false
  fi
fi
log "config $config; n $n; out $out"
((n >= N_MIN)) || fail "--n $n below $N_MIN: p99 needs n >= $N_MIN, the run cannot pass"

# resolves <word>: true when <word> names an executable (relative to the repo root).
resolves() {
  if [[ $1 == */* ]]; then
    (cd "$root" && [[ -f $1 && -x $1 ]])
  else
    type -P -- "$1" >/dev/null 2>&1
  fi
}

# ---- preflight --------------------------------------------------------------
stack_up=false
preflight_ok=false
digests=()
if $config_ok; then
  preflight_ok=true
  readyz_url=${cfg[core_url]%/}/readyz
  read -r -a curl_words <<<"${cfg[curl_bin]}"
  code=$("${curl_words[@]}" -s -o /dev/null -w '%{http_code}' --max-time "$READYZ_MAX_TIME_S" "$readyz_url" 2>/dev/null) || true
  if [[ $code == 200 ]]; then
    stack_up=true
    log "GET $readyz_url: 200"
  else
    fail "stack not up: GET $readyz_url gave ${code:-no answer}, not 200"
    preflight_ok=false
  fi
  for p in "${PATHS[@]}"; do
    read -r -a words <<<"${cfg[driver.$p]}"
    if ((${#words[@]} == 0)); then
      fail "driver missing: $p (owner ${OWNER[$p]}): driver.$p is empty"
      preflight_ok=false
    elif ! resolves "${words[0]}"; then
      fail "driver missing: $p (owner ${OWNER[$p]}): ${words[0]} is not an executable"
      preflight_ok=false
    fi
  done
  if [[ ! -x $TIME_BIN ]]; then
    fail "tool missing: $TIME_BIN (GNU time, for peak RSS)"
    preflight_ok=false
  fi
fi

# ---- image digests (stack up only) ------------------------------------------
if $stack_up; then
  read -r -a docker_words <<<"${cfg[docker_bin]}"
  proj=${cfg[compose_project]}
  if images=$("${docker_words[@]}" ps --filter "label=com.docker.compose.project=$proj" --format '{{.Image}}' 2>/dev/null | sort -u) && [[ -n $images ]]; then
    while IFS= read -r img; do
      if id=$("${docker_words[@]}" image inspect --format '{{.Id}}' "$img" 2>/dev/null) && [[ $id == sha256:* ]]; then
        digests+=("$img@$id")
      else
        fail "image digest unreadable: $img"
      fi
    done <<<"$images"
  else
    fail "image digests unreadable: no containers found for compose project $proj"
  fi
fi

# ---- measurement ------------------------------------------------------------
declare -A P_N=() P_50=() P_95=() P_99=() P_LABEL=()
declare -A asserts=()
child_rss_kb=0
for p in "${PATHS[@]}"; do
  P_N[$p]=null P_50[$p]=null P_95[$p]=null P_99[$p]=null P_LABEL[$p]=null
done

# pct <sorted file> <q>: nearest-rank percentile, rank = ceil(q * n / 100).
pct() {
  awk -v q="$2" '{ v[NR] = $0 } END { if (NR == 0) { print "null"; exit } r = int((q * NR + 99) / 100); print v[r < 1 ? 1 : r] }' "$1"
}

if $preflight_ok; then
  cap=$((10#${cfg[wall_cap_s]}))
  for p in "${PATHS[@]}"; do
    remaining=$((cap - $(elapsed_s)))
    if ((remaining <= 0)); then
      fail "cap exceeded: wall ${cap} s reached before driver $p started"
      break
    fi
    read -r -a words <<<"${cfg[driver.$p]}"
    log "run $p: ${words[*]} --n $n (watchdog ${remaining} s)"
    rc=0
    (cd "$root" && timeout -k 5 "$remaining" "$TIME_BIN" -f '%M' -o "$tmp/$p.rss" \
      "${words[@]}" --n "$n" >"$tmp/$p.out" 2>"$tmp/$p.err") || rc=$?
    if ((rc == 124 || rc == 137)) && (($(elapsed_s) >= cap)); then
      fail "cap exceeded: wall ${cap} s, driver $p killed by the watchdog"
      break
    fi
    ((rc == 0)) || fail "driver failed: $p exit $rc ($(tail -n 1 "$tmp/$p.err" 2>/dev/null | tr -d '\r'))"
    kb=$(tail -n 1 "$tmp/$p.rss" 2>/dev/null) || kb=''
    if [[ $kb =~ ^[0-9]+$ ]]; then
      ((kb <= child_rss_kb)) || child_rss_kb=$kb
    else
      fail "peak RSS unreadable for driver $p"
    fi
    : >"$tmp/$p.samples"
    : >"$tmp/$p.asserts"
    read -r bad first_bad < <(awk -v s="$tmp/$p.samples" -v a="$tmp/$p.asserts" '
      { sub(/\r$/, "") }
      /^(0|[1-9][0-9]*)(\.[0-9]+)?$/ { print > s; next }
      /^ASSERT [A-Za-z0-9_.:-]+ (PASS|FAIL)$/ { print $2, $3 > a; next }
      { bad++; if (!first) first = NR }
      END { print bad + 0, first + 0 }' "$tmp/$p.out")
    ((bad == 0)) || fail "driver output: $p line $first_bad is neither a ms sample nor ASSERT <name> PASS|FAIL ($bad such lines)"
    while read -r name res; do
      if [[ $res == FAIL ]]; then
        [[ ${asserts[$name]:-} == FAIL ]] || fail "assert failed: $name ($p)"
        asserts[$name]=FAIL
      elif [[ -z ${asserts[$name]:-} ]]; then
        asserts[$name]=PASS
      fi
    done <"$tmp/$p.asserts"
    sort -g "$tmp/$p.samples" >"$tmp/$p.sorted"
    count=$(wc -l <"$tmp/$p.sorted")
    P_N[$p]=$count
    P_50[$p]=$(pct "$tmp/$p.sorted" 50)
    P_95[$p]=$(pct "$tmp/$p.sorted" 95)
    P_99[$p]=$(pct "$tmp/$p.sorted" 99)
    if ((count >= N_MIN)); then P_LABEL[$p]='"non-indicative"'; else P_LABEL[$p]='"indicative"'; fi
    log "$p: n $count, p50 ${P_50[$p]} ms, p95 ${P_95[$p]} ms, p99 ${P_99[$p]} ms (nearest-rank), exit $rc"
    ((count >= N_MIN)) || fail "n below $N_MIN: $p n=$count"
    if [[ ${P_95[$p]} != null ]] && awk -v a="${P_95[$p]}" -v b="${TARGET[$p]}" 'BEGIN { exit !(a > b) }'; then
      fail "p95 over target: $p p95 ${P_95[$p]} ms > ${TARGET[$p]} ms"
    fi
  done
fi

# ---- caps -------------------------------------------------------------------
wall_ms=$((($(date +%s%N) - start_ns) / 1000000))
wall_s=$(awk -v ms="$wall_ms" 'BEGIN { printf "%.1f", ms / 1000 }')
((wall_ms <= WALL_CAP_S * 1000)) || fail "cap exceeded: wall $wall_s s > $WALL_CAP_S s"
self_kb=$(awk '/^VmHWM:/ { print $2 }' "/proc/$$/status")
max_kb=$((self_kb > child_rss_kb ? self_kb : child_rss_kb))
rss_mb=$(awk -v kb="$max_kb" 'BEGIN { printf "%.1f", kb / 1024 }')
((max_kb <= RSS_CAP_MB * 1024)) || fail "cap exceeded: rss $rss_mb MB > $RSS_CAP_MB MB"
log "wall $wall_s s; runner peak RSS $rss_mb MB"

# ---- summary.json -------------------------------------------------------------
commit=$(git -C "$root" rev-parse HEAD 2>/dev/null) || commit=''
[[ -n $commit ]] || fail "commit unknown: git rev-parse HEAD failed"
if ((${#failures[@]} == 0)); then pass=true; else pass=false; fi

json_str() {
  local s=$1
  s=${s//\\/\\\\}
  s=${s//\"/\\\"}
  s=${s//$'\t'/\\t}
  s=${s//$'\r'/}
  printf '"%s"' "$s"
}
join_json() {
  # join_json <json values...>: comma-separated.
  local out='' v
  for v in "$@"; do out+="${out:+, }$v"; done
  printf '%s' "$out"
}

digests_json=()
for d in "${digests[@]}"; do digests_json+=("$(json_str "$d")"); done
failures_json=()
for f in "${failures[@]}"; do failures_json+=("$(json_str "$f")"); done
asserts_json=()
if ((${#asserts[@]} > 0)); then
  for name in $(printf '%s\n' "${!asserts[@]}" | sort); do
    asserts_json+=("$(json_str "$name"): \"${asserts[$name]}\"")
  done
fi
paths_json=()
for p in "${PATHS[@]}"; do
  paths_json+=("\"$p\": {\"n\": ${P_N[$p]}, \"p50_ms\": ${P_50[$p]}, \"p95_ms\": ${P_95[$p]}, \"p99_ms\": ${P_99[$p]}, \"p99_label\": ${P_LABEL[$p]}, \"p95_target_ms\": ${TARGET[$p]}}")
done

summary_tmp=$(mktemp "$out/.summary.json.XXXXXX")
{
  printf '{\n'
  printf '  "unit": "%s",\n' "$UNIT"
  printf '  "commit": %s,\n' "$(json_str "$commit")"
  printf '  "image_digests": [%s],\n' "$(join_json "${digests_json[@]}")"
  printf '  "pass": %s,\n' "$pass"
  printf '  "numbers": {\n'
  printf '    "paths": {\n'
  printf '      %s' "${paths_json[0]}"
  printf ',\n      %s' "${paths_json[@]:1}"
  printf '\n    },\n'
  printf '    "wall_s": %s,\n' "$wall_s"
  printf '    "runner_max_rss_mb": %s,\n' "$rss_mb"
  printf '    "asserts": {%s},\n' "$(join_json "${asserts_json[@]}")"
  printf '    "failures": [%s]\n' "$(join_json "${failures_json[@]}")"
  printf '  }\n}\n'
} >"$summary_tmp"
mv -f "$summary_tmp" "$out/summary.json"
summary_tmp=''
log "summary $out/summary.json; pass $pass"
$pass
