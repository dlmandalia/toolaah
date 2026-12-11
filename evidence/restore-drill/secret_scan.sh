#!/usr/bin/env bash
# U3.21: grep the restore drill evidence and the D-58x defects for the three U2.24 secret values.
#
# Usage: bash evidence/restore-drill/secret_scan.sh [secrets_dir]   (default /run/secrets)
# Reads b2_key_id, b2_application_key and pgbackrest_cipher_pass without printing them and greps
# every file in evidence/restore-drill/ and defects/D-58[0-9].md with grep -F. Prints how many
# secret files were readable and `secret scan: <n> matches` (file names only, never the value).
# Exits 1 on any match.
set -uo pipefail

cd "$(dirname "$0")/../.." || exit 2
dir=${1:-/run/secrets}
files=(evidence/restore-drill/* defects/D-58[0-9].md)
readable=0 matches=0
for name in b2_key_id b2_application_key pgbackrest_cipher_pass; do
  f=$dir/$name
  [[ -r $f ]] || continue
  readable=$((readable + 1))
  value=$(head -n 1 "$f")
  [[ -n $value ]] || continue
  while IFS= read -r hit; do
    echo "secret scan: $name found in $hit"
    matches=$((matches + 1))
  done < <(grep -lF -- "$value" "${files[@]}" 2>/dev/null)
done
echo "secret scan: $readable of 3 secret files readable in $dir"
echo "secret scan: $matches matches"
((matches == 0))
