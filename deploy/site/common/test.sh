#!/usr/bin/env bash
# U1.102 (M33) tests for deploy/site/common: the common site.toml, the secret-file
# manifest and check_site.py (NFR-23, NFR-13, NFR-6; 03-hld-deploy.md §2, ADR-014).
#
# Usage: bash deploy/site/common/test.sh   (from the repo root or any directory)
# Needs bash, git, python3 (stdlib tomllib) and jsonschema. Reads no env
# variables for its own config. Fixture secrets dirs are made with mktemp under /tmp
# (never /mnt/c, where file modes are not reliable) and removed on exit.
# Prints one PASS/FAIL line per test; exits non-zero if any test fails.
set -euo pipefail

if [[ $# -ne 0 ]]; then
  echo "usage: bash $0" >&2
  exit 2
fi

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
CHECK="$HERE/check_site.py"
SITE="$HERE/site.toml"
MANIFEST="$HERE/secret-files.toml"
FIXTURES="$HERE/fixtures"
FIX_SENTINEL="NOT-A-SECRET-fixture"
FILE_SENTINEL="SENTINEL-u1102-secret-file-body"

FIX="$(mktemp -d /tmp/u1102-fix.XXXXXX)"
CAP="$(mktemp -d /tmp/u1102-cap.XXXXXX)"
trap 'rm -rf "$FIX" "$CAP"' EXIT

FAILED=0
WHY=""
RC=0
OUT=""
ERR=""

# run_check <args...>: runs the checker; sets RC, OUT (stdout) and ERR (stderr).
run_check() {
  RC=0
  python3 -I -B "$CHECK" "$@" >"$CAP/out" 2>"$CAP/err" || RC=$?
  OUT="$(cat "$CAP/out")"
  ERR="$(cat "$CAP/err")"
}

# expect_rc <code> <args...>: runs the checker and checks the exit code, the single
# "FAIL <code> " line and that no sentinel leaks into the output.
expect_rc() {
  local want=$1
  shift
  run_check "$@"
  if [[ $RC -ne $want ]]; then
    WHY="checker $* exited $RC, want $want"
    return 1
  fi
  if [[ $want -ne 0 ]]; then
    local n
    n=$(printf '%s\n%s\n' "$OUT" "$ERR" | grep -cE '^FAIL [0-9]+ ' || true)
    if [[ $n -ne 1 ]] || ! grep -qE "^FAIL $want " <<<"$ERR"; then
      WHY="checker $* printed $n FAIL lines, want one 'FAIL $want ' on stderr"
      return 1
    fi
  fi
  if grep -qF -e "$FIX_SENTINEL" -e "$FILE_SENTINEL" <<<"$OUT$ERR"; then
    WHY="checker $* printed a secret sentinel"
    return 1
  fi
  return 0
}

# manifest_names <role|all>: prints the manifest secret names for a role.
manifest_names() {
  python3 -I -B -c '
import sys, tomllib
with open(sys.argv[1], "rb") as f:
    m = tomllib.load(f)
for s in m["secret"]:
    if sys.argv[2] == "all" or sys.argv[2] in s["roles"]:
        print(s["name"])
' "$MANIFEST" "$1"
}

# make_secrets <dir> <role>: one non-empty mode-600 file per manifest entry for the role.
make_secrets() {
  local dir=$1 name
  mkdir -p "$dir"
  chmod 700 "$dir"
  for name in $(manifest_names "$2"); do
    printf '%s\n' "$FILE_SENTINEL" >"$dir/$name"
    chmod 600 "$dir/$name"
  done
}

# site_for_role <role>: prints the path of a copy of the common site.toml with role changed.
site_for_role() {
  local out="$FIX/site-$1.toml"
  sed -E "s/^role = \"primary\"/role = \"$1\"/" "$SITE" >"$out"
  printf '%s\n' "$out"
}

# snapshot: repo status plus a checksum listing of deploy/site/common and the fixture dir.
snapshot() {
  git -C "$ROOT" status --porcelain
  (cd "$HERE" && find . -print0 | sort -z | xargs -0 ls -ld --time-style=+%s | awk '{print $1, $5, $6, $7}')
  (cd "$HERE" && find . -type f -print0 | sort -z | xargs -0 sha256sum)
  (cd "$FIX" && find . -print0 | sort -z | xargs -0 ls -ld --time-style=+%s | awk '{print $1, $5, $6, $7}')
  (cd "$FIX" && find . -type f -print0 | sort -z | xargs -0 -r sha256sum)
}

check_inputs_exist() {
  local f
  for f in "$CHECK" "$SITE" "$MANIFEST" "$FIXTURES"; do
    if [[ ! -e $f ]]; then
      WHY="missing ${f#"$ROOT"/}"
      return 1
    fi
  done
}

t_at_nfr_23_a() {
  check_inputs_exist || return 1
  expect_rc 0 "$SITE" || return 1
  local base_out=$OUT base_err=$ERR base_rc=$RC
  expect_rc 7 "$FIXTURES/unknown_top_key.toml" || return 1
  expect_rc 5 "$FIXTURES/env_table_key.toml" || return 1
  expect_rc 5 "$FIXTURES/env_file_key.toml" || return 1
  expect_rc 5 "$FIXTURES/dollar_brace_value.toml" || return 1
  expect_rc 7 "$FIXTURES/missing_sync_mode.toml" || return 1
  local rc=0
  env DATABASE_URL=junk://u:p@x/db PGPASSWORD=junk TOOLAAH_SITE=junk TOOLAAH_CONFIG=/junk python3 -I -B "$CHECK" "$SITE" >"$CAP/out" 2>"$CAP/err" || rc=$?
  if [[ $rc -ne $base_rc || "$(cat "$CAP/out")" != "$base_out" || "$(cat "$CAP/err")" != "$base_err" ]]; then
    WHY="checker output or exit code changes with env vars set"
    return 1
  fi
  if grep -qE 'envi[r]on|gete[n]v|pute[n]v' "$CHECK"; then
    WHY="check_site.py mentions an env accessor"
    return 1
  fi
}

t_at_nfr_13_a() {
  check_inputs_exist || return 1
  local bad
  bad=$(python3 -I -B -c '
import re, sys, tomllib
with open(sys.argv[1], "rb") as f:
    site = tomllib.load(f)
with open(sys.argv[2], "rb") as f:
    names = {s["name"] for s in tomllib.load(f)["secret"]}
seen = 0
def walk(node, path):
    global seen
    for k, v in node.items():
        p = path + k
        if isinstance(v, dict):
            walk(v, p + ".")
        elif k.endswith("_file"):
            seen += 1
            m = re.fullmatch(r"/run/secrets/([^/]+)", v)
            if not m or m.group(1) not in names:
                print(p)
walk(site, "")
if seen == 0:
    print("no *_file keys")
' "$SITE" "$MANIFEST")
  if [[ -n $bad ]]; then
    WHY="bad *_file in site.toml: $bad"
    return 1
  fi
  expect_rc 6 "$FIXTURES/inline_db_password.toml" || return 1
  expect_rc 6 "$FIXTURES/password_in_url.toml" || return 1
  expect_rc 8 "$FIXTURES/password_file_outside_run_secrets.toml" || return 1
  local d="$FIX/nfr13"
  make_secrets "$d/ok" primary
  expect_rc 0 "$SITE" "$d/ok" || return 1
  make_secrets "$d/missing" primary
  rm "$d/missing/pg_mon_password"
  expect_rc 9 "$SITE" "$d/missing" || return 1
  make_secrets "$d/empty" primary
  printf ' \n' >"$d/empty/openai_key"
  expect_rc 10 "$SITE" "$d/empty" || return 1
  make_secrets "$d/mode" primary
  chmod 644 "$d/mode/pg_app_password"
  expect_rc 11 "$SITE" "$d/mode" || return 1
}

t_at_nfr_6_a() {
  check_inputs_exist || return 1
  local pat hits
  pat='-----BEGIN[ ].*PRIVATE[ ]KEY|sk-[A-Za-z0-9]{20,}|gh[p]_|AKIA[0-9A-Z]{16}|xox[bp]-|eyJ[A-Za-z0-9_-]+[.]eyJ'
  pat+="|[\"'][^\"' ]*[A-Za-z0-9+/]{32,}={0,2}[^\"' ]*[\"']"
  hits=$(grep -rlE -e "$pat" "$HERE" || true)
  if [[ -n $hits ]]; then
    WHY="secret-like content in: $hits"
    return 1
  fi
  local name
  for name in $(manifest_names all); do
    if [[ -n $(find "$HERE" -name "$name") ]]; then
      WHY="a file under deploy/site/common is named $name"
      return 1
    fi
  done
  if git -C "$ROOT" ls-files | grep -q '/secrets/'; then
    WHY="git tracks a path under secrets/"
    return 1
  fi
  local p
  for p in secrets/pg_app_password deploy/site/pc/secrets/pg_app_password; do
    if ! git -C "$ROOT" check-ignore -q "$p"; then
      WHY="$p is not git-ignored"
      return 1
    fi
  done
}

t_implements_port_against_mock() {
  check_inputs_exist || return 1
  local role site d want got
  for role in primary standby wa; do
    site=$(site_for_role "$role")
    d="$FIX/mock-$role"
    make_secrets "$d" "$role"
    want=$(manifest_names "$role" | sort | tr '\n' ' ')
    got=$(cd "$d" && ls | sort | tr '\n' ' ')
    if [[ $want != "$got" || -z $want ]]; then
      WHY="$role secrets dir holds [$got], want [$want]"
      return 1
    fi
    expect_rc 0 "$site" "$d" || return 1
    if [[ $OUT != "OK $site" ]]; then
      WHY="$role: stdout [$OUT], want [OK $site]"
      return 1
    fi
  done
  local n
  n=$(manifest_names primary | wc -l)
  if [[ $n -ne 10 || $(manifest_names standby | sort | tr '\n' ' ') != "pg_repl_password pg_superuser_password " ||
    $(manifest_names wa) != "core_bridge_token" ]]; then
    WHY="manifest role sets differ from primary=10, standby=superuser+repl, wa=core_bridge_token"
    return 1
  fi
}

t_errors_typed_zero_writes() {
  check_inputs_exist || return 1
  local d="$FIX/typed"
  make_secrets "$d/missing" primary
  rm "$d/missing/core_bridge_token"
  make_secrets "$d/empty" primary
  : >"$d/empty/smtp_password"
  make_secrets "$d/mode" primary
  chmod 640 "$d/mode/sheets_sa.json"
  local before after
  before=$(snapshot)
  # code|args (fields split on spaces; no spaces in these paths).
  local cases=(
    "2|"
    "2|$SITE $d/missing extra"
    "3|$FIX/no-such-site.toml"
    "3|$SITE $FIX/no-such-secrets-dir"
    "4|$FIXTURES/bad_toml.toml"
    "5|$FIXTURES/env_table_key.toml"
    "6|$FIXTURES/inline_db_password.toml"
    "7|$FIXTURES/unknown_top_key.toml"
    "8|$FIXTURES/unknown_secret_name.toml"
    "9|$SITE $d/missing"
    "10|$SITE $d/empty"
    "11|$SITE $d/mode"
  )
  local c code args seen=" "
  for c in "${cases[@]}"; do
    code=${c%%|*}
    args=${c#*|}
    # shellcheck disable=SC2086
    expect_rc "$code" $args || return 1
    seen+="$code "
  done
  for code in 2 3 4 5 6 7 8 9 10 11; do
    if [[ $seen != *" $code "* ]]; then
      WHY="no case produced exit $code"
      return 1
    fi
  done
  after=$(snapshot)
  if [[ $before != "$after" ]]; then
    WHY="repo, deploy/site/common or the fixture dir changed during the rejection runs"
    return 1
  fi
}

# CR-209: [wa] is accepted through the schema; an inline token, an unknown key and a
# token_file outside /run/secrets stay rejected.
t_wa_table() {
  check_inputs_exist || return 1
  expect_rc 0 "$FIXTURES/wa_full.toml" || return 1
  if [[ $OUT != "OK $FIXTURES/wa_full.toml" ]]; then
    WHY="wa_full: stdout [$OUT], want [OK $FIXTURES/wa_full.toml]"
    return 1
  fi
  expect_rc 6 "$FIXTURES/wa_inline_token.toml" || return 1
  expect_rc 7 "$FIXTURES/wa_unknown_key.toml" || return 1
  expect_rc 8 "$FIXTURES/wa_token_file_outside_run_secrets.toml" || return 1
}

run_test() {
  local name=$1 fn=$2
  WHY=""
  if "$fn"; then
    echo "PASS $name"
  else
    echo "FAIL $name: ${WHY:-unknown}"
    FAILED=1
  fi
}

run_test AT-NFR-23-a t_at_nfr_23_a
run_test AT-NFR-13-a t_at_nfr_13_a
run_test AT-NFR-6-a t_at_nfr_6_a
run_test site_common_implements_port_against_mock t_implements_port_against_mock
run_test site_common_errors_typed_zero_writes t_errors_typed_zero_writes
run_test site_common_wa_table t_wa_table

exit "$FAILED"
