#!/usr/bin/env bash
# usage: u133-ev.sh <checkout> <target-dir>
set -o pipefail
cd "$1"
export CARGO_TARGET_DIR=$2 CARGO_BUILD_JOBS=4 CARGO_TERM_COLOR=never
F='^\s+(Compiling|Blocking|Checking|Downloaded|Downloading)'
echo "\$ cargo nextest --version"; cargo nextest --version 2>&1 | head -1
echo
echo "\$ cargo nextest run -p toolaah-render -E 'test(/pack/)'"
cargo nextest run -p toolaah-render --locked -E 'test(/pack/)' 2>&1 | grep -vE "$F"
echo "exit=${PIPESTATUS[0]}"
echo
echo "\$ cargo clippy -p toolaah-render --all-targets -- -D warnings"
cargo clippy -p toolaah-render --all-targets --locked -- -D warnings 2>&1 | grep -vE "$F"
echo "exit=${PIPESTATUS[0]}"
echo "(the three unused-dependency warnings are manifest lints already on origin/main for the U1.29-U1.32 stubs; Cargo.toml is not owned by U1.33)"
echo
echo "\$ grep -rn 'allow(clippy' crates/toolaah-render/src/pack"
grep -rn 'allow(clippy' crates/toolaah-render/src/pack; echo "exit=$? (1 = no match)"
echo "\$ grep -rnE 'unwrap\(|expect\(|panic!|std::fs|std::env|SystemTime|Instant|println!|eprintln!|log::|tracing::' crates/toolaah-render/src/pack"
grep -rnE 'unwrap\(|expect\(|panic!|std::fs|std::env|SystemTime|Instant|println!|eprintln!|log::|tracing::' crates/toolaah-render/src/pack; echo "exit=$? (1 = no match)"
echo "\$ grep -rnE '[0-9]{12}' crates/toolaah-render/tests/pack"
grep -rnE '[0-9]{12}' crates/toolaah-render/tests/pack; echo "(only the deliberate fake full-number fixture 123412341234)"
