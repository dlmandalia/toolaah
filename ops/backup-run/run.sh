#!/usr/bin/env bash
# B2 backup run (U2.24, M34). Runs on the VPS standby and drives pgBackRest
# stanza toolaah to Backblaze B2: check, full, incr, mark, info. Each step's
# output is redacted and recorded under the evidence dir. Secrets come only
# from files and reach pgBackRest through a mode-600 temp include file.
# See README.md.
set -euo pipefail

usage() {
  echo "usage: bash ops/backup-run/run.sh [--config-dir DIR] [--secrets-dir DIR] [--evidence-dir DIR] [--standby CONNINFO] [--primary CONNINFO] [--steps LIST]" >&2
  echo "  LIST is a comma list of check,full,incr,mark,info (default: all; always run in that order)" >&2
  exit 2
}
die() {
  echo "run.sh: $*" >&2
  exit 1
}

REPO=$(cd "$(dirname "$0")/../.." && pwd)
STANZA=toolaah
ALL_STEPS=(check full incr mark info)
SETTINGS=(backup-standby=y archive-async=y repo1-type=s3 repo1-cipher-type=aes-256-cbc)
SECRETS_CONF=zz-u2-24-run-secrets.conf
MARK_TIMEOUT=300
MARK_POLL=5

config_dir=$REPO/deploy/backup
secrets_dir=/run/secrets
evidence_dir=$REPO/evidence/U2.24/vps
standby='host=localhost port=5432 dbname=postgres user=toolaah_mon'
primary='host=toolaah-primary port=5432 dbname=postgres user=postgres'
steps_arg=check,full,incr,mark,info

while (($#)); do
  case $1 in
    --config-dir | --secrets-dir | --evidence-dir | --standby | --primary | --steps)
      (($# >= 2)) || usage
      case $1 in
        --config-dir) config_dir=$2 ;;
        --secrets-dir) secrets_dir=$2 ;;
        --evidence-dir) evidence_dir=$2 ;;
        --standby) standby=$2 ;;
        --primary) primary=$2 ;;
        --steps) steps_arg=$2 ;;
      esac
      shift 2
      ;;
    *)
      echo "run.sh: unknown option '$1'" >&2
      usage
      ;;
  esac
done

declare -A want=()
IFS=, read -r -a requested <<< "$steps_arg"
((${#requested[@]})) || usage
for s in "${requested[@]}"; do
  case $s in
    check | full | incr | mark | info) want[$s]=1 ;;
    *)
      echo "run.sh: unknown step '$s'" >&2
      usage
      ;;
  esac
done
selected=()
for s in "${ALL_STEPS[@]}"; do
  if [[ -v want[$s] ]]; then selected+=("$s"); fi
done

# Preflight 1: the config dir holds at least one *.conf file.
[[ -d $config_dir ]] || die "config dir $config_dir does not exist"
config_dir=$(cd "$config_dir" && pwd)
shopt -s nullglob
confs=("$config_dir"/*.conf)
shopt -u nullglob
((${#confs[@]})) || die "config dir $config_dir has no *.conf file"

# Preflight 2: the LLD settings are set across those files.
declare -A have=()
for f in "${confs[@]}"; do
  [[ -r $f ]] || die "config file $f is not readable"
  while IFS= read -r line || [[ -n $line ]]; do
    line=${line%$'\r'}
    if [[ $line =~ ^[[:space:]]*([A-Za-z0-9-]+)[[:space:]]*=[[:space:]]*(.*[^[:space:]])[[:space:]]*$ ]]; then
      have["${BASH_REMATCH[1]}=${BASH_REMATCH[2]}"]=1
    fi
  done < "$f"
done
missing=()
for kv in "${SETTINGS[@]}"; do
  if [[ ! -v have[$kv] ]]; then missing+=("$kv"); fi
done
unset have
((${#missing[@]} == 0)) || die "config dir $config_dir is missing setting(s): ${missing[*]}"

# Preflight 3: each secret file exists, is readable and is non-empty. Values
# stay in unexported shell variables.
read_secret() {
  local p=$secrets_dir/$1 v=
  [[ -f $p && -r $p && -s $p ]] || die "secret file $p is missing, unreadable or empty"
  IFS= read -r v < "$p" || true
  v=${v%$'\r'}
  [[ -n $v ]] || die "secret file $p is empty"
  printf -v "$2" '%s' "$v"
}
read_secret b2_key_id key_id
read_secret b2_key key_secret
read_secret pgbackrest_cipher_pass cipher_pass

# Preflight 4: the standby is up and in recovery.
pg_isready -q -d "$standby" || die "standby is not up: pg_isready failed for '$standby'"
in_recovery=$(psql "$standby" -Atc 'select pg_is_in_recovery()') ||
  die "standby is not up: psql failed for '$standby'"
[[ $in_recovery == t ]] || die "'$standby' is not a standby: pg_is_in_recovery() returned '$in_recovery'"

# Private temp include dir: the config files plus one mode-600 secrets file.
tmp=
cleanup() {
  if [[ -n $tmp ]]; then rm -rf -- "$tmp"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
tmp=$(mktemp -d)
chmod 700 "$tmp"
for f in "${confs[@]}"; do
  ln -s -- "$f" "$tmp/${f##*/}"
done
[[ ! -e $tmp/$SECRETS_CONF && ! -L $tmp/$SECRETS_CONF ]] ||
  die "config dir $config_dir must not hold a file named $SECRETS_CONF"
(umask 077 && set -C && printf '[global]\nrepo1-s3-key=%s\nrepo1-s3-key-secret=%s\nrepo1-cipher-pass=%s\n' \
  "$key_id" "$key_secret" "$cipher_pass" > "$tmp/$SECRETS_CONF")
chmod 600 "$tmp/$SECRETS_CONF"

# Longest secret first, so one secret inside another is still fully replaced.
redact_values=("$key_id" "$key_secret" "$cipher_pass")
for ((i = 0; i < 3; i++)); do
  for ((j = i + 1; j < 3; j++)); do
    if ((${#redact_values[j]} > ${#redact_values[i]})); then
      v=${redact_values[i]} redact_values[i]=${redact_values[j]} redact_values[j]=$v
    fi
  done
done
unset v
redact() {
  local line s
  while IFS= read -r line || [[ -n $line ]]; do
    for s in "${redact_values[@]}"; do
      line=${line//"$s"/[REDACTED]}
    done
    printf '%s\n' "$line"
  done
}

pgb() { pgbackrest --config-include-path="$tmp" --stanza="$STANZA" "$@"; }
utc() { date -u +%Y-%m-%dT%H:%M:%SZ; }
is_lsn() { [[ $1 =~ ^[0-9A-Fa-f]{1,8}/[0-9A-Fa-f]{1,8}$ ]]; }
lsn_ge() {
  local ah=$((16#${1%/*})) al=$((16#${1#*/})) bh=$((16#${2%/*})) bl=$((16#${2#*/}))
  ((ah > bh || (ah == bh && al >= bl)))
}

step_check() { pgb check; }
step_full() { pgb backup --type=full; }
step_incr() { pgb backup --type=incr; }
step_info() { pgb info; }

# Named restore point on the primary, then wait for the standby to replay it.
step_mark() {
  local stamp name time_utc lsn replay waited=0
  stamp=$(date -u +%Y%m%dT%H%M%SZ)
  name=u2_24_$stamp
  time_utc=${stamp:0:4}-${stamp:4:2}-${stamp:6:2}T${stamp:9:2}:${stamp:11:2}:${stamp:13:2}Z
  lsn=$(psql "$primary" -Atc "select pg_create_restore_point('$name')") || {
    echo "mark: pg_create_restore_point failed on '$primary'"
    return 1
  }
  is_lsn "$lsn" || {
    echo "mark: '$primary' returned '$lsn', not an LSN"
    return 1
  }
  echo "mark: restore point $name at $time_utc, primary LSN $lsn"
  while :; do
    replay=$(psql "$standby" -Atc 'select pg_last_wal_replay_lsn()') || {
      echo "mark: pg_last_wal_replay_lsn() failed on '$standby'"
      return 1
    }
    if is_lsn "$replay" && lsn_ge "$replay" "$lsn"; then break; fi
    if ((waited >= MARK_TIMEOUT)); then
      echo "mark: standby replay LSN '$replay' did not reach $lsn within $MARK_TIMEOUT s"
      return 1
    fi
    sleep "$MARK_POLL"
    waited=$((waited + MARK_POLL))
  done
  echo "mark: standby replay LSN $replay"
  printf '{\n  "name": "%s",\n  "time_utc": "%s",\n  "primary_lsn": "%s",\n  "standby_replay_lsn": "%s"\n}\n' \
    "$name" "$time_utc" "$lsn" "$replay" > "$evidence_dir/04-mark.json"
}

mkdir -p -- "$evidence_dir"
run_log=$evidence_dir/run.log
set +e
version=$(pgb version 2>&1 | redact; exit "${PIPESTATUS[0]}")
version_rc=$?
set -e
{
  echo "date_utc: $(utc)"
  echo "host: $(uname -n)"
  echo "pgbackrest version: $version (exit=$version_rc)"
  echo "stanza: $STANZA"
  echo "config_dir: $config_dir"
  echo "steps: ${selected[*]} (requested: $steps_arg)"
} > "$run_log"

pos=0
for s in "${ALL_STEPS[@]}"; do
  pos=$((pos + 1))
  if [[ ! -v want[$s] ]]; then continue; fi
  start=$(utc)
  set +e
  if [[ $s == mark ]]; then
    step_mark 2>&1 | redact
    rc=${PIPESTATUS[0]}
  else
    "step_$s" 2>&1 | redact | tee -- "$evidence_dir/0$pos-$s.log"
    rc=${PIPESTATUS[0]}
  fi
  set -e
  echo "$s start=$start end=$(utc) exit=$rc" >> "$run_log"
  if ((rc != 0)); then
    echo "FAIL $s exit=$rc" >&2
    exit "$rc"
  fi
done
echo "run.sh: ${selected[*]} passed; evidence in $evidence_dir"
