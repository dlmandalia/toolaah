#!/usr/bin/env bash
# Tests for deploy/healthchecks (NFR-21, NFR-15, NFR-11). Stub curl, pg_isready and psql,
# temp dirs and Compose fixtures only: no Docker, no Postgres, no network.
# Usage (repo root): bash deploy/healthchecks/test.sh
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo=$(cd "$here/../.." && pwd)
fx=$here/test-fixtures
tmp=$(mktemp -d)
trap 'chmod -R u+rwx "$tmp" 2>/dev/null || true; rm -rf "$tmp"' EXIT

stub=$tmp/stub
data=$tmp/data
mkdir -p "$stub" "$data" "$tmp/empty-bin" "$tmp/noexec-bin"

git_before=$(git -C "$repo" status --porcelain --untracked-files=all 2>&1 || true)

# Stubs log their argv to $stub/argv.log and read their behaviour from $stub/<tool>.mode.
cat >"$stub/curl" <<'EOF'
#!/usr/bin/env bash
d=$(cd "$(dirname "$0")" && pwd)
{ printf '%s' "${0##*/}"; printf ' %s' "$@"; printf '\n'; } >>"$d/argv.log"
mode=$(cat "$d/curl.mode" 2>/dev/null || echo 200)
case $mode in
  hang) exec sleep 5 ;;
  refused) printf '000'; echo 'curl: (7) Failed to connect' >&2; exit 7 ;;
  exit:*) printf '000'; exit "${mode#exit:}" ;;
  *) printf '%s' "$mode" ;;
esac
EOF
cat >"$stub/pg_isready" <<'EOF'
#!/usr/bin/env bash
d=$(cd "$(dirname "$0")" && pwd)
{ printf '%s' "${0##*/}"; printf ' %s' "$@"; printf '\n'; } >>"$d/argv.log"
mode=$(cat "$d/pg_isready.mode" 2>/dev/null || echo 0)
case $mode in
  hang) exec sleep 5 ;;
  *) echo "/var/run/postgresql:5432 - exit $mode"; exit "$mode" ;;
esac
EOF
cat >"$stub/psql" <<'EOF'
#!/usr/bin/env bash
d=$(cd "$(dirname "$0")" && pwd)
{ printf '%s' "${0##*/}"; printf ' %s' "$@"; printf '\n'; } >>"$d/argv.log"
mode=$(cat "$d/psql.mode" 2>/dev/null || echo f)
case $mode in
  hang) exec sleep 5 ;;
  exit:*) echo 'psql: error: connection failed' >&2; exit "${mode#exit:}" ;;
  fcr) printf 'f\r\n' ;;
  tcr) printf 't\r\n' ;;
  *) printf '%s\n' "$mode" ;;
esac
EOF
chmod 755 "$stub/curl" "$stub/pg_isready" "$stub/psql"
printf '#!/usr/bin/env bash\nexit 0\n' >"$tmp/noexec-bin/curl"
chmod 644 "$tmp/noexec-bin/curl"

mode() { printf '%s\n' "$2" >"$stub/$1.mode"; }
reset_stubs() {
  rm -f "$stub"/*.mode "$stub/argv.log"
}

# Listing with checksums of the stub and data dirs, minus the stub argv log.
snapshot() {
  (cd "$tmp" && find stub data -path stub/argv.log -prune -o -printf '%p %y %m %s\n' | LC_ALL=C sort &&
    find stub data -path stub/argv.log -prune -o -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum)
}

fail_msg=
declare -A seen=()
note_fail() { [ -n "$fail_msg" ] || fail_msg=$1; }
report() {
  if [ -z "$fail_msg" ]; then
    echo "PASS $1"
  else
    echo "FAIL $1: $fail_msg"
    any_fail=1
  fi
  fail_msg=
}
any_fail=0

# check <label> <want exit> <want reason or ""> <script> [args...]
# Runs one check script from an empty working dir and asserts the exit code, exactly one
# "<script>: <reason>" stderr line on exit 1 (nothing at all on exit 0), and zero writes.
last_ms=0
check() {
  local label=$1 want=$2 reason=$3 script=$4 wd rc=0 before after t0 t1 out err
  shift 4
  wd=$(mktemp -d "$tmp/wd.XXXXXX")
  before=$(snapshot)
  t0=$(date +%s%N)
  (cd "$wd" && exec bash "$here/$script" "$@" >"$tmp/out" 2>"$tmp/err") || rc=$?
  t1=$(date +%s%N)
  last_ms=$(((t1 - t0) / 1000000))
  after=$(snapshot)
  out=$(cat "$tmp/out")
  err=$(cat "$tmp/err")
  [ -z "$(ls -A "$wd")" ] || note_fail "$label: wrote into the working dir"
  rmdir "$wd" 2>/dev/null || true
  [ "$before" = "$after" ] || note_fail "$label: stub or data dirs changed"
  if [ "$rc" != "$want" ]; then
    note_fail "$label: exit $rc, want $want (stderr: ${err//$'\n'/ | })"
    return 0
  fi
  [ -z "$out" ] || note_fail "$label: unexpected stdout: $out"
  if [ "$want" = 0 ]; then
    [ -z "$err" ] || note_fail "$label: unexpected stderr: $err"
  elif [ "$err" != "$script: $reason" ]; then
    note_fail "$label: stderr [${err//$'\n'/ | }], want [$script: $reason]"
  else
    seen[$reason]=1
  fi
}

# compose <label> <want exit> <substring every stderr line must contain> <files...>
compose() {
  local label=$1 want=$2 sub=$3 rc=0 err line
  shift 3
  (cd "$tmp" && exec bash "$here/compose-rules.sh" "$@" >"$tmp/out" 2>"$tmp/err") || rc=$?
  err=$(cat "$tmp/err")
  if [ "$rc" != "$want" ]; then
    note_fail "$label: exit $rc, want $want (stderr: ${err//$'\n'/ | })"
    return 0
  fi
  [ ! -s "$tmp/out" ] || note_fail "$label: unexpected stdout"
  if [ "$want" = 0 ]; then
    [ -z "$err" ] || note_fail "$label: unexpected stderr: $err"
    return 0
  fi
  [ -n "$err" ] || note_fail "$label: no message"
  while IFS= read -r line; do
    [[ $line == *"$sub"* ]] || note_fail "$label: line [$line] lacks [$sub]"
  done <<<"$err"
}

http_scripts=(check-toolaah-core.sh check-toolaah-ai-adapter.sh check-toolaah-qwen.sh check-toolaah-wa-bridge.sh)
declare -A http_path=(
  [check-toolaah-core.sh]=/readyz
  [check-toolaah-ai-adapter.sh]=/healthz
  [check-toolaah-qwen.sh]=/health
  [check-toolaah-wa-bridge.sh]=/healthz
)
mkdir -p "$data/queue" "$data/archive-fresh" "$data/archive-old" "$data/archive-empty" "$data/queue-ro"
touch "$data/archive-fresh/000000010000000000000001" "$data/archive-fresh/000000010000000000000002.partial"
touch -d '301 seconds ago' "$data/archive-old/000000010000000000000001"
chmod 555 "$data/queue-ro"
# wa-bridge needs a writable queue dir to reach its HTTP verdict.
extra_args() { [ "$1" = check-toolaah-wa-bridge.sh ] && echo "--queue-dir $data/queue" || true; }

# ---------------------------------------------------------------- AT-NFR-21-a
reset_stubs
mode pg_isready 2
check 'pg killed' 1 'connection refused' check-toolaah-postgres.sh --bin-dir "$stub"
mode pg_isready 0
mode psql t
check 'standby as primary' 1 'wrong role' check-toolaah-postgres.sh --bin-dir "$stub"
mode psql f
check 'primary as standby' 1 'wrong role' check-toolaah-postgres.sh --bin-dir "$stub" --role standby
check 'primary ok' 0 '' check-toolaah-postgres.sh --bin-dir "$stub"
mode psql t
check 'standby ok' 0 '' check-toolaah-postgres.sh --bin-dir "$stub" --role standby
mode psql fcr
check 'primary ok with CRLF' 0 '' check-toolaah-postgres.sh --bin-dir "$stub"
for s in "${http_scripts[@]}"; do
  # shellcheck disable=SC2046
  set -- $(extra_args "$s")
  mode curl 200
  check "$s 200" 0 '' "$s" --bin-dir "$stub" "$@"
  mode curl 503
  check "$s 503" 1 'http status 503' "$s" --bin-dir "$stub" "$@"
  mode curl refused
  check "$s refused" 1 'connection refused' "$s" --bin-dir "$stub" "$@"
  mode curl hang
  check "$s hang" 1 'timed out' "$s" --bin-dir "$stub" "$@"
  [ "$last_ms" -lt 2000 ] || note_fail "$s hang: took ${last_ms} ms"
done
set --
check 'backup fresh' 0 '' check-toolaah-backup.sh --archive-dir "$data/archive-fresh"
check 'backup 301 s' 1 'wal too old' check-toolaah-backup.sh --archive-dir "$data/archive-old"
check 'backup empty' 1 'archive empty' check-toolaah-backup.sh --archive-dir "$data/archive-empty"
check 'backup missing' 1 'archive missing' check-toolaah-backup.sh --archive-dir "$data/nope"
mode curl 200
check 'queue missing' 1 'queue missing' check-toolaah-wa-bridge.sh --bin-dir "$stub" --queue-dir "$data/nope"
if [ "$(id -u)" = 0 ]; then
  echo 'note: running as root, queue not writable case skipped' >&2
else
  check 'queue read-only' 1 'queue not writable' check-toolaah-wa-bridge.sh --bin-dir "$stub" --queue-dir "$data/queue-ro"
fi
compose 'no healthcheck' 1 'toolaah-core: no healthcheck (NFR-21)' "$fx/no-healthcheck.yaml"
compose 'healthcheck disabled' 1 ': healthcheck disabled (NFR-21)' "$fx/healthcheck-disabled.yaml"
[ "$(wc -l <"$tmp/err")" = 4 ] || note_fail 'healthcheck disabled: want 4 lines'
report AT-NFR-21-a

# ---------------------------------------------------------------- AT-NFR-15-a
compose 'bind data dir' 1 ': bind mount ' "$fx/bind-data.yaml"
grep -qxF "$fx/bind-data.yaml:toolaah-postgres: bind mount ./pgdata (NFR-15)" "$tmp/err" || note_fail 'bind data dir: short-syntax line missing'
grep -qxF "$fx/bind-data.yaml:toolaah-backup: bind mount /srv/walarchive (NFR-15)" "$tmp/err" || note_fail 'bind data dir: long-syntax line missing'
grep -qxF "$fx/bind-data.yaml:toolaah-core: bind mount ~/site.toml (NFR-15)" "$tmp/err" || note_fail 'bind data dir: writable site.toml line missing'
compose 'anonymous volume' 1 ': anonymous volume ' "$fx/anonymous-volume.yaml"
grep -qxF "$fx/anonymous-volume.yaml:toolaah-postgres: anonymous volume /var/lib/postgresql/data (NFR-15)" "$tmp/err" || note_fail 'anonymous volume: short-syntax line missing'
grep -qxF "$fx/anonymous-volume.yaml:toolaah-qwen: anonymous volume /models (NFR-15)" "$tmp/err" || note_fail 'anonymous volume: long-syntax line missing'
compose 'unknown volume' 1 'toolaah-postgres: unknown volume dbdata (NFR-15)' "$fx/unknown-volume.yaml"
compose '/mnt/c source' 1 ': /mnt/c path ' "$fx/mnt-c.yaml"
[ "$(wc -l <"$tmp/err")" = 3 ] || note_fail '/mnt/c source: want 3 lines'
compose 'wrong service' 1 'toolaah-core: volume pgdata belongs to toolaah-postgres (NFR-15)' "$fx/wrong-service.yaml"
compose 'undeclared volume' 1 'toolaah-postgres: volume pgdata not declared (NFR-15)' "$fx/undeclared-volume.yaml"
compose 'correct fixture' 0 '' "$fx/good.yaml"
tr -d '\r' <"$fx/good.yaml" | sed 's/$/\r/' >"$tmp/good-crlf.yaml"
compose 'correct fixture CRLF' 0 '' "$tmp/good-crlf.yaml"
report AT-NFR-15-a

# ------------------------------------------------- CR-214 secret volumes (NFR-15)
compose 'secret volumes ok' 0 '' "$fx/secrets-volumes-good.yaml"
compose 'secret volumes misused' 1 ' (NFR-15)' "$fx/secrets-volumes-bad.yaml"
for want in 'toolaah-core: volume core-secrets must be read-only on toolaah-core (NFR-15)' \
  'toolaah-core: volume bridge-secrets belongs to toolaah-secrets-init (NFR-15)' \
  'toolaah-wa-bridge: volume bridge-secrets must be read-only on toolaah-wa-bridge (NFR-15)' \
  'toolaah-postgres: volume core-secrets belongs to toolaah-secrets-init (NFR-15)'; do
  grep -qxF "$fx/secrets-volumes-bad.yaml:$want" "$tmp/err" || note_fail "secret volumes misused: no [$want] line"
done
[ "$(wc -l <"$tmp/err")" = 4 ] || note_fail 'secret volumes misused: want 4 lines'
compose 'pc-only compose file' 0 '' "$repo/deploy/compose.pc-only.yaml"
report CR-214-secret_volumes

# --------------------------------------------- CR-214 Postgres config binds (NFR-15)
compose 'pg config binds ok' 0 '' "$fx/pg-config-binds-good.yaml"
compose 'pg config binds near misses' 1 ': bind mount ./pg/' "$fx/pg-config-binds-bad.yaml"
for want in 'toolaah-postgres: bind mount ./pg/postgresql.conf (NFR-15)' \
  'toolaah-postgres: bind mount ./pg/pg_hba.conf (NFR-15)' \
  'toolaah-postgres: bind mount ./pg/extra.conf (NFR-15)' \
  'toolaah-postgres: bind mount ./pg/pg_ident.conf (NFR-15)' \
  'toolaah-core: bind mount ./pg/postgresql.conf (NFR-15)' \
  'toolaah-core: bind mount ./pg/pg_hba.conf (NFR-15)'; do
  grep -qxF "$fx/pg-config-binds-bad.yaml:$want" "$tmp/err" || note_fail "pg config binds near misses: no [$want] line"
done
# Writable, :rw, extra file, other source, other target, ro,z and long syntax on postgres; both on core.
[ "$(wc -l <"$tmp/err")" = 9 ] || note_fail 'pg config binds near misses: want 9 lines'
compose 'production compose file' 0 '' "$repo/deploy/compose.yaml"
report CR-214-pg_config_binds

# ---------------------------------------------------------------- AT-NFR-11-a
compose 'six services in one file' 0 '' "$fx/good.yaml"
n=$(grep -cE '^  toolaah-[a-z-]+:' "$fx/good.yaml" || true)
[ "$n" = 6 ] || note_fail "good fixture has $n services, want 6"
compose 'two files' 1 ':-: more than one compose file (NFR-11)' "$fx/split-a.yaml" "$fx/split-b.yaml"
compose 'include' 1 ':-: include/extends another file (NFR-11)' "$fx/include.yaml"
compose 'extends file' 1 ':toolaah-core: include/extends another file (NFR-11)' "$fx/extends-file.yaml"
compose 'flow style' 1 ': unsupported yaml: ' "$fx/flow-style.yaml"
compose 'anchors' 1 ': unsupported yaml: ' "$fx/anchors.yaml"
report AT-NFR-11-a

# ---------------------------------------- healthchecks_implements_port_against_mock
got=$(cd "$here" && for f in check-*.sh; do if [ -e "$f" ]; then f=${f#check-} && echo "${f%.sh}"; fi; done | LC_ALL=C sort)
want=$(tr -d '\r' <"$fx/expected-services.txt" | LC_ALL=C sort)
[ "$got" = "$want" ] || note_fail "check-*.sh set [${got//$'\n'/ }] != expected [${want//$'\n'/ }]"
for s in "${http_scripts[@]}"; do
  reset_stubs
  mode curl 200
  if [ "$s" = check-toolaah-wa-bridge.sh ]; then
    check "$s defaults" 1 'queue missing' "$s" --bin-dir "$stub"
  else
    check "$s defaults" 0 '' "$s" --bin-dir "$stub"
  fi
  wantlog="curl -sS -o /dev/null -w %{http_code} --max-time 0.200 http://127.0.0.1:8080${http_path[$s]}"
  [ "$(cat "$stub/argv.log" 2>/dev/null)" = "$wantlog" ] || note_fail "$s argv [$(cat "$stub/argv.log" 2>/dev/null)] want [$wantlog]"
done
reset_stubs
check 'core flags' 0 '' check-toolaah-core.sh --bin-dir "$stub" --host 10.1.2.3 --port 9090 --timeout-ms 1500
wantlog='curl -sS -o /dev/null -w %{http_code} --max-time 1.500 http://10.1.2.3:9090/readyz'
[ "$(cat "$stub/argv.log" 2>/dev/null)" = "$wantlog" ] || note_fail "core flags argv [$(cat "$stub/argv.log" 2>/dev/null)] want [$wantlog]"
reset_stubs
check 'postgres defaults' 0 '' check-toolaah-postgres.sh --bin-dir "$stub"
wantlog="pg_isready -h /var/run/postgresql -p 5432
psql -h /var/run/postgresql -p 5432 -U postgres -d postgres -XAtqc select pg_is_in_recovery()"
[ "$(cat "$stub/argv.log" 2>/dev/null)" = "$wantlog" ] || note_fail "postgres argv [$(cat "$stub/argv.log" 2>/dev/null)] want [$wantlog]"
reset_stubs
mode psql t
check 'postgres flags' 0 '' check-toolaah-postgres.sh --bin-dir "$stub" --socket-dir /tmp/pgsock --port 5544 --user toolaah_mon --role standby
wantlog="pg_isready -h /tmp/pgsock -p 5544
psql -h /tmp/pgsock -p 5544 -U toolaah_mon -d postgres -XAtqc select pg_is_in_recovery()"
[ "$(cat "$stub/argv.log" 2>/dev/null)" = "$wantlog" ] || note_fail "postgres flags argv [$(cat "$stub/argv.log" 2>/dev/null)] want [$wantlog]"
reset_stubs
check 'backup calls no stub' 0 '' check-toolaah-backup.sh --archive-dir "$data/archive-fresh"
[ ! -e "$stub/argv.log" ] || note_fail 'backup called a stub tool'
report healthchecks_implements_port_against_mock

# ----------------------------------------- healthchecks_errors_typed_zero_writes
seen=()
reset_stubs
for s in check-toolaah-postgres.sh check-toolaah-backup.sh "${http_scripts[@]}"; do
  check "$s unknown flag" 1 'bad arguments' "$s" --nope
  check "$s flag without value" 1 'bad arguments' "$s" --timeout-ms
  check "$s bad timeout" 1 'bad arguments' "$s" --timeout-ms abc
done
check 'bad role' 1 'bad arguments' check-toolaah-postgres.sh --bin-dir "$stub" --role leader
check 'bad port' 1 'bad arguments' check-toolaah-core.sh --bin-dir "$stub" --port 80x
check 'bad max age' 1 'bad arguments' check-toolaah-backup.sh --max-age-s -5
for s in check-toolaah-postgres.sh "${http_scripts[@]}"; do
  check "$s tool missing" 1 'tool missing' "$s" --bin-dir "$tmp/empty-bin"
done
check 'curl not executable' 1 'tool missing' check-toolaah-core.sh --bin-dir "$tmp/noexec-bin"
mode curl refused
check 'curl refused' 1 'connection refused' check-toolaah-core.sh --bin-dir "$stub"
mode curl exit:28
check 'curl exit 28' 1 'timed out' check-toolaah-qwen.sh --bin-dir "$stub"
mode curl 500
check 'http 500' 1 'http status 500' check-toolaah-ai-adapter.sh --bin-dir "$stub"
mode curl 200
mode pg_isready 1
check 'pg rejecting' 1 'not ready' check-toolaah-postgres.sh --bin-dir "$stub"
mode pg_isready hang
check 'pg_isready hang' 1 'timed out' check-toolaah-postgres.sh --bin-dir "$stub"
[ "$last_ms" -lt 2000 ] || note_fail "pg_isready hang: took ${last_ms} ms"
mode pg_isready 0
mode psql hang
check 'psql hang' 1 'timed out' check-toolaah-postgres.sh --bin-dir "$stub"
[ "$last_ms" -lt 2000 ] || note_fail "psql hang: took ${last_ms} ms"
mode psql exit:2
check 'psql fails' 1 'not ready' check-toolaah-postgres.sh --bin-dir "$stub"
mode psql garbage
check 'psql odd output' 1 'wrong role' check-toolaah-postgres.sh --bin-dir "$stub"
check 'archive missing' 1 'archive missing' check-toolaah-backup.sh --archive-dir "$data/nope"
check 'archive empty' 1 'archive empty' check-toolaah-backup.sh --archive-dir "$data/archive-empty"
check 'wal too old' 1 'wal too old' check-toolaah-backup.sh --archive-dir "$data/archive-old"
check 'queue missing' 1 'queue missing' check-toolaah-wa-bridge.sh --bin-dir "$stub" --queue-dir "$data/nope"
reasons=('bad arguments' 'tool missing' 'connection refused' 'timed out' 'http status 500' 'not ready' 'wrong role'
  'archive missing' 'archive empty' 'wal too old' 'queue missing')
if [ "$(id -u)" = 0 ]; then
  echo 'note: running as root, queue not writable case skipped' >&2
else
  check 'queue not writable' 1 'queue not writable' check-toolaah-wa-bridge.sh --bin-dir "$stub" --queue-dir "$data/queue-ro"
  reasons+=('queue not writable')
fi
for r in "${reasons[@]}"; do
  [ -n "${seen[$r]:-}" ] || note_fail "reason [$r] never produced"
done
compose 'no argument' 2 ''
compose 'missing file' 2 "$tmp/nope.yaml" "$tmp/nope.yaml"
git_after=$(git -C "$repo" status --porcelain --untracked-files=all 2>&1 || true)
[ "$git_before" = "$git_after" ] || note_fail 'git status changed during the run'
report healthchecks_errors_typed_zero_writes

exit "$any_fail"
