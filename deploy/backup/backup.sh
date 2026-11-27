#!/usr/bin/env bash
# Offsite backup wrapper for pgBackRest on the VPS standby (U1.105, ADR-008).
# Usage: backup.sh --site <path> <command> [args]   (see README.md)
# Every check runs before anything is written. Secrets come only from files
# under secrets_dir and reach pgbackrest only through the rendered config.
set -euo pipefail

SITE_KEYS=(repo_bucket repo_endpoint repo_region repo_path pg_path primary_host
  primary_pg_path primary_tls_ca_file primary_tls_cert_file primary_tls_key_file
  spool_path run_dir secrets_dir pgbackrest_bin)
SECRET_NAMES=(b2_key_id b2_application_key pgbackrest_cipher_pass)

refuse() {
  printf 'backup.sh: %s\n' "$2" >&2
  exit "$1"
}

known_key() {
  local k
  for k in "${SITE_KEYS[@]}"; do [[ $1 == "$k" ]] && return 0; done
  return 1
}

# --- usage (10) and backup type (11) -----------------------------------------
[[ $# -ge 1 && $1 == --site ]] || refuse 10 "usage: backup.sh --site <path> <command> [args]"
[[ $# -ge 2 ]] || refuse 10 "--site needs a path"
site=$2
shift 2
[[ $# -ge 1 ]] || refuse 10 "no command given"
cmd=$1
shift
btype=
case $cmd in
  backup)
    [[ $# -ge 1 ]] || refuse 11 "backup needs --type full|incr|auto"
    [[ $1 == --type ]] || refuse 10 "backup takes only --type full|incr|auto"
    [[ $# -ge 2 ]] || refuse 11 "backup --type needs full, incr or auto"
    [[ $# -eq 2 ]] || refuse 10 "backup: too many arguments"
    case $2 in
      full | incr | auto) btype=$2 ;;
      *) refuse 11 "unknown backup type (want full, incr or auto)" ;;
    esac
    ;;
  check | info | stanza-create)
    [[ $# -eq 0 ]] || refuse 10 "$cmd takes no arguments"
    ;;
  archive-push)
    [[ $# -eq 1 ]] || refuse 10 "archive-push needs exactly <wal-path>"
    ;;
  archive-get)
    [[ $# -eq 2 ]] || refuse 10 "archive-get needs exactly <wal-name> <dest-path>"
    ;;
  *)
    refuse 10 "unknown command (want backup, check, info, stanza-create, archive-push or archive-get)"
    ;;
esac
args=("$@")

# --- site file (12, 13) ------------------------------------------------------
[[ -f $site && -r $site ]] || refuse 12 "site file missing or unreadable: $site"
declare -A cfg=()
n=0
while IFS= read -r line || [[ -n $line ]]; do
  n=$((n + 1))
  line=${line%$'\r'}
  [[ $line =~ ^[[:space:]]*(#|$) ]] && continue
  [[ $line == *=* ]] || refuse 13 "$site line $n: not key=value"
  key=${line%%=*}
  val=${line#*=}
  known_key "$key" || refuse 13 "$site line $n: unknown key $key"
  [[ ! -v cfg[$key] ]] || refuse 13 "$site line $n: duplicate key $key"
  [[ $val != *@@* ]] || refuse 13 "$site line $n: key $key has a @@ placeholder value"
  [[ $val != *[$'\r\n']* ]] || refuse 13 "$site line $n: key $key has a CR or newline in its value"
  cfg[$key]=$val
done < "$site"
for key in "${SITE_KEYS[@]}"; do
  [[ -n ${cfg[$key]:-} ]] || refuse 13 "$site: key $key is missing or empty"
done
[[ ${cfg[pgbackrest_bin]} == /* ]] || refuse 13 "$site: key pgbackrest_bin must be an absolute path"

# --- secrets (14, 15, 16) ----------------------------------------------------
declare -A secret=()
for name in "${SECRET_NAMES[@]}"; do
  f=${cfg[secrets_dir]}/$name
  [[ -f $f && -r $f ]] || refuse 14 "secret file missing or unreadable: $f"
  val=
  IFS= read -r -d '' val < "$f" || true
  val=${val%$'\n'}
  [[ -n $val ]] || refuse 15 "secret file is empty: $f"
  [[ $val != *[$'\r\n']* ]] || refuse 15 "secret file has more than one line or a CR: $f"
  mode=$(stat -c %a -- "$f")
  (((8#$mode & 8#077) == 0)) || refuse 16 "secret file has group or other permission bits (want 600 or 400): $f"
  secret[$name]=$val
done

# --- binary (17) -------------------------------------------------------------
bin=${cfg[pgbackrest_bin]}
[[ -f $bin && -x $bin ]] || refuse 17 "pgbackrest_bin missing or not executable: $bin"

# --- template (18, 19) -------------------------------------------------------
tmpl=$(dirname "$0")/pgbackrest.conf.tmpl
[[ -f $tmpl && -r $tmpl ]] || refuse 19 "template missing, so repo1-cipher-type is not set: $tmpl"
template=$(< "$tmpl")
cipher=
while IFS= read -r line; do
  line=${line%$'\r'}
  if [[ $line =~ ^[[:space:]]*repo1-cipher-type[[:space:]]*=(.*)$ ]]; then
    cipher=${BASH_REMATCH[1]}
    cipher=${cipher//[[:space:]]/}
    if [[ -z $cipher || $cipher == none ]]; then
      refuse 19 "template sets repo1-cipher-type to none (repository not encrypted): $tmpl"
    fi
    [[ $cipher == aes-256-cbc ]] || refuse 18 "template repo1-cipher-type must be aes-256-cbc: $tmpl"
  fi
done <<< "$template"
[[ -n $cipher ]] || refuse 19 "template has no repo1-cipher-type line (repository not encrypted): $tmpl"

# --- render and run ----------------------------------------------------------
case $cmd in
  backup)
    if [[ $btype == auto ]]; then
      if [[ $(date +%u) == 7 ]]; then btype=full; else btype=incr; fi
    fi
    pgargs=(backup "--type=$btype")
    ;;
  *) pgargs=("$cmd" "${args[@]}") ;;
esac

conf=$template
for key in "${SITE_KEYS[@]}"; do
  conf=${conf//"@@${key^^}@@"/"${cfg[$key]}"}
done
for name in "${SECRET_NAMES[@]}"; do
  conf=${conf//"@@${name^^}@@"/"${secret[$name]}"}
done

run_dir=${cfg[run_dir]}
(umask 077 && mkdir -p -- "$run_dir")
tmp=$(mktemp -- "$run_dir/.pgbackrest.conf.XXXXXX")
trap 'rm -f -- "$tmp"' EXIT
printf '%s\n' "$conf" > "$tmp"
mv -f -- "$tmp" "$run_dir/pgbackrest.conf"
trap - EXIT

exec env -i "$bin" "--config=$run_dir/pgbackrest.conf" --stanza=toolaah "${pgargs[@]}"
