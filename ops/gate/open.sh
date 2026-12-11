#!/usr/bin/env bash
# Opens the outbound gate on core (CR-093, ADR-029 S-03): POST /v1/settings/outbound-gate/open.
#
# Usage: bash ops/gate/open.sh --key-file PATH --actor NAME --approval-text TEXT [--core-url URL]
#   --key-file       file holding the gate key (X-Gate-Key); read once, trimmed, never printed
#   --actor          operator name sent as X-Actor
#   --approval-text  approval text recorded with the open
#   --core-url       core base URL                     (default http://127.0.0.1:8080)
#
# Sends X-Source: ui, X-Actor, a fresh Idempotency-Key and X-Gate-Key, and the body
# {"confirm":true,"approval_text":TEXT}. The key goes to curl only through a header file written
# by a bash builtin, so it is never in any argv, never echoed and never written to a regular file.
# Reads no environment variables. Needs curl on PATH.
# Prints the HTTP status and the response body.
# Exit codes: 0 on 2xx, 1 on any other answer or no answer, 2 on bad arguments or a missing or
# empty key file.
set -uo pipefail

CORE_URL=http://127.0.0.1:8080
KEY_FILE=
ACTOR=
TEXT=

usage() {
  echo "usage: $0 --key-file PATH --actor NAME --approval-text TEXT [--core-url URL]" >&2
  exit 2
}
while [[ $# -gt 0 ]]; do
  [[ $# -ge 2 ]] || usage
  case $1 in
    --key-file) KEY_FILE=$2 ;;
    --actor) ACTOR=$2 ;;
    --approval-text) TEXT=$2 ;;
    --core-url) CORE_URL=$2 ;;
    *) usage ;;
  esac
  shift 2
done
[[ -n $KEY_FILE && -n $ACTOR && -n $TEXT ]] || usage

# The gate key, trimmed, read with builtins only.
key=
[[ -f $KEY_FILE && -r $KEY_FILE ]] && key=$(<"$KEY_FILE")
key=${key#"${key%%[![:space:]]*}"}
key=${key%"${key##*[![:space:]]}"}
if [[ -z $key ]]; then
  echo "error: gate key file missing or empty: $KEY_FILE" >&2
  exit 2
fi

# A JSON string literal for $1.
json_str() {
  local s=$1
  s=${s//\\/\\\\}
  s=${s//\"/\\\"}
  s=${s//$'\n'/\\n}
  s=${s//$'\r'/\\r}
  s=${s//$'\t'/\\t}
  printf '"%s"' "$s"
}

printf -v idem 'gate-open-%x-%x%x' "$$" "${SRANDOM:-$RANDOM}" "${SRANDOM:-$RANDOM}"
body="{\"confirm\":true,\"approval_text\":$(json_str "$TEXT")}"
out=$(curl -sS -X POST --max-time 15 \
  -H @<(printf 'X-Gate-Key: %s\r\n' "$key") \
  -H 'X-Source: ui' -H "X-Actor: $ACTOR" -H "Idempotency-Key: $idem" \
  -H 'content-type: application/json' --data-binary "$body" \
  -w '\n%{http_code}' "$CORE_URL/v1/settings/outbound-gate/open")
status=${out##*$'\n'}
echo "HTTP $status"
[[ $out == *$'\n'* ]] && printf '%s\n' "${out%$'\n'*}"
[[ $status =~ ^2[0-9][0-9]$ ]]
