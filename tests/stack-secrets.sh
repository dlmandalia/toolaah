#!/usr/bin/env bash
# CR-124: creates the dummy Postgres secrets compose.test.yml reads from the
# git-ignored tests/.secrets/ (03-hld-test.md §2). Each value is random lowercase
# hex (48 chars), so it needs no quoting in SQL or URLs. A file that already
# exists is kept. Prints file names only, never a value.
#
# Usage: bash tests/stack-secrets.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIR="$ROOT/tests/.secrets"

umask 077
mkdir -p "$DIR"
chmod 700 "$DIR"

for name in pg_app_password pg_mon_password pg_repl_password pg_super_password; do
  f="$DIR/$name"
  if [[ -e $f ]]; then
    echo "kept tests/.secrets/$name"
    continue
  fi
  od -An -N24 -tx1 /dev/urandom | tr -d ' \n' >"$f"
  chmod 600 "$f"
  echo "created tests/.secrets/$name"
done
