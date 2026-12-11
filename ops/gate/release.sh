#!/usr/bin/env bash
# Releases one held outbox row on core (CR-093, ADR-029 S-03): POST /v1/outbox/held/N/release.
#
# Usage: bash ops/gate/release.sh --key-file PATH --actor NAME --id N [--core-url URL]
#   --key-file  file holding the gate key (X-Gate-Key); read once, trimmed, never printed
#   --actor     operator name sent as X-Actor
#   --id        held outbox row id, digits only
#   --core-url  core base URL                          (default http://127.0.0.1:8080)
#
# Sends X-Source: ui, X-Actor, a fresh Idempotency-Key and X-Gate-Key, with no body. The key goes
# to curl only through a header file written by a bash builtin, so it is never in any argv, never
# echoed and never written to a regular file.
# Reads no environment variables. Needs curl on PATH.
# Prints the HTTP status and the response body.
# Exit codes: 0 on 2xx, 1 on any other answer or no answer, 2 on bad arguments or a missing or
# empty key file.
set -uo pipefail

CORE_URL=http://127.0.0.1:8080
KEY_FILE=
ACTOR=
ID=

usage() {
  echo "usage: $0 --key-file PATH --actor NAME --id N [--core-url URL]" >&2
  exit 2
}
while [[ $# -gt 0 ]]; do
  [[ $# -ge 2 ]] || usage
  case $1 in
    --key-file) KEY_FILE=$2 ;;
    --actor) ACTOR=$2 ;;
    --id) ID=$2 ;;
    --core-url) CORE_URL=$2 ;;
    *) usage ;;
  esac
  shift 2
done
[[ -n $KEY_FILE && -n $ACTOR && $ID =~ ^[0-9]+$ ]] || usage

# The gate key, trimmed, read with builtins only.
key=
[[ -f $KEY_FILE && -r $KEY_FILE ]] && key=$(<"$KEY_FILE")
key=${key#"${key%%[![:space:]]*}"}
key=${key%"${key##*[![:space:]]}"}
if [[ -z $key ]]; then
  echo "error: gate key file missing or empty: $KEY_FILE" >&2
  exit 2
fi

printf -v idem 'gate-release-%x-%x%x' "$$" "${SRANDOM:-$RANDOM}" "${SRANDOM:-$RANDOM}"
out=$(curl -sS -X POST --max-time 15 \
  -H @<(printf 'X-Gate-Key: %s\r\n' "$key") \
  -H 'X-Source: ui' -H "X-Actor: $ACTOR" -H "Idempotency-Key: $idem" \
  -w '\n%{http_code}' "$CORE_URL/v1/outbox/held/$ID/release")
status=${out##*$'\n'}
echo "HTTP $status"
[[ $out == *$'\n'* ]] && printf '%s\n' "${out%$'\n'*}"
[[ $status =~ ^2[0-9][0-9]$ ]]
