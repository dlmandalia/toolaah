#!/usr/bin/env bash
# Self-test for ops/pc-deploy/secrets-init/toolaah-secrets-init (CR-214). Runs it as the calling
# user on mktemp -d folders, with --core-owner and --bridge-owner set to that user, so it needs
# no root and no Docker. Secret values are synthetic and never printed.
# Usage: bash ops/pc-deploy/secrets-init/test.sh
# Prints PASS <name> or FAIL <name> per case; exit 0 only when all pass.
set -uo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
INIT=$HERE/toolaah-secrets-init
W=$(mktemp -d)
trap 'chmod -R u+rwx -- "$W" 2> /dev/null; rm -rf -- "$W"' EXIT
ME=$(id -u):$(id -g)
CORE=(pg_app_password pg_mon_password core_bridge_token sheets_sa.json smtp_password)
FAILS=0
why=''
note() { why+="$*; "; }
verdict() {
  if [[ -z $why ]]; then echo "PASS $1"; else echo "FAIL $1: $why"; FAILS=$((FAILS + 1)); fi
  why=''
}

# fresh: new source and output dirs; one canary value per secret, plus a stale output file.
fresh() {
  chmod -R u+rwx -- "$W/c" 2> /dev/null
  rm -rf -- "$W/c"
  mkdir -p "$W/c/src" "$W/c/core" "$W/c/bridge"
  chmod 700 "$W/c/src"
  local n
  for n in "${CORE[@]}" pg_superuser_password; do
    (umask 077 && printf 'CANARY-%s-9f2\n' "$n" > "$W/c/src/$n")
  done
  echo stale > "$W/c/core/old_secret"
  echo stale > "$W/c/bridge/pg_app_password"
}
run() {
  "$INIT" --src-dir "$W/c/src" --core-dir "$W/c/core" --bridge-dir "$W/c/bridge" \
    --core-owner "$ME" --bridge-owner "$ME" "$@" > "$W/out" 2> "$W/err"
  RC=$?
}
no_value_printed() {
  grep -qF CANARY- "$W/out" "$W/err" && note "a secret value was printed"
  return 0
}

fresh
run
((RC == 0)) || note "exit $RC: $(cat "$W/err")"
[[ $(stat -c %a "$W/c/core") == 500 && $(stat -c %a "$W/c/bridge") == 500 ]] || note "dirs not mode 500"
[[ $(cd "$W/c/core" && ls -A | sort | tr '\n' ' ') == "$(printf '%s\n' "${CORE[@]}" | sort | tr '\n' ' ')" ]] ||
  note "core dir holds $(ls -A "$W/c/core" | tr '\n' ' ')"
[[ $(ls -A "$W/c/bridge") == core_bridge_token ]] || note "bridge dir holds $(ls -A "$W/c/bridge" | tr '\n' ' ')"
for n in "${CORE[@]}"; do
  [[ $(stat -c '%u:%g %a' "$W/c/core/$n") == "$ME 400" ]] || note "core/$n not 400 owned by $ME"
  cmp -s "$W/c/src/$n" "$W/c/core/$n" || note "core/$n differs from the source"
done
[[ $(stat -c '%u:%g %a' "$W/c/bridge/core_bridge_token") == "$ME 400" ]] || note "bridge token not 400"
[[ $(stat -c %a "$W/c/src/pg_app_password") == 600 ]] || note "source mode changed"
grep -qx "toolaah-secrets-init: wrote 5 files to $W/c/core ($ME) and 1 to $W/c/bridge ($ME)" "$W/out" ||
  note "summary line: $(cat "$W/out")"
no_value_printed
verdict copies_own_secrets_only

run --check
((RC == 0)) || note "--check exit $RC: $(cat "$W/err")"
printf 'CANARY-new-value\n' > "$W/c/src/core_bridge_token"
run
((RC == 0)) || note "rerun exit $RC"
cmp -s "$W/c/src/core_bridge_token" "$W/c/core/core_bridge_token" || note "core token not replaced"
cmp -s "$W/c/src/core_bridge_token" "$W/c/bridge/core_bridge_token" || note "bridge token not replaced"
no_value_printed
verdict rerun_replaces_stale_copies

chmod 700 "$W/c/core"
touch "$W/c/core/extra"
chmod 500 "$W/c/core"
run --check
((RC == 1)) || note "--check with an extra file exit $RC"
grep -qx "toolaah-secrets-init: $W/c/core holds 6 entries, want 5" "$W/err" || note "message: $(cat "$W/err")"
chmod 700 "$W/c/core"
rm -f "$W/c/core/extra"
chmod 500 "$W/c/core"
chmod 444 "$W/c/core/smtp_password"
run --check
((RC == 1)) || note "--check with mode 444 exit $RC"
grep -qF "smtp_password not mode 400" "$W/err" || note "message: $(cat "$W/err")"
before=$(find "$W/c" -printf '%p %m\n' | sort)
run --check
[[ $(find "$W/c" -printf '%p %m\n' | sort) == "$before" ]] || note "--check changed something"
verdict check_reports_wrong_outputs

for n in sheets_sa.json smtp_password; do
  fresh
  if [[ $n == sheets_sa.json ]]; then rm "$W/c/src/$n"; else : > "$W/c/src/$n"; fi
  before=$(find "$W/c/core" "$W/c/bridge" -printf '%p %m\n' | sort)
  run
  ((RC == 3)) || note "$n: exit $RC, want 3"
  grep -qF "secret $W/c/src/$n missing, unreadable or empty; nothing written" "$W/err" || note "$n: message $(cat "$W/err")"
  [[ $(find "$W/c/core" "$W/c/bridge" -printf '%p %m\n' | sort) == "$before" ]] || note "$n: outputs changed"
  no_value_printed
done
verdict missing_or_empty_source_refused

"$INIT" --bogus > "$W/out" 2> "$W/err"
(($? == 2)) || note "--bogus not exit 2"
grep -q 'usage: ' "$W/err" || note "no usage line"
"$INIT" --core-owner node > "$W/out" 2> "$W/err"
(($? == 2)) || note "--core-owner node not exit 2"
verdict usage

((FAILS == 0)) || exit 1
