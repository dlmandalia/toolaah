#!/usr/bin/env bash
# Production SQL migration runner for the PC-only install (CR-206). Creates the
# toolaah database and the login roles on a fresh cluster, then applies
# contracts/sql/NNNN_*.sql in byte order, recording each file and its sha256 in
# schema_migrations. Forward-only: no down migrations, no checksum override.
# Passwords come only from files and reach libpq through a mode-600 temp pgpass.
# See docs/pc-deploy/migrate.md.
# Exit: 0 ok, 1 other error, 2 usage/input, 3 recorded file changed or missing,
# 4 database not made by this runner, 5 migration failed.
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-deploy/migrate.sh --secrets-dir DIR [--host H] [--port P] [--sql-dir DIR]" >&2
  exit 2
}
die() {
  local rc=$1
  shift
  echo "migrate: $*" >&2
  exit "$rc"
}

REPO=$(cd "$(dirname "$0")/../.." && pwd)
host=127.0.0.1
port=5432
sql_dir=$REPO/contracts/sql
secrets_dir=

while (($#)); do
  case $1 in
    --secrets-dir | --host | --port | --sql-dir)
      (($# >= 2)) || usage
      case $1 in
        --secrets-dir) secrets_dir=$2 ;;
        --host) host=$2 ;;
        --port) port=$2 ;;
        --sql-dir) sql_dir=$2 ;;
      esac
      shift 2
      ;;
    *) usage ;;
  esac
done
[[ -n $secrets_dir ]] || usage
[[ -d $secrets_dir ]] || die 2 "secrets dir $secrets_dir not found"
for tool in psql sha256sum; do
  command -v "$tool" > /dev/null || die 2 "$tool not found on PATH"
done
[[ -d $sql_dir ]] || die 2 "sql dir $sql_dir not found"

# First line of a secret file, trailing CR removed. Exit 2 naming the file when
# it is missing or blank; the value is never printed.
read_secret() {
  local f=$secrets_dir/$1 line=
  [[ -f $f && -r $f ]] || die 2 "secret file $f missing or unreadable"
  IFS= read -r line < "$f" || [[ -n $line ]] || die 2 "secret file $f is empty"
  while [[ $line == *$'\r' ]]; do line=${line%$'\r'}; done
  [[ $line =~ [^[:space:]] ]] || die 2 "secret file $f has a blank first line"
  REPLY=$line
}
for name in pg_app_password pg_mon_password pg_repl_password; do
  read_secret "$name"
done
read_secret pg_superuser_password
password=$REPLY
REPLY=

pg_tmp=$(mktemp -d)
trap 'rm -rf -- "$pg_tmp"' EXIT
trap 'rm -rf -- "$pg_tmp"; exit 130' INT
trap 'rm -rf -- "$pg_tmp"; exit 143' TERM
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
    "$(cq "$host")" "$(cq "$port")" "$1" "$(cq "$pg_tmp/pgpass")"
}
# Every psql call: no psqlrc, quiet, stop on the first error.
pq() {
  local db=$1
  shift
  psql -X -q -v ON_ERROR_STOP=1 "$@" -d "$(conninfo "$db")"
}

have_db=$(pq postgres -tA -c "SELECT EXISTS (SELECT FROM pg_database WHERE datname = 'toolaah')") ||
  die 1 "cannot query database postgres on $host:$port"

if [[ $have_db == t ]]; then
  unknown=$(pq toolaah -tA -c "SELECT to_regclass('public.schema_migrations') IS NULL
    AND EXISTS (SELECT FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p'))") ||
    die 1 "cannot query database toolaah on $host:$port"
  [[ $unknown == f ]] ||
    die 4 "database toolaah has tables but no schema_migrations: it was not made by this runner; nothing written"
fi

# Database and roles. Passwords are read by psql from the secret files and sent
# only as :'var' literals; the shell never puts them in SQL text.
pq postgres -v app_file="$secrets_dir/pg_app_password" -v mon_file="$secrets_dir/pg_mon_password" \
  -v repl_file="$secrets_dir/pg_repl_password" <<'SQL' || die 1 "creating the database or roles failed"
SET log_statement = 'none';
SELECT NOT EXISTS (SELECT FROM pg_database WHERE datname = 'toolaah') AS need_db \gset
\if :need_db
CREATE DATABASE toolaah OWNER postgres;
\endif
SELECT NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'toolaah_app') AS need_app,
       NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'toolaah_mon') AS need_mon,
       NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'replicator') AS need_repl \gset
\if :need_app
\set pw `head -n 1 :'app_file' | sed 's/\r*$//'`
CREATE ROLE toolaah_app LOGIN PASSWORD :'pw';
\echo role toolaah_app: created
\else
\echo role toolaah_app: kept
\endif
\if :need_mon
\set pw `head -n 1 :'mon_file' | sed 's/\r*$//'`
CREATE ROLE toolaah_mon LOGIN PASSWORD :'pw';
\echo role toolaah_mon: created
\else
\echo role toolaah_mon: kept
\endif
\if :need_repl
\set pw `head -n 1 :'repl_file' | sed 's/\r*$//'`
CREATE ROLE replicator LOGIN REPLICATION PASSWORD :'pw';
\echo role replicator: created
\else
\echo role replicator: kept
\endif
\unset pw
SQL

pq toolaah -c "SET client_min_messages = warning" -c "CREATE TABLE IF NOT EXISTS schema_migrations (
  filename text PRIMARY KEY,
  sha256 text NOT NULL,
  applied_at timestamptz NOT NULL DEFAULT now())" || die 1 "creating schema_migrations failed"

recorded=$(pq toolaah -tA -F $'\t' -c "SELECT filename, sha256 FROM schema_migrations ORDER BY filename") ||
  die 1 "reading schema_migrations failed"

mapfile -t files < <(
  shopt -s nullglob
  cd "$sql_dir"
  for f in [0-9][0-9][0-9][0-9]_*.sql; do printf '%s\n' "$f"; done | LC_ALL=C sort
)
declare -A disk_sha=() done_sha=()
for f in "${files[@]}"; do
  sha=$(sha256sum < "$sql_dir/$f") || die 1 "cannot hash $f"
  disk_sha[$f]=${sha%% *}
done

# Verify every recorded file before applying anything.
while IFS=$'\t' read -r f sha; do
  [[ -n $f ]] || continue
  [[ -n ${disk_sha[$f]+x} ]] || die 3 "recorded file $f is missing from $sql_dir; nothing applied"
  [[ ${disk_sha[$f]} == "$sha" ]] || die 3 "recorded file $f has changed (sha256 differs); nothing applied"
  done_sha[$f]=$sha
done <<< "$recorded"

applied=0
skipped=0
for f in "${files[@]}"; do
  if [[ -n ${done_sha[$f]+x} ]]; then
    echo "skip $f"
    skipped=$((skipped + 1))
    continue
  fi
  echo "apply $f"
  # The row goes in before \i, so a file that ends with its own COMMIT still
  # commits the row and the file together.
  pq toolaah -v mig_file="$f" -v mig_sha="${disk_sha[$f]}" -v mig_path="$sql_dir/$f" > /dev/null <<'SQL' ||
BEGIN;
INSERT INTO schema_migrations (filename, sha256) VALUES (:'mig_file', :'mig_sha');
\i :mig_path
COMMIT;
SQL
    die 5 "migration $f failed; stopped, later files not attempted"
  applied=$((applied + 1))
done
echo "migrate: done, $applied applied, $skipped skipped"
