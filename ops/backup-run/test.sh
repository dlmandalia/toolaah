#!/usr/bin/env bash
# Tests for ops/backup-run/run.sh (U2.24). Every case uses stub pgbackrest,
# psql, pg_isready and sleep from test/stubs, fixture config and dummy secrets
# from test/fixtures, and temp dirs only: no VPS, no B2, no Postgres.
# Usage: bash ops/backup-run/test.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
RUN=$HERE/run.sh
ROOT=$(mktemp -d)
trap 'rm -rf -- "$ROOT"' EXIT
FAILS=0
SECRET_NAMES=(b2_key_id b2_key pgbackrest_cipher_pass)
SECRETS=()
for n in "${SECRET_NAMES[@]}"; do
  IFS= read -r v < "$HERE/test/fixtures/dummy-secrets/$n"
  SECRETS+=("$v")
done
SETTINGS=(backup-standby=y archive-async=y repo1-type=s3 repo1-cipher-type=aes-256-cbc)
STANDBY='host=standby.test port=5432 dbname=postgres user=mon'
PRIMARY='host=primary.test port=5432 dbname=postgres user=postgres'

# Fresh case: stubs on a temp PATH dir, fixture copies, empty stub state.
setup() {
  T=$(mktemp -d "$ROOT/t.XXXXXX")
  mkdir -p "$T/bin" "$T/state"
  cp "$HERE"/test/stubs/* "$T/bin/"
  chmod 755 "$T/bin/"*
  cp -r "$HERE/test/fixtures/config" "$T/config"
  cp -r "$HERE/test/fixtures/dummy-secrets" "$T/secrets"
  CONF=$T/config SEC=$T/secrets EV=$T/evidence STATE=$T/state
  : > "$STATE/calls.log"
}

# Run run.sh with the case's dirs plus extra args; sets RC, OUT and ERR.
run() {
  OUT=$T/out ERR=$T/err
  set +e
  STUB_STATE=$STATE PATH="$T/bin:$PATH" bash "$RUN" --config-dir "$CONF" \
    --secrets-dir "$SEC" --evidence-dir "$EV" --standby "$STANDBY" \
    --primary "$PRIMARY" "$@" > "$OUT" 2> "$ERR"
  RC=$?
  set -e
}

fail() { echo "  $*" >&2; exit 1; }

# Steps seen by the stubs, in order: check full incr mark info.
seq_seen() {
  local line out=()
  while IFS= read -r line; do
    case $line in
      'pgbackrest '*' check') out+=(check) ;;
      'pgbackrest '*' backup --type=full') out+=(full) ;;
      'pgbackrest '*' backup --type=incr') out+=(incr) ;;
      'pgbackrest '*' info') out+=(info) ;;
      'psql '*pg_create_restore_point*) out+=(mark) ;;
    esac
  done < "$STATE/calls.log"
  echo "${out[*]}"
}

no_pgbackrest() { ! grep -q '^pgbackrest ' "$STATE/calls.log"; }

# The --config-include-path dir of the first pgbackrest call.
include_dir() { grep -m1 -oE -- '--config-include-path=[^ ]+' "$STATE/calls.log" | cut -d= -f2-; }

no_secret_in() {
  local s
  for s in "${SECRETS[@]}"; do
    if grep -rqF -- "$s" "$@"; then fail "secret value found in $*"; fi
  done
}

# Launch run.sh in its own process group, wait for the check call to hang,
# signal the group and check the temp config dir is gone.
killed_run_cleans() {
  local sig=$1 pid inc i
  setup
  touch "$STATE/hang_check"
  set -m
  STUB_STATE=$STATE PATH="$T/bin:$PATH" bash "$RUN" --config-dir "$CONF" \
    --secrets-dir "$SEC" --evidence-dir "$EV" --standby "$STANDBY" \
    --primary "$PRIMARY" > "$T/out" 2> "$T/err" &
  pid=$!
  set +m
  for ((i = 0; i < 200; i++)); do
    if grep -q '^pgbackrest .* check$' "$STATE/calls.log"; then break; fi
    /bin/sleep 0.1
  done
  inc=$(include_dir)
  [[ -n $inc && -d $inc ]] || fail "no temp config dir while check hangs ($sig)"
  kill "-$sig" -- "-$pid"
  wait "$pid" && fail "run.sh exited 0 after SIG$sig"
  [[ ! -e $inc ]] || fail "temp config dir $inc left after SIG$sig"
  return 0
}

t_smoke() {
  setup
  run
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  [[ $(seq_seen) == 'check full incr mark info' ]] || fail "order: $(seq_seen)"
  local line f
  while IFS= read -r line; do
    [[ $line == *' --stanza=toolaah'* ]] || fail "no --stanza=toolaah: $line"
    [[ $line == *' --config-include-path='* ]] || fail "no --config-include-path: $line"
  done < <(grep '^pgbackrest ' "$STATE/calls.log")
  for f in 01-check.log 02-full.log 03-incr.log 04-mark.json 05-info.log run.log; do
    [[ -f $EV/$f ]] || fail "missing evidence $f"
  done
  [[ $(grep -cE '^(check|full|incr|mark|info) start=[^ ]+ end=[^ ]+ exit=0$' "$EV/run.log") -eq 5 ]] ||
    fail "run.log lacks five exit=0 step lines"
  grep -q '^stanza: toolaah$' "$EV/run.log" || fail "run.log header lacks stanza"
  grep -q 'pgBackRest 2.54.0 (stub)' "$EV/run.log" || fail "run.log header lacks pgbackrest version"
}

t_nfr6() {
  setup
  run
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  no_secret_in "$OUT" "$ERR"
  no_secret_in "$EV"
  no_secret_in "$STATE/calls.log"
  no_secret_in "$STATE/env.log"
  if grep -q '^PGBACKREST_' "$STATE/env.log"; then fail "PGBACKREST_ variable in stub env"; fi
  grep -q 'stub: repo1-cipher-pass is \[REDACTED\]' "$OUT" || fail "stdout lacks [REDACTED]"
  # The secrets reached pgbackrest through a mode-600 include file.
  local sf mode
  sf=$(grep -lxF "repo1-cipher-pass=${SECRETS[2]}" "$STATE"/conf/1/* | head -n1)
  [[ -n $sf ]] || fail "pgbackrest saw no secrets file"
  grep -qxF "repo1-s3-key=${SECRETS[0]}" "$sf" || fail "secrets file lacks repo1-s3-key"
  grep -qxF "repo1-s3-key-secret=${SECRETS[1]}" "$sf" || fail "secrets file lacks repo1-s3-key-secret"
  mode=$(awk -v b="${sf##*/}" '$1 == "mode" && $2 == 1 && $3 == b { print $4 }' "$STATE/modes.log")
  [[ $mode == 600 ]] || fail "secrets file mode $mode, want 600"
  local inc
  inc=$(include_dir)
  [[ -n $inc && ! -e $inc ]] || fail "temp config dir $inc left after success"
  setup
  touch "$STATE/fail_full"
  run
  [[ $RC -ne 0 ]] || fail "failing run exited 0"
  inc=$(include_dir)
  [[ -n $inc && ! -e $inc ]] || fail "temp config dir $inc left after failure"
  no_secret_in "$OUT" "$ERR" "$EV" "$STATE/calls.log" "$STATE/env.log"
  killed_run_cleans INT
  killed_run_cleans TERM
}

t_nfr8() {
  local kv
  for kv in "${SETTINGS[@]}"; do
    setup
    sed -i "/^${kv}\$/d" "$CONF/pgbackrest.conf"
    run
    [[ $RC -ne 0 ]] || fail "ran without $kv"
    no_pgbackrest || fail "pgbackrest called without $kv"
    grep -qF -- "$kv" "$ERR" || fail "message does not name $kv: $(cat "$ERR")"
  done
  setup
  touch "$STATE/fail_check"
  run
  [[ $RC -ne 0 ]] || fail "failing check exited 0"
  [[ $(seq_seen) == check ]] || fail "steps after failing check: $(seq_seen)"
  grep -q '^FAIL check exit=' "$ERR" || fail "stderr lacks FAIL check"
}

t_nfr10() {
  setup
  run
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  local j name
  j=$EV/04-mark.json
  name=$(sed -nE 's/^ *"name": "([^"]*)",?$/\1/p' "$j")
  [[ $name =~ ^u2_24_[0-9]{8}T[0-9]{6}Z$ ]] || fail "bad name '$name'"
  grep -qE '^ *"time_utc": "[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z",?$' "$j" || fail "bad time_utc"
  grep -qE '^ *"primary_lsn": "0/3000060",?$' "$j" || fail "bad primary_lsn"
  grep -qE '^ *"standby_replay_lsn": "0/3000100",?$' "$j" || fail "bad standby_replay_lsn"
  grep -qF "psql $PRIMARY -Atc select pg_create_restore_point('$name')" "$STATE/calls.log" ||
    fail "restore point not created through --primary"
  setup
  echo 0/1000000 > "$STATE/replay_lsn"
  run
  [[ $RC -ne 0 ]] || fail "mark passed with replay LSN behind"
  [[ $(seq_seen) == 'check full incr mark' ]] || fail "steps after failing mark: $(seq_seen)"
  grep -q '^FAIL mark exit=' "$ERR" || fail "stderr lacks FAIL mark"
  local total
  total=$(awk '$1 == "sleep" { s += $2 } END { print s + 0 }' "$STATE/calls.log")
  [[ $total -eq 300 ]] || fail "mark waited $total s, want 300"
}

t_missing_secret() {
  local n
  for n in "${SECRET_NAMES[@]}"; do
    setup
    rm "$SEC/$n"
    run
    [[ $RC -ne 0 ]] || fail "ran without $n"
    grep -qF -- "$SEC/$n" "$ERR" || fail "message does not name $SEC/$n"
    no_pgbackrest || fail "pgbackrest called without $n"
    setup
    : > "$SEC/$n"
    run
    [[ $RC -ne 0 ]] || fail "ran with empty $n"
    grep -qF -- "$SEC/$n" "$ERR" || fail "message does not name empty $SEC/$n"
    no_pgbackrest || fail "pgbackrest called with empty $n"
    if [[ $(id -u) -ne 0 ]]; then
      setup
      chmod 000 "$SEC/$n"
      run
      [[ $RC -ne 0 ]] || fail "ran with unreadable $n"
      grep -qF -- "$SEC/$n" "$ERR" || fail "message does not name unreadable $SEC/$n"
      no_pgbackrest || fail "pgbackrest called with unreadable $n"
    fi
  done
}

t_missing_config() {
  setup
  CONF=$T/nope
  run
  [[ $RC -ne 0 ]] || fail "ran with missing config dir"
  grep -qF -- "$T/nope" "$ERR" || fail "message does not name $T/nope"
  no_pgbackrest || fail "pgbackrest called with missing config dir"
  setup
  CONF=$T/empty
  mkdir "$CONF"
  touch "$CONF/readme.txt"
  run
  [[ $RC -ne 0 ]] || fail "ran with no *.conf"
  grep -qF -- "$T/empty" "$ERR" || fail "message does not name $T/empty"
  no_pgbackrest || fail "pgbackrest called with no *.conf"
}

t_standby_not_up() {
  setup
  touch "$STATE/not_ready"
  run
  [[ $RC -ne 0 ]] || fail "ran with pg_isready failing"
  no_pgbackrest || fail "pgbackrest called with pg_isready failing"
  setup
  echo f > "$STATE/in_recovery"
  run
  [[ $RC -ne 0 ]] || fail "ran with pg_is_in_recovery = f"
  no_pgbackrest || fail "pgbackrest called with pg_is_in_recovery = f"
}

t_stop_on_failure() {
  setup
  touch "$STATE/fail_full"
  run
  [[ $RC -ne 0 ]] || fail "exit 0 with failing full"
  grep -q '^FAIL full exit=37$' "$ERR" || fail "stderr lacks FAIL full exit=37"
  grep -qE '^full start=[^ ]+ end=[^ ]+ exit=37$' "$EV/run.log" || fail "run.log lacks full exit=37"
  [[ $(seq_seen) == 'check full' ]] || fail "steps after failing full: $(seq_seen)"
  [[ ! -e $EV/03-incr.log && ! -e $EV/04-mark.json && ! -e $EV/05-info.log ]] || fail "evidence for later steps"
}

t_step_selection() {
  setup
  run --steps info,check
  [[ $RC -eq 0 ]] || fail "exit $RC: $(cat "$ERR")"
  [[ $(seq_seen) == 'check info' ]] || fail "order: $(seq_seen)"
  [[ $(cd "$EV" && echo *) == '01-check.log 05-info.log run.log' ]] || fail "evidence: $(cd "$EV" && echo *)"
  setup
  run --steps bogus
  [[ $RC -eq 2 ]] || fail "--steps bogus exit $RC, want 2"
  no_pgbackrest || fail "pgbackrest called with --steps bogus"
  setup
  run --bogus
  [[ $RC -eq 2 ]] || fail "--bogus exit $RC, want 2"
}

run_test() {
  local rc
  set +e
  (set -e; "$2")
  rc=$?
  set -e
  if [[ $rc -eq 0 ]]; then
    echo "PASS $1"
  else
    echo "FAIL $1"
    FAILS=$((FAILS + 1))
  fi
}

run_test b2_backup_run_pgbackrest_from_the_vps_smoke t_smoke
run_test AT-NFR-6-a t_nfr6
run_test AT-NFR-8-a t_nfr8
run_test AT-NFR-10-a t_nfr10
run_test missing_secret_refused t_missing_secret
run_test missing_config_refused t_missing_config
run_test standby_not_up_refused t_standby_not_up
run_test stop_on_failure t_stop_on_failure
run_test step_selection t_step_selection

if [[ $FAILS -gt 0 ]]; then
  echo "$FAILS test(s) failed"
  exit 1
fi
echo "all tests passed"
