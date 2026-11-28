#!/usr/bin/env bash
# Tests for deploy/backup (U1.105). Every run uses a stub pgbackrest and temp
# directories: no B2, no Postgres, no network. Fake secrets are generated here.
# Usage: bash deploy/backup/test.sh
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=$(git -C "$HERE" rev-parse --show-toplevel)
ROOT=$(mktemp -d)
trap 'rm -rf -- "$ROOT"' EXIT
FAILS=0
REASON=
ALL_SECRETS=()
GIT_BEFORE=$(git -C "$REPO" status --porcelain --untracked-files=all)

SITE_KEYS=(repo_bucket repo_endpoint repo_region repo_path pg_path primary_host
  primary_pg_path primary_tls_ca_file primary_tls_cert_file primary_tls_key_file
  spool_path run_dir secrets_dir pgbackrest_bin)
SECRET_NAMES=(b2_key_id b2_application_key pgbackrest_cipher_pass)
declare -A SV

# Rendered config key -> site key it must carry.
declare -A CONF_SITE=(
  [repo1-s3-bucket]=repo_bucket
  [repo1-s3-endpoint]=repo_endpoint
  [repo1-s3-region]=repo_region
  [repo1-path]=repo_path
  [spool-path]=spool_path
  [pg1-host]=primary_host
  [pg1-host-ca-file]=primary_tls_ca_file
  [pg1-host-cert-file]=primary_tls_cert_file
  [pg1-host-key-file]=primary_tls_key_file
  [pg1-path]=primary_pg_path
  [pg2-path]=pg_path
)

# Wrapper command -> what the stub must receive after --config and --stanza.
CMD_IN=("backup --type full" "backup --type incr" "check" "info" "stanza-create"
  "archive-push pg_wal/000000010000000000000001"
  "archive-get 000000010000000000000001 pg_wal/RECOVERYXLOG")
CMD_OUT=("backup --type=full" "backup --type=incr" "check" "info" "stanza-create"
  "archive-push pg_wal/000000010000000000000001"
  "archive-get 000000010000000000000001 pg_wal/RECOVERYXLOG")

rand() { od -An -N12 -tx1 /dev/urandom | tr -d ' \n'; }

put_secret() {
  (umask 077 && printf '%s' "$2" > "$SEC/$1")
  chmod 600 "$SEC/$1"
}

write_site() {
  local k
  printf '# fixture site file\n\n' > "$SITE"
  for k in "${SITE_KEYS[@]}"; do
    if [[ -v SV[$k] ]]; then printf '%s=%s\n' "$k" "${SV[$k]}" >> "$SITE"; fi
  done
}

# Fresh fixture: temp dirs, stub binary, fake secrets and a valid site file.
fixture() {
  W=$(mktemp -d "$ROOT/w.XXXXXX")
  IO=$(mktemp -d "$ROOT/io.XXXXXX")
  BK=$HERE
  SEC=$W/secrets SPOOL=$W/spool PG=$W/pg RUNP=$W/runparent RUN=$W/runparent/run
  BIN=$W/bin LOG=$W/bin/log SITE=$W/site.conf
  mkdir -p "$SEC" "$SPOOL" "$PG/base/1" "$RUNP" "$LOG" "$W/datebin"
  printf '16\n' > "$PG/PG_VERSION"
  printf 'page\n' > "$PG/base/1/1259"
  cp "$HERE/test-fixtures/pgbackrest-stub" "$BIN/pgbackrest"
  chmod 755 "$BIN/pgbackrest"
  K_ID=keyid-$(rand) K_APP=appkey-$(rand) K_PASS=cipher-$(rand)
  ALL_SECRETS+=("$K_ID" "$K_APP" "$K_PASS")
  put_secret b2_key_id "$K_ID"$'\n'
  put_secret b2_application_key "$K_APP"$'\n'
  put_secret pgbackrest_cipher_pass "$K_PASS"
  SV=(
    [repo_bucket]=fixture-bucket
    [repo_endpoint]=s3.fixture.invalid
    [repo_region]=fixture-region-1
    [repo_path]=/fixture-repo
    [pg_path]=$PG
    [primary_host]=primary.fixture.invalid
    [primary_pg_path]=/fixture/primary/data
    [primary_tls_ca_file]=/fixture/tls/ca.crt
    [primary_tls_cert_file]=/fixture/tls/client.crt
    [primary_tls_key_file]=/fixture/tls/client.key
    [spool_path]=$SPOOL
    [run_dir]=$RUN
    [secrets_dir]=$SEC
    [pgbackrest_bin]=$BIN/pgbackrest
  )
  write_site
  RUN_ENV=()
}

# Copy the folder so a test can run the wrapper against a modified template.
copy_folder() {
  BK=$W/bk
  cp -r "$HERE" "$BK"
}

run() {
  set +e
  (cd "$W" && env "${RUN_ENV[@]}" bash "$BK/backup.sh" "$@") > "$IO/out" 2> "$IO/err"
  RC=$?
  set -e
}

# File list, modes and checksums of a directory tree.
snap() {
  (cd "$1" && find . -printf '%p %m\n' | LC_ALL=C sort &&
    find . -type f -exec sha256sum {} + | LC_ALL=C sort)
}

last_call() {
  local n=0
  while [[ -e $LOG/call$((n + 1)).argv ]]; do n=$((n + 1)); done
  printf '%s\n' "$LOG/call$n"
}

fail() {
  REASON=$1
  return 1
}

# No fake secret of the current fixture in stdout, stderr or the stub's argv.
no_leak() {
  local s f
  for s in "$K_ID" "$K_APP" "$K_PASS"; do
    for f in "$IO/out" "$IO/err" "$LOG"/*.argv; do
      [[ -e $f ]] || continue
      if grep -qF -- "$s" "$f"; then fail "$1: secret value leaked into ${f##*/}"; return 1; fi
    done
  done
}

run_test() {
  REASON=
  if "$2"; then
    echo "PASS $1"
  else
    echo "FAIL $1: ${REASON:-unknown}"
    FAILS=$((FAILS + 1))
  fi
}

# --- refusal cases (requirement 8) -------------------------------------------

REFUSAL_CASES=(no_args unknown_command extra_arg missing_site_flag
  type_weekly type_missing site_missing site_unknown_key site_missing_key
  site_empty_key site_placeholder site_relative_bin
  secret_missing_b2_key_id secret_missing_b2_application_key
  secret_missing_pgbackrest_cipher_pass secret_empty secret_multiline secret_cr
  secret_mode_640 secret_mode_604 bin_missing bin_not_exec
  tmpl_aes128 tmpl_none tmpl_no_cipher)

# Builds a fresh fixture, applies the case, sets ARGS, EXPECT and NAMES (text
# the stderr line must contain).
setup_case() {
  fixture
  ARGS=(--site "$SITE" info) NAMES=
  case $1 in
    no_args) ARGS=() EXPECT=10 ;;
    unknown_command) ARGS=(--site "$SITE" frobnicate) EXPECT=10 ;;
    extra_arg) ARGS=(--site "$SITE" info extra) EXPECT=10 ;;
    missing_site_flag) ARGS=(info) EXPECT=10 ;;
    type_weekly) ARGS=(--site "$SITE" backup --type weekly) EXPECT=11 ;;
    type_missing) ARGS=(--site "$SITE" backup) EXPECT=11 ;;
    site_missing) ARGS=(--site "$W/missing.conf" info) EXPECT=12 NAMES=$W/missing.conf ;;
    site_unknown_key) printf 'colour=blue\n' >> "$SITE"; EXPECT=13 NAMES=colour ;;
    site_missing_key) unset 'SV[repo_region]'; write_site; EXPECT=13 NAMES=repo_region ;;
    site_empty_key) SV[repo_bucket]=; write_site; EXPECT=13 NAMES=repo_bucket ;;
    site_placeholder) SV[repo_bucket]=@@REPO_BUCKET@@; write_site; EXPECT=13 NAMES=repo_bucket ;;
    site_relative_bin) SV[pgbackrest_bin]=bin/pgbackrest; write_site; EXPECT=13 NAMES=pgbackrest_bin ;;
    secret_missing_*) rm "$SEC/${1#secret_missing_}"; EXPECT=14 NAMES=${1#secret_missing_} ;;
    secret_empty) put_secret b2_key_id $'\n'; EXPECT=15 NAMES=b2_key_id ;;
    secret_multiline) put_secret b2_application_key "$K_APP"$'\nsecond\n'; EXPECT=15 NAMES=b2_application_key ;;
    secret_cr) put_secret pgbackrest_cipher_pass "$K_PASS"$'\r\n'; EXPECT=15 NAMES=pgbackrest_cipher_pass ;;
    secret_mode_640) chmod 640 "$SEC/b2_application_key"; EXPECT=16 NAMES=b2_application_key ;;
    secret_mode_604) chmod 604 "$SEC/pgbackrest_cipher_pass"; EXPECT=16 NAMES=pgbackrest_cipher_pass ;;
    bin_missing) rm "$BIN/pgbackrest"; EXPECT=17 NAMES=$BIN/pgbackrest ;;
    bin_not_exec) chmod 644 "$BIN/pgbackrest"; EXPECT=17 NAMES=$BIN/pgbackrest ;;
    tmpl_aes128)
      copy_folder
      sed -i 's/^repo1-cipher-type=.*/repo1-cipher-type=aes-128-cbc/' "$BK/pgbackrest.conf.tmpl"
      ARGS=(--site "$SITE" info) EXPECT=18 NAMES=repo1-cipher-type ;;
    tmpl_none)
      copy_folder
      sed -i 's/^repo1-cipher-type=.*/repo1-cipher-type=none/' "$BK/pgbackrest.conf.tmpl"
      EXPECT=19 NAMES=repo1-cipher-type ;;
    tmpl_no_cipher)
      copy_folder
      sed -i '/^repo1-cipher-type=/d' "$BK/pgbackrest.conf.tmpl"
      EXPECT=19 NAMES=repo1-cipher-type ;;
  esac
}

# --- tests -------------------------------------------------------------------

t_nfr8() {
  local tmpl=$HERE/pgbackrest.conf.tmpl line i before after toolaah active
  [[ -f $tmpl ]] || { fail "missing pgbackrest.conf.tmpl"; return 1; }
  for line in backup-standby=y archive-async=y repo1-retention-full-type=count \
    repo1-retention-full=4 repo1-retention-archive-type=full \
    repo1-retention-archive=4 archive-push-queue-max=4GiB; do
    grep -qxF "$line" "$tmpl" || { fail "template lacks $line"; return 1; }
  done
  toolaah=$(awk '/^\[/ { s = $0; next } s == "[toolaah]"' "$tmpl")
  for line in pg1-host= pg1-host-type=tls pg1-host-ca-file= pg1-host-cert-file= \
    pg1-host-key-file= pg1-path= pg2-path=; do
    grep -q "^$line" <<< "$toolaah" || { fail "[toolaah] lacks $line"; return 1; }
  done
  if grep -rlE 'synchronous_commit|synchronous_standby_names|ALTER SYSTEM|pg_ctl|postgresql\.auto\.conf' \
    --exclude=README.md --exclude=test.sh "$HERE" > "$ROOT/sync-hits"; then
    fail "sync/data setting mentioned in $(tr '\n' ' ' < "$ROOT/sync-hits")"
    return 1
  fi
  fixture
  before=$(snap "$PG")
  for i in "${!CMD_IN[@]}"; do
    # shellcheck disable=SC2086
    run --site "$SITE" ${CMD_IN[$i]}
    [[ $RC -eq 0 ]] || { fail "'${CMD_IN[$i]}' exited $RC"; return 1; }
  done
  after=$(snap "$PG")
  [[ $before == "$after" ]] || { fail "pg_path changed"; return 1; }
  [[ -f $HERE/schedule.cron ]] || { fail "missing schedule.cron"; return 1; }
  active=$(grep -vE '^[[:space:]]*(#|$)' "$HERE/schedule.cron" || true)
  [[ -n $active && $(wc -l <<< "$active") -eq 1 ]] || { fail "schedule.cron must have one active line"; return 1; }
  grep -q 'backup\.sh --site [^ ]* backup --type auto' <<< "$active" || { fail "schedule line is not backup --type auto"; return 1; }
}

t_nfr6() {
  local files f vals v c conf
  # Secret scan of the committed (and to-be-committed) files.
  mapfile -t files < <(git -C "$REPO" ls-files --cached --others --exclude-standard -- deploy/backup evidence/U1.105)
  [[ ${#files[@]} -gt 0 ]] || { fail "no files to scan"; return 1; }
  for f in "${files[@]}"; do
    [[ -f $REPO/$f ]] || continue
    vals=$(sed -nE 's/^[[:space:]]*(repo1-s3-key|repo1-s3-key-secret|repo1-cipher-pass)[[:space:]]*=[[:space:]]*//p' "$REPO/$f")
    while IFS= read -r v; do
      [[ -z $v || $v =~ ^@@[A-Z0-9_]+@@[[:space:]]*$ ]] || { fail "$f assigns a secret key a non-placeholder value"; return 1; }
    done <<< "$vals"
    if grep -qE 'K0[A-Za-z0-9+/]{29,}' "$REPO/$f"; then fail "$f matches a B2 application key"; return 1; fi
    if grep -E '=' "$REPO/$f" | grep -qE '(^|[^0-9A-Fa-f])[0-9A-Fa-f]{25}([^0-9A-Fa-f]|$)'; then
      fail "$f matches a B2 key id"
      return 1
    fi
  done
  # Env is ignored and never passed on; success run leaks nothing.
  fixture
  RUN_ENV=(PGBACKREST_REPO1_CIPHER_PASS=envleak PGBACKREST_REPO1_CIPHER_TYPE=none
    PGBACKREST_REPO1_TYPE=posix PGBACKREST_CONFIG=/tmp/x)
  run --site "$SITE" info
  [[ $RC -eq 0 ]] || { fail "env run exited $RC"; return 1; }
  c=$(last_call)
  [[ -f $c.env ]] || { fail "stub was not called"; return 1; }
  [[ ! -s $c.env ]] || { fail "stub environment not empty: $(cut -d= -f1 "$c.env" | tr '\n' ' ')"; return 1; }
  conf=$c.conf
  grep -qxF "repo1-cipher-pass=$K_PASS" "$conf" || { fail "rendered config lacks the file cipher pass"; return 1; }
  grep -qxF "repo1-cipher-type=aes-256-cbc" "$conf" || { fail "rendered config not aes-256-cbc"; return 1; }
  ! grep -qF envleak "$conf" "$c.argv" "$IO/out" "$IO/err" || { fail "env value reached pgbackrest"; return 1; }
  no_leak "success run" || return 1
  [[ $(stat -c %a "$RUN/pgbackrest.conf") == 600 ]] || { fail "rendered config mode is not 600"; return 1; }
  [[ $(stat -c %a "$RUN") == 700 ]] || { fail "run_dir mode is not 700"; return 1; }
  # Refusal runs leak nothing.
  for c in "${REFUSAL_CASES[@]}"; do
    setup_case "$c"
    run "${ARGS[@]}"
    no_leak "$c" || return 1
  done
  # Encryption enforced.
  setup_case tmpl_none
  run "${ARGS[@]}"
  [[ $RC -eq 19 ]] || { fail "cipher none exited $RC, want 19"; return 1; }
  setup_case tmpl_no_cipher
  run "${ARGS[@]}"
  [[ $RC -eq 19 ]] || { fail "no cipher line exited $RC, want 19"; return 1; }
  # No fake secret in any file under the repo.
  local pat=()
  for v in "${ALL_SECRETS[@]}"; do pat+=(-e "$v"); done
  if git -C "$REPO" grep -lF --untracked -I "${pat[@]}" > "$ROOT/repo-hits"; then
    fail "secret value found in repo file $(head -1 "$ROOT/repo-hits")"
    return 1
  fi
}

t_mock() {
  local i c want k
  fixture
  for i in "${!CMD_IN[@]}"; do
    # shellcheck disable=SC2086
    run --site "$SITE" ${CMD_IN[$i]}
    [[ $RC -eq 0 ]] || { fail "'${CMD_IN[$i]}' exited $RC: $(head -1 "$IO/err")"; return 1; }
    c=$(last_call)
    # shellcheck disable=SC2086
    want=$(printf '%s\n' "--config=$RUN/pgbackrest.conf" --stanza=toolaah ${CMD_OUT[$i]})
    [[ $(< "$c.argv") == "$want" ]] || { fail "'${CMD_IN[$i]}' gave argv: $(tr '\n' ' ' < "$c.argv")"; return 1; }
    grep -q '^stub pgbackrest call' "$IO/out" || { fail "stub stdout not passed through"; return 1; }
  done
  ! grep -q '@@' "$c.conf" || { fail "rendered config has @@ left"; return 1; }
  for k in "${!CONF_SITE[@]}"; do
    grep -qxF "$k=${SV[${CONF_SITE[$k]}]}" "$c.conf" || { fail "rendered config lacks $k"; return 1; }
  done
  grep -qxF "repo1-s3-key=$K_ID" "$c.conf" || { fail "rendered config lacks repo1-s3-key"; return 1; }
  grep -qxF "repo1-s3-key-secret=$K_APP" "$c.conf" || { fail "rendered config lacks repo1-s3-key-secret"; return 1; }
  grep -qxF "repo1-cipher-pass=$K_PASS" "$c.conf" || { fail "rendered config lacks repo1-cipher-pass"; return 1; }
  # --type auto follows date +%u from PATH.
  printf '#!/bin/sh\ncat "%s/datebin/day"\n' "$W" > "$W/datebin/date"
  chmod 755 "$W/datebin/date"
  RUN_ENV=("PATH=$W/datebin:$PATH")
  for want in 7:full 3:incr; do
    printf '%s\n' "${want%%:*}" > "$W/datebin/day"
    run --site "$SITE" backup --type auto
    [[ $RC -eq 0 ]] || { fail "auto (day ${want%%:*}) exited $RC"; return 1; }
    c=$(last_call)
    [[ $(tail -1 "$c.argv") == "--type=${want#*:}" ]] || { fail "auto on day ${want%%:*} gave $(tail -1 "$c.argv")"; return 1; }
  done
  RUN_ENV=()
  # Exit status passes through.
  printf '42\n' > "$BIN/exit_code"
  run --site "$SITE" info
  [[ $RC -eq 42 ]] || { fail "stub exit 42 came back as $RC"; return 1; }
}

t_errors() {
  local c before after lines
  for c in "${REFUSAL_CASES[@]}"; do
    setup_case "$c"
    before=$(snap "$W")
    run "${ARGS[@]}"
    after=$(snap "$W")
    [[ $RC -eq $EXPECT ]] || { fail "$c exited $RC, want $EXPECT"; return 1; }
    lines=$(wc -l < "$IO/err")
    [[ $lines -eq 1 ]] || { fail "$c printed $lines stderr lines"; return 1; }
    grep -q '^backup\.sh: ' "$IO/err" || { fail "$c stderr does not start with backup.sh:"; return 1; }
    [[ -z $NAMES ]] || grep -qF -- "$NAMES" "$IO/err" || { fail "$c stderr does not name $NAMES"; return 1; }
    [[ ! -s $IO/out ]] || { fail "$c wrote to stdout"; return 1; }
    [[ -z $(ls -A "$LOG") ]] || { fail "$c ran pgbackrest"; return 1; }
    [[ ! -e $RUN ]] || { fail "$c created run_dir"; return 1; }
    [[ $before == "$after" ]] || { fail "$c changed a temp directory"; return 1; }
  done
  [[ $(git -C "$REPO" status --porcelain --untracked-files=all) == "$GIT_BEFORE" ]] || { fail "git status changed during the run"; return 1; }
}

run_test AT-NFR-8-a t_nfr8
run_test AT-NFR-6-a t_nfr6
run_test backup_implements_port_against_mock t_mock
run_test backup_errors_typed_zero_writes t_errors

if [[ $FAILS -gt 0 ]]; then
  echo "$FAILS test(s) failed"
  exit 1
fi
echo "all tests passed"
