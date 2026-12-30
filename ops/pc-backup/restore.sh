#!/usr/bin/env bash
# Local DB restore for the PC-only install (CR-205). Verifies a backup dir made
# by ops/pc-backup/backup.sh against its CHECKSUMS.sha256 before touching
# PostgreSQL, then restores toolaah.dump into --target-db in one transaction
# (pg_restore --exit-on-error --single-transaction). A missing target is created
# (owner postgres); a target that already has tables is refused unless --clean
# is passed. The superuser password comes only from
# <secrets-dir>/pg_superuser_password and reaches libpq through a mode-600 temp
# pgpass. See ops/pc-backup/README.md.
# Exit: 0 ok, 1 database unreachable or restore failed, 2 usage/input,
# 3 backup fails the manifest check, 4 target not empty.
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-backup/restore.sh --secrets-dir DIR --backup DIR --target-db NAME [--host H] [--port P] [--clean]" >&2
  exit 2
}
die() {
  local rc=$1
  shift
  echo "restore: $*" >&2
  exit "$rc"
}

host=127.0.0.1
port=5432
secrets_dir=
backup=
target=
clean=0

while (($#)); do
  case $1 in
    --secrets-dir | --backup | --target-db | --host | --port)
      (($# >= 2)) || usage
      case $1 in
        --secrets-dir) secrets_dir=$2 ;;
        --backup) backup=$2 ;;
        --target-db) target=$2 ;;
        --host) host=$2 ;;
        --port) port=$2 ;;
      esac
      shift 2
      ;;
    --clean)
      clean=1
      shift
      ;;
    *) usage ;;
  esac
done
[[ -n $secrets_dir && -n $backup && -n $target ]] || usage
[[ -d $secrets_dir ]] || die 2 "secrets dir $secrets_dir not found"
[[ -d $backup ]] || die 2 "backup dir $backup not found"
for tool in pg_restore psql sha256sum; do
  command -v "$tool" > /dev/null || die 2 "$tool not found on PATH"
done
backup=$(cd "$backup" && pwd -P) || die 2 "cannot resolve backup dir $backup"

# Verify the backup before any PostgreSQL call: every listed file exists and
# matches, every file in the dir is listed, and the dump is among them.
manifest=$backup/CHECKSUMS.sha256
[[ -f $manifest ]] || die 3 "manifest $manifest is missing; nothing restored"
declare -A want=()
n=0
while IFS= read -r line || [[ -n $line ]]; do
  n=$((n + 1))
  [[ $line =~ ^([0-9a-f]{64})\ [\ *]([^/]+)$ ]] ||
    die 3 "manifest $manifest line $n is not '<sha256>  <file name>'; nothing restored"
  name=${BASH_REMATCH[2]}
  [[ $name != CHECKSUMS.sha256 && $name != . && $name != .. ]] ||
    die 3 "manifest $manifest line $n lists $name; nothing restored"
  [[ -z ${want[$name]+x} ]] || die 3 "manifest $manifest lists $name twice; nothing restored"
  want[$name]=${BASH_REMATCH[1]}
done < "$manifest"
[[ -n ${want[toolaah.dump]+x} ]] || die 3 "manifest $manifest does not list toolaah.dump; nothing restored"
for name in "${!want[@]}"; do
  [[ -f $backup/$name ]] || die 3 "listed file $name is missing from $backup; nothing restored"
done
while IFS= read -r -d '' name; do
  [[ $name == CHECKSUMS.sha256 || -n ${want[$name]+x} ]] ||
    die 3 "file $name in $backup is not in the manifest; nothing restored"
done < <(find "$backup" -mindepth 1 -maxdepth 1 -printf '%P\0')
for name in "${!want[@]}"; do
  sha=$(sha256sum < "$backup/$name") || die 3 "cannot hash $name in $backup; nothing restored"
  [[ ${sha%% *} == "${want[$name]}" ]] || die 3 "file $name in $backup does not match the manifest (sha256 differs); nothing restored"
done

# First line of a secret file, trailing CR removed. Exit 2 naming the file when
# it is missing or blank; the value is never printed. Same rule as migrate.sh.
read_secret() {
  local f=$secrets_dir/$1 line=
  [[ -f $f && -r $f ]] || die 2 "secret file $f missing or unreadable"
  IFS= read -r line < "$f" || [[ -n $line ]] || die 2 "secret file $f is empty"
  while [[ $line == *$'\r' ]]; do line=${line%$'\r'}; done
  [[ $line =~ [^[:space:]] ]] || die 2 "secret file $f has a blank first line"
  REPLY=$line
}
read_secret pg_superuser_password
password=$REPLY
REPLY=

pg_tmp=
cleanup() {
  [[ -z $pg_tmp ]] || rm -rf -- "$pg_tmp"
}
trap cleanup EXIT
trap 'cleanup; exit 130' INT
trap 'cleanup; exit 143' TERM
pg_tmp=$(mktemp -d)
chmod 700 "$pg_tmp"
# pgpass escaping as in deploy/pg-init/toolaah-pg-init.
esc=${password//\\/\\\\}
esc=${esc//:/\\:}
(umask 077 && printf '*:*:*:postgres:%s\n' "$esc" > "$pg_tmp/pgpass")
password=
esc=

# Conninfo value quoting: backslash and single quote escaped, value in quotes.
cq() {
  local v=${1//\\/\\\\}
  printf "'%s'" "${v//\'/\\\'}"
}
conninfo() {
  printf 'host=%s port=%s dbname=%s user=postgres passfile=%s' \
    "$(cq "$host")" "$(cq "$port")" "$(cq "$1")" "$(cq "$pg_tmp/pgpass")"
}
# Every psql call: no psqlrc, quiet, no prompt, stop on the first error. SQL
# comes on stdin so the target name is only ever a psql :'var' / :"var".
pq() {
  local db=$1
  shift
  psql -X -q -w -tA -v ON_ERROR_STOP=1 -v target="$target" "$@" -d "$(conninfo "$db")" 2> "$pg_tmp/err"
}
# First line of a tool's captured stderr, for the one-line cause.
first_err() {
  local line=
  IFS= read -r line < "$pg_tmp/err" || true
  printf '%s' "${line#*: error: }"
}

have_db=$(pq postgres <<< "SELECT EXISTS (SELECT FROM pg_database WHERE datname = :'target');") ||
  die 1 "cannot connect to $host:$port: $(first_err)"

if [[ $have_db == t ]]; then
  non_empty=$(pq "$target" <<'SQL') || die 1 "cannot query database $target on $host:$port: $(first_err)"
SELECT EXISTS (SELECT FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
               WHERE c.relkind IN ('r', 'p')
                 AND n.nspname NOT IN ('pg_catalog', 'information_schema')
                 AND n.nspname NOT LIKE 'pg\_toast%'
                 AND n.nspname NOT LIKE 'pg\_temp\_%');
SQL
  [[ $non_empty == f || $clean == 1 ]] ||
    die 4 "target $target is not empty; pass --clean to replace its objects"
else
  pq postgres <<< 'CREATE DATABASE :"target" OWNER postgres;' ||
    die 1 "creating database $target failed: $(first_err)"
fi

args=(--exit-on-error --single-transaction)
((clean == 0)) || args+=(--clean --if-exists)
pg_restore -w "${args[@]}" -d "$(conninfo "$target")" "$backup/toolaah.dump" 2> "$pg_tmp/err" ||
  die 1 "pg_restore into $target failed, nothing restored: $(first_err)"
echo "restore: $target restored from $backup"
