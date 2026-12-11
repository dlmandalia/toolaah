#!/usr/bin/env bash
# CR-099 evidence run: bash evidence/CR-099/run.sh <linux|windows> <checkout>
set -uo pipefail
cd "$2" || exit 1
echo "run: $1"
echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "os: $(uname -srm) / $(. /etc/os-release && echo "$PRETTY_NAME")"
echo "rust: $(rustc --version)"
echo "checkout: $(git rev-parse --short HEAD) ($(git branch --show-current)), $PWD"
step() {
  echo
  echo "\$ $*"
  "$@" 2>&1 | grep -E '^(test |test result|running|     Running|error|warning: unused|ok|FAIL)|passed|failed' || true
  echo "exit: ${PIPESTATUS[0]}"
}
step cargo test --locked -p toolaah-metrics -p toolaah-api -p toolaah-core-bin
step cargo test --locked -p toolaah-core-bin --test status_rss -- --nocapture
step cargo test --locked -p toolaah-core-bin --test wire_read
step cargo test --locked -p toolaah-metrics --bin bench_rss
echo
echo "\$ cargo tree --locked -p toolaah-metrics --depth 1 -e normal"
cargo tree --locked -p toolaah-metrics --depth 1 -e normal 2>&1
echo
echo "\$ cargo run --locked --manifest-path tools/codegen/Cargo.toml -- generate --out crates/toolaah-api/src/gen"
cargo run --quiet --locked --manifest-path tools/codegen/Cargo.toml -- generate --out crates/toolaah-api/src/gen 2>&1 | tail -5
echo "exit: ${PIPESTATUS[0]}"
echo "\$ git status --porcelain crates/toolaah-api/src/gen"
git status --porcelain crates/toolaah-api/src/gen
echo "(empty = byte-identical)"
echo
echo "\$ cargo run --locked --manifest-path tools/codegen/Cargo.toml -- check-fixtures"
cargo run --quiet --locked --manifest-path tools/codegen/Cargo.toml -- check-fixtures 2>&1 | tail -5
echo "exit: ${PIPESTATUS[0]}"
