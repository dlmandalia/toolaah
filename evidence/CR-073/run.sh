#!/usr/bin/env bash
# CR-073 evidence run: `bash evidence/CR-073/run.sh <checkout>` prints the log to stdout.
# Needs TOOLAAH_TEST_DB_URL (compose.test.yml profile db); its value is never printed.
set -uo pipefail
cd "${1:-.}"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
echo "db: $(docker ps --format '{{.Names}} {{.Status}} {{.Ports}}' | grep 'toolaah-test-toolaah-postgres-1')"
if [ -n "${TOOLAAH_TEST_DB_URL:-}" ]; then
  echo "# TOOLAAH_TEST_DB_URL is set (value not shown)"
else
  echo "# TOOLAAH_TEST_DB_URL is NOT set"
fi
run() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -vE '^\s+(Compiling|Running|Checking|Blocking|Downloaded|Downloading)'
  echo "exit: ${PIPESTATUS[0]}"
}
run cargo tree -p toolaah-core-bin -e normal --depth 1 -i toolaah-read
run cargo tree -p toolaah-core-bin -e normal --depth 1 -i toolaah-notify
run cargo build -p toolaah-core-bin --no-default-features
run cargo test -p toolaah-core-bin --test pending_delivery_route --test pending_delivery_wa \
  --test pending_delivery_audit --test wire_pending_delivery --test wire_wa --test startup \
  -- --test-threads 4
# The prod binary still exits 2 at `load_config` (#460), so the compose core cannot start.
run cargo run -q -p toolaah-core-bin -- --config tests/site/primary.toml
echo
echo "\$ docker images -q toolaah-core:test | wc -l"
docker images -q toolaah-core:test | wc -l
run cargo test -p toolaah-e2e -- --ignored pending_delivery::tests::r7 pending_delivery::tests::r8
