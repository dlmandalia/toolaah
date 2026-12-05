#!/usr/bin/env bash
# CR-052 (U2.15, M33) safety checks for the committed G-PC evidence evidence/U2.15/gpc.json
# (produced by ops/standby/gpc-probe.py). Checks the safety fields only, not the pass/fail result,
# and that no G-VPS result file is tracked.
#
# Usage: bash ops/standby/tests/gpc_json.sh   (from the repo root or any directory)
# Needs bash, git and python3 (-I). Never runs the probe.
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -euo pipefail

if [[ $# -ne 0 ]]; then
  echo "usage: bash $0" >&2
  exit 2
fi

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
GPC="$ROOT/evidence/U2.15/gpc.json"

FAILED=0

pass() { echo "PASS $1"; }
fail() { echo "FAIL $1: $2"; FAILED=1; }

# field_is <name> <json literal>: the top-level key <name> equals the JSON value <json literal>
# (type included, so "false" the string or 0 do not count as false).
field_is() {
  local got
  if got="$(python3 -I - "$GPC" "$1" "$2" <<'EOF'
import json, sys
path, key, want = sys.argv[1], sys.argv[2], json.loads(sys.argv[3])
with open(path, encoding="utf-8") as f:
    d = json.load(f)
if key not in d:
    print("missing")
    sys.exit(1)
v = d[key]
if type(v) is not type(want) or v != want:
    print(json.dumps(v))
    sys.exit(1)
EOF
  )"; then
    pass "$1 == $2"
  else
    fail "$1 == $2" "got ${got:-unreadable}"
  fi
}

if [[ -f "$GPC" ]] && python3 -I -c 'import json,sys; json.load(open(sys.argv[1], encoding="utf-8"))' "$GPC" 2>/dev/null; then
  pass "evidence/U2.15/gpc.json exists and parses as JSON"
  field_is schema '"gpc/1"'
  field_is gate '"G-PC"'
  field_is production_install_done false
  field_is real_data_loaded false
  field_is torn_down_clean true
else
  fail "evidence/U2.15/gpc.json exists and parses as JSON" "missing or not JSON"
  for c in 'schema == "gpc/1"' 'gate == "G-PC"' 'production_install_done == false' \
    'real_data_loaded == false' 'torn_down_clean == true'; do
    fail "$c" "no gpc.json"
  done
fi

TRACKED="$(cd "$ROOT" && git ls-files | grep -i gvps.json || true)"
if [[ -z "$TRACKED" ]]; then
  pass "no gvps.json tracked"
else
  fail "no gvps.json tracked" "$(echo "$TRACKED" | tr '\n' ' ')"
fi

exit "$FAILED"
