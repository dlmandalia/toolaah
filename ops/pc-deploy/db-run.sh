#!/usr/bin/env bash
# Runs one of the PC-only database scripts against the running PC-only stack (CR-214):
# pc-deploy/migrate.sh, pc-deploy/seed-settings.sh, pc-backup/backup.sh or pc-backup/restore.sh.
# The same runner as upgrade.sh and rollback.sh (ops/pc-deploy/lib/db-run.sh): a throwaway
# container from the image of the running toolaah-postgres container, on its network, as the
# calling user, with the repo and --secrets-dir mounted read-only, and --secrets-dir DIR --host
# toolaah-postgres --port 5432 passed to the script. The folder or file of --out-dir (read-write),
# --backup, --sql-dir and --seed-file (read-only) in ARGS is mounted at its own absolute path.
# No Postgres port is published; the login is postgres with scram-sha-256 from the project
# subnet (the PC-only pg_hba rule). Secrets pass only as the folder path; no value is printed.
# See docs/pc-deploy/RUNBOOK.md.
# Usage: bash ops/pc-deploy/db-run.sh [--project NAME] [--secrets-dir DIR] SCRIPT [ARGS...]
# --secrets-dir defaults to <repo>/deploy/site/pc-single/secrets, the folder
# deploy/compose.pc-only.yaml reads; it may also be given in ARGS (the last one wins). ARGS must
# not set --host or --port.
# Exit: the script's own exit code; 1 Docker error or no running toolaah-postgres; 2 usage or
# input error (unknown SCRIPT, missing folder or file).
set -euo pipefail

usage() {
  echo "usage: bash ops/pc-deploy/db-run.sh [--project NAME] [--secrets-dir DIR] SCRIPT [ARGS...]" >&2
  echo "  SCRIPT: pc-deploy/migrate.sh | pc-deploy/seed-settings.sh | pc-backup/backup.sh | pc-backup/restore.sh" >&2
  exit 2
}
me=db-run
die() {
  local rc=$1
  shift
  echo "$me: $*" >&2
  exit "$rc"
}

REPO=$(cd "$(dirname "$0")/../.." && pwd)
project=toolaah
secrets_dir=$REPO/deploy/site/pc-single/secrets

while (($#)); do
  case $1 in
    --project | --secrets-dir)
      (($# >= 2)) && [[ -n $2 ]] || usage
      case $1 in
        --project) project=$2 ;;
        --secrets-dir) secrets_dir=$2 ;;
      esac
      shift 2
      ;;
    -*) usage ;;
    *) break ;;
  esac
done
(($# >= 1)) || usage
script=$1
shift
case $script in
  pc-deploy/migrate.sh | pc-deploy/seed-settings.sh | pc-backup/backup.sh | pc-backup/restore.sh) ;;
  *) usage ;;
esac

for f in "ops/$script" ops/pc-deploy/lib/db-run.sh; do
  [[ -f $REPO/$f ]] || die 2 "$REPO/$f not found"
done
# shellcheck source=lib/db-run.sh
source "$REPO/ops/pc-deploy/lib/db-run.sh"

# ARGS with each path value made absolute, and its mount.
args=()
while (($#)); do
  case $1 in
    --host | --port) die 2 "$1 is set by db-run.sh" ;;
    --secrets-dir)
      (($# >= 2)) && [[ -n $2 ]] || usage
      secrets_dir=$2
      shift 2
      ;;
    --out-dir | --backup | --sql-dir)
      (($# >= 2)) || usage
      [[ -d $2 ]] || die 2 "$1 folder $2 not found"
      p=$(cd "$2" && pwd -P)
      if [[ $1 == --out-dir ]]; then MOUNTS+=(-v "$p:$p"); else MOUNTS+=(-v "$p:$p:ro"); fi
      args+=("$1" "$p")
      shift 2
      ;;
    --seed-file)
      (($# >= 2)) || usage
      [[ -f $2 ]] || die 2 "seed file $2 not found"
      p=$(cd "$(dirname "$2")" && pwd -P)/$(basename "$2")
      MOUNTS+=(-v "$p:$p:ro")
      args+=("$1" "$p")
      shift 2
      ;;
    *)
      args+=("$1")
      shift
      ;;
  esac
done
[[ -d $secrets_dir ]] || die 2 "secrets dir $secrets_dir not found"
command -v docker > /dev/null || die 1 "docker not found on PATH"
secrets_dir=$(cd "$secrets_dir" && pwd -P)

db_run "$script" --secrets-dir "$secrets_dir" "${args[@]}"
