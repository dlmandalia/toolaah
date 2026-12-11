#!/usr/bin/env bash
# CR-116 evidence run: `bash evidence/CR-116/run.sh <checkout>` prints the log to stdout.
# Needs TOOLAAH_TEST_DB_URL (compose.test.yml profile db, the pair with the `vps` standby, so the
# boot e2e's quorum probe passes); its value is never printed.
set -uo pipefail
cd "${1:-.}"
echo "date: $(date -u +%FT%TZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
echo "db: $(docker ps --format '{{.Names}} {{.Status}} {{.Ports}}' | grep 'toolaah-test-toolaah-postgres' | tr '\n' ';')"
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
f=crates/toolaah-core-bin/src/wire/invoice.rs
run git diff origin/main --stat -- crates/toolaah-docs crates/toolaah-notes contracts factory tests Cargo.toml \
  crates/toolaah-core-bin/Cargo.toml
run grep -n "impl InvoiceApi for" "$f"
run grep -n "impl InvoiceStore for\|impl AdjustStore for\|impl InvoiceAdjust for\|impl TokenSource for" "$f"
run grep -n "\"SELECT\|\"INSERT\|\"UPDATE" "$f"
run grep -n "INSERT INTO invoice" crates/toolaah-core-bin/tests/e2e/main.rs
run grep -n "/v1/invoices" crates/toolaah-core-bin/tests/e2e/main.rs
run cargo build -p toolaah-core-bin --no-default-features
run cargo test -p toolaah-notes --test invoice_adjust
run cargo test -p toolaah-core-bin --test wire_invoice -- wire_invoice_pg_ --nocapture
run cargo test -p toolaah-core-bin --test wire_invoice
run cargo test -p toolaah-core-bin --test e2e e2e_boot_flow -- --nocapture
run cargo test -p toolaah-core-bin --test startup --test pg_boot --test pg_slots
