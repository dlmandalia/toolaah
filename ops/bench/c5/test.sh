#!/usr/bin/env bash
# U3.15 tests for ops/bench/c5/run.sh, against fakes only (no providers, model,
# Tailscale, VPS, Postgres, Docker, Windows or power-pull).
# Usage: bash ops/bench/c5/test.sh
# Prints one PASS/FAIL line per case; exits non-zero if any case fails.
set -uo pipefail

here=$(cd "$(dirname "$0")" && pwd)
script="$here/run.sh"
fixtures="$here/fixtures"
validator="$here/validate_summary.py"
evidence="$here/../../../evidence/g7-c5/summary.json"
# The fakes write small files hundreds of times per case: keep them on tmpfs
# when there is one, so disk writeback on a busy host cannot stall the run.
work=$(mktemp -d -p /dev/shm 2>/dev/null || mktemp -d)
export TMPDIR=$work
trap 'rm -rf "$work"' EXIT

failed=0
errs=()

# setup <scenario lines...>: fresh case dir $C with fakes and a bench.conf.
setup() {
  C=$(mktemp -d "$work/case.XXXXXX")
  mkdir -p "$C/bin" "$C/out"
  cp "$here/fakes/"* "$C/bin/"
  chmod +x "$C/bin/"*
  : >"$C/calls.log"
  printf '%s\n' "$@" >"$C/scenario"
  sed -e "s|@BIN@|$C/bin|g" -e "s|@FIX@|$fixtures|g" "$fixtures/bench.conf.in" >"$C/bench.conf"
  CONF="$C/bench.conf"
  OUT="$C/out"
  STATE="$OUT/fsync"
}

# conf_set <key> <value>: replace or add a key in $CONF.
conf_set() {
  sed -i "/^$1=/d" "$CONF"
  printf '%s=%s\n' "$1" "$2" >>"$CONF"
}
conf_del() { sed -i "/^$1=/d" "$CONF"; }

# run_bench <args...>: run.sh with $CONF and $OUT, fakes first on PATH, no
# WSL_DISTRO_NAME (proc_version_file decides WSL); sets rc; log in $C/log,
# stderr in $C/err.
run_bench() {
  env -u TOOLAAH_C5_CONF -u WSL_DISTRO_NAME PATH="$C/bin:$PATH" \
    bash "$script" --config "$CONF" --out "$OUT" "$@" >"$C/log" 2>"$C/err"
  rc=$?
}

# arm_and_pull: fsync-arm in the background; once the prompt is shown and 3
# ids are acked, stop it with TERM (the "power-pull"). Sets rc of the arm.
arm_and_pull() {
  env -u TOOLAAH_C5_CONF -u WSL_DISTRO_NAME PATH="$C/bin:$PATH" \
    bash "$script" --config "$CONF" --out "$OUT" fsync-arm >"$C/arm.log" 2>"$C/err" &
  local pid=$! i acked
  for i in $(seq 200); do
    acked=$(cat "$STATE"/round-*.acked 2>/dev/null | wc -l)
    grep -q 'PULL THE POWER NOW' "$C/arm.log" && ((acked >= 3)) && break
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.05
  done
  kill -TERM "$pid" 2>/dev/null
  wait "$pid"
  rc=$?
  sleep 0.2
}

check() {
  # check <description> <command...>: record a failure if the command fails.
  local d=$1
  shift
  "$@" || errs+=("$d")
}

# js <python expression>: evaluate against $OUT/summary.json; d is the
# summary, n is d["numbers"].
js() {
  python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
n = d["numbers"]
sys.exit(0 if eval(sys.argv[2]) else 1)' "$OUT/summary.json" "$1" 2>/dev/null
}
# jl <python expression>: evaluate against the rounds.jsonl lines (r, a list).
jl() {
  python3 -I -c '
import json, sys
r = [json.loads(l) for l in open(sys.argv[1]) if l.strip()]
sys.exit(0 if eval(sys.argv[2]) else 1)' "$STATE/rounds.jsonl" "$1" 2>/dev/null
}
has_log() { grep -qE -- "$1" "$C/log"; }
lacks_log() { ! grep -qE -- "$1" "$C/log"; }
calls() { grep -cE -- "$1" "$C/calls.log" || true; }
calls_is() { [[ $(calls "$1") == "$2" ]]; }
rc_is() { [[ $rc == "$1" ]]; }
has_summary() { [[ -f $OUT/summary.json ]]; }
no_summary() { [[ ! -e $OUT/summary.json ]]; }
valid() { python3 -I "$validator" "$1" >/dev/null 2>&1; }
invalid() { ! valid "$1"; }
# The power words are split so the AC-9 grep over ops/bench/c5/*.sh stays empty.
POWER_RE='shut''down|power''off|re''boot|ha''lt'
no_power_calls() { ! grep -qE "$POWER_RE" "$C/calls.log"; }

# rounds <k> [missing of the last round]: write k verified rounds to rounds.jsonl.
rounds() {
  mkdir -p "$STATE"
  python3 -I -c '
import json, sys
k, miss = int(sys.argv[2]), int(sys.argv[3])
with open(sys.argv[1], "w") as f:
    for i in range(1, k + 1):
        m = miss if i == k else 0
        f.write(json.dumps({"round": i, "acked": 50, "missing": m, "torn_tail": 0,
                            "verified_at": "2026-12-11T00:00:00Z", "source": "fakes"}) + "\n")' \
    "$STATE/rounds.jsonl" "$1" "${2:-0}"
}

finish() {
  # finish <case name>
  if ((${#errs[@]} == 0)); then
    echo "PASS $1"
  else
    echo "FAIL $1"
    printf '  - %s\n' "${errs[@]}"
    if [[ -n ${C:-} && -s $C/err ]]; then sed 's/^/  stderr: /' "$C/err" | head -n 5; fi
    failed=1
  fi
  errs=()
}

t_nfr_1() {
  # H-CLI pass: n = 100 per provider, one-step chain, fresh claim keys.
  setup
  conf_set cli_n 100
  run_bench --hook cli --allow-paid
  check "cli 100: exit 0 (got $rc)" rc_is 0
  check "cli 100: PASS" js 'n["cli"]["result"] == "PASS"'
  check "cli 100: line H-CLI PASS" has_log '^H-CLI PASS'
  check "cli 100: both default providers" js 'sorted(n["cli"]["providers"]) == ["claude:haiku", "openai:gpt-6-luna"]'
  check "cli 100: n = 100 each" js 'all(p["n"] == 100 and p["ok"] == 100 for p in n["cli"]["providers"].values())'
  check "cli 100: p50/p95 = 800 ms" js 'all(p["p50_ms"] == 800 and p["p95_ms"] == 800 for p in n["cli"]["providers"].values())'
  check "cli 100: outcomes counted" js 'n["cli"]["providers"]["claude:haiku"]["outcomes"] == {"ok": 100}'
  check "cli 100: 200 calls to /extract" calls_is '^curl .*-X POST .*http://fake.invalid:8090/v1/extract$' 200
  check "cli 100: 200 unique claim keys" test "$(grep '^curl body ' "$C/calls.log" | grep -oE '"claim_key": *"[^"]*"' | sort -u | wc -l)" -eq 200
  check "cli 100: one-step chain, cap_ms null" test "$(grep -cE '"chain": *\[\{"provider": *"[^"]*", *"cap_ms": *null\}\]' "$C/calls.log")" -eq 200
  check "cli 100: source fakes" js 'n["cli"]["source"] == "fakes"'

  # H-CLI fail: n = 99.
  setup
  conf_set cli_n 99
  run_bench --hook cli --allow-paid
  check "cli 99: FAIL" js 'n["cli"]["result"] == "FAIL"'
  check "cli 99: reason names a provider" js '"openai:gpt-6-luna" in n["cli"]["reason"]'
  check "cli 99: n = 99" js 'n["cli"]["providers"]["openai:gpt-6-luna"]["n"] == 99'
  check "cli 99: line H-CLI FAIL" has_log '^H-CLI FAIL'

  # H-CLI fail: adapter unreachable.
  setup adapter=down
  run_bench --hook cli --allow-paid
  check "unreachable: FAIL" js 'n["cli"]["result"] == "FAIL"'
  check "unreachable: reason says unreachable" js '"unreachable" in n["cli"]["reason"]'

  # H-CLI without --allow-paid: NOT-RUN, no adapter call.
  setup
  run_bench --hook cli
  check "no --allow-paid: exit 0 (got $rc)" rc_is 0
  check "no --allow-paid: NOT-RUN" js 'n["cli"]["result"] == "NOT-RUN"'
  check "no --allow-paid: reason" js 'n["cli"]["reason"] == "paid provider calls not enabled (--allow-paid)"'
  check "no --allow-paid: line" has_log '^H-CLI NOT-RUN paid provider calls not enabled \(--allow-paid\)$'
  check "no --allow-paid: no /extract call" calls_is '/extract' 0

  # H-QWEN pass: p95 9 s, config checks hold.
  setup qwen_s=9
  run_bench --hook qwen
  check "qwen 9 s: PASS" js 'n["qwen"]["result"] == "PASS"'
  check "qwen 9 s: n = 100" js 'n["qwen"]["n"] == 100'
  check "qwen 9 s: p95 = 9" js 'n["qwen"]["p95_s"] == 9'
  check "qwen 9 s: checks true" js 'n["qwen"]["threads_ok"] and n["qwen"]["mlock_ok"] and n["qwen"]["warmup_ok"]'
  check "qwen 9 s: threads 6 of 8 cores" js 'n["qwen"]["threads"] == 6 and n["qwen"]["physical_cores"] == 8'
  check "qwen 9 s: no fallback" js 'n["qwen"]["fallback"] is None'
  check "qwen 9 s: 100 completions" calls_is '^curl .*http://fake.invalid:18091/completion$' 100
  check "qwen 9 s: docker inspect read" calls_is '^docker inspect toolaah-qwen' 1

  # H-QWEN fail: p95 11 s names the fallback.
  setup qwen_s=11
  run_bench --hook qwen
  check "qwen 11 s: FAIL" js 'n["qwen"]["result"] == "FAIL"'
  check "qwen 11 s: fallback in numbers" js 'n["qwen"]["fallback"] == "GPU (>= 8 GB VRAM) or Qwen 1.7B for wa_intent (Dipen decides)"'
  check "qwen 11 s: fallback in log" has_log 'GPU \(>= 8 GB VRAM\) or Qwen 1\.7B for wa_intent \(Dipen decides\)'

  # H-QWEN fail: wrong --threads, missing --mlock, --no-warmup.
  setup qwen_s=1 qwen_threads=8
  run_bench --hook qwen
  check "threads 8: FAIL" js 'n["qwen"]["result"] == "FAIL" and n["qwen"]["threads_ok"] is False'
  check "threads 8: reason" js '"--threads" in n["qwen"]["reason"]'
  setup qwen_s=1 qwen_mlock=no
  run_bench --hook qwen
  check "no mlock: FAIL" js 'n["qwen"]["result"] == "FAIL" and n["qwen"]["mlock_ok"] is False'
  check "no mlock: reason" js '"--mlock" in n["qwen"]["reason"]'
  setup qwen_s=1 qwen_warmup=no
  run_bench --hook qwen
  check "no warmup: FAIL" js 'n["qwen"]["result"] == "FAIL" and n["qwen"]["warmup_ok"] is False'

  # physical_cores unset: detected from lscpu.
  setup qwen_s=1 cores_per_socket=8
  conf_del physical_cores
  run_bench --hook qwen
  check "lscpu: cores detected" js 'n["qwen"]["physical_cores"] == 8 and n["qwen"]["threads_ok"] is True'
  check "lscpu: called" calls_is '^lscpu' 1

  # Qwen off for go-live (ADR-025): no qwen_url, NOT-RUN with a reason, no dial.
  setup
  conf_del qwen_url
  run_bench --hook qwen
  check "qwen off: NOT-RUN" js 'n["qwen"]["result"] == "NOT-RUN" and n["qwen"]["reason"] == "missing config: qwen_url"'
  check "qwen off: line" has_log '^H-QWEN NOT-RUN missing config: qwen_url$'
  check "qwen off: no completion call" calls_is '/completion' 0
  check "qwen off: no 18091 dial" calls_is '18091' 0
  finish AT-NFR-1-a
}

t_nfr_22() {
  local h='n["ts"]["hosts"]'
  # H-TS pass on both hosts: Linux run, then a WSL (Windows host) run.
  setup
  conf_set proc_version_file "$fixtures/proc-version-linux"
  run_bench --hook ts
  check "linux: exit 0 (got $rc)" rc_is 0
  check "linux: host PASS" js "$h['linux']['result'] == 'PASS'"
  check "linux: windows not run, ts NOT-RUN" js "$h['windows']['result'] == 'NOT-RUN' and n['ts']['result'] == 'NOT-RUN'"
  check "linux: both phases" js "sorted($h['linux']['phases']) == ['load', 'upload']"
  check "linux: both peers" js "sorted($h['linux']['phases']['load']['peers']) == ['vps', 'wa-vm']"
  check "linux: rtt p99 10" js "$h['linux']['phases']['upload']['peers']['vps']['p99_ms'] == 10"
  check "linux: n 20, indicative" js "all(p['n'] == 20 and p['indicative'] is True for ph in $h['linux']['phases'].values() for p in ph['peers'].values())"
  check "linux: udp true" js "$h['linux']['phases']['load']['udp'] is True"
  check "linux: wal fsync p99 2" js "$h['linux']['phases']['load']['wal_fsync']['p99_ms'] == 2 and $h['linux']['phases']['load']['wal_fsync']['n'] >= 2"
  check "linux: ping per peer per phase" calls_is '^tailscale ping --until-direct=false --c 20 vps$' 2
  check "linux: load started and stopped" test "$(calls '^load --rate 20$')" -eq 1 -a "$(calls '^load stopped$')" -eq 1
  check "linux: upload started and stopped" test "$(calls '^upload --mb 10$')" -eq 1 -a "$(calls '^upload stopped$')" -eq 1
  check "linux: replication read-only select" test "$(calls '^psql .*select .*pg_stat_replication')" -ge 2
  conf_set proc_version_file "$fixtures/proc-version-wsl"
  run_bench --hook ts
  check "windows: host PASS, linux kept" js "$h['windows']['result'] == 'PASS' and $h['linux']['result'] == 'PASS'"
  check "windows: ts PASS" js 'n["ts"]["result"] == "PASS"'
  check "windows: line H-TS PASS" has_log '^H-TS PASS'

  # Fail: a DERP pong.
  setup 'ts_derp=DERP(fra)'
  run_bench --hook ts
  check "derp: FAIL" js "$h['windows']['result'] == 'FAIL' and n['ts']['result'] == 'FAIL'"
  check "derp: ALERT line" has_log '^ALERT DERP: vps via DERP\(fra\)$'
  check "derp: relay recorded" js "$h['windows']['phases']['load']['peers']['vps']['derp'] == ['DERP(fra)']"

  # Fail: RTT p99 45 ms; WAL fsync p99 12 ms.
  setup ts_rtt=45
  run_bench --hook ts
  check "rtt 45: FAIL" js "$h['windows']['result'] == 'FAIL'"
  check "rtt 45: reason" js "'RTT p99' in $h['windows']['reason']"
  setup wal_ms=12
  run_bench --hook ts
  check "wal 12: FAIL" js "$h['windows']['result'] == 'FAIL'"
  check "wal 12: p99 12" js "$h['windows']['phases']['load']['wal_fsync']['p99_ms'] == 12"
  check "wal 12: reason" js "'WAL fsync p99' in $h['windows']['reason']"

  # Fail: UDP false; direct pongs off port 41641.
  setup ts_udp=false
  run_bench --hook ts
  check "udp false: FAIL" js "$h['windows']['result'] == 'FAIL' and 'UDP 41641 not open' in $h['windows']['reason']"
  setup ts_port=3478
  run_bench --hook ts
  check "port 3478: FAIL" js "$h['windows']['result'] == 'FAIL' and 'UDP 41641 not open' in $h['windows']['reason']"

  # Fail: no standby row.
  setup wal_ms=missing
  run_bench --hook ts
  check "no standby row: FAIL" js "$h['windows']['result'] == 'FAIL' and $h['windows']['phases']['load']['wal_fsync']['standby_row'] is False"

  # n = 1,000 is not indicative.
  setup
  conf_set ts_ping_n 1000
  run_bench --hook ts
  check "n 1000: not indicative" js "$h['windows']['phases']['load']['peers']['vps']['n'] == 1000 and $h['windows']['phases']['load']['peers']['vps']['indicative'] is False"

  # No load command: NOT-RUN.
  setup
  conf_del ts_load_cmd
  run_bench --hook ts
  check "no load cmd: NOT-RUN" js "$h['windows']['result'] == 'NOT-RUN' and $h['windows']['reason'] == 'load/upload command not configured'"
  check "no load cmd: no ping" calls_is '^tailscale' 0

  # H-WSL.
  setup
  run_bench --hook wsl
  check "24GB sleep 0: PASS" js 'n["wsl"]["result"] == "PASS" and n["wsl"]["memory_gb"] == 24 and n["wsl"]["sleep_ok"] is True'
  check "24GB: powercfg query" calls_is '^powercfg /query SCHEME_CURRENT SUB_SLEEP STANDBYIDLE$' 1
  check "24GB: line" has_log '^H-WSL PASS'
  setup
  conf_set wslconfig_path "$fixtures/wslconfig-16gb"
  run_bench --hook wsl
  check "16GB: FAIL" js 'n["wsl"]["result"] == "FAIL" and n["wsl"]["memory_ok"] is False and n["wsl"]["memory_gb"] == 16'
  setup
  printf '[wsl2]\r\nmemory=24576MB\r\n' >"$C/wslconfig"
  conf_set wslconfig_path "$C/wslconfig"
  run_bench --hook wsl
  check "24576MB CRLF: PASS" js 'n["wsl"]["result"] == "PASS" and n["wsl"]["memory_gb"] == 24'
  setup
  printf '[experimental]\nmemory=64GB\n' >"$C/wslconfig"
  conf_set wslconfig_path "$C/wslconfig"
  run_bench --hook wsl
  check "no [wsl2] memory: FAIL" js 'n["wsl"]["result"] == "FAIL" and n["wsl"]["memory_gb"] is None'
  setup sleep_ac=0x00000384
  run_bench --hook wsl
  check "sleep 900 s: FAIL" js 'n["wsl"]["result"] == "FAIL" and n["wsl"]["sleep_ok"] is False and "sleep not off" in n["wsl"]["reason"]'
  setup
  conf_set proc_version_file "$fixtures/proc-version-linux"
  run_bench --hook wsl
  check "no WSL: NOT-RUN" js 'n["wsl"]["result"] == "NOT-RUN" and n["wsl"]["reason"] == "not a WSL host"'
  check "no WSL: no powercfg" calls_is '^powercfg' 0
  finish AT-NFR-22-a
}

t_nfr_8() {
  # Arm, pull, verify: every acked id is in the DB.
  setup
  arm_and_pull
  check "arm: prompt" grep -qF '>>> H-FSYNC round 1: PULL THE POWER NOW (workload running). After restart run: bash ops/bench/c5/run.sh fsync-verify' "$C/arm.log"
  check "arm: settings recorded" grep -qE 'fsync on.*full_page_writes on' "$C/arm.log"
  check "arm: armed marker" test -f "$STATE/round-1.armed"
  check "arm: table created once" calls_is 'create table if not exists c5_fsync_ack' 1
  check "arm: inserts" test "$(calls 'insert into c5_fsync_ack')" -ge 3
  run_bench fsync-verify
  check "verify: exit 0 (got $rc)" rc_is 0
  check "verify: one round, missing 0" jl 'len(r) == 1 and r[0]["round"] == 1 and r[0]["missing"] == 0 and r[0]["acked"] >= 3 and r[0]["torn_tail"] == 0'
  check "verify: fields" jl 'set(r[0]) >= {"round", "acked", "missing", "torn_tail", "verified_at"}'
  check "verify: marker removed" test ! -e "$STATE/round-1.armed"
  run_bench fsync-verify
  check "verify twice: refused (rc $rc)" test "$rc" -ne 0
  check "verify twice: still one round" jl 'len(r) == 1'
  run_bench --hook fsync
  check "1 round: NOT-RUN 1/10" js 'n["fsync"]["result"] == "NOT-RUN" and n["fsync"]["reason"] == "power-pull rounds 1/10"'
  check "1 round: numbers" js 'n["fsync"]["rounds"] == 1 and n["fsync"]["missing_total"] == 0 and n["fsync"]["acked_total"] >= 3'
  check "no power calls" no_power_calls

  # One acked id missing from the DB: FAIL.
  setup
  arm_and_pull
  local victim
  victim=$(head -n 1 "$STATE/round-1.acked")
  sed -i "/^$victim /d" "$C/state/db"
  run_bench fsync-verify
  check "missing id: missing 1" jl 'r[0]["missing"] == 1'
  run_bench --hook fsync
  check "missing id: FAIL" js 'n["fsync"]["result"] == "FAIL" and n["fsync"]["missing_total"] == 1'
  check "missing id: line" has_log '^H-FSYNC FAIL'

  # Torn last line: ignored and counted.
  setup
  arm_and_pull
  printf '99' >>"$STATE/round-1.acked"
  run_bench fsync-verify
  check "torn tail: counted, not missing" jl 'r[0]["torn_tail"] == 1 and r[0]["missing"] == 0'

  # Round counting: 9 clean rounds, then 10.
  setup
  rounds 9
  run_bench --hook fsync
  check "9 rounds: NOT-RUN 9/10" js 'n["fsync"]["result"] == "NOT-RUN" and n["fsync"]["reason"] == "power-pull rounds 9/10"'
  rounds 10
  run_bench --hook fsync
  check "10 rounds: PASS" js 'n["fsync"]["result"] == "PASS" and n["fsync"]["rounds"] == 10'
  rounds 10 2
  run_bench --hook fsync
  check "10 rounds, last missing 2: FAIL" js 'n["fsync"]["result"] == "FAIL" and n["fsync"]["missing_total"] == 2'
  rounds 10
  arm_and_pull
  check "after 10 rounds: next round is 11" test -f "$STATE/round-11.armed"

  # Verify with nothing armed: refused.
  setup
  run_bench fsync-verify
  check "nothing armed: refused (rc $rc)" test "$rc" -ne 0
  check "nothing armed: reason" grep -q 'no round armed' "$C/err"
  check "nothing armed: no rounds.jsonl" test ! -e "$STATE/rounds.jsonl"

  # A second arm while a round is armed: refused.
  setup
  arm_and_pull
  run_bench fsync-arm
  check "armed twice: refused (rc $rc)" test "$rc" -ne 0
  check "armed twice: no round 2" test ! -e "$STATE/round-2.armed"

  # fsync=off: refuses to arm.
  setup pg_fsync=off
  run_bench fsync-arm
  check "fsync off: refused (rc $rc)" test "$rc" -ne 0
  check "fsync off: reason" grep -q 'H-FSYNC FAIL fsync is off' "$C/log"
  check "fsync off: no insert" calls_is 'insert into' 0
  check "fsync off: not armed" test -z "$(ls "$STATE"/*.armed 2>/dev/null)"

  # fsync_rounds_min below 10: refused.
  setup
  conf_set fsync_rounds_min 9
  run_bench --hook fsync
  check "rounds_min 9: exit 2 (got $rc)" rc_is 2
  check "no power calls (all cases)" no_power_calls
  finish AT-NFR-8-a
}

t_noconfig() {
  setup
  mkdir -p "$C/copy/ops/bench/c5"
  cp "$here/"*.sh "$here/"*.py "$C/copy/ops/bench/c5/" 2>/dev/null
  env -u TOOLAAH_C5_CONF bash "$C/copy/ops/bench/c5/run.sh" --out "$OUT" >"$C/log" 2>"$C/err"
  rc=$?
  check "default: exit 2 (got $rc)" rc_is 2
  check "default: one-line reason on stderr" test "$(wc -l <"$C/err")" -eq 1
  check "default: no summary.json" no_summary

  TOOLAAH_C5_CONF="$C/missing.conf" bash "$script" --out "$OUT" >"$C/log" 2>"$C/err"
  rc=$?
  check "TOOLAAH_C5_CONF missing file: exit 2 (got $rc)" rc_is 2
  check "TOOLAAH_C5_CONF missing file: no summary.json" no_summary

  TOOLAAH_C5_CONF="$CONF" PATH="$C/bin:$PATH" bash "$script" --out "$OUT" --hook wsl >"$C/log" 2>"$C/err"
  rc=$?
  check "TOOLAAH_C5_CONF set: summary.json written" has_summary

  setup
  echo 'bogus_key=1' >>"$CONF"
  run_bench
  check "unknown key: exit 2 (got $rc)" rc_is 2
  check "unknown key: no summary.json" no_summary
  setup
  run_bench --hook nope
  check "unknown hook: exit 2 (got $rc)" rc_is 2
  check "unknown hook: no summary.json" no_summary
  finish U3_15_no_config_exit_2
}

t_select() {
  setup qwen_s=1
  run_bench --hook wsl
  check "wsl only: others not selected" js 'all(n[h]["result"] == "NOT-RUN" and n[h]["reason"] == "not selected" for h in ("cli", "qwen", "ts", "fsync"))'
  check "wsl only: one line per hook" test "$(grep -cE '^H-(CLI|QWEN|TS|FSYNC|WSL) ' "$C/log")" -eq 5
  run_bench --hook qwen
  check "qwen then: wsl kept" js 'n["wsl"]["result"] == "PASS" and n["qwen"]["result"] == "PASS"'
  conf_set wslconfig_path "$fixtures/wslconfig-16gb"
  run_bench --hook cli
  check "cli then: wsl and qwen kept" js 'n["wsl"]["result"] == "PASS" and n["qwen"]["result"] == "PASS"'
  check "cli then: no wsl re-run" calls_is '^powercfg' 1
  finish U3_15_hook_select_keeps_last
}

t_summary() {
  setup qwen_s=1
  conf_set cli_n 100
  run_bench --allow-paid
  check "fakes run: exit 0 (got $rc)" rc_is 0
  check "fakes run: summary valid" valid "$OUT/summary.json"
  check "fakes run: unit U3.15" js 'd["unit"] == "U3.15"'
  check "fakes run: five hooks" js 'sorted(n) == ["cli", "fsync", "qwen", "ts", "wsl"]'
  check "fakes run: two image digests" js 'len(d["image_digests"]) == 2'
  check "fakes run: defects list" js 'd["defects"] == []'
  check "fakes run: pass false" js 'd["pass"] is False'
  check "fakes run: one line per hook" test "$(grep -cE '^H-(CLI|QWEN|TS|FSYNC|WSL) (PASS|FAIL|NOT-RUN)' "$C/log")" -eq 5
  check "committed evidence/g7-c5/summary.json valid" valid "$evidence"

  local bad="$C/bad.json" good="$C/good.json" k
  # edit <python statements on d>: write $OUT/summary.json changed to $bad.
  edit() {
    python3 -I -c '
import json, sys
d = json.load(open(sys.argv[1]))
n = d["numbers"]
exec(sys.argv[3])
json.dump(d, open(sys.argv[2], "w"))' "$OUT/summary.json" "$bad" "$1" 2>/dev/null
  }
  for k in unit commit image_digests pass numbers defects; do
    edit "del d['$k']"
    check "missing $k rejected" invalid "$bad"
  done
  for k in cli qwen ts fsync wsl; do
    edit "del n['$k']"
    check "missing hook $k rejected" invalid "$bad"
    edit "del n['$k']['source']"
    check "missing $k.source rejected" invalid "$bad"
    edit "del n['$k']['result']"
    check "missing $k.result rejected" invalid "$bad"
  done
  edit "del n['ts']['hosts']['linux']"
  check "missing ts host rejected" invalid "$bad"
  edit "del n['qwen']['p95_s']"
  check "missing qwen.p95_s rejected" invalid "$bad"
  edit "n['fsync']['rounds'] = '3'"
  check "string rounds rejected" invalid "$bad"
  edit "d['commit'] = 'abc'"
  check "short commit rejected" invalid "$bad"
  edit "d['pass'] = True"
  check "fakes with pass true rejected" invalid "$bad"

  # All live: PASS everywhere may be pass true; any NOT-RUN may not.
  local live="
for b in [n[h] for h in n] + list(n['ts']['hosts'].values()):
    b['source'] = 'live'; b['result'] = 'PASS'
d['pass'] = True"
  edit "$live"
  cp "$bad" "$good"
  check "live all PASS with pass true accepted" valid "$good"
  edit "$live
n['fsync']['result'] = 'NOT-RUN'"
  check "live NOT-RUN with pass true rejected" invalid "$bad"
  edit "$live
n['wsl']['source'] = 'fakes'"
  check "one fakes hook with pass true rejected" invalid "$bad"
  edit "$live
n['qwen']['result'] = 'FAIL'"
  check "FAIL without defect with pass true rejected" invalid "$bad"
  edit "$live
n['qwen']['result'] = 'FAIL'; n['qwen']['defect'] = 'D-571'; d['defects'] = ['D-571']"
  check "FAIL with an open defect, pass true accepted" valid "$bad"

  # The runner links a FAIL to an open defects/D-57x.md that names the hook.
  setup
  mkdir -p "$C/copy/ops/bench/c5" "$C/copy/defects"
  cp "$here/"*.sh "$here/"*.py "$C/copy/ops/bench/c5/"
  printf 'id: D-570\nfound_by: U3.15\nsymptom: H-WSL memory below 20 GB\nstatus: open\n' >"$C/copy/defects/D-570.md"
  printf 'id: D-571\nfound_by: U3.15\nsymptom: H-WSL sleep\nstatus: wontfix (Lakshmana)\n' >"$C/copy/defects/D-571.md"
  conf_set wslconfig_path "$fixtures/wslconfig-16gb"
  env -u TOOLAAH_C5_CONF -u WSL_DISTRO_NAME PATH="$C/bin:$PATH" \
    bash "$C/copy/ops/bench/c5/run.sh" --config "$CONF" --out "$OUT" --hook wsl >"$C/log" 2>"$C/err"
  check "defect: wsl FAIL linked to D-570" js 'n["wsl"]["result"] == "FAIL" and n["wsl"]["defect"] == "D-570"'
  check "defect: defects lists open ids only" js 'd["defects"] == ["D-570"]'
  check "defect: still pass false (fakes, NOT-RUN)" js 'd["pass"] is False'
  finish U3_15_evidence_summary_json_complete
}

t_help() {
  local out k keys
  out=$(bash "$script" --help 2>&1)
  rc=$?
  check "--help exit 0 (got $rc)" rc_is 0
  for k in fsync-arm fsync-verify --allow-paid --hook --config --out; do
    check "--help lists $k" grep -qF -- "$k" <<<"$out"
  done
  keys=$(grep -oE '^#? ?[a-z_]+=' "$here/bench.conf.example" 2>/dev/null | tr -d '# =' | sort -u)
  check "bench.conf.example has keys" test -n "$keys"
  for k in $keys; do
    check "--help lists $k" grep -qE "^  $k " <<<"$out"
    check "README lists $k" grep -qF "\`$k\`" "$here/README.md"
  done
  finish U3_15_help_lists_every_key
}

t_safety() {
  check "no power-cut, restart or settings write in *.sh" \
    bash -c "! grep -nE '$POWER_RE|power''cfg[^ ]* +/(change|set)|ALTER ''SYSTEM|>> *.*\\.wsl''config' '$here/'*.sh"
  check "run.sh has no eval/source" \
    bash -c "! grep -nE '(^|[;&|(]|then|do|else)[[:space:]]*(eval|source|\\.)[[:space:]]' '$script'"
  check "run.sh has no bash -c" bash -c "! grep -n 'bash -c' '$script'"
  check "only DDL is the bench table" \
    bash -c "! grep -iE '(create|drop|alter|truncate) +(table|index|database|schema|system|role|or)' '$script' | grep -viqE 'create table if not exists c5_fsync_ack'"
  setup qwen_s=1
  local marker="$C/pwned"
  conf_set adapter_url "\$(touch $marker)"
  conf_set ts_load_cmd "$C/bin/load; touch $marker"
  run_bench --allow-paid
  check "config values are never run through a shell" test ! -e "$marker"
  check "writes only summary.json in --out" test "$(ls -A "$OUT")" = summary.json
  finish U3_15_bench_is_read_only
}

if [[ ! -f $script ]]; then
  echo "missing $script"
fi
t_nfr_1
t_nfr_22
t_nfr_8
t_noconfig
t_select
t_summary
t_help
t_safety
exit "$failed"
