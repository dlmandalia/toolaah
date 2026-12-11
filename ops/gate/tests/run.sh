#!/usr/bin/env bash
# ops/gate script test (CR-093, ADR-029 S-03). Test name: ops_gate.
#
# Puts a stub curl first on PATH that records its argv and the contents of every `-H @file` it
# gets, then runs ops/gate/{open,close,release}.sh against a temp key file and checks: method,
# path and body; X-Gate-Key carries the key; the key is in no recorded argv and no script output;
# a 409 exits non-zero; a missing, empty or blank key file and a non-digit --id exit non-zero
# without running curl.
#
# Usage: bash ops/gate/tests/run.sh
# Reads no environment variables and reaches no server. Needs bash only.
# Prints "ops_gate: PASS" or "ops_gate: FAIL <reason>"; exits 0 only on PASS.
set -uo pipefail

DIR=$(cd "$(dirname "$0")/.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
KEY=ops-gate-91c4-key
REC=$WORK/rec

fail() {
  echo "ops_gate: FAIL $1"
  exit 1
}

mkdir -p "$WORK/bin" "$REC"
cat >"$WORK/bin/curl" <<STUB
#!/usr/bin/env bash
: >"$REC/argv"; : >"$REC/headers"
prev=
for a in "\$@"; do
  printf '%s\n' "\$a" >>"$REC/argv"
  if [[ \$prev == -H && \$a == @* ]]; then cat "\${a#@}" >>"$REC/headers"; fi
  prev=\$a
done
printf '{"stub":true}\n%s' "\$(<"$REC/status")"
STUB
chmod +x "$WORK/bin/curl"

printf '  %s \n\n' "$KEY" >"$WORK/key"
: >"$WORK/empty"
printf ' \n\t\n' >"$WORK/blank"

# Runs ops/gate/$1.sh with the stub answering $2; the rest are the script arguments.
run() {
  local script=$1 status=$2
  shift 2
  rm -f "$REC/argv" "$REC/headers"
  printf '%s' "$status" >"$REC/status"
  PATH="$WORK/bin:$PATH" bash "$DIR/$script.sh" "$@" >"$WORK/out" 2>&1
}

has_arg() { grep -qxF -- "$1" "$REC/argv"; }

# Checks one 2xx run of $1 against $2 (URL) and, when given, $3 (body).
check_sent() {
  local name=$1 url=$2 body=${3:-}
  [[ -s $REC/argv ]] || fail "$name: curl not run"
  has_arg -X && has_arg POST || fail "$name: not a POST"
  has_arg "$url" || fail "$name: URL is not $url"
  if [[ -n $body ]]; then has_arg "$body" || fail "$name: body is not $body"; fi
  has_arg 'X-Source: ui' || fail "$name: no X-Source: ui"
  has_arg 'X-Actor: ops' || fail "$name: no X-Actor"
  grep -q '^Idempotency-Key: gate-' "$REC/argv" || fail "$name: no Idempotency-Key"
  grep -qF "X-Gate-Key: $KEY"$'\r' "$REC/headers" || fail "$name: X-Gate-Key does not carry the key"
  ! grep -qF "$KEY" "$REC/argv" || fail "$name: the key is in curl's argv"
  ! grep -qF "$KEY" "$WORK/out" || fail "$name: the key is in the script output"
  grep -q '^HTTP 200$' "$WORK/out" || fail "$name: no HTTP status printed"
  grep -qF '{"stub":true}' "$WORK/out" || fail "$name: no response body printed"
}

CORE=http://127.0.0.1:8080
run open 200 --key-file "$WORK/key" --actor ops --approval-text 'ship "it"' || fail "open: exit $?"
check_sent open "$CORE/v1/settings/outbound-gate/open" '{"confirm":true,"approval_text":"ship \"it\""}'
first=$(grep '^Idempotency-Key:' "$REC/argv")

run close 200 --key-file "$WORK/key" --actor ops || fail "close: exit $?"
check_sent close "$CORE/v1/settings/outbound-gate/close"

run release 200 --key-file "$WORK/key" --actor ops --id 42 --core-url http://core:9 ||
  fail "release: exit $?"
check_sent release "http://core:9/v1/outbox/held/42/release"

run open 200 --key-file "$WORK/key" --actor ops --approval-text ok || fail "open again: exit $?"
[[ $(grep '^Idempotency-Key:' "$REC/argv") != "$first" ]] || fail "Idempotency-Key is reused"

run release 409 --key-file "$WORK/key" --actor ops --id 1 && fail "release: 409 exits 0"
grep -q '^HTTP 409$' "$WORK/out" || fail "release: 409 not printed"

declare -A extra=([open]='--approval-text ok' [close]='' [release]='--id 1')
for script in open close release; do
  for file in "$WORK/missing" "$WORK/empty" "$WORK/blank"; do
    # shellcheck disable=SC2086
    run "$script" 200 --key-file "$file" --actor ops ${extra[$script]} &&
      fail "$script: ${file##*/} key file exits 0"
    [[ -e $REC/argv ]] && fail "$script: curl ran with a ${file##*/} key file"
    grep -qF "$file" "$WORK/out" || fail "$script: error does not name ${file##*/}"
  done
done
for id in abc 1x '' -1 '1 2'; do
  run release 200 --key-file "$WORK/key" --actor ops --id "$id" && fail "release: --id '$id' exits 0"
  [[ -e $REC/argv ]] && fail "release: curl ran with --id '$id'"
done

echo "ops_gate: PASS"
