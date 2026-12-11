#!/usr/bin/env bash
# U2.15 (M33) tests for ops/standby/check.sh and deploy/site/vps/ (NFR-22, NFR-8, NFR-18;
# 04-lld/02-w2-standby.md §2-3).
#
# Usage: bash ops/standby/tests/run.sh   (from the repo root or any directory)
# Needs bash, coreutils, awk and python3 (-I, tomllib, jsonschema). No VPS, primary or tailnet:
# psql, pg_test_fsync, tailscale and uname are the stubs in tests/stubs/, put first on PATH, and
# answer from tests/fixtures/healthy/ overlaid with tests/fixtures/<variant>/. Each case gets a
# fresh mktemp dir under /tmp for its site file, fixture secret file and --out, removed on exit.
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -euo pipefail

# One { } group so bash parses the file once (re-reading it from /mnt/c after each command is slow).
{

if [[ $# -ne 0 ]]; then
  echo "usage: bash $0" >&2
  exit 2
fi

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../../.." && pwd)"
CHECK="$ROOT/ops/standby/check.sh"
VPS="$ROOT/deploy/site/vps"
STUBS="$HERE/stubs"
FIXTURES="$HERE/fixtures"
SECRET="fixture-mon-secret-NOT-REAL-u215"
SYS_PATH="$PATH"

WORK="$(mktemp -d /tmp/u215-test.XXXXXX)"
trap 'rm -rf "$WORK"' EXIT

FAILED=0
WHY=""
DETAIL=""
C=""
N=0
RC=0
OUT=""
ERR=""

# write_site <sync_mode>: writes $C/site.toml for this case (primary host toolaah-pc).
write_site() {
  cat >"$C/site.toml" <<EOF
role = "standby"
site = "vps"

[db]
url = "postgresql://toolaah_mon@toolaah-pc:5432/toolaah"
password_file = "$C/pg_repl_password"
mon_password_file = "$C/pg_mon_password"
sync_mode = "$1"
sync_standbys = ["vps"]

[tailnet]
host = "vps"
EOF
}

# new_case [variant...]: fresh case dir $C with stubs in $C/bin, fixture = healthy + variants,
# a mode-600 fixture secret file and a sync_mode = "vps" site file.
new_case() {
  N=$((N + 1))
  C="$WORK/case$N"
  mkdir -p "$C/bin/fixture" "$C/fsync"
  cp "$STUBS"/* "$C/bin/"
  chmod +x "$C/bin"/*
  cp "$FIXTURES/healthy"/* "$C/bin/fixture/"
  local v
  for v in "$@"; do
    cp "$FIXTURES/$v"/* "$C/bin/fixture/"
  done
  printf '%s\n' "$SECRET" >"$C/pg_mon_password"
  printf '%s\n' "$SECRET-repl" >"$C/pg_repl_password"
  chmod 600 "$C/pg_mon_password" "$C/pg_repl_password"
  write_site vps
}

# run_raw <args...>: runs check.sh with the case stubs first on PATH; sets RC, OUT, ERR.
run_raw() {
  RC=0
  PATH="$C/bin:$SYS_PATH" bash "$CHECK" "$@" >"$C/out" 2>"$C/err" || RC=$?
  OUT="$(cat "$C/out")"
  ERR="$(cat "$C/err")"
}

# run_check [args...]: run_raw with this case's --site, --out and --fsync-dir.
run_check() {
  run_raw --site "$C/site.toml" --out "$C/gvps.json" --fsync-dir "$C/fsync" "$@"
}

# expect_pass <variant...>: a run on healthy + variants exits 0 with no FAIL line.
expect_pass() {
  new_case "$@"
  run_check
  if [[ $RC -ne 0 ]] || grep -q '^FAIL' <<<"$OUT"; then
    WHY="[$*] exited $RC, want 0 and no FAIL: $(grep '^FAIL' <<<"$OUT" | head -n 1)$(head -n 1 <<<"$ERR")"
    return 1
  fi
}

# expect_fail <regex> <variant...>: a run exits 1 and prints a FAIL line matching <regex>.
expect_fail() {
  local re=$1
  shift
  new_case "$@"
  run_check
  if [[ $RC -ne 1 ]] || ! grep -qE "^FAIL $re" <<<"$OUT"; then
    WHY="[$*] exited $RC, want 1 and a line 'FAIL $re'$(head -n 1 <<<"$ERR")"
    return 1
  fi
}

# AT-NFR-22-a: the committed deploy/site/vps/ files (Req 1-4).
t_nfr22() {
  local f out
  for f in site.toml postgresql.conf pg_hba.conf; do
    [[ -f $VPS/$f ]] || { WHY="deploy/site/vps/$f missing"; return 1; }
  done
  if ! out=$(python3 -I - "$ROOT" 2>&1 <<'PY'
import json, sys, tomllib
from pathlib import Path
import jsonschema
root = Path(sys.argv[1])
site = tomllib.loads((root / "deploy/site/vps/site.toml").read_text())
jsonschema.validate(site, json.loads((root / "contracts/schemas/site.schema.json").read_text()))
db = site["db"]
assert site["role"] == "standby", "role is not standby"
assert site["site"] == "vps", "site is not vps"
assert db["sync_mode"] == "vps", "sync_mode is not vps"
assert db["sync_standbys"] == ["vps"], "sync_standbys is not exactly [vps]"
assert db["url"].startswith("postgresql://toolaah_mon@"), "db.url is not the toolaah_mon primary URL"
for k in ("password_file", "mon_password_file"):
    assert db[k].startswith("/run/secrets/"), k + " is not a /run/secrets/ path"
assert site.get("tailnet", {}).get("host") == "vps", "tailnet.host is not vps"
PY
  ); then
    WHY="site.toml: $(tail -n 1 <<<"$out")"
    return 1
  fi
  if ! out=$(python3 -I -B "$ROOT/deploy/site/common/check_site.py" "$VPS/site.toml" 2>&1); then
    WHY="check_site.py: $out"
    return 1
  fi
  if out=$(grep -rnEi 'environment|env_file|^[[:space:]]*env[[:space:]]*=|image|@sha256' "$VPS"); then
    WHY="env key or image ref in deploy/site/vps/: $(head -n 1 <<<"$out")"
    return 1
  fi
  local conf="$VPS/postgresql.conf" re
  for re in '^shared_buffers *= *1GB' '^hot_standby *= *on' "^primary_slot_name *= *'slot_vps'" \
    "^primary_conninfo *= *'.*application_name=vps"; do
    grep -qE "$re" "$conf" || { WHY="postgresql.conf has no line matching $re"; return 1; }
  done
  if out=$(grep -nE 'synchronous_standby_names|password=' "$conf"); then
    WHY="postgresql.conf: $out"
    return 1
  fi
  local p
  for p in $(grep -E '^primary_conninfo' "$conf" | grep -oE '=/[^ '\'']*' | cut -c2-); do
    [[ $p == /run/secrets/* ]] || { WHY="primary_conninfo names a file outside /run/secrets/: $p"; return 1; }
  done
  local hba="$VPS/pg_hba.conf"
  if out=$(grep -nE '\btrust\b|0\.0\.0\.0/0' "$hba"); then
    WHY="pg_hba.conf: $out"
    return 1
  fi
  if out=$(grep -vE '^[[:space:]]*(#|$)' "$hba" | awk '$NF != "scram-sha-256" && !($NF == "peer" && $1 == "local" && $3 == "postgres")'); then
    [[ -z $out ]] || { WHY="pg_hba.conf line not scram-sha-256 (or local postgres peer): $out"; return 1; }
  fi
  if ! grep -qE '^local[[:space:]]' "$hba"; then
    WHY="pg_hba.conf has no local socket line"
    return 1
  fi
  if out=$(grep -vE '^[[:space:]]*(#|$)' "$hba" | awk '$1 != "local"'); then
    [[ -z $out ]] || { WHY="pg_hba.conf has a non-local line: $out"; return 1; }
  fi
}

# AT-NFR-8-a: primary-side replication checks (Req 9).
t_nfr8() {
  expect_pass || return 1
  local args
  args=$(cat "$C/bin/psql.args")
  local want
  for want in 'host=toolaah-pc' 'port=5432' 'dbname=toolaah' 'user=toolaah_mon' 'default_transaction_read_only=on'; do
    grep -qF -- "$want" <<<"$args" || { WHY="psql conninfo has no $want"; return 1; }
  done
  grep -qE '^PASS sync_state\[vps\]' <<<"$OUT" || { WHY="healthy run has no 'PASS sync_state[vps]'"; return 1; }
  expect_pass sync_quorum || return 1
  expect_pass idle_lag_inside || return 1
  expect_pass reply_age_inside || return 1
  expect_pass slot_lag_inside || return 1
  expect_fail 'sync_state\[vps\]' sync_async || return 1
  expect_fail 'sync_state\[vps\].*standby absent' standby_absent || return 1
  expect_fail 'idle_lag\[vps\]' idle_lag_over || return 1
  expect_fail 'reply_age\[vps\].*absent > 10 min' reply_age_over || return 1
  expect_fail 'slot_lag\[slot_vps\]' slot_lag_over || return 1
  expect_fail 'primary_version' version_15 || return 1
}

# AT-NFR-18-a: fsync, tailnet path, RTT and commit-wait thresholds (Req 10, 12).
t_nfr18() {
  expect_pass || return 1
  local n
  n=$(wc -l <"$C/bin/pg_test_fsync.args")
  [[ $n -ge 20 ]] || { WHY="pg_test_fsync ran $n times, want >= 20"; return 1; }
  grep -qF -- "-f $C/fsync/" "$C/bin/pg_test_fsync.args" || { WHY="pg_test_fsync test file is not in --fsync-dir"; return 1; }
  local ts
  ts=$(cat "$C/bin/tailscale.args")
  local want
  for want in 'ping' '-c 20' '--until-direct=false' 'toolaah-pc'; do
    grep -qF -- "$want" <<<"$ts" || { WHY="tailscale args '$ts' have no $want"; return 1; }
  done
  expect_fail 'fsync_p50.*cache is lying' fsync_p50_under || return 1
  expect_pass fsync_p50_inside || return 1
  expect_fail 'fsync_p99.*too slow' fsync_p99_over || return 1
  expect_pass fsync_p99_inside || return 1
  expect_fail 'tailnet_direct.*not direct' derp_pong || return 1
  expect_fail 'rtt_p99' rtt_p99_over || return 1
  expect_pass rtt_p99_inside || return 1
  new_case commit_wait_over
  run_check
  grep -qE '^FLAG commit_wait.*Lakshmana' <<<"$OUT" || { WHY="[commit_wait_over] no 'FLAG commit_wait ... Lakshmana' line"; return 1; }
  expect_pass commit_wait_inside || return 1
  if grep -q '^FLAG commit_wait' <<<"$OUT"; then
    WHY="[commit_wait_inside] commit-wait of exactly 50 ms was flagged"
    return 1
  fi
}

# vps_standby_linux_pg16_only_nested_virt__smoke: full run, gvps.json, Linux-only, exit 2,
# async and reserved modes (Req 5-8, 13-14).
t_smoke() {
  new_case
  RC=0
  (cd "$ROOT/ops/standby" && PATH="$C/bin:$SYS_PATH" bash check.sh --site "$C/site.toml" \
    --out "$C/gvps.json" --fsync-dir "$C/fsync") >"$C/out" 2>"$C/err" || RC=$?
  OUT="$(cat "$C/out")"
  [[ $RC -eq 0 ]] || { WHY="healthy run from ops/standby exited $RC: $(grep '^FAIL' "$C/out" | head -n 1)$(head -n 1 "$C/err")"; return 1; }
  grep -qE "^INFO .*$C/gvps.json" <<<"$OUT" || { WHY="healthy run did not print the gvps.json path"; return 1; }
  local bad
  bad=$(grep -vE '^(PASS|FAIL|FLAG|INFO) ' <<<"$OUT" || true)
  [[ -z $bad ]] || { WHY="output line without PASS/FAIL/FLAG/INFO: $(head -n 1 <<<"$bad")"; return 1; }
  local out
  if ! out=$(python3 -I - "$C/gvps.json" 2>&1 <<'PY'
import json, sys
g = json.load(open(sys.argv[1]))
want = ["generated_at", "hostname", "host_kind", "sync_mode", "peer", "rtt_ms", "direct", "fsync_ms",
        "commit_wait_ms", "disk_write_cache", "checks", "same_city", "under_load",
        "nested_virt_confirmed", "separate_host_approved_by_dipen", "disk_plp", "measured_pass",
        "gate_complete"]
missing = [k for k in want if k not in g]
assert not missing, "missing fields: %s" % missing
assert g["generated_at"].endswith("Z") and "T" in g["generated_at"], "generated_at not UTC ISO 8601"
assert g["host_kind"] in ("wsl2", "linux"), "host_kind"
assert g["sync_mode"] == "vps" and g["peer"] == "toolaah-pc", "sync_mode/peer"
for k in ("rtt_ms", "fsync_ms"):
    assert set(g[k]) == {"p50", "p99", "samples"}, k
assert g["rtt_ms"]["samples"] == 20 and g["rtt_ms"]["p99"] == 18, "rtt_ms"
assert g["fsync_ms"]["samples"] >= 20 and g["fsync_ms"]["p99"] == 2.5, "fsync_ms"
assert g["direct"] is True, "direct"
assert g["commit_wait_ms"] == 20.5, "commit_wait_ms"
assert all(set(c) == {"name", "result", "value"} for c in g["checks"]) and g["checks"], "checks"
att = ["same_city", "under_load", "nested_virt_confirmed", "separate_host_approved_by_dipen", "disk_plp"]
assert all(g[k] is None for k in att), "attestation not null"
assert g["measured_pass"] is True and g["gate_complete"] is False, "measured_pass/gate_complete"
print("gvps.json fields: %s; %s = null; measured_pass true; gate_complete false; %d checks"
      % (", ".join(want[:11]), "/".join(att), len(g["checks"])))
PY
  ); then
    WHY="gvps.json: $(tail -n 1 <<<"$out")"
    return 1
  fi
  DETAIL="($out)"

  new_case non_linux
  run_check
  if [[ $RC -eq 0 ]] || ! grep -q 'Linux PG16' <<<"$ERR" || ! grep -qi 'native Windows' <<<"$ERR"; then
    WHY="non-Linux uname: exit $RC, stderr '$ERR'"
    return 1
  fi

  new_case
  run_raw --site "$C/no-such-site.toml" --out "$C/gvps.json" --fsync-dir "$C/fsync"
  if [[ $RC -ne 2 ]] || ! grep -qE "^error: .*site file not found.*no-such-site.toml" <<<"$ERR"; then
    WHY="missing --site: exit $RC, stderr '$ERR'"
    return 1
  fi
  [[ $(wc -l <<<"$ERR") -eq 1 ]] || { WHY="missing --site: stderr is not one line"; return 1; }

  new_case
  run_check --bogus
  if [[ $RC -ne 2 ]] || ! grep -q '^error:' <<<"$ERR"; then
    WHY="bad argument: exit $RC, stderr '$ERR'"
    return 1
  fi

  new_case
  write_site async
  run_check
  if [[ $RC -ne 0 ]] || ! grep -qE '^INFO .*no standby required' <<<"$OUT"; then
    WHY="async: exit $RC, no 'INFO ... no standby required' line"
    return 1
  fi
  if grep -qE 'sync_state|idle_lag|reply_age|slot_lag' <<<"$OUT" || [[ -f $C/bin/psql.args ]]; then
    WHY="async: replication checks were not skipped"
    return 1
  fi

  new_case
  write_site any1
  run_check
  if [[ $RC -ne 1 ]] || ! grep -qE '^FAIL sync_mode.*reserved/unsupported' <<<"$OUT"; then
    WHY="any1: exit $RC, no 'FAIL sync_mode ... reserved/unsupported' line"
    return 1
  fi
  if ! out=$(python3 -I -c 'import json,sys; g=json.load(open(sys.argv[1])); assert g["measured_pass"] is False' "$C/gvps.json" 2>&1); then
    WHY="any1: gvps.json not written as valid JSON with measured_pass false: $(tail -n 1 <<<"$out")"
    return 1
  fi
}

# secret_never_printed: the mon password reaches psql only through a 0600 passfile that is
# removed on exit; it never appears in argv, stdout, stderr or gvps.json (Req 9).
t_secret() {
  new_case
  run_check
  [[ $RC -eq 0 ]] || { WHY="healthy run exited $RC"; return 1; }
  local f
  for f in out err gvps.json bin/psql.args bin/tailscale.args bin/pg_test_fsync.args; do
    if grep -qF "$SECRET" "$C/$f"; then
      WHY="fixture secret found in $f"
      return 1
    fi
  done
  [[ -f $C/bin/psql.passfile ]] || { WHY="psql was not given a passfile= in its conninfo"; return 1; }
  [[ $(cat "$C/bin/psql.passfile_mode") == 600 ]] || { WHY="passfile mode is $(cat "$C/bin/psql.passfile_mode"), want 600"; return 1; }
  local pf
  pf=$(cat "$C/bin/psql.passfile")
  [[ ! -e $pf ]] || { WHY="passfile $pf was not removed on exit"; return 1; }
}

run_case() {
  local name=$1 fn=$2
  WHY=""
  DETAIL=""
  # Runs in this shell so WHY/DETAIL are kept; each step checks its own result.
  if "$fn"; then
    echo "PASS $name${DETAIL:+ $DETAIL}"
  else
    echo "FAIL $name: ${WHY:-unexpected error}"
    FAILED=1
  fi
}

run_case AT-NFR-22-a t_nfr22
run_case AT-NFR-8-a t_nfr8
run_case AT-NFR-18-a t_nfr18
run_case vps_standby_linux_pg16_only_nested_virt__smoke t_smoke
run_case secret_never_printed t_secret

exit "$FAILED"
}
