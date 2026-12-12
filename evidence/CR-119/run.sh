#!/usr/bin/env bash
# CR-119 evidence run: `bash evidence/CR-119/run.sh <checkout>` prints the log to stdout.
# No database is needed: the notes mount tests run in process on `MockDb`. The pg-backed tests in
# the full core-bin run print `SKIP db` without TOOLAAH_TEST_DB_URL; its value is never printed.
set -uo pipefail
cd "${1:-.}"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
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
run git diff --name-only origin/main...HEAD
run git diff origin/main --stat -- crates/toolaah-core-bin/tests/wire_notes.rs
run grep -n "fn start\|router(&state)\|toolaah_api::router::router(api)" crates/toolaah-core-bin/src/app.rs
run grep -n "notes::router\|notes::PATHS\|struct NoBridge" crates/toolaah-core-bin/src/app.rs
run grep -n "not mounted\|CR-122" crates/toolaah-core-bin/src/wire/notes.rs
run cargo test --locked -p toolaah-core-bin --test wire_notes_mount
run cargo test --locked -p toolaah-core-bin --test wire_notes
run cargo test --locked -p toolaah-core-bin --test pending_delivery_route --test wire_invoice --test startup
run cargo test --locked -p toolaah-core-bin --lib source_trust_bridge_source_checks_the_bridge_token
