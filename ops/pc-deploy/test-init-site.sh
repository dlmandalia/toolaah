#!/usr/bin/env bash
# Self-test for ops/pc-deploy/init-site.sh (CR-206c). Runs the script only with
# --dir under a mktemp -d folder, or with the default --dir in a copy of the
# script laid out like the repo in that folder (CR-214), and needs no Docker. Generated secret values
# are read back from those folders only to compare them; none is printed.
# Usage: bash ops/pc-deploy/test-init-site.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(cd "$HERE/../.." && pwd)
INIT=$HERE/init-site.sh
CHECK=$REPO/deploy/site/common/check_site.py
BASE_SITE=$REPO/deploy/site/pc-single/site.toml
NAMES=(pg_superuser_password pg_app_password pg_mon_password pg_repl_password core_bridge_token)
W=$(mktemp -d)
FAILS=0
trap 'rm -rf -- "$W"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

for t in python3 sha256sum stat; do
  command -v "$t" > /dev/null || { echo "test: $t not found" >&2; exit 2; }
done
mkdir -p "$W/out"

# raw TAG ARGS...: runs init-site.sh with ARGS; sets RC, OUT and ERR.
# run TAG DIR: the same with --dir DIR.
raw() {
  local tag=$1
  shift
  OUT=$W/out/$tag.out ERR=$W/out/$tag.err
  set +e
  bash "$INIT" "$@" > "$OUT" 2> "$ERR"
  RC=$?
  set -e
}
run() { raw "$1" --dir "$2"; }

fail() { echo "  $*" >&2; exit 1; }
case_() {
  local name=$1
  shift
  if ("$@"); then echo "PASS $name"; else echo "FAIL $name"; FAILS=$((FAILS + 1)); fi
}

# hashes DIR: sha256 and mode of every secret and site.toml, one line each.
hashes() {
  local f
  for f in "$1"/secrets/* "$1/site.toml"; do
    printf '%s %s\n' "$(stat -c %a "$f")" "$(sha256sum < "$f")"
  done
}

# expected_json: pc-single/site.toml with the [wa] table (CR-214: committed in it), as sorted JSON.
expected_json() {
  python3 -I -B -c '
import json, sys, tomllib
with open(sys.argv[1], "rb") as f:
    d = tomllib.load(f)
d["wa"] = {
    "core_url": "http://toolaah-core:8080",
    "token_file": "/run/secrets/core_bridge_token",
    "gowa_url": "http://toolaah-gowa:3000",
    "queue_dir": "/var/lib/toolaah/waqueue",
    "outbound_enabled": False,
}
print(json.dumps(d, sort_keys=True))' "$BASE_SITE"
}
toml_json() {
  python3 -I -B -c '
import json, sys, tomllib
with open(sys.argv[1], "rb") as f:
    print(json.dumps(tomllib.load(f), sort_keys=True))' "$1"
}

D1=$W/fresh/site
t_fresh_run() {
  run fresh "$D1"
  ((RC == 0)) || fail "exit $RC"
  [[ $(stat -c %a "$D1/secrets") == 700 ]] || fail "secrets/ not mode 700"
  local n=0 f name
  for f in "$D1"/secrets/*; do n=$((n + 1)); done
  ((n == 5)) || fail "$n entries in secrets/, want 5"
  for name in "${NAMES[@]}"; do
    f=$D1/secrets/$name
    [[ -f $f && ! -L $f ]] || fail "$name not a regular file"
    [[ $(stat -c '%a %s' "$f") == '600 43' ]] || fail "$name not mode 600 / 43 bytes"
    LC_ALL=C grep -qxE '[A-Za-z0-9_-]{43}' "$f" || fail "$name not URL-safe base64"
  done
  grep -qx 'init-site: done, 5 created, 0 kept' "$OUT" || fail "no summary line"
}
case_ fresh_run t_fresh_run

t_site_valid() {
  python3 -I -B "$CHECK" "$D1/site.toml" > /dev/null || fail "check_site.py rejected site.toml"
  [[ $(stat -c %a "$D1/site.toml") == 644 ]] || fail "site.toml not mode 644"
  python3 -I -B -c '
import sys, tomllib
with open(sys.argv[1], "rb") as f:
    d = tomllib.load(f)
assert d["db"]["sync_mode"] == "single_node"
assert "sync_standbys" not in d["db"]
assert d["wa"]["outbound_enabled"] is False
assert d["wa"]["token_file"] == "/run/secrets/core_bridge_token"' "$D1/site.toml" || fail "site.toml values"
  [[ $(toml_json "$D1/site.toml") == "$(expected_json)" ]] || fail "site.toml differs from pc-single + [wa]"
}
case_ site_valid t_site_valid

t_rerun_noop() {
  local before name
  before=$(hashes "$D1")
  run rerun "$D1"
  ((RC == 0)) || fail "exit $RC"
  [[ $(hashes "$D1") == "$before" ]] || fail "files changed"
  for name in "${NAMES[@]}"; do
    grep -qx "secret kept: secrets/$name" "$OUT" || fail "no kept line for $name"
  done
  grep -qx "site.toml kept: $D1/site.toml" "$OUT" || fail "no kept line for site.toml"
  grep -qx 'init-site: done, 0 created, 5 kept' "$OUT" || fail "no summary line"
}
case_ rerun_noop t_rerun_noop

t_missing_recreated() {
  local D=$W/missing/site name old_app
  run missing1 "$D"
  ((RC == 0)) || fail "first run exit $RC"
  old_app=$(sha256sum < "$D/secrets/pg_app_password")
  local before_other
  before_other=$(for name in pg_superuser_password pg_mon_password pg_repl_password core_bridge_token; do
    sha256sum < "$D/secrets/$name"
  done; sha256sum < "$D/site.toml")
  rm -- "$D/secrets/pg_app_password"
  run missing2 "$D"
  ((RC == 0)) || fail "second run exit $RC"
  grep -qx 'secret created: secrets/pg_app_password' "$OUT" || fail "pg_app_password not created"
  [[ $(grep -c '^secret created:' "$OUT") == 1 ]] || fail "more than one secret created"
  [[ $(stat -c '%a %s' "$D/secrets/pg_app_password") == '600 43' ]] || fail "new file not 600 / 43"
  [[ $(sha256sum < "$D/secrets/pg_app_password") != "$old_app" ]] || fail "same value as before"
  [[ $(for name in pg_superuser_password pg_mon_password pg_repl_password core_bridge_token; do
    sha256sum < "$D/secrets/$name"
  done; sha256sum < "$D/site.toml") == "$before_other" ]] || fail "other files changed"
}
case_ missing_recreated t_missing_recreated

t_distinct_runs() {
  local a=$W/distinct/a b=$W/distinct/b
  run distinct_a "$a"
  ((RC == 0)) || fail "run a exit $RC"
  run distinct_b "$b"
  ((RC == 0)) || fail "run b exit $RC"
  [[ $(cat "$a"/secrets/* "$b"/secrets/* | wc -c) == 430 ]] || fail "wrong total size"
  [[ $(for f in "$a"/secrets/* "$b"/secrets/*; do cat "$f"; echo; done | sort -u | wc -l) == 10 ]] \
    || fail "values not all distinct"
}
case_ distinct_runs t_distinct_runs

t_existing_bad_mode_refused() {
  local D=$W/badmode/site f before
  mkdir -p "$D"
  (umask 077 && mkdir "$D/secrets")
  f=$D/secrets/pg_mon_password
  printf 'synthetic-preexisting-value' > "$f"
  chmod 644 "$f"
  before=$(sha256sum < "$f")
  run badmode "$D"
  ((RC != 0)) || fail "exit 0"
  grep -qF "$f" "$ERR" || fail "error does not name $f"
  [[ $(stat -c %a "$f") == 644 ]] || fail "mode changed"
  [[ $(sha256sum < "$f") == "$before" ]] || fail "content changed"
}
case_ existing_bad_mode_refused t_existing_bad_mode_refused

t_existing_site_kept() {
  local D=$W/sitekept/site before
  mkdir -p "$D"
  sed 's/^concurrency = 64$/concurrency = 32/' "$BASE_SITE" > "$D/site.toml"
  python3 -I -B "$CHECK" "$D/site.toml" > /dev/null || fail "fixture site.toml invalid"
  before=$(sha256sum < "$D/site.toml")
  run sitekept "$D"
  ((RC == 0)) || fail "exit $RC"
  grep -qx "site.toml kept: $D/site.toml" "$OUT" || fail "no kept line"
  [[ $(sha256sum < "$D/site.toml") == "$before" ]] || fail "site.toml changed"
}
case_ existing_site_kept t_existing_site_kept

t_invalid_site_refused() {
  local D=$W/siteinvalid/site before
  mkdir -p "$D"
  sed 's/^sync_mode = "single_node"$/sync_mode = "bogus"/' "$BASE_SITE" > "$D/site.toml"
  before=$(sha256sum < "$D/site.toml")
  run siteinvalid "$D"
  ((RC != 0)) || fail "exit 0"
  grep -q '^FAIL ' "$ERR" || fail "checker FAIL reason not shown"
  [[ $(sha256sum < "$D/site.toml") == "$before" ]] || fail "site.toml changed"
}
case_ invalid_site_refused t_invalid_site_refused

# CR-214 (#1000): with no --dir the site folder is <repo>/deploy/site/pc-single, the one
# deploy/compose.pc-only.yaml reads; its committed site.toml (with [wa]) is kept.
t_default_dir_is_pc_single() {
  local R=$W/repo-copy before
  mkdir -p "$R/ops/pc-deploy" "$R/deploy/site" "$R/contracts/schemas"
  cp "$INIT" "$R/ops/pc-deploy/init-site.sh"
  cp "$REPO/contracts/schemas/site.schema.json" "$R/contracts/schemas/"
  cp -R "$REPO/deploy/site/common" "$REPO/deploy/site/pc-single" "$R/deploy/site/"
  rm -rf -- "$R/deploy/site/pc-single/secrets"
  before=$(sha256sum < "$R/deploy/site/pc-single/site.toml")
  OUT=$W/out/default.out ERR=$W/out/default.err
  set +e
  bash "$R/ops/pc-deploy/init-site.sh" > "$OUT" 2> "$ERR"
  RC=$?
  set -e
  ((RC == 0)) || fail "exit $RC: $(cat "$ERR")"
  [[ $(stat -c %a "$R/deploy/site/pc-single/secrets") == 700 ]] || fail "secrets/ not mode 700"
  [[ $(ls "$R/deploy/site/pc-single/secrets" | wc -l) == 5 ]] || fail "not 5 secrets"
  grep -qx "site.toml kept: $R/deploy/site/pc-single/site.toml" "$OUT" || fail "committed site.toml not kept"
  [[ $(sha256sum < "$R/deploy/site/pc-single/site.toml") == "$before" ]] || fail "site.toml changed"
  raw usage --bogus
  grep -qF 'default <repo>/deploy/site/pc-single' "$ERR" || fail "usage does not name the default"
}
case_ default_dir_is_pc_single t_default_dir_is_pc_single

t_one_wa_table() {
  [[ $(grep -c '^\[wa\]' "$BASE_SITE") == 1 ]] || fail "template has no single [wa]"
  [[ $(grep -c '^\[wa\]' "$D1/site.toml") == 1 ]] || fail "generated site.toml has $(grep -c '^\[wa\]' "$D1/site.toml") [wa] tables"
}
case_ one_wa_table t_one_wa_table

t_bad_option() {
  raw bogus --bogus
  ((RC == 2)) || fail "--bogus exit $RC"
  grep -q '^usage:' "$ERR" || fail "--bogus: no usage line"
  raw nodirval --dir
  ((RC == 2)) || fail "--dir exit $RC"
  grep -q '^usage:' "$ERR" || fail "--dir: no usage line"
}
case_ bad_option t_bad_option

t_migrate_compatible() {
  local name f
  for name in pg_superuser_password pg_app_password pg_mon_password pg_repl_password; do
    f=$D1/secrets/$name
    [[ -f $f && -r $f ]] || fail "$name missing"
    ! LC_ALL=C grep -q "[[:space:]:\\\\']" "$f" || fail "$name has a character migrate.sh must escape"
    [[ $(wc -l < "$f") == 0 ]] || fail "$name has a newline"
  done
}
case_ migrate_compatible t_migrate_compatible

t_no_secret_in_output() {
  local f
  while IFS= read -r -d '' f; do
    ! grep -rqF -f "$f" "$W/out" || fail "a value appears in captured output"
    ! grep -qF -f "$f" "$D1/site.toml" || fail "a value appears in site.toml"
  done < <(find "$W" -path '*/secrets/*' -type f -print0)
}
case_ no_secret_in_output t_no_secret_in_output

if ((FAILS)); then
  echo "test-init-site: $FAILS case(s) failed" >&2
  exit 1
fi
echo "test-init-site: all cases passed"
