#!/usr/bin/env bash
# U2.48 evidence run: the gate command and the UI suite in the given worktree.
set -uo pipefail
cd "$1" || exit 1
export TMPDIR="$HOME/.toolaah-factory/tmp/209-u2-48-m25-m32"
mkdir -p "$TMPDIR"
echo "os: $(uname -srmo)"
echo "head: $(git rev-parse --short HEAD) on $(git branch --show-current)"
echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
echo "rustc: $(rustc --version)"
echo "node: $(node --version)"
echo
echo '$ cargo test -p toolaah-core-bin --locked -- wire_booking_post'
cargo test -p toolaah-core-bin --locked -- wire_booking_post 2>&1 | grep -E "Running tests/wire_booking_post|^test wire_booking_post|^test result: ok. [1-9]|FAILED|panicked|^error"
echo "cargo exit: ${PIPESTATUS[0]}"
echo
echo '$ cd toolaah-ui && npm test'
cd toolaah-ui
npm test 2>&1 | grep -E "held_posts|post_banner|Test Files|Tests |FAIL"
echo "npm exit: ${PIPESTATUS[0]}"
echo
echo '$ npx vitest run tests/held_posts tests/post_banner --reporter=verbose'
npx vitest run tests/held_posts tests/post_banner --reporter=verbose 2>&1 | grep -E "✓|×|FAIL|Test Files|Tests "
echo "vitest exit: ${PIPESTATUS[0]}"
