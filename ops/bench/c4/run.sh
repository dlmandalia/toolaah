#!/usr/bin/env bash
# U3.14 G7 C4 AI burst bench (04-lld/03-w3.md §3, 00-bench-hooks.md §2 "AI burst (N1)").
#
#   bash ops/bench/c4/run.sh [--live] [--config <file>] [--out <dir>]
#
# Sends 4 AI-path WhatsApp messages at once through toolaah-gowa-stub, follows
# each to its reply, runs the operator's slow case for the 45 s holding reply,
# reads msg_claim / outbox / attempt records read-only and core RSS, and writes
# <out>/summary.json with the gates permits, fail_fast, reply_60s, holding_45s,
# claim_lease and rss. Default mode runs the same flow on ops/bench/c4/fakes
# (no network); --live or TOOLAAH_C4_LIVE=1 runs it on a real stack.
#
# The config is key=value lines with # comments; parsed, never sourced. Commands
# (*_cmd) are split on spaces and run as given, without a shell. Provider keys
# are never read. SQL is select-only, in a read-only psql session.
#
# Work dir files read by c4.py analyse: messages.tsv (<msg_id>\t<case>),
# hook-<msg_id>.json (stub /test/webhook answer), sends.json (last
# /test/sends), claims.json, outbox.json, attempts.jsonl or attempts.json,
# rss.txt (bytes per line) or rss.json, meta.txt (key=value).
#
# Exit codes: 0 every gate holds (pass also needs --live), 1 a gate failed or a
# stub/stack call failed, 2 usage or config error (no summary.json).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
py=(python3 -I "$here/c4.py")

declare -A DEFAULTS=(
  [stub_url]=''
  [burst_file]=''
  [chat_jid]=''
  [sender]=''
  [psql_bin]=psql
  [pg_dsn]=''
  [cloud_providers]=gpt-6-luna,claude-haiku
  [local_providers]=qwen
  [attempts_cmd]=''
  [slow_on_cmd]=''
  [slow_off_cmd]=''
  [slow_msgs]=1
  [rss_process]=core
  [rss_cmd]=''
  [curl_bin]=curl
  [docker_bin]=docker
  [images]=''
  [follow_s]=70
  [defects_dir]=defects
)
REQUIRED=(stub_url burst_file chat_jid sender pg_dsn)
NAME_RE='^[A-Za-z0-9._-]+$'
LIST_RE='^[A-Za-z0-9._-]+(,[A-Za-z0-9._-]+)*$'
IMAGES_RE='^[A-Za-z0-9._/:@-]+(,[A-Za-z0-9._/:@-]+)*$'

usage() {
  cat <<'EOF'
Usage: bash ops/bench/c4/run.sh [--live] [--config <file>] [--out <dir>]
       bash ops/bench/c4/run.sh --help

C4 AI burst bench (U3.14): 4 AI-path WhatsApp messages at once through
toolaah-gowa-stub, then the slow case; gates permits, fail_fast, reply_60s,
holding_45s, claim_lease and rss; writes <out>/summary.json.

  (default)        fakes mode: ops/bench/c4/fixtures/fakes.conf on
                   ops/bench/c4/fakes, no network; summary source "fakes",
                   pass false
  --live           live mode (same as TOOLAAH_C4_LIVE=1)
  --config <file>  live config; default $TOOLAAH_C4_CONF, then
                   ops/bench/c4/bench.conf; none found: exit 2
  --out <dir>      default evidence/g7-c4

Config keys (key=value; # comments; parsed, never sourced; relative paths are
from the repo root; *_cmd values are split on spaces and run without a shell):
  stub_url         required  gowa-stub base URL, e.g. http://127.0.0.1:18083
  burst_file       required  4 AI-path message texts, one per line
  chat_jid         required  chat the messages come from
  sender           required  sender JID
  psql_bin         default psql
  pg_dsn           required  Postgres DSN for read-only queries
  cloud_providers  default gpt-6-luna,claude-haiku
  local_providers  default qwen
  attempts_cmd     default none; prints attempt records as JSON lines
  slow_on_cmd      default none; slows the stack so a reply crosses 45 s
  slow_off_cmd     default none; required with slow_on_cmd
  slow_msgs        default 1
  rss_process      default core
  rss_cmd          default none; prints core RSS bytes (else metric_rss)
  curl_bin         default curl
  docker_bin       default docker
  images           default none; comma list of images whose digests are recorded
  follow_s         default 70; seconds to follow replies after each send
  defects_dir      default defects; where a live run writes D-560..D-569

Exit codes: 0 every gate holds, 1 a gate or a stub/stack call failed,
2 usage or config error (no summary.json written)
EOF
}

die() {
  echo "c4: $1" >&2
  exit "${2:-1}"
}

live=0
[[ ${TOOLAAH_C4_LIVE:-} == 1 ]] && live=1
config=''
out="$root/evidence/g7-c4"
while (($#)); do
  case $1 in
    --help) usage; exit 0 ;;
    --live) live=1; shift ;;
    --config) (($# >= 2)) || die "--config needs a file" 2; config=$2; shift 2 ;;
    --out) (($# >= 2)) || die "--out needs a dir" 2; out=$2; shift 2 ;;
    *) die "unknown argument $1 (see --help)" 2 ;;
  esac
done

work=''
slow_on_ran=0
slow_off_ran=0
rss_pid=''

run_cmd() {
  # run_cmd <command words> [args...]: run a config command without a shell.
  local -a w
  read -r -a w <<<"$1"
  shift
  "${w[@]}" "$@"
}

slow_off() {
  slow_off_ran=1
  echo "c4: slow case off: $slow_off_cmd"
  run_cmd "$slow_off_cmd" || {
    echo "c4: slow_off_cmd failed; undo the slow case by hand" >&2
    return 1
  }
}

stop_rss() {
  if [[ -n $rss_pid ]]; then
    kill "$rss_pid" 2>/dev/null || true
    wait "$rss_pid" 2>/dev/null || true
    rss_pid=''
  fi
}

cleanup() {
  if ((slow_on_ran && !slow_off_ran)); then slow_off || true; fi
  stop_rss
  if [[ -n $work ]]; then rm -rf "$work"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

work=$(mktemp -d)
if ((live)); then
  source_kind=live
  if [[ -z $config ]]; then
    config=${TOOLAAH_C4_CONF:-}
    [[ -n $config || ! -f $here/bench.conf ]] || config=$here/bench.conf
  fi
  [[ -n $config ]] || die "no live config: pass --config, set TOOLAAH_C4_CONF or create ops/bench/c4/bench.conf" 2
  [[ -f $config ]] || die "live config $config not found" 2
else
  source_kind=fakes
  [[ -z $config ]] || die "--config needs --live (default mode uses fixtures/fakes.conf)" 2
  mkdir -p "$work/fake/bin"
  cp "$here/fakes/"* "$work/fake/bin/"
  chmod +x "$work/fake/bin/"*
  cp "$here/fixtures/scenario-pass.json" "$work/fake/scenario.json"
  sed -e "s|@BIN@|$work/fake/bin|g" -e "s|@C4@|$here|g" "$here/fixtures/fakes.conf" >"$work/fakes.conf"
  config=$work/fakes.conf
fi

# Parse the config (never sourced).
declare -A C=()
lineno=0
while IFS= read -r line || [[ -n $line ]]; do
  lineno=$((lineno + 1))
  line=${line%$'\r'}
  [[ $line =~ ^[[:space:]]*(#|$) ]] && continue
  [[ $line == *=* ]] || die "config line $lineno: expected key=value" 2
  key=${line%%=*}
  val=${line#*=}
  [[ -v DEFAULTS[$key] ]] || die "config line $lineno: unknown key $key" 2
  [[ ! -v C[$key] ]] || die "config line $lineno: duplicate key $key" 2
  C[$key]=$val
done <"$config"
for key in "${!DEFAULTS[@]}"; do
  [[ -n ${C[$key]:-} ]] || C[$key]=${DEFAULTS[$key]}
done
for key in "${REQUIRED[@]}"; do
  [[ -n ${C[$key]} ]] || die "config: $key is required" 2
done
for key in slow_msgs follow_s; do
  [[ ${C[$key]} =~ ^[0-9]+$ ]] || die "config: $key must be a whole number" 2
done
((C[slow_msgs] >= 1)) || die "config: slow_msgs must be 1 or more" 2
[[ ${C[rss_process]} =~ $NAME_RE ]] || die "config: rss_process must match $NAME_RE" 2
for key in cloud_providers local_providers; do
  [[ ${C[$key]} =~ $LIST_RE ]] || die "config: $key must be a comma list of names" 2
done
[[ -z ${C[images]} || ${C[images]} =~ $IMAGES_RE ]] || die "config: images must be a comma list of image names" 2
[[ -z ${C[slow_on_cmd]} || -n ${C[slow_off_cmd]} ]] || die "config: slow_off_cmd is required with slow_on_cmd" 2
abs() { if [[ $1 == /* ]]; then echo "$1"; else echo "$root/$1"; fi; }
burst_file=$(abs "${C[burst_file]}")
defects_dir=$(abs "${C[defects_dir]}")
[[ -f $burst_file ]] || die "config: burst_file $burst_file not found" 2
texts=()
while IFS= read -r line || [[ -n $line ]]; do
  line=${line%$'\r'}
  [[ -n $line ]] && texts+=("$line")
done <"$burst_file"
((${#texts[@]} == 4)) || die "config: burst_file must have 4 non-empty lines (has ${#texts[@]})" 2
stub_url=${C[stub_url]%/}
slow_off_cmd=${C[slow_off_cmd]}
mkdir -p "$out"

stamp() { date -u +%Y-%m-%dT%H:%M:%S.%3NZ; }
echo "c4: start $(stamp) source=$source_kind config=$config"

commit=$(git -C "$here" rev-parse HEAD)
digests=()
if [[ $source_kind == live && -n ${C[images]} ]]; then
  IFS=, read -r -a imgs <<<"${C[images]}"
  for img in "${imgs[@]}"; do
    id=$("${C[docker_bin]}" image inspect --format '{{.Id}}' "$img") || die "docker image inspect $img failed"
    digests+=("$img@$id")
  done
fi

stub_post() {
  # stub_post <path> [json file]
  local -a data=()
  [[ -z ${2:-} ]] || data=(--data-binary "@$2")
  "${C[curl_bin]}" -sS -f --max-time 15 -X POST -H 'content-type: application/json' "${data[@]}" "$stub_url$1"
}

stub_sends() {
  "${C[curl_bin]}" -sS -f --max-time 15 "$stub_url/test/sends" >"$work/sends.json.tmp" ||
    die "GET $stub_url/test/sends failed"
  mv "$work/sends.json.tmp" "$work/sends.json"
}

run_id="C4-$(date -u +%Y%m%dT%H%M%S)-$$"
keys=()

inject() {
  # inject <case> <tag> <count>: build every payload first, then fire them in parallel.
  local case=$1 tag=$2 n=$3 i id pid bad=0
  local -a ids=() pids=()
  for ((i = 1; i <= n; i++)); do
    id="$run_id-$tag$i"
    ids+=("$id")
    keys+=("$id")
    printf '%s\t%s\n' "$id" "$case" >>"$work/messages.tsv"
    "${py[@]}" payload "$id" "${C[chat_jid]}" "${C[sender]}" "${texts[(i - 1) % 4]}" >"$work/payload-$id.json"
  done
  for id in "${ids[@]}"; do
    stub_post /test/webhook "$work/payload-$id.json" >"$work/hook-$id.json" &
    pids+=($!)
  done
  for pid in "${pids[@]}"; do wait "$pid" || bad=1; done
  ((bad == 0)) || die "POST $stub_url/test/webhook failed for a $case message; not re-sent"
  echo "c4: sent $n $case message(s): ${ids[*]}"
}

follow() {
  local start=$SECONDS
  echo "c4: following replies for ${C[follow_s]} s"
  while :; do
    stub_sends
    ((SECONDS - start < C[follow_s])) || break
    sleep 5
  done
}

rss_loop() {
  while :; do
    run_cmd "${C[rss_cmd]}" >>"$work/rss.txt" 2>>"$work/rss.err" || true
    sleep 1 &
    wait $! # a wait, not a foreground sleep, so stop_rss's kill lands at once
  done
}

run_start=$(stamp)
if [[ -n ${C[rss_cmd]} ]]; then
  run_cmd "${C[rss_cmd]}" >>"$work/rss.txt"
  rss_loop &
  rss_pid=$!
fi

stub_post /test/reset >/dev/null || die "POST $stub_url/test/reset failed"
inject burst B 4
follow

slow_on_cmd=${C[slow_on_cmd]}
slow="slow case ran: $slow_on_cmd"
if [[ -n $slow_on_cmd ]]; then
  echo "c4: slow case on: $slow_on_cmd"
  slow_on_ran=1
  run_cmd "$slow_on_cmd"
  inject slow S "${C[slow_msgs]}"
  follow
  slow_off
else
  slow="slow case skipped: slow_on_cmd is not set"
  echo "c4: $slow"
fi

if [[ -n ${C[rss_cmd]} ]]; then
  stop_rss
  run_cmd "${C[rss_cmd]}" >>"$work/rss.txt"
  rss_from="rss_cmd every 1 s"
fi
run_end=$(stamp)

psql_json() {
  PGOPTIONS='-c default_transaction_read_only=on' \
    "${C[psql_bin]}" -X -q -A -t -v ON_ERROR_STOP=1 -d "${C[pg_dsn]}" -c "$1" ||
    die "read-only psql query failed"
}
in_keys="array[$(printf "'%s'," "${keys[@]}" | sed 's/,$//')]"
psql_json "select coalesce(json_agg(json_build_object('key', key, 'state', state, 'attempt_id', attempt_id,
  'attempts', attempts)), '[]') from msg_claim where key = any($in_keys)" >"$work/claims.json"
psql_json "select coalesce(json_agg(json_build_object('claim_key', payload->>'claim_key', 'kind', kind,
  'state', state, 'text', payload->>'text')), '[]') from outbox where payload->>'claim_key' = any($in_keys)" \
  >"$work/outbox.json"
if [[ -n ${C[attempts_cmd]} ]]; then
  run_cmd "${C[attempts_cmd]}" "$("${py[@]}" t0min "$work")" "${keys[@]}" >"$work/attempts.jsonl" ||
    die "attempts_cmd failed"
else
  psql_json "select coalesce(json_agg(json_build_object('claim_key', claim_key, 'attempt_id', attempt_id,
    'provider', provider, 'outcome', outcome, 'ms', ms, 'queue_ms', queue_ms) order by ctid), '[]')
    from ai_attempt where claim_key = any($in_keys)" >"$work/attempts.json"
fi
if [[ -z ${C[rss_cmd]} ]]; then
  psql_json "select coalesce(json_agg(rss_bytes order by at), '[]') from metric_rss
    where process = '${C[rss_process]}' and at between '$run_start' and '$run_end'" >"$work/rss.json"
  rss_from="metric_rss rows for ${C[rss_process]}"
fi

{
  echo "source=$source_kind"
  echo "commit=$commit"
  echo "image_digests=${digests[*]}"
  echo "cloud_providers=${C[cloud_providers]}"
  echo "local_providers=${C[local_providers]}"
  echo "slow=$slow"
  echo "rss_from=$rss_from"
  echo "write_defects=$([[ $source_kind == live ]] && echo 1 || echo 0)"
  echo "defects_dir=$defects_dir"
} >"$work/meta.txt"

rc=0
"${py[@]}" analyse "$work" "$out/summary.json" || rc=$?
exit "$rc"
