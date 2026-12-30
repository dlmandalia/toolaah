#!/usr/bin/env bash
# Local DB backup for the PC-only install (CR-205). Takes a pg_dump custom-format
# dump of the running toolaah database into a new <out-dir>/toolaah-<UTC stamp>/
# with a CHECKSUMS.sha256 manifest written last. The dir is built as a
# .partial staging dir and renamed into place only when complete; an existing
# backup is never overwritten. The superuser password comes only from
# <secrets-dir>/pg_superuser_password and reaches libpq through a mode-600 temp
# pgpass. See ops/pc-backup/README.md.
# Exit: 0 ok, 1 database unreachable or other error, 2 usage/input,
# 3 the backup dir already exists.
set -euo pipefail
# Backups hold the whole database: dirs 700, files 600.
umask 077

usage() {
  echo "usage: bash ops/pc-backup/backup.sh --secrets-dir DIR --out-dir DIR [--host H] [--port P] [--dbname NAME]" >&2
  exit 2
}
die() {
  local rc=$1
  shift
  echo "backup: $*" >&2
  exit "$rc"
}

host=127.0.0.1
port=5432
dbname=toolaah
secrets_dir=
out_dir=

while (($#)); do
  case $1 in
    --secrets-dir | --out-dir | --host | --port | --dbname)
      (($# >= 2)) || usage
      case $1 in
        --secrets-dir) secrets_dir=$2 ;;
        --out-dir) out_dir=$2 ;;
        --host) host=$2 ;;
        --port) port=$2 ;;
        --dbname) dbname=$2 ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $secrets_dir && -n $out_dir ]] || usage
[[ -d $secrets_dir ]] || die 2 "secrets dir $secrets_dir not found"
[[ -d $out_dir ]] || die 2 "out dir $out_dir not found"
for tool in pg_dump psql sha256sum; do
  command -v "$tool" > /dev/null || die 2 "$tool not found on PATH"
done
out_dir=$(cd "$out_dir" && pwd -P) || die 2 "cannot resolve out dir $out_dir"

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

stamp=$(date -u +%Y%m%dT%H%M%SZ)
final=$out_dir/toolaah-$stamp
[[ ! -e $final ]] || die 3 "backup dir $final already exists; nothing written"

# stage is set only once this run has made the staging dir, so the traps never
# remove a dir another run owns.
pg_tmp=
stage=
cleanup() {
  [[ -z $pg_tmp ]] || rm -rf -- "$pg_tmp"
  [[ -z $stage ]] || rm -rf -- "$stage"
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
# First line of a tool's captured stderr, for the one-line cause.
first_err() {
  local line=
  IFS= read -r line < "$pg_tmp/err" || true
  printf '%s' "${line#*: error: }"
}

psql -X -q -w -tA -v ON_ERROR_STOP=1 -c 'SELECT 1' -d "$(conninfo postgres)" > /dev/null 2> "$pg_tmp/err" ||
  die 1 "cannot connect to $host:$port: $(first_err)"

mkdir -- "$out_dir/.toolaah-$stamp.partial" || die 1 "cannot create staging dir $out_dir/.toolaah-$stamp.partial"
stage=$out_dir/.toolaah-$stamp.partial

# One snapshot: pg_dump runs in a single repeatable-read transaction against the
# running server, so the stack does not need to stop.
pg_dump -w --format=custom --file="$stage/toolaah.dump" -d "$(conninfo "$dbname")" 2> "$pg_tmp/err" ||
  die 1 "pg_dump of $dbname on $host:$port failed: $(first_err)"

# Manifest last: one sha256sum line per other file in the dir.
(
  cd "$stage"
  mapfile -t names < <(find . -mindepth 1 -maxdepth 1 -type f ! -name CHECKSUMS.sha256 -printf '%P\n' | LC_ALL=C sort)
  sha256sum -- "${names[@]}" > CHECKSUMS.sha256
) || die 1 "writing CHECKSUMS.sha256 failed"

# mv -n never replaces a dir that appeared meanwhile; the stage then still exists.
[[ ! -e $final ]] || die 3 "backup dir $final already exists; nothing written"
mv -n -T -- "$stage" "$final" 2> /dev/null || true
if [[ -e $stage ]]; then
  [[ ! -e $final ]] || die 3 "backup dir $final already exists; nothing written"
  die 1 "cannot rename $stage to $final"
fi
stage=
echo "backup: $final"
