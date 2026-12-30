#!/usr/bin/env bash
# CR-208 evidence run: the toolaah-sheet tests with the postgres feature (the sheet_import PG16
# integration tests included, TOOLAAH_REQUIRE_PG=1), then one CLI pass of sheet_import through the
# ops/sheet wrappers as toolaah_app on a fully migrated database.
#
# Run: bash evidence/CR-208/run.sh 2>&1 | tee evidence/CR-208/linux.log
#
# Starts a trust-auth postgres:16 container cr208-pg16-<pid> on 127.0.0.1:$CR208_PG_PORT (default
# 58208) and removes that one container on every exit path. No other container is named. The CLI
# pass applies every contracts/sql/*.sql as postgres in database cr208_cli, writes a temporary
# site.toml (site = "test", sync_mode = "single_node") and password file, and runs a dry run, an
# apply and a second apply on crates/toolaah-sheet/tests/fixtures/sheet_import. Their reports are
# saved next to this script as cli-dry-run, cli-apply-1 and cli-apply-2 (.md and .json).
set -uo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$DIR/../.." && pwd)"
PORT=${CR208_PG_PORT:-58208}
NAME="cr208-pg16-$$"
TMP="$(mktemp -d)"
cd "$ROOT" || exit 1
unset TOOLAAH_TEST_PG_URL TOOLAAH_TEST_DB_URL

trap 'docker rm -f "$NAME" >/dev/null 2>&1; rm -rf "$TMP"' EXIT

echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "commit: $(git rev-parse --short HEAD) ($(git branch --show-current))"

docker run -d --name "$NAME" -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  -p "127.0.0.1:$PORT:5432" postgres:16 >/dev/null \
  || { echo "docker run failed"; exit 1; }
# The image restarts the server after init; wait for the post-init log line.
for _ in $(seq 60); do docker logs "$NAME" 2>&1 | grep -q 'PostgreSQL init process complete' && break; sleep 1; done
for _ in $(seq 60); do docker exec "$NAME" pg_isready -U postgres -h 127.0.0.1 >/dev/null 2>&1 && break; sleep 1; done
echo "postgres: $(docker exec "$NAME" postgres --version)"
echo "container: $NAME on 127.0.0.1:$PORT (trust, no password)"

cmd="cargo test -p toolaah-sheet --locked --features postgres"
echo "\$ TOOLAAH_TEST_DB_URL=postgres://postgres@127.0.0.1:$PORT/postgres TOOLAAH_REQUIRE_PG=1 $cmd"
TOOLAAH_TEST_DB_URL="postgres://postgres@127.0.0.1:$PORT/postgres" TOOLAAH_REQUIRE_PG=1 $cmd 2>&1
test_status=$?
echo "tests exit: $test_status"

# CLI pass: a separate database, every migration as the postgres owner, sheet_import as toolaah_app.
DB=cr208_cli
cli_status=0
psql_owner() { docker exec -i "$NAME" psql -X -q -v ON_ERROR_STOP=1 -U postgres -d "$DB" "$@"; }
echo "cli: createdb $DB"
docker exec "$NAME" createdb -U postgres "$DB" || cli_status=1
for f in contracts/sql/*.sql; do
  [ "$cli_status" -eq 0 ] || break
  psql_owner <"$f" >/dev/null 2>&1 || { echo "cli: apply $f failed"; cli_status=1; }
done
echo "cli: applied $(ls contracts/sql/*.sql | wc -l) migrations as postgres (last $(ls contracts/sql/*.sql | tail -1))"
# Trust auth accepts any password; the importer still reads it from the file.
printf 'cr208-evidence-password\n' >"$TMP/pw"
site() {
  printf 'role = "primary"\nsite = "%s"\n\n[db]\nurl = "postgres://toolaah_app@127.0.0.1:%s/%s"\npassword_file = "%s"\nmon_password_file = "%s"\nsync_mode = "single_node"\n' \
    "$1" "$PORT" "$DB" "$TMP/pw" "$TMP/pw" >"$2"
}
site test "$TMP/site.toml"
site pc "$TMP/site-pc.toml"
F=crates/toolaah-sheet/tests/fixtures/sheet_import
files=(--parties "$F/parties.csv" --contacts "$F/contacts.csv" --vaults "$F/vaults.csv" --bookings "$F/bookings.csv")
counts() {
  psql_owner -At -c "select 'party=' || (select count(*) from party) || ' party_contact=' || (select count(*) from party_contact) \
    || ' party_send_switch=' || (select count(*) from party_send_switch) || ' vault=' || (select count(*) from vault where name like 'Example %') \
    || ' trade=' || (select count(*) from trade) || ' event=' || (select count(*) from event) \
    || ' sheet_import_row=' || (select count(*) from sheet_import_row) \
    || ' sheet_old_excess_note=' || (select count(*) from sheet_old_excess_note) \
    || ' ledger_head.last_seq=' || (select last_seq from ledger_head)"
}
cargo build -q -p toolaah-sheet --locked --features postgres --bin sheet_import 2>&1
codes=()
run_cli() {
  local label="$1"
  shift
  echo "\$ $*"
  "$@" 2>&1
  local code=$?
  echo "cli: $label exit $code"
  echo "cli: $label counts: $(counts)"
  codes+=("$label=$code")
}
echo "cli: counts before: $(counts)"
run_cli dry-run bash ops/sheet/dry-run.sh --config "$TMP/site.toml" "${files[@]}" --report "$DIR/cli-dry-run"
run_cli apply-1 bash ops/sheet/import.sh --config "$TMP/site.toml" "${files[@]}" --report "$DIR/cli-apply-1"
run_cli apply-2 bash ops/sheet/import.sh --config "$TMP/site.toml" "${files[@]}" --report "$DIR/cli-apply-2"
# Guards: the dry-run wrapper refuses --apply; an apply on site "pc" without --confirm-prod exits 2.
run_cli dry-run-wrapper-apply bash ops/sheet/dry-run.sh --config "$TMP/site.toml" "${files[@]}" --report "$TMP/x" --apply
run_cli prod-guard bash ops/sheet/import.sh --config "$TMP/site-pc.toml" "${files[@]}" --report "$TMP/x"
echo "cli: exit codes: ${codes[*]}"
expected="dry-run=0 apply-1=0 apply-2=0 dry-run-wrapper-apply=2 prod-guard=2"
[ "${codes[*]}" = "$expected" ] || { echo "cli: expected $expected"; cli_status=1; }
for r in cli-dry-run cli-apply-1 cli-apply-2; do
  echo "cli: $r.json: $(grep -E '"(mode|committed|result)"' "$DIR/$r.json" | tr -d ' \n')"
done
if grep -l 'cr208-evidence-password' "$DIR"/cli-*.json "$DIR"/cli-*.md >/dev/null 2>&1; then
  echo "cli: the password appears in a report"
  cli_status=1
fi

docker rm -f "$NAME" >/dev/null 2>&1
echo "docker ps -a --filter name=cr208-pg16-: $(docker ps -a --filter name=cr208-pg16- --format '{{.Names}}' | wc -l) containers"
[ "$test_status" -eq 0 ] && [ "$cli_status" -eq 0 ] && final=0 || final=1
echo "result: $([ "$final" -eq 0 ] && echo ok || echo FAILED)"
exit "$final"
