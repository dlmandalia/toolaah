#!/usr/bin/env bash
# CR-212 production boot proof (spec acceptance criterion 7). Run from the worktree root:
#   bash evidence/CR-212/boot-proof.sh > evidence/CR-212/boot-proof.log 2>&1
#
# 1. A fresh PG16 in a new, uniquely named throwaway compose project (cr212-boot-<epoch>), on a
#    loopback port of its own. Never toolaah-test, 55432, toolaah-rsc-pg, rakazo* or bullion*.
# 2. Three databases, each with every contracts/sql migration applied in name order, then synthetic
#    setting rows: boot_ok has default_issuer, fr60_bullion_jid, fr60_delivery_jid,
#    features.sheet = "disabled" and features.recon_eod = "disabled"; boot_no_sheet lacks
#    features.sheet; boot_no_eod lacks features.recon_eod.
# 3. This branch's toolaah-core-bin, built with default features and no test-clock.
# 4. Each run uses a site.toml with site = "pc", db.sync_mode = "single_node" and an
#    [ai_adapter] url. Secrets are files in a temp dir; no env vars are read by the binary.
# The compose project is torn down on exit.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PROJECT="cr212-boot-$(date +%s)"
PG_PORT="${CR212_PG_PORT:-9551}"
HTTP_PORT="${CR212_HTTP_PORT:-9550}"
WORK="$(mktemp -d)"
TARGET="${CARGO_TARGET_DIR:-$ROOT/target}"
BIN="$TARGET/debug/toolaah-core-bin"

cleanup() {
  docker compose -p "$PROJECT" -f "$WORK/compose.yml" down -v --remove-orphans >/dev/null 2>&1 || true
  echo "teardown: compose project $PROJECT removed: $(docker ps -a --filter "label=com.docker.compose.project=$PROJECT" -q | wc -l) containers left"
  rm -rf "$WORK"
}
trap cleanup EXIT

echo "date: $(date -u +%FT%TZ); os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "checkout: $(git -C "$ROOT" rev-parse --short HEAD) ($(git -C "$ROOT" branch --show-current)); tree clean: $([ -z "$(git -C "$ROOT" status --porcelain)" ] && echo yes || echo no)"
echo "compose project: $PROJECT; postgres 127.0.0.1:$PG_PORT; core http :$HTTP_PORT"

APP_PW="app-$(od -An -N8 -tx8 /dev/urandom | tr -d ' ')"
MON_PW="mon-$(od -An -N8 -tx8 /dev/urandom | tr -d ' ')"
printf '%s\n' "$APP_PW" > "$WORK/pg_app_password"
printf '%s\n' "$MON_PW" > "$WORK/pg_mon_password"
chmod 600 "$WORK"/pg_*_password

cat > "$WORK/compose.yml" <<EOF
services:
  pg:
    image: postgres:16
    environment:
      POSTGRES_PASSWORD: cr212-superuser
    ports:
      - "127.0.0.1:${PG_PORT}:5432"
    volumes:
      - ${ROOT}/contracts/sql:/sql:ro
    healthcheck:
      test: ["CMD", "pg_isready", "-U", "postgres"]
      interval: 1s
      retries: 60
EOF

echo
echo "\$ docker compose -p $PROJECT up -d --wait"
docker compose -p "$PROJECT" -f "$WORK/compose.yml" up -d --wait 2>&1 | tail -n 3
psql_su() { docker compose -p "$PROJECT" -f "$WORK/compose.yml" exec -T pg psql -U postgres -v ON_ERROR_STOP=1 -qtA "$@"; }
echo "server: $(psql_su -c 'SHOW server_version')"
psql_su -c "CREATE ROLE toolaah_app LOGIN PASSWORD '$APP_PW'; CREATE ROLE toolaah_mon LOGIN PASSWORD '$MON_PW'; GRANT pg_monitor TO toolaah_app, toolaah_mon;"

# $1 database, rest: setting rows "key=json".
make_db() {
  local db="$1"; shift
  psql_su -c "CREATE DATABASE $db"
  local n=0
  for f in $(ls "$ROOT/contracts/sql" | grep -E '^[0-9]{4}_.*\.sql$' | sort); do
    psql_su -d "$db" -f "/sql/$f" >/dev/null
    n=$((n + 1))
  done
  local kv
  for kv in "$@"; do
    psql_su -d "$db" -c "INSERT INTO setting (key, ver, value, set_by) VALUES ('${kv%%=*}', 1, '${kv#*=}'::jsonb, 'cr212-boot')"
  done
  echo "db $db: $n migrations applied; settings: $(psql_su -d "$db" -c "SELECT string_agg(key || '=' || value::text, ', ' ORDER BY key) FROM setting WHERE set_by = 'cr212-boot'")"
}

BASE=(
  'default_issuer=1'
  'fr60_bullion_jid="lks-bullion@g.us"'
  'fr60_delivery_jid="lks-delivery@g.us"'
)
echo
make_db boot_ok "${BASE[@]}" 'features.sheet="disabled"' 'features.recon_eod="disabled"'
make_db boot_no_sheet "${BASE[@]}" 'features.recon_eod="disabled"'
make_db boot_no_eod "${BASE[@]}" 'features.sheet="disabled"'

echo
echo "\$ cargo build -p toolaah-core-bin --locked   # default features (postgres), no test-clock"
(cd "$ROOT" && cargo build -p toolaah-core-bin --locked 2>&1 | grep -v '^warning\|^ *|\|^ *=\|^help\|^$\|-->\|^[0-9 ]*|' | tail -n 2)
echo "binary: $BIN"

# $1 database: writes $WORK/site-$1.toml.
site() {
  cat > "$WORK/site-$1.toml" <<EOF
role = "primary"
site = "pc"

[http]
port = $HTTP_PORT

[db]
url = "postgresql://toolaah_app@127.0.0.1:$PG_PORT/$1"
password_file = "$WORK/pg_app_password"
mon_password_file = "$WORK/pg_mon_password"
sync_mode = "single_node"
lock_timeout_ms = 1000

[ai_adapter]
url = "http://127.0.0.1:9"
EOF
}

echo
echo "== boot_ok: both features disabled; expect a running core and /v1/readyz 200"
site boot_ok
echo "site.toml:"; sed 's/^/  /' "$WORK/site-boot_ok.toml" | sed "s#$WORK#<tmp>#g"
echo "\$ toolaah-core-bin --config <tmp>/site-boot_ok.toml &"
"$BIN" --config "$WORK/site-boot_ok.toml" > "$WORK/boot_ok.log" 2>&1 &
PID=$!
code=000
for _ in $(seq 1 60); do
  if ! kill -0 "$PID" 2>/dev/null; then break; fi
  code="$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$HTTP_PORT/v1/readyz" || true)"
  [ "$code" = "200" ] && break
  sleep 0.5
done
echo "first /v1/readyz 200 (startup complete): $code"
sleep 5
if kill -0 "$PID" 2>/dev/null; then alive=yes; else alive=no; fi
echo "process still running 5 s after startup complete: $alive"
echo "\$ curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:$HTTP_PORT/v1/readyz"
ready="$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$HTTP_PORT/v1/readyz" || true)"
echo "$ready"
echo "\$ curl -s http://127.0.0.1:$HTTP_PORT/v1/readyz"
curl -s "http://127.0.0.1:$HTTP_PORT/v1/readyz" || true
echo
kill -TERM "$PID" 2>/dev/null || true
set +e; wait "$PID"; rc=$?; set -e
echo "after SIGTERM: exit $rc"
echo "--- startup log (boot_ok) ---"
sed "s#$WORK#<tmp>#g" "$WORK/boot_ok.log"
echo "--- end ---"
unset_hits="$(grep -c '(unset)' "$WORK/boot_ok.log" || true)"
prod_hits="$(grep -c 'prod needs a real impl' "$WORK/boot_ok.log" || true)"
echo "startup log lines with '(unset)': $unset_hits; with 'prod needs a real impl': $prod_hits"
if [ "$alive" = yes ] && [ "$ready" = 200 ] && [ "$unset_hits" = 0 ] && [ "$prod_hits" = 0 ] && [ "$rc" != 4 ]; then
  echo "RESULT boot_ok: PASS"
else
  echo "RESULT boot_ok: FAIL"
fi

# $1 database, rest: texts the exit-4 line must name ('!text': must not name).
expect_exit4() {
  local db="$1"; shift
  echo
  echo "== $db: expect exit 4 naming: $*"
  site "$db"
  echo "\$ toolaah-core-bin --config <tmp>/site-$db.toml"
  set +e; timeout 60 "$BIN" --config "$WORK/site-$db.toml" > "$WORK/$db.log" 2>&1; rc=$?; set -e
  echo "exit $rc"
  sed "s#$WORK#<tmp>#g" "$WORK/$db.log"
  local ok=yes t
  [ "$rc" = 4 ] || ok=no
  for t in "$@"; do
    case "$t" in
      '!'*)
        if grep -qF "${t#!}" "$WORK/$db.log"; then echo "names '${t#!}': yes"; ok=no; else echo "names '${t#!}': no"; fi ;;
      *)
        if grep -qF "$t" "$WORK/$db.log"; then echo "names '$t': yes"; else echo "names '$t': no"; ok=no; fi ;;
    esac
  done
  if [ "$ok" = yes ]; then echo "RESULT $db: PASS"; else echo "RESULT $db: FAIL"; fi
}

expect_exit4 boot_no_sheet 'Sheet (unset)' 'Recon (unset)'
expect_exit4 boot_no_eod 'Recon (unset)' '!Sheet (unset)'
echo
