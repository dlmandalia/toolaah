#!/usr/bin/env bash
# Tests for deploy/pg-init/toolaah-pg-init (U1.101). Run from the repo root:
#   bash deploy/pg-init/test.sh
# Uses temp dirs and stub initdb / pg_basebackup / postgres, plus stub id / chown / gosu for the
# root path (CR-214). No Docker, no real Postgres.
# Prints PASS <name> or FAIL <name> per named test; exits 0 only if all pass.
set -uo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
SCRIPT=$HERE/toolaah-pg-init
T=$(mktemp -d)
trap 'rm -rf -- "$T"' EXIT

SU_PW='su-CANARY-5up3r'
REPL_PW='repl:pw\CANARY-r3pl'
REPL_PW_ESC='repl\:pw\\CANARY-r3pl'
PW_MARKS=(CANARY-5up3r CANARY-r3pl)
ENV_MARK='envcanary-7f3a'
PGDATA_CANARY=$T/pgdata-canary
mkdir -p "$PGDATA_CANARY"
# Canary env passed to every run of the script under test.
CANARY_ENV=(
  "POSTGRES_PASSWORD=$ENV_MARK-postgres-password"
  "PGPASSWORD=$ENV_MARK-pgpassword"
  "PGPASSFILE=$T/$ENV_MARK-pgpassfile"
  "PGDATA=$PGDATA_CANARY"
  "PGHOST=$ENV_MARK-host.example"
  "PGUSER=$ENV_MARK-user"
  "TOOLAAH_CANARY_MARKER=$ENV_MARK-marker"
)
ALLOWED_CHILD_ENV='^(PATH|LC_ALL|PWD|SHLVL|_)$'

fails=0
failed() { printf '  %s\n' "$*"; fails=$((fails + 1)); }

# make_stubs <bin> <rec>: stub initdb, pg_basebackup, postgres that record argv
# and env into <rec>. A marker file <bin>/<name>.fail makes a stub exit 1.
# Root path (CR-214): stub id reports uid <bin>/uid (default 1000) and postgres as 999:999,
# stub chown appends its argv to <rec>/chown.log, and stub gosu appends its argv to
# <rec>/drop.log and its env to <rec>/drop.env, then runs the command.
make_stubs() {
  local bin=$1 rec=$2 name
  mkdir -p "$bin" "$rec"
  for name in initdb pg_basebackup postgres; do
    {
      printf '#!/bin/bash\nREC=%q\nNAME=%q\nBIN=%q\n' "$rec" "$name" "$bin"
      cat <<'EOF'
printf '%s\n' "$@" > "$REC/$NAME.argv"
env > "$REC/$NAME.env"
d= prev= conn=
for a in "$@"; do
  [[ $prev == -D ]] && d=$a
  [[ $prev == -d ]] && conn=$a
  prev=$a
done
if [[ $NAME == initdb ]]; then
  for a in "$@"; do
    [[ $a == --pwfile=* ]] || continue
    pf=${a#--pwfile=}
    printf '%s\n' "$pf" > "$REC/pwfile.path"
    if [[ -f $pf ]]; then
      stat -c %a "$pf" > "$REC/pwfile.mode"
      cat "$pf" > "$REC/pwfile.content"
    fi
  done
fi
if [[ $NAME == pg_basebackup ]]; then
  pf=$(printf '%s\n' "$conn" | sed -n 's/.*passfile=\([^ ]*\).*/\1/p')
  printf '%s\n' "$pf" > "$REC/passfile.path"
  if [[ -f $pf ]]; then
    stat -c %a "$pf" > "$REC/passfile.mode"
    cat "$pf" > "$REC/passfile.content"
  fi
fi
[[ -e $BIN/$NAME.fail ]] && exit 1
if [[ $NAME != postgres ]]; then
  mkdir -p "$d"
  echo 16 > "$d/PG_VERSION"
fi
exit 0
EOF
    } > "$bin/$name"
    chmod 755 "$bin/$name"
  done
  {
    printf '#!/bin/bash\nBIN=%q\n' "$bin"
    cat <<'EOF'
uid=$(cat "$BIN/uid" 2>/dev/null || echo 1000)
case "$*" in
  -u) echo "$uid" ;;
  '-u postgres' | '-g postgres') [[ -e $BIN/id.fail ]] && exit 1; echo 999 ;;
  *) exit 1 ;;
esac
EOF
  } > "$bin/id"
  {
    printf '#!/bin/bash\nREC=%q\nBIN=%q\n' "$rec" "$bin"
    cat <<'EOF'
printf '%s\n' "$*" >> "$REC/chown.log"
[[ -e $BIN/chown.fail ]] && exit 1
exit 0
EOF
  } > "$bin/chown"
  {
    printf '#!/bin/bash\nREC=%q\nBIN=%q\n' "$rec" "$bin"
    cat <<'EOF'
printf '%s\n' "$*" >> "$REC/drop.log"
env >> "$REC/drop.env"
[[ -e $BIN/gosu.fail ]] && exit 1
[[ $1 == postgres ]] || exit 1
shift
exec "$@"
EOF
  } > "$bin/gosu"
  chmod 755 "$bin/id" "$bin/chown" "$bin/gosu"
}

# write_site <file> <role> <sync_mode|-> [site|-] [url|-]; "-" leaves the key out.
write_site() {
  local f=$1 role=$2 sync=$3 site=${4:-vps} url=${5:-postgresql://toolaah_app@db-primary.example:5433/toolaah}
  {
    echo '# toolaah site config (test fixture)'
    [[ $role != - ]] && printf 'role   =  "%s"   # node role\n' "$role"
    [[ $site != - ]] && printf 'site="%s"\n' "$site"
    echo
    echo '[ai_adapter]'
    echo 'url = "http://ai-wrong.example:9999/"'
    echo 'sync_mode = "async"'
    echo
    echo '[db]'
    echo '# url without a password'
    [[ $url != - ]] && printf 'url = "%s"\n' "$url"
    [[ $sync != - ]] && printf '  sync_mode = "%s"  # NFR-8 # still comment\n' "$sync"
    echo
    echo '[ui]'
    echo 'role = "wa"'
  } > "$f"
}

# new_case <name> <role> <sync_mode|-> [site] [url]: fresh dirs under $T/<name>.
new_case() {
  local c=$T/$1
  mkdir -p "$c/data" "$c/secrets"
  make_stubs "$c/bin" "$c/rec"
  write_site "$c/site.toml" "$2" "$3" "${4:-vps}" "${5:-postgresql://toolaah_app@db-primary.example:5433/toolaah}"
  printf '%s\n' "$SU_PW" > "$c/secrets/pg_superuser_password"
  printf '%s\n' "$REPL_PW" > "$c/secrets/pg_repl_password"
  chmod 600 "$c/secrets/"*
  C=$c
}

tmp_count() { local n; n=$(compgen -G '/tmp/toolaah-pg-init.*' | wc -l); echo "$n"; }

# run_raw <case dir> [args...]: run the script with canary env; sets RC.
run_raw() {
  local c=$1; shift
  local before; before=$(tmp_count)
  env "${CANARY_ENV[@]}" bash "$SCRIPT" "$@" > "$c/stdout" 2> "$c/stderr"
  RC=$?
  TMP_LEAK=$(( $(tmp_count) - before ))
}

# run_pg <case dir> [extra args...]: run with the case's standard flags.
run_pg() {
  local c=$1; shift
  run_raw "$c" --config "$c/site.toml" --data-dir "$c/data" --secrets-dir "$c/secrets" --pg-bin-dir "$c/bin" \
    --id-tool "$c/bin/id" --chown-tool "$c/bin/chown" --drop-tool "$c/bin/gosu" "$@"
}

snapshot() {
  if [[ ! -e $1 ]]; then echo MISSING; return; fi
  (cd "$1" && find . -printf '%p %y %m %s\n' | LC_ALL=C sort && find . -type f -exec sha256sum {} + | LC_ALL=C sort)
}

expect_argv() { # <file> <label> <expected args...>
  local f=$1 label=$2; shift 2
  local want; want=$(printf '%s\n' "$@")
  if [[ ! -f $f ]]; then failed "$label: not called"; return; fi
  if [[ $(cat "$f") != "$want" ]]; then
    failed "$label argv mismatch"; printf '    want: %q\n' "$@"; printf '    got:  %s\n' "$(tr '\n' '|' < "$f")"
  fi
}

expect_rc() { [[ $RC == "$2" ]] || failed "$1: exit $RC, want $2 (stderr: $(cat "$C/stderr" 2>/dev/null))"; }
expect_not_called() { [[ ! -e $C/rec/$2.argv ]] || failed "$1: $2 was called"; }

expect_one_err_line() { # <label> <word the line must name>
  local n; n=$(wc -l < "$C/stderr")
  [[ $n == 1 ]] || failed "$1: $n stderr lines, want 1"
  grep -q '^toolaah-pg-init: ' "$C/stderr" || failed "$1: stderr not 'toolaah-pg-init: ...'"
  [[ -z ${2:-} ]] || grep -qF -- "$2" "$C/stderr" || failed "$1: stderr does not name '$2'"
}

no_password_leak() { # <label> <case dir>
  local m f
  for m in "${PW_MARKS[@]}"; do
    for f in "$2/stdout" "$2/stderr" "$2"/rec/*.argv; do
      [[ -f $f ]] || continue
      grep -qF -- "$m" "$f" && failed "$1: password canary in ${f#"$T"/}"
    done
    [[ -d $2/data ]] && grep -rqF -- "$m" "$2/data" && failed "$1: password canary under data dir"
  done
  return 0
}

INITDB_ARGS() { echo -D "$1/data" -U postgres "--pwfile=$1/secrets/pg_superuser_password" --auth-local=scram-sha-256 --auth-host=scram-sha-256; }

check_basebackup() { # <label> <case dir>: argv, passfile mode/content, cleanup
  local c=$2 pf
  pf=$(cat "$c/rec/passfile.path" 2>/dev/null)
  expect_argv "$c/rec/pg_basebackup.argv" "$1 pg_basebackup" -D "$c/data" \
    -d "host=db-primary.example port=5433 user=replicator application_name=vps passfile=$pf" \
    -X stream -R -C -S slot_vps
  [[ -n $pf ]] || { failed "$1: no passfile= in conninfo"; return; }
  [[ $pf != "$c/data"* ]] || failed "$1: passfile inside data dir"
  [[ $(cat "$c/rec/passfile.mode" 2>/dev/null) == 600 ]] || failed "$1: passfile mode $(cat "$c/rec/passfile.mode" 2>/dev/null), want 600"
  [[ $(cat "$c/rec/passfile.content" 2>/dev/null) == "db-primary.example:5433:*:replicator:$REPL_PW_ESC" ]] \
    || failed "$1: passfile content wrong"
  [[ ! -e $pf && ! -e $(dirname "$pf") ]] || failed "$1: passfile or its dir still exists"
  [[ $TMP_LEAK == 0 ]] || failed "$1: temp files left in /tmp"
}

result() { if [[ $fails == 0 ]]; then echo "PASS $1"; else echo "FAIL $1"; FAILED_ANY=1; fi; fails=0; }
FAILED_ANY=0

# ---------------------------------------------------------------------------
t_at_nfr_22_a() {
  new_case 22-primary primary vps
  run_pg "$C"
  expect_rc primary 0
  # shellcheck disable=SC2046
  expect_argv "$C/rec/initdb.argv" "primary initdb" $(INITDB_ARGS "$C")
  expect_not_called primary pg_basebackup
  expect_argv "$C/rec/postgres.argv" "primary postgres" -D "$C/data" -c 'synchronous_standby_names=FIRST 1 (vps)'

  new_case 22-standby standby vps
  run_pg "$C"
  expect_rc standby 0
  expect_not_called standby initdb
  check_basebackup standby "$C"
  expect_argv "$C/rec/postgres.argv" "standby postgres" -D "$C/data"
  result AT-NFR-22-a
}

t_at_nfr_8_a() {
  local mode code role
  for spec in primary:-:13 primary:any1:14 primary:any2:14 primary:sync:15 primary::15 \
              standby:-:13 standby:any1:14 standby:any2:14 standby:async1:15; do
    IFS=: read -r role mode code <<< "$spec"
    new_case "8-$role-${mode:-empty}" "$role" "$mode"
    run_pg "$C"
    expect_rc "$role sync_mode=${mode}" "$code"
    expect_not_called "$role sync_mode=${mode}" postgres
    expect_one_err_line "$role sync_mode=${mode}" sync_mode
  done
  new_case 8-async primary async
  run_pg "$C"
  expect_rc async 0
  expect_argv "$C/rec/postgres.argv" "async postgres" -D "$C/data" -c 'synchronous_standby_names='
  new_case 8-vps primary vps
  run_pg "$C"
  expect_rc vps 0
  grep -qx 'synchronous_standby_names=FIRST 1 (vps)' "$C/rec/postgres.argv" || failed "vps: names not FIRST 1 (vps)"
  grep -qx 'synchronous_standby_names=' "$C/rec/postgres.argv" && failed "vps: empty names"
  result AT-NFR-8-a
}

t_at_nfr_23_a() {
  local c n
  for c in primary standby; do
    new_case "23-$c" "$c" vps
    run_pg "$C" -- -c log_min_messages=info
    expect_rc "$c" 0
    for n in "$C"/rec/*.env; do
      grep -qF -- "$ENV_MARK" "$n" && failed "$c: canary env reached ${n##*/}"
      grep -qF -- "$PGDATA_CANARY" "$n" && failed "$c: PGDATA reached ${n##*/}"
      cut -d= -f1 "$n" | grep -vqE "$ALLOWED_CHILD_ENV" && failed "$c: ${n##*/} has vars beyond allow-list: $(cut -d= -f1 "$n" | grep -vE "$ALLOWED_CHILD_ENV" | tr '\n' ' ')"
    done
    for n in "$C"/rec/*.argv; do
      grep -qF -- "$ENV_MARK" "$n" && failed "$c: canary in ${n##*/}"
      grep -qF -- "$PGDATA_CANARY" "$n" && failed "$c: PGDATA in ${n##*/}"
    done
    [[ -e $C/data/PG_VERSION ]] || failed "$c: data dir from --data-dir not used"
    tail -n 2 "$C/rec/postgres.argv" | tr '\n' ' ' | grep -qx -- '-c log_min_messages=info ' || failed "$c: extra args not passed to postgres"
  done
  [[ -z $(ls -A "$PGDATA_CANARY") ]] || failed "PGDATA dir was written"
  # Config comes only from --config: without it the fixed default path is used, not env.
  new_case 23-noconfig primary vps
  run_raw "$C" --data-dir "$C/data" --secrets-dir "$C/secrets" --pg-bin-dir "$C/bin"
  if [[ ! -e /etc/toolaah/site.toml ]]; then
    expect_rc "no --config" 11
    expect_one_err_line "no --config" /etc/toolaah/site.toml
  fi
  expect_not_called "no --config" initdb
  result AT-NFR-23-a
}

t_port_against_mock() {
  local before
  new_case mock-primary primary async
  rmdir "$C/data"
  run_pg "$C"
  expect_rc "primary-empty (missing dir)" 0
  # shellcheck disable=SC2046
  expect_argv "$C/rec/initdb.argv" "primary-empty initdb" $(INITDB_ARGS "$C")
  expect_argv "$C/rec/postgres.argv" "primary-empty postgres" -D "$C/data" -c 'synchronous_standby_names='

  new_case mock-standby standby async
  run_pg "$C"
  expect_rc standby-empty 0
  check_basebackup standby-empty "$C"
  expect_argv "$C/rec/postgres.argv" "standby-empty postgres" -D "$C/data"

  for role in primary standby; do
    new_case "mock-init-$role" "$role" vps
    echo 16 > "$C/data/PG_VERSION"
    mkdir -p "$C/data/base"; echo keep > "$C/data/base/1"; echo "port = 5432" > "$C/data/postgresql.auto.conf"
    before=$(snapshot "$C/data")
    run_pg "$C"
    expect_rc "$role-initialised" 0
    expect_not_called "$role-initialised" initdb
    expect_not_called "$role-initialised" pg_basebackup
    [[ $(snapshot "$C/data") == "$before" ]] || failed "$role-initialised: data dir changed"
    if [[ $role == primary ]]; then
      expect_argv "$C/rec/postgres.argv" "$role-initialised postgres" -D "$C/data" -c 'synchronous_standby_names=FIRST 1 (vps)'
    else
      expect_argv "$C/rec/postgres.argv" "$role-initialised postgres" -D "$C/data"
    fi
    [[ $TMP_LEAK == 0 ]] || failed "$role-initialised: temp files left"
  done
  result pg_init_implements_port_against_mock
}

# refusal <label> <code> <word> : run current case and check a typed zero-write refusal.
refusal() {
  local label=$1 code=$2 word=$3; shift 3
  local d0 s0
  d0=$(snapshot "$C/data"); s0=$(snapshot "$C/secrets")
  if [[ $# -gt 0 ]]; then run_raw "$C" "$@"; else run_pg "$C"; fi
  expect_rc "$label" "$code"
  expect_one_err_line "$label" "$word"
  expect_not_called "$label" postgres
  [[ $TMP_LEAK == 0 ]] || failed "$label: temp files left"
  if [[ $code != 19 ]]; then
    expect_not_called "$label" initdb
    expect_not_called "$label" pg_basebackup
    [[ $(snapshot "$C/data") == "$d0" ]] || failed "$label: data dir changed"
    [[ $(snapshot "$C/secrets") == "$s0" ]] || failed "$label: secrets dir changed"
  fi
  no_password_leak "$label" "$C"
}

t_errors_typed_zero_writes() {
  new_case e10-flag primary vps
  refusal "10 unknown flag" 10 --bogus --config "$C/site.toml" --data-dir "$C/data" --secrets-dir "$C/secrets" --pg-bin-dir "$C/bin" --bogus
  new_case e10-novalue primary vps
  refusal "10 missing value" 10 --config --data-dir "$C/data" --secrets-dir "$C/secrets" --pg-bin-dir "$C/bin" --config
  new_case e10-positional primary vps
  refusal "10 positional" 10 stray --data-dir "$C/data" --secrets-dir "$C/secrets" --pg-bin-dir "$C/bin" stray
  new_case e11 primary vps
  refusal "11 config missing" 11 nope.toml --config "$C/nope.toml" --data-dir "$C/data" --secrets-dir "$C/secrets" --pg-bin-dir "$C/bin"
  new_case e11-dir primary vps
  refusal "11 config is a dir" 11 config --config "$C/data" --data-dir "$C/data" --secrets-dir "$C/secrets" --pg-bin-dir "$C/bin"
  new_case e12-wa wa vps
  refusal "12 role wa" 12 role
  new_case e12-missing - vps
  refusal "12 role missing" 12 role
  new_case e12-other prod vps
  refusal "12 role other" 12 role
  new_case e13 primary -
  refusal "13 sync_mode missing" 13 sync_mode
  new_case e14 standby any2
  refusal "14 sync_mode reserved" 14 sync_mode
  new_case e15 primary VPS
  refusal "15 sync_mode unknown" 15 sync_mode
  new_case e16-site standby vps -
  refusal "16 site missing" 16 site
  new_case e16-url standby vps vps mysql://db-primary.example/x
  refusal "16 url unparsable" 16 db.url
  new_case e16-nourl standby vps vps -
  refusal "16 url missing" 16 db.url
  new_case e16-badsite standby vps 'vps port=1'
  refusal "16 site unsafe" 16 site
  new_case e17-su primary vps
  rm "$C/secrets/pg_superuser_password"
  refusal "17 superuser secret missing" 17 pg_superuser_password
  new_case e17-repl standby vps
  printf '  \n' > "$C/secrets/pg_repl_password"
  refusal "17 repl secret blank" 17 pg_repl_password
  new_case e18 primary vps
  echo stray > "$C/data/notes.txt"
  refusal "18 data dir not initialised" 18 data
  new_case e19-initdb primary vps
  touch "$C/bin/initdb.fail"
  refusal "19 initdb failed" 19 initdb
  [[ ! -e $C/data/PG_VERSION ]] || failed "19 initdb: data dir written"
  new_case e19-basebackup standby vps
  touch "$C/bin/pg_basebackup.fail"
  refusal "19 pg_basebackup failed" 19 pg_basebackup
  local pf; pf=$(cat "$C/rec/passfile.path" 2>/dev/null)
  [[ -z $pf || ! -e $(dirname "$pf") ]] || failed "19 pg_basebackup: passfile dir left"
  # Success paths leak no password either.
  for C in "$T"/22-* "$T"/mock-*; do no_password_leak "success ${C##*/}" "$C"; done
  result pg_init_errors_typed_zero_writes
}

# CR-205: single_node (PC-only, no standby) renders empty names on a primary, no -c on a standby,
# and leaves synchronous_commit / fsync / full_page_writes at the PG16 defaults (on).
t_cr_205_single_node() {
  local role f
  new_case 205-primary primary single_node
  run_pg "$C"
  expect_rc "single_node primary" 0
  expect_argv "$C/rec/postgres.argv" "single_node primary postgres" -D "$C/data" -c 'synchronous_standby_names='
  new_case 205-standby standby single_node
  run_pg "$C"
  expect_rc "single_node standby" 0
  check_basebackup "single_node standby" "$C"
  expect_argv "$C/rec/postgres.argv" "single_node standby postgres" -D "$C/data"
  for role in primary standby; do
    f=$T/205-$role/rec/postgres.argv
    grep -qE 'synchronous_commit|fsync|full_page_writes' "$f" && failed "single_node $role: durability arg in argv"
  done
  new_case 205-unknown primary single
  run_pg "$C"
  expect_rc "single unknown" 15
  grep -qF 'want vps, async or single_node' "$C/stderr" || failed "15: message does not list single_node"
  result CR-205-single_node
}

# ---------------------------------------------------------------------------
# CR-214: started as root, pg-init gives the data dir to postgres, copies the secret to a
# postgres-owned temp file and runs every child through the drop tool as postgres.

# expect_dropped <label> <tool>: the drop log has a "postgres /usr/bin/env -i ... <tool>" call.
expect_dropped() {
  grep -qxE "postgres /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C.UTF-8 $C/bin/$2( .*)?" "$C/rec/drop.log" 2>/dev/null ||
    failed "$1: $2 not run through the drop tool as postgres"
}

# root_env_clean <label>: no canary reaches the drop tool or a child (env, argv, output).
root_env_clean() {
  local n m
  for n in "$C"/rec/*.env; do
    grep -qF -- "$ENV_MARK" "$n" && failed "$1: canary env reached ${n##*/}"
    grep -qF -- "$PGDATA_CANARY" "$n" && failed "$1: PGDATA reached ${n##*/}"
    cut -d= -f1 "$n" | grep -vqE "$ALLOWED_CHILD_ENV" && failed "$1: ${n##*/} has vars beyond allow-list"
  done
  grep -qF -- "$ENV_MARK" "$C/rec/drop.log" "$C/rec/chown.log" "$C/stdout" "$C/stderr" 2>/dev/null &&
    failed "$1: canary in drop/chown argv or output"
  for m in "${PW_MARKS[@]}"; do
    grep -qF -- "$m" "$C/rec/drop.log" "$C/rec/chown.log" "$C"/rec/*.env 2>/dev/null &&
      failed "$1: password canary in drop/chown argv or env"
  done
  no_password_leak "$1" "$C"
}

t_cr_214_root_primary_drop() {
  local pf
  new_case 214-root-primary primary single_node
  echo 0 > "$C/bin/uid"
  run_pg "$C" -- -c config_file=/etc/toolaah/pg/postgresql.conf
  expect_rc "root primary" 0
  [[ $(head -n 1 "$C/rec/drop.log" 2>/dev/null) == "postgres /usr/bin/true" ]] || failed "root primary: drop not proven first"
  expect_dropped "root primary" initdb
  expect_dropped "root primary" postgres
  grep -qE -- "^-h 999:999 -- .*$C/data( |$)" "$C/rec/chown.log" 2>/dev/null || failed "root primary: data dir chown not attempted"
  pf=$(cat "$C/rec/pwfile.path" 2>/dev/null)
  [[ -n $pf && $pf != "$C/secrets/"* && $pf != "$C/data"* ]] || failed "root primary: --pwfile [$pf] is not a private copy"
  [[ $(cat "$C/rec/pwfile.mode" 2>/dev/null) =~ ^(400|600)$ ]] ||
    failed "root primary: pwfile mode $(cat "$C/rec/pwfile.mode" 2>/dev/null), want 400 or 600"
  [[ $(cat "$C/rec/pwfile.content" 2>/dev/null) == "$SU_PW" ]] || failed "root primary: pwfile content wrong"
  grep -qxF -- "-R 999:999 -- $(dirname "$pf")" "$C/rec/chown.log" || failed "root primary: pwfile dir not given to postgres"
  [[ ! -e $pf && ! -e $(dirname "$pf") ]] || failed "root primary: pwfile or its dir still exists"
  [[ $TMP_LEAK == 0 ]] || failed "root primary: temp files left in /tmp"
  expect_argv "$C/rec/postgres.argv" "root primary postgres" -D "$C/data" -c 'synchronous_standby_names=' \
    -c config_file=/etc/toolaah/pg/postgresql.conf
  root_env_clean "root primary"
  result CR-214-root_primary_drop
}

t_cr_214_root_standby_drop() {
  local pf
  new_case 214-root-standby standby vps
  echo 0 > "$C/bin/uid"
  run_pg "$C"
  expect_rc "root standby" 0
  expect_dropped "root standby" pg_basebackup
  expect_dropped "root standby" postgres
  expect_not_called "root standby" initdb
  check_basebackup "root standby" "$C"
  pf=$(cat "$C/rec/passfile.path" 2>/dev/null)
  grep -qxF -- "-R 999:999 -- $(dirname "$pf")" "$C/rec/chown.log" || failed "root standby: passfile dir not given to postgres"
  root_env_clean "root standby"
  result CR-214-root_standby_drop
}

t_cr_214_root_initialised_drop() {
  local before
  new_case 214-root-init primary single_node
  echo 0 > "$C/bin/uid"
  echo 16 > "$C/data/PG_VERSION"
  before=$(snapshot "$C/data")
  run_pg "$C"
  expect_rc "root initialised" 0
  expect_not_called "root initialised" initdb
  expect_not_called "root initialised" pg_basebackup
  grep -qE -- "^-h 999:999 -- .*$C/data/PG_VERSION( |$)" "$C/rec/chown.log" 2>/dev/null ||
    failed "root initialised: chown of existing entries not attempted"
  [[ $(snapshot "$C/data") == "$before" ]] || failed "root initialised: data dir content changed"
  expect_dropped "root initialised" postgres
  [[ $TMP_LEAK == 0 ]] || failed "root initialised: temp files left"
  root_env_clean "root initialised"
  result CR-214-root_initialised_drop
}

t_cr_214_root_failures() {
  local pf
  new_case 214-root-initdb-fail primary single_node
  echo 0 > "$C/bin/uid"
  touch "$C/bin/initdb.fail"
  run_pg "$C"
  expect_rc "root initdb fails" 19
  expect_one_err_line "root initdb fails" initdb
  expect_not_called "root initdb fails" postgres
  pf=$(cat "$C/rec/pwfile.path" 2>/dev/null)
  [[ -n $pf && ! -e $pf && ! -e $(dirname "$pf") ]] || failed "root initdb fails: secret copy left behind"
  [[ $TMP_LEAK == 0 ]] || failed "root initdb fails: temp files left"
  root_env_clean "root initdb fails"

  new_case 214-root-drop-fail primary single_node
  echo 0 > "$C/bin/uid"
  touch "$C/bin/gosu.fail"
  refusal "20 root drop fails" 20 postgres
  [[ ! -e $C/rec/chown.log ]] || failed "20 root drop fails: chown ran before the drop was proven"

  new_case 214-root-no-user primary single_node
  echo 0 > "$C/bin/uid"
  touch "$C/bin/id.fail"
  refusal "20 root no postgres user" 20 postgres

  new_case 214-root-chown-fail primary single_node
  echo 0 > "$C/bin/uid"
  touch "$C/bin/chown.fail"
  run_pg "$C"
  expect_rc "root chown fails" 20
  expect_one_err_line "root chown fails" postgres
  expect_not_called "root chown fails" initdb
  expect_not_called "root chown fails" postgres
  [[ $TMP_LEAK == 0 ]] || failed "root chown fails: temp files left"
  no_password_leak "root chown fails" "$C"
  result CR-214-root_drop_failures
}

# Non-root (today's path): no drop tool and no chown; initdb reads the mounted secret directly.
t_cr_214_nonroot_no_drop() {
  local c
  for c in "$T"/22-* "$T"/mock-* "$T"/205-*; do
    [[ ! -e $c/rec/drop.log ]] || failed "${c##*/}: drop tool used without root"
    [[ ! -e $c/rec/chown.log ]] || failed "${c##*/}: chown ran without root"
  done
  result CR-214-nonroot_no_drop
}

t_at_nfr_22_a
t_at_nfr_8_a
t_cr_205_single_node
t_at_nfr_23_a
t_port_against_mock
t_errors_typed_zero_writes
t_cr_214_nonroot_no_drop
t_cr_214_root_primary_drop
t_cr_214_root_standby_drop
t_cr_214_root_initialised_drop
t_cr_214_root_failures
exit "$FAILED_ANY"
